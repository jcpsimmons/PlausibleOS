//! WIN31/APPS/CALENDAR, day and month windows. Native file dialogs and
//! clipboard communication are requested from USER. All records stay local.
mod dialog;
mod file;
mod layout;
mod notes;
use super::{line::Selection, local_time};
use crate::{api::*, gdi::*, kernel};
use dialog::{Dialog, DialogKind, Response};
use file::*;
use layout::{MonthGrid, Page};
use std::path::{Path, PathBuf};
use time::{Date, Duration, Month, OffsetDateTime, PrimitiveDateTime};

pub struct Calendar {
    path: Option<PathBuf>,
    dirty: bool,
    book: Book,
    date: Date,
    sticky: u8,
    month: bool,
    time: u16,
    scroll: usize,
    editing_notes: bool,
    cursor: Selection,
    dragging: bool,
    pressed: Option<&'static str>,
    thumb: Option<i32>,
    prompt: Option<Dialog>,
    last_check: Option<PrimitiveDateTime>,
    size: (i32, i32),
}
fn minute_of_day(t: OffsetDateTime) -> u16 {
    u16::from(t.hour()) * 60 + u16::from(t.minute())
}
fn today() -> Date {
    local_time().date().clamp(EPOCH, LAST)
}

impl Default for Calendar {
    fn default() -> Self {
        Self::with_book(Book::default(), today())
    }
}

impl Calendar {
    fn with_book(book: Book, date: Date) -> Self {
        let time = book.start / book.interval * book.interval;
        Self {
            path: None,
            dirty: false,
            date,
            sticky: date.day(),
            month: false,
            time,
            scroll: usize::from(time / book.interval),
            book,
            editing_notes: false,
            cursor: Selection::default(),
            dragging: false,
            pressed: None,
            thumb: None,
            prompt: None,
            last_check: None,
            size: (419, 367),
        }
    }

    // CALDAY.C FillTld and FGetNextLd merge the regular interval and any
    // intervening special appointment times into one sorted line table.
    fn slots(&self) -> Vec<u16> {
        let mut times: Vec<u16> = (0..1440).step_by(self.book.interval as usize).collect();
        if let Some(day) = self.book.days.get(&self.date) {
            times.extend(day.times.keys().copied());
            times.sort_unstable();
            times.dedup();
        }
        times
    }
    fn first(&self, times: &[u16], p: &Page) -> usize {
        let cur = times.partition_point(|&t| t < self.time);
        self.scroll
            .clamp((cur + 1).saturating_sub(p.lines), cur)
            .min(times.len().saturating_sub(p.lines))
    }
    fn select(&mut self, date: Date) {
        if !(EPOCH..=LAST).contains(&date) {
            return;
        }
        self.date = date;
        self.sticky = date.day();
        self.editing_notes = false;
        let times = self.slots();
        self.scroll = times
            .partition_point(|&t| t <= self.book.start)
            .saturating_sub(1);
        self.time = times[self.scroll];
        self.reset_cursor();
    }
    fn view(&mut self, month: bool) {
        self.month = month;
        self.editing_notes = false;
        self.reset_cursor();
    }

    // CALMON2.C FMonthPrev/FMonthNext/UpdateMonth remember the requested
    // day across short months, e.g. Jan 31 -> Feb 28 -> Mar 31.
    fn step(&mut self, dir: i32) {
        if !self.month {
            self.select(self.date + Duration::days(i64::from(dir)));
            return;
        }
        let i = self.date.year() * 12 + self.date.month() as i32 - 1 + dir;
        let (year, month) = (i / 12, Month::try_from((i % 12 + 1) as u8).unwrap());
        if !(1980..=2099).contains(&year) {
            return;
        }
        let day = self.sticky;
        self.select(Date::from_calendar_date(year, month, day.min(month.length(year))).unwrap());
        self.sticky = day;
    }

    fn text(&self) -> &str {
        if self.editing_notes {
            return self.notes();
        }
        if self.month {
            return "";
        }
        self.book
            .days
            .get(&self.date)
            .and_then(|day| day.times.get(&self.time))
            .map_or("", |a| &a.text)
    }
    fn reset_cursor(&mut self) {
        let end = self.text().len();
        self.cursor.set(end, false);
    }
    fn focus_note(&mut self, editing: bool) {
        self.editing_notes = editing;
        self.reset_cursor();
    }
    fn set_day(&mut self, mut day: Day) -> Result<(), String> {
        day.clean();
        day.record(self.date)?;
        let old = self.book.days.get(&self.date);
        if old == Some(&day) || old.is_none() && day.empty() {
            return Ok(());
        }
        if day.empty() {
            self.book.days.remove(&self.date);
        } else {
            self.book.days.insert(self.date, day);
        }
        self.dirty = true;
        Ok(())
    }

    fn update(&mut self, op: impl FnOnce(&mut Selection, &mut String)) -> Action {
        if self.month && !self.editing_notes {
            return Action::None;
        }
        let mut text = self.text().to_owned();
        let mut cursor = self.cursor.clone();
        op(&mut cursor, &mut text);
        let mut day = self.book.days.get(&self.date).cloned().unwrap_or_default();
        if self.editing_notes {
            day.notes = text;
        } else {
            day.times.entry(self.time).or_default().text = text;
        }
        if let Err(error) = self.set_day(day) {
            return Self::error(error);
        }
        self.cursor = cursor;
        Action::None
    }

    fn scroll_day(&mut self, p: &Page, delta: i32) {
        let slots = self.slots();
        let top = self.first(&slots, p);
        self.scroll =
            (top as i32 + delta).clamp(0, slots.len().saturating_sub(p.lines) as i32) as usize;
        let high = slots[(self.scroll + p.lines - 1).min(slots.len() - 1)];
        let time = self.time.clamp(slots[self.scroll], high);
        if self.time != time {
            self.time = time;
            if !self.editing_notes {
                self.reset_cursor();
            }
        }
    }

    fn move_line(&mut self, p: &Page, delta: i32) {
        let times = self.slots();
        let i = times.partition_point(|&t| t < self.time);
        let next = (i as i32 + delta).clamp(0, times.len() as i32 - 1) as usize;
        self.time = times[next];
        self.scroll = self.first(&times, p);
        self.reset_cursor();
    }

    // CALMAIN.C CalTimer / AlarmCheck and CALALARM.C GetNextAlarm.
    // Catch up after delayed ticks. A backward jump or at least a day
    // forward resynchronizes the alarm queue without replaying old dates.
    // The original list box becomes a USER message with one line per alarm.
    fn alarm_check(&mut self, now: OffsetDateTime) -> Action {
        let now = now.date().with_hms(now.hour(), now.minute(), 0).unwrap();
        let last = self.last_check.replace(now);
        if last == Some(now) {
            return Action::None;
        }
        let early = Duration::minutes(i64::from(self.book.early));
        let start = match last {
            Some(prev) if prev < now && now - prev < Duration::days(1) => {
                prev + early + Duration::minutes(1)
            }
            _ => now,
        };
        let stop = now + early;
        let minute = |dt: PrimitiveDateTime| u16::from(dt.hour()) * 60 + u16::from(dt.minute());
        let mut due = Vec::new();
        for (&date, day) in self.book.days.range(start.date()..=stop.date()) {
            let first = if date == start.date() {
                minute(start)
            } else {
                0
            };
            let last = if date == stop.date() {
                minute(stop)
            } else {
                1439
            };
            for (&tm, appointment) in day.times.range(first..=last) {
                if appointment.alarm {
                    let at = layout::format_time(tm, self.book.hour24, true);
                    due.push(format!("{at}  {}", appointment.text));
                }
            }
        }
        if due.is_empty() {
            Action::None
        } else {
            Action::Message("Calendar Alarm".into(), due.join("\n"))
        }
    }

    fn error(e: impl Into<String>) -> Action {
        Action::Message("Calendar".into(), e.into())
    }

    fn command(&mut self, id: &str) -> Action {
        match id {
            "new" => return Action::New,
            "open" => return Action::Open,
            "save" => return Action::Save,
            "saveas" => return Action::SaveAs,
            "exit" => return Action::Close,
            "day" => self.view(false),
            "month" => self.view(true),
            "prev" => self.step(-1),
            "next" => self.step(1),
            "today" => self.select(today()),
            "copy" | "cut" if !self.cursor.range().is_empty() => {
                let clip = self.text()[self.cursor.range()].to_string();
                if id == "cut" {
                    self.update(|cursor, text| cursor.insert(text, ""));
                }
                return Action::Copy(clip);
            }
            "paste" if !self.month || self.editing_notes => return Action::Paste,
            "remove" => self.prompt = Some(Dialog::new(DialogKind::Remove, self)),
            "date" => self.prompt = Some(Dialog::new(DialogKind::Date, self)),
            "special" if !self.month => self.prompt = Some(Dialog::new(DialogKind::Special, self)),
            "early" => self.prompt = Some(Dialog::new(DialogKind::Alarm, self)),
            "mark" => self.prompt = Some(Dialog::new(DialogKind::Mark, self)),
            "interval" => self.prompt = Some(Dialog::new(DialogKind::Settings, self)),
            "alarm" if !self.month && !self.editing_notes => {
                let mut day = self.book.days.get(&self.date).cloned().unwrap_or_default();
                let a = day.times.entry(self.time).or_default();
                a.alarm = !a.alarm;
                if let Err(e) = self.set_day(day) {
                    return Self::error(e);
                }
                self.last_check = None;
            }
            "help" => return Action::Message(
                "Calendar Help".into(),
                concat!(
                    "F8 shows appointments. F9 shows the month. Double-click the date to switch views. ",
                    "Use Tab for notes and F5 for a reminder while Calendar is open. ",
                    "Files use Windows ANSI."
                ).into(),
            ),
            "about" => return Action::About,
            _ => {}
        }
        Action::None
    }

    fn key(&mut self, p: &Page, k: Key, m: Mods) -> Action {
        if m.shortcut() {
            match k {
                Key::Char('n') => return self.command("new"),
                Key::Char('o') => return self.command("open"),
                Key::Char('s') => return self.command(if m.shift { "saveas" } else { "save" }),
                Key::Char('x') => return self.command("cut"),
                Key::Char('c') | Key::Insert => return self.command("copy"),
                Key::Char('v') => return self.command("paste"),
                Key::PageUp => return self.command("prev"),
                Key::PageDown => return self.command("next"),
                Key::Char('t') => return self.command("today"),
                Key::Home | Key::End if !self.editing_notes && !self.month => {
                    let target = self.book.start + if k == Key::End { 720 } else { 0 };
                    let slots = self.slots();
                    self.time = slots[slots.partition_point(|&t| t <= target).saturating_sub(1)];
                    self.scroll = self.first(&slots, p);
                    self.reset_cursor();
                    return Action::None;
                }
                _ => {}
            }
        }
        match k {
            Key::F(1) => return self.command("help"),
            Key::F(4) => return self.command("date"),
            Key::F(5) => return self.command("alarm"),
            Key::F(6) => return self.command("mark"),
            Key::F(7) => return self.command("special"),
            Key::F(8) => self.view(false),
            Key::F(9) => self.view(true),
            Key::Tab => self.focus_note(!self.editing_notes),
            Key::Enter if self.editing_notes => return self.update(|c, s| c.replace(s, "\n")),
            Key::Home | Key::End | Key::Up | Key::Down | Key::PageUp | Key::PageDown
                if self.editing_notes && !m.shortcut() =>
            {
                self.note_key(p, k, m.shift)
            }
            _ if self.month && !self.editing_notes => {
                let delta = match k {
                    Key::Left => -1,
                    Key::Right => 1,
                    Key::Up => -7,
                    Key::Down => 7,
                    Key::PageUp => return self.command("prev"),
                    Key::PageDown => return self.command("next"),
                    Key::Enter => return self.command("day"),
                    Key::Home => return self.command("today"),
                    _ => 0,
                };
                if delta != 0 {
                    self.select(self.date + Duration::days(delta));
                }
            }
            Key::Up => self.move_line(p, -1),
            Key::Down | Key::Enter => self.move_line(p, 1),
            Key::PageUp => self.move_line(p, -(p.lines as i32)),
            Key::PageDown => self.move_line(p, p.lines as i32),
            _ => {
                return self.update(|cursor, s| {
                    cursor.key(k, m, s);
                });
            }
        }
        Action::None
    }

    fn place_cursor(&mut self, p: &Page, x: i32, y: i32, extend: bool) {
        if self.editing_notes {
            self.place_note(p, x, y, extend);
            return;
        }
        let rect = p.appointment(0);
        let mut cursor = std::mem::take(&mut self.cursor);
        cursor.place(self.text(), Font::System, rect, x, extend);
        self.cursor = cursor;
    }

    fn down(&mut self, p: &Page, x: i32, y: i32, m: Mods, clicks: u8) -> Action {
        if p.prev.contains(x, y) || p.next.contains(x, y) {
            let id = if p.prev.contains(x, y) {
                "prev"
            } else {
                "next"
            };
            self.pressed = Some(id);
            return self.command(id);
        }
        if !p.frame.contains(x, y) {
            return Action::None;
        }
        if y < p.body.y {
            if x >= p.next.right() && clicks == 2 {
                self.view(!self.month);
            }
            return Action::None;
        } else if y >= p.body.bottom() {
            if !self.editing_notes {
                self.editing_notes = true;
                self.cursor.set(0, false);
            }
        } else if self.month {
            if let Some(day) = MonthGrid::new(self.date, p.body).hit(x, y) {
                self.select(self.date.replace_day(day).unwrap());
                if clicks == 2 {
                    self.view(false);
                }
            }
            return Action::None;
        } else if p.scroll.contains(x, y) {
            let times = self.slots();
            let thumb = p.thumb(self.first(&times, p), times.len());
            let delta = if y < p.scroll.y + 17 {
                self.pressed = Some("up");
                -1
            } else if y >= p.scroll.bottom() - 17 {
                self.pressed = Some("down");
                1
            } else if thumb.contains(x, y) {
                self.thumb = Some(y - thumb.y);
                0
            } else if y < thumb.y {
                -(p.lines as i32)
            } else {
                p.lines as i32
            };
            self.scroll_day(p, delta);
            return Action::None;
        } else {
            let times = self.slots();
            let n = self.first(&times, p) + p.line(y).min(p.lines - 1);
            if n >= times.len() {
                return Action::None;
            }
            self.time = times[n];
            self.focus_note(false);
            if clicks >= 2 && x < p.body.x + 31 {
                return self.command("alarm");
            }
        }
        self.dragging = true;
        self.place_cursor(p, x, y, m.shift);
        if clicks >= 2 {
            let n = self.text().len();
            self.cursor.set(0, false);
            self.cursor.set(n, true);
        }
        Action::None
    }
}

impl App for Calendar {
    fn title(&self) -> String {
        let title = self
            .path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or("(Untitled)");
        format!("Calendar - {title}")
    }
    fn menus(&self) -> Vec<Menu> {
        let selection = !self.cursor.range().is_empty();
        let editing = !self.month || self.editing_notes;
        let alarm = self
            .book
            .days
            .get(&self.date)
            .and_then(|day| day.times.get(&self.time))
            .is_some_and(|a| a.alarm);
        vec![
            (
                "&File",
                vec![
                    Item::new("&New", "new"),
                    Item::new("&Open...", "open"),
                    Item::new("&Save", "save"),
                    Item::new("Save &As...", "saveas"),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Edit",
                vec![
                    Item::new("Cu&t\tCtrl+X", "cut").enabled(selection),
                    Item::new("&Copy\tCtrl+C", "copy").enabled(selection),
                    Item::new("&Paste\tCtrl+V", "paste").enabled(editing),
                    Item::new("&Remove...", "remove"),
                ],
            ),
            (
                "&View",
                vec![
                    Item::new("&Day\tF8", "day").checked(!self.month),
                    Item::new("&Month\tF9", "month").checked(self.month),
                ],
            ),
            (
                "&Show",
                vec![
                    Item::new("&Today", "today"),
                    Item::new("&Previous\tCtrl+PgUp", "prev"),
                    Item::new("&Next\tCtrl+PgDn", "next"),
                    Item::new("&Date...\tF4", "date"),
                ],
            ),
            (
                "&Alarm",
                vec![
                    Item::new("&Set\tF5", "alarm")
                        .enabled(!self.month && !self.editing_notes)
                        .checked(alarm),
                    Item::new("&Controls...", "early"),
                ],
            ),
            (
                "&Options",
                vec![
                    Item::new("&Mark...\tF6", "mark"),
                    Item::new("&Special Time...\tF7", "special").enabled(!self.month),
                    Item::new("&Day Settings...", "interval"),
                ],
            ),
            (
                "&Help",
                vec![
                    Item::new("&Contents\tF1", "help"),
                    Item::new("&Search for Help On...", "search"),
                    Item::new("&How to Use Help", "usage"),
                    Item::sep(),
                    Item::new("&About Calendar...", "about"),
                ],
            ),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        self.paint(c, r, active && self.prompt.is_none(), now, local_time());
    }
    fn inactive_title(&self) -> bool {
        self.prompt.is_some()
    }
    fn overlay(&self, c: &mut Canvas, r: Rect, now: u64) {
        if let Some(prompt) = &self.prompt {
            prompt.draw(c, r, now);
        }
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        self.size = (w, h);
        if let Event::Tick(ticks) = e {
            if let Some(dialog) = &mut self.prompt {
                dialog.event(Event::Tick(ticks));
            }
            return self.alarm_check(local_time());
        }
        if let Some(mut dialog) = self.prompt.take() {
            let answer = dialog.event(e);
            let action = match answer {
                Response::Continue(action) => action,
                Response::Cancel => return Action::None,
                Response::Submit { delete } => match dialog.commit(self, delete) {
                    Ok(()) => return Action::None,
                    Err(message) => Self::error(message),
                },
            };
            self.prompt = Some(dialog);
            return action;
        }
        let page = Page::new(Rect::new(0, 0, w, h));
        match e {
            Event::Command(id) => return self.command(id),
            Event::Down(x, y, Mouse::Left, m, clicks) => return self.down(&page, x, y, m, clicks),
            Event::Move(x, y, _) => {
                if let Some(offset) = self.thumb {
                    let slots = self.slots();
                    let max = slots.len().saturating_sub(page.lines);
                    let target = (y - page.scroll.y - 16 - offset) * max as i32
                        / (page.scroll.h - 49).max(1);
                    self.scroll_day(&page, target - self.first(&slots, &page) as i32);
                } else if self.dragging {
                    self.place_cursor(&page, x, y, true);
                }
            }
            Event::Up(..) | Event::Blur => {
                self.dragging = false;
                self.pressed = None;
                self.thumb = None;
            }
            Event::Scroll(_, _, _, dy, _) if dy != 0 => {
                if self.month {
                    self.step(-dy.signum());
                } else {
                    self.scroll_day(&page, -dy.clamp(-48, 48));
                }
            }
            Event::Key(k, m) => return self.key(&page, k, m),
            Event::Text(text) | Event::Paste(text) => {
                if text.len() > 1600 {
                    return Self::error("The pasted text is too long for Calendar.");
                }
                if self.editing_notes {
                    let lines: String = text
                        .replace("\r\n", "\n")
                        .replace('\r', "\n")
                        .replace('\t', " ")
                        .chars()
                        .filter(|&ch| ch == '\n' || !ch.is_control())
                        .collect();
                    return self.update(|cursor, s| cursor.replace(s, &lines));
                }
                let single_line = text.replace("\r\n", " ").replace(['\n', '\r', '\t'], " ");
                return self.update(|cursor, s| cursor.insert(s, &single_line));
            }
            _ => {}
        }
        Action::None
    }
    fn cursor(&self, x: i32, y: i32) -> Cursor {
        if let Some(dialog) = &self.prompt {
            return dialog.cursor(x, y);
        }
        let p = Page::new(Rect::new(0, 0, self.size.0, self.size.1));
        if p.notes.contains(x, y)
            || !self.month && p.body.contains(x, y) && x >= p.body.x + 111 && x < p.scroll.x
        {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn audible(&self) -> bool {
        self.book.sound
    }
    fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
    fn filename(&self) -> String {
        self.path()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled.cal".into())
    }
    fn extensions(&self) -> Vec<&'static str> {
        vec!["cal"]
    }
    fn load(&mut self, path: &Path) -> Result<(), String> {
        let book = Book::parse(&kernel::read_file(path, MAX_FILE)?)?;
        *self = Self::with_book(book, today());
        self.path = Some(path.into());
        Ok(())
    }
    fn save(&mut self, path: &Path) -> Result<(), String> {
        kernel::write_file(path, &self.book.serialize()?)?;
        self.path = Some(path.into());
        self.dirty = false;
        Ok(())
    }
    fn new_document(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::{date, datetime};
    fn event(a: &mut Calendar, e: Event) -> Action {
        a.event(e, 419, 367)
    }
    fn key(a: &mut Calendar, k: Key) {
        event(a, Event::Key(k, Mods::default()));
    }

    #[test]
    fn original_user_workflow_reproduces_cal_file() {
        let mut app = Calendar::with_book(Book::default(), date!(2026 - 12 - 28));
        event(&mut app, Event::Text("hello".into()));
        key(&mut app, Key::Tab);
        event(&mut app, Event::Text("notes".into()));
        assert!(app.dirty());
        assert_eq!(
            app.book.serialize().unwrap(),
            include_bytes!("calendar/sample.cal")
        );
        app.new_document();
        assert!(!app.dirty());
    }

    #[test]
    fn load_and_save_use_the_original_binary_document() {
        let sample =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("src/accessories/calendar/sample.cal");
        let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/accessories");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!("calendar-{}.cal", std::process::id()));
        let mut app = Calendar::default();
        app.load(&sample).unwrap();
        assert_eq!(app.path(), Some(sample.as_path()));
        app.select(date!(2026 - 12 - 28));
        assert_eq!(app.text(), "hello");
        assert_eq!(app.notes(), "notes");
        app.save(&path).unwrap();
        assert_eq!(app.path(), Some(path.as_path()));
        assert_eq!(
            kernel::read_file(&path, MAX_FILE).unwrap(),
            include_bytes!("calendar/sample.cal")
        );
        app.new_document();
        app.load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert!(!app.dirty());
        app.select(date!(2026 - 12 - 28));
        key(&mut app, Key::Tab);
        assert_eq!(app.text(), "notes");
    }

    #[test]
    fn multiline_notes_preserve_edits_across_selection_and_save() {
        let day = date!(2026 - 12 - 28);
        let mut app = Calendar::with_book(Book::default(), day);
        key(&mut app, Key::Tab);
        event(&mut app, Event::Paste("First\r\nSecond\rThird".into()));
        assert_eq!(app.text(), "First\nSecond\nThird");
        key(&mut app, Key::Home);
        key(&mut app, Key::Backspace);
        assert_eq!(app.text(), "First\nSecondThird");
        key(&mut app, Key::Enter);
        assert_eq!(app.text(), "First\nSecond\nThird");
        let saved = app.book.serialize().unwrap();
        assert!(saved.windows(2).any(|bytes| bytes == b"\r\n"));
        assert_eq!(Book::parse(&saved).unwrap().days[&day].notes, app.text());
        event(
            &mut app,
            Event::Key(
                Key::Char('a'),
                Mods {
                    ctrl: true,
                    ..Default::default()
                },
            ),
        );
        assert!(matches!(app.command("cut"),Action::Copy(text) if text == "First\nSecond\nThird"));
        assert!(app.book.days.is_empty());
    }

    #[test]
    fn sticky_month_and_year_limits() {
        let mut app = Calendar::with_book(Book::default(), date!(2024 - 01 - 31));
        key(&mut app, Key::F(9));
        key(&mut app, Key::PageDown);
        assert_eq!(app.date, date!(2024 - 02 - 29));
        key(&mut app, Key::PageDown);
        assert_eq!(app.date, date!(2024 - 03 - 31));
        app.select(LAST);
        key(&mut app, Key::Right);
        assert_eq!(app.date, LAST);
        app.select(EPOCH);
        key(&mut app, Key::Up);
        assert_eq!(app.date, EPOCH);
    }

    #[test]
    fn non_ansi_rejected_before_mutating_document() {
        let mut app = Calendar::default();
        assert!(matches!(
            event(&mut app, Event::Text("🕰".into())),
            Action::Message(..)
        ));
        assert!(app.text().is_empty() && !app.dirty());
    }

    #[test]
    fn early_ring_and_delayed_ticks_cross_midnight_without_repeats() {
        let mut app = Calendar::with_book(Book::default(), date!(2026 - 12 - 28));
        app.book.early = 5;
        for (day, tm, text) in [
            (28, 1439, "Today"),
            (29, 3, "Midnight"),
            (29, 9, "Coffee"),
            (30, 1, "Old"),
        ] {
            let date = app.date.replace_day(day).unwrap();
            let a = app
                .book
                .days
                .entry(date)
                .or_default()
                .times
                .entry(tm)
                .or_default();
            a.alarm = true;
            a.text = text.into();
        }
        let t = datetime!(2026-12-28 23:58 UTC);
        assert!(
            matches!(app.alarm_check(t),Action::Message(_,s) if s.contains("Today") && s.contains("Midnight"))
        );
        assert!(matches!(
            app.alarm_check(t + Duration::seconds(90)),
            Action::None
        ));
        assert!(
            matches!(app.alarm_check(t + Duration::minutes(20)),Action::Message(_,s) if s.contains("Coffee") && !s.contains("Midnight"))
        );
        assert!(matches!(
            app.alarm_check(t + Duration::days(2)),
            Action::None
        ));
    }

    #[test]
    fn alarm_and_out_of_interval_appointment() {
        let mut app = Calendar::with_book(Book::default(), date!(2026 - 12 - 28));
        key(&mut app, Key::F(7));
        event(&mut app, Event::Text("08:13".into()));
        key(&mut app, Key::Enter);
        event(&mut app, Event::Text("Meet".into()));
        key(&mut app, Key::F(5));
        assert!(app.slots().contains(&493));
        let wall = datetime!(2026-12-28 08:13 UTC);
        assert!(matches!(app.alarm_check(wall),Action::Message(_,s) if s.contains("Meet")));
        assert!(matches!(app.alarm_check(wall), Action::None));
    }
}

#[test]
fn vga_calendar() {
    let mut calendar = Calendar::with_book(Book::default(), time::macros::date!(2026 - 12 - 28));
    let mut c = Canvas::new(640, 480);
    let r = Rect::new(32, 64, 419, 367);
    calendar.paint(
        &mut c,
        r,
        false,
        0,
        time::macros::datetime!(2026-12-28 22:27 UTC),
    );
    crate::pointer::draw_cursor(&mut c, 320, 240, Cursor::Text);
    super::compare_reference(&c, r, "cal");
    calendar.view(true);
    calendar.paint(
        &mut c,
        r,
        false,
        0,
        time::macros::datetime!(2026-12-28 22:29 UTC),
    );
    crate::pointer::draw_cursor(&mut c, 320, 240, Cursor::Arrow);
    super::compare_reference(&c, r, "calm");
    let mut sample = Calendar::with_book(
        Book::parse(include_bytes!("calendar/sample.cal")).unwrap(),
        time::macros::date!(2026 - 12 - 28),
    );
    sample.focus_note(true);
    sample.paint(
        &mut c,
        r,
        true,
        0,
        time::macros::datetime!(2026-12-28 22:29 UTC),
    );
    crate::pointer::draw_cursor(&mut c, 320, 240, Cursor::Text);
    super::compare_reference(&c, r, "calsave");
}
