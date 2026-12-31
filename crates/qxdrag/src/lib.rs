//! Drags files out of a program in a terminal into any other window, for terminals that can't do
//! it themselves, on xic, Hyprland and niri. The work is done by the `qxdrag` program, which an app keeps running beside it
//! ([`Helper`]); this is what the two say to each other.
//!
//! The app says that a drag of some files began, and that it ended if it did so inside the
//! window. The helper watches the pointer leave the window and takes the drag from there.
//!
//! What follows the pointer is a sheet of paper unless the app gives [`Picture`]s of its own,
//! which it does before the drag they are for.

mod client;
pub mod hyprland;
mod json;

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

pub use client::Helper;

/// The widest and highest a picture may be, in pixels.
pub const PICTURE_MOST: u16 = 512;

/// What to show under the pointer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// The pixels' width and height, each at most [`PICTURE_MOST`].
    pub size: (u16, u16),
    /// The size on screen, which the pixels are scaled to where the desktop can.
    pub shown: (u16, u16),
    /// Where on the shown picture the pointer is.
    pub hot: (i16, i16),
    /// Premultiplied ARGB, 32 bits of the machine's order each, row by row.
    pub pixels: Vec<u8>,
}

impl Picture {
    fn is_sound(&self) -> bool {
        let fits = |side| (1..=PICTURE_MOST).contains(&side);
        let (w, h) = self.size;
        [w, h, self.shown.0, self.shown.1].into_iter().all(fits)
            && self.pixels.len() == usize::from(w) * usize::from(h) * 4
    }
}

pub use hyprland::Grid;

/// The cell of the terminal's window the pointer is on, asked of the compositor: for a terminal
/// that shows `grid` cells of `cell` pixels. `None` where the compositor can't say, the pointer
/// is elsewhere, or what is `known` of where the grid lies leaves the cell open.
pub fn pointed_cell(grid: (u16, u16), cell: (u16, u16), known: &Grid) -> Option<(u16, u16)> {
    let hyprland = hyprland::Hyprland::running()?;
    hyprland.pointed_cell(&hyprland::family(), grid, cell, known).ok()?
}

/// Tells what is `known` of the grid that the terminal says a button went down on cell `on`.
pub fn pressed(on: (u16, u16), grid: (u16, u16), cell: (u16, u16), known: &mut Grid) {
    if let Some(hyprland) = hyprland::Hyprland::running() {
        // a compositor that can't say teaches nothing
        let _ = hyprland.pressed(&hyprland::family(), on, grid, cell, known);
    }
}

/// What the app says.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    /// A picture for the next drag: the one to show, or with `refused` the one for while nothing
    /// under the pointer takes the files.
    Picture { refused: bool, picture: Picture },
    /// A drag of these files began, and the button is down.
    Drag(Vec<PathBuf>),
    /// The pointer was seen at the window's edge: for where the compositor doesn't say where it is.
    Edge,
    /// The drag ended inside the window.
    End,
    /// Which cell of a window of this many columns and rows is the pointer on?
    Cell(u16, u16),
}

/// What the helper says.
#[derive(Debug, PartialEq, Eq)]
pub enum Reply {
    Ready,
    /// The drag is the desktop's now: the app drops its own.
    Taken,
    /// The files were let go over a window that took them, or not.
    Done {
        dropped: bool,
    },
    Cannot(String),
    Cell(Option<(u16, u16)>),
}

impl Command {
    pub fn line(&self) -> String {
        match self {
            Command::Drag(files) => {
                let mut line = "drag".to_owned();
                for file in files {
                    line.push(' ');
                    line.push_str(&uri(file));
                }
                line
            }
            Command::Picture { refused, picture } => {
                let which = if *refused { "refused" } else { "shown" };
                let Picture { size, shown, hot, pixels } = picture;
                let mut line = format!(
                    "picture {which} {} {} {} {} {} {} ",
                    size.0, size.1, shown.0, shown.1, hot.0, hot.1
                );
                line.reserve(pixels.len() * 2);
                for byte in pixels {
                    for half in [byte >> 4, byte & 15] {
                        line.push(char::from_digit(half.into(), 16).unwrap_or('0'));
                    }
                }
                line
            }
            Command::Edge => "edge".to_owned(),
            Command::End => "end".to_owned(),
            Command::Cell(columns, rows) => format!("cell {columns} {rows}"),
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        match words.next()? {
            "picture" => {
                let refused = match words.next()? {
                    "shown" => false,
                    "refused" => true,
                    _ => return None,
                };
                let mut number = || words.next()?.parse::<i32>().ok();
                let mut side = || u16::try_from(number()?).ok();
                let size = (side()?, side()?);
                let shown = (side()?, side()?);
                let mut at = || words.next()?.parse().ok();
                let hot = (at()?, at()?);
                let hex = words.next()?.as_bytes();
                let half = |digit: u8| char::from(digit).to_digit(16);
                let pixels = hex
                    .chunks(2)
                    .map(|two| Some((half(two[0])? * 16 + half(*two.get(1)?)?) as u8))
                    .collect::<Option<_>>()?;
                let picture = Picture { size, shown, hot, pixels };
                picture.is_sound().then_some(Command::Picture { refused, picture })
            }
            "drag" => words.map(path).collect::<Option<Vec<_>>>().map(Command::Drag),
            "edge" => Some(Command::Edge),
            "end" => Some(Command::End),
            "cell" => Some(Command::Cell(words.next()?.parse().ok()?, words.next()?.parse().ok()?)),
            _ => None,
        }
    }
}

impl Reply {
    pub fn line(&self) -> String {
        match self {
            Reply::Ready => "ready".to_owned(),
            Reply::Taken => "taken".to_owned(),
            Reply::Done { dropped: true } => "done dropped".to_owned(),
            Reply::Done { dropped: false } => "done cancelled".to_owned(),
            Reply::Cannot(why) => format!("cannot {}", why.replace('\n', " ")),
            Reply::Cell(Some((x, y))) => format!("cell {x} {y}"),
            Reply::Cell(None) => "cell none".to_owned(),
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "ready" => Some(Reply::Ready),
            "taken" => Some(Reply::Taken),
            "done" => Some(Reply::Done { dropped: rest == "dropped" }),
            "cannot" => Some(Reply::Cannot(rest.to_owned())),
            "cell" => Some(Reply::Cell(
                rest.split_once(' ').and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?))),
            )),
            _ => None,
        }
    }
}

/// The `file://` address of an absolute path, byte for byte.
pub fn uri(path: &Path) -> String {
    let mut uri = "file://".to_owned();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// The path a `file://` address of this machine names.
pub fn path(uri: &str) -> Option<PathBuf> {
    let mut rest = uri.strip_prefix("file://")?.bytes();
    let mut bytes = Vec::with_capacity(uri.len());
    let hex = |byte: Option<u8>| char::from(byte?).to_digit(16);
    while let Some(byte) = rest.next() {
        bytes.push(match byte {
            b'%' => (hex(rest.next())? * 16 + hex(rest.next())?) as u8,
            byte => byte,
        });
    }
    (bytes.first() == Some(&b'/')).then(|| OsString::from_vec(bytes).into())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use super::*;

    #[test]
    fn a_path_keeps_every_byte_through_its_address() {
        let odd = Path::new(OsStr::from_bytes(b"/a b/c\n%d\xff#?.txt"));
        assert_eq!(uri(odd), "file:///a%20b/c%0A%25d%FF%23%3F.txt");
        assert_eq!(path(&uri(odd)).as_deref(), Some(odd));
        for bad in ["/a", "file://host/a", "file:///a%2", "file:///a%zz", "file://"] {
            assert_eq!(path(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_picture_is_read_back_and_an_unsound_one_is_not() {
        let picture = Picture {
            size: (2, 1),
            shown: (4, 2),
            hot: (-3, 7),
            pixels: vec![0, 1, 15, 16, 127, 128, 254, 255],
        };
        let said = |picture: &Picture| Command::Picture { refused: true, picture: picture.clone() };
        assert_eq!(Command::parse(&said(&picture).line()), Some(said(&picture)));
        let short = Picture { pixels: vec![0; 7], ..picture.clone() };
        let wide = Picture { size: (513, 1), pixels: vec![0; 513 * 4], ..picture.clone() };
        let unseen = Picture { shown: (0, 2), ..picture.clone() };
        for bad in [short, wide, unseen] {
            assert_eq!(Command::parse(&said(&bad).line()), None, "{:?}", bad.size);
        }
        let odd = said(&picture).line() + "0";
        assert_eq!(Command::parse(&odd), None);
    }

    #[test]
    fn what_is_said_is_read_back() {
        let files = vec![PathBuf::from("/a b"), PathBuf::from("/c")];
        for command in [Command::Drag(files), Command::Edge, Command::End, Command::Cell(80, 24)] {
            assert_eq!(Command::parse(&command.line()), Some(command));
        }
        let replies = [
            Reply::Ready,
            Reply::Taken,
            Reply::Done { dropped: true },
            Reply::Done { dropped: false },
            Reply::Cannot("no such thing".into()),
            Reply::Cell(Some((3, 4))),
            Reply::Cell(None),
        ];
        for reply in replies {
            assert_eq!(Reply::parse(&reply.line()), Some(reply));
        }
        assert_eq!(Command::parse("drag /not/an/address"), None);
    }
}
