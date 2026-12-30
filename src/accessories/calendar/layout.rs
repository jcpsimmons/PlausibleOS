//! Translations of CALINIT.C (metrics), CAL2.C (CalPaint, DispTime, DispDate),
//! CALMONTH.C (SetUpMonth, BuildMonthGrid, PaintMonth, DrawMark, ShowToday,
//! InvertDay, MapDayToRect) and CALDAY.C (DayPaint, YcoFromLn, LnFromYco).
use super::{Calendar, file::*, minute_of_day};
use crate::assets::Asset;
use crate::{
    gdi::*,
    notepad::scroll::{Bar, Part},
};
use time::{Date, OffsetDateTime};

const LINE: i32 = 18;
const FONT: Font = Font::System;

pub(super) struct Page {
    pub frame: Rect,
    pub prev: Rect,
    pub next: Rect,
    pub body: Rect,
    pub notes: Rect,
    pub scroll: Rect,
    pub lines: usize,
    pub top: i32,
}

impl Page {
    pub fn new(r: Rect) -> Self {
        // Original child window Wnd1 stays centered on maximization.
        let w = r.w.min(398);
        let h = r.h.min(335);
        let frame = Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - h) / 2, w, h);
        let prev = Rect::new(frame.x + (w - 280).clamp(70, 106), frame.y, 18, 22);
        let next = prev.offset(18, 0);
        let body = Rect::new(frame.x + 1, frame.y + 21, w - 2, h - 79);
        let notes = Rect::new(frame.x + 11, body.bottom() + 3, w - 22, 3 * FONT.height());
        let scroll = Rect::new(frame.right() - 17, body.y, 17, body.h);
        let usable = (body.h - 4).max(LINE);
        let lines = (usable / LINE) as usize;
        let top = body.y + 2 + (usable % LINE) / 2;
        Self {
            frame,
            prev,
            next,
            body,
            notes,
            scroll,
            lines,
            top,
        }
    }
    pub fn appointment(&self, line: usize) -> Rect {
        let x = self.body.x + 111;
        Rect::new(
            x,
            self.top + LINE * line as i32 - 1,
            self.scroll.x - x - 1,
            LINE,
        )
    }
    pub fn line(&self, y: i32) -> usize {
        ((y - self.top).max(0) / LINE) as usize
    }
    pub fn note(&self, n: usize) -> Rect {
        Rect::new(
            self.notes.x,
            self.notes.y + n as i32 * FONT.height(),
            self.notes.w,
            FONT.height(),
        )
    }
    pub fn thumb(&self, first: usize, count: usize) -> Rect {
        let max = count.saturating_sub(self.lines).max(1);
        let offset = ((self.scroll.h - 49) * first.min(max) as i32 + max as i32 / 2) / max as i32;
        Rect::new(self.scroll.x, self.scroll.y + 16 + offset, 17, 17)
    }
}

// CALINIT.C creates a 36 x 20 horizontal scrollbar for previous and
// next. USER/WINSB.C uses StretchBlt to scale the 17px source buttons.
fn header_bar(c: &mut Canvas, p: &Page, pressed: Option<&str>) {
    let mut src = Canvas::new(36, 17);
    let bar = Bar {
        rect: Rect::new(0, 0, 36, 17),
        vertical: false,
        position: 0,
        max: 1,
    };
    bar.draw(
        &mut src,
        match pressed {
            Some("prev") => Some(Part::Previous),
            Some("next") => Some(Part::Next),
            _ => None,
        },
    );
    for y in 0..20 {
        let row = (y * 17 + 8) / 20;
        let start = (row * 36) as usize;
        c.blit(
            p.prev.x,
            p.prev.y + 1 + y,
            36,
            1,
            &src.pixels[start..start + 36],
        );
    }
}

pub(super) fn format_time(minute: u16, hour24: bool, suffix: bool) -> String {
    if hour24 {
        return format!("{:02}:{:02}", minute / 60, minute % 60);
    }
    let end = if !suffix {
        ""
    } else if minute < 720 {
        " AM"
    } else {
        " PM"
    };
    format!("{:2}:{:02}{end}", (minute / 60 + 11) % 12 + 1, minute % 60)
}

pub(super) struct MonthGrid {
    first: usize,
    days: u8,
    weeks: usize,
    grid: Rect,
}
impl MonthGrid {
    pub fn new(date: Date, r: Rect) -> Self {
        let first = (packed(date.replace_day(1).unwrap()) as usize + 2) % 7;
        let days = date.month().length(date.year());
        let weeks = (first + days as usize).div_ceil(7);
        let grid = Rect::new(r.x - 1, r.y + 39, r.w + 1, r.h - 39);
        Self {
            first,
            days,
            weeks,
            grid,
        }
    }
    fn x(&self, i: usize) -> i32 {
        if i == 7 {
            self.grid.right()
        } else {
            self.grid.x + i as i32 * (self.grid.w / 7)
        }
    }
    fn y(&self, i: usize) -> i32 {
        if i == self.weeks {
            self.grid.bottom()
        } else {
            self.grid.y + i as i32 * ((self.grid.h - 1) / self.weeks as i32)
        }
    }
    fn cell(&self, day: u8) -> Rect {
        let i = self.first + day as usize - 1;
        let (x, y) = (i % 7, i / 7);
        Rect::new(
            self.x(x) + 1,
            self.y(y) + 1,
            self.x(x + 1) - self.x(x) - 1,
            self.y(y + 1) - self.y(y) - 1,
        )
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<u8> {
        if !self.grid.contains(x, y) {
            return None;
        }
        (1..=self.days).find(|&day| {
            let r = self.cell(day);
            Rect::new(r.x - 1, r.y - 1, r.w + 1, r.h + 1).contains(x, y)
        })
    }

    fn draw(&self, c: &mut Canvas, calendar: &Calendar, today: Date) {
        let d = calendar.date;
        let title = format!("{} {}", d.month(), d.year());
        c.text(
            self.grid.x + 1 + (self.grid.w - 17 - title.len() as i32 * 7) / 2,
            self.grid.y - 37,
            &title,
            FONT,
            BLACK,
        );
        for (i, letter) in ["S", "M", "T", "W", "T", "F", "S"].iter().enumerate() {
            let x = self.x(i);
            c.text(
                x + (self.x(i + 1) - x - 7) / 2,
                self.grid.y - 18,
                letter,
                FONT,
                BLACK,
            );
            if i > 0 {
                c.line(x, self.grid.y, x, self.grid.bottom() - 1, BLACK);
            }
        }
        for i in 0..self.weeks {
            c.line(
                self.grid.x,
                self.y(i),
                self.grid.right() - 1,
                self.y(i),
                BLACK,
            );
        }
        for day in 1..=self.days {
            let cell = self.cell(day);
            let date = d.replace_day(day).unwrap();
            let color = if date == d {
                c.fill(cell, BLACK);
                WHITE
            } else {
                BLACK
            };
            let y = cell.y + (cell.h + 1 - FONT.height()) / 2;
            let x = cell.x + (cell.w - 14) / 2;
            c.push_clip(cell);
            if let Some(entry) = calendar.book.days.get(&date) {
                draw_mark(c, x, y, entry.marks, color);
            }
            if date == today {
                c.text(cell.x, y, ">", FONT, color);
                c.text(cell.right() - 9, y, "<", FONT, color);
            }
            c.text(
                x + if day < 10 { 3 } else { 0 },
                y,
                &day.to_string(),
                FONT,
                color,
            );
            c.pop_clip();
        }
    }
}

fn draw_mark(c: &mut Canvas, x: i32, y: i32, marks: u16, color: Color) {
    let r = Rect::new(x - 2, y - 2, 21, 19);
    if marks & MARK_BOX != 0 {
        c.frame(r, color);
    }
    if marks & MARK_PARENS != 0 {
        c.text(x - 10, y, "(", FONT, color);
        c.text(x + 19, y, ")", FONT, color);
    }
    if marks & MARK_CIRCLE != 0 {
        let x = x - 8;
        let y = y + 19;
        c.line(x, y - 1, x + 1, y - 1, color);
        c.line(x - 1, y, x - 1, y + 1, color);
        c.line(x + 2, y, x + 2, y + 1, color);
        c.line(x, y + 2, x + 1, y + 2, color);
    }
    if marks & MARK_CROSS != 0 {
        c.line(x - 9, y - 8, x - 5, y - 4, color);
        c.line(x - 5, y - 8, x - 9, y - 4, color);
    }
    if marks & MARK_UNDER != 0 {
        c.line(r.x, r.bottom() - 1, r.right() - 1, r.bottom() - 1, color);
    }
}

fn bell(c: &mut Canvas, x: i32, y: i32) {
    // ALARMBEL.BMP, bottom-up 16x16 monochrome DIB.
    static BMP: Asset<&'static [u8]> = Asset::new(|p| p.bytes("calendar/alarm.bmp"));
    for row in 0..16 {
        let i = 32 + (15 - row) * 4;
        let bits = u16::from_be_bytes([BMP[i], BMP[i + 1]]);
        for col in 0..16 {
            if bits & (0x8000 >> col) == 0 {
                c.pixel(x + col, y + row as i32, BLACK);
            }
        }
    }
}

impl Calendar {
    pub(super) fn paint(
        &self,
        c: &mut Canvas,
        r: Rect,
        active: bool,
        now: u64,
        wall: OffsetDateTime,
    ) {
        let p = Page::new(r);
        c.fill(r, WHITE);
        c.frame(p.frame, BLACK);
        c.line(p.frame.x, p.body.y, p.frame.right() - 1, p.body.y, BLACK);
        c.line(
            p.frame.x,
            p.body.bottom(),
            p.frame.right() - 1,
            p.body.bottom(),
            BLACK,
        );
        c.text(
            p.frame.x + 8,
            p.frame.y + 3,
            &format_time(minute_of_day(wall), self.book.hour24, true),
            FONT,
            BLACK,
        );
        header_bar(c, &p, self.pressed);
        let d = self.date;
        let long = format!("{}, {} {}, {}", d.weekday(), d.month(), d.day(), d.year());
        let x = p.next.right() + 9;
        let title = if FONT.width(&long) + x >= p.frame.right() {
            format!("{} {}, {}", d.month(), d.day(), d.year())
        } else {
            long
        };
        c.text(x, p.frame.y + 3, &title, FONT, BLACK);
        if self.month {
            MonthGrid::new(d, p.body).draw(c, self, wall.date());
        } else {
            self.day_paint(c, &p, active, now);
        }
        self.draw_notes(c, &p, active, now);
    }

    fn day_paint(&self, c: &mut Canvas, p: &Page, active: bool, now: u64) {
        let times = self.slots();
        let top = self.first(&times, p);
        let day = self.book.days.get(&self.date);
        for (line, &tm) in times.iter().skip(top).take(p.lines).enumerate() {
            let r = p.appointment(line);
            let y = r.y + 1;
            let a = day.and_then(|day| day.times.get(&tm));
            if a.is_some_and(|a| a.alarm) {
                bell(c, p.body.x + 8, y);
            }
            c.text(
                p.body.x + 32,
                y,
                &format_time(tm, self.book.hour24, line == 0 || tm == 720),
                FONT,
                BLACK,
            );
            let text = a.map_or("", |a| &a.text);
            if tm == self.time && !self.editing_notes {
                self.cursor.draw(c, r, text, FONT, active, now);
            } else {
                c.push_clip(r);
                c.text(r.x + 2, y, text, FONT, BLACK);
                c.pop_clip();
            }
        }
        let bar = Bar {
            rect: p.scroll,
            vertical: true,
            position: top,
            max: times.len().saturating_sub(p.lines),
        };
        bar.draw(
            c,
            match self.pressed {
                Some("up") => Some(Part::Previous),
                Some("down") => Some(Part::Next),
                _ => None,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;
    #[test]
    fn original_vga_subwindow_and_variable_week_count() {
        let p = Page::new(Rect::new(32, 64, 419, 367));
        assert_eq!(p.frame, Rect::new(42, 80, 398, 335));
        assert_eq!(p.lines, 14);
        let dec = MonthGrid::new(date!(2026 - 12 - 28), p.body);
        assert_eq!(dec.weeks, 5);
        assert_eq!(dec.cell(28), Rect::new(99, 313, 55, 44));
        assert_eq!(dec.hit(124, 336), Some(28));
        assert_eq!(dec.hit(64, 154), None);
        assert_eq!(MonthGrid::new(date!(2026 - 02 - 01), p.body).weeks, 4);
        assert_eq!(MonthGrid::new(date!(2026 - 08 - 01), p.body).weeks, 6);
    }

    #[test]
    fn suffix_only_on_first_visible_appointment_and_noon() {
        assert_eq!(format_time(420, false, true), " 7:00 AM");
        assert_eq!(format_time(480, false, false), " 8:00");
        assert_eq!(format_time(720, false, true), "12:00 PM");
        assert_eq!(format_time(13 * 60, true, true), "13:00");
    }
}
