use std::io::{BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::{Reply, Script};

/// The running oracle. One process answers any number of scripts.
pub struct Oracle {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
}

impl Oracle {
    /// Where `make oracle` puts it.
    pub fn program() -> PathBuf {
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../parity/.out/QxTui.Tests"))
    }

    /// # Panics
    /// When it isn't built: a parity test that can't compare must not pass.
    pub fn start() -> Self {
        let mut child = Command::new(Self::program())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the oracle isn't built: run `make oracle` (needs dotnet)");
        let to = child.stdin.take().expect("piped");
        let from = BufReader::new(child.stdout.take().expect("piped"));
        Self { child, to, from }
    }

    pub fn ask(&mut self, script: &Script) -> Reply {
        let request = script.request();
        let head = u32::try_from(request.len()).expect("a script under 4 GB").to_le_bytes();
        self.to
            .write_all(&head)
            .and_then(|()| self.to.write_all(&request))
            .expect("the oracle reads");
        let n = self.u32();
        (0..n)
            .map(|_| {
                let mut part = vec![0; self.u32() as usize];
                self.from.read_exact(&mut part).expect("a whole reply");
                part
            })
            .collect()
    }

    fn u32(&mut self) -> u32 {
        let mut b = [0; 4];
        self.from.read_exact(&mut b).expect("the oracle answers (its stderr says why not)");
        u32::from_le_bytes(b)
    }
}

impl Drop for Oracle {
    fn drop(&mut self) {
        _ = self.child.kill();
        _ = self.child.wait();
    }
}
