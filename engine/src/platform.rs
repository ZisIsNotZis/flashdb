//! Native file operations whose Unix and Windows contracts differ.
//!
//! Tile and manifest handles use offsets exclusively. Windows' offset operations
//! also move the synchronous handle cursor, so a WAL reader must first obtain an
//! independent file object; duplicating a handle does not isolate its cursor.

use std::fs::File;
use std::io;
use std::path::Path;

#[cfg(unix)]
pub(crate) use std::os::unix::fs::FileExt as OffsetIo;

#[cfg(windows)]
pub(crate) trait OffsetIo {
    fn read_at(&self, bytes: &mut [u8], offset: u64) -> io::Result<usize>;
    fn write_at(&self, bytes: &[u8], offset: u64) -> io::Result<usize>;

    fn read_exact_at(&self, mut bytes: &mut [u8], mut offset: u64) -> io::Result<()> {
        while !bytes.is_empty() {
            match self.read_at(bytes, offset) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
                Ok(n) => {
                    offset = offset
                        .checked_add(n as u64)
                        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
                    bytes = &mut bytes[n..];
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn write_all_at(&self, mut bytes: &[u8], mut offset: u64) -> io::Result<()> {
        while !bytes.is_empty() {
            match self.write_at(bytes, offset) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::WriteZero)),
                Ok(n) => {
                    offset = offset
                        .checked_add(n as u64)
                        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
                    bytes = &bytes[n..];
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
impl OffsetIo for File {
    fn read_at(&self, bytes: &mut [u8], offset: u64) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_read(self, bytes, offset)
    }

    fn write_at(&self, bytes: &[u8], offset: u64) -> io::Result<usize> {
        std::os::windows::fs::FileExt::seek_write(self, bytes, offset)
    }
}

/// Flush the directory handle, propagating unsupported/access/I/O errors.
/// Windows needs a writable directory handle opened with BACKUP_SEMANTICS.
/// A successful API flush is not a physical power-loss proof on either host.
pub fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let directory = File::open(path)?;
    #[cfg(windows)]
    let directory = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(0x0200_0000)
            .open(path)?
    };
    directory.sync_all()
}

/// Hold the single-writer lease for a catalog-backed Database. The lock file
/// remains on disk; the operating-system lease ends when its File is dropped.
pub fn lock_directory(path: &Path) -> io::Result<File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let file = options.open(path.join(".flashdb.lock"))?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        extern "C" {
            fn flock(fd: i32, operation: i32) -> i32;
        }
        // SAFETY: the fd remains live; LOCK_EX | LOCK_NB is a nonblocking lease.
        if unsafe { flock(file.as_raw_fd(), 2 | 4) } != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(file)
}

/// Reopen the existing object, not its path (which rotation may have retired).
/// The returned Windows file has its own cursor, unlike `File::try_clone`.
#[cfg(windows)]
pub(crate) fn independent_reader(file: &File) -> io::Result<File> {
    use std::ffi::c_void;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    #[link(name = "kernel32")]
    extern "system" {
        fn ReOpenFile(file: *mut c_void, access: u32, share: u32, flags: u32) -> *mut c_void;
    }
    // SAFETY: the borrowed file owns a live handle throughout the call. GENERIC_READ
    // and all three sharing flags preserve concurrent appends and retirement.
    let handle = unsafe { ReOpenFile(file.as_raw_handle(), 0x8000_0000, 7, 0) };
    if handle as isize == -1 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: ReOpenFile returned a new owned handle, released exactly once by File.
    Ok(unsafe { File::from_raw_handle(handle) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_flush_rejects_absent_path() {
        let absent = std::env::temp_dir().join(format!("flashdb-no-dir-{}", std::process::id()));
        assert!(!absent.exists());
        assert!(sync_directory(&absent).is_err());
    }

    #[test]
    fn directory_flush_uses_a_real_handle() {
        let path = std::env::temp_dir().join(format!("flashdb-dir-sync-{}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        sync_directory(&path).unwrap();
        std::fs::remove_dir(&path).unwrap();
    }
}

/// Fresh creation, rather than PID naming, is the isolation boundary: Windows
/// reuses process IDs and old failed tests may leave their directory behind.
#[cfg(test)]
pub(crate) fn test_directory(label: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    loop {
        let path = std::env::temp_dir().join(format!("flashdb-{label}-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        match std::fs::create_dir(&path) {
            Ok(()) => return path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("cannot create isolated test directory: {error}"),
        }
    }
}
