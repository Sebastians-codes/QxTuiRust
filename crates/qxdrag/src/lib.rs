//! Drags files out of a program in a terminal into any other window, for terminals that can't do
//! it themselves, on xic, Hyprland and niri. The work is done by the `qxdrag` program, which an app keeps running beside it
//! ([`Helper`]); this is what the two say to each other.
//!
//! The app says that a drag of some files began, and that it ended if it did so inside the
//! window. The helper watches the pointer leave the window and takes the drag from there.

mod client;

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

pub use client::Helper;

/// What the app says.
#[derive(Debug, PartialEq, Eq)]
pub enum Command {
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
            Command::Edge => "edge".to_owned(),
            Command::End => "end".to_owned(),
            Command::Cell(columns, rows) => format!("cell {columns} {rows}"),
        }
    }

    pub fn parse(line: &str) -> Option<Self> {
        let mut words = line.split(' ');
        match words.next()? {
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
