//! CPOTHER.C ReadPattern, PatternDlgProc, PatternPaint, CreateBkPatBrush.
use super::super::{
    system_color,
    widgets::{DropList, DropResult, combo_arrow, move_index},
};
use crate::{
    api::*,
    gdi::*,
    notepad::dialogs::{Field, Position, button, frame, label},
};

const NAME: Rect = Rect::new(100, 31, 141, 20);
const ARROW: Rect = Rect::new(248, 31, 17, 20);
const GRID: Rect = Rect::new(107, 63, 158, 146);
const SAMPLE: Rect = Rect::new(12, 76, 81, 133);
const BUTTONS: [(Rect, &str); 6] = [
    (Rect::new(282, 29, 70, 23), "OK"),
    (Rect::new(282, 57, 70, 23), "Cancel"),
    (Rect::new(282, 89, 70, 23), "&Help"),
    (Rect::new(282, 135, 70, 23), "&Add"),
    (Rect::new(282, 161, 70, 23), "&Change"),
    (Rect::new(282, 187, 70, 23), "&Remove"),
];

// Eight base-ten groups, skipping non-digits and consuming the low
// byte of each WORD. Missing groups remain blank.
fn read_pattern(s: &str) -> [u8; 8] {
    let mut groups = s
        .split(|c: char| !c.is_ascii_digit())
        .filter(|g| !g.is_empty());
    std::array::from_fn(|_| {
        groups
            .next()
            .unwrap_or("")
            .bytes()
            .fold(0u8, |v, b| v.wrapping_mul(10).wrapping_add(b - b'0'))
    })
}

#[derive(Clone)]
pub(in crate::control) struct Patterns {
    pub items: Vec<(String, [u8; 8])>,
    pub current: Option<usize>,
}
impl Default for Patterns {
    fn default() -> Self {
        // GridInit populates the sorted list from [Patterns].
        let mut items: Vec<_> = crate::assets::text("control/PATTERNS.INI")
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(name, value)| (name.to_owned(), read_pattern(value)))
            .collect();
        items.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Self {
            items,
            current: None,
        }
    }
}
impl Patterns {
    pub fn bits(&self) -> [u8; 8] {
        self.current.map_or([0; 8], |i| self.items[i].1)
    }
    pub fn name(&self) -> &str {
        self.current.map_or("", |i| &self.items[i].0)
    }
    /// IDCANCEL rebuilds the parent combo, retaining the previous selection
    /// by name (its index can change as patterns are added and removed).
    pub fn restore_selection(&mut self, previous: &Patterns) {
        let current = previous.name();
        self.current = Some(
            self.items
                .iter()
                .position(|(name, _)| name == current)
                .unwrap_or(0),
        );
    }
}

pub(super) struct Editor {
    pos: Position,
    pub patterns: Patterns,
    field: Field,
    bits: [u8; 8],
    stroke: Option<bool>,
    focus: usize,
    list: Option<DropList>,
    changed: bool,
    drawn: bool,
    pub request: Option<Action>,
    help: bool,
    confirm: bool,
}
impl Editor {
    pub fn new(patterns: Patterns, parent: Rect) -> Self {
        let mut field = Field::default();
        if patterns.current.is_some_and(|i| i > 0) {
            field.set_text(patterns.name())
        }
        let mut pos = Position::default();
        pos.open(Rect::new(parent.x, parent.y + 114, 360, 221));
        Self {
            pos,
            bits: patterns.bits(),
            patterns,
            field,
            stroke: None,
            focus: 0,
            list: None,
            changed: false,
            drawn: false,
            request: None,
            help: false,
            confirm: false,
        }
    }
    fn index(&self) -> Option<usize> {
        self.patterns
            .items
            .iter()
            .position(|(name, _)| name.eq_ignore_ascii_case(self.field.text().trim()))
    }
    fn select(&mut self, i: usize) {
        self.patterns.current = Some(i);
        self.field.set_text(self.patterns.name());
        self.bits = self.patterns.bits();
        self.drawn = false;
    }
    fn dropdown(&mut self) {
        let len = self.patterns.items.len() - 1;
        if len > 0 {
            self.list = Some(DropList::new(
                Rect::new(NAME.x, NAME.y, 165, 20),
                len,
                self.index().and_then(|i| i.checked_sub(1)),
                5,
            ));
        }
    }
    // WM_LBUTTONDOWN chooses set or clear. While captured, WM_MOUSEMOVE
    // repeats exactly that operation, even when returning to the first cell.
    fn point(&mut self, x: i32, y: i32, first: bool) {
        if !GRID.contains(x, y) {
            return;
        }
        let column = (x - GRID.x) * 8 / GRID.w;
        let row = ((y - GRID.y) * 8 / GRID.h) as usize;
        let mask = 0x80 >> column;
        if first {
            self.stroke = Some(self.bits[row] & mask == 0);
            self.drawn = true;
        }
        if let Some(set) = self.stroke {
            if set {
                self.bits[row] |= mask
            } else {
                self.bits[row] &= !mask
            }
        }
    }
    fn enabled(&self, id: usize) -> bool {
        match id {
            4 => !self.field.text().trim().is_empty() && self.index().is_none(),
            5 => self
                .index()
                .is_some_and(|i| i != 0 && (self.drawn || Some(i) != self.patterns.current)),
            6 => self
                .index()
                .is_some_and(|i| i != 0 && !self.drawn && Some(i) == self.patterns.current),
            _ => true,
        }
    }
    fn save(&mut self) {
        let index = if let Some(i) = self.index() {
            if i == 0 {
                return;
            }
            self.patterns.items[i].1 = self.bits;
            i
        } else {
            let name = self.field.text().trim();
            self.patterns.items.push((name.to_owned(), self.bits));
            self.patterns.items[1..].sort_unstable_by(|a, b| a.0.cmp(&b.0));
            self.patterns
                .items
                .iter()
                .position(|(n, _)| n == name)
                .unwrap()
        };
        self.select(index);
        self.changed = true;
        self.focus = 0;
    }
    fn command(&mut self, id: usize) -> Option<bool> {
        if !self.enabled(id) {
            return None;
        }
        match id {
            1 => {
                // PatternDlgProc IDOK returns CB_GETCURSEL + 1. Only
                // Add and Change write the strokes to the profile.
                self.patterns.current = Some(self.index().unwrap_or(0));
                return Some(true);
            }
            2 => return Some(false),
            3 => self.help = true,
            4 | 5 => self.save(),
            6 => self.confirm = true,
            _ => {}
        }
        None
    }

    pub fn event(&mut self, e: &Event, now: u64) -> Option<bool> {
        let r = self.pos.rect();
        if self.help {
            if matches!(e, Event::Down(..) | Event::Key(..)) {
                self.help = false
            }
            return None;
        }
        if self.confirm {
            let yes = matches!(e, Event::Key(Key::Enter | Key::Char('y'), _))
                || matches!(e,Event::Down(x,y,Mouse::Left,..) if Rect::new(r.x+72,r.y+105,70,23).contains(*x,*y));
            if yes && let Some(i) = self.index().filter(|&i| i > 0) {
                self.patterns.items.remove(i);
                self.select(0);
                self.field.set_text("");
                self.changed = true;
            }
            if yes
                || matches!(
                    e,
                    Event::Key(Key::Escape | Key::Char('n'), _) | Event::Down(..)
                )
            {
                self.confirm = false
            }
            return None;
        }
        if let Some(list) = &mut self.list {
            match list.event(e, r) {
                DropResult::Pending => {}
                DropResult::Cancel => self.list = None,
                DropResult::Select(i) => {
                    self.select(i + 1);
                    self.list = None;
                }
            }
            return None;
        }
        if self.pos.drag(e) {
            return None;
        }
        match *e {
            Event::Down(x, y, Mouse::Left, _, count) => {
                let (x, y) = (x - r.x, y - r.y);
                if count > 1 && Rect::new(5, 4, 20, 20).contains(x, y) {
                    return Some(false);
                }
                if let Some(i) = BUTTONS.iter().position(|(b, _)| b.contains(x, y)) {
                    return self.command(i + 1);
                }
                if ARROW.contains(x, y) {
                    self.dropdown()
                }
                if NAME.contains(x, y) {
                    self.focus = 0
                }
                self.point(x, y, true);
            }
            Event::Move(x, y, _) if self.stroke.is_some() => self.point(x - r.x, y - r.y, false),
            Event::Up(..) | Event::Blur => self.stroke = None,
            Event::Key(Key::Escape, _) => return Some(false),
            Event::Key(Key::Enter, _) => return self.command(self.focus.max(1)),
            Event::Key(Key::F(1), _) => self.help = true,
            Event::Key(Key::F(4), _) => self.dropdown(),
            Event::Key(Key::Char(ch), m) if m.alt => match ch {
                'n' => {
                    self.focus = 0;
                    self.field.select_all();
                }
                'a' => return self.command(4),
                'c' => return self.command(5),
                'r' => return self.command(6),
                'h' => return self.command(3),
                _ => {}
            },
            Event::Key(Key::Up | Key::Down, _)
                if self.focus == 0 && self.patterns.items.len() > 1 =>
            {
                let k = if matches!(e, Event::Key(Key::Up, _)) {
                    Key::Up
                } else {
                    Key::Down
                };
                self.select(move_index(k, self.index(), self.patterns.items.len(), 5).max(1));
            }
            Event::Key(Key::Tab, m) => loop {
                self.focus = (self.focus + if m.shift { 6 } else { 1 }) % 7;
                if self.enabled(self.focus) {
                    break;
                }
            },
            Event::Key(Key::Space, _) if self.focus > 0 => return self.command(self.focus),
            _ => {}
        }
        if self.focus == 0 {
            self.request = Some(self.field.event(e, NAME.offset(r.x, r.y), 79, now));
        }
        None
    }

    pub fn draw(&self, c: &mut Canvas, client: Rect, now: u64) {
        let r = self.pos.place(c, client);
        let at = |b: Rect| b.offset(r.x, r.y);
        frame(c, r, "Desktop - Edit Pattern", true);
        if self.help {
            label(
                c,
                r.x + 16,
                r.y + 52,
                "Draw in the grid with the left mouse button.",
            );
            label(
                c,
                r.x + 16,
                r.y + 76,
                "Enter a name and click Add or Change.",
            );
            label(c, r.x + 16, r.y + 108, "Press any key or click to return.");
            return;
        }
        if self.confirm {
            label(c, r.x + 34, r.y + 54, "Remove the selected pattern?");
            button(c, at(Rect::new(72, 105, 70, 23)), "&Yes", true, true, true);
            button(
                c,
                at(Rect::new(160, 105, 70, 23)),
                "&No",
                false,
                true,
                false,
            );
            return;
        }
        label(c, r.x + 12, r.y + 34, "&Name");
        label(c, r.x + 12, r.y + 60, "Sample");
        self.field.draw(c, at(NAME), self.focus == 0, now);
        combo_arrow(c, at(ARROW));
        for (i, (b, caption)) in BUTTONS.into_iter().enumerate() {
            let title = if i == 1 && self.changed {
                "Close"
            } else {
                caption
            };
            button(
                c,
                at(b),
                title,
                i == 0,
                self.enabled(i + 1),
                self.focus == i + 1,
            );
        }
        let sample = at(SAMPLE);
        let grid = at(GRID);
        let color = |x: i32, y: i32| {
            if self.bits[(y & 7) as usize] & (0x80 >> (x & 7)) != 0 {
                system_color(8)
            } else {
                system_color(1)
            }
        };
        let brush = std::array::from_fn(|i| color((i % 8) as i32, (i / 8) as i32));
        c.pattern_blt(sample, &brush, (r.x + 5, r.y + 24), Rop3::PATCOPY);
        c.frame(sample, BLACK);
        c.frame(grid, BLACK);
        let grid = grid.inset(1);
        for y in 0..8 {
            for x in 0..8 {
                let (l, t) = (x * grid.w / 8, y * grid.h / 8);
                let cell = Rect::new(
                    grid.x + l,
                    grid.y + t,
                    (x + 1) * grid.w / 8 - l,
                    (y + 1) * grid.h / 8 - t,
                );
                c.fill(cell, color(x, y));
            }
        }
        if let Some(list) = &self.list {
            list.draw(c, r, |i| &self.patterns.items[i + 1].0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn read_pattern_and_stroke_polarity() {
        assert_eq!(
            read_pattern("128 85, 42-64 16"),
            [128, 85, 42, 64, 16, 0, 0, 0]
        );
        let mut editor = Editor::new(Patterns::default(), Rect::default());
        editor.point(GRID.x + 1, GRID.y + 1, true);
        editor.point(GRID.x + 25, GRID.y + 1, false);
        assert_eq!(editor.bits[0], 0xc0);
        editor.point(GRID.x + 25, GRID.y + 1, true);
        assert_eq!(editor.bits[0], 0x80);
        editor.field.set_text("Line");
        editor.command(4);
        assert_eq!(editor.patterns.name(), "Line");
        assert_eq!(editor.patterns.bits()[0], 0x80);
    }
}
