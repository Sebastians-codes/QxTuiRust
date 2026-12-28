//! Reaching the clipboard: the OSC 52 sequence, which travels over SSH and which most
//! terminals take, and the system's tools for those that do not.

use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// How long a tool may take before it is ended.
const PATIENCE: Duration = Duration::from_secs(3);
/// How often a running tool is looked at.
const LOOK: Duration = Duration::from_millis(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Linux,
    MacOs,
}

/// A program and what it is run with.
pub type Tool = (&'static str, &'static [&'static str]);
/// [`copy_tool`] or [`read_tool`], asking for the programs through a reference.
type Choose = fn(Platform, bool, bool, &dyn Fn(&str) -> bool) -> Option<Tool>;

/// The program that puts its input on the clipboard: `wayland` and `display` say which
/// sessions there are, `has` which programs.
pub fn copy_tool(
    platform: Platform,
    wayland: bool,
    display: bool,
    has: impl Fn(&str) -> bool,
) -> Option<Tool> {
    match platform {
        Platform::MacOs => has("pbcopy").then_some(("pbcopy", &[])),
        Platform::Linux if wayland && has("wl-copy") => Some(("wl-copy", &[])),
        Platform::Linux if display && has("xclip") => Some(("xclip", &["-selection", "clipboard"])),
        Platform::Linux if display && has("xsel") => Some(("xsel", &["--clipboard", "--input"])),
        Platform::Linux => None,
    }
}

/// The program that writes the clipboard's text out, as [`copy_tool`] chooses.
pub fn read_tool(
    platform: Platform,
    wayland: bool,
    display: bool,
    has: impl Fn(&str) -> bool,
) -> Option<Tool> {
    match platform {
        Platform::MacOs => has("pbpaste").then_some(("pbpaste", &[])),
        Platform::Linux if wayland && has("wl-paste") => Some(("wl-paste", &["--no-newline"])),
        Platform::Linux if display && has("xclip") => {
            Some(("xclip", &["-selection", "clipboard", "-o"]))
        }
        Platform::Linux if display && has("xsel") => Some(("xsel", &["--clipboard", "--output"])),
        Platform::Linux => None,
    }
}

/// Appends the "set clipboard" sequence with `bytes` in base64.
pub fn osc52(out: &mut Vec<u8>, bytes: &[u8]) {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.extend_from_slice(b"\x1b]52;c;");
    for chunk in bytes.chunks(3) {
        let mut three = [0; 3];
        three[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, three[0], three[1], three[2]]);
        // n bytes make n + 1 digits, the rest of the four is padding
        for digit in 0..4 {
            out.push(if digit <= chunk.len() {
                DIGITS[(bits >> (18 - 6 * digit)) as usize & 63]
            } else {
                b'='
            });
        }
    }
    out.push(0x07);
}

/// The clipboard of this computer's session, reached through its tools. Best effort: where
/// there is none, or it fails, nothing happens.
pub struct System {
    platform: Platform,
    wayland: bool,
    display: bool,
    path: OsString,
    /// The thread that copies, one text after the other, and the word that it is done.
    copier: Option<(Sender<String>, Receiver<()>)>,
}

impl System {
    /// The session this process is in.
    pub fn from_env() -> Self {
        let platform = if cfg!(target_os = "macos") { Platform::MacOs } else { Platform::Linux };
        Self::new(platform, |name| env::var_os(name))
    }

    /// The session that `env` describes.
    pub fn new(platform: Platform, env: impl Fn(&str) -> Option<OsString>) -> Self {
        let set = |name| env(name).is_some_and(|value| !value.is_empty());
        Self {
            platform,
            wayland: set("WAYLAND_DISPLAY"),
            display: set("DISPLAY"),
            path: env("PATH").unwrap_or_default(),
            copier: None,
        }
    }

    /// The tool `choose` picks among those on the path, ready to run.
    fn command(&self, choose: Choose) -> Option<Command> {
        let has = |name: &str| find(&self.path, name).is_some();
        let (name, args) = choose(self.platform, self.wayland, self.display, &has)?;
        let mut command = Command::new(find(&self.path, name)?);
        command.args(args).stderr(Stdio::null());
        Some(command)
    }

    /// Hands `text` to the copying tool without waiting for it.
    pub fn copy(&mut self, text: &str) {
        if self.copier.is_none() {
            let Some(command) = self.command(|p, w, d, has| copy_tool(p, w, d, has)) else {
                return;
            };
            self.copier = copier(command);
        }
        if let Some((texts, _)) = &self.copier {
            // fails only if the thread is gone, and with it any way to copy
            _ = texts.send(text.to_owned());
        }
    }

    /// The clipboard's text; `None` when no tool can read it or it takes too long.
    pub fn read(&self) -> Option<String> {
        let mut command = self.command(|p, w, d, has| read_tool(p, w, d, has))?;
        let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?;
        let mut stdout = child.stdout.take()?;
        let (answer, answered) = mpsc::channel();
        thread::Builder::new()
            .spawn(move || {
                let mut text = Vec::new();
                if stdout.read_to_end(&mut text).is_ok() {
                    _ = answer.send(text);
                }
            })
            .ok()?;
        let started = Instant::now();
        let text = answered.recv_timeout(PATIENCE).ok();
        finish(child, started, PATIENCE);
        text.map(|text| String::from_utf8_lossy(&text).into_owned())
    }
}

impl Drop for System {
    /// A text just copied still reaches its tool when the app ends right after.
    fn drop(&mut self) {
        if let Some((texts, done)) = self.copier.take() {
            drop(texts);
            _ = done.recv_timeout(PATIENCE);
        }
    }
}

fn copier(mut command: Command) -> Option<(Sender<String>, Receiver<()>)> {
    let (texts, waiting) = mpsc::channel::<String>();
    let (done, finished) = mpsc::channel();
    command.stdin(Stdio::piped()).stdout(Stdio::null());
    thread::Builder::new()
        .spawn(move || {
            while let Ok(mut text) = waiting.recv() {
                // only the last of those that piled up is wanted
                while let Ok(newer) = waiting.try_recv() {
                    text = newer;
                }
                let Ok(mut child) = command.spawn() else { continue };
                let started = Instant::now();
                let written = child.stdin.take().and_then(|stdin| feed(stdin, text));
                finish(child, started, PATIENCE);
                // what the tool left running may still be reading
                if let Some(written) = written {
                    _ = written.recv_timeout(PATIENCE.saturating_sub(started.elapsed()));
                }
            }
            _ = done.send(());
        })
        .ok()?;
    Some((texts, finished))
}

/// Writes `text` from a thread of its own, so that a tool which does not read cannot outlast
/// its time. The thread is never joined: the pipe may be held open by what the tool started.
fn feed(mut stdin: ChildStdin, text: String) -> Option<Receiver<()>> {
    let (done, written) = mpsc::channel();
    thread::Builder::new()
        .spawn(move || {
            // a tool that ends early has failed, and there is nothing to do about it
            _ = stdin.write_all(text.as_bytes());
            _ = done.send(());
        })
        .ok()?;
    Some(written)
}

/// The program of that name on `path`. An empty entry there is not the current folder.
pub(super) fn find(path: &OsStr, name: &str) -> Option<PathBuf> {
    env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| dir.join(name))
        .find(|file| file.is_file())
}

/// Waits for `child` until it has had `patience` since `started`, then ends it.
pub(super) fn finish(mut child: Child, started: Instant, patience: Duration) {
    while matches!(child.try_wait(), Ok(None)) {
        if started.elapsed() >= patience {
            _ = child.kill();
            _ = child.wait();
            return;
        }
        thread::sleep(LOOK);
    }
}

#[cfg(test)]
mod tests;
