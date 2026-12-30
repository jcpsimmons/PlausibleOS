//! WIN31/CORE/KERNEL file I/O ports. DISKIO.ASM I_lopen, I_lcreat and
//! _lrw dispatch to native files here. Rust owns descriptor closing and
//! preserves full macOS path names instead of converting DOS OEM strings.

use crate::platform::fs::{self, Metadata, MetadataExt};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
#[cfg(not(target_family = "wasm"))]
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::PathBuf,
};
use std::{
    io::{self, ErrorKind},
    path::Path,
};

/// HMEM.ASM _HREAD/_HWRITE -> hugeIO, including the short-transfer exit.
/// Use one contiguous allocation in place of segment:offset. The offset
/// still controls the original 32 KiB cap and 64 KiB boundary split.
#[cfg(not(target_family = "wasm"))]
fn huge_io(
    mut offset: u16,
    size: usize,
    mut transfer: impl FnMut(usize, usize) -> io::Result<usize>,
) -> io::Result<usize> {
    let mut total = 0;
    loop {
        let count = (0x10000 - usize::from(offset))
            .min(0x8000)
            .min(size - total);
        let done = transfer(total, count)?;
        if done > count {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Invalid transfer count",
            ));
        }
        total += done;
        if done < count || total == size {
            return Ok(total);
        }
        offset = offset.wrapping_add(done as u16);
    }
}

fn regular(meta: &Metadata) -> io::Result<()> {
    if !meta.is_file() {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "Choose a regular file, not a link, device or folder.",
        ));
    }
    Ok(())
}

pub(crate) fn unchanged(a: &Metadata, b: &Metadata) -> io::Result<()> {
    if a.dev() != b.dev()
        || a.ino() != b.ino()
        || a.len() != b.len()
        || a.mtime() != b.mtime()
        || a.mtime_nsec() != b.mtime_nsec()
        || a.ctime() != b.ctime()
        || a.ctime_nsec() != b.ctime_nsec()
    {
        return Err(io::Error::other(
            "File changed during access. Please try again.",
        ));
    }
    Ok(())
}

/// Read a whole document within its application's byte limit. Reject a
/// final symlink and check the opened descriptor too. O_NONBLOCK prevents
/// a concurrent replacement with a FIFO from hanging the desktop.
pub fn read_file(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    read_document(path, limit).map_err(|e| format!("{}\n{e}", path.display()))
}

fn read_document(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let before = fs::symlink_metadata(path)?;
    regular(&before)?;
    if before.len() > limit as u64 {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("File exceeds the {limit} byte limit."),
        ));
    }
    #[cfg(target_family = "wasm")]
    return fs::read(path);
    #[cfg(not(target_family = "wasm"))]
    read_open(path, &before)
}

#[cfg(not(target_family = "wasm"))]
fn read_open(path: &Path, before: &Metadata) -> io::Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let mut file = options.open(path)?;
    let opened = file.metadata()?;
    regular(&opened)?;
    unchanged(before, &opened)?;

    let len = opened.len() as usize;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(len)
        .map_err(|_| io::Error::other("Not enough memory to load file."))?;
    bytes.resize(len, 0);
    // A document must be complete even on hosts that return partial reads.
    huge_io(bytes.as_ptr().addr() as u16, len, |pos, count| {
        file.read_exact(&mut bytes[pos..pos + count])?;
        Ok(count)
    })?;
    unchanged(&opened, &file.metadata()?)?;
    Ok(bytes)
}

/// LDOPEN.ASM IGetTempFileName: INT 21h / AH=2Ch packs the local clock
/// into CX and DX, then XORs them to obtain a starting name.
#[cfg(not(target_family = "wasm"))]
fn temp_seed((hour, minute, second, hundredth): (u8, u8, u8, u8)) -> u16 {
    u16::from_be_bytes([hour, minute]) ^ u16::from_be_bytes([second, hundredth])
}

/// LDOPEN.ASM IGetTempFileName, automatic-unique path. The three-letter
/// application prefix is PLS. Retain the four uppercase hex digits and
/// skip zero on wrap. Force the destination directory so rename is atomic.
#[cfg(not(target_family = "wasm"))]
struct Pending {
    path: PathBuf,
    file: File,
    installed: bool,
}

#[cfg(not(target_family = "wasm"))]
impl Pending {
    fn create(target: &Path, mut id: u16) -> io::Result<Self> {
        let name = target
            .file_name()
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Missing file name."))?;
        for _ in 0..u16::MAX {
            if id == 0 {
                id = 1;
            }
            let candidate = format!("~PLS{id:04X}.TMP");
            id = id.wrapping_add(1);
            if name.eq_ignore_ascii_case(std::ffi::OsStr::new(&candidate)) {
                continue;
            }
            let path = target.with_file_name(candidate);
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            options.mode(0o600);
            match options.open(&path) {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file,
                        installed: false,
                    });
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            ErrorKind::AlreadyExists,
            "No unused temporary name.",
        ))
    }

    // Only act on the name if it still identifies our staging descriptor.
    fn owns_path(&self) -> bool {
        matches!((self.file.metadata(), fs::symlink_metadata(&self.path)),
            (Ok(open), Ok(named)) if open.dev() == named.dev() && open.ino() == named.ino())
    }

    fn install(mut self, path: &Path, prior: Option<&Metadata>) -> io::Result<()> {
        #[cfg(unix)]
        if let Some(old) = prior {
            // Copy only ordinary permission bits. A rewritten document must
            // never acquire executable privilege via set-id flags.
            self.file
                .set_permissions(fs::Permissions::from_mode(old.mode() & 0o777))?;
        }
        self.file.sync_all()?;
        if !self.owns_path() {
            return Err(io::Error::other("Temporary file was moved during save."));
        }
        if let Some(old) = prior {
            let current = fs::symlink_metadata(path)?;
            regular(&current)?;
            unchanged(old, &current)?;
            fs::rename(&self.path, path)?;
        } else {
            install_new(&self.path, path)?;
        }
        self.installed = true;
        Ok(())
    }
}

#[cfg(not(target_family = "wasm"))]
impl Drop for Pending {
    fn drop(&mut self) {
        if !self.installed && self.owns_path() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(target_os = "macos")]
fn install_new(source: &Path, path: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let src = CString::new(source.as_os_str().as_bytes())?;
    let dst = CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: both strings are NUL-terminated and live through the call.
    // RENAME_EXCL protects files created while this save was in progress.
    if unsafe { libc::renamex_np(src.as_ptr(), dst.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "macos", target_family = "wasm")))]
fn install_new(source: &Path, path: &Path) -> io::Result<()> {
    fs::rename_new(source, path)
}

/// Complete a save in the same directory. This native extension replaces
/// DOS in-place truncation so a failed transfer leaves the old file intact.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_document(path, bytes, true).map_err(|e| format!("{}\n{e}", path.display()))
}

/// Create an output without replacing an existing name. install_new also
/// checks at installation time in case the name appeared during the write.
pub(crate) fn create_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    write_document(path, bytes, false).map_err(|e| format!("{}\n{e}", path.display()))
}

fn write_document(path: &Path, bytes: &[u8], replace: bool) -> io::Result<()> {
    let prior = match fs::symlink_metadata(path) {
        Ok(_) if !replace => {
            return Err(io::Error::new(
                ErrorKind::AlreadyExists,
                "Choose a new output name.",
            ));
        }
        Ok(meta) => {
            regular(&meta)?;
            if meta.permissions().readonly() {
                return Err(io::Error::new(
                    ErrorKind::PermissionDenied,
                    "File is read-only.",
                ));
            }
            Some(meta)
        }
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    // The browser disk replaces a file in one step and needs no staging name.
    #[cfg(target_family = "wasm")]
    {
        let _ = prior;
        fs::write(path, bytes)
    }
    #[cfg(not(target_family = "wasm"))]
    write_staged(path, bytes, prior)
}

#[cfg(not(target_family = "wasm"))]
fn write_staged(path: &Path, bytes: &[u8], prior: Option<Metadata>) -> io::Result<()> {
    let (hour, minute, second, millis) = crate::platform::now().to_hms_milli();
    let seed = temp_seed((hour, minute, second, (millis / 10) as u8));
    let mut pending = Pending::create(path, seed)?;
    huge_io(bytes.as_ptr().addr() as u16, bytes.len(), |pos, count| {
        pending.file.write_all(&bytes[pos..pos + count])?;
        Ok(count)
    })?;
    pending.install(path, prior.as_ref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        ffi::CString,
        os::unix::{ffi::OsStrExt, fs::symlink},
        sync::atomic::{AtomicU64, Ordering},
    };

    struct Scratch(PathBuf);
    impl Scratch {
        fn new() -> Self {
            static ID: AtomicU64 = AtomicU64::new(1);
            let path = std::env::temp_dir().join(format!(
                "pls-kernel-{}-{}",
                std::process::id(),
                ID.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn join(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
        fn count(&self) -> usize {
            fs::read_dir(&self.0).unwrap().count()
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn huge_io_splits_at_segment_boundaries_and_32k() {
        let mut calls = vec![];
        let result = huge_io(0xfffd, 0x10007, |position, count| {
            calls.push((position, count));
            Ok(count)
        });
        assert_eq!(result.unwrap(), 0x10007);
        assert_eq!(
            calls,
            vec![(0, 3), (3, 0x8000), (0x8003, 0x8000), (0x10003, 4)]
        );
    }

    #[test]
    fn huge_io_stops_on_short_transfer_and_propagates_errors() {
        let mut calls = 0;
        let done = huge_io(0, 0x30000, |_, count| {
            calls += 1;
            Ok(if calls == 1 { count } else { 7 })
        })
        .unwrap();
        assert_eq!(calls, 2);
        assert_eq!(done, 0x8007);
        let fail = huge_io(0, 0x10000, |pos, count| {
            if pos == 0 {
                Ok(count)
            } else {
                Err(io::Error::other("write failed"))
            }
        });
        assert_eq!(fail.unwrap_err().to_string(), "write failed");
    }

    #[test]
    fn empty_and_large_documents_round_trip_with_real_limits_and_permissions() {
        let dir = Scratch::new();
        let path = dir.join("notes ▲.txt");
        write_file(&path, b"").unwrap();
        assert_eq!(read_file(&path, 0).unwrap(), b"");
        let mut original = File::open(&path).unwrap();
        assert_eq!(original.metadata().unwrap().mode() & 0o077, 0);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        let pattern = (0..0x40021).map(|i| i as u8).collect::<Vec<_>>();
        write_file(&path, &pattern).unwrap();
        assert!(read_file(&path, pattern.len() - 1).is_err());
        assert_eq!(read_file(&path, pattern.len()).unwrap(), pattern);
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o640);
        assert_eq!(
            original.read(&mut [0; 1]).unwrap(),
            0,
            "open descriptor retains old document"
        );
        assert_eq!(dir.count(), 1);
    }

    #[test]
    fn rejects_symlinks_special_files_and_read_only_destinations() {
        let dir = Scratch::new();
        let regular_file = dir.join("original");
        fs::write(&regular_file, b"original").unwrap();
        fs::set_permissions(&regular_file, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(write_file(&regular_file, b"edit").is_err());
        let link = dir.join("link");
        symlink(&regular_file, &link).unwrap();
        let fifo = dir.join("pipe");
        let name = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: the C string is NUL-terminated and scoped to this call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        for p in [&dir.0, &link, &fifo] {
            assert!(read_file(p, 128).is_err());
            assert!(write_file(p, b"edit").is_err());
        }
        assert_eq!(read_file(&regular_file, 8).unwrap(), b"original");
        assert_eq!(dir.count(), 3);
    }

    #[test]
    fn temp_name_skips_zero_collisions_and_target_itself() {
        assert_eq!(temp_seed((12, 30, 45, 67)), 0x0c1e ^ 0x2d43);
        let dir = Scratch::new();
        let occupied = dir.join("~PLSFFFF.TMP");
        fs::write(&occupied, b"occupied").unwrap();
        let target = dir.join("~pls0001.tmp");
        let pending = Pending::create(&target, 0xffff).unwrap();
        assert_eq!(pending.path, dir.join("~PLS0002.TMP"));
        drop(pending);
        assert_eq!(dir.count(), 1);
        assert_eq!(fs::read(occupied).unwrap(), b"occupied");
    }

    // Run this with TMPDIR on a FAT volume to cover disks without hard links.
    #[test]
    fn a_new_file_is_installed_once_and_never_replaced() {
        let dir = Scratch::new();
        let (source, path) = (dir.join("staged"), dir.join("new.txt"));
        create_file(&path, b"first").unwrap();
        assert!(create_file(&path, b"second").is_err());
        fs::write(&source, b"second").unwrap();
        assert!(install_new(&source, &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert!(source.exists());
        install_new(&source, &dir.join("other.txt")).unwrap();
        assert!(!source.exists());
        assert_eq!(dir.count(), 2);
    }

    #[test]
    fn no_clobber_on_concurrent_destination_create_or_modification() {
        let dir = Scratch::new();
        let path = dir.join("document");
        let pending = Pending::create(&path, 42).unwrap();
        fs::write(&path, b"new").unwrap();
        assert!(pending.install(&path, None).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"new");

        let old = fs::metadata(&path).unwrap();
        let pending = Pending::create(&path, 42).unwrap();
        fs::write(&path, b"newer").unwrap();
        assert!(pending.install(&path, Some(&old)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"newer");
        assert_eq!(dir.count(), 1);
    }

    #[test]
    fn replaced_staging_file_is_neither_installed_nor_removed() {
        let dir = Scratch::new();
        let target = dir.join("document");
        let pending = Pending::create(&target, 42).unwrap();
        let other = pending.path.clone();
        fs::rename(&other, dir.join("moved")).unwrap();
        fs::write(&other, b"different").unwrap();
        assert!(pending.install(&target, None).is_err());
        assert!(!target.exists());
        assert_eq!(fs::read(&other).unwrap(), b"different");
    }
}
