//! Real files. POSIX hosts expose the original inode metadata. Windows
//! substitutes its stable creation time and last write time.
use std::{io, path::Path};

pub use std::fs::*;
#[cfg(unix)]
pub use std::os::unix::fs::MetadataExt;

pub fn is_dir(path: &Path) -> bool {
    path.is_dir()
}

/// Create a marker once. False means it was already there.
pub fn create_marker(path: &Path) -> bool {
    File::create_new(path).is_ok()
}

/// The parts of a POSIX stat record used to detect a changed file. NTFS
/// file indexes are not available in stable Rust. Creation time survives
/// edits and differs for a replacement file in all but contrived cases.
#[cfg(windows)]
pub trait MetadataExt {
    fn dev(&self) -> u64;
    fn ino(&self) -> u64;
    fn nlink(&self) -> u64;
    fn mtime(&self) -> i64;
    fn mtime_nsec(&self) -> i64;
    fn ctime(&self) -> i64;
    fn ctime_nsec(&self) -> i64;
}
#[cfg(windows)]
impl MetadataExt for Metadata {
    fn dev(&self) -> u64 {
        0
    }
    fn ino(&self) -> u64 {
        std::os::windows::fs::MetadataExt::creation_time(self)
    }
    fn nlink(&self) -> u64 {
        1
    }
    fn mtime(&self) -> i64 {
        (std::os::windows::fs::MetadataExt::last_write_time(self) / 10_000_000) as i64
    }
    fn mtime_nsec(&self) -> i64 {
        (std::os::windows::fs::MetadataExt::last_write_time(self) % 10_000_000 * 100) as i64
    }
    fn ctime(&self) -> i64 {
        self.mtime()
    }
    fn ctime_nsec(&self) -> i64 {
        self.mtime_nsec()
    }
}

/// Give a finished file its name without replacing anything.
#[cfg(windows)]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    hard_link(from, to)?;
    remove_file(from)
}
#[cfg(not(windows))]
#[allow(dead_code)] // POSIX hosts use exclusive rename system calls instead.
pub fn rename_new(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}
