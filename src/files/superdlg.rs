//! WIN31/CORE/SHELL/WINFILE/WFDLGS2.C SuperDlgProc, EnableCopy,
//! MakeDirDlgProc, and WFUTIL.C SetDlgDirectory. Coordinates use the
//! USA WINFILE.DLG MAKEDIRDLG and MOVECOPYDLG templates at 96 dpi.
use super::operations::{self, Operation, Plan};
use super::*;
use crate::notepad::dialogs::{self, Field, LABEL, Position};
use std::{
    io,
    sync::mpsc::{Receiver, TryRecvError},
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Control {
    To,
    From,
    Accept,
    Cancel,
    Help,
    File,
    Clipboard,
}

const TO: Rect = Rect::new(70, 76, 242, 20);
const FROM: Rect = Rect::new(70, 53, 242, 20);
const NAME: Rect = Rect::new(58, 60, 158, 20);
const COPY_FILE: Rect = Rect::new(51, 77, 17, 17);
const COPY_CLIPBOARD: Rect = Rect::new(51, 100, 128, 20);
const CONFIRM_WIDTH: i32 = 440;
const CONFIRM_LIMIT: usize = 15;

struct Confirm {
    plan: Plan,
    pos: Position,
    lines: Vec<String>,
    first: usize,
    focus: usize,
    pressed: Option<usize>,
}

impl Confirm {
    /// WFCOPY.C ConfirmDialog. Include both resolved Mac paths and require
    /// an explicit Yes, including for Create Directory and Copy. The native
    /// single-file operation has no Yes to All button.
    fn new(plan: Plan, op: Operation) -> Self {
        let mut lines = vec![];
        let mut wrap = |text: String| {
            let mut line = String::new();
            let mut width = 0;
            for ch in text.chars() {
                let advance = LABEL.advance(ch);
                if width + advance > CONFIRM_WIDTH - 38 {
                    lines.push(std::mem::take(&mut line));
                    width = 0;
                }
                line.push(ch);
                width += advance;
            }
            lines.push(line);
        };
        if let Some(src) = plan.source() {
            wrap(format!("From: {}", src.display()));
        }
        if op == Operation::Delete {
            wrap("Move to Trash. It can be put back later.".into());
        } else {
            wrap(format!("To: {}", plan.dest.display()));
        }
        let mut pos = Position::default();
        pos.open(Rect::new(
            74,
            86,
            CONFIRM_WIDTH,
            91 + 16 * lines.len().min(CONFIRM_LIMIT) as i32,
        ));
        Self {
            plan,
            pos,
            lines,
            first: 0,
            focus: 1,
            pressed: None,
        }
    }
    fn buttons(p: Rect) -> [Rect; 3] {
        [0, 1, 2].map(|i| Rect::new(p.x + 91 + 92 * i, p.bottom() - 36, 74, 23))
    }
    fn draw(&self, c: &mut Canvas, r: Rect, op: Operation) {
        let p = self.pos.place(c, r);
        let title = match op {
            Operation::Create => "Confirm Create Directory",
            Operation::Rename => "Confirm File Rename",
            Operation::Move => "Confirm File Move",
            Operation::Copy => "Confirm File Copy",
            Operation::Delete => "Confirm File Delete",
        };
        dialogs::frame(c, p, title, true);
        for (row, line) in self
            .lines
            .iter()
            .skip(self.first)
            .take(CONFIRM_LIMIT)
            .enumerate()
        {
            c.text(p.x + 16, p.y + 35 + 16 * row as i32, line, LABEL, BLACK);
        }
        if self.lines.len() > CONFIRM_LIMIT {
            c.text(
                p.x + 16,
                p.bottom() - 54,
                "Page Up and Page Down show the rest of the paths.",
                FONT,
                BLACK,
            );
        }
        for (i, b) in Self::buttons(p).into_iter().enumerate() {
            c.button_with(
                b,
                ["&Yes", "&No", "Cancel"][i],
                ButtonStyle {
                    pressed: self.pressed == Some(i),
                    focused: i == self.focus,
                    default: i == self.focus,
                    ..Default::default()
                },
            );
        }
    }
    fn event(&mut self, e: &Event) -> Option<usize> {
        if self.pos.drag(e) {
            return None;
        }
        let p = self.pos.rect();
        let hit = |x, y| Self::buttons(p).iter().position(|b| b.contains(x, y));
        let max_scroll = self.lines.len().saturating_sub(CONFIRM_LIMIT);
        match *e {
            Event::Key(Key::Escape, _) => return Some(2),
            Event::Key(Key::Char('y'), m) if !m.shortcut() => return Some(0),
            Event::Key(Key::Char('n'), m) if !m.shortcut() => return Some(1),
            Event::Key(Key::Enter | Key::Space, _) => return Some(self.focus),
            Event::Key(Key::Left | Key::Up, _) => self.focus = (self.focus + 2) % 3,
            Event::Key(Key::Right | Key::Down, _) => self.focus = (self.focus + 1) % 3,
            Event::Key(Key::Tab, m) => self.focus = (self.focus + if m.shift { 2 } else { 1 }) % 3,
            Event::Key(Key::PageDown, _) => {
                self.first = (self.first + CONFIRM_LIMIT).min(max_scroll)
            }
            Event::Key(Key::PageUp, _) => self.first = self.first.saturating_sub(CONFIRM_LIMIT),
            Event::Scroll(_, _, _, dy, _) => {
                self.first = self
                    .first
                    .saturating_add_signed(-(dy as isize))
                    .min(max_scroll)
            }
            Event::Down(x, y, Mouse::Left, _, n) => {
                if n >= 2 && Rect::new(p.x + 6, p.y + 5, 19, 18).contains(x, y) {
                    return Some(2);
                }
                self.pressed = hit(x, y);
                if let Some(i) = self.pressed {
                    self.focus = i;
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                return self.pressed.take().filter(|&i| hit(x, y) == Some(i));
            }
            Event::Blur => self.pressed = None,
            _ => {}
        }
        None
    }
}

pub(super) struct SuperDialog {
    op: Operation,
    pos: Position,
    current: String,
    from: Field,
    to: Field,
    focus: Control,
    pressed: Option<Control>,
    clipboard: bool,
    confirm: Option<Confirm>,
    running: Option<Receiver<io::Result<PathBuf>>>,
}

impl SuperDialog {
    fn new(op: Operation, loc: &Location, name: &str) -> Self {
        let single = matches!(op, Operation::Create | Operation::Delete);
        let mut pos = Position::default();
        pos.open(if single {
            Rect::new(28, 9, 360, 131)
        } else {
            Rect::new(76, 72, 414, 133)
        });
        let mut from = Field::default();
        from.set_text(&operations::check_escapes(name));
        let mut to = Field::default();
        if op == Operation::Delete {
            to.set_text(&operations::check_escapes(name));
            to.select_all();
        }
        let current = loc.title();
        let mut dir = current.trim_end_matches("*.*");
        if dir.len() > 3 {
            dir = dir.trim_end_matches('\\');
        }
        let available = if single { 270 } else { 318 };
        let current = format!(
            "Current Directory: {}",
            compact_path(dir, available - LABEL.width("Current Directory: %s"))
        );
        Self {
            op,
            pos,
            current,
            from,
            to,
            focus: Control::To,
            pressed: None,
            clipboard: false,
            confirm: None,
            running: None,
        }
    }
    fn name_rect(&self) -> Rect {
        if matches!(self.op, Operation::Create | Operation::Delete) {
            NAME
        } else {
            TO
        }
    }
    fn buttons(&self) -> [(Control, Rect, &'static str); 3] {
        let single = matches!(self.op, Operation::Create | Operation::Delete);
        let x = if single { 280 } else { 329 };
        [
            (Control::Accept, Rect::new(x, 34, 70, 23), "OK"),
            (Control::Cancel, Rect::new(x, 61, 70, 23), "Cancel"),
            (
                Control::Help,
                Rect::new(x, if single { 94 } else { 96 }, 70, 23),
                "&Help",
            ),
        ]
    }
    fn control(&self, x: i32, y: i32) -> Option<Control> {
        let p = self.pos.rect();
        let (x, y) = (x - p.x, y - p.y);
        if self.name_rect().contains(x, y) {
            return Some(Control::To);
        }
        if !matches!(self.op, Operation::Create | Operation::Delete) && FROM.contains(x, y) {
            return Some(Control::From);
        }
        if self.op == Operation::Copy {
            if COPY_FILE.contains(x, y) {
                return Some(Control::File);
            }
            if COPY_CLIPBOARD.contains(x, y) {
                return Some(Control::Clipboard);
            }
        }
        self.buttons()
            .into_iter()
            .find(|(_, r, _)| r.contains(x, y))
            .map(|(id, _, _)| id)
    }
    pub fn cursor(&self, x: i32, y: i32) -> Cursor {
        if self.running.is_some() {
            Cursor::Wait
        } else if self.confirm.is_none()
            && matches!(self.control(x, y), Some(Control::To | Control::From))
        {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }
    pub fn draw(&self, c: &mut Canvas, r: Rect, now: u64) {
        let p = self.pos.place(c, r);
        let active = self.confirm.is_none() && self.running.is_none();
        dialogs::frame(c, p, self.op.title(), active);
        c.push_clip(Rect::new(p.x + 10, p.y + 34, p.w - 101, 15));
        c.text(p.x + 10, p.y + 34, &self.current, LABEL, BLACK);
        c.pop_clip();
        if self.op == Operation::Create {
            dialogs::label(c, p.x + 10, p.y + 61, "&Name:");
        } else if self.op == Operation::Delete {
            dialogs::label(c, p.x + 10, p.y + 61, "&Delete:");
        } else {
            dialogs::label(c, p.x + 10, p.y + 55, "&From:");
            self.from.draw(
                c,
                FROM.offset(p.x, p.y),
                active && self.focus == Control::From,
                now,
            );
            dialogs::label(c, p.x + 10, p.y + 78, "&To:");
        }
        self.to.draw(
            c,
            self.name_rect().offset(p.x, p.y),
            active && self.focus == Control::To,
            now,
        );
        if self.running.is_some() {
            let status = match self.op {
                Operation::Create => "Creating directory...",
                Operation::Move => "Moving...",
                Operation::Copy => "Copying...",
                Operation::Rename => "Renaming...",
                Operation::Delete => "Moving to Trash...",
            };
            c.text(p.x + 10, p.y + 103, status, LABEL, BLACK);
        } else if self.op == Operation::Copy {
            radio(c, p.x + 51, p.y + 79, !self.clipboard);
            radio(c, p.x + 51, p.y + 103, self.clipboard);
            dialogs::label(c, p.x + 69, p.y + 104, "&Copy to Clipboard");
        }
        let default = match self.focus {
            Control::Cancel | Control::Help => self.focus,
            _ => Control::Accept,
        };
        for (id, b, label) in self.buttons() {
            c.button_with(
                b.offset(p.x, p.y),
                label,
                ButtonStyle {
                    pressed: self.pressed == Some(id),
                    focused: active && self.focus == id,
                    default: default == id,
                    disabled: self.running.is_some(),
                    ..Default::default()
                },
            );
        }
        if let Some(confirm) = &self.confirm {
            confirm.draw(c, r, self.op);
        }
    }
    fn focus(&mut self, id: Control) {
        self.focus = id;
        match id {
            Control::To | Control::File => {
                self.clipboard = false;
                self.focus = Control::To;
                self.to.select_all();
            }
            Control::From => self.from.select_all(),
            Control::Clipboard => self.clipboard = true,
            _ => {}
        }
    }
    fn edit(&mut self, e: &Event, now: u64) -> Action {
        let p = self.pos.rect();
        let rect = self.name_rect().offset(p.x, p.y);
        match self.focus {
            Control::To => self.to.event(e, rect, 1024, now),
            Control::From => self.from.event(e, FROM.offset(p.x, p.y), 255, now),
            _ => Action::None,
        }
    }
    fn tab(&mut self, back: bool) {
        use Control::*;
        let order: &[Control] = match self.op {
            Operation::Create | Operation::Delete => &[To, Accept, Cancel, Help],
            Operation::Copy => &[To, Clipboard, Accept, Cancel, Help, From],
            _ => &[To, Accept, Cancel, Help, From],
        };
        let i = order.iter().position(|&id| id == self.focus).unwrap_or(0);
        let count = order.len();
        self.focus(order[(i + if back { count - 1 } else { 1 }) % count]);
    }
    fn help(&self) -> Action {
        let body = match self.op {
            Operation::Create => "Enter a new directory name or path.",
            Operation::Copy => {
                "Enter a new file name or an existing directory.\nCopy to Clipboard copies the Mac path."
            }
            Operation::Move => "Enter a new file name or a directory on the same volume.",
            Operation::Rename => "Enter a new name in the current directory.",
            Operation::Delete => {
                "Move one regular file to the Trash. Files are never permanently deleted."
            }
        };
        Action::Message(
            self.op.title().into(),
            format!(
                "{body}\nExisting names cannot be replaced. Review the paths before choosing Yes."
            ),
        )
    }
}

// VGA OBM_CHECKBOXES radio-button cells.
fn radio(c: &mut Canvas, x: i32, y: i32, checked: bool) {
    for (i, radius) in [1, 3, 4, 5, 5, 6, 6, 6, 5, 5, 4, 3, 1]
        .into_iter()
        .enumerate()
    {
        let cy = y + i as i32;
        let cx = x + 6;
        let inner = match i {
            0 | 12 => 0,
            1 | 11 => 2,
            _ => radius,
        };
        c.line(cx - radius, cy, cx - inner, cy, BLACK);
        c.line(cx + inner, cy, cx + radius, cy, BLACK);
        if checked && (3..=9).contains(&i) {
            let dot = [1, 2, 3, 3, 3, 2, 1][i - 3];
            c.line(cx - dot, cy, cx + dot, cy, BLACK);
        }
    }
}

impl Files {
    pub(super) fn operation_source(&self) -> Option<&str> {
        if self.focus != Focus::Directory || self.selection.len() != 1 {
            return None;
        }
        let entry = self.list.item(*self.selection.first()?)?;
        operations::regular(entry)
            .then(|| entry.name.to_str())
            .flatten()
    }
    pub(super) fn start_operation(&mut self, op: Operation) -> Action {
        if self.pending.is_some() || self.list.folder_id.is_none() {
            return Action::None;
        }
        let from = if op == Operation::Create {
            ""
        } else {
            let Some(name) = self.operation_source() else {
                return Action::Message(
                    op.title().into(),
                    "Select one regular file in the directory pane.".into(),
                );
            };
            name
        };
        self.operation = Some(SuperDialog::new(op, &self.list.location, from));
        self.drag = None;
        Action::None
    }
    pub(super) fn poll_operation(&mut self) -> Action {
        let Some(dlg) = self.operation.as_mut() else {
            return Action::None;
        };
        let Some(rx) = dlg.running.as_ref() else {
            return Action::None;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return Action::None,
            Err(TryRecvError::Disconnected) => {
                Err(io::Error::other("The file operation was interrupted."))
            }
        };
        let title = dlg.op.title();
        let op = dlg.op;
        self.operation = None;
        self.refresh();
        match result {
            Ok(dest) => {
                if op != Operation::Delete {
                    self.reselect = Some(dest);
                }
                Action::None
            }
            Err(err) => Action::Message(title.into(), err.to_string()),
        }
    }
    pub(super) fn super_dialog(&mut self, e: Event) -> Action {
        use Control::*;
        let mut dlg = self.operation.take().unwrap();
        if dlg.running.is_some() {
            self.operation = Some(dlg);
            return Action::None;
        }
        if matches!(
            e,
            Event::Key(Key::Char('w'), Mods { cmd: true, .. })
                | Event::Key(Key::F(4), Mods { alt: true, .. })
        ) {
            return Action::None;
        }
        let mut result = Action::None;
        if let Some(confirm) = &mut dlg.confirm {
            match confirm.event(&e) {
                Some(0) => {
                    let plan = dlg.confirm.take().unwrap().plan;
                    match plan.start() {
                        Ok(rx) => dlg.running = Some(rx),
                        Err(err) => {
                            result = Action::Message(dlg.op.title().into(), err.to_string())
                        }
                    }
                }
                Some(1) => {
                    dlg.confirm = None;
                    dlg.focus(To);
                }
                Some(2) => return Action::None,
                _ => {}
            }
            self.operation = Some(dlg);
            return result;
        }
        if dlg.pos.drag(&e) {
            self.operation = Some(dlg);
            return Action::None;
        }
        let id = match e {
            Event::Key(Key::Escape, _) => Some(Cancel),
            Event::Key(Key::F(1), _) => Some(Help),
            Event::Key(Key::Char(ch), m) if m.alt => match ch {
                't' if !matches!(dlg.op, Operation::Create | Operation::Delete) => Some(To),
                'n' if dlg.op == Operation::Create => Some(To),
                'd' if dlg.op == Operation::Delete => Some(To),
                'f' if !matches!(dlg.op, Operation::Create | Operation::Delete) => Some(From),
                'c' if dlg.op == Operation::Copy => Some(Clipboard),
                'h' => Some(Help),
                _ => None,
            },
            Event::Key(Key::Enter, _) => Some(match dlg.focus {
                Cancel | Help => dlg.focus,
                _ => Accept,
            }),
            Event::Key(Key::Space, _) if !matches!(dlg.focus, From | To) => Some(dlg.focus),
            Event::Key(Key::Tab, m) => {
                dlg.tab(m.shift);
                None
            }
            Event::Key(Key::Up | Key::Down, _)
                if dlg.op == Operation::Copy && matches!(dlg.focus, Clipboard | To) =>
            {
                Some(if dlg.clipboard { To } else { Clipboard })
            }
            Event::Down(x, y, Mouse::Left, _, n) => {
                let p = dlg.pos.rect();
                if n >= 2 && Rect::new(p.x + 6, p.y + 5, 19, 18).contains(x, y) {
                    return Action::None;
                }
                if let Some(id) = dlg.control(x, y) {
                    if matches!(id, From | To) {
                        dlg.focus = id;
                        if id == To {
                            dlg.clipboard = false;
                        }
                        result = dlg.edit(&e, self.now);
                    } else {
                        dlg.pressed = Some(id);
                        dlg.focus = id;
                    }
                }
                None
            }
            Event::Up(x, y, Mouse::Left, _) if dlg.pressed.is_some() => dlg
                .pressed
                .take()
                .filter(|&id| dlg.control(x, y) == Some(id)),
            Event::Blur => {
                dlg.pressed = None;
                result = dlg.edit(&e, self.now);
                None
            }
            _ => {
                result = dlg.edit(&e, self.now);
                None
            }
        };
        match id {
            Some(Accept) => {
                if dlg.op == Operation::Copy && dlg.clipboard {
                    match operations::clipboard_path(&self.list, dlg.from.text()) {
                        Ok(path) => return Action::Copy(path.to_string_lossy().into_owned()),
                        Err(e) => result = Action::Message(dlg.op.title().into(), e.to_string()),
                    }
                } else {
                    let (from, to) = if dlg.op == Operation::Delete {
                        (dlg.to.text(), "")
                    } else {
                        (dlg.from.text(), dlg.to.text())
                    };
                    match Plan::prepare(dlg.op, &self.list, &self.home, from, to) {
                        Ok(plan) => dlg.confirm = Some(Confirm::new(plan, dlg.op)),
                        Err(e) => result = Action::Message(dlg.op.title().into(), e.to_string()),
                    }
                }
            }
            Some(Cancel) => return Action::None,
            Some(Help) => result = dlg.help(),
            Some(id) => dlg.focus(id),
            None => {}
        }
        self.operation = Some(dlg);
        result
    }
}

#[cfg(test)]
impl SuperDialog {
    pub(super) fn confirm_yes_for_test(&self) -> Rect {
        Confirm::buttons(self.confirm.as_ref().unwrap().pos.rect())[0]
    }
}
