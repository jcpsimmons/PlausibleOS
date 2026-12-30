//! Layout and painting. Hit testing reads the same rectangles.
use super::*;
use crate::control::system_color;
use crate::notepad::scroll::{Bar, Part};

const ROW: i32 = 52;

pub(super) struct Layout {
    list: Rect,
    pane: Rect,
    status: Rect,
    w: i32,
    h: i32,
}

impl Layout {
    pub fn new(w: i32, h: i32) -> Self {
        let list = Rect::new(8, 8, (w * 2 / 5).max(200), h - 36);
        Self {
            list,
            pane: Rect::new(list.right() + 8, 8, w - list.right() - 16, h - 36),
            status: Rect::new(4, h - 21, w - 8, 17),
            w,
            h,
        }
    }
    pub fn rows(&self) -> usize {
        ((self.list.h - 2) / ROW).max(1) as usize
    }
    fn bar_rect(&self) -> Rect {
        Rect::new(self.list.right() - 17, self.list.y, 17, self.list.h)
    }
    /// The visible row under a point, before scrolling is added.
    pub fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        let inside = self.list.inset(1).contains(x, y) && !self.bar_rect().contains(x, y);
        let row = ((y - self.list.y - 1) / ROW) as usize;
        (inside && row < self.rows()).then_some(row)
    }
    fn actions(&self) -> [(Button, Rect); 3] {
        let width = (self.pane.w - 32) / 3;
        let at = |n| {
            Rect::new(
                self.pane.x + 8 + n * (width + 8),
                self.pane.bottom() - 34,
                width,
                26,
            )
        };
        [
            (Button::Get, at(0)),
            (Button::Open, at(1)),
            (Button::Remove, at(2)),
        ]
    }
    fn question(&self) -> Rect {
        let (w, h) = ((self.w - 32).min(360), (self.h - 24).min(270));
        Rect::new((self.w - w) / 2, (self.h - h) / 2, w, h)
    }
    fn answers(&self) -> [(Button, Rect); 2] {
        let q = self.question();
        let at = |x| Rect::new(x, q.bottom() - 38, 88, 26);
        [
            (Button::Yes, at(q.x + q.w / 2 - 96)),
            (Button::No, at(q.x + q.w / 2 + 8)),
        ]
    }
}

fn wrap(text: &str, font: Font, width: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let joined = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if !line.is_empty() && font.width(&joined) > width {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = joined;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Draws lines of text down a column.
struct Column<'a> {
    c: &'a mut Canvas,
    x: i32,
    y: i32,
    w: i32,
}

impl Column<'_> {
    fn text(&mut self, text: &str, font: Font, color: Color) {
        for line in wrap(text, font, self.w) {
            self.c.text(self.x, self.y, &line, font, color);
            self.y += font.height() + 1;
        }
    }
    fn gap(&mut self) {
        self.y += 8;
    }
}

fn kilobytes(size: u64) -> String {
    format!("{} KB", size.div_ceil(1024))
}

fn picture(c: &mut Canvas, x: i32, y: i32, icon: Option<&Icon>) {
    match icon {
        Some(icon) => c.artwork(x, y, 32, 32, icon),
        None => crate::icons::group(c, x, y),
    }
}

impl Shareware {
    fn bar(&self, layout: &Layout) -> Bar {
        let max = self.list.len().saturating_sub(layout.rows());
        Bar {
            rect: layout.bar_rect(),
            vertical: true,
            position: self.top.min(max),
            max,
        }
    }

    pub(super) fn scroll(&mut self, rows_down: isize, visible: usize) {
        let max = self.list.len().saturating_sub(visible);
        self.top = self.top.saturating_add_signed(rows_down).min(max);
    }

    /// Rows to move for a click on the scroll bar.
    pub(super) fn scroll_at(&self, layout: &Layout, x: i32, y: i32) -> Option<isize> {
        let bar = self.bar(layout);
        let page = layout.rows() as isize;
        if bar.max == 0 || !bar.rect.contains(x, y) {
            return None;
        }
        Some(match bar.hit(bar.along(x, y)) {
            Part::Previous => -1,
            Part::Next => 1,
            Part::PageBack => -page,
            Part::PageForward => page,
            Part::Thumb(_) => 0,
        })
    }

    pub(super) fn button_at(&self, layout: &Layout, x: i32, y: i32) -> Option<Button> {
        let buttons = if self.confirm.is_some() {
            layout.answers().to_vec()
        } else {
            layout.actions().to_vec()
        };
        buttons
            .into_iter()
            .find(|&(b, r)| r.contains(x, y) && self.enabled(b))
            .map(|(b, _)| b)
    }

    fn label(&self, button: Button) -> &'static str {
        let outdated = self.entry().is_some_and(|e| state(e) == State::Outdated);
        match button {
            Button::Get if outdated => "&Update",
            Button::Get => "&Install",
            Button::Open => "&Open",
            Button::Remove => "&Remove",
            Button::Yes => match self.confirm.as_ref().map(|q| q.change) {
                Some(Change::Update) => "Update",
                Some(Change::Remove) => "Remove",
                _ => "Install",
            },
            Button::No => "Cancel",
        }
    }

    fn button(&self, c: &mut Canvas, origin: Rect, button: Button, r: Rect, focused: bool) {
        c.button_with(
            r.offset(origin.x, origin.y),
            self.label(button),
            crate::gdi::ButtonStyle {
                pressed: self.pressed == Some(button),
                focused,
                default: focused,
                disabled: !self.enabled(button),
                ..Default::default()
            },
        );
    }

    pub(super) fn paint(&self, c: &mut Canvas, r: Rect, active: bool) {
        let layout = Layout::new(r.w, r.h);
        c.fill(r, GRAY);
        self.paint_list(c, r, &layout);
        self.paint_pane(c, r, &layout);
        let status = layout.status.offset(r.x, r.y);
        c.bevel(status, true);
        c.push_clip(status.inset(1));
        c.text(
            status.x + 4,
            status.y + 2,
            &self.status,
            Font::Normal,
            BLACK,
        );
        c.pop_clip();
        if let Some(confirm) = &self.confirm {
            self.paint_question(c, r, &layout, confirm, active);
        }
    }

    fn paint_list(&self, c: &mut Canvas, origin: Rect, layout: &Layout) {
        let list = layout.list.offset(origin.x, origin.y);
        c.rectangle(list, Some(BLACK), Some(WHITE));
        c.push_clip(list.inset(1));
        let rows = self.list.iter().enumerate().skip(self.top);
        for (row, (index, listing)) in rows.take(layout.rows()).enumerate() {
            let entry = &listing.entry;
            let area = Rect::new(list.x + 1, list.y + 1 + row as i32 * ROW, list.w - 18, ROW);
            let color = if index == self.selected {
                c.fill(area, system_color(13));
                system_color(14)
            } else {
                BLACK
            };
            picture(c, area.x + 5, area.y + 9, listing.icon.as_deref());
            c.push_clip(area);
            let x = area.x + 44;
            c.text(x, area.y + 3, &entry.name, Font::NormalBold, color);
            c.text(x, area.y + 19, &entry.author, Font::Normal, color);
            c.text(x, area.y + 35, &kilobytes(entry.size), Font::Normal, color);
            let tag = match state(entry) {
                State::Available => "",
                State::Installed => "Installed",
                State::Outdated => "Update",
                State::Taken => "Id in use",
            };
            let right = area.right() - 6 - Font::NormalBold.width(tag);
            c.text(right, area.y + 35, tag, Font::NormalBold, color);
            c.pop_clip();
        }
        if self.list.is_empty() {
            c.text(
                list.x + 8,
                list.y + 8,
                "No programs listed.",
                Font::Normal,
                BLACK,
            );
        }
        c.pop_clip();
        let bar = self.bar(layout);
        crate::notepad::scrollbar(
            c,
            bar.rect.offset(origin.x, origin.y),
            true,
            bar.position,
            bar.max,
        );
    }

    fn paint_pane(&self, c: &mut Canvas, origin: Rect, layout: &Layout) {
        let pane = layout.pane.offset(origin.x, origin.y);
        c.bevel(pane, false);
        let Some(listing) = self.list.get(self.selected) else {
            return;
        };
        let entry = &listing.entry;
        c.push_clip(Rect::new(pane.x + 2, pane.y + 2, pane.w - 4, pane.h - 42));
        picture(c, pane.x + 10, pane.y + 10, listing.icon.as_deref());
        c.text(
            pane.x + 52,
            pane.y + 11,
            &entry.name,
            Font::NormalBold,
            BLACK,
        );
        let version = format!("Version {}, {}", entry.version, kilobytes(entry.size));
        c.text(pane.x + 52, pane.y + 27, &version, Font::Normal, BLACK);
        let mut column = Column {
            x: pane.x + 10,
            y: pane.y + 50,
            w: pane.w - 20,
            c,
        };
        column.text(&format!("By {}", entry.author), Font::Normal, BLACK);
        if state(entry) == State::Taken
            && let Some(a) = installed(entry)
        {
            let holder = format!(
                "You have an app with this id by {}. Remove it to get this one.",
                a.manifest.author
            );
            column.text(&holder, Font::Normal, NAVY);
        } else if let Some(a) = installed(entry)
            && a.manifest.version != entry.version
        {
            let have = format!("You have version {}.", a.manifest.version);
            column.text(&have, Font::Normal, NAVY);
        }
        // Permissions come first, so a long description cannot push them
        // under the buttons.
        column.gap();
        column.text("It asks to:", Font::NormalBold, BLACK);
        if entry.capabilities.is_empty() {
            column.text("Do nothing beyond its own window.", Font::Normal, BLACK);
        }
        for &capability in &entry.capabilities {
            column.text(explain(capability), Font::Normal, BLACK);
        }
        column.gap();
        column.text(&entry.description, Font::Normal, BLACK);
        c.pop_clip();
        for (button, r) in layout.actions() {
            self.button(c, origin, button, r, false);
        }
    }

    fn paint_question(
        &self,
        c: &mut Canvas,
        origin: Rect,
        layout: &Layout,
        confirm: &Confirm,
        active: bool,
    ) {
        let q = layout.question().offset(origin.x, origin.y);
        c.fill(q.offset(4, 4), DARK);
        c.rectangle(q, Some(BLACK), Some(WHITE));
        let title = Rect::new(q.x + 1, q.y + 1, q.w - 2, 19);
        c.fill(title, if active { NAVY } else { DARK });
        let entry = &confirm.entry;
        let verb = self.label(Button::Yes);
        c.center(
            title,
            &format!("{verb} {}", entry.name),
            Font::NormalBold,
            WHITE,
        );
        let mut column = Column {
            x: q.x + 16,
            y: title.bottom() + 12,
            w: q.w - 32,
            c,
        };
        let heading = format!("{verb} {} {}?", entry.name, entry.version);
        column.text(&heading, Font::NormalBold, BLACK);
        column.gap();
        if confirm.change == Change::Remove {
            column.text("Files you saved with it stay.", Font::Normal, BLACK);
        } else if entry.capabilities.is_empty() {
            column.text(
                "It asks for nothing beyond its own window.",
                Font::Normal,
                BLACK,
            );
        } else {
            column.text("It will be allowed to:", Font::Normal, BLACK);
            let had = installed(entry);
            for &capability in &entry.capabilities {
                let added = had.as_ref().is_some_and(|a| !a.manifest.has(capability));
                let new = if added { " (new)" } else { "" };
                let line = format!("{}{new}", explain(capability));
                column.text(&line, Font::NormalBold, BLACK);
            }
        }
        if confirm.change == Change::Update {
            if let Some(old) = &confirm.before.manifest
                && old.name != entry.name
            {
                column.text(&format!("It replaces {}.", old.name), Font::Normal, BLACK);
            }
            if confirm.before.open {
                column.gap();
                let open = "It is open. The new version takes over its window and document.";
                column.text(open, Font::Normal, BLACK);
            }
        }
        if confirm.change != Change::Remove {
            column.gap();
            column.text("It cannot reach the network.", Font::Normal, BLACK);
        }
        for (button, r) in layout.answers() {
            let focused = (button == Button::No) == confirm.cancel;
            self.button(c, origin, button, r, focused);
        }
    }
}
