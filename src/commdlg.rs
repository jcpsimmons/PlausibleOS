//! Win3.1 GetOpenFileName / GetSaveFileName port, single selection.
//! SDK/COMMDLG/FILEOPEN.C and FILEOPEN.DLG define the state transitions
//! and controls. Input and paths are native macOS values. This dialog never
//! opens a document for writing. Only the caller handles an accepted path.
mod files;
pub(crate) use files::resolve as resolve_path;
mod input;
#[cfg(test)]
mod tests;
mod view;

use crate::platform::fs::{self, MetadataExt};
use crate::{
    api::{Action, Cursor, Event, Input, Key, Mouse},
    gdi::Rect,
    notepad::{
        dialogs::Field,
        scroll::{Bar, Part},
    },
};
use files::Listing;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Pending,
    Cancel,
    Path(PathBuf),
    Native,
    Copy(String),
    Paste,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Control {
    Name,
    Files,
    Folders,
    Type,
    Drives,
    OkButton,
    Cancel,
    Native,
}
use Control::*;
const ORDER: [Control; 8] = [Name, Files, Folders, Type, Drives, OkButton, Cancel, Native];

#[derive(Clone, Copy)]
enum Capture {
    Title(i32, i32),
    Thumb(Control, i32),
    Field,
    Button(Control),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    dev: u64,
    ino: u64,
    len: u64,
    sec: i64,
    nsec: i64,
}
impl From<&fs::Metadata> for Stamp {
    fn from(meta: &fs::Metadata) -> Self {
        Self {
            dev: meta.dev(),
            ino: meta.ino(),
            len: meta.len(),
            sec: meta.ctime(),
            nsec: meta.ctime_nsec(),
        }
    }
}
enum Alert {
    Warning(String),
    Overwrite {
        path: PathBuf,
        stamp: Stamp,
        yes: bool,
    },
}

pub struct FileDialog {
    save: bool,
    home: PathBuf,
    dir: PathBuf,
    listing: Listing,
    filter: String,
    filters: Vec<(String, String)>,
    drives: Vec<(String, PathBuf)>,
    name: Field,
    chosen_file: Option<usize>,
    chosen_dir: Option<usize>,
    first_file: usize,
    first_dir: usize,
    focus: Control,
    popup: Option<(Control, usize)>,
    hidden: bool,
    alert: Option<Alert>,
    position: Option<(i32, i32)>,
    capture: Option<Capture>,
    last_click: Option<(Control, usize, u64)>,
    now: u64,
    screen: std::cell::Cell<(i32, i32)>,
    skip_text: bool,
    search: String,
    last_search: u64,
}

impl FileDialog {
    /// Passed a filename for Save As, or None for Open.
    pub fn new(name: Option<String>, extensions: Vec<&'static str>) -> Self {
        let home = crate::platform::home();
        Self::at(home, name, extensions)
    }

    fn at(home: PathBuf, name: Option<String>, extensions: Vec<&'static str>) -> Self {
        let save = name.is_some();
        let mut filters = Vec::new();
        for ext in extensions {
            let ext = ext.trim_start_matches('.').to_ascii_lowercase();
            if ext.is_empty() || ext.contains(['*', '?', '/', ';']) {
                continue;
            }
            let spec = format!("*.{ext}");
            if filters.iter().any(|(_, s)| s == &spec) {
                continue;
            }
            let kind = match ext.as_str() {
                "txt" => "Text Files".into(),
                "bmp" => "Bitmap Files".into(),
                "wri" => "Write Files".into(),
                "cal" => "Calendar Files".into(),
                "crd" => "Card Files".into(),
                "png" => "PNG Files".into(),
                "wav" => "Wave Files".into(),
                "pif" => "PIF Files".into(),
                other => format!("{} Files", other.to_ascii_uppercase()),
            };
            let title = format!("{kind} ({})", spec.to_uppercase());
            filters.push((title, spec));
        }
        filters.push(("All Files (*.*)".into(), "*.*".into()));
        let filter = name
            .as_deref()
            .and_then(|n| Path::new(n).extension())
            .and_then(|e| e.to_str())
            .and_then(|e| filters.iter().find(|(_, s)| s[2..].eq_ignore_ascii_case(e)))
            .unwrap_or(&filters[0])
            .1
            .clone();
        let mut field = Field::default();
        field.set_text(name.as_deref().unwrap_or(&filter));
        let mut drives = vec![("Home".into(), home.clone())];
        for n in ["Desktop", "Documents", "Downloads"] {
            let title = match n {
                "Documents" => "a: Documents",
                "Downloads" => "z: Downloads",
                _ => n,
            };
            drives.push((title.into(), home.join(n)));
        }
        drives.push((
            format!("c: {}", crate::platform::words::VOLUME),
            PathBuf::from("/"),
        ));
        let mut d = Self {
            save,
            dir: home.clone(),
            home,
            listing: Listing::default(),
            filter,
            filters,
            drives,
            name: field,
            chosen_file: None,
            chosen_dir: None,
            first_file: 0,
            first_dir: 0,
            focus: Name,
            popup: None,
            hidden: false,
            alert: None,
            position: None,
            capture: None,
            last_click: None,
            now: 0,
            screen: std::cell::Cell::new((640, 480)),
            skip_text: false,
            search: String::new(),
            last_search: 0,
        };
        d.refresh(d.dir.clone(), d.filter.clone());
        d
    }

    fn warn(&mut self, msg: impl Into<String>) {
        self.alert = Some(Alert::Warning(msg.into()));
        self.capture = None;
    }

    // FILEDLG.C::UpdateListBoxes keeps the previous listing if the
    // destination isn't readable. No process-wide chdir or volume change.
    fn refresh(&mut self, path: PathBuf, filter: String) -> bool {
        let result = files::directory(&path).and_then(|dir| {
            let list = files::list(&dir, &filter, self.hidden)?;
            Ok((dir, list))
        });
        match result {
            Ok((dir, list)) => {
                self.dir = dir;
                self.listing = list;
                self.filter = filter;
                self.first_file = 0;
                self.first_dir = self
                    .listing
                    .depth
                    .saturating_sub(4)
                    .min(self.listing.folders.len().saturating_sub(7));
                self.chosen_dir = None;
                self.chosen_file = None;
                self.last_click = None;
                self.popup = None;
                true
            }
            Err(e) => {
                self.warn(e);
                false
            }
        }
    }

    fn change_dir(&mut self, dest: PathBuf) {
        if self.refresh(dest, self.filter.clone()) {
            if !self.save || self.name.text().contains(['*', '?']) {
                self.name.set_text(&self.filter)
            } else {
                let base = Path::new(self.name.text())
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_owned();
                self.name.set_text(&base);
            }
            self.focus = Name;
        }
    }

    fn filter_index(&self) -> usize {
        self.filters
            .iter()
            .position(|(_, spec)| spec.eq_ignore_ascii_case(&self.filter))
            .unwrap_or(0)
    }

    fn filter_label(&self) -> &str {
        let (name, spec) = &self.filters[self.filter_index()];
        if spec.eq_ignore_ascii_case(&self.filter) {
            name
        } else {
            &self.filter
        }
    }
    fn drive_index(&self) -> usize {
        self.drives
            .iter()
            .enumerate()
            .filter(|(_, (_, p))| self.dir.starts_with(p))
            .max_by_key(|(_, (_, p))| p.as_os_str().len())
            .map_or(0, |(i, _)| i)
    }
    fn combo(&mut self, which: Control, index: usize) {
        self.popup = None;
        if which == Drives {
            self.change_dir(self.drives[index].1.clone());
        } else {
            let mask = self.filters[index].1.clone();
            let mut value = self.name.text().to_owned();
            if !self.save || value.contains(['*', '?']) || value.is_empty() {
                value = mask.clone()
            } else if mask != "*.*" {
                let mut p = PathBuf::from(&value);
                let ext = p.extension().and_then(|s| s.to_str());
                if ext.is_none_or(|e| {
                    self.filter
                        .strip_prefix("*.")
                        .is_some_and(|old| e.eq_ignore_ascii_case(old))
                }) {
                    p.set_extension(&mask[2..]);
                    value = p.to_string_lossy().into_owned();
                }
            }
            if self.refresh(self.dir.clone(), mask) {
                self.name.set_text(&value);
                self.focus = Name;
            }
        }
    }

    fn select(&mut self, control: Control, index: usize) {
        self.focus = control;
        let (offset, rows) = if control == Files {
            let Some(file) = self.listing.files.get(index) else {
                return;
            };
            self.chosen_file = Some(index);
            self.chosen_dir = None;
            self.name.set_text(file);
            (&mut self.first_file, 8)
        } else {
            if index >= self.listing.folders.len() {
                return;
            }
            self.chosen_dir = Some(index);
            self.chosen_file = None;
            (&mut self.first_dir, 7)
        };
        *offset = (*offset).clamp(index.saturating_sub(rows - 1), index);
    }

    fn activate(&mut self, control: Control) -> Response {
        match control {
            Native => return Response::Native,
            Cancel => return Response::Cancel,
            Folders if self.chosen_dir.is_some() => {
                self.change_dir(self.listing.folders[self.chosen_dir.unwrap()].clone());
            }
            Type | Drives => {
                let selected = if control == Type {
                    self.filter_index()
                } else {
                    self.drive_index()
                };
                self.popup = Some((control, selected));
                self.focus = control;
            }
            _ => return self.accept(),
        }
        Response::Pending
    }

    /// The way out to the host's own file panel.
    fn native_label(&self) -> &'static str {
        use crate::platform::words;
        if self.save {
            words::NATIVE_SAVE
        } else {
            words::NATIVE_PICKER
        }
    }
    // FILEOPEN.C::OKButtonPressed, FListAll and AppendExt. Evaluate an
    // existing directory before interpreting missing extensions or filters.
    fn accept(&mut self) -> Response {
        let text = self.name.text().to_owned();
        if text.trim().is_empty() {
            self.refresh(self.dir.clone(), self.filter.clone());
            self.focus = Name;
            return Response::Pending;
        }
        let mut path = files::resolve(&text, &self.dir, &self.home);
        let meta = fs::symlink_metadata(&path);
        if meta.as_ref().is_ok_and(fs::Metadata::is_dir) {
            self.change_dir(path);
            return Response::Pending;
        }
        if meta.is_err() && text.contains(['*', '?']) {
            if let (Some(dir), Some(mask)) =
                (path.parent(), path.file_name().and_then(|n| n.to_str()))
            {
                if self.refresh(dir.to_owned(), mask.to_owned()) {
                    self.name.set_text(mask);
                    self.focus = Name;
                }
            } else {
                self.warn("Invalid file specification.");
            }
            return Response::Pending;
        }
        if path.file_name().is_none() || text.ends_with('/') {
            self.warn("Directory not found.");
            return Response::Pending;
        }
        if meta
            .as_ref()
            .is_err_and(|err| err.kind() == std::io::ErrorKind::NotFound)
            && path.extension().is_none()
            && !path.file_name().unwrap().to_string_lossy().starts_with('.')
            && let Some(extension) = self.filter.strip_prefix("*.")
            && !extension.contains(['*', '?', ';', '/'])
            && !extension.is_empty()
        {
            path.set_extension(extension);
        }
        let parent = match files::directory(path.parent().unwrap_or(&self.dir)) {
            Ok(parent) => parent,
            Err(e) => {
                self.warn(e);
                return Response::Pending;
            }
        };
        let path = parent.join(path.file_name().unwrap());
        match fs::symlink_metadata(&path) {
            Ok(meta) if !meta.is_file() => {
                self.warn("Choose a regular file, not a link, device, or directory.")
            }
            Ok(meta) if self.save => {
                if meta.permissions().readonly() {
                    self.warn("This file is read-only.");
                } else {
                    self.alert = Some(Alert::Overwrite {
                        path,
                        stamp: Stamp::from(&meta),
                        yes: false,
                    });
                }
            }
            Ok(_) => return Response::Path(path),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if self.save {
                    return Response::Path(path);
                }
                self.warn("File not found. Check the name and try again.");
            }
            Err(e) => self.warn(e.to_string()),
        }
        Response::Pending
    }
    fn confirm(&mut self, accept: bool) -> Response {
        if let Some(Alert::Overwrite { path, stamp, .. }) = self.alert.take()
            && accept
        {
            if fs::symlink_metadata(&path)
                .is_ok_and(|meta| meta.is_file() && Stamp::from(&meta) == stamp)
            {
                return Response::Path(path);
            }
            self.warn("This file changed while the dialog was open. Try again.");
        }
        Response::Pending
    }
}
