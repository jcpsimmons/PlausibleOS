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

/// How many names an open file has.
#[cfg(unix)]
pub fn links(file: &File) -> io::Result<u64> {
    file.metadata().map(|m| m.nlink())
}
#[cfg(windows)]
pub fn links(file: &File) -> io::Result<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open and `info` is writable for this call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks.into())
}

/// Give a finished file its name without replacing anything. The kernel makes
/// the check and the move one step, and FAT volumes support it.
#[cfg(target_os = "linux")]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let src = CString::new(from.as_os_str().as_bytes())?;
    let dst = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both strings are NUL-terminated and live through the call.
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            src.as_ptr(),
            libc::AT_FDCWD,
            dst.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        // Some network filesystems and old kernels lack the flag.
        Some(libc::EINVAL | libc::ENOSYS) => {
            hard_link(from, to)?;
            remove_file(from)
        }
        _ => Err(error),
    }
}
#[cfg(windows)]
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    // Canonical folders keep the long path support that std::fs has.
    let wide = |path: &Path| -> io::Result<Vec<u16>> {
        let folder = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        let path = canonicalize(folder)?.join(name);
        Ok(path.as_os_str().encode_wide().chain([0]).collect())
    };
    let (from, to) = (wide(from)?, wide(to)?);
    // SAFETY: both strings are NUL-terminated and live through the call.
    // Without MOVEFILE_REPLACE_EXISTING an existing name is an error.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Move one regular file to the OS Trash. Never falls back to permanent removal.
#[cfg(target_os = "macos")]
pub fn trash(path: &Path) -> io::Result<()> {
    use objc::{
        msg_send,
        rc::autoreleasepool,
        runtime::{BOOL, Class, NO, Object, Sel, YES},
    };
    macro_rules! sel {
        ($name:ident) => { Sel::register(stringify!($name)) };
        ($($name:ident:)+) => { Sel::register(concat!($(stringify!($name),":"),+)) };
    }
    use std::{
        ffi::{CStr, CString},
        os::{raw::c_char, unix::ffi::OsStrExt},
        ptr,
    };
    let c_path = CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Path contains NUL byte."))?;
    autoreleasepool(|| unsafe {
        let Some(ns_url) = Class::get("NSURL") else {
            return Err(io::Error::other("macOS did not provide NSURL."));
        };
        let Some(ns_fm) = Class::get("NSFileManager") else {
            return Err(io::Error::other("macOS did not provide NSFileManager."));
        };
        let url: *mut Object = msg_send![
            ns_url,
            fileURLWithFileSystemRepresentation:c_path.as_ptr()
            isDirectory:NO
            relativeToURL:ptr::null_mut::<Object>()
        ];
        if url.is_null() {
            return Err(io::Error::other("Could not build URL for Trash."));
        }
        let manager: *mut Object = msg_send![ns_fm, defaultManager];
        let mut err: *mut Object = ptr::null_mut();
        let ok: BOOL = msg_send![
            manager,
            trashItemAtURL:url
            resultingItemURL:ptr::null_mut::<*mut Object>()
            error:&mut err
        ];
        if ok == YES {
            return Ok(());
        }
        let detail = if !err.is_null() {
            let desc: *mut Object = msg_send![err, localizedDescription];
            let utf8: *const c_char = msg_send![desc, UTF8String];
            if !utf8.is_null() {
                CStr::from_ptr(utf8).to_string_lossy().into_owned()
            } else {
                "Could not move the file to the Trash.".into()
            }
        } else {
            "Could not move the file to the Trash.".into()
        };
        Err(io::Error::other(detail))
    })
}

#[cfg(not(target_os = "macos"))]
pub fn trash(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Moving files to the Trash requires macOS.",
    ))
}
