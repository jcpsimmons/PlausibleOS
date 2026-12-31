//! USER dispatch corresponding to TreeWndProc, DrivesWndProc and DirWndProc.
//! Rectangles in this module are relative to the File Manager client.
use super::*;

impl Files {
    pub(super) fn reveal(&mut self, l: &Layout) {
        use Axis::*;
        let mut offset = self.offset;
        let mut reveal = |axis: Axis, start: i32, end: i32| {
            let bar = l.bars[axis as usize];
            let new = if start < bar.pos {
                start
            } else if end > bar.pos + bar.page {
                (end - bar.page).min(start)
            } else {
                bar.pos
            };
            offset[axis as usize] = new.clamp(0, bar.max);
        };
        if let Some(d) = self.tree_at(self.tree_sel) {
            reveal(TreeY, self.tree_sel as i32, self.tree_sel as i32 + 1);
            let x = d.depth * 2 * FONT.advance('M');
            reveal(TreeX, x, x + 25 + FONT.width(&d.label));
        }
        if self.focus == Focus::Directory {
            let index = self.caret as i32;
            if self.details {
                reveal(ListY, index, index + 1);
            } else {
                reveal(ListX, index / l.rows, index / l.rows + 1);
            }
        }
        self.offset = offset;
    }

    fn select(&mut self, index: usize, m: Mods) {
        if index >= self.list.count() {
            return;
        }
        self.caret = index;
        if m.shift {
            if !m.shortcut() {
                self.selection.clear();
            }
            self.selection
                .extend(self.anchor.min(index)..=self.anchor.max(index));
        } else {
            self.anchor = index;
            if !m.shortcut() {
                self.selection.clear();
            }
            if !self.selection.insert(index) {
                self.selection.remove(&index);
            }
        }
        self.selection_stats();
    }

    fn scroll_down(&mut self, s: Scroll, x: i32, y: i32) {
        if s.max == 0 {
            return;
        }
        let coord = s.relative(x, y);
        let delta = if coord < BAR {
            -s.step
        } else if coord >= s.length() - BAR - 1 {
            s.step
        } else if coord < s.thumb() {
            -s.page
        } else if coord >= s.thumb() + BAR {
            s.page
        } else {
            self.drag = Some(Drag::Thumb(s.axis, coord - s.thumb()));
            return;
        };
        self.offset[s.axis as usize] = (s.pos + delta).clamp(0, s.max);
    }

    pub(super) fn click(&mut self, l: &Layout, x: i32, y: i32, m: Mods, n: u8) -> Action {
        self.drag = None;
        self.prefix.clear();
        if self.state == State::Minimized {
            if self.minimized_rect(l.desktop).contains(x, y) {
                self.state = State::Normal;
            }
            return Action::None;
        }
        let hit = if self.mdi_maximized() {
            chrome::Hit::Client
        } else {
            self.frame(l.child).hit(x, y)
        };
        match hit {
            chrome::Hit::System if n >= 2 => return Action::Close,
            chrome::Hit::System => self.system_menu(l, false),
            chrome::Hit::Min | chrome::Hit::Max => self.drag = Some(Drag::CaptionButton(hit, true)),
            chrome::Hit::Caption if n >= 2 => self.state = State::Maximized,
            chrome::Hit::Caption | chrome::Hit::Size(_, _) if self.state == State::Normal => {
                self.drag = Some(Drag::Frame {
                    origin: (x, y),
                    frame: l.child,
                    hit,
                });
            }
            chrome::Hit::Client => {
                if let Some(drive) = drive_from_point(l.drives, x, y) {
                    self.focus = Focus::Drives;
                    self.drive_focus = drive;
                    self.drive(drive);
                } else if l.divider.contains(x, y) {
                    self.drag = Some(Drag::Split);
                } else if let Some(bar) = l.bars.iter().find(|s| s.rect.contains(x, y)) {
                    self.scroll_down(*bar, x, y);
                } else if l.tree.contains(x, y) {
                    let row = ((y - l.tree.y) / ITEM + l.pos(Axis::TreeY)) as usize;
                    if row < self.tree_len() {
                        self.focus = Focus::Tree;
                        self.tree_sel = row;
                        if row == self.list.current {
                            if n >= 2 || self.pluses {
                                self.collapsed = !self.collapsed;
                            }
                        } else {
                            return self.open();
                        }
                    }
                } else if l.files.contains(x, y) {
                    self.focus = Focus::Directory;
                    if let Some(index) = l
                        .file_at(x, y, self.details)
                        .filter(|&i| i < self.list.count())
                    {
                        self.select(index, m);
                        if n >= 2 {
                            return self.open();
                        }
                    } else if !m.shortcut() && !m.shift {
                        self.selection.clear();
                        self.selection_stats();
                    }
                }
            }
            _ => {}
        }
        Action::None
    }

    pub(super) fn drag_to(&mut self, l: &Layout, x: i32, y: i32) {
        match self.drag {
            Some(Drag::CaptionButton(hit, _)) => {
                let pressed = self.frame(l.child).hit(x, y) == hit;
                self.drag = Some(Drag::CaptionButton(hit, pressed));
            }
            Some(Drag::Frame { origin, frame, hit }) => {
                let (dx, dy) = (x - origin.0, y - origin.1);
                let d = l.desktop;
                let mut rect = frame;
                if let chrome::Hit::Size(sx, sy) = hit {
                    let min_w = frame.w.min(220);
                    let min_h = frame.h.min(130);
                    if sx < 0 {
                        rect.x = (frame.x + dx).clamp(0, frame.right() - min_w);
                        rect.w = frame.right() - rect.x;
                    }
                    if sy < 0 {
                        rect.y = (frame.y + dy).clamp(0, frame.bottom() - min_h);
                        rect.h = frame.bottom() - rect.y;
                    }
                    if sx > 0 {
                        rect.w = (frame.w + dx).clamp(min_w, (d.w - frame.x).max(min_w));
                    }
                    if sy > 0 {
                        rect.h = (frame.h + dy).clamp(min_h, (d.h - frame.y).max(min_h));
                    }
                } else {
                    rect.x = (frame.x + dx).clamp(0, (d.w - frame.w).max(0));
                    rect.y = (frame.y + dy).clamp(0, (d.h - frame.h).max(0));
                }
                self.normal = rect;
            }
            Some(Drag::Split) => {
                // WFTREE.C ResizeSplit suppresses panes at two drive widths.
                let split = x - l.drives.x;
                self.view = if split <= DRIVE_W * 2 {
                    View::Directory
                } else if l.drives.w - split <= DRIVE_W * 2 {
                    View::Tree
                } else {
                    View::Both
                };
                if self.view == View::Directory {
                    self.focus = Focus::Directory;
                }
                if self.view == View::Tree {
                    self.focus = Focus::Tree;
                }
                self.split = Some(split);
            }
            Some(Drag::Thumb(axis, grab)) => {
                let s = l.bars[axis as usize];
                self.offset[axis as usize] = s.drag_to(s.relative(x, y) - grab);
            }
            None => {}
        }
    }

    pub(super) fn wheel(&mut self, l: &Layout, x: i32, y: i32, dx: i32, dy: i32) {
        if self.state == State::Minimized {
            return;
        }
        let axis = if l.tree.contains(x, y) {
            if dx.unsigned_abs() > dy.unsigned_abs() {
                Axis::TreeX
            } else {
                Axis::TreeY
            }
        } else if l.files.contains(x, y) {
            if self.details && dy.unsigned_abs() >= dx.unsigned_abs() {
                Axis::ListY
            } else {
                Axis::ListX
            }
        } else {
            return;
        };
        let bar = l.bars[axis as usize];
        let lines = if dx.unsigned_abs() > dy.unsigned_abs() {
            dx
        } else {
            dy
        };
        self.offset[axis as usize] = bar
            .pos
            .saturating_sub(lines.saturating_mul(bar.step))
            .clamp(0, bar.max);
    }

    fn cycle_focus(&mut self, back: bool) {
        use Focus::*;
        let next = |f| match (f, back) {
            (Drives, false) | (Directory, true) => Tree,
            (Tree, false) | (Drives, true) => Directory,
            (Directory, false) | (Tree, true) => Drives,
        };
        self.focus = next(self.focus);
        if matches!(
            (self.focus, self.view),
            (Tree, View::Directory) | (Directory, View::Tree)
        ) {
            self.focus = next(self.focus);
        }
    }

    /// TREECTL.C WM_VKEYTOITEM uses the parent pointer. In the flattened
    /// native tree, siblings are consecutive equal depths after skipping
    /// descendants. A shallower row ends that sibling group.
    fn tree_arrow(&self, key: Key) -> usize {
        let row = self.tree_sel;
        let Some(selected) = self.tree_at(row) else {
            return self.list.current;
        };
        let depth = selected.depth;
        let first_peer = |index: &usize| self.tree_at(*index).is_some_and(|d| d.depth <= depth);
        let next = match key {
            Key::Left => (0..row)
                .rev()
                .find(|&i| self.tree_at(i).is_some_and(|d| d.depth < depth)),
            Key::Right => self
                .tree_at(row + 1)
                .filter(|d| d.depth > depth)
                .map(|_| row + 1),
            Key::Up => (0..row)
                .rev()
                .find(first_peer)
                .filter(|&i| self.tree_at(i).unwrap().depth == depth),
            Key::Down => (row + 1..self.tree_len())
                .find(first_peer)
                .filter(|&i| self.tree_at(i).unwrap().depth == depth),
            _ => None,
        };
        next.unwrap_or(row)
    }

    pub(super) fn key(&mut self, l: &Layout, k: Key, m: Mods) -> Action {
        match k {
            Key::Char('\\') if m.shortcut() => return self.command("deselect_all"),
            Key::Char('a' | '/') if m.shortcut() => return self.command("select_all"),
            Key::Char('c') if m.shortcut() => return self.copy_paths(),
            Key::Char('i') if m.shortcut() => return self.properties(),
            Key::Char('o') if m.shortcut() => return self.open(),
            Key::Char('h') if m.shortcut() => return self.command("home"),
            Key::Char('r') if m.shortcut() => return self.command("refresh"),
            Key::F(4) if m.ctrl => return Action::Close,
            Key::Char('-') if m.alt => {
                self.system_menu(l, true);
                return Action::None;
            }
            Key::F(5) => return self.command("refresh"),
            Key::F(7) => return self.command("move"),
            Key::F(8) => return self.command("copy"),
            Key::Delete if self.focus == Focus::Directory => return self.command("delete"),
            Key::F(1) => return self.command("help"),
            Key::Enter if m.alt => return self.properties(),
            Key::Enter if self.state == State::Minimized => return self.command("restore"),
            Key::Space if self.focus == Focus::Drives => return self.open(),
            Key::Enter => return self.open(),
            Key::Backspace => return self.command("up"),
            Key::Up if m.cmd => return self.command("up"),
            Key::Down if m.cmd => return self.open(),
            Key::Tab | Key::F(6) => self.cycle_focus(m.shift),
            Key::Escape => {
                self.drag = None;
                self.prefix.clear();
                self.cancel_pending();
                return Action::None;
            }
            Key::Up
            | Key::Down
            | Key::PageUp
            | Key::PageDown
            | Key::Home
            | Key::End
            | Key::Left
            | Key::Right
            | Key::Space => {
                let (count, index) = match self.focus {
                    Focus::Drives => (DRIVES.len(), self.drive_focus),
                    Focus::Tree => (self.tree_len(), self.tree_sel),
                    Focus::Directory => (self.list.count(), self.caret),
                };
                if count == 0 {
                    return Action::None;
                }
                let step = if self.focus == Focus::Directory && !self.details {
                    l.rows
                } else {
                    1
                };
                let page = if self.focus == Focus::Directory && !self.details {
                    l.rows * (l.files.w / l.column).max(1)
                } else {
                    l.rows
                };
                let index = index as i32;
                let next = match k {
                    Key::Left | Key::Right if self.focus == Focus::Tree => {
                        self.tree_arrow(k) as i32
                    }
                    Key::Up | Key::Down if m.ctrl && self.focus == Focus::Tree => {
                        self.tree_arrow(k) as i32
                    }
                    Key::Up => index - 1,
                    Key::Down => index + 1,
                    Key::PageUp => index - page,
                    Key::PageDown => index + page,
                    Key::Home => 0,
                    Key::End => count as i32 - 1,
                    Key::Left => index - step,
                    Key::Right => index + step,
                    _ => index,
                }
                .clamp(0, count as i32 - 1) as usize;
                match self.focus {
                    Focus::Drives => self.drive_focus = next,
                    Focus::Tree => self.tree_sel = next,
                    Focus::Directory => self.select(next, m),
                }
            }
            _ => return Action::None,
        }
        self.prefix.clear();
        self.reveal(l);
        Action::None
    }

    pub(super) fn typed(&mut self, l: &Layout, text: &str) -> Action {
        if self.focus == Focus::Drives {
            // WFDRIVES.C KeyToItem. Only accept mapped letters.
            if let Some(n) = DRIVES
                .iter()
                .position(|letter| letter.eq_ignore_ascii_case(text))
            {
                self.drive_focus = n;
                self.drive(n);
            }
            return Action::None;
        }
        if text == "+" {
            return self.command("expand");
        }
        if text == "-" {
            return self.command("collapse");
        }
        if self.focus == Focus::Tree && text == "\\" {
            self.tree_sel = 0;
            self.prefix.clear();
            self.reveal(l);
            return Action::None;
        }
        if text.trim().is_empty() {
            return Action::None;
        }
        if self.now.saturating_sub(self.last_typed) > 800 || self.prefix.len() >= 255 {
            self.prefix.clear();
        }
        self.last_typed = self.now;
        let typed = text.to_lowercase();
        if self.prefix == typed {
            self.prefix.clear();
        }
        // WFDIR.C and TREECTL.C WM_CHARTOITEM cycle through rows,
        // starting immediately after the caret and wrapping at the end.
        // Also allow typing a longer prefix for native long filenames.
        let (count, current) = if self.focus == Focus::Tree {
            (self.tree_len(), self.tree_sel)
        } else {
            (self.list.count(), self.caret)
        };
        let search = |this: &Files, s: &str, cycle: bool| {
            let start = current + usize::from(cycle);
            (0..count).map(|n| (start + n) % count).find(|&i| {
                if this.focus == Focus::Directory {
                    this.list
                        .item(i)
                        .is_some_and(|item| item.folded.starts_with(s))
                } else {
                    this.tree_at(i)
                        .is_some_and(|node| node.label.to_lowercase().starts_with(s))
                }
            })
        };
        let cycle = self.prefix.is_empty();
        self.prefix.push_str(&typed);
        let mut found = search(self, &self.prefix, cycle);
        if found.is_none() && !cycle {
            self.prefix = typed;
            found = search(self, &self.prefix, true);
        }
        if let Some(index) = found {
            if self.focus == Focus::Directory {
                self.select(index, Mods::default());
            } else {
                self.tree_sel = index;
            }
            self.reveal(l);
        }
        Action::None
    }
}
