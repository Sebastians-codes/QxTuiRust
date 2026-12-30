//! The app's side: the helper kept running, so that a drag costs one line instead of a start.

use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{ChildStdin, Command as Program, Stdio};
use std::thread;

use crate::{Command, Reply};

/// The end of its input ends the helper, once a drag under way is over: dropping this waits for
/// neither.
pub struct Helper {
    said: ChildStdin,
}

impl Helper {
    /// Starts `program --serve`. `heard` gets every reply, on a thread of the helper's own.
    pub fn start(
        program: &Path,
        mut heard: impl FnMut(Reply) + Send + 'static,
    ) -> io::Result<Self> {
        let mut child = Program::new(program)
            .arg("--serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let (Some(said), Some(out)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(io::Error::other("the helper has no pipes"));
        };
        thread::Builder::new().name("qxdrag".into()).spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(reply) = Reply::parse(&line) {
                    heard(reply);
                }
            }
            let _ = child.wait();
        })?;
        Ok(Self { said })
    }

    pub fn say(&mut self, command: &Command) -> io::Result<()> {
        writeln!(self.said, "{}", command.line())?;
        self.said.flush()
    }
}
