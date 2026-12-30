//! VGA combo and group controls shared by the static CPL dialogs.
//! USER/COMBO*.C: use the list entry only after selection, and restore
//! the original on Escape or a click outside the popup.
use crate::assets::Asset;
use crate::{
    api::*,
    gdi::*,
    notepad::{
        dialogs::{LABEL, label},
        scroll::{Bar, Part},
    },
};

pub(super) fn group(c: &mut Canvas, r: Rect, title: &str) {
    c.frame(r, BLACK);
    c.fill(
        Rect::new(r.x + 7, r.y, LABEL.width(&title.replace('&', "")) + 4, 1),
        WHITE,
    );
    label(c, r.x + 9, r.y - 3, title);
}

pub(crate) fn combo(c: &mut Canvas, r: Rect, text: &str, focused: bool, owner_draw: bool) {
    c.fill(r, WHITE);
    c.frame(r, BLACK);
    let inner = Rect::new(r.x + 2, r.y + 2, r.w - 20, r.h - 4);
    if focused {
        c.fill(inner, NAVY);
    }
    c.push_clip(inner);
    c.text(
        inner.x + 1,
        inner.y + 1,
        text,
        LABEL,
        if focused { WHITE } else { BLACK },
    );
    c.pop_clip();
    // CPCOLOR.C ComboDrawItem returns early for itemID == -1 (the
    // initial blank scheme), otherwise it honors ODA_FOCUS.
    if focused && (!owner_draw || !text.is_empty()) {
        // The listbox DC uses a two-color focus brush. Edges are
        // ExclusiveOr'd twice at the four corners.
        for y in inner.y..inner.bottom() {
            for x in inner.x..inner.right() {
                let edge_x = x == inner.x || x == inner.right() - 1;
                let edge_y = y == inner.y || y == inner.bottom() - 1;
                if edge_x ^ edge_y {
                    let color = if (x - inner.x + y - inner.y) & 1 == 0 {
                        Rop3::PATINVERT.apply(WHITE, BLACK, NAVY)
                    } else {
                        BLACK
                    };
                    c.pixel(x, y, color);
                }
            }
        }
    }
    combo_arrow(c, Rect::new(r.right() - 17, r.y, 17, r.h));
}

pub(crate) fn combo_arrow(c: &mut Canvas, arrow: Rect) {
    // The 7 x 9 monochrome OBM_COMBO resource is stored bottom up.
    static ARROW: Asset<&'static [u8]> = Asset::new(|p| p.bytes("control/COMBO.BMP"));

    c.fill(arrow, BLACK);
    c.fill(arrow.inset(1), DARK);
    c.fill(Rect::new(arrow.x + 1, arrow.y + 1, 14, 1), WHITE);
    c.fill(Rect::new(arrow.x + 1, arrow.y + 1, 1, arrow.h - 3), WHITE);
    c.fill(Rect::new(arrow.x + 2, arrow.y + 2, 12, arrow.h - 5), GRAY);
    for dy in 0..9 {
        let bits = ARROW[62 + 4 * (8 - dy)];
        for dx in 0..7 {
            if bits & (0x80 >> dx) == 0 {
                c.pixel(
                    arrow.x + 5 + dx,
                    arrow.y + (arrow.h - 9) / 2 + dy as i32,
                    BLACK,
                );
            }
        }
    }
}

pub(crate) enum DropResult {
    Pending,
    Cancel,
    Select(usize),
}

pub(crate) struct DropList {
    rect: Rect,
    total: usize,
    first: usize,
    rows: usize,
    selected: usize,
    grab: Option<i32>,
}
impl DropList {
    pub fn new(anchor: Rect, total: usize, current: Option<usize>, rows: usize) -> Self {
        let rows = total.min(rows).max(1);
        let selected = current.unwrap_or(0).min(total.saturating_sub(1));
        Self {
            rect: Rect::new(
                anchor.x,
                anchor.bottom() - 1,
                anchor.w,
                rows as i32 * 13 + 2,
            ),
            total,
            rows,
            selected,
            first: (selected + 1).saturating_sub(rows),
            grab: None,
        }
    }
    fn bar(&self) -> Option<Bar> {
        (self.total > self.rows).then(|| Bar {
            rect: Rect::new(self.rect.right() - 17, self.rect.y, 17, self.rect.h),
            vertical: true,
            position: self.first,
            max: self.total - self.rows,
        })
    }
    fn row(&self, x: i32, y: i32) -> Option<usize> {
        if !self.rect.inset(1).contains(x, y) || self.bar().is_some_and(|b| b.rect.contains(x, y)) {
            return None;
        }
        let index = self.first + ((y - self.rect.y - 1) / 13) as usize;
        (index < self.total).then_some(index)
    }
    pub fn event(&mut self, e: &Event, origin: Rect) -> DropResult {
        use DropResult::*;
        let max = self.total.saturating_sub(self.rows);
        match *e {
            Event::Key(Key::Escape, ..) | Event::Blur => return Cancel,
            Event::Key(Key::Enter | Key::F(4) | Key::Space, ..) => return Select(self.selected),
            Event::Key(k, _) => {
                self.selected = move_index(k, Some(self.selected), self.total, self.rows);
                self.first = self
                    .first
                    .clamp((self.selected + 1).saturating_sub(self.rows), self.selected);
            }
            Event::Scroll(_, _, _, dy, _) => {
                self.first = self.first.saturating_add_signed(-(dy as isize)).min(max)
            }
            Event::Down(x, y, Mouse::Left, ..) => {
                let (x, y) = (x - origin.x, y - origin.y);
                if let Some(bar) = self.bar().filter(|b| b.rect.contains(x, y)) {
                    match bar.hit(bar.along(x, y)) {
                        Part::Thumb(grab) => self.grab = Some(grab),
                        Part::Previous => self.first = self.first.saturating_sub(1),
                        Part::PageBack => self.first = self.first.saturating_sub(self.rows),
                        Part::Next => self.first = (self.first + 1).min(max),
                        Part::PageForward => self.first = (self.first + self.rows).min(max),
                    }
                } else if let Some(index) = self.row(x, y) {
                    return Select(index);
                } else {
                    return Cancel;
                }
            }
            Event::Move(x, y, _) => {
                let (x, y) = (x - origin.x, y - origin.y);
                if let (Some(offset), Some(bar)) = (self.grab, self.bar()) {
                    self.first = bar.drag(bar.along(x, y), offset);
                } else if let Some(index) = self.row(x, y) {
                    self.selected = index
                }
            }
            Event::Up(..) => self.grab = None,
            _ => {}
        }
        Pending
    }
    pub fn draw<'a>(&self, c: &mut Canvas, origin: Rect, get: impl Fn(usize) -> &'a str) {
        let r = self.rect.offset(origin.x, origin.y);
        c.fill(r, WHITE);
        c.frame(r, BLACK);
        c.push_clip(r.inset(1));
        for row in 0..self.rows {
            let index = self.first + row;
            if index >= self.total {
                break;
            }
            let top = r.y + 1 + 13 * row as i32;
            let selected = index == self.selected;
            if selected {
                c.fill(Rect::new(r.x + 1, top, r.w - 2, 13), NAVY)
            }
            c.text(
                r.x + 3,
                top,
                get(index),
                LABEL,
                if selected { WHITE } else { BLACK },
            );
        }
        c.pop_clip();
        if let Some(mut bar) = self.bar() {
            bar.rect = bar.rect.offset(origin.x, origin.y);
            bar.draw(c, None);
        }
    }
}

pub(super) fn move_index(k: Key, current: Option<usize>, len: usize, page: usize) -> usize {
    let index = current.unwrap_or(0);
    let end = len.saturating_sub(1);
    match k {
        Key::Home => 0,
        Key::End => end,
        Key::Left | Key::Up => index.saturating_sub(1),
        Key::Right | Key::Down if current.is_some() => (index + 1).min(end),
        Key::PageDown => (index + page).min(end),
        Key::PageUp => index.saturating_sub(page),
        _ => index,
    }
}

// CONTROL/ARROW.C WM_PAINT. OddArrowWindow centers the triangular
// up/down masks around the dividing line in a 13x20 cpArrow.
pub(super) fn number(c: &mut Canvas, r: Rect, text: &str, focused: bool) {
    c.fill(r, WHITE);
    c.frame(r, BLACK);
    let edit = Rect::new(r.x + 3, r.y + 3, LABEL.width(text) - LABEL.overhang(), 14);
    if focused {
        c.fill(edit, NAVY);
        c.fill(
            Rect::new(edit.right(), edit.y, 1, 14),
            Rop3::PATINVERT.apply(WHITE, BLACK, NAVY),
        );
    }
    c.text(
        edit.x,
        edit.y,
        text,
        LABEL,
        if focused { WHITE } else { BLACK },
    );
    let a = Rect::new(r.right() - 13, r.y, 13, r.h);
    c.fill(a, GRAY);
    c.frame(a, BLACK);
    c.line(a.x, a.y + 9, a.right() - 1, a.y + 9, BLACK);
    for j in 0..6i32 {
        let radius = (j + 1) / 2;
        for y in [a.y + 2 + j, a.y + 17 - j] {
            c.line(a.x + 6 - radius, y, a.x + 6 + radius, y, BLACK);
        }
    }
}
