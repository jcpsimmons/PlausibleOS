//! Directory operations for hosts without POSIX directory descriptors. The
//! remembered identity stands in for an open descriptor.
use crate::platform::fs::{self, File, Metadata};
use std::{
    ffi::CStr,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};

pub(crate) struct Directory {
    path: PathBuf,
    opened: Metadata,
}

impl Directory {
    pub fn open(path: &Path) -> io::Result<Self> {
        let opened = fs::symlink_metadata(path)?;
        // A junction or link anywhere in the path could lead elsewhere. The
        // POSIX hosts refuse those with O_NOFOLLOW on every component.
        for dir in path.ancestors() {
            if !fs::symlink_metadata(dir)?.is_dir() {
                return Err(io::Error::new(
                    ErrorKind::NotADirectory,
                    "Select a directory, not a link.",
                ));
            }
        }
        Ok(Self {
            path: path.to_owned(),
            opened,
        })
    }
    pub fn metadata(&self) -> io::Result<Metadata> {
        Ok(self.opened.clone())
    }
    /// Names came from UTF-8 strings or UTF-8 encoded OsStr values.
    pub fn join(&self, name: &CStr) -> PathBuf {
        self.path.join(&*name.to_string_lossy())
    }
    pub fn read(&self, name: &CStr) -> io::Result<File> {
        let path = self.join(name);
        if !fs::symlink_metadata(&path)?.is_file() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Choose a regular file.",
            ));
        }
        File::open(path)
    }
}

pub fn open_at(dir: &Directory, name: &CStr, _: ()) -> io::Result<Directory> {
    Directory::open(&dir.join(name))
}
pub fn make_dir(dir: &Directory, name: &CStr) -> io::Result<()> {
    fs::create_dir(dir.join(name))
}

/// Collect a new file in memory. KERNEL's own save path installs it, so a
/// failed transfer never leaves part of a document under the final name.
pub(crate) struct Staged<'a> {
    dir: &'a Directory,
    pub(crate) file: Vec<u8>,
}
impl<'a> Staged<'a> {
    pub fn new(dir: &'a Directory, _: &CStr) -> io::Result<Self> {
        Ok(Self { dir, file: vec![] })
    }
    pub fn len(&self) -> io::Result<u64> {
        Ok(self.file.len() as u64)
    }
    pub fn install(self, target: &CStr, prior: Option<&Metadata>) -> io::Result<()> {
        let path = self.dir.join(target);
        if let Some(before) = prior {
            crate::kernel::unchanged(before, &fs::symlink_metadata(&path)?)?;
            crate::kernel::write_file(&path, &self.file)
        } else {
            crate::kernel::create_file(&path, &self.file)
        }
        .map_err(io::Error::other)
    }
}
