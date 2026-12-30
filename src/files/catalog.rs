//! File Manager's filesystem view. A single worker enumerates one directory
//! at a time and never opens a file, follows an entry link, or recurses.
use super::operations::Stamp;
use crate::gdi::Font;
use crate::platform::fs::{self, MetadataExt};
#[cfg(unix)]
use std::ffi::CString;
use std::{
    cmp::Ordering,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, Sender},
    },
    time::SystemTime,
};
use time::{OffsetDateTime, UtcOffset};

const MAX_ENTRIES: usize = 100_000;
pub(super) const DRIVES: [&str; 3] = ["a", "c", "z"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Location {
    pub drive: usize,
    pub root: PathBuf,
    pub path: PathBuf,
}

impl Location {
    pub fn home(home: &Path) -> Self {
        Self {
            drive: 1,
            root: PathBuf::from("/"),
            path: home.to_owned(),
        }
    }

    pub fn drive(home: &Path, n: usize) -> Self {
        let root = match n {
            0 => home.join("Documents"),
            2 => home.join("Downloads"),
            _ => PathBuf::from("/"),
        };
        Self {
            drive: n,
            path: root.clone(),
            root,
        }
    }

    pub fn navigate(&self, path: PathBuf) -> Self {
        Self {
            path,
            ..self.clone()
        }
    }

    pub fn parent(&self) -> Option<Self> {
        (self.path != self.root)
            .then(|| self.path.parent().map(|p| self.navigate(p.to_owned())))
            .flatten()
    }

    pub fn title(&self) -> String {
        let mut title = format!("{}:\\", DRIVES[self.drive].to_ascii_uppercase());
        if let Ok(rel) = self.path.strip_prefix(&self.root) {
            for part in rel {
                title.push_str(&label(part));
                title.push('\\');
            }
        }
        title.push_str("*.*");
        title
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Sort {
    Name,
    Type,
    Size,
    Modified,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum FileType {
    Directory,
    Text,
    Image,
    Document,
    Audio,
    Other,
    Link,
    Special,
}

impl FileType {
    pub fn openable(self) -> bool {
        matches!(
            self,
            Self::Text | Self::Image | Self::Document | Self::Audio | Self::Directory
        )
    }
    pub fn describe(self) -> &'static str {
        match self {
            Self::Directory => "Directory",
            Self::Text => "Text document",
            Self::Image => "Bitmap image",
            Self::Document => "Document",
            Self::Audio => "Wave audio",
            Self::Other => "Unassociated file",
            Self::Link => "Symbolic link",
            Self::Special => "Special file",
        }
    }
}

fn classify(name: &OsStr, ty: fs::FileType) -> FileType {
    if ty.is_dir() {
        return FileType::Directory;
    }
    if ty.is_symlink() {
        return FileType::Link;
    }
    if !ty.is_file() {
        return FileType::Special;
    }
    let ext = Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" | "bmp" | "jpg" | "jpeg" => FileType::Image,
        "cal" | "clp" | "crd" | "wri" | "rec" | "pkg" | "pif" => FileType::Document,
        "wav" => FileType::Audio,
        "txt" | "text" | "md" | "markdown" | "ini" | "csv" | "log" | "toml" | "json" | "xml"
        | "yaml" | "yml" | "js" | "ts" | "rs" | "py" | "html" | "htm" | "css" | "c" | "h"
        | "cpp" | "hpp" | "asm" | "def" | "bat" | "sh" | "cfg" | "tsv" | "conf" | "nfo" | "tex"
        | "rst" | "rt" | "java" | "swift" | "go" | "rb" | "sql" | "rc" => FileType::Text,
        _ if matches!(
            name.to_string_lossy().to_ascii_lowercase().as_str(),
            "readme" | "license" | "makefile" | "changelog" | "authors"
        ) =>
        {
            FileType::Text
        }
        _ => FileType::Other,
    }
}

/// WINFILE.C TA_LOWERCASE and WFDIR.C GetMaxExtent protect long filenames.
/// The Mac has no TF_LFN flag, so only DOS-compatible all-caps short names
/// get the lowercase display. Filesystem operations always use the OsString.
fn short_label(name: &OsStr) -> String {
    let mut text = label(name);
    let (base, ext) = text.split_once('.').unwrap_or((&text, ""));
    if (1..=8).contains(&base.len())
        && ext.len() <= 3
        && base
            .bytes()
            .chain(ext.bytes())
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"_$~-!".contains(&b))
    {
        text.make_ascii_lowercase();
    }
    text
}

fn label(name: &OsStr) -> String {
    name.to_string_lossy()
        .chars()
        .map(|c| if c.is_control() { '�' } else { c })
        .collect()
}

#[derive(Debug)]
pub(super) struct Entry {
    pub name: OsString,
    pub stamp: Stamp,
    pub label: String,
    pub kind: FileType,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub folded: String,
    pub readonly: bool,
}

impl Entry {
    fn read(item: fs::DirEntry) -> io::Result<Self> {
        // DirEntry::metadata does not follow symbolic links.
        let m = item.metadata()?;
        let name = item.file_name();
        let label = short_label(&name);
        let kind = classify(&name, m.file_type());
        Ok(Self {
            stamp: Stamp::of(&m),
            name,
            readonly: m.permissions().readonly(),
            folded: label.to_lowercase(),
            label,
            kind,
            size: if m.is_file() { m.len() } else { 0 },
            modified: m.modified().ok(),
        })
    }
}

/// WFDIR.C CompareDTA. The parent is implicit at index zero. Group real
/// directories ahead of files. For type sorting the original key starts at
/// the *first* dot, not the final extension. All ties use folded names.
fn compare_dta(a: &Entry, b: &Entry, sort: Sort) -> Ordering {
    let by_type = |s: &str| s.find('.').unwrap_or(s.len());
    (b.kind == FileType::Directory)
        .cmp(&(a.kind == FileType::Directory))
        .then_with(|| match sort {
            Sort::Name => Ordering::Equal,
            Sort::Type => a.folded[by_type(&a.folded)..].cmp(&b.folded[by_type(&b.folded)..]),
            Sort::Size => b.size.cmp(&a.size),
            Sort::Modified => b.modified.cmp(&a.modified),
        })
        .then_with(|| a.folded.cmp(&b.folded))
        .then_with(|| a.name.cmp(&b.name))
}

#[derive(Debug)]
pub(super) struct Directory {
    pub label: String,
    pub path: PathBuf,
    pub depth: i32,
    pub last: bool,
    pub expanded: bool,
}
#[derive(Debug)]
pub(super) struct Listing {
    pub location: Location,
    pub folder_id: Option<(u64, u64)>,
    pub entries: Vec<Entry>,
    pub tree: Vec<Directory>,
    pub current: usize,
    pub children: usize,
    pub guides: Vec<i32>,
    pub tree_width: i32,
    pub column_width: i32,
    pub total_bytes: u64,
    pub volume: Option<(u64, u64)>,
    pub sort: Sort,
    pub hidden: bool,
    pub truncated: bool,
    pub unavailable: usize,
    pub offset: UtcOffset,
}

impl Listing {
    pub fn empty(location: Location) -> Self {
        let mut tree = vec![Directory {
            label: format!("{}:\\", DRIVES[location.drive]),
            path: location.root.clone(),
            depth: 0,
            last: true,
            expanded: false,
        }];
        if let Ok(rel) = location.path.strip_prefix(&location.root) {
            let mut p = location.root.clone();
            for part in rel {
                p.push(part);
                tree.push(Directory {
                    label: short_label(part),
                    path: p.clone(),
                    depth: tree.len() as i32,
                    last: true,
                    expanded: false,
                });
            }
        }
        Self {
            location,
            folder_id: None,
            current: tree.len() - 1,
            children: 0,
            guides: vec![],
            tree,
            entries: vec![],
            tree_width: 0,
            column_width: Font::Normal.width("..") + 21,
            total_bytes: 0,
            volume: None,
            sort: Sort::Name,
            hidden: false,
            truncated: false,
            unavailable: 0,
            offset: UtcOffset::UTC,
        }
    }

    /// TREECTL.C ReadDirLevel / InsertDirectory. Reuse already enumerated
    /// nodes along the route instead of probing unrelated macOS directories.
    /// Discard sibling branches' descendants when navigating to a new branch.
    pub fn inherit_tree(&mut self, old: &mut Self, hidden: bool) {
        if old.location.root != self.location.root
            || old.tree.len() > 8192
            || !old.tree.iter().any(|d| d.path == self.location.path)
        {
            return;
        }
        let mut rows = std::mem::take(&mut old.tree);
        rows.retain(|d| {
            if d.depth == 0 || self.location.path.starts_with(&d.path) {
                return true;
            }
            if !hidden && d.label.starts_with('.') {
                return false;
            }
            d.path.parent().is_some_and(|parent| {
                self.location.path.starts_with(parent) && self.location.path != parent
            })
        });
        let Some(current) = rows.iter().position(|d| d.path == self.location.path) else {
            return;
        };
        rows.splice(
            current + 1..current + 1,
            self.tree.drain(self.current + 1..),
        );
        self.tree = rows;
        self.current = current;
        self.rebuild_branches();
    }

    fn rebuild_branches(&mut self) {
        // TF_LASTLEVELENTRY controls how far each vertical line extends.
        let mut stack: Vec<usize> = vec![];
        self.tree_width = 0;
        for index in 0..self.tree.len() {
            let depth = self.tree[index].depth as usize;
            if let Some(&prev) = stack.get(depth) {
                self.tree[prev].last = false;
            }
            stack.truncate(depth);
            if let Some(&parent) = stack.last() {
                self.tree[parent].expanded = true;
            }
            stack.push(index);
            let d = &mut self.tree[index];
            d.last = true;
            d.expanded = false;
            self.tree_width = self
                .tree_width
                .max(25 + 2 * Font::Normal.advance('M') * d.depth + Font::Normal.width(&d.label));
        }
        self.guides = self
            .tree
            .iter()
            .filter(|d| d.expanded && !d.last)
            .map(|d| d.depth)
            .collect();
    }

    pub fn parent_count(&self) -> usize {
        usize::from(self.location.path != self.location.root)
    }
    pub fn count(&self) -> usize {
        self.entries.len() + self.parent_count()
    }
    pub fn item(&self, index: usize) -> Option<&Entry> {
        self.entries.get(index.checked_sub(self.parent_count())?)
    }
    pub fn item_path(&self, index: usize) -> Option<PathBuf> {
        if index == 0 && self.parent_count() > 0 {
            return self.location.parent().map(|p| p.path);
        }
        self.item(index)
            .map(|item| self.location.path.join(&item.name))
    }
    /// WFDIR.C PutDate / PutTime / CreateTime, using the US 12-hour
    /// date and time pattern and the host's local UTC offset. Explicitly
    /// fold years into two digits. The original assumes 1900-1999 and
    /// emits punctuation in the tens place for later dates.
    pub fn date_time(&self, item: &Entry) -> (String, String) {
        let Some(stamp) = item.modified else {
            return Default::default();
        };
        let ts = stamp.duration_since(SystemTime::UNIX_EPOCH).map_or_else(
            |err| -(err.duration().as_secs() as i64),
            |duration| duration.as_secs() as i64,
        );
        let Ok(time) = OffsetDateTime::from_unix_timestamp(ts) else {
            return Default::default();
        };
        let Some(time) = time.checked_to_offset(self.offset) else {
            return Default::default();
        };
        let hour = time.hour();
        let display_hour = if hour.is_multiple_of(12) {
            12
        } else {
            hour % 12
        };
        (
            format!(
                "{}/{}/{:02}",
                time.month() as u8,
                time.day(),
                time.year().rem_euclid(100)
            ),
            format!(
                "{}:{:02}:{:02}{}",
                display_hour,
                time.minute(),
                time.second(),
                if hour < 12 { "AM" } else { "PM" }
            ),
        )
    }

    fn read(job: &Job, generation: &AtomicU64, limit: usize) -> io::Result<Self> {
        let mut listing = Self::empty(job.location.clone());
        let path = &listing.location.path;
        // Re-check the entry type in case the selected directory was
        // replaced by a file or a link after its parent was listed.
        let folder = fs::symlink_metadata(path)?;
        listing.folder_id = Some((folder.dev(), folder.ino()));
        if !folder.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                "Select a directory, not a symbolic link or a file.",
            ));
        }
        for item in fs::read_dir(path)? {
            if job.id != generation.load(Relaxed) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let Ok(item) = item else {
                listing.unavailable += 1;
                continue;
            };
            if !job.hidden && item.file_name().as_encoded_bytes().first() == Some(&b'.') {
                continue;
            }
            if listing.entries.len() >= limit {
                listing.truncated = true;
                break;
            }
            let Ok(entry) = Entry::read(item) else {
                listing.unavailable += 1;
                continue;
            };
            listing.total_bytes = listing.total_bytes.saturating_add(entry.size);
            // WFDIR.C GetMaxExtent + SetLBFont. Three text padding pixels,
            // a 16px file image, and two border pixels.
            listing.column_width = listing
                .column_width
                .max(Font::Normal.width(&entry.label) + 21);
            listing.entries.push(entry);
        }
        if job.id != generation.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        listing.hidden = job.hidden;
        listing.sort = job.sort;
        listing
            .entries
            .sort_unstable_by(|a, b| compare_dta(a, b, job.sort));
        for dir in listing
            .entries
            .iter()
            .take_while(|item| item.kind == FileType::Directory)
        {
            listing.tree.push(Directory {
                label: dir.label.clone(),
                path: path.join(&dir.name),
                depth: listing.current as i32 + 1,
                last: true,
                expanded: false,
            });
        }
        if !matches!(job.sort, Sort::Name | Sort::Size) {
            listing.tree[listing.current + 1..].sort_by_cached_key(|dir| dir.label.to_lowercase());
        }
        listing.children = listing.tree.len() - listing.current - 1;
        listing.volume = volume(path);
        listing.rebuild_branches();
        listing.offset = crate::platform::utc_offset();
        Ok(listing)
    }
}

#[cfg(unix)]
fn volume(path: &Path) -> Option<(u64, u64)> {
    let path = CString::new(path.as_os_str().as_encoded_bytes()).ok()?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the C string is live for the call and statvfs fills the struct
    // on success. Do not read the out parameter on an error.
    let stats = unsafe {
        if libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) != 0 {
            return None;
        }
        stats.assume_init()
    };
    let kilobytes = |blocks: u128| (blocks * stats.f_frsize as u128 / 1024) as u64;
    Some((
        kilobytes(stats.f_bavail as u128),
        kilobytes(stats.f_blocks as u128),
    ))
}
#[cfg(not(unix))]
fn volume(_: &Path) -> Option<(u64, u64)> {
    None
}

struct Job {
    id: u64,
    location: Location,
    sort: Sort,
    hidden: bool,
}
pub(super) struct Reader {
    jobs: Sender<Job>,
    results: Receiver<(u64, io::Result<Listing>)>,
    generation: Arc<AtomicU64>,
    #[cfg(target_family = "wasm")]
    serve: Box<dyn Fn()>,
}

/// A worker thread waits for its next job. A browser tab has no worker, so
/// `request` drains the queue itself.
fn next(jobs: &Receiver<Job>) -> Result<Job, ()> {
    #[cfg(not(target_family = "wasm"))]
    return jobs.recv().map_err(drop);
    #[cfg(target_family = "wasm")]
    jobs.try_recv().map_err(drop)
}

impl Reader {
    pub fn new() -> Self {
        Self::with_limit(MAX_ENTRIES)
    }
    pub fn with_limit(limit: usize) -> Self {
        let (jobs, requests) = mpsc::channel::<Job>();
        let (responses, results) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let worker = generation.clone();
        let serve = move || {
            while let Ok(job) = next(&requests) {
                if job.id != worker.load(Relaxed) {
                    continue;
                }
                let result = Listing::read(&job, &worker, limit);
                if job.id == worker.load(Relaxed) && responses.send((job.id, result)).is_err() {
                    break;
                }
            }
        };
        #[cfg(not(target_family = "wasm"))]
        crate::platform::spawn("File Manager", serve).ok();
        Self {
            jobs,
            results,
            generation,
            #[cfg(target_family = "wasm")]
            serve: Box::new(serve),
        }
    }
    pub fn request(&self, location: Location, sort: Sort, hidden: bool) {
        let id = self.generation.fetch_add(1, Relaxed) + 1;
        let _ = self.jobs.send(Job {
            id,
            location,
            sort,
            hidden,
        });
        #[cfg(target_family = "wasm")]
        (self.serve)();
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Relaxed);
        // Release any complete stale results, especially large directories.
        while self.results.try_recv().is_ok() {}
    }
    pub fn poll(&self) -> Option<io::Result<Listing>> {
        loop {
            match self.results.try_recv() {
                Ok((id, listing)) if self.generation.load(Relaxed) == id => return Some(listing),
                Ok(_) => continue,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Some(Err(io::Error::other("Directory reader unavailable")));
                }
                Err(mpsc::TryRecvError::Empty) => return None,
            }
        }
    }
}
impl Drop for Reader {
    fn drop(&mut self) {
        self.generation.fetch_add(1, Relaxed);
    }
}
