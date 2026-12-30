//! The phone book. TERMINAL's Settings, Phone Number dialog kept one number.
//! This one keeps a short list and stores it in TERMINAL.INI.
use super::net::Address;
use crate::{
    api::*,
    gdi::*,
    kernel::{read_file, write_file},
    notepad::dialogs::{Field, LABEL, Position, button, frame, label},
};
use std::path::PathBuf;

/// Where PDL Net answers. Change this one line when a public node exists.
pub const PDL_NET: &str = "localhost:2323";
const PDL_NAME: &str = "PDL Net";

const HEADER: &str = "; PlausibleOS Terminal 1";
const LIMIT: usize = 64 * 1024;
const MAX_ENTRIES: usize = 32;
const NAME_LIMIT: usize = 32;
const DIAL_LIMIT: usize = 270;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub dial: String,
}

pub struct Book {
    pub entries: Vec<Entry>,
    pub current: usize,
    /// Show messages from other callers in a message box.
    pub boxes: bool,
    path: Option<PathBuf>,
    loaded: Option<String>,
}
impl Default for Book {
    fn default() -> Self {
        Self {
            entries: vec![Entry {
                name: PDL_NAME.into(),
                dial: PDL_NET.into(),
            }],
            current: 0,
            boxes: true,
            path: None,
            loaded: None,
        }
    }
}

fn parse(text: &str) -> Option<Book> {
    let mut book = Book::default();
    let mut lines = text.lines();
    if lines.next()? != HEADER || lines.next()? != "[Phone]" {
        return None;
    }
    for line in lines {
        let (key, value) = line.split_once('=')?;
        match key {
            "MessageBoxes" => book.boxes = value != "0",
            "Current" => book.current = value.parse().ok()?,
            "Entry" => {
                let (name, dial) = value.split_once('\t')?;
                if book.entries.len() == MAX_ENTRIES
                    || name.is_empty()
                    || name.chars().count() > NAME_LIMIT
                    || name.chars().any(char::is_control)
                {
                    return None;
                }
                Address::parse(dial).ok()?;
                book.entries.push(Entry {
                    name: name.into(),
                    dial: dial.into(),
                })
            }
            _ => return None,
        }
    }
    (book.current < book.entries.len()).then_some(book)
}

impl Book {
    /// A damaged file is left alone and the session uses the defaults.
    pub fn with_settings(path: PathBuf) -> Self {
        let text = match crate::platform::fs::exists(&path) {
            Ok(false) => None,
            Ok(true) => match read_file(&path, LIMIT)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
            {
                Some(text) => Some(text),
                None => return Self::default(),
            },
            Err(_) => return Self::default(),
        };
        let book = match &text {
            Some(text) => match parse(text) {
                Some(book) => book,
                None => return Self::default(),
            },
            None => Self::default(),
        };
        Self {
            path: Some(path),
            loaded: text,
            ..book
        }
    }
    /// PDL Net is built in, so the file never pins an old address for it.
    fn encode(&self) -> String {
        let mut text = format!("{HEADER}\n[Phone]\nMessageBoxes={}\n", u8::from(self.boxes));
        for e in &self.entries[1..] {
            text += &format!("Entry={}\t{}\n", e.name, e.dial);
        }
        text + &format!("Current={}\n", self.current)
    }
    pub fn save(&mut self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let next = self.encode();
        if self.loaded.as_ref() == Some(&next) {
            return Ok(());
        }
        match &self.loaded {
            None if crate::platform::fs::exists(path).unwrap_or(true) => {
                return Err("Settings already exist.".into());
            }
            Some(last) if read_file(path, LIMIT)? != last.as_bytes() => {
                return Err("Settings changed in another session.".into());
            }
            _ => {}
        }
        if let Some(parent) = path.parent() {
            crate::platform::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        write_file(path, next.as_bytes())?;
        self.loaded = Some(next);
        Ok(())
    }
    pub fn entry(&self) -> &Entry {
        &self.entries[self.current]
    }
}

const SIZE: (i32, i32) = (344, 236);
const LIST: Rect = Rect::new(16, 48, 212, 93);
const NAME: Rect = Rect::new(70, 150, 158, 20);
const DIAL: Rect = Rect::new(70, 176, 258, 20);
const ROWS: usize = 7;
const BUTTONS: [(&str, i32); 4] = [("OK", 48), ("&Save", 76), ("&Remove", 104), ("Cancel", 132)];
const OK: usize = 3;
const SAVE: usize = 4;
const REMOVE: usize = 5;
const CANCEL: usize = 6;

fn target(id: usize) -> Rect {
    match id {
        0 => LIST,
        1 => NAME,
        2 => DIAL,
        _ => Rect::new(244, BUTTONS[id - OK].1, 84, 24),
    }
}

pub enum Outcome {
    None,
    Cancel,
    Dial,
    Action(Action),
}

/// Focus order: list, name, address, then the buttons.
pub struct Dialog {
    pos: Position,
    placed: std::cell::Cell<bool>,
    fields: [Field; 2],
    focus: usize,
    first: usize,
    selected: Option<usize>,
    error: String,
    now: u64,
}
impl Dialog {
    pub fn new(book: &Book, w: i32, h: i32) -> Self {
        let mut d = Self {
            pos: Position::default(),
            placed: false.into(),
            fields: [Field::default(), Field::default()],
            focus: 0,
            first: 0,
            selected: None,
            error: String::new(),
            now: 0,
        };
        d.pos.open(Rect::new(
            (w - SIZE.0) / 2,
            (h - SIZE.1) / 2,
            SIZE.0,
            SIZE.1,
        ));
        d.select(book, book.current);
        d
    }
    fn select(&mut self, book: &Book, i: usize) {
        let e = &book.entries[i];
        self.fields[0].set_text(&e.name);
        self.fields[1].set_text(&e.dial);
        self.selected = Some(i);
        self.first = self.first.min(i).max((i + 1).saturating_sub(ROWS));
        self.error.clear();
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.pos.rect().contains(x, y)
    }
    pub fn tick(&mut self, now: u64) {
        self.now = now
    }
    /// Keep the fields as a book entry and make it the current number.
    fn keep(&mut self, book: &mut Book) -> Result<(), String> {
        let dial = self.fields[1].text().trim().to_owned();
        let address = Address::parse(&dial)?;
        let mut name = self.fields[0].text().trim().to_owned();
        if name.is_empty() {
            name = address.host.chars().take(NAME_LIMIT).collect();
        }
        let entry = Entry { name, dial };
        if let Some(i) = book.entries.iter().position(|e| *e == entry) {
            book.current = i;
        } else {
            let same = book.entries.iter().position(|e| e.name == entry.name);
            match same {
                Some(0) => return Err("PDL Net is built in. Choose a different name.".into()),
                Some(i) => {
                    book.entries[i] = entry;
                    book.current = i;
                }
                None if book.entries.len() == MAX_ENTRIES => {
                    return Err("The phone book is full. Remove an entry first.".into());
                }
                None => {
                    book.entries.push(entry);
                    book.current = book.entries.len() - 1;
                }
            }
        }
        self.select(book, book.current);
        book.save()
    }
    fn press(&mut self, book: &mut Book, id: usize) -> Outcome {
        match id {
            CANCEL => return Outcome::Cancel,
            REMOVE => match self.selected {
                Some(i) if i > 0 => {
                    book.entries.remove(i);
                    if book.current >= i {
                        book.current -= 1
                    }
                    self.select(book, book.current);
                    self.error = book.save().err().unwrap_or_default();
                }
                _ => self.error = "PDL Net is built in and stays in the list.".into(),
            },
            _ => match self.keep(book) {
                Ok(()) if id == OK => return Outcome::Dial,
                Ok(()) => {}
                Err(e) => self.error = e,
            },
        }
        Outcome::None
    }
    pub fn event(&mut self, book: &mut Book, e: Event) -> Outcome {
        if self.pos.drag(&e) {
            return Outcome::None;
        }
        let at = self.pos.rect();
        let field = |i: usize| target(i + 1).offset(at.x, at.y);
        match &e {
            Event::Key(Key::Escape, _) => return Outcome::Cancel,
            Event::Key(Key::Enter, _) => {
                let id = if self.focus >= OK { self.focus } else { OK };
                return self.press(book, id);
            }
            Event::Key(Key::Tab, m) => {
                self.focus = (self.focus + if m.shift { CANCEL } else { 1 }) % (CANCEL + 1);
                if let 1 | 2 = self.focus {
                    self.fields[self.focus - 1].select_all()
                }
            }
            Event::Key(Key::Char(c), m) if m.alt => {
                self.focus = match c.to_ascii_lowercase() {
                    'p' => 0,
                    'n' => 1,
                    'd' => 2,
                    's' => return self.press(book, SAVE),
                    'r' => return self.press(book, REMOVE),
                    _ => return Outcome::None,
                };
                if self.focus > 0 {
                    self.fields[self.focus - 1].select_all()
                }
            }
            Event::Key(Key::Space, _) if self.focus >= OK => return self.press(book, self.focus),
            Event::Key(k @ (Key::Up | Key::Down | Key::Home | Key::End), _) if self.focus == 0 => {
                let i = self.selected.unwrap_or(0);
                let last = book.entries.len() - 1;
                let i = match k {
                    Key::Up => i.saturating_sub(1),
                    Key::Down => (i + 1).min(last),
                    Key::Home => 0,
                    _ => last,
                };
                self.select(book, i);
            }
            Event::Scroll(_, _, _, dy, _) => {
                self.first = self
                    .first
                    .saturating_add_signed(-(*dy as isize))
                    .min(book.entries.len().saturating_sub(ROWS))
            }
            Event::Down(x, y, Mouse::Left, _, clicks) => {
                let (dx, dy) = (x - at.x, y - at.y);
                // The system box in the caption closes a dialog.
                if Rect::new(6, 5, 18, 18).contains(dx, dy) {
                    return Outcome::Cancel;
                }
                let Some(id) = (0..=CANCEL).find(|&i| target(i).contains(dx, dy)) else {
                    return Outcome::None;
                };
                self.focus = id;
                match id {
                    0 => {
                        let i = self.first + ((dy - LIST.y - 1).max(0) / 13) as usize;
                        if i < book.entries.len() {
                            self.select(book, i);
                            if *clicks > 1 {
                                return self.press(book, OK);
                            }
                        }
                    }
                    1 | 2 => {
                        self.fields[id - 1].event(&e, field(id - 1), 0, self.now);
                    }
                    _ => return self.press(book, id),
                }
            }
            _ if matches!(self.focus, 1 | 2) => {
                let i = self.focus - 1;
                let limit = [NAME_LIMIT, DIAL_LIMIT][i];
                if matches!(e, Event::Text(_) | Event::Paste(_)) {
                    self.error.clear()
                }
                return Outcome::Action(self.fields[i].event(&e, field(i), limit, self.now));
            }
            _ => {}
        }
        Outcome::None
    }
    pub fn draw(&self, book: &Book, c: &mut Canvas, client: Rect) {
        let r = self.pos.place(c, client);
        self.placed.set(true);
        let at = |b: Rect| b.offset(r.x, r.y);
        frame(c, r, "Phone Number", true);
        label(c, r.x + 16, r.y + 31, "&Phone Book:");
        let list = at(LIST);
        c.fill(list, WHITE);
        c.frame(list, BLACK);
        c.push_clip(list.inset(1));
        for (row, i) in (self.first..book.entries.len()).take(ROWS).enumerate() {
            let line = Rect::new(list.x + 1, list.y + 1 + row as i32 * 13, list.w - 2, 13);
            let marked = self.selected == Some(i);
            if marked {
                c.fill(line, NAVY)
            }
            let ink = if marked { WHITE } else { BLACK };
            c.text(line.x + 3, line.y, &book.entries[i].name, LABEL, ink);
            if marked && self.focus == 0 {
                c.focus_rect(line)
            }
        }
        c.pop_clip();
        for (i, text) in ["&Name:", "&Dial:"].iter().enumerate() {
            let b = at(target(i + 1));
            label(c, r.x + 16, b.y + 4, text);
            self.fields[i].draw(c, b, self.focus == i + 1, self.now);
        }
        for (i, (text, _)) in BUTTONS.iter().enumerate() {
            let id = i + OK;
            let enabled = id != REMOVE || self.selected.is_some_and(|i| i > 0);
            button(c, at(target(id)), text, id == OK, enabled, self.focus == id);
        }
        let hint = if !self.error.is_empty() {
            self.error.as_str()
        } else {
            match Address::parse(self.fields[1].text()) {
                Ok(a) if a.tls => "This call will be encrypted with TLS.",
                Ok(_) => "Local network. This call is not encrypted.",
                Err(_) => "Type a host name and port, such as localhost:2323.",
            }
        };
        c.push_clip(at(Rect::new(12, 204, SIZE.0 - 24, 18)));
        c.text(r.x + 16, r.y + 206, hint, Font::Normal, BLACK);
        c.pop_clip();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn book_round_trip_and_damage() {
        let path = std::env::temp_dir().join(format!("pos-phone-{}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut book = Book::with_settings(path.clone());
        assert_eq!(book.entry().dial, PDL_NET);
        book.entries.push(Entry {
            name: "Attic".into(),
            dial: "attic.local:23".into(),
        });
        book.current = 1;
        book.boxes = false;
        book.save().unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(PDL_NAME), "the built in entry is not pinned");
        let again = Book::with_settings(path.clone());
        assert_eq!(again.entries, book.entries);
        assert_eq!((again.current, again.boxes), (1, false));
        std::fs::write(&path, "junk").unwrap();
        let mut bad = Book::with_settings(path.clone());
        assert_eq!(bad.entries.len(), 1);
        bad.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "junk");
        std::fs::remove_file(path).unwrap();
        for text in [
            "Entry=x\tnot a host",
            "Entry=\tlocalhost",
            "Current=9",
            "Run=calc",
        ] {
            assert!(parse(&format!("{HEADER}\n[Phone]\n{text}\n")).is_none());
        }
    }
}
