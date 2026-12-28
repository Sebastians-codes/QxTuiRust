//! Memory that another process sees too: what the terminal hands out, and files for one that
//! reads them by name.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};

use rustix::fs::SealFlags;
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
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the mapping made in `new`; what borrowed from it is gone.
        let _ = unsafe { rustix::mm::munmap(self.start.as_ptr().cast(), self.len) };
    }
}

/// A file in memory only this user can read, for a terminal that is told its path. It goes when
/// this is dropped.
#[derive(Debug)]
pub struct NamedFile {
    path: PathBuf,
    pub memory: Mapped,
}

impl NamedFile {
    pub fn new(len: usize) -> io::Result<Self> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let path = PathBuf::from(format!("/dev/shm/qxtui-{}-{n}", std::process::id()));
        // one of an ended process with the same number
        let _ = std::fs::remove_file(&path);
        let mut how = OpenOptions::new();
        let file = how.read(true).write(true).create_new(true).mode(0o600).open(&path)?;
        let memory = Self::fill(&file, len).inspect_err(|_| {
            let _ = std::fs::remove_file(&path);
        })?;
        Ok(Self { path, memory })
    }

    fn fill(file: &File, len: usize) -> io::Result<Mapped> {
        // room taken now: in a full /dev/shm a write to the mapping would end the process
        let size = u64::try_from(len).map_err(io::Error::other)?;
        rustix::fs::fallocate(file, rustix::fs::FallocateFlags::empty(), 0, size)?;
        Mapped::new(file, len)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for NamedFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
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
        let mut file = NamedFile::new(10).unwrap();
        file.memory.bytes_mut().copy_from_slice(b"0123456789");
        let path = file.path().to_owned();
        assert_eq!(std::fs::read(&path).unwrap(), b"0123456789");
        drop(file);
        assert!(!path.exists());
    }
}
