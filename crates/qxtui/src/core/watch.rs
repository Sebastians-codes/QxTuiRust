//! Watches a folder and all under it, and says once that something changed when the changes
//! have been over for a while: one word for the thousand files of a checkout.

use std::io;
use std::path::Path;
use std::time::Duration;

/// Watches until it is dropped. It has a thread of its own, which sleeps until the system
/// has something to say.
///
/// An app stays live with `changed` posting a message:
///
/// ```ignore
/// let sender = ui.sender();
/// let watcher = FileWatcher::new(dir, quiet, |_| true, move || sender.post(Msg::Changed))?;
/// ```
///
/// Only on Linux; elsewhere it cannot be made.
pub struct FileWatcher {
    #[cfg(target_os = "linux")]
    _thread: linux::Running,
}

impl FileWatcher {
    /// Calls `changed`, on the watcher's thread, `quiet` after the last of a run of changes
    /// under `path` whose own path `include` passes. All folders are watched, also those
    /// `include` refuses, and those made later; links are not followed.
    ///
    /// A repository wants a filter: `git status` rewrites `.git/index`, and a watcher that
    /// asks for the status on each change would set itself off for ever.
    pub fn new(
        path: impl AsRef<Path>,
        quiet: Duration,
        include: impl Fn(&Path) -> bool + Send + 'static,
        changed: impl FnMut() + Send + 'static,
    ) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        return linux::watch(path.as_ref(), quiet, Box::new(include), Box::new(changed))
            .map(|thread| Self { _thread: thread });
        #[cfg(not(target_os = "linux"))]
        {
            let _ = (path.as_ref(), quiet, include, changed);
            Err(io::ErrorKind::Unsupported.into())
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::ffi::OsStr;
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::fd::{AsFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::thread::{self, JoinHandle};
    use std::time::{Duration, Instant};

    use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
    use rustix::io::Errno;

    use crate::terminal::{Wake, Waker, restore};

    type Include = Box<dyn Fn(&Path) -> bool + Send>;
    type Changed = Box<dyn FnMut() + Send>;

    /// The thread; dropping it stops it.
    pub struct Running {
        stop: Waker,
        thread: Option<JoinHandle<()>>,
    }

    impl Drop for Running {
        fn drop(&mut self) {
            self.stop.wake();
            if let Some(thread) = self.thread.take() {
                // its panic has been reported by the hook
                let _ = thread.join();
            }
        }
    }

    struct Tree {
        queue: OwnedFd,
        /// The folder each watch is on.
        folders: HashMap<i32, PathBuf>,
        include: Include,
    }

    pub fn watch(
        root: &Path,
        quiet: Duration,
        include: Include,
        changed: Changed,
    ) -> io::Result<Running> {
        let queue = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
        let mut tree = Tree { queue, folders: HashMap::new(), include };
        // before this returns, so that nothing done from here on goes unseen
        tree.folder(root)?;
        tree.under(root);
        let wake = Wake::new()?;
        let stop = wake.waker();
        let root = root.to_owned();
        let thread = thread::Builder::new()
            .name("qxtui watch".into())
            // a callback that panics ends the watching, not the terminals' session
            .spawn(move || restore::catching(|| tree.run(&root, quiet, &wake, changed)))?;
        Ok(Running { stop, thread: Some(thread) })
    }

    impl Tree {
        fn run(&mut self, root: &Path, quiet: Duration, stop: &Wake, mut changed: Changed) {
            let mut due: Option<Instant> = None;
            let mut room = [MaybeUninit::uninit(); 4096];
            loop {
                let limit = due.map(|due| due.saturating_duration_since(Instant::now()));
                let ready = Wake::readable(&[stop.fd(), self.queue.as_fd()], limit);
                if ready.contains(&0) {
                    return;
                }
                if ready.contains(&1) && self.read(root, &mut room) {
                    due = Instant::now().checked_add(quiet);
                }
                if due.is_some_and(|due| Instant::now() >= due) {
                    due = None;
                    changed();
                }
            }
        }

        /// Takes what is queued; `true` when any of it counts.
        fn read(&mut self, root: &Path, room: &mut [MaybeUninit<u8>]) -> bool {
            let mut counts = false;
            let mut arrived = Vec::new();
            let mut lost = false;
            {
                let mut events = inotify::Reader::new(&self.queue, room);
                loop {
                    let event = match events.next() {
                        Ok(event) => event,
                        Err(Errno::INTR) => continue,
                        Err(_) => break,
                    };
                    let flags = event.events();
                    if flags.contains(ReadFlags::QUEUE_OVERFLOW) {
                        lost = true;
                        continue;
                    }
                    if flags.contains(ReadFlags::IGNORED) {
                        self.folders.remove(&event.wd());
                        continue;
                    }
                    let Some(folder) = self.folders.get(&event.wd()) else { continue };
                    let path = match event.file_name() {
                        Some(name) => folder.join(OsStr::from_bytes(name.to_bytes())),
                        None => folder.clone(),
                    };
                    counts |= (self.include)(&path);
                    if flags.contains(ReadFlags::ISDIR) {
                        if flags.intersects(ReadFlags::CREATE | ReadFlags::MOVED_TO) {
                            arrived.push((path, true));
                        } else if flags.contains(ReadFlags::MOVED_FROM) {
                            arrived.push((path, false));
                        }
                    }
                }
            }
            // in the order they happened: a folder renamed leaves and then arrives
            for (path, came) in arrived {
                if came {
                    // what was made in it before the watch was
                    if self.folder(&path).is_ok() {
                        counts |= self.under(&path);
                    }
                } else {
                    self.forget(&path);
                }
            }
            // details are lost, but not that something changed
            if lost {
                self.under(root);
                counts = true;
            }
            counts
        }

        fn folder(&mut self, path: &Path) -> io::Result<()> {
            let what = WatchFlags::CREATE
                | WatchFlags::DELETE
                | WatchFlags::MOVED_FROM
                | WatchFlags::MOVED_TO
                | WatchFlags::MODIFY
                | WatchFlags::ATTRIB
                | WatchFlags::ONLYDIR;
            let watch = inotify::add_watch(&self.queue, path, what)?;
            self.folders.insert(watch, path.to_owned());
            Ok(())
        }

        /// Watches the folders under `path`; `true` when anything there counts. What cannot
        /// be read or watched is left out.
        fn under(&mut self, path: &Path) -> bool {
            let mut counts = false;
            let mut left = vec![path.to_owned()];
            while let Some(folder) = left.pop() {
                let Ok(entries) = std::fs::read_dir(&folder) else { continue };
                for entry in entries.flatten() {
                    let path = entry.path();
                    counts |= (self.include)(&path);
                    // of the entry itself, not of what a link points to
                    if entry.file_type().is_ok_and(|kind| kind.is_dir())
                        && self.folder(&path).is_ok()
                    {
                        left.push(path);
                    }
                }
            }
            counts
        }

        /// Stops watching `path` and under it: it moved, and may be anywhere.
        fn forget(&mut self, path: &Path) {
            let queue = &self.queue;
            self.folders.retain(|&watch, folder| {
                let gone = folder.starts_with(path);
                if gone {
                    // gone already if the folder was also deleted
                    let _ = inotify::remove_watch(queue, watch);
                }
                !gone
            });
        }
    }
}
