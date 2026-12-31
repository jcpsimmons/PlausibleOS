//! WIN31/CORE/SHELL/WINFILE/WFCOPY.C CreateDirectory, WFMoveCopyDriver
//! and LFN.C WFMove. Native replacements for DOS path qualification and file I/O.
//! Operations are limited to one listed, regular source and one destination.
//! Preparing a request never creates a file or reads document contents.
use super::{Entry, FileType, Listing, Location};
use crate::platform::fs::{self, File, Metadata, MetadataExt};
use std::{
    ffi::{CStr, CString, OsStr},
    io::{self, ErrorKind},
    path::{Component, Path, PathBuf},
    sync::mpsc::{self, Receiver},
};
#[cfg(target_os = "macos")]
use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};
#[cfg(unix)]
use std::{
    os::unix::{
        fs::PermissionsExt,
        io::{AsRawFd, FromRawFd},
    },
    sync::atomic::{AtomicU64, Ordering},
};

/// Windows and the browser disk have no directory descriptors. They repeat
/// the identity checks on paths instead.
#[cfg(not(unix))]
#[path = "by_path.rs"]
mod by_path;
#[cfg(not(unix))]
pub(crate) use by_path::Staged;
#[cfg(not(unix))]
use by_path::{Directory, make_dir, open_at};
#[cfg(unix)]
type Directory = File;

#[cfg(unix)]
const PATH_MAX: usize = libc::PATH_MAX as usize;
#[cfg(not(unix))]
const PATH_MAX: usize = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Operation {
    Create,
    Rename,
    Copy,
    Move,
    Delete,
}
impl Operation {
    pub fn title(self) -> &'static str {
        match self {
            Self::Create => "Create Directory",
            Self::Rename => "Rename",
            Self::Copy => "Copy",
            Self::Move => "Move",
            Self::Delete => "Delete",
        }
    }
}

#[cfg(test)]
type TrashHook = fn(&Path) -> io::Result<()>;
#[cfg(test)]
std::thread_local! {
    static TRASH_HOOK: std::cell::Cell<Option<TrashHook>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
pub(super) fn set_trash_for_test(hook: Option<TrashHook>) {
    TRASH_HOOK.set(hook);
}
fn move_to_trash(path: &Path) -> io::Result<()> {
    #[cfg(test)]
    if let Some(hook) = TRASH_HOOK.get() {
        return hook(path);
    }
    fs::trash(path)
}

/// POSIX identity, including the inode change time so stale file names
/// cannot silently select a replacement or an edited file.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub(super) struct Stamp {
    dev: u64,
    ino: u64,
    len: u64,
    change: (i64, i64),
    modified: (i64, i64),
}
impl Stamp {
    pub fn of(m: &Metadata) -> Self {
        Self {
            dev: m.dev(),
            ino: m.ino(),
            len: m.len(),
            change: (m.ctime(), m.ctime_nsec()),
            modified: (m.mtime(), m.mtime_nsec()),
        }
    }
    fn matches(self, m: &Metadata) -> bool {
        m.is_file() && Self::of(m) == self
    }
}

pub(super) fn regular(entry: &Entry) -> bool {
    !matches!(
        entry.kind,
        FileType::Directory | FileType::Link | FileType::Special
    ) && entry
        .name
        .to_str()
        .is_some_and(|s| !s.chars().any(char::is_control) && !s.contains(['?', '*']))
}

fn invalid(msg: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidInput, msg)
}
fn changed() -> io::Error {
    invalid("The selection has changed. Press F5 and try again.")
}
fn conflict() -> io::Error {
    io::Error::new(
        ErrorKind::AlreadyExists,
        "This name already exists. Choose a different name.",
    )
}

/// WFUTIL.C CheckEscapes quotes long names containing delimiters and
/// escapes literal carets and quotation marks inside the quoted field.
pub(super) fn check_escapes(name: &str) -> String {
    if !name.contains([' ', ',', ';', '^', '"']) {
        return name.into();
    }
    let mut out = String::from("\"");
    for ch in name.chars() {
        if matches!(ch, '^' | '"') {
            out.push('^');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// WFUTIL.C GetNextFile, single-item variant. Unquoted spaces and commas
/// are also valid literal characters in one native macOS filename.
fn unquote(input: &str) -> io::Result<String> {
    let text = input.trim();
    let invalid_name = || invalid("Enter one name without wildcards.");
    let mut out = String::new();
    if let Some(rest) = text.strip_prefix('"') {
        let mut chars = rest.strip_suffix('"').ok_or_else(invalid_name)?.chars();
        while let Some(ch) = chars.next() {
            match ch {
                '^' => out.push(chars.next().ok_or_else(invalid_name)?),
                '"' => return Err(invalid_name()),
                _ => out.push(ch),
            }
        }
    } else if text.contains('"') {
        return Err(invalid_name());
    } else {
        out.push_str(text);
    }
    if out.is_empty() || out.contains(['*', '?']) || out.chars().any(char::is_control) {
        return Err(invalid_name());
    }
    Ok(out)
}

/// WFCOPY.C QualifyPath. Resolve relative paths against the directory in
/// the dialog. A: and Z: refer to the same roots used by the drive buttons.
fn qualify(input: &str, loc: &Location, home: &Path) -> io::Result<PathBuf> {
    let value = unquote(input)?;
    if value.starts_with(r"\\") || value.starts_with("//") {
        return Err(invalid("Network drive names are not supported."));
    }
    let drive_relative = value.starts_with('\\');
    let value = value.replace('\\', "/");
    let (base, mut result, tail) = if let Some((drive, tail)) = value.split_once(':') {
        let n = super::DRIVES
            .iter()
            .position(|d| d.eq_ignore_ascii_case(drive))
            .ok_or_else(|| invalid("Select drive A, C, or Z."))?;
        if !tail.is_empty() && !tail.starts_with('/') {
            return Err(invalid("Enter an absolute drive path."));
        }
        let root = if loc.drive == n {
            loc.root.clone()
        } else {
            Location::drive(home, n).root
        };
        (root.clone(), root, tail.trim_start_matches('/'))
    } else if value == "~" || value.starts_with("~/") {
        (
            PathBuf::from("/"),
            home.to_owned(),
            value[1..].trim_start_matches('/'),
        )
    } else if value.starts_with('/') {
        let root = if drive_relative {
            loc.root.clone()
        } else {
            PathBuf::from("/")
        };
        (root.clone(), root, value.trim_start_matches('/'))
    } else {
        (loc.root.clone(), loc.path.clone(), value.as_str())
    };
    for part in Path::new(tail).components() {
        match part {
            Component::Normal(name)
                if name.as_encoded_bytes().len() <= 255
                    && !name.as_encoded_bytes().contains(&b':') =>
            {
                result.push(name)
            }
            Component::CurDir => {}
            Component::ParentDir if result != base => {
                result.pop();
            }
            _ => return Err(invalid("Invalid name or path outside the drive.")),
        }
    }
    if result.as_os_str().as_encoded_bytes().len() >= PATH_MAX {
        return Err(invalid("The path is too long."));
    }
    Ok(result)
}

fn c_name(name: &OsStr) -> io::Result<CString> {
    if name.as_encoded_bytes().contains(&b'/')
        || matches!(name.as_encoded_bytes(), b"." | b".." | b"")
    {
        return Err(invalid("Invalid file name."));
    }
    Ok(CString::new(name.as_encoded_bytes())?)
}

/// Hold the destination directory across confirmation. Relative syscalls
/// use this descriptor even if another process later changes a pathname.
pub(crate) struct Folder {
    path: PathBuf,
    pub(crate) fd: Directory,
}
impl Folder {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        #[cfg(target_os = "macos")]
        let fd = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW_ANY)
            .open(path)?;
        #[cfg(not(unix))]
        let fd = Directory::open(path)?;
        #[cfg(all(unix, not(target_os = "macos")))]
        let fd = {
            let mut fd = File::open("/")?;
            for part in path.components() {
                if let Component::Normal(name) = part {
                    fd = open_at(&fd, &c_name(name)?, libc::O_RDONLY | libc::O_DIRECTORY)?;
                }
            }
            fd
        };
        Ok(Self {
            path: path.to_owned(),
            fd,
        })
    }
    fn identity(&self) -> io::Result<(u64, u64)> {
        let m = self.fd.metadata()?;
        Ok((m.dev(), m.ino()))
    }
    pub(crate) fn verify(&self) -> io::Result<()> {
        if Self::open(&self.path)?.identity()? != self.identity()? {
            return Err(changed());
        }
        Ok(())
    }
}

#[cfg(unix)]
fn open_at(dir: &File, name: &CStr, flags: libc::c_int) -> io::Result<File> {
    // SAFETY: name is one NUL-terminated component. The borrowed directory
    // is live and the returned descriptor is uniquely owned on success.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK,
            0o600 as libc::c_int,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openat succeeded, and ownership passes to File exactly once.
    Ok(unsafe { File::from_raw_fd(fd) })
}

#[cfg(unix)]
fn make_dir(dir: &File, name: &CStr) -> io::Result<()> {
    // SAFETY: mkdirat creates only the named new component.
    // A concurrent directory, symlink or file returns EEXIST.
    if unsafe { libc::mkdirat(dir.as_raw_fd(), name.as_ptr(), 0o755) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

impl Folder {
    /// Open one regular file for reading without following a link.
    pub(crate) fn read(&self, name: &CStr) -> io::Result<File> {
        #[cfg(unix)]
        return open_at(&self.fd, name, libc::O_RDONLY);
        #[cfg(not(unix))]
        self.fd.read(name)
    }
}

struct Source {
    path: PathBuf,
    folder: Folder,
    name: CString,
    stamp: Stamp,
}
impl Source {
    fn entry<'a>(list: &'a Listing, from: &str) -> io::Result<&'a Entry> {
        let name = unquote(from)?;
        let entry = list
            .entries
            .iter()
            .find(|e| e.name == OsStr::new(&name))
            .or_else(|| {
                let mut matches = list
                    .entries
                    .iter()
                    .filter(|e| e.label.eq_ignore_ascii_case(&name));
                let first = matches.next()?;
                matches.next().is_none().then_some(first)
            })
            .filter(|e| regular(e));
        entry.ok_or_else(|| invalid("Select one regular file in the current directory."))
    }
    fn new(list: &Listing, from: &str) -> io::Result<Self> {
        let entry = Self::entry(list, from)?;
        let folder = Folder::open(&list.location.path)?;
        let path = list.location.path.join(&entry.name);
        let stamp = entry.stamp;
        if Some(folder.identity()?) != list.folder_id
            || !stamp.matches(&fs::symlink_metadata(&path)?)
        {
            return Err(changed());
        }
        Ok(Self {
            path,
            folder,
            name: c_name(&entry.name)?,
            stamp,
        })
    }
    fn open(&self) -> io::Result<File> {
        self.folder.verify()?;
        if !self.stamp.matches(&fs::symlink_metadata(&self.path)?) {
            return Err(changed());
        }
        let file = self.folder.read(&self.name)?;
        if !self.stamp.matches(&file.metadata()?) {
            return Err(changed());
        }
        Ok(file)
    }
}

pub(super) fn clipboard_path(list: &Listing, from: &str) -> io::Result<PathBuf> {
    Ok(Source::new(list, from)?.path)
}

pub(super) struct Plan {
    op: Operation,
    src: Option<Source>,
    pub dest: PathBuf,
    folder: Folder,
    names: Vec<CString>,
}
impl Plan {
    pub fn source(&self) -> Option<&Path> {
        self.src.as_ref().map(|s| s.path.as_path())
    }
    pub fn prepare(
        op: Operation,
        list: &Listing,
        home: &Path,
        from: &str,
        to: &str,
    ) -> io::Result<Self> {
        if op == Operation::Delete {
            let src = Source::new(list, from)?;
            let folder = Folder::open(&list.location.path)?;
            let dest = src.path.clone();
            return Ok(Self {
                op,
                src: Some(src),
                dest,
                folder,
                names: vec![],
            });
        }
        let mut dest = qualify(to, &list.location, home)?;
        let src = if op == Operation::Create {
            if Some(Folder::open(&list.location.path)?.identity()?) != list.folder_id {
                return Err(changed());
            }
            None
        } else {
            Some(Source::new(list, from)?)
        };
        if op == Operation::Rename && dest.parent() != Some(list.location.path.as_path()) {
            return Err(invalid("Cannot rename to a different directory or disk."));
        }
        // A directory as the destination means retain the source basename.
        if matches!(op, Operation::Move | Operation::Copy) {
            match fs::symlink_metadata(&dest) {
                Ok(m) if m.is_dir() => {
                    dest.push(src.as_ref().unwrap().name.to_str().map_err(|_| changed())?)
                }
                Ok(_) => return Err(conflict()),
                Err(e) if e.kind() == ErrorKind::NotFound => {
                    if to.trim_matches('"').ends_with(['/', '\\']) {
                        return Err(invalid("The destination directory does not exist."));
                    }
                }
                Err(e) => return Err(e),
            }
        }
        // WFCOPY.C CreateDirectory walks each missing component in order.
        let mut parent = dest.parent().ok_or_else(conflict)?;
        let mut names = vec![c_name(dest.file_name().ok_or_else(conflict)?)?];
        let folder = loop {
            match Folder::open(parent) {
                Ok(dir) => break dir,
                Err(e) if op == Operation::Create && e.kind() == ErrorKind::NotFound => {
                    names.push(c_name(parent.file_name().ok_or_else(conflict)?)?);
                    parent = parent.parent().ok_or_else(conflict)?;
                }
                Err(e) => return Err(e),
            }
        };
        names.reverse();
        match fs::symlink_metadata(&dest) {
            Ok(_) => return Err(conflict()),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        if let Some(source) = &src
            && op != Operation::Copy
            && source.stamp.dev != folder.identity()?.0
        {
            return Err(invalid(
                "Move and Rename require the same volume. Use Copy for another volume.",
            ));
        }
        Ok(Self {
            op,
            src,
            dest,
            folder,
            names,
        })
    }
    fn execute(self) -> io::Result<PathBuf> {
        self.folder.verify()?;
        if let Some(source) = &self.src {
            let file = source.open()?;
            if self.op == Operation::Delete {
                // Re-checked both directory identity and file Stamp above.
                // Never fall back to a permanent delete.
                drop(file);
                move_to_trash(&source.path)?;
                return Ok(source.path.clone());
            }
            let target = &self.names[0];
            if self.op == Operation::Copy {
                copy_file(source, &file, &self.folder.fd, target)?;
            } else {
                move_exclusive(&source.folder.fd, &source.name, &self.folder.fd, target)?;
            }
        } else {
            let mut current = self.folder.fd;
            for (i, name) in self.names.iter().enumerate() {
                make_dir(&current, name)?;
                if i + 1 < self.names.len() {
                    #[cfg(unix)]
                    let flags = libc::O_RDONLY | libc::O_DIRECTORY;
                    #[cfg(not(unix))]
                    let flags = ();
                    current = open_at(&current, name, flags)?;
                }
            }
        }
        Ok(self.dest)
    }
    /// Start only on a confirmed Yes. No blocking copy runs on the event loop.
    pub fn start(self) -> io::Result<Receiver<io::Result<PathBuf>>> {
        let (send, recv) = mpsc::channel();
        #[cfg(test)]
        let hook = TRASH_HOOK.get();
        crate::platform::spawn(self.op.title(), move || {
            #[cfg(test)]
            TRASH_HOOK.set(hook);
            let _ = send.send(self.execute());
        })?;
        Ok(recv)
    }
}

/// Darwin's RENAME_EXCL (Linux RENAME_NOREPLACE) performs the existence
/// check and name change as a single operation. Never retry as fs::rename.
fn move_exclusive(from: &Directory, old: &CStr, to: &Directory, new: &CStr) -> io::Result<()> {
    #[cfg(not(unix))]
    return fs::rename_new(&from.join(old), &to.join(new));
    #[cfg(target_os = "macos")]
    // SAFETY: borrowed directory descriptors and single-component C strings
    // remain live throughout this call.
    let result = unsafe {
        libc::renameatx_np(
            from.as_raw_fd(),
            old.as_ptr(),
            to.as_raw_fd(),
            new.as_ptr(),
            libc::RENAME_EXCL,
        )
    };
    #[cfg(target_os = "linux")]
    // SAFETY: identical descriptor and lifetime requirements to renameatx_np.
    let result = unsafe {
        libc::renameat2(
            from.as_raw_fd(),
            old.as_ptr(),
            to.as_raw_fd(),
            new.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    let result = {
        return Err(io::Error::new(
            ErrorKind::Unsupported,
            "Exclusive rename is unavailable.",
        ));
    };
    #[cfg(unix)]
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// The exclusive staging file keeps incomplete bytes out of the requested
/// destination. Only clean up our own unpublished inode, never user files.
#[cfg(unix)]
pub(crate) struct Staged<'a> {
    dir: &'a File,
    name: CString,
    pub(crate) file: File,
    installed: bool,
}
#[cfg(unix)]
impl<'a> Staged<'a> {
    pub(crate) fn new(dir: &'a File, target: &CStr) -> io::Result<Self> {
        static SERIAL: AtomicU64 = AtomicU64::new(0);
        for _ in 0..256 {
            let name = CString::new(format!(
                ".~winfile-{}-{}.tmp",
                std::process::id(),
                SERIAL.fetch_add(1, Ordering::Relaxed)
            ))?;
            if name == target {
                continue;
            }
            match open_at(dir, &name, libc::O_CREAT | libc::O_EXCL | libc::O_RDWR) {
                Ok(file) => {
                    return Ok(Self {
                        dir,
                        name,
                        file,
                        installed: false,
                    });
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(conflict())
    }
    fn len(&self) -> io::Result<u64> {
        Ok(self.file.metadata()?.len())
    }
    /// Use the pinned directory even if its pathname changes while staging.
    /// Only an explicitly approved replacement can bypass exclusive creation.
    pub(crate) fn install(mut self, target: &CStr, prior: Option<&Metadata>) -> io::Result<()> {
        self.file.sync_all()?;
        if !self.owned() {
            return Err(changed());
        }
        if let Some(before) = prior {
            let current = open_at(self.dir, target, libc::O_RDONLY)?;
            crate::kernel::unchanged(before, &current.metadata()?)?;
            let fd = self.dir.as_raw_fd();
            // SAFETY: both names are single components in the live directory.
            if unsafe { libc::renameat(fd, self.name.as_ptr(), fd, target.as_ptr()) } != 0 {
                return Err(io::Error::last_os_error());
            }
        } else {
            move_exclusive(self.dir, &self.name, self.dir, target)?;
        }
        self.installed = true;
        Ok(())
    }
    fn owned(&self) -> bool {
        let Ok(meta) = self.file.metadata() else {
            return false;
        };
        let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: the directory and name are valid. Read the returned
        // metadata only when fstatat succeeded, without following a link.
        #[allow(clippy::unnecessary_cast)] // dev_t is signed on macOS only
        unsafe {
            libc::fstatat(
                self.dir.as_raw_fd(),
                self.name.as_ptr(),
                info.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            ) == 0
                && (*info.as_ptr()).st_ino == meta.ino()
                && (*info.as_ptr()).st_dev as u64 == meta.dev()
        }
    }
}
#[cfg(unix)]
impl Drop for Staged<'_> {
    fn drop(&mut self) {
        if !self.installed && self.owned() {
            // SAFETY: only our private staging name can be removed.
            unsafe {
                libc::unlinkat(self.dir.as_raw_fd(), self.name.as_ptr(), 0);
            }
        }
    }
}

fn copy_file(source: &Source, input: &File, dir: &Directory, target: &CStr) -> io::Result<()> {
    #[cfg(not(unix))]
    let mut staged = Staged::new(dir, target)?;
    #[cfg(unix)]
    let staged = Staged::new(dir, target)?;
    #[cfg(target_os = "macos")]
    {
        // SAFETY: both descriptors are valid, distinct regular files. Preserve
        // macOS extended attributes (including quarantine), with private
        // destination permissions. No executable or privilege bits are added.
        if unsafe {
            libc::fcopyfile(
                input.as_raw_fd(),
                staged.file.as_raw_fd(),
                std::ptr::null_mut(),
                libc::COPYFILE_DATA | libc::COPYFILE_XATTR,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    #[cfg(not(unix))]
    {
        use std::io::Read;
        let mut bytes = Vec::new();
        source
            .folder
            .read(&source.name)?
            .take(source.stamp.len)
            .read_to_end(&mut bytes)?;
        io::Write::write_all(&mut staged.file, &bytes)?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::io::Read;
        io::copy(&mut input.take(source.stamp.len), &mut &staged.file)?;
    }
    let after = input.metadata()?;
    if !source.stamp.matches(&after) || staged.len()? != source.stamp.len {
        return Err(changed());
    }
    #[cfg(unix)]
    inherit(&staged.file, &after)?;
    staged.install(target, None)
}

#[cfg(unix)]
fn inherit(file: &File, after: &Metadata) -> io::Result<()> {
    let mut times = fs::FileTimes::new();
    if let Ok(mtime) = after.modified() {
        times = times.set_modified(mtime);
    }
    file.set_times(times)?;
    // WFSetAttr preserves DOS read-only status. A new private copy never
    // inherits executable or set-id permission bits.
    let mode = if after.permissions().readonly() {
        0o400
    } else {
        0o600
    };
    file.set_permissions(fs::Permissions::from_mode(mode))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_escapes_and_get_next_file_roundtrip() {
        for name in [
            "EXAMPLE.TXT",
            "Two Words",
            " one ",
            r#"Quotes "here""#,
            "x^y",
            "a,b;c",
            "réel",
        ] {
            assert_eq!(unquote(&check_escapes(name)).unwrap(), name);
        }
        for bad in [
            r#""a" "b""#,
            r#""incomplete"#,
            r#""ends^""#,
            "*.*",
            "foo?",
            "",
        ] {
            assert!(unquote(bad).is_err());
        }
    }
}
