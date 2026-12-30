//! Native port of the Win 3.1 Notepad commands and multiline edit control.
//! Source references below are relative to WIN31/APPS/NOTEPAD unless marked
//! otherwise. The desktop dispatches CheckSave and native Open/Save dialogs.
//! UTF-8, UTF-16, grapheme editing and multi-step undo are host extensions.

mod document;
mod layout;
mod print;
pub(crate) mod scroll;
pub use scroll::scrollbar;

pub(crate) mod dialogs;
mod find;
#[cfg(test)]
mod tests;

use crate::{
    api::*,
    gdi::*,
    kernel::{read_file, write_file},
};
use document::{Change, Editor, Encoding, Selection, line_ending, normalize};
use find::Find;
use layout::{BAR, COL, Layout, ROW, View, advance};
use scroll::{Bar, Part};
use std::cell::{Cell, Ref, RefCell};
use std::path::{Path, PathBuf};
use time::OffsetDateTime;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Copy, Clone)]
enum Drag {
    Select {
        x: i32,
        y: i32,
        next: u64,
    },
    Scroll {
        vertical: bool,
        part: Part,
        x: i32,
        y: i32,
        next: u64,
    },
}

pub struct Notepad {
    ed: Editor,
    file: Option<PathBuf>,
    encoding: Encoding,
    eol: &'static str,
    wrap: bool,
    layout: RefCell<Option<Layout>>,
    text_area: Cell<Rect>,
    left: usize,
    top: usize,
    goal: Option<usize>,
    // At a soft break, the caret can sit on the preceding line's right edge.
    upstream: bool,
    drag: Option<Drag>,
    now: u64,
    blink: u64,
    skip_space: bool,
    find: Find,
    setup: dialogs::Setup,
}

impl Default for Notepad {
    fn default() -> Self {
        Self {
            ed: Editor::default(),
            file: None,
            encoding: Encoding::Utf8,
            eol: "\r\n",
            wrap: false,
            layout: RefCell::default(),
            text_area: Cell::default(),
            left: 0,
            top: 0,
            goal: None,
            upstream: false,
            drag: None,
            now: 0,
            blink: 0,
            skip_space: false,
            find: Find::default(),
            setup: Default::default(),
        }
    }
}

// NPDATE.C::GetDateTime and InsertDateTime, USA WIN.INI defaults. The
// original uses DOS 2Ch/2Ah. Here we read the Mac's local clock instead.
fn date_time(t: OffsetDateTime) -> String {
    let (time, date) = date_time_parts(t);
    format!("{time}  {date}")
}

// NPDATE.C::GetDateTimeWrapper supplies these parts separately for printing.
fn date_time_parts(t: OffsetDateTime) -> (String, String) {
    let hour = match t.hour() % 12 {
        0 => 12,
        h => h,
    };
    let suffix = if t.hour() < 12 { "AM" } else { "PM" };
    (
        format!("{hour}:{:02}{suffix}", t.minute()),
        format!(
            "{}/{}/{:02}",
            u8::from(t.month()),
            t.day(),
            t.year().rem_euclid(100)
        ),
    )
}
fn local_now() -> OffsetDateTime {
    crate::platform::now()
}

impl Notepad {
    fn layout(&self, v: View) -> Ref<'_, Layout> {
        let limit = self.wrap.then_some(v.cols);
        let stale = self
            .layout
            .borrow()
            .as_ref()
            .is_none_or(|l| l.revision != self.ed.revision || l.limit != limit);
        if stale {
            self.layout.replace(Some(Layout::build(&self.ed, limit)));
        }
        Ref::map(self.layout.borrow(), |slot| slot.as_ref().unwrap())
    }

    fn insert_date(&mut self, log: bool, now: OffsetDateTime) {
        let stamp = date_time(now);
        let content = if log {
            format!("{}{stamp}{}", self.eol, self.eol)
        } else {
            stamp
        };
        self.ed.replace(&content, Change::Separate, self.now);
    }

    // NPFILE.C::LoadFile. Decode into a replacement buffer before resetting
    // the current document, so errors leave unsaved edits intact.
    fn install(&mut self, path: &Path, bytes: &[u8], now: OffsetDateTime) -> Result<(), String> {
        let (text, encoding) = Encoding::decode(bytes)?;
        let log = text.starts_with(".LOG");
        let eol = line_ending(&text);
        self.new_document();
        self.file = Some(path.to_owned());
        self.ed = Editor::from_text(text);
        self.encoding = encoding;
        self.eol = eol;
        if log {
            self.ed.sel = Selection::at(self.ed.text.len());
            self.insert_date(true, now);
            // No view size until the first draw. The layout clamps this to
            // the last page, making the just-inserted stamp visible.
            self.top = usize::MAX;
        }
        Ok(())
    }

    fn offset(&self, l: &Layout, v: View) -> (usize, usize) {
        let top = if self.top == usize::MAX {
            l.lines.len().saturating_sub(v.rows)
        } else {
            self.top.min(l.lines.len().saturating_sub(1))
        };
        (if self.wrap { 0 } else { self.left.min(l.width) }, top)
    }
    fn reveal(&mut self, v: View) {
        let (col, row, left, top) = {
            let l = self.layout(v);
            let (col, row) = l.locate(&self.ed.text, self.ed.sel.cursor, self.upstream);
            let (left, top) = self.offset(&l, v);
            (col, row, left, top)
        };
        self.top = top.clamp(row.saturating_sub(v.rows - 1), row);
        self.left = if self.wrap {
            0
        } else {
            left.clamp(col.saturating_sub(v.cols - 1), col)
        };
        self.blink = self.now;
    }
    fn changed(&mut self, v: View) {
        self.goal = None;
        self.upstream = false;
        self.reveal(v);
    }

    // CORE/USER/EDITML.C::MLScrollHandler permits the final line at the
    // very top and uses fixed-size thumbs with a 0..100 logical range.
    fn bar(&self, v: View, vertical: bool) -> Option<Bar> {
        let l = self.layout(v);
        let (left, top) = self.offset(&l, v);
        let (rect, position, max) = if vertical {
            (v.vertical, top, l.lines.len() - 1)
        } else {
            (v.horizontal?, left, l.width)
        };
        Some(Bar {
            rect,
            vertical,
            position,
            max,
        })
    }
    fn scroll_by(&mut self, v: View, dx: i32, dy: i32) {
        let (left, top) = {
            let l = self.layout(v);
            let (left, top) = self.offset(&l, v);
            (
                left.saturating_add_signed(dx as isize).min(l.width),
                top.saturating_add_signed(dy as isize)
                    .min(l.lines.len() - 1),
            )
        };
        self.left = if self.wrap { 0 } else { left };
        self.top = top;
    }
    fn press(&mut self, v: View, vertical: bool, part: Part) {
        let page = (if vertical { v.rows } else { v.cols })
            .saturating_sub(1)
            .max(1) as i32;
        let amount = match part {
            Part::Previous => -1,
            Part::Next => 1,
            Part::PageBack => -page,
            Part::PageForward => page,
            Part::Thumb(_) => return,
        };
        if vertical {
            self.scroll_by(v, 0, amount)
        } else {
            self.scroll_by(v, amount, 0)
        }
    }

    fn paint(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        let v = View::new(r, self.wrap);
        self.text_area.set(v.edit.offset(-r.x, -r.y));
        let show_selection = active || self.find.focused() || self.setup.visible();
        let l = self.layout(v);
        let (left, top) = self.offset(&l, v);
        let sel = self.ed.sel.range();
        c.fill(r, WHITE);
        c.push_clip(v.edit);
        for (row, line) in l.lines.iter().enumerate().skip(top).take(v.rows) {
            let y = v.edit.y + (row - top) as i32 * ROW;
            let mut col = 0;
            let text = &self.ed.text[line.start..line.end];
            // Only traverse the visible suffix for long ASCII lines.
            let skip =
                if left != 0 && text.len() == line.width && text.is_ascii() && !text.contains('\t')
                {
                    left.min(text.len())
                } else {
                    0
                };
            col += skip;
            for (offset, g) in text[skip..].grapheme_indices(true) {
                if col > left + v.cols {
                    break;
                }
                let next = advance(col, g);
                if next > left {
                    let selected = show_selection && sel.contains(&(line.start + skip + offset));
                    let x = v.edit.x + (col as i32 - left as i32) * COL;
                    if selected {
                        c.fill(Rect::new(x, y, (next - col) as i32 * COL, ROW), NAVY);
                    }
                    if g != "\t" {
                        c.text(x, y, g, Font::Fixed, if selected { WHITE } else { BLACK });
                    }
                }
                col = next;
            }
            // EDITML.C::MLDrawText restores the background color
            // before clearing to the right. CR/LF has no display cell.
        }
        // EDITML.C::MLSetCaretPosition uses a two-pixel-wide caret.
        if active
            && !self.inactive_title()
            && crate::control::caret_visible(now.saturating_sub(self.blink))
        {
            let (col, row) = l.locate(&self.ed.text, self.ed.sel.cursor, self.upstream);
            if (top..top + v.rows).contains(&row) && (left..=left + v.cols).contains(&col) {
                let x = (v.edit.x + (col - left) as i32 * COL).min(v.edit.right() - 2);
                c.invert(Rect::new(x, v.edit.y + (row - top) as i32 * ROW, 2, ROW));
            }
        }
        c.pop_clip();
        if v.horizontal.is_some() {
            c.fill(Rect::new(r.right() - BAR, r.bottom() - BAR, BAR, BAR), GRAY);
        }
        for vertical in [true, false] {
            if let Some(bar) = self.bar(v, vertical) {
                let pressed = match self.drag {
                    Some(Drag::Scroll {
                        vertical: b,
                        part,
                        x,
                        y,
                        ..
                    }) if b == vertical
                        && bar.rect.offset(-r.x, -r.y).contains(x, y)
                        && bar.hit(bar.along(x + r.x, y + r.y)) == part =>
                    {
                        Some(part)
                    }
                    _ => None,
                };
                bar.draw(c, pressed);
            }
        }
    }

    fn point(&self, v: View, x: i32, y: i32) -> (usize, bool) {
        let l = self.layout(v);
        let (left, top) = self.offset(&l, v);
        let col = ((x - v.edit.x + COL / 2) / COL).clamp(0, v.cols as i32) as usize;
        let row = ((y - v.edit.y) / ROW).clamp(0, v.rows as i32 - 1) as usize;
        l.at(&self.ed.text, left + col, top + row)
    }

    fn mouse_down(&mut self, v: View, x: i32, y: i32, m: Mods, clicks: u8) {
        self.drag = None;
        for vertical in [true, false] {
            if let Some(bar) = self.bar(v, vertical)
                && bar.rect.contains(x, y)
            {
                let part = bar.hit(bar.along(x, y));
                self.press(v, vertical, part);
                self.drag = Some(Drag::Scroll {
                    vertical,
                    part,
                    x,
                    y,
                    next: self.now + 350,
                });
                return;
            }
        }
        if x >= v.vertical.x || v.horizontal.is_some_and(|bar| y >= bar.y) {
            return;
        }
        self.goal = None;
        let (p, upstream) = self.point(v, x, y);
        self.upstream = upstream;
        if clicks >= 3 {
            let l = self.layout(v);
            let (_, row) = l.locate(&self.ed.text, p, upstream);
            let line = l.lines[row];
            let next = l.lines.get(row + 1).map_or(self.ed.text.len(), |r| r.start);
            drop(l);
            self.ed.sel = Selection {
                anchor: line.start,
                cursor: next,
            };
        } else if clicks == 2 {
            let text = &self.ed.text;
            if let Some((i, word)) = text
                .split_word_bound_indices()
                .find(|(i, g)| *i + g.len() > p || *i + g.len() == text.len())
            {
                self.ed.sel = Selection {
                    anchor: i,
                    cursor: i + word.len(),
                };
            }
        } else {
            self.ed.move_to(p, m.shift);
            self.drag = Some(Drag::Select {
                x,
                y,
                next: self.now + 60,
            });
        }
        self.blink = self.now;
    }

    fn drag_to(&mut self, v: View, x: i32, y: i32, timer: bool) {
        match self.drag {
            Some(Drag::Select { next, .. }) => {
                let mut next = next;
                if timer && self.now >= next {
                    let dx = if x < v.edit.x {
                        -1
                    } else if x >= v.edit.right() {
                        1
                    } else {
                        0
                    };
                    let dy = if y < v.edit.y {
                        -1
                    } else if y >= v.edit.bottom() {
                        1
                    } else {
                        0
                    };
                    self.scroll_by(v, dx, dy);
                    next = self.now + 60;
                }
                let (p, upstream) = self.point(v, x, y);
                self.upstream = upstream;
                self.ed.move_to(p, true);
                self.drag = Some(Drag::Select { x, y, next });
            }
            Some(Drag::Scroll {
                vertical,
                part,
                mut next,
                ..
            }) => {
                let Some(bar) = self.bar(v, vertical) else {
                    return;
                };
                let along = bar.along(x, y);
                if let Part::Thumb(offset) = part {
                    let position = bar.drag(along, offset);
                    if vertical {
                        self.top = position
                    } else {
                        self.left = position
                    }
                } else if timer
                    && self.now >= next
                    && bar.rect.contains(x, y)
                    && bar.hit(along) == part
                {
                    self.press(v, vertical, part);
                    next = self.now + 65;
                }
                self.drag = Some(Drag::Scroll {
                    vertical,
                    part,
                    x,
                    y,
                    next,
                });
            }
            None => {}
        }
    }

    fn navigate(&mut self, key: Key, m: Mods, v: View) {
        let text = &self.ed.text;
        let l = self.layout(v);
        let (col, row) = l.locate(text, self.ed.sel.cursor, self.upstream);
        let selection = self.ed.sel.range();
        let mut goal = None;
        let (pos, upstream) = match key {
            Key::Home | Key::End if m.shortcut() => {
                (if key == Key::Home { 0 } else { text.len() }, false)
            }
            Key::Up | Key::Down if m.cmd => (if key == Key::Up { 0 } else { text.len() }, false),
            Key::Home | Key::Left if key == Key::Home || m.cmd => (l.lines[row].start, false),
            Key::End | Key::Right if key == Key::End || m.cmd => (l.lines[row].end, true),
            Key::Left | Key::Right => {
                let back = key == Key::Left;
                if !m.shift && self.ed.sel.any() && !m.ctrl && !m.alt {
                    (if back { selection.start } else { selection.end }, false)
                } else {
                    (self.ed.step(back, m.ctrl || m.alt), false)
                }
            }
            Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                let desired = self.goal.unwrap_or(col);
                goal = Some(desired);
                let steps = if matches!(key, Key::PageUp | Key::PageDown) {
                    v.rows.saturating_sub(1).max(1)
                } else {
                    1
                };
                let row = if matches!(key, Key::Up | Key::PageUp) {
                    row.saturating_sub(steps)
                } else {
                    (row + steps).min(l.lines.len() - 1)
                };
                l.at(text, desired, row)
            }
            _ => return,
        };
        drop(l);
        self.goal = goal;
        self.upstream = upstream;
        self.ed.move_to(pos, m.shift);
        self.reveal(v);
    }

    // NOTEPAD.C::NPCommand, with native file and clipboard requests returned
    // to the desktop. Find Next with an empty search falls through to Find.
    fn command(&mut self, cmd: &str, v: View) -> Action {
        match cmd {
            "new" => return Action::New,
            "open" => return Action::Open,
            // NPFILE.C::IsNotepadEmpty. Warn on a blank Save As. We never
            // delete an existing file as a side effect of editing.
            "save" | "save_as"
                if self.ed.text.is_empty() && (cmd == "save_as" || self.file.is_none()) =>
            {
                return Action::Message(
                    "Notepad".into(),
                    concat!(
                        "You have not entered any text to be saved.\n",
                        "Type some text, and then try again."
                    )
                    .into(),
                );
            }
            "save" => return Action::Save,
            "save_as" => return Action::SaveAs,
            "exit" => return Action::Close,
            "about" => return Action::About,
            "page_setup" | "print_setup" => {
                self.setup.show(cmd == "page_setup");
                return Action::None;
            }
            "search_help" => {
                return Action::Message(
                    "Search for Help".into(),
                    concat!(
                        "File: New, Open, Save, Save As. Edit: Undo, Cut, Copy, ",
                        "Paste, Time/Date, Word Wrap. Search: Find, Find Next."
                    )
                    .into(),
                );
            }
            "use_help" => return Action::Message(
                "How to Use Help".into(),
                "Press F1 to open Notepad Help. Press Enter or Escape to return to the document."
                    .into(),
            ),
            "help" => {
                return Action::Message(
                    "Notepad Help".into(),
                    concat!(
                        "Type or open a text file. Press F3 to search or F5 to insert ",
                        "the time and date. Use Edit > Word Wrap to fit lines in the window."
                    )
                    .into(),
                );
            }
            "undo" => self.ed.undo(),
            "redo" if self.ed.can_redo() => self.ed.redo(),
            "select_all" => self.ed.select_all(),
            "copy" | "cut" => {
                if !self.ed.sel.any() {
                    return Action::None;
                }
                let copy = self.ed.selected().replace("\r\n", "\n").replace('\r', "\n");
                if cmd == "cut" {
                    self.ed.replace("", Change::Separate, self.now);
                    self.changed(v);
                }
                return Action::Copy(copy);
            }
            "paste" => return Action::Paste,
            "delete" if self.ed.sel.any() => self.ed.replace("", Change::Separate, self.now),
            "date" => self.insert_date(false, local_now()),
            "wrap" => {
                self.wrap = !self.wrap;
                self.left = 0;
                self.top = 0;
                // NPMISC.C::NpReCreate removes the horizontal scrollbar.
                // Keep the existing logical text and its saved revision.
                self.ed.sel = Selection::default();
                self.goal = None;
                self.upstream = false;
                return Action::None;
            }
            "find" | "next" | "previous" => {
                if cmd == "find" || self.find.query().is_empty() {
                    self.find.show();
                    return Action::None;
                }
                if let Some(sel) = self.find.search(&self.ed, cmd == "previous") {
                    self.ed.sel = sel;
                } else {
                    return Action::Message(
                        "Notepad".into(),
                        format!("Cannot find \"{}\"", self.find.query()),
                    );
                }
            }
            _ => return Action::None,
        }
        self.changed(v);
        Action::None
    }

    fn key(&mut self, key: Key, m: Mods, v: View) -> Action {
        let command = match key {
            Key::Char('n') if m.shortcut() => "new",
            Key::Char('o') if m.shortcut() => "open",
            Key::Char('s') if m.shortcut() && m.shift => "save_as",
            Key::Char('s') if m.shortcut() => "save",
            Key::Char('a') if m.shortcut() => "select_all",
            Key::Char('z') if m.shortcut() && m.shift => "redo",
            Key::Char('y') if m.shortcut() => "redo",
            Key::Char('z') if m.shortcut() => "undo",
            Key::Backspace if m.alt => "undo",
            Key::Char('x') if m.shortcut() => "cut",
            Key::Delete if m.shift && self.ed.sel.any() => "cut",
            Key::Char('c') | Key::Insert if m.shortcut() => "copy",
            Key::Char('v') if m.shortcut() => "paste",
            Key::Insert if m.shift => "paste",
            Key::Char('f') if m.shortcut() => "find",
            Key::F(1) => "help",
            Key::F(3) | Key::Char('g') if key == Key::F(3) || m.shortcut() => {
                if m.shift {
                    "previous"
                } else {
                    "next"
                }
            }
            Key::F(5) => "date",
            _ => "",
        };
        if !command.is_empty() {
            return self.command(command, v);
        }
        match key {
            Key::Enter => self.ed.replace(self.eol, Change::Separate, self.now),
            Key::Tab => self.ed.replace("\t", Change::Separate, self.now),
            Key::Delete if m.ctrl => {
                let l = self.layout(v);
                let (_, row) = l.locate(&self.ed.text, self.ed.sel.cursor, self.upstream);
                let end = l.lines[row].end;
                drop(l);
                self.ed.clear_to_end(end, self.now);
            }
            Key::Backspace | Key::Delete => {
                // Shift+Del with no selection performs a backspace.
                self.ed
                    .delete(key == Key::Backspace || m.shift, m.shortcut(), self.now)
            }
            _ => {
                self.navigate(key, m, v);
                return Action::None;
            }
        }
        self.changed(v);
        Action::None
    }

    // NOTEPAD.C::SetTitle / PFileInPath. Uppercase only the displayed
    // basename. A case-sensitive APFS path must remain intact.
    fn display_name(&self) -> String {
        self.file
            .as_deref()
            .and_then(Path::file_name)
            .map(|s| s.to_string_lossy().to_uppercase())
            .unwrap_or_else(|| "(Untitled)".to_owned())
    }
}

impl App for Notepad {
    fn print_job(&self) -> Result<crate::printing::PrintJob, String> {
        self.np_print(local_now())
    }

    fn title(&self) -> String {
        format!("Notepad - {}", self.display_name())
    }

    // NOTEPAD.RC::ID_MENUBAR and NOTEPAD.C::NpResetMenu. Paste is always
    // offered because we read the Mac pasteboard only upon a paste request.
    fn menus(&self) -> Vec<Menu> {
        let selected = self.ed.sel.any();
        vec![
            (
                "&File",
                vec![
                    Item::new("&New", "new"),
                    Item::new("&Open...", "open"),
                    Item::new("&Save", "save"),
                    Item::new("Save &As...", "save_as"),
                    Item::new("&Print", "print").enabled(false),
                    Item::new("Page Se&tup...", "page_setup"),
                    Item::new("P&rint Setup...", "print_setup"),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Edit",
                vec![
                    Item::new("&Undo\tCtrl+Z", "undo").enabled(self.ed.can_undo()),
                    Item::sep(),
                    Item::new("Cu&t\tCtrl+X", "cut").enabled(selected),
                    Item::new("&Copy\tCtrl+C", "copy").enabled(selected),
                    Item::new("&Paste\tCtrl+V", "paste"),
                    Item::new("De&lete\tDel", "delete").enabled(selected),
                    Item::sep(),
                    Item::new("Select &All", "select_all"),
                    Item::new("Time/&Date\tF5", "date"),
                    Item::sep(),
                    Item::new("&Word Wrap", "wrap").checked(self.wrap),
                ],
            ),
            (
                "&Search",
                vec![
                    Item::new("&Find...", "find"),
                    Item::new("Find &Next\tF3", "next"),
                ],
            ),
            (
                "&Help",
                vec![
                    Item::new("&Contents", "help"),
                    Item::new("&Search for Help on...", "search_help"),
                    Item::new("&How to Use Help", "use_help"),
                    Item::sep(),
                    Item::new("&About Notepad...", "about"),
                ],
            ),
        ]
    }
    fn inactive_title(&self) -> bool {
        self.find.focused() || self.setup.visible()
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        self.paint(c, r, active, now);
    }
    fn overlay_hit(&self, x: i32, y: i32) -> bool {
        self.setup.visible() || self.find.cursor(x, y).is_some()
    }
    fn overlay(&self, c: &mut Canvas, r: Rect, now: u64) {
        self.find.draw(c, r, now, true);
        self.setup.draw(c, r, now);
    }
    fn cursor(&self, x: i32, y: i32) -> Cursor {
        if self.setup.visible() {
            return self.setup.cursor(x, y);
        }
        self.find.cursor(x, y).unwrap_or_else(|| {
            if self.text_area.get().contains(x, y) {
                Cursor::Text
            } else {
                Cursor::Arrow
            }
        })
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        let r = Rect::new(0, 0, w, h);
        let v = View::new(r, self.wrap);
        if let Event::Tick(now) = e {
            self.now = now;
            if let Some(Drag::Select { x, y, .. } | Drag::Scroll { x, y, .. }) = self.drag {
                self.drag_to(v, x, y, true);
            }
            return Action::None;
        }
        // The host emits both a Key and a Text event for a space. After
        // pressing a dialog button, the Text must not reach the document.
        if std::mem::take(&mut self.skip_space) && matches!(&e, Event::Text(s) if s==" ") {
            return Action::None;
        }
        if self.setup.visible() {
            let action = self.setup.event(&e, r, self.now);
            self.skip_space = matches!(e, Event::Key(Key::Space, _)) && !self.setup.visible();
            return action;
        }
        if let Some(result) = self.find.event(&e, r, self.now) {
            self.skip_space = matches!(e, Event::Key(Key::Space, _)) && !self.find.focused();
            return match result {
                find::Result::Action(action) => action,
                find::Result::Search(reverse) => {
                    self.command(if reverse { "previous" } else { "next" }, v)
                }
            };
        }
        match e {
            Event::Command(cmd) => return self.command(cmd, v),
            Event::Key(key, m) => return self.key(key, m, v),
            Event::Text(s) => {
                // Keyboard Enter and Tab arrive as Key events. Text also
                // carries dead-key and input-method commits.
                let s = s.chars().filter(|ch| !ch.is_control()).collect::<String>();
                if !s.is_empty() {
                    self.ed.replace(&s, Change::Type, self.now);
                    self.changed(v);
                }
            }
            Event::Paste(s) => {
                let s = normalize(&s, self.eol);
                if !s.is_empty() {
                    self.ed.replace(&s, Change::Separate, self.now);
                    self.changed(v);
                }
            }
            Event::Scroll(_, _, dx, dy, m) => {
                let (dx, dy) = if m.shift && dx == 0 {
                    (dy, 0)
                } else {
                    (dx, dy)
                };
                self.scroll_by(v, dx.saturating_neg(), dy.saturating_neg());
            }
            Event::Down(x, y, Mouse::Left, m, n) => self.mouse_down(v, x, y, m, n),
            Event::Move(x, y, _) if self.drag.is_some() => self.drag_to(v, x, y, false),
            Event::Up(x, y, Mouse::Left, _) => {
                self.drag_to(v, x, y, false);
                self.drag = None;
            }
            Event::Blur => self.drag = None,
            _ => {}
        }
        Action::None
    }

    fn dirty(&self) -> bool {
        // NOTEPAD.C::CheckSave skips an empty, untitled document.
        self.ed.dirty() && (self.file.is_some() || !self.ed.text.is_empty())
    }
    fn path(&self) -> Option<&Path> {
        self.file.as_deref()
    }
    fn extensions(&self) -> Vec<&'static str> {
        vec![
            "txt", "log", "md", "csv", "tsv", "ini", "cfg", "json", "xml", "rs", "c", "h", "asm",
            "bat", "toml", "html",
        ]
    }
    fn save_extensions(&self) -> Vec<&'static str> {
        vec!["txt"]
    }
    fn filename(&self) -> String {
        self.file
            .as_deref()
            .and_then(Path::file_name)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled.txt".to_owned())
    }
    fn load(&mut self, path: &Path) -> std::result::Result<(), String> {
        // The byte cap replaces Win16's segment limit and bounds memory
        // used by the visual-row index for pathological input.
        let data = read_file(path, 8 * 1024 * 1024)?;
        self.install(path, &data, local_now())
    }
    fn save(&mut self, path: &Path) -> std::result::Result<(), String> {
        // NPFILE.C::SaveFile. The backing text never contains soft breaks.
        // Empty files are safely truncated, never removed as in Win16.
        let (data, encoding) = self.encoding.encode(&self.ed.text);
        write_file(path, &data)?;
        self.encoding = encoding;
        self.file = Some(path.to_owned());
        self.ed.saved = self.ed.revision;
        Ok(())
    }
    fn new_document(&mut self) {
        // NPFILE.C::New clears selection and search. Word wrap is per window.
        let setup = std::mem::take(&mut self.setup);
        *self = Self {
            wrap: self.wrap,
            now: self.now,
            blink: self.now,
            setup,
            ..Self::default()
        };
    }
}
