//! The disk inside a browser tab. It implements the part of `std::fs` that
//! the desktop uses, over one ordered map. C: is the root of this disk, A: is
//! /Documents and Z: is /Downloads.
//!
//! The host hears about a change before the disk accepts it, so a full
//! browser store becomes an ordinary save error. `web` keeps files and folders
//! in localStorage, hands a file saved in DOWNLOADS to the browser's download
//! list, and refuses saves to UPLOADS, which lasts until the tab closes.
use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::OsString,
    io::{self, ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    rc::Rc,
    time::{Duration, SystemTime},
};

pub const SETTINGS: &str = "/WINDOWS";
pub const DOCUMENTS: &str = "/Documents";
pub const DOWNLOADS: &str = "/Downloads";
pub const UPLOADS: &str = "/Uploads";

/// One accepted change, reported to the page before it is applied.
pub enum Change<'a> {
    Write(&'a Path, &'a [u8]),
    Remove(&'a Path),
    Folder(&'a Path),
}
type Host = Box<dyn FnMut(Change) -> io::Result<()>>;

#[derive(Clone)]
struct Node {
    data: Option<Rc<Vec<u8>>>, // None is a directory
    id: u64,
    edit: u64,
    modified: i128, // UTC nanoseconds
}

struct Disk {
    nodes: BTreeMap<PathBuf, Node>,
    serial: u64,
    host: Option<Host>,
}

impl Default for Disk {
    fn default() -> Self {
        let mut disk = Self {
            nodes: BTreeMap::new(),
            serial: 0,
            host: None,
        };
        for path in ["/", SETTINGS, DOCUMENTS, DOWNLOADS, UPLOADS] {
            disk.insert(path.into(), None);
        }
        disk
    }
}

thread_local!(static DISK: RefCell<Disk> = RefCell::default());

fn with<T>(run: impl FnOnce(&mut Disk) -> T) -> T {
    DISK.with(|disk| run(&mut disk.borrow_mut()))
}
fn error(kind: ErrorKind, text: &str) -> io::Error {
    io::Error::new(kind, text)
}
fn missing() -> io::Error {
    error(ErrorKind::NotFound, "File or directory not found.")
}
fn taken() -> io::Error {
    error(ErrorKind::AlreadyExists, "This name already exists.")
}

fn clean(path: &Path) -> io::Result<PathBuf> {
    if !path.has_root() {
        return Err(error(ErrorKind::InvalidInput, "Enter a full path."));
    }
    let mut out = PathBuf::from("/");
    for part in path.components() {
        match part {
            Component::Normal(name) => out.push(name),
            Component::ParentDir => {
                out.pop();
            }
            _ => {}
        }
    }
    Ok(out)
}

impl Disk {
    fn insert(&mut self, path: PathBuf, data: Option<Rc<Vec<u8>>>) {
        self.serial += 1;
        let id = self.nodes.get(&path).map_or(self.serial, |n| n.id);
        let node = Node {
            data,
            id,
            edit: self.serial,
            modified: super::now().unix_timestamp_nanos(),
        };
        self.nodes.insert(path, node);
    }
    fn node(&self, path: &Path) -> io::Result<(PathBuf, &Node)> {
        let path = clean(path)?;
        let node = self.nodes.get(&path).ok_or_else(missing)?;
        Ok((path, node))
    }
    /// The parent must be a directory that already exists.
    fn slot(&self, path: &Path) -> io::Result<PathBuf> {
        let path = clean(path)?;
        let parent = path.parent().ok_or_else(taken)?;
        match self.nodes.get(parent) {
            Some(Node { data: None, .. }) => Ok(path),
            Some(_) => Err(error(ErrorKind::NotADirectory, "Select a directory.")),
            None => Err(missing()),
        }
    }
    /// Create missing folders without reporting them.
    fn folders(&mut self, path: &Path) -> io::Result<()> {
        let path = clean(path)?;
        let mut missing: Vec<_> = path
            .ancestors()
            .take_while(|p| !self.nodes.contains_key(*p))
            .collect();
        while let Some(dir) = missing.pop() {
            let dir = self.slot(dir)?;
            self.insert(dir, None);
        }
        Ok(())
    }
    fn tell(&mut self, change: Change) -> io::Result<()> {
        self.host.as_mut().map_or(Ok(()), |host| host(change))
    }
}

/// Install the page's listener. Changes made earlier are not replayed.
pub fn attach(host: impl FnMut(Change) -> io::Result<()> + 'static) {
    with(|disk| disk.host = Some(Box::new(host)));
}

#[derive(Clone, Debug)]
pub struct Metadata {
    kind: FileType,
    len: u64,
    id: u64,
    edit: u64,
    modified: i128,
}
#[derive(Clone, Copy, Debug)]
pub struct FileType(bool);
impl FileType {
    pub fn is_dir(&self) -> bool {
        self.0
    }
    pub fn is_file(&self) -> bool {
        !self.0
    }
    pub fn is_symlink(&self) -> bool {
        false
    }
}
pub struct Permissions;
impl Permissions {
    pub fn readonly(&self) -> bool {
        false
    }
}
impl From<&Node> for Metadata {
    fn from(node: &Node) -> Self {
        Self {
            kind: FileType(node.data.is_none()),
            len: node.data.as_ref().map_or(0, |d| d.len() as u64),
            id: node.id,
            edit: node.edit,
            modified: node.modified,
        }
    }
}
impl Metadata {
    pub fn file_type(&self) -> FileType {
        self.kind
    }
    pub fn is_dir(&self) -> bool {
        self.kind.is_dir()
    }
    pub fn is_file(&self) -> bool {
        self.kind.is_file()
    }
    #[allow(clippy::len_without_is_empty)] // the shape of std::fs::Metadata
    pub fn len(&self) -> u64 {
        self.len
    }
    pub fn permissions(&self) -> Permissions {
        Permissions
    }
    pub fn modified(&self) -> io::Result<SystemTime> {
        let nanos = self.modified.clamp(0, i64::MAX as i128) as u64;
        Ok(SystemTime::UNIX_EPOCH + Duration::from_nanos(nanos))
    }
}

/// The same names as the POSIX extension. The change fields hold the edit
/// serial number, so two edits in one clock tick are still distinct.
pub trait MetadataExt {
    fn dev(&self) -> u64;
    fn ino(&self) -> u64;
    fn mtime(&self) -> i64;
    fn mtime_nsec(&self) -> i64;
    fn ctime(&self) -> i64;
    fn ctime_nsec(&self) -> i64;
}
impl MetadataExt for Metadata {
    fn dev(&self) -> u64 {
        1
    }
    fn ino(&self) -> u64 {
        self.id
    }
    fn mtime(&self) -> i64 {
        self.modified.div_euclid(1_000_000_000) as i64
    }
    fn mtime_nsec(&self) -> i64 {
        self.modified.rem_euclid(1_000_000_000) as i64
    }
    fn ctime(&self) -> i64 {
        self.edit as i64
    }
    fn ctime_nsec(&self) -> i64 {
        0
    }
}

pub struct DirEntry {
    path: PathBuf,
    meta: Metadata,
}
impl DirEntry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }
    pub fn file_name(&self) -> OsString {
        self.path.file_name().unwrap_or_default().to_owned()
    }
    pub fn file_type(&self) -> io::Result<FileType> {
        Ok(self.meta.kind)
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        Ok(self.meta.clone())
    }
}

pub fn symlink_metadata(path: impl AsRef<Path>) -> io::Result<Metadata> {
    with(|disk| disk.node(path.as_ref()).map(|(_, node)| node.into()))
}
pub fn exists(path: impl AsRef<Path>) -> io::Result<bool> {
    Ok(symlink_metadata(path).is_ok())
}
pub fn is_dir(path: &Path) -> bool {
    symlink_metadata(path).is_ok_and(|m| m.is_dir())
}
pub fn trash(_path: &Path) -> io::Result<()> {
    Err(io::Error::new(
        ErrorKind::Unsupported,
        "Moving files to the Trash is unavailable in the browser.",
    ))
}
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    with(|disk| disk.node(path.as_ref()).map(|(path, _)| path))
}
pub fn read_dir(path: impl AsRef<Path>) -> io::Result<std::vec::IntoIter<io::Result<DirEntry>>> {
    with(|disk| {
        let (path, node) = disk.node(path.as_ref())?;
        if node.data.is_some() {
            return Err(error(ErrorKind::NotADirectory, "Select a directory."));
        }
        let entries: Vec<_> = disk
            .nodes
            .iter()
            .filter(|(child, _)| child.parent() == Some(&path))
            .map(|(child, node)| {
                Ok(DirEntry {
                    path: child.clone(),
                    meta: node.into(),
                })
            })
            .collect();
        Ok(entries.into_iter())
    })
}
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    with(|disk| {
        let (_, node) = disk.node(path.as_ref())?;
        let data = node.data.as_ref();
        data.map(|d| d.to_vec())
            .ok_or_else(|| error(ErrorKind::IsADirectory, "Select a file."))
    })
}
/// Replace or create one file. Either the whole write happens or none of it.
pub fn write(path: impl AsRef<Path>, data: impl AsRef<[u8]>) -> io::Result<()> {
    with(|disk| {
        let path = disk.slot(path.as_ref())?;
        if disk.nodes.get(&path).is_some_and(|n| n.data.is_none()) {
            return Err(taken());
        }
        disk.tell(Change::Write(&path, data.as_ref()))?;
        disk.insert(path, Some(Rc::new(data.as_ref().to_vec())));
        Ok(())
    })
}
/// Put back a file from the browser store, or accept one from the page or
/// another tab, without reporting it as a change. An open document can tell.
pub fn restore(path: &Path, data: Vec<u8>) -> io::Result<()> {
    with(|disk| {
        disk.folders(path.parent().unwrap_or(path))?;
        let path = disk.slot(path)?;
        if disk.nodes.get(&path).is_some_and(|n| n.data.is_none()) {
            return Err(taken());
        }
        disk.insert(path, Some(Rc::new(data)));
        Ok(())
    })
}
pub fn restore_folder(path: &Path) -> io::Result<()> {
    with(|disk| disk.folders(path))
}
/// Another tab removed this file.
pub fn forget(path: &Path) {
    with(|disk| {
        if disk.nodes.get(path).is_some_and(|n| n.data.is_some()) {
            disk.nodes.remove(path);
        }
    });
}
pub fn links(_: &File) -> io::Result<u64> {
    Ok(1)
}
pub fn create_marker(path: &Path) -> bool {
    symlink_metadata(path).is_err() && write(path, []).is_ok()
}
pub fn create_dir(path: impl AsRef<Path>) -> io::Result<()> {
    with(|disk| {
        let path = disk.slot(path.as_ref())?;
        if disk.nodes.contains_key(&path) {
            return Err(taken());
        }
        disk.tell(Change::Folder(&path))?;
        disk.insert(path, None);
        Ok(())
    })
}
pub fn create_dir_all(path: impl AsRef<Path>) -> io::Result<()> {
    let path = clean(path.as_ref())?;
    if is_dir(&path) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        create_dir_all(parent)?;
    }
    create_dir(path)
}
pub fn remove_file(path: impl AsRef<Path>) -> io::Result<()> {
    with(|disk| {
        let (path, node) = disk.node(path.as_ref())?;
        if node.data.is_none() {
            return Err(error(ErrorKind::IsADirectory, "Select a file."));
        }
        disk.tell(Change::Remove(&path))?;
        disk.nodes.remove(&path);
        Ok(())
    })
}
/// Move a file to an unused name.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    with(|disk| {
        let (from, node) = disk.node(from)?;
        let node = node.clone();
        let to = disk.slot(to)?;
        if disk.nodes.contains_key(&to) {
            return Err(taken());
        }
        let Some(data) = node.data.clone() else {
            return Err(error(ErrorKind::IsADirectory, "Select a file."));
        };
        disk.tell(Change::Write(&to, &data))?;
        if let Err(error) = disk.tell(Change::Remove(&from)) {
            let _ = disk.tell(Change::Remove(&to));
            return Err(error);
        }
        disk.nodes.remove(&from);
        disk.nodes.insert(to, node);
        Ok(())
    })
}

/// An open file is a private snapshot. `metadata` looks up the live entry so
/// callers can tell that the name was edited or replaced after opening.
pub struct File {
    path: PathBuf,
    data: Vec<u8>,
    at: usize,
}
impl File {
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self {
            path: path.as_ref().to_owned(),
            data: read(path)?,
            at: 0,
        })
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        symlink_metadata(&self.path)
    }
}
impl Read for File {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let count = (&self.data[self.at..]).read(out)?;
        self.at += count;
        Ok(count)
    }
}
impl Write for File {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.data.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_starts_with_the_drive_alias_folders() {
        let names: Vec<_> = read_dir("/")
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["Documents", "Downloads", "Uploads", "WINDOWS"]);
        assert!(is_dir(Path::new("/Documents/../WINDOWS/.")));
        assert!(symlink_metadata("/nope").is_err_and(|e| e.kind() == ErrorKind::NotFound));
        assert!(write("/nope/a.txt", "x").is_err());
        assert!(write("relative.txt", "x").is_err());
    }

    #[test]
    fn edits_keep_identity_and_replacements_do_not() {
        let path = Path::new("/Documents/note.txt");
        write(path, "one").unwrap();
        let first = symlink_metadata(path).unwrap();
        write(path, "two").unwrap();
        let second = symlink_metadata(path).unwrap();
        assert_eq!(first.ino(), second.ino());
        assert_ne!(first.ctime(), second.ctime());
        remove_file(path).unwrap();
        write(path, "two").unwrap();
        assert_ne!(symlink_metadata(path).unwrap().ino(), first.ino());
        assert!(create_dir(path).is_err());
        assert!(write("/Documents", "x").is_err());
        assert!(!create_marker(path));
    }

    #[test]
    fn folders_are_reported_and_restored_files_are_not() {
        thread_local!(static SEEN: RefCell<Vec<PathBuf>> = RefCell::default());
        attach(|change| {
            let (Change::Folder(p) | Change::Write(p, _) | Change::Remove(p)) = change;
            SEEN.with_borrow_mut(|seen| seen.push(p.into()));
            Ok(())
        });
        create_dir_all("/Documents/a/b").unwrap();
        assert_eq!(
            SEEN.take(),
            ["/Documents/a", "/Documents/a/b"].map(PathBuf::from)
        );
        restore_folder(Path::new("/new/empty")).unwrap();
        let path = Path::new("/new/deep/file.txt");
        restore(path, b"one".to_vec()).unwrap();
        let opened = symlink_metadata(path).unwrap();
        restore(path, b"two".to_vec()).unwrap();
        assert_ne!(opened.ctime(), symlink_metadata(path).unwrap().ctime());
        assert!(restore(Path::new("/new/deep"), vec![]).is_err());
        assert!(is_dir(Path::new("/new/empty")));
        forget(path);
        assert!(symlink_metadata(path).is_err());
        assert!(SEEN.take().is_empty());
    }

    #[test]
    fn a_full_browser_store_leaves_the_old_document_intact() {
        let path = Path::new("/Documents/big.txt");
        write(path, "old").unwrap();
        attach(|change| match change {
            Change::Write(_, data) if data.len() > 8 => {
                Err(error(ErrorKind::StorageFull, "Browser storage is full."))
            }
            _ => Ok(()),
        });
        assert!(write(path, "much too long").is_err());
        assert_eq!(read(path).unwrap(), b"old");
        write(path, "short").unwrap();
        rename_new(path, Path::new("/Documents/new.txt")).unwrap();
        assert!(symlink_metadata(path).is_err());
        assert_eq!(read("/Documents/new.txt").unwrap(), b"short");
        write(path, "again").unwrap();
        assert!(rename_new(path, Path::new("/Documents/new.txt")).is_err());
    }
}
