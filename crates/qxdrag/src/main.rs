//! `qxdrag --serve` waits beside an app and takes its drags over (see the library for what the two
//! say); `qxdrag --probe` says what this desktop can do; `qxdrag FILE...` drags those files with
//! the button held right now.

mod drag;
mod hyprland;
mod icon;
mod json;
mod wayland;

use std::io::{self, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use qxdrag::{Command, Picture, Reply};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::drag::Compositor;
use crate::hyprland::Hyprland;

const NEITHER: &str = "dragging out needs xic, Hyprland or niri";
/// How long the news of a release may take from the terminal through the app to here.
const SETTLE: Duration = Duration::from_millis(20);

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    let done = match arguments.first().and_then(|a| a.to_str()) {
        Some("--serve") => serve(),
        Some("--probe") => probe(),
        Some(_) => once(arguments.into_iter().map(PathBuf::from).collect()),
        None => Err(io::Error::other("usage: qxdrag --serve | --probe | FILE...")),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("qxdrag: {error}");
            ExitCode::FAILURE
        }
    }
}

fn niri() -> bool {
    std::env::var_os("NIRI_SOCKET").is_some()
}

fn probe() -> io::Result<()> {
    if drag::xic_offered() {
        println!("xic");
        return Ok(());
    }
    match Hyprland::running() {
        Some(hyprland) => {
            hyprland.cursor()?;
            if let Some(why) = hyprland.too_old()? {
                return Err(io::Error::other(why));
            }
            println!("Hyprland");
        }
        None if niri() => println!("niri"),
        None => return Err(io::Error::other(NEITHER)),
    }
    Ok(())
}

fn once(files: Vec<PathBuf>) -> io::Result<()> {
    let files = files.iter().map(std::path::absolute).collect::<io::Result<Vec<_>>>()?;
    let xic = drag::xic_offered();
    // a nested xic has the outer desktop's variables too
    let hyprland = Hyprland::running().filter(|_| !xic);
    let compositor = match &hyprland {
        None if xic => Compositor::Xic,
        Some(hyprland) => {
            if let Some(why) = hyprland.too_old()? {
                return Err(io::Error::other(why));
            }
            Compositor::Hyprland(hyprland)
        }
        None if niri() => Compositor::Niri,
        None => return Err(io::Error::other(NEITHER)),
    };
    match drag::drag(&compositor, &files, Pictures::default(), || true, || {})? {
        Some(true) => Ok(()),
        _ => Err(io::Error::other("nothing took the files")),
    }
}

/// The app's lines, read without ever waiting longer than asked.
#[derive(Default)]
struct Lines {
    read: Vec<u8>,
    over: bool,
    /// The pictures said since the last drag, and those of that drag.
    next_pictures: Pictures,
    pictures: Pictures,
}

/// What the app wants under the pointer.
#[derive(Default, Debug)]
pub struct Pictures {
    pub shown: Option<Picture>,
    pub refused: Option<Picture>,
}

impl Lines {
    /// Keeps a picture for the drag it comes before; anything else is the caller's.
    fn hear(&mut self, command: Command) -> Option<Command> {
        match command {
            Command::Picture { refused: false, picture } => {
                self.next_pictures.shown = Some(picture)
            }
            Command::Picture { refused: true, picture } => {
                self.next_pictures.refused = Some(picture)
            }
            Command::Drag(files) => {
                self.pictures = std::mem::take(&mut self.next_pictures);
                return Some(Command::Drag(files));
            }
            other => return Some(other),
        }
        None
    }

    /// The next command, or `None` if none came within `wait` (for ever without one).
    fn next(&mut self, wait: Option<Duration>) -> io::Result<Option<Command>> {
        loop {
            while let Some(end) = self.read.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.read.drain(..=end).collect();
                let command = std::str::from_utf8(&line[..end]).ok().and_then(Command::parse);
                if let Some(command) = command.and_then(|command| self.hear(command)) {
                    return Ok(Some(command));
                }
            }
            if self.over {
                return Ok(None);
            }
            let input = rustix::stdio::stdin();
            let wait = wait.map(Timespec::try_from).transpose().map_err(io::Error::other)?;
            if poll(&mut [PollFd::new(&input, PollFlags::IN)], wait.as_ref())? == 0 {
                return Ok(None);
            }
            // a picture is a long line
            let mut bytes = [0; 1 << 16];
            let got = rustix::io::read(input, &mut bytes)?;
            self.over = got == 0;
            self.read.extend_from_slice(&bytes[..got]);
        }
    }
}

fn say(reply: &Reply) {
    let mut out = io::stdout();
    // an app that is gone hears nothing: the end of the input says so too
    let _ = writeln!(out, "{}", reply.line()).and_then(|()| out.flush());
}

fn serve() -> io::Result<()> {
    let xic = drag::xic_offered();
    let hyprland = Hyprland::running().filter(|_| !xic);
    let family = hyprland::family();
    let mut lines = Lines::default();
    // where the compositor doesn't say where the pointer is, the files wait for the app to
    let mut held: Option<Vec<PathBuf>> = None;
    say(&Reply::Ready);
    while let Some(command) = lines.next(None)? {
        match command {
            Command::Drag(files) => match &hyprland {
                Some(hyprland) => watch(hyprland, &family, &mut lines, files),
                None if xic || niri() => held = Some(files),
                None => say(&Reply::Cannot(NEITHER.into())),
            },
            Command::Edge => {
                if let Some(files) = held.take() {
                    let compositor = if xic { Compositor::Xic } else { Compositor::Niri };
                    hand_over(&compositor, &family, &mut lines, &files);
                }
            }
            Command::End => held = None,
            // kept by the reader
            Command::Picture { .. } => {}
            Command::Cell(columns, rows) => cell(hyprland.as_ref(), &family, columns, rows),
        }
    }
    Ok(())
}

fn cell(hyprland: Option<&Hyprland>, family: &[u32], columns: u16, rows: u16) {
    let cell = hyprland.and_then(|hyprland| {
        let window = hyprland.window(family).ok()??;
        window.cell(hyprland.cursor().ok()?, columns, rows)
    });
    say(&Reply::Cell(cell));
}

/// Follows the pointer while the app drags, and takes over where it leaves the window.
fn watch(hyprland: &Hyprland, family: &[u32], lines: &mut Lines, mut files: Vec<PathBuf>) {
    let find = || match hyprland.too_old() {
        Ok(Some(why)) => Err(why),
        Err(error) => Err(error.to_string()),
        Ok(None) => match hyprland.window(family) {
            Ok(Some(window)) => Ok(window),
            Ok(None) => Err("the terminal's window isn't to be found".into()),
            Err(error) => Err(error.to_string()),
        },
    };
    let mut window = match find() {
        Ok(window) => window,
        Err(why) => return say(&Reply::Cannot(why)),
    };
    drag::log(&format!("watching {window:?}"));
    loop {
        match lines.next(Some(Duration::from_millis(8))) {
            // the drag ended inside, or the app is gone
            Ok(Some(Command::End)) | Err(_) => return,
            // another drag: the one watched ended without a word
            Ok(Some(Command::Drag(next))) => {
                files = next;
                window = match find() {
                    Ok(window) => window,
                    Err(why) => return say(&Reply::Cannot(why)),
                };
            }
            Ok(Some(Command::Cell(columns, rows))) => {
                cell(Some(hyprland), family, columns, rows);
            }
            Ok(Some(Command::Edge | Command::Picture { .. })) => {}
            Ok(None) if lines.over => return,
            Ok(None) => {}
        }
        match hyprland.cursor() {
            Ok(at) if !window.contains(at) => break,
            Ok(_) => {}
            Err(error) => return say(&Reply::Cannot(error.to_string())),
        }
    }
    hand_over(&Compositor::Hyprland(hyprland), family, lines, &files);
}

fn hand_over(compositor: &Compositor<'_>, family: &[u32], lines: &mut Lines, files: &[PathBuf]) {
    let hyprland = match compositor {
        Compositor::Hyprland(hyprland) => Some(*hyprland),
        Compositor::Niri | Compositor::Xic => None,
    };
    let pictures = std::mem::take(&mut lines.pictures);
    // whether the app has said nothing of an end since, after giving one that is on its way the time
    // to get here
    let still = || {
        let settled = Instant::now() + SETTLE;
        loop {
            match lines.next(Some(settled.saturating_duration_since(Instant::now()))) {
                Ok(Some(Command::End)) | Err(_) => return false,
                Ok(Some(Command::Cell(columns, rows))) => cell(hyprland, family, columns, rows),
                Ok(Some(_)) => {}
                Ok(None) if lines.over => return false,
                Ok(None) if Instant::now() >= settled => return true,
                Ok(None) => {}
            }
        }
    };
    match drag::drag(compositor, files, pictures, still, || say(&Reply::Taken)) {
        Ok(Some(dropped)) => say(&Reply::Done { dropped }),
        Ok(None) => drag::log("let go before the button was taken over"),
        Err(error) => say(&Reply::Cannot(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_for_the_drag_after_it_and_no_later_one() {
        let picture = Picture { size: (1, 1), shown: (1, 1), hot: (0, 0), pixels: vec![0; 4] };
        let mut lines = Lines::default();
        let said = Command::Picture { refused: false, picture: picture.clone() };
        assert_eq!(lines.hear(said), None);
        assert!(lines.pictures.shown.is_none());
        lines.hear(Command::Drag(Vec::new()));
        assert_eq!(lines.pictures.shown, Some(picture));
        assert!(lines.pictures.refused.is_none());
        lines.hear(Command::Drag(Vec::new()));
        assert!(lines.pictures.shown.is_none());
    }
}
