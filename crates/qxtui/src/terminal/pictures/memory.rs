//! Memory that another process sees too: what the terminal hands out, and files for one that
//! reads them by name.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};
use std::sync::{Arc, Mutex, MutexGuard, Once, PoisonError};

use rustix::fs::{FileType, FlockOperation, Mode, OFlags, SealFlags};
use rustix::io::Errno;
use rustix::mm::{MapFlags, ProtFlags};

/// A file's bytes, mapped to be read and written. This process owns the mapping; the other side
/// only reads.
#[derive(Debug)]
pub struct Mapped {
    start: NonNull<u8>,
    len: usize,
}

// SAFETY: the mapping belongs to this value alone and stays where it is until drop.
unsafe impl Send for Mapped {}
// SAFETY: through a shared reference it is only read.
unsafe impl Sync for Mapped {}

impl Mapped {
    /// The first `len` bytes of memory the terminal made. An error unless it is that long and
    /// sealed to stay so: memory cut short would end this process at the next write.
    pub fn sealed(fd: impl AsFd, len: usize) -> io::Result<Self> {
        let seals = rustix::fs::fcntl_get_seals(&fd)?;
        if !seals.contains(SealFlags::SHRINK) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Self::new(fd, len)
    }

    fn new(fd: impl AsFd, len: usize) -> io::Result<Self> {
        let size = rustix::fs::fstat(&fd)?.st_size;
        if len == 0 || usize::try_from(size).unwrap_or(0) < len {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let access = ProtFlags::READ | ProtFlags::WRITE;
        // SAFETY: a new mapping at an address the kernel picks: no memory in use changes.
        let start = unsafe {
            rustix::mm::mmap(std::ptr::null_mut(), len, access, MapFlags::SHARED, &fd, 0)?
        };
        let start = NonNull::new(start.cast()).ok_or(io::ErrorKind::Other)?;
        Ok(Self { start, len })
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `len` mapped bytes this value owns, which cannot be cut short; the other side
        // does not write to them.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.len) }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `bytes`, and borrowed exclusively.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.len) }
    }

    /// The same as whole numbers of four bytes.
    pub fn numbers(&self) -> &[u32] {
        // SAFETY: as in `bytes`; a mapping begins on a page, and any four bytes are a number.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr().cast(), self.len / 4) }
    }

    pub fn numbers_mut(&mut self) -> &mut [u32] {
        // SAFETY: as in `numbers`, and borrowed exclusively.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr().cast(), self.len / 4) }
    }

    /// Writes which frame lies here into the first eight bytes, where the other side looks before
    /// and after it reads. 0 is on its way before anything written later, any other number only
    /// once all that was written earlier is.
    ///
    /// # Panics
    /// When the memory is shorter than that.
    pub fn set_frame(&mut self, frame: u64) {
        assert!(self.len >= 8);
        // SAFETY: the first eight bytes, at the start of a page and borrowed exclusively; the
        // other side only reads them.
        let number = unsafe { AtomicU64::from_ptr(self.start.as_ptr().cast()) };
        if frame == 0 {
            number.store(0, Ordering::Relaxed);
            fence(Ordering::Release);
        } else {
            number.store(frame, Ordering::Release);
        }
    }

    /// Which frame lies here, as the other side reads it before and after the rest.
    #[cfg(test)]
    pub fn frame(&self) -> u64 {
        assert!(self.len >= 8);
        fence(Ordering::Acquire);
        // SAFETY: as in `set_frame`; it is only read.
        unsafe { AtomicU64::from_ptr(self.start.as_ptr().cast()) }.load(Ordering::Acquire)
    }

    /// Writes where the cursor stands, if it shows, into the eight bytes behind the frame's
    /// number, all of them at once: for whoever reads the screen without being told of frames.
    ///
    /// # Panics
    /// When the memory is shorter than that.
    pub fn set_cursor(&mut self, cursor: Option<(u16, u16)>) {
        assert!(self.len >= 16);
        let value = cursor.map_or(0, |(x, y)| u64::from(x) | u64::from(y) << 16 | 1 << 32);
        // SAFETY: as in `set_frame`, eight bytes further on.
        let place = unsafe { AtomicU64::from_ptr(self.start.as_ptr().add(8).cast()) };
        place.store(value, Ordering::Relaxed);
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`; what borrowed from it is gone.
        let _ = unsafe { rustix::mm::munmap(self.start.as_ptr().cast(), self.len) };
    }
}

/// Where the files lie, and how their names begin. Every file of this name is locked by the
/// program that made it for as long as that runs, which is what [`sweep`] goes by.
const FOLDER: &str = "/dev/shm";
const NAME: &str = "qxtui-picture-";

/// The files one screen's pictures lie in. At the end of an app one may be in the hands of a
/// thread that never comes to drop it, so [`Files::close`] takes all their names away.
#[derive(Clone, Debug, Default)]
pub struct Files(Arc<Mutex<Names>>);

#[derive(Debug, Default)]
struct Names {
    closed: bool,
    paths: Vec<PathBuf>,
}

/// A file in memory only this user can read, for a terminal that is told its path. It goes when
/// this is dropped.
#[derive(Debug)]
pub struct NamedFile {
    of: Files,
    path: PathBuf,
    pub memory: Mapped,
    /// Holds the lock that says this program still runs.
    _locked: File,
}

impl Files {
    fn names(&self) -> MutexGuard<'_, Names> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn make(&self, len: usize) -> io::Result<NamedFile> {
        static SWEPT: Once = Once::new();
        SWEPT.call_once(sweep);
        let (path, file) = self.open()?;
        let memory = fill(&file, len).inspect_err(|_| self.remove(&path))?;
        Ok(NamedFile { of: self.clone(), path, memory, _locked: file })
    }

    fn open(&self) -> io::Result<(PathBuf, File)> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        // held while the file comes to be, or it could do so right after a `close`
        let mut names = self.names();
        if names.closed {
            return Err(io::ErrorKind::NotConnected.into());
        }
        loop {
            let n = COUNT.fetch_add(1, Ordering::Relaxed);
            let path = Path::new(FOLDER).join(format!("{NAME}{}-{n}", std::process::id()));
            let mut how = OpenOptions::new();
            match how.read(true).write(true).create_new(true).mode(0o600).open(&path) {
                Ok(file) if lock(&file)? => {
                    names.paths.push(path.clone());
                    return Ok((path, file));
                }
                // another program swept it before it was locked
                Ok(_) => {}
                // a program with the same number, ended or in another container
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
    }

    fn remove(&self, path: &Path) {
        let mut names = self.names();
        if let Some(at) = names.paths.iter().position(|its| its == path) {
            let _ = std::fs::remove_file(path);
            names.paths.swap_remove(at);
        }
    }

    /// Takes the names of all files away; what still holds one can go on using it. No more
    /// are made.
    pub fn close(&self) {
        let mut names = self.names();
        names.closed = true;
        for path in names.paths.drain(..) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Locks a file that still has its name. False when another program holds it or took the name.
fn lock(file: impl AsFd) -> io::Result<bool> {
    match rustix::fs::flock(&file, FlockOperation::NonBlockingLockExclusive) {
        // looked at under the lock: from here on nobody else takes the name away
        Ok(()) => Ok(rustix::fs::fstat(&file)?.st_nlink > 0),
        Err(Errno::WOULDBLOCK) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Takes away the files of programs that a signal ended: the kernel let go of their locks.
fn sweep() {
    let Ok(all) = std::fs::read_dir(FOLDER) else { return };
    for entry in all.flatten() {
        if entry.file_name().as_bytes().starts_with(NAME.as_bytes()) {
            let _ = take_away_if_left(&entry.path());
        }
    }
}

fn take_away_if_left(path: &Path) -> io::Result<()> {
    // anyone may put anything there: a link is not followed, a pipe not waited for
    let how = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let file = rustix::fs::open(path, how, Mode::empty())?;
    let about = rustix::fs::fstat(&file)?;
    let ours = about.st_uid == rustix::process::geteuid().as_raw()
        && FileType::from_raw_mode(about.st_mode) == FileType::RegularFile;
    if ours && lock(&file)? { std::fs::remove_file(path) } else { Ok(()) }
}

fn fill(file: &File, len: usize) -> io::Result<Mapped> {
    // room taken now: in a full /dev/shm a write to the mapping would end the process
    let size = u64::try_from(len).map_err(io::Error::other)?;
    rustix::fs::fallocate(file, rustix::fs::FallocateFlags::empty(), 0, size)?;
    Mapped::new(file, len)
}

impl NamedFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for NamedFile {
    fn drop(&mut self) {
        self.of.remove(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::fs::MemfdFlags;

    fn memfd(len: u64) -> std::os::fd::OwnedFd {
        let fd = rustix::fs::memfd_create("test", MemfdFlags::ALLOW_SEALING).unwrap();
        rustix::fs::ftruncate(&fd, len).unwrap();
        fd
    }

    #[test]
    fn memory_that_could_be_cut_short_is_not_taken() {
        let fd = memfd(4096);
        assert!(Mapped::sealed(&fd, 4096).is_err());
        rustix::fs::fcntl_add_seals(&fd, SealFlags::SHRINK).unwrap();
        assert!(Mapped::sealed(&fd, 4097).is_err());
        assert!(Mapped::sealed(&fd, 0).is_err());
        let mut a = Mapped::sealed(&fd, 4096).unwrap();
        let b = Mapped::sealed(&fd, 4096).unwrap();
        a.bytes_mut()[4095] = 7;
        assert_eq!(b.bytes()[4095], 7);
    }

    #[test]
    fn a_named_file_is_there_as_long_as_it_is_held() {
        let mut file = Files::default().make(10).unwrap();
        file.memory.bytes_mut().copy_from_slice(b"0123456789");
        let path = file.path().to_owned();
        assert_eq!(std::fs::read(&path).unwrap(), b"0123456789");
        drop(file);
        assert!(!path.exists());
    }

    #[test]
    fn no_name_outlives_the_close() {
        let files = Files::default();
        let mut held = files.make(10).unwrap();
        files.close();
        assert!(!held.path().exists());
        held.memory.bytes_mut().fill(1);
        assert!(files.make(10).is_err());

        // a later file by that name is another one's
        let path = held.path().to_owned();
        let other = File::create(&path).unwrap();
        assert!(lock(&other).unwrap());
        drop(held);
        assert!(path.exists());
        std::fs::remove_file(path).unwrap();
    }

    const HOLDER: &str = "QXTUI_TEST_HOLDS_A_FILE";

    /// Nothing by itself: the program the next test ends.
    #[test]
    fn a_program_that_holds_a_file() {
        if std::env::var_os(HOLDER).is_some() {
            let file = Files::default().make(10).unwrap();
            eprintln!("{}", file.path().display());
            std::thread::sleep(std::time::Duration::from_secs(60));
        }
    }

    #[test]
    fn a_killed_programs_file_is_swept_and_a_running_ones_is_not() {
        use std::io::BufRead;
        let mut program = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "--nocapture"])
            .arg("terminal::pictures::memory::tests::a_program_that_holds_a_file")
            .env(HOLDER, "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut said = io::BufReader::new(program.stderr.take().unwrap()).lines();
        let path = said.find_map(|l| l.ok().filter(|l| l.starts_with(FOLDER))).unwrap();
        let ours = Files::default().make(10).unwrap();
        sweep();
        assert!(Path::new(&path).exists());
        assert!(ours.path().exists());
        program.kill().unwrap();
        program.wait().unwrap();
        // (whoever else runs these tests may have done it by now)
        sweep();
        assert!(!Path::new(&path).exists());
        assert!(ours.path().exists());
    }

    #[test]
    fn only_a_file_of_that_name_is_swept() {
        let id = std::process::id();
        let link = format!("{FOLDER}/{NAME}{id}-link");
        let old = format!("{FOLDER}/qxtui-{id}-0");
        std::fs::write(&old, b"in use, by a program that locks nothing").unwrap();
        std::os::unix::fs::symlink(&old, &link).unwrap();
        sweep();
        let left = [&old, &link].map(|p| std::fs::symlink_metadata(p).is_ok());
        for path in [&old, &link] {
            let _ = std::fs::remove_file(path);
        }
        assert_eq!(left, [true, true]);
    }

    #[test]
    fn a_file_swept_before_it_was_locked_is_not_used() {
        let path = format!("{FOLDER}/{NAME}{}-early", std::process::id());
        let made = File::create(&path).unwrap();
        take_away_if_left(Path::new(&path)).unwrap();
        assert!(!Path::new(&path).exists());
        assert!(!lock(&made).unwrap());
    }
}
