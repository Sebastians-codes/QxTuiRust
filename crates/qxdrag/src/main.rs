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
use std::time::Duration;

use qxdrag::{Command, Reply};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::drag::Compositor;
use crate::hyprland::Hyprland;

const NEITHER: &str = "dragging out needs Hyprland or niri";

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
    match Hyprland::running() {
        Some(hyprland) => {
            hyprland.cursor()?;
            println!("Hyprland");
        }
        None if niri() => println!("niri"),
        None => return Err(io::Error::other(NEITHER)),
    }
    Ok(())
}

fn once(files: Vec<PathBuf>) -> io::Result<()> {
    let files = files.iter().map(std::path::absolute).collect::<io::Result<Vec<_>>>()?;
    let hyprland = Hyprland::running();
    let compositor = match &hyprland {
        Some(hyprland) => Compositor::Hyprland(hyprland),
        None if niri() => Compositor::Niri,
        None => return Err(io::Error::other(NEITHER)),
    };
    match drag::drag(&compositor, &files, || {})? {
        true => Ok(()),
        false => Err(io::Error::other("nothing took the files")),
    }
}

/// The app's lines, read without ever waiting longer than asked.
#[derive(Default)]
struct Lines {
    read: Vec<u8>,
    over: bool,
}

impl Lines {
    /// The next command, or `None` if none came within `wait` (for ever without one).
    fn next(&mut self, wait: Option<Duration>) -> io::Result<Option<Command>> {
        loop {
            while let Some(end) = self.read.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.read.drain(..=end).collect();
                let command = std::str::from_utf8(&line[..end]).ok().and_then(Command::parse);
                if command.is_some() {
                    return Ok(command);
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
            let mut bytes = [0; 4096];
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
    let hyprland = Hyprland::running();
    let family = hyprland::family();
    let mut lines = Lines::default();
    // where the compositor doesn't say where the pointer is, the files wait for the app to
    let mut held: Option<Vec<PathBuf>> = None;
    say(&Reply::Ready);
    while let Some(command) = lines.next(None)? {
        match command {
            Command::Drag(files) => match &hyprland {
                Some(hyprland) => watch(hyprland, &family, &mut lines, files),
                None if niri() => held = Some(files),
                None => say(&Reply::Cannot(NEITHER.into())),
            },
            Command::Edge => {
                if let Some(files) = held.take() {
                    hand_over(&Compositor::Niri, &files);
                }
            }
            Command::End => held = None,
            Command::Cell(columns, rows) => {
                let cell = hyprland.as_ref().and_then(|hyprland| {
                    let window = hyprland.window(&family).ok()??;
                    window.cell(hyprland.cursor().ok()?, columns, rows)
                });
                say(&Reply::Cell(cell));
            }
        }
    }
    Ok(())
}

/// Follows the pointer while the app drags, and takes over where it leaves the window.
fn watch(hyprland: &Hyprland, family: &[u32], lines: &mut Lines, files: Vec<PathBuf>) {
    let window = match hyprland.window(family) {
        Ok(Some(window)) => window,
        Ok(None) => return say(&Reply::Cannot("the terminal's window isn't to be found".into())),
        Err(error) => return say(&Reply::Cannot(error.to_string())),
    };
    drag::log(&format!("watching {window:?}"));
    loop {
        match lines.next(Some(Duration::from_millis(8))) {
            // the drag ended inside, or the app is gone
            Ok(Some(Command::End)) | Err(_) => return,
            Ok(Some(_)) => {}
            Ok(None) if lines.over => return,
            Ok(None) => {}
        }
        match hyprland.cursor() {
            Ok(at) if !window.contains(at) => break,
            Ok(_) => {}
            Err(error) => return say(&Reply::Cannot(error.to_string())),
        }
    }
    hand_over(&Compositor::Hyprland(hyprland), &files);
}

fn hand_over(compositor: &Compositor<'_>, files: &[PathBuf]) {
    match drag::drag(compositor, files, || say(&Reply::Taken)) {
        Ok(dropped) => say(&Reply::Done { dropped }),
        Err(error) => say(&Reply::Cannot(error.to_string())),
    }
}
