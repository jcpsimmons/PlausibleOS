//! CORE/SHELL/CONTROL/CPOTHER.C OtherDlg, GridInit, GridOK, CheckVal.
//! The user may choose an installed wallpaper or explicitly import a BMP.
//! SystemParametersInfo changes stay local to the app. IDOK commits them.
mod pattern;
mod wallpaper;
use self::pattern::Editor;
pub(crate) use self::wallpaper::check as check_wallpaper;
pub(super) use self::{pattern::Patterns, wallpaper::Wallpaper};
use super::{
    SETTINGS, Settings,
    dialog::{Modal, check},
    widgets::{DropList, DropResult, combo, combo_arrow, group, move_index, number},
};
use crate::{
    api::*,
    gdi::*,
    notepad::{
        dialogs::{LABEL, Position, button, frame, label},
        scroll::{Bar, Part},
    },
};
use std::{cell::RefCell, path::Path};

#[derive(Clone, Default)]
pub(super) struct Profile {
    pub patterns: Patterns,
    pub wall: Wallpaper,
}
thread_local! {pub(super) static PROFILE:RefCell<Profile>=RefCell::new(Profile::default());}
pub(super) fn paint_wallpaper(c: &mut Canvas, tile: bool) {
    PROFILE.with_borrow(|p| p.wall.draw(c, tile));
}

const PATTERN: Rect = Rect::new(61, 50, 158, 20);
const EDIT: Rect = Rect::new(82, 73, 105, 23);
const FAST: Rect = Rect::new(23, 122, 205, 18);
const SAVER: Rect = Rect::new(61, 169, 158, 20);
const TEST_SAVER: Rect = Rect::new(261, 161, 77, 23);
const WALL: Rect = Rect::new(61, 237, 109, 20);
const CENTER: Rect = Rect::new(24, 263, 65, 14);
const TILE: Rect = Rect::new(100, 263, 50, 14);
const WRAP: Rect = Rect::new(191, 261, 102, 14);
const FIELDS: [Rect; 4] = [
    Rect::new(105, 191, 55, 20),
    Rect::new(254, 237, 44, 20),
    Rect::new(121, 307, 44, 20),
    Rect::new(121, 330, 44, 20),
];
const RANGES: [(i32, i32); 4] = [(1, 99), (32, 512), (0, 49), (1, 50)];
const BUTTONS: [(Rect, &str); 3] = [
    (Rect::new(275, 29, 70, 23), "OK"),
    (Rect::new(275, 57, 70, 23), "Cancel"),
    (Rect::new(275, 89, 70, 23), "&Help"),
];

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
enum Focus {
    #[default]
    Pattern,
    Edit,
    Saver,
    Number(usize),
    Wall,
    Mode,
    Wrap,
    Blink,
    Button(usize),
}
const TAB_ORDER: [Focus; 13] = [
    Focus::Pattern,
    Focus::Edit,
    Focus::Saver,
    Focus::Number(0),
    Focus::Wall,
    Focus::Mode,
    Focus::Number(1),
    Focus::Wrap,
    Focus::Number(2),
    Focus::Blink,
    Focus::Button(0),
    Focus::Button(1),
    Focus::Button(2),
];

pub(super) struct DesktopDialog {
    pos: Position,
    profile: Profile,
    staged: Settings,
    list: Option<DropList>,
    editor: Option<Editor>,
    focus: Focus,
    input: Option<String>,
    grab: Option<i32>,
    time: u64,
    blink_start: u64,
    help: bool,
    request: Option<Action>,
    held: Option<(Focus, bool)>,
}

impl DesktopDialog {
    pub fn new() -> Self {
        let mut pos = Position::default();
        pos.open(Rect::new(6, -21, 360, 367));
        Self {
            pos,
            profile: PROFILE.with_borrow(Clone::clone),
            staged: SETTINGS.get(),
            list: None,
            editor: None,
            focus: Focus::Pattern,
            input: None,
            grab: None,
            time: 0,
            blink_start: 0,
            help: false,
            request: None,
            held: None,
        }
    }
    // CursorSpeedInit and WM_HSCROLL. Position increases as the cursor's
    // half-period gets shorter, unlike the profile entry in milliseconds.
    fn blink(&self) -> u64 {
        self.staged.blink.unwrap_or(530)
    }
    fn bar(&self) -> Bar {
        Bar {
            rect: Rect::new(187, 328, 124, 17),
            vertical: false,
            position: (1200 - self.blink()) as usize,
            max: 1000,
        }
    }
    fn scroll(&mut self, part: Part) {
        let delta = match part {
            Part::Thumb(offset) => {
                self.grab = Some(offset);
                return;
            }
            Part::Previous => 20,
            Part::Next => -20,
            Part::PageBack => 250,
            Part::PageForward => -250,
        };
        self.staged.blink = Some((self.blink() as i32 + delta).clamp(200, 1200) as u64);
        self.blink_start = self.time;
    }
    fn number(&self, i: usize) -> i32 {
        match i {
            0 => self.staged.timeout,
            1 => self.staged.spacing,
            2 => self.staged.grid,
            _ => 3,
        }
    }
    fn set_number(&mut self, i: usize, value: i32) {
        let n = value.clamp(RANGES[i].0, RANGES[i].1);
        match i {
            0 => self.staged.timeout = n,
            1 => self.staged.spacing = n,
            2 => self.staged.grid = n,
            _ => (),
        }
    }
    fn commit_field(&mut self) -> bool {
        if let Focus::Number(i) = self.focus
            && let Some(s) = self.input.take()
        {
            let (lo, hi) = RANGES[i];
            if let Ok(n) = s.parse::<i32>()
                && (lo..=hi).contains(&n)
            {
                self.set_number(i, n);
            } else {
                let name = [
                    "Screen Saver Delay",
                    "Icon Spacing",
                    "Grid Granularity",
                    "Border Width",
                ][i];
                self.request = Some(Action::Message(
                    "Control Panel".into(),
                    format!("{name} must be between {lo} and {hi}."),
                ));
                return false;
            }
        }
        true
    }
    fn change_focus(&mut self, focus: Focus) -> bool {
        if self.focus != focus && !self.commit_field() {
            return false;
        }
        self.focus = focus;
        true
    }
    fn dropdown(&mut self) {
        let (anchor, len, current) = match self.focus {
            Focus::Pattern => (
                PATTERN,
                self.profile.patterns.items.len(),
                self.profile.patterns.current,
            ),
            Focus::Saver => (
                SAVER,
                super::Saver::ALL.len(),
                super::Saver::ALL
                    .iter()
                    .position(|&s| s == self.staged.saver),
            ),
            Focus::Wall => (
                WALL,
                self.profile.wall.count(),
                Some(self.profile.wall.index),
            ),
            _ => return,
        };
        self.list = Some(DropList::new(anchor, len, current, 6));
    }
    fn select(&mut self, i: usize) {
        if self.focus == Focus::Wall {
            let center_janus = self.profile.wall.index != i && i == self.profile.wall.janus_index();
            self.request = match self.profile.wall.select(i) {
                Ok(true) => Some(Action::Import("wallpaper")),
                Ok(false) => {
                    if center_janus {
                        self.staged.tile = false;
                    }
                    None
                }
                Err(error) => Some(Action::Message("Desktop".into(), error)),
            }
        } else if self.focus == Focus::Pattern {
            self.profile.patterns.current = Some(i);
        } else if self.focus == Focus::Saver
            && let Some(&saver) = super::Saver::ALL.get(i)
        {
            self.staged.saver = saver;
        }
    }

    fn activate(&mut self, focus: Focus) -> bool {
        match focus {
            Focus::Button(0) => {
                if !self.commit_field() {
                    return false;
                }
                let mut settings = SETTINGS.get();
                settings.spacing = self.staged.spacing;
                settings.grid = self.staged.grid;
                settings.wrap_titles = self.staged.wrap_titles;
                settings.blink = self.staged.blink;
                settings.timeout = self.staged.timeout;
                settings.saver = self.staged.saver;
                settings.tile = self.staged.tile;
                settings.pattern = self.profile.patterns.bits();
                SETTINGS.set(settings);
                PROFILE.with_borrow_mut(|p| *p = self.profile.clone());
                self.request = Some(super::profile::save());
                return true;
            }
            Focus::Button(1) => return true,
            Focus::Button(_) => self.help = true,
            Focus::Edit => {
                self.editor = Some(Editor::new(self.profile.patterns.clone(), self.pos.rect()))
            }
            Focus::Mode => self.staged.tile = !self.staged.tile,
            Focus::Wrap => self.staged.wrap_titles = !self.staged.wrap_titles,
            Focus::Pattern | Focus::Saver | Focus::Wall => self.dropdown(),
            _ => {}
        }
        false
    }
    fn key(&mut self, k: Key, m: Mods) -> bool {
        match k {
            Key::Escape => return true,
            Key::Enter => {
                return self.activate(if matches!(self.focus, Focus::Button(_) | Focus::Edit) {
                    self.focus
                } else {
                    Focus::Button(0)
                });
            }
            Key::Space => return self.activate(self.focus),
            Key::Tab => {
                let n = TAB_ORDER.len();
                let i = TAB_ORDER.iter().position(|&f| f == self.focus).unwrap_or(0);
                self.change_focus(TAB_ORDER[(i + if m.shift { n - 1 } else { 1 }) % n]);
            }
            Key::F(1) => self.help = true,
            Key::F(4) => self.dropdown(),
            Key::Down if m.alt => self.dropdown(),
            Key::Char(ch) if m.alt => {
                let f = match ch {
                    'n' => Focus::Pattern,
                    'p' => Focus::Edit,
                    'a' => Focus::Saver,
                    'e' if self.staged.saver != super::Saver::None => {
                        self.request = Some(Action::PreviewSaver(self.staged.saver));
                        return false;
                    }
                    'd' => Focus::Number(0),
                    'f' => Focus::Wall,
                    'c' | 't' => Focus::Mode,
                    's' => Focus::Number(1),
                    'w' => Focus::Wrap,
                    'g' => Focus::Number(2),
                    'r' => Focus::Blink,
                    'h' => Focus::Button(2),
                    _ => return false,
                };
                if self.change_focus(f) {
                    if f == Focus::Mode {
                        self.staged.tile = ch == 't'
                    } else if matches!(f, Focus::Edit | Focus::Wrap | Focus::Button(2)) {
                        return self.activate(f);
                    }
                }
            }
            _ => match self.focus {
                Focus::Blink => match k {
                    Key::Left => self.scroll(Part::Previous),
                    Key::Right => self.scroll(Part::Next),
                    Key::PageUp => self.scroll(Part::PageBack),
                    Key::PageDown => self.scroll(Part::PageForward),
                    Key::Home => self.staged.blink = Some(200),
                    Key::End => self.staged.blink = Some(1200),
                    _ => {}
                },
                Focus::Number(i) => {
                    if k == Key::Backspace {
                        self.input.get_or_insert_default().pop();
                    } else if matches!(k, Key::Up | Key::Down | Key::PageUp | Key::PageDown) {
                        let value = self.number(i);
                        self.input = None;
                        self.set_number(
                            i,
                            value
                                + match k {
                                    Key::Up => 1,
                                    Key::Down => -1,
                                    Key::PageUp => 5,
                                    _ => -5,
                                },
                        );
                    }
                }
                Focus::Mode if matches!(k, Key::Left | Key::Right) => {
                    self.staged.tile = k == Key::Right
                }
                Focus::Pattern | Focus::Wall | Focus::Saver
                    if matches!(
                        k,
                        Key::Down | Key::Up | Key::Home | Key::End | Key::PageUp | Key::PageDown
                    ) =>
                {
                    let next = if self.focus == Focus::Pattern {
                        let patterns = &self.profile.patterns;
                        move_index(k, patterns.current, patterns.items.len(), 6)
                    } else if self.focus == Focus::Saver {
                        let current = super::Saver::ALL
                            .iter()
                            .position(|&s| s == self.staged.saver);
                        move_index(k, current, super::Saver::ALL.len(), 6)
                    } else {
                        let wall = &self.profile.wall;
                        let mut next = move_index(k, Some(wall.index), wall.count(), 6);
                        // Browse requires an explicit click or dropdown choice.
                        if next == wall.browse_index() {
                            if next < wall.index {
                                next -= 1;
                            } else {
                                next += 1;
                            }
                        }
                        next
                    };
                    self.select(next);
                }
                _ => {}
            },
        }
        false
    }

    fn hit_button(x: i32, y: i32) -> Option<Focus> {
        if EDIT.contains(x, y) {
            return Some(Focus::Edit);
        }
        BUTTONS
            .iter()
            .position(|(r, _)| r.contains(x, y))
            .map(Focus::Button)
    }

    fn down(&mut self, x: i32, y: i32) {
        if let Some(f) = Self::hit_button(x, y) {
            if f == Focus::Button(1) || self.change_focus(f) {
                self.held = Some((f, true))
            }
            return;
        }
        if TEST_SAVER.contains(x, y) && self.staged.saver != super::Saver::None {
            self.request = Some(Action::PreviewSaver(self.staged.saver));
            return;
        }
        for (rect, f) in [
            (PATTERN, Focus::Pattern),
            (SAVER, Focus::Saver),
            (WALL, Focus::Wall),
        ] {
            if rect.contains(x, y) && self.change_focus(f) {
                self.dropdown();
                return;
            }
        }
        if WRAP.contains(x, y) && self.change_focus(Focus::Wrap) {
            self.staged.wrap_titles = !self.staged.wrap_titles
        }
        if (CENTER.contains(x, y) || TILE.contains(x, y)) && self.change_focus(Focus::Mode) {
            self.staged.tile = TILE.contains(x, y);
        }
        let bar = self.bar();
        if bar.rect.contains(x, y) && self.change_focus(Focus::Blink) {
            self.scroll(bar.hit(bar.along(x, y)))
        }
        if FAST.contains(x, y) || FIELDS[3].contains(x, y) {
            self.help = true
        }
        for (i, b) in FIELDS.iter().enumerate().take(3) {
            if b.contains(x, y) && self.change_focus(Focus::Number(i)) && x >= b.right() - 13 {
                self.input = None;
                self.set_number(i, self.number(i) + if y - b.y < 10 { 1 } else { -1 });
            }
        }
    }
}

impl Modal for DesktopDialog {
    fn take_request(&mut self) -> Action {
        self.request.take().unwrap_or(Action::None)
    }
    fn import(&mut self, path: &Path) -> Result<(), String> {
        self.profile.wall.import(path)
    }
    fn event(&mut self, e: Event) -> bool {
        if let Event::Tick(t) = e {
            self.time = t
        }
        if let Some(editor) = &mut self.editor {
            let result = editor.event(&e, self.time);
            self.request = editor.request.take();
            if let Some(ok) = result {
                // PatternDlgProc rebuilds the parent combo even on Cancel.
                // Keep those edits in the parent until Desktop's own OK.
                let mut patterns = editor.patterns.clone();
                if !ok {
                    patterns.restore_selection(&self.profile.patterns);
                }
                self.profile.patterns = patterns;
                self.editor = None;
                self.focus = Focus::Pattern;
            }
            return false;
        }
        if self.help {
            if matches!(e, Event::Key(..) | Event::Down(..)) {
                self.help = false
            }
            return false;
        }
        if let Some(list) = &mut self.list {
            match list.event(&e, self.pos.rect()) {
                DropResult::Pending => {}
                DropResult::Cancel => self.list = None,
                DropResult::Select(i) => {
                    self.select(i);
                    self.list = None
                }
            }
            return false;
        }
        if self.pos.drag(&e) {
            return false;
        }
        let r = self.pos.rect();
        match e {
            Event::Key(k, m) => return self.key(k, m),
            Event::Text(s) => {
                if let Focus::Number(i) = self.focus {
                    let limit = if i == 1 { 3 } else { 2 };
                    let digits = s.chars().filter(char::is_ascii_digit).collect::<String>();
                    if !digits.is_empty() {
                        let field = self.input.get_or_insert_default();
                        field.extend(digits.chars().take(limit - field.len()));
                    }
                } else if matches!(self.focus, Focus::Pattern | Focus::Wall)
                    && let Some(ch) = s.chars().next()
                {
                    let patterns = &self.profile.patterns;
                    let wall = &self.profile.wall;
                    let (len, start) = if self.focus == Focus::Wall {
                        (wall.count(), wall.index + 1)
                    } else {
                        (patterns.items.len(), patterns.current.map_or(0, |i| i + 1))
                    };
                    if let Some(i) = (0..len).map(|i| (i + start) % len).find(|&i| {
                        let name = if self.focus == Focus::Wall {
                            if i == wall.browse_index() {
                                return false;
                            }
                            wall.name(i)
                        } else {
                            &patterns.items[i].0
                        };
                        name.chars()
                            .next()
                            .is_some_and(|v| v.eq_ignore_ascii_case(&ch))
                    }) {
                        self.select(i)
                    }
                }
            }
            Event::Down(x, y, Mouse::Left, _, count) => {
                if count >= 2 && Rect::new(5, 4, 20, 20).contains(x - r.x, y - r.y) {
                    return true;
                }
                self.down(x - r.x, y - r.y);
            }
            Event::Move(x, y, _) => {
                if let Some((id, _)) = self.held {
                    self.held = Some((id, Self::hit_button(x - r.x, y - r.y) == Some(id)));
                }
                if let Some(grab) = self.grab {
                    let bar = self.bar();
                    self.staged.blink =
                        Some(1200 - bar.drag(bar.along(x - r.x, y - r.y), grab) as u64);
                    self.blink_start = self.time;
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                self.grab = None;
                if let Some((id, _)) = self.held.take()
                    && Self::hit_button(x - r.x, y - r.y) == Some(id)
                {
                    return self.activate(id);
                }
            }
            Event::Blur => {
                self.grab = None;
                self.held = None;
            }
            _ => {}
        }
        false
    }
    fn draw(&self, c: &mut Canvas, client: Rect) {
        let r = self.pos.place(c, client);
        let at = |rect: Rect| rect.offset(r.x, r.y);
        frame(c, r, "Desktop", self.editor.is_none());
        if self.help {
            for (i, line) in [
                "Select a pattern or use Edit Pattern to draw one.",
                "Choose a wallpaper or use Browse to open a BMP.",
                "Press J in the File box for the Janus wallpaper.",
                "Center places it once. Tile repeats it.",
                "Imported BMPs last for this session only.",
                "",
                "The grid, icons and cursor settings affect this desktop.",
                "Window borders and task switching are fixed.",
                "Choose Starfield or Mystify and a delay in minutes.",
                "",
                "Press any key or click to return.",
            ]
            .iter()
            .enumerate()
            {
                label(c, r.x + 16, r.y + 50 + i as i32 * 20, line)
            }
            return;
        }
        for (b, title) in [
            (Rect::new(12, 40, 228, 59), "Pattern"),
            (Rect::new(12, 108, 228, 38), "Applications"),
            (Rect::new(12, 155, 336, 59), "Screen Saver"),
            (Rect::new(12, 223, 165, 59), "Wallpaper"),
            (Rect::new(184, 223, 165, 59), "Icons"),
            (Rect::new(184, 293, 165, 62), "Cursor Blink &Rate"),
            (Rect::new(12, 293, 165, 62), "Sizing Grid"),
        ] {
            group(c, at(b), title)
        }
        for (x, y, title) in [
            (23, 53, "&Name:"),
            (41, 125, "Fast \"A&lt+Tab\" Switching"),
            (23, 170, "N&ame:"),
            (21, 195, "&Delay:"),
            (166, 195, "Minutes"),
            (23, 240, "&File:"),
            (42, 264, "&Center"),
            (118, 264, "&Tile"),
            (192, 240, "&Spacing:"),
            (306, 240, "Pixels"),
            (209, 262, "&Wrap Title"),
            (19, 310, "&Granularity:"),
            (19, 333, "&Border Width:"),
            (187, 313, "Slow"),
            (286, 313, "Fast"),
        ] {
            label(c, r.x + x, r.y + y, title)
        }
        let main = self.editor.is_none();
        combo(
            c,
            at(PATTERN),
            self.profile.patterns.name(),
            main && self.focus == Focus::Pattern,
            false,
        );
        combo(
            c,
            at(SAVER),
            self.staged.saver.name(),
            self.focus == Focus::Saver,
            false,
        );
        check(c, r.x + 23, r.y + 124, true);
        check(c, r.x + 191, r.y + 261, self.staged.wrap_titles);
        for (rect, checked) in [(CENTER, !self.staged.tile), (TILE, self.staged.tile)] {
            radio(c, at(rect), checked)
        }
        let field = at(Rect::new(61, 237, 85, 20));
        c.frame(field, BLACK);
        c.push_clip(field.inset(1));
        let name = self.profile.wall.name(self.profile.wall.index);
        if self.focus == Focus::Wall {
            c.fill(
                Rect::new(field.x + 3, field.y + 3, LABEL.width(name), 14),
                NAVY,
            );
        }
        c.text(
            field.x + 3,
            field.y + 3,
            name,
            LABEL,
            if self.focus == Focus::Wall {
                WHITE
            } else {
                BLACK
            },
        );
        c.pop_clip();
        combo_arrow(c, at(Rect::new(153, 237, 17, 20)));
        for (i, field) in FIELDS.iter().enumerate() {
            let focus = self.focus == Focus::Number(i);
            let digits = self.number(i).to_string();
            let text = if focus {
                self.input.as_deref().unwrap_or(&digits)
            } else {
                &digits
            };
            number(c, at(*field), text, focus);
            // In CONTROL.DLG the Delay edit and its cpArrow have adjacent
            // borders. The other three controls share a single border.
            if i == 0 {
                let a = at(*field);
                c.fill(Rect::new(a.right() - 14, a.y + 1, 1, a.h - 2), BLACK);
            }
        }
        let mut bar = self.bar();
        bar.rect = at(bar.rect);
        bar.draw(c, None);
        if !(self.time.saturating_sub(self.blink_start) / self.blink()).is_multiple_of(2) {
            c.fill(at(Rect::new(327, 318, 2, 13)), BLACK)
        }
        for (i, (b, name)) in BUTTONS.into_iter().enumerate() {
            c.button_with(
                at(b),
                name,
                ButtonStyle {
                    default: main && i == 0,
                    focused: self.focus == Focus::Button(i),
                    pressed: self.held == Some((Focus::Button(i), true)),
                    ..Default::default()
                },
            );
        }
        c.button_with(
            at(EDIT),
            "Edit &Pattern...",
            ButtonStyle {
                focused: main && self.focus == Focus::Edit,
                pressed: self.held == Some((Focus::Edit, true)),
                ..Default::default()
            },
        );
        button(
            c,
            at(TEST_SAVER),
            "T&est",
            self.staged.saver != super::Saver::None,
            false,
            false,
        );
        button(
            c,
            at(Rect::new(261, 188, 77, 23)),
            "Set&up...",
            false,
            false,
            false,
        );
        if let Some(list) = &self.list {
            match self.focus {
                Focus::Pattern => list.draw(c, r, |i| &self.profile.patterns.items[i].0),
                Focus::Wall => list.draw(c, r, |i| self.profile.wall.name(i)),
                _ => list.draw(c, r, |i| super::Saver::ALL[i].name()),
            }
        }
        if let Some(editor) = &self.editor {
            editor.draw(c, client, self.time)
        }
    }
}

fn radio(c: &mut Canvas, b: Rect, on: bool) {
    for (dy, margin) in [5, 3, 2, 1, 1, 0, 0, 0, 1, 1, 2, 3, 5]
        .into_iter()
        .enumerate()
    {
        let y = b.y + dy as i32;
        let x = b.x + margin;
        let width = 13 - 2 * margin;
        if dy == 0 || dy == 12 {
            c.fill(Rect::new(x, y, width, 1), BLACK)
        } else {
            let thickness = if dy == 1 || dy == 11 { 2 } else { 1 };
            c.fill(Rect::new(x, y, thickness, 1), BLACK);
            c.fill(Rect::new(x + width - thickness, y, thickness, 1), BLACK);
        }
    }
    if on {
        for (j, margin) in [2, 1, 0, 0, 0, 1, 2].into_iter().enumerate() {
            c.fill(
                Rect::new(b.x + 3 + margin, b.y + 3 + j as i32, 7 - margin * 2, 1),
                BLACK,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::{caret_visible, grid_granularity, icon_spacing, wrap_icon_titles};

    fn alt(ch: char) -> Event {
        Event::Key(
            Key::Char(ch),
            Mods {
                alt: true,
                ..Mods::default()
            },
        )
    }
    fn key(k: Key) -> Event {
        Event::Key(k, Mods::default())
    }

    #[test]
    fn desktop_settings_apply_only_on_ok() {
        let original = SETTINGS.get();
        for confirm in [false, true] {
            let mut d = DesktopDialog::new();
            for event in [
                alt('s'),
                Event::Text("104".into()),
                alt('w'),
                alt('g'),
                key(Key::PageUp),
                alt('r'),
                key(Key::Right),
            ] {
                assert!(!d.event(event));
            }
            assert_eq!(SETTINGS.get(), original);
            assert!(d.event(key(if confirm { Key::Enter } else { Key::Escape })));
            if !confirm {
                assert_eq!(SETTINGS.get(), original);
            }
        }
        assert_eq!(icon_spacing(), 104);
        assert!(!wrap_icon_titles());
        assert_eq!(grid_granularity(), 5);
        assert!(caret_visible(509));
        assert!(!caret_visible(510));
        SETTINGS.set(original);
    }

    #[test]
    fn janus_is_opt_in_and_centers_until_tile_is_chosen() {
        let profile = PROFILE.with_borrow(Clone::clone);
        let settings = SETTINGS.get();
        let mut c = Canvas::new(640, 480);
        let mut d = DesktopDialog::new();
        assert_eq!(d.profile.wall.index, 0);
        assert_eq!(d.profile.wall.name(30), "ZIGZAG.BMP");
        assert_eq!(d.profile.wall.name(31), "Browse...");
        assert_eq!(d.profile.wall.name(32), "Janus");
        assert!(d.staged.tile);
        d.event(alt('f'));
        d.event(Event::Text("J".into()));
        assert_eq!(d.profile.wall.index, 32);
        assert!(!d.staged.tile);
        crate::control::paint_desktop(&mut c);
        assert!(c.pixels.iter().all(|&color| color == GRAY));
        assert!(d.event(key(Key::Enter)));
        crate::control::paint_desktop(&mut c);
        let centered = Rect::new((640 - 209) / 2, (480 - 280) / 2, 209, 280);
        let mut white = 0;
        for y in 0..480 {
            for x in 0..640 {
                let color = c.get_pixel(x, y).unwrap();
                assert!(matches!(color, BLACK | DARK | GRAY | WHITE));
                if !centered.contains(x, y) {
                    assert_eq!(color, BLACK);
                }
                white += usize::from(color == WHITE);
            }
        }
        assert!(white > 1000);
        let mut d = DesktopDialog::new();
        d.event(alt('t'));
        assert!(d.event(key(Key::Enter)));
        let mut tiled = Canvas::new(640, 480);
        crate::control::paint_desktop(&mut tiled);
        for y in 0..480 {
            for x in 0..640 {
                assert_eq!(
                    tiled.get_pixel(x, y),
                    c.get_pixel(centered.x + x % 209, centered.y + y % 280)
                );
            }
        }
        PROFILE.with_borrow_mut(|p| *p = profile);
        SETTINGS.set(settings);
    }

    #[test]
    fn invalid_spacing_and_bitmap_leave_desktop_unchanged() {
        let original = SETTINGS.get();
        let mut d = DesktopDialog::new();
        d.event(alt('s'));
        d.event(Event::Text("0".into()));
        assert!(!d.event(key(Key::Enter)));
        assert!(matches!(d.take_request(), Action::Message(_, _)));
        d.event(alt('f'));
        d.event(key(Key::Down));
        assert_eq!(d.profile.wall.index, 1);
        d.select(d.profile.wall.browse_index());
        assert!(matches!(d.take_request(), Action::Import("wallpaper")));
        let root = crate::assets::classic_for_tests()
            .folder()
            .unwrap()
            .join("control");
        assert!(d.import(&root.join("PATTERNS.INI")).is_err());
        assert_eq!(d.profile.wall.index, 1);
        d.import(&root.join("wallpaper/ARCADE.BMP")).unwrap();
        assert_eq!(d.profile.wall.name(d.profile.wall.index), "ARCADE.BMP");
        assert!(d.event(key(Key::Escape)));
        assert_eq!(SETTINGS.get(), original);
        assert_eq!(DesktopDialog::new().profile.wall.index, 0);
    }

    #[test]
    fn desktop_rebuilds_the_pattern_list_separately_from_the_selection() {
        let original = PROFILE.with_borrow(Clone::clone);
        let mut d = DesktopDialog::new();
        d.event(Event::Text("b".into()));
        assert_eq!(d.profile.patterns.name(), "Boxes");
        d.event(alt('p'));
        d.event(Event::Text("A new pattern".into()));
        d.event(alt('a'));
        d.event(key(Key::Escape));
        assert_eq!(d.profile.patterns.name(), "Boxes");
        assert_eq!(
            d.profile.patterns.items.len(),
            original.patterns.items.len() + 1
        );
        d.event(Event::Text("a".into()));
        assert_eq!(d.profile.patterns.name(), "A new pattern");
        d.event(alt('p'));
        d.event(alt('r'));
        d.event(key(Key::Enter));
        d.event(key(Key::Enter));
        assert_eq!(d.profile.patterns.name(), "(None)");
        assert_eq!(d.profile.patterns.items, original.patterns.items);
        assert!(d.event(key(Key::Escape)));
        assert_eq!(
            DesktopDialog::new().profile.patterns.items,
            original.patterns.items
        );
    }
}
