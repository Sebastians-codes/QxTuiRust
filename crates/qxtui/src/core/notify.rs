//! Notices on the desktop, for what ends while the person looks at another window. Best
//! effort: where there is no tool or no session, nothing happens.

use std::env;
use std::ffi::OsString;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::clipboard::{Platform, find, finish};

/// How long a tool may take before it is ended.
const PATIENCE: Duration = Duration::from_secs(2);

/// Shows notices with the system's own tool, without waiting for it.
pub struct Notifier {
    platform: Platform,
    path: OsString,
    /// While one is being shown, further ones are dropped: a storm of notices must not be a
    /// storm of processes.
    busy: Arc<AtomicBool>,
}

impl Notifier {
    /// The session this process is in.
    pub fn from_env() -> Self {
        let platform = if cfg!(target_os = "macos") { Platform::MacOs } else { Platform::Linux };
        Self::new(platform, |name| env::var_os(name))
    }

    /// The session that `env` describes.
    pub fn new(platform: Platform, env: impl Fn(&str) -> Option<OsString>) -> Self {
        Self { platform, path: env("PATH").unwrap_or_default(), busy: Arc::default() }
    }

    pub fn send(&mut self, title: &str, body: &str) {
        if self.busy.load(Ordering::Acquire) {
            return;
        }
        let Some(mut command) = self.command(title, body) else { return };
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        self.busy.store(true, Ordering::Release);
        let busy = self.busy.clone();
        let started = thread::Builder::new().spawn(move || {
            if let Ok(child) = command.spawn() {
                finish(child, Instant::now(), PATIENCE);
            }
            busy.store(false, Ordering::Release);
        });
        if started.is_err() {
            self.busy.store(false, Ordering::Release);
        }
    }

    fn command(&self, title: &str, body: &str) -> Option<Command> {
        match self.platform {
            Platform::Linux => {
                let mut command = Command::new(find(&self.path, "notify-send")?);
                command.args(["--app-name", "qxtui", "--", title, body]);
                Some(command)
            }
            Platform::MacOs => {
                let mut command = Command::new(find(&self.path, "osascript")?);
                let script = format!(
                    "display notification \"{}\" with title \"{}\"",
                    quoted(body),
                    quoted(title)
                );
                command.args(["-e", &script]);
                Some(command)
            }
        }
    }
}

/// For the inside of an AppleScript string.
fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests;
