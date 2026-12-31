//! Native File Manager. Translated from WIN31/CORE/SHELL/WINFILE, primarily
//! WINFILE.C, WFTREE.C, TREECTL.C, WFDRIVES.C, WFDIR.C and WFDIRSRC.C.
//! See the named routines beside the translations. Native directory entries
//! replace DOS DTAs; Mac volume statistics replace DOS interrupt 21h.
//! File mutations require a separate confirmation. The browser never
//! executes files, deletes selections, or replaces an existing destination.
mod catalog;
mod draw;
mod input;
mod layout;
mod mdi;
mod operations;
mod selection;
mod superdlg;
#[cfg(test)]
mod tests;

use crate::{api::*, chrome, gdi::*};
use catalog::*;
use layout::*;
use operations::Operation;
pub(crate) use operations::{Folder, Staged};
use std::{collections::BTreeSet, path::PathBuf};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Focus {
    Drives,
    Tree,
    Directory,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum State {
    Normal,
    Maximized,
    Minimized,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum View {
    Both,
    Tree,
    Directory,
}
#[derive(Debug, Copy, Clone)]
enum Drag {
    Frame {
        origin: (i32, i32),
        frame: Rect,
        hit: chrome::Hit,
    },
    Split,
    CaptionButton(chrome::Hit, bool),
    Thumb(Axis, i32),
}

pub struct Files {
    home: PathBuf,
    reader: Reader,
    pending: Option<Location>,
    list: Listing,
    saved: [Option<Location>; 3],
    normal: Rect,
    state: State,
    drag: Option<Drag>,
    select: Option<selection::Select>,
    operation: Option<superdlg::SuperDialog>,
    reselect: Option<PathBuf>,
    client: std::cell::Cell<Rect>,
    system: Option<crate::menu::Popup>,
    keyboard_frame: Option<(Rect, bool)>,
    focus: Focus,
    tree_sel: usize,
    drive_focus: usize,
    caret: usize,
    anchor: usize,
    selection: BTreeSet<usize>,
    selected_count: usize,
    selected_size: u64,
    view: View,
    split: Option<i32>,
    offset: [i32; 4],
    details: bool,
    sort: Sort,
    hidden: bool,
    pluses: bool,
    collapsed: bool,
    status: bool,
    min_on_run: bool,
    last_typed: u64,
    now: u64,
    prefix: String,
}

impl Default for Files {
    fn default() -> Self {
        let home = crate::platform::home();
        Self::new(home)
    }
}

impl Files {
    fn new(home: PathBuf) -> Self {
        let location = Location::home(&home);
        let reader = Reader::new();
        reader.request(location.clone(), Sort::Name, false);
        let list = Listing::empty(location.clone());
        Self {
            home,
            reader,
            pending: Some(location),
            tree_sel: list.current,
            drive_focus: list.location.drive,
            list,
            saved: [None, None, None],
            normal: Rect::new(0, 0, 500, 279),
            state: State::Normal,
            drag: None,
            select: None,
            operation: None,
            reselect: None,
            client: Default::default(),
            system: None,
            keyboard_frame: None,
            focus: Focus::Tree,
            caret: 0,
            anchor: 0,
            selection: BTreeSet::new(),
            selected_count: 0,
            selected_size: 0,
            view: View::Both,
            split: None,
            offset: [0; 4],
            details: false,
            sort: Sort::Name,
            hidden: false,
            pluses: false,
            collapsed: false,
            status: true,
            min_on_run: false,
            last_typed: 0,
            now: 0,
            prefix: String::new(),
        }
    }

    fn navigate(&mut self, location: Location) {
        self.reader
            .request(location.clone(), self.sort, self.hidden);
        self.pending = Some(location);
        self.prefix.clear();
        if self.state == State::Minimized {
            self.state = State::Normal;
        }
    }

    fn refresh(&mut self) {
        self.navigate(self.pending.as_ref().unwrap_or(&self.list.location).clone());
    }

    fn cancel_pending(&mut self) {
        if self.pending.take().is_none() {
            return;
        }
        self.reader.cancel();
        self.reselect = None;
        self.tree_sel = self.list.current;
        self.drive_focus = self.list.location.drive;
        self.sort = self.list.sort;
        self.hidden = self.list.hidden;
    }

    fn poll(&mut self, r: Rect) -> Action {
        if self.pending.is_none() {
            return Action::None;
        }
        let Some(result) = self.reader.poll() else {
            return Action::None;
        };
        match result {
            Ok(mut list) => {
                self.pending = None;
                list.inherit_tree(&mut self.list, self.hidden);
                // WFDIR.C DirGetAnchorFocus / SetSelection. Restore the
                // selection by filesystem name across refreshes and sorts.
                let refresh = self.list.location == list.location;
                let old = std::mem::replace(&mut self.list, list);
                self.drive_focus = self.list.location.drive;
                self.saved[self.drive_focus] = Some(self.list.location.clone());
                self.tree_sel = self.list.current;
                if refresh && !self.selection.is_empty() {
                    let names: BTreeSet<_> = self
                        .selection
                        .iter()
                        .filter_map(|&index| old.item(index).map(|entry| &entry.name))
                        .collect();
                    let caret_name = old.item(self.caret).map(|item| &item.name);
                    let anchor_name = old.item(self.anchor).map(|item| &item.name);
                    let (mut caret, mut anchor) = (None, None);
                    self.selection.clear();
                    for (i, item) in self.list.entries.iter().enumerate() {
                        let index = i + self.list.parent_count();
                        if names.contains(&item.name) {
                            self.selection.insert(index);
                        }
                        if caret_name == Some(&item.name) {
                            caret = Some(index);
                        }
                        if anchor_name == Some(&item.name) {
                            anchor = Some(index);
                        }
                    }
                    self.caret = caret
                        .or_else(|| self.selection.first().copied())
                        .unwrap_or(0);
                    self.anchor = anchor.unwrap_or(self.caret);
                } else if !refresh {
                    self.collapsed = false;
                    self.selection.clear();
                    self.offset = [0; 4];
                }
                // WFDIR.C SelectFirst sets the caret and top index to the
                // first non-parent entry. Multicolumn mode rounds to row 0.
                if self.selection.is_empty() {
                    self.caret = self
                        .list
                        .parent_count()
                        .min(self.list.count().saturating_sub(1));
                    self.anchor = self.caret;
                    if self.view == View::Directory && self.list.count() != 0 {
                        self.selection.insert(self.caret);
                    }
                    if self.details {
                        self.offset[Axis::ListY as usize] = self.caret as i32;
                    }
                }
                if let Some(dest) = self.reselect.take()
                    && dest.parent() == Some(self.list.location.path.as_path())
                    && let Some(idx) = self
                        .list
                        .entries
                        .iter()
                        .position(|entry| Some(entry.name.as_os_str()) == dest.file_name())
                {
                    if self.view == View::Tree {
                        self.set_view(View::Both);
                    }
                    self.focus = Focus::Directory;
                    self.caret = idx + self.list.parent_count();
                    self.anchor = self.caret;
                    self.selection.clear();
                    self.selection.insert(self.caret);
                }
                self.selection_stats();
                self.reveal(&Layout::new(self, r));
                Action::None
            }
            Err(err) => {
                let message = format!(
                    "Cannot read directory.\n{}\n{}",
                    self.pending.as_ref().unwrap().path.display(),
                    err
                );
                self.cancel_pending();
                Action::Message("File Manager".into(), message)
            }
        }
    }

    fn minimized_rect(&self, desktop: Rect) -> Rect {
        Rect::new(desktop.x + 2, desktop.bottom() - 54, 136, 50)
    }

    fn tree_len(&self) -> usize {
        self.list.tree.len()
            - if self.collapsed {
                self.list.children
            } else {
                0
            }
    }

    fn tree_at(&self, n: usize) -> Option<&Directory> {
        let skip = if self.collapsed && n > self.list.current {
            self.list.children
        } else {
            0
        };
        self.list.tree.get(n + skip)
    }

    fn selection_stats(&mut self) {
        self.selected_count = 0;
        self.selected_size = 0;
        for &index in &self.selection {
            if let Some(item) = self.list.item(index) {
                self.selected_count += 1;
                self.selected_size = self.selected_size.saturating_add(item.size);
            }
        }
    }

    fn selected_path(&self) -> Option<PathBuf> {
        match self.focus {
            Focus::Tree => self.tree_at(self.tree_sel).map(|node| node.path.clone()),
            Focus::Directory => self.list.item_path(self.caret),
            Focus::Drives => Some(Location::drive(&self.home, self.drive_focus).path),
        }
    }

    fn drive(&mut self, n: usize) {
        let location = self.saved[n]
            .clone()
            .unwrap_or_else(|| Location::drive(&self.home, n));
        self.navigate(location);
    }

    fn open(&mut self) -> Action {
        if self.focus == Focus::Drives {
            self.drive(self.drive_focus);
            return Action::None;
        }
        let Some(path) = self.selected_path() else {
            return Action::None;
        };
        if self.focus == Focus::Directory
            && let Some(item) = self.list.item(self.caret)
        {
            if !item.kind.openable() {
                return Action::Message(
                    "File Manager".into(),
                    format!(
                        "{}\n{}\nThere is no application associated with this file type.",
                        item.label,
                        item.kind.describe()
                    ),
                );
            }
            if item.kind != FileType::Directory {
                // An entry may have changed since it was enumerated. Reject
                // replacement links, sockets, pipes and other device files.
                return if crate::platform::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                    Action::OpenFile(path)
                } else {
                    Action::Message(
                        "File Manager".into(),
                        "The file has changed. Press F5 to refresh.".into(),
                    )
                };
            }
        }
        if path == self.list.location.path {
            self.collapsed = false;
        } else {
            self.navigate(self.list.location.navigate(path));
        }
        Action::None
    }

    fn properties(&self) -> Action {
        let Some(path) = self.selected_path() else {
            return Action::None;
        };
        let mut body = path.to_string_lossy().into_owned();
        if self.focus == Focus::Directory
            && let Some(item) = self.list.item(self.caret)
        {
            let (date, time) = self.list.date_time(item);
            body.push_str(&format!(
                "\n{}\nModified  {} {}",
                item.kind.describe(),
                date,
                time
            ));
            if item.kind != FileType::Directory {
                body.push_str(&format!("\nSize  {} bytes", draw::add_commas(item.size)));
            }
            if item.readonly {
                body.push_str("\nRead-only");
            }
        }
        Action::Message("Properties".into(), body)
    }

    fn copy_paths(&self) -> Action {
        if self.focus == Focus::Directory && !self.selection.is_empty() {
            return Action::Copy(
                self.selection
                    .iter()
                    .filter_map(|&index| self.list.item_path(index))
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
        self.selected_path()
            .map(|p| Action::Copy(p.to_string_lossy().into_owned()))
            .unwrap_or(Action::None)
    }

    fn set_view(&mut self, view: View) {
        self.view = view;
        self.split = None;
        self.focus = if view == View::Directory {
            if self.selection.is_empty() && self.list.count() != 0 {
                self.selection.insert(self.caret);
                self.selection_stats();
            }
            Focus::Directory
        } else {
            Focus::Tree
        };
    }

    fn command(&mut self, cmd: &str) -> Action {
        match cmd {
            "open" => return self.open(),
            "copy_path" => return self.copy_paths(),
            "mkdir" => return self.start_operation(Operation::Create),
            "copy" => return self.start_operation(Operation::Copy),
            "move" => return self.start_operation(Operation::Move),
            "rename" => return self.start_operation(Operation::Rename),
            "delete" => return self.start_operation(Operation::Delete),
            "info" => return self.properties(),
            "select" => {
                if self.view == View::Tree {
                    self.set_view(View::Both);
                }
                self.select = Some(selection::Select::new());
            }
            "deselect_all" => {
                self.selection.clear();
                self.selection_stats();
            }
            "select_all" => {
                if self.view == View::Tree {
                    self.set_view(View::Both);
                }
                self.focus = Focus::Directory;
                self.selection = (self.list.parent_count()..self.list.count()).collect();
                self.caret = self.selection.first().copied().unwrap_or(0);
                self.anchor = self.caret;
                self.selection_stats();
            }
            "quit" => return Action::Close,
            "home" => self.navigate(Location::home(&self.home)),
            "up" => {
                if let Some(parent) = self.list.location.parent() {
                    self.navigate(parent);
                }
            }
            "docs" => self.navigate(Location::drive(&self.home, 0)),
            "root" => self.navigate(Location::drive(&self.home, 1)),
            "downloads" => self.navigate(Location::drive(&self.home, 2)),
            "expand" => {
                self.collapsed = false;
                if self.focus == Focus::Tree && self.tree_sel != self.list.current {
                    return self.open();
                }
            }
            "collapse" => {
                self.collapsed = true;
                self.tree_sel = self.list.current;
            }
            "pluses" => self.pluses = !self.pluses,
            "both" => self.set_view(View::Both),
            "tree" => self.set_view(View::Tree),
            "dir" => self.set_view(View::Directory),
            "names" | "details" => {
                self.details = cmd == "details";
                self.offset[Axis::ListX as usize] = 0;
                self.offset[Axis::ListY as usize] = if self.details {
                    self.list.parent_count() as i32
                } else {
                    0
                };
                if self.view == View::Tree {
                    self.set_view(View::Both);
                }
            }
            "name" | "size" | "date" | "type" => {
                self.sort = match cmd {
                    "size" => Sort::Size,
                    "date" => Sort::Modified,
                    "type" => Sort::Type,
                    _ => Sort::Name,
                };
                self.refresh();
            }
            "hidden" => {
                self.hidden = !self.hidden;
                self.refresh();
            }
            "status" => self.status = !self.status,
            "minimize" => self.min_on_run = !self.min_on_run,
            "refresh" => self.refresh(),
            "restore" | "mdi_restore" => self.state = State::Normal,
            "min" => self.state = State::Minimized,
            "max" => self.state = State::Maximized,
            "new" => return Action::Launch(Kind::Files),
            "help" => {
                return Action::Message(
                    "File Manager Help".into(),
                    concat!(
                        "A is Documents. C is the Mac filesystem. Z is Downloads.\n",
                        "Double-click a document to open it. Tab changes panes.\n",
                        "Backspace goes up a directory. F5 refreshes.\n",
                        "Select View, All File Details for dates and sizes.\n",
                        "F7 moves one file. F8 copies it. Ctrl+C copies Mac paths.\n",
                        "No existing name can be replaced."
                    )
                    .into(),
                );
            }
            "about" => return Action::About,
            _ => {}
        }
        Action::None
    }
}

impl App for Files {
    fn title(&self) -> String {
        if self.mdi_maximized() {
            format!("File Manager - [{}]", self.list.location.title())
        } else {
            "File Manager".into()
        }
    }
    fn mdi_maximized(&self) -> bool {
        self.state == State::Maximized
    }
    fn inactive_title(&self) -> bool {
        self.select.is_some() || self.operation.is_some()
    }
    fn overlay_hit(&self, x: i32, y: i32) -> bool {
        self.system
            .as_ref()
            .is_some_and(|popup| popup.r.contains(x, y))
    }
    fn overlay(&self, c: &mut Canvas, r: Rect, now: u64) {
        self.draw_merged_controls(c, r);
        if let Some(dlg) = &self.operation {
            dlg.draw(c, r, now);
        }
        if let Some(dlg) = &self.select {
            dlg.draw(c, r, now);
        }
    }
    fn cursor(&self, x: i32, y: i32) -> Cursor {
        self.mouse_cursor(x, y)
    }
    fn minimize_on_use(&self) -> bool {
        self.min_on_run
    }
    fn menus(&self) -> Vec<Menu> {
        // MESSAGES/USA/WINFILE.RC, FRAMEMENU. Only provide operations
        // which are implemented on the native host.
        let enabled = self.selected_path().is_some();
        let can_create = self.pending.is_none() && self.list.folder_id.is_some();
        let can_transfer = can_create && self.operation_source().is_some();
        let i = Item::new;
        vec![
            (
                "&File",
                vec![
                    i("&Open\tEnter", "open").enabled(enabled),
                    i("&Move...\tF7", "move").enabled(can_transfer),
                    i("&Copy...\tF8", "copy").enabled(can_transfer),
                    i("&Delete...\tDel", "delete").enabled(can_transfer),
                    i("Re&name...", "rename").enabled(can_transfer),
                    i("Copy &Path\tCtrl+C", "copy_path").enabled(enabled),
                    i("Proper&ties...\tAlt+Enter", "info").enabled(enabled),
                    Item::sep(),
                    i("Cr&eate Directory...", "mkdir").enabled(can_create),
                    i("&Select Files...", "select").enabled(self.pending.is_none()),
                    i("Select &All\tCtrl+A", "select_all"),
                    i("&Deselect All\tCtrl+\\", "deselect_all"),
                    Item::sep(),
                    i("E&xit", "quit"),
                ],
            ),
            (
                "&Disk",
                vec![
                    i("&Home", "home"),
                    i("&Parent Directory\tBkSp", "up").enabled(self.list.parent_count() != 0),
                    Item::sep(),
                    i("&A  Documents", "docs"),
                    i(crate::platform::words::VOLUME_MENU, "root"),
                    i("&Z  Downloads", "downloads"),
                ],
            ),
            (
                "&Tree",
                vec![
                    i("E&xpand One Level\t+", "expand"),
                    i("&Collapse Branch\t-", "collapse"),
                    Item::sep(),
                    i("&Indicate Expandable Branches", "pluses").checked(self.pluses),
                ],
            ),
            (
                "&View",
                vec![
                    i("T&ree and Directory", "both").checked(self.view == View::Both),
                    i("Tr&ee Only", "tree").checked(self.view == View::Tree),
                    i("Directory &Only", "dir").checked(self.view == View::Directory),
                    Item::sep(),
                    i("&Name", "names").checked(!self.details),
                    i("&All File Details", "details").checked(self.details),
                    Item::sep(),
                    i("&Sort by Name", "name").checked(self.sort == Sort::Name),
                    i("Sort &by Type", "type").checked(self.sort == Sort::Type),
                    i("Sort by Si&ze", "size").checked(self.sort == Sort::Size),
                    i("Sort by &Date", "date").checked(self.sort == Sort::Modified),
                ],
            ),
            (
                "&Options",
                vec![
                    i("&Status Bar", "status").checked(self.status),
                    i("&Minimize on Use", "minimize").checked(self.min_on_run),
                    i("Show &Hidden Files", "hidden").checked(self.hidden),
                ],
            ),
            (
                "&Window",
                vec![
                    i("&New Window", "new"),
                    Item::sep(),
                    i("&Restore", "restore").enabled(self.state != State::Normal),
                    i("Mi&nimize", "min").enabled(self.state != State::Minimized),
                    i("Ma&ximize", "max").enabled(self.state != State::Maximized),
                    Item::sep(),
                    i("Re&fresh\tF5", "refresh"),
                ],
            ),
            (
                "&Help",
                vec![
                    i("&Contents", "help"),
                    i("&Search for Help on...", "search"),
                    i("&How to Use Help", "usage"),
                    Item::sep(),
                    i("&About File Manager...", "about"),
                ],
            ),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, _now: u64) {
        self.client.set(Rect::new(0, 0, r.w, r.h));
        self.draw_window(c, r, active);
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        let r = Rect::new(0, 0, w.max(1), h.max(1));
        if let Event::Tick(now) = e {
            self.now = now;
            if self.operation.is_some() {
                return self.poll_operation();
            }
            return self.poll(r);
        }
        if self.operation.is_some() {
            return self.super_dialog(e);
        }
        let layout = Layout::new(self, r);
        if self.select.is_some() {
            return self.select_dialog(&layout, e);
        }
        if self.system.is_some() {
            return self.system_event(&layout, &e);
        }
        if self.keyboard_frame.is_some() {
            self.key_frame(&layout, e);
            return Action::None;
        }
        if matches!(e, Event::Command("mdi_system")) {
            self.system_menu(&layout, true);
            return Action::None;
        }
        for bar in layout.bars {
            self.offset[bar.axis as usize] = bar.pos;
        }
        match e {
            Event::Down(x, y, Mouse::Left, mods, n) => return self.click(&layout, x, y, mods, n),
            Event::Up(x, y, Mouse::Left, _) => {
                if let Some(Drag::CaptionButton(hit, _)) = self.drag.take()
                    && self.frame(layout.child).hit(x, y) == hit
                {
                    self.state = if hit == chrome::Hit::Min {
                        State::Minimized
                    } else {
                        State::Maximized
                    };
                }
            }
            Event::Blur => self.drag = None,
            Event::Move(x, y, _) => self.drag_to(&layout, x, y),
            Event::Scroll(x, y, dx, dy, _) => self.wheel(&layout, x, y, dx, dy),
            Event::Key(k, m) => return self.key(&layout, k, m),
            Event::Text(text) => return self.typed(&layout, &text),
            Event::Command(cmd) => {
                let action = self.command(cmd);
                self.reveal(&Layout::new(self, r));
                return action;
            }
            _ => {}
        }
        Action::None
    }
}
