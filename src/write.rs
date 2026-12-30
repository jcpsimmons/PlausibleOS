//! Native port of Windows Write, under WIN31/APPS/WRITE. See the file-level
//! maps in model, wri, layout, edit, render, ruler, dialogs and commands.
//! Native adaptations: Rust-owned document and undo buffers replace the
//! scratch file and Win16 global heap. Mac open/save panels and clipboard
//! are mediated by the common USER layer. Unsupported binary streams are
//! refused before changing the active document.
use crate::{
    api::*,
    gdi::*,
    kernel::{read_file, write_file},
    notepad::scroll::Part,
};
use std::{
    collections::VecDeque,
    ops::Range,
    path::{Path, PathBuf},
};
mod commands;
mod dialogs;
mod edit;
mod layout;
pub(crate) use layout::check as check_strikes;
mod model;
mod picture;
mod print;
mod render;
mod ruler;
mod running;
mod search;
mod wri;
use dialogs::Dialog;
pub(crate) use dialogs::tt_symbol;
use layout::*;
use model::*;
use ruler::Mark;

#[derive(Default, Clone)]
struct State {
    doc: Doc,
    anchor: usize,
    cp: usize,
    end_of_line: bool,
    style: Chp,
    rev: u64,
}
#[derive(Clone, Copy)]
enum Drag {
    Select,
    Scroll(bool, Part),
    Ruler(Mark, i32),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Typing,
    Formatting,
    Editing,
}
pub struct Write {
    state: State,
    layout: Layout,
    undo: VecDeque<(State, Change)>,
    redo: Vec<(State, Change)>,
    typing: bool,
    seq: u64,
    saved: u64,
    path: Option<PathBuf>,
    title: String,
    original: Option<Vec<u8>>,
    x: i32,
    y: i32,
    goal: Option<i32>,
    drag: Option<Drag>,
    pointer: (i32, i32),
    repeat_at: u64,
    client: std::cell::Cell<Rect>,
    transform: Option<picture::Transform>,
    blink: u64,
    now: u64,
    ruler: bool,
    decimal: bool,
    dialog: Option<Dialog>,
    running: Option<running::Running>,
    find: String,
    replacement: String,
    case: bool,
    whole: bool,
    copied: Vec<Unit>,
    copied_fonts: Vec<Face>,
    copied_paras: Vec<Para>,
    see: bool,
}

impl Default for Write {
    fn default() -> Self {
        let state = State::default();
        let layout = Layout::new(&state.doc);
        Self {
            state,
            layout,
            undo: VecDeque::new(),
            redo: Vec::new(),
            typing: false,
            seq: 0,
            saved: 0,
            path: None,
            title: "(Untitled)".into(),
            original: None,
            x: 0,
            y: 0,
            goal: None,
            drag: None,
            pointer: (0, 0),
            repeat_at: 0,
            client: std::cell::Cell::new(Rect::new(0, 0, 600, 340)),
            transform: None,
            blink: 0,
            now: 0,
            ruler: false,
            decimal: false,
            dialog: None,
            running: None,
            find: String::new(),
            replacement: String::new(),
            case: false,
            whole: false,
            copied: Vec::new(),
            copied_fonts: Vec::new(),
            copied_paras: Vec::new(),
            see: false,
        }
    }
}
impl Write {
    /// Construct a help document with the same editor, formatting and
    /// navigation as a normal Write file and no attached source path.
    pub fn document(title: &str, body: &str) -> Self {
        let mut doc = Doc::default();
        // Only the bundled README uses heading markers. A file opened from
        // disk always keeps literal '#' characters intact.
        let mut added = Vec::new();
        for line in body.split_inclusive('\n') {
            let mut style = Chp::default();
            let (text, hps) = if let Some(s) = line.strip_prefix("# ") {
                (s, 24)
            } else if let Some(s) = line.strip_prefix("## ") {
                (s, 22)
            } else {
                (line, 20)
            };
            style.apply(CharLook::Font(0, hps));
            style.apply(CharLook::Bold(hps != 20));
            added.extend(Self::units(text, style));
        }
        doc.replace(0..0, added)
            .expect("bundled Write document fits");
        Self::from_doc(doc, title.to_owned())
    }
    fn from_doc(doc: Doc, title: String) -> Self {
        let layout = Layout::new(&doc);
        let style = doc.insertion_style(0);
        Self {
            state: State {
                doc,
                style,
                ..State::default()
            },
            layout,
            title,
            ..Self::default()
        }
    }
    fn selection(&self) -> Range<usize> {
        let (a, b) = (self.state.anchor, self.state.cp);
        a.min(b)..a.max(b)
    }
    // SELECT.C vfInsEnd: the CP after the last character of a
    // wrapped line is also the CP at the start of the following line.
    fn caret_index(&self) -> usize {
        let i = self.layout.index(self.state.cp);
        if i > 0
            && self.state.end_of_line
            && self.layout.lines[i].start == self.state.cp
            && !is_break(self.state.doc.units[self.state.cp - 1].ch)
        {
            i - 1
        } else {
            i
        }
    }
    fn pap(&self) -> &Pap {
        self.state.doc.pap(self.selection().start)
    }
    fn fail(&self, msg: impl Into<String>) -> Action {
        Action::Message("Write".into(), msg.into())
    }
}

impl App for Write {
    fn print_job(&self) -> Result<crate::printing::PrintJob, String> {
        self.print_doc()
    }
    fn title(&self) -> String {
        if let Some(r) = &self.running {
            if r.footer {
                "FOOTER".into()
            } else {
                "HEADER".into()
            }
        } else {
            format!("Write - {}", self.title)
        }
    }
    fn menus(&self) -> Vec<Menu> {
        self.menu_items()
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        self.client.set(Rect::new(0, 0, r.w, r.h));
        self.paint(c, r, active, now)
    }
    fn overlay_hit(&self, x: i32, y: i32) -> bool {
        self.running.as_ref().is_some_and(|r| r.hit(x, y))
    }
    fn overlay(&self, c: &mut Canvas, r: Rect, now: u64) {
        if let Some(running) = &self.running {
            running.draw(c, r, now)
        }
        if let Some(dlg) = &self.dialog {
            dlg.draw(c, r, now)
        }
    }
    fn inactive_title(&self) -> bool {
        self.dialog.is_some()
    }
    fn cursor(&self, x: i32, y: i32) -> Cursor {
        if let Some(t) = &self.transform {
            return if t.sizing {
                Cursor::SizeNWSE
            } else {
                Cursor::Move
            };
        }
        if self.dialog.as_ref().is_some_and(|d| d.hit_field(x, y)) {
            return Cursor::Text;
        }
        if self.dialog.is_some()
            || self.overlay_hit(x, y)
            || !self.view(self.client.get()).contains(x, y)
            || self
                .state
                .doc
                .units
                .get(self.layout.at(y + self.y - self.pad()).start)
                .is_some_and(|u| u.picture != 0)
        {
            Cursor::Arrow
        } else {
            Cursor::Text
        }
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        let r = Rect::new(0, 0, w, h);
        if let Event::Tick(ms) = e {
            self.now = ms;
            if self.drag.is_some() && ms >= self.repeat_at {
                self.repeat_mouse(r);
                self.update_view(r);
                self.repeat_at = ms.saturating_add(60)
            }
            return Action::None;
        }
        if let Event::Down(x, y, ..) | Event::Move(x, y, ..) = e {
            self.pointer = (x, y)
        }
        let action = if let Some(dlg) = self.dialog.take() {
            self.handle_dialog(dlg, e)
        } else if let Some(a) = self.picture_event(&e).or_else(|| self.running_event(&e)) {
            a
        } else {
            match e {
                Event::Command(cmd) => self.command(cmd),
                Event::Text(s) => self.insert(&s, true),
                Event::Paste(s) => self.insert(&s, false),
                Event::Key(key, mods) => self.key(key, mods, r),
                Event::Scroll(_, _, dx, dy, _) => {
                    self.y = self.y.saturating_sub(dy.saturating_mul(36));
                    self.x = self.x.saturating_sub(dx.saturating_mul(24));
                    Action::None
                }
                Event::Down(x, y, Mouse::Left, mods, n) => self.down(x, y, mods, n, r),
                Event::Move(x, y, _) => {
                    self.drag_to(x, y, r);
                    Action::None
                }
                Event::Up(x, y, Mouse::Left, _) => {
                    if let Some(Drag::Ruler(mark, _)) = self.drag.take() {
                        self.end_mark(mark, x, y)
                    }
                    Action::None
                }
                Event::Blur => {
                    self.drag = None;
                    self.typing = false;
                    Action::None
                }
                _ => Action::None,
            }
        };
        self.update_view(r);
        action
    }
    fn dirty(&self) -> bool {
        self.state.rev != self.saved
            || self
                .running
                .as_ref()
                .is_some_and(|r| r.changed() || r.main.dirty())
    }
    fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
    fn extensions(&self) -> Vec<&'static str> {
        vec!["wri", "txt"]
    }
    fn save_extensions(&self) -> Vec<&'static str> {
        vec!["wri", "txt"]
    }
    fn filename(&self) -> String {
        self.path
            .as_deref()
            .and_then(Path::file_name)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if self.title == "(Untitled)" {
                    "Untitled.wri".into()
                } else {
                    self.title.clone()
                }
            })
    }
    fn load(&mut self, path: &Path) -> Result<(), String> {
        let bytes = read_file(path, wri::FILE_MAX)?;
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let new = if is_txt(path) {
            if bytes.contains(&0) {
                return Err("This is not a plain text file.".into());
            }
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| "Open this text file in Notepad to convert it to UTF-8 first.")?;
            let mut doc = Doc::default();
            doc.replace(
                0..0,
                Self::units(text.trim_start_matches('\u{feff}'), Chp::default()),
            )?;
            // Do not silently replace the source .txt with a formatted file.
            let title = format!(
                "{}.wri",
                path.file_stem().unwrap_or_default().to_string_lossy()
            );
            Self::from_doc(doc, title)
        } else {
            let doc = wri::open(&bytes)?;
            let mut new = Self::from_doc(doc, name);
            new.path = Some(path.to_owned());
            new.original = Some(bytes);
            new
        };
        *self = new;
        Ok(())
    }
    fn save(&mut self, path: &Path) -> Result<(), String> {
        self.finish_running(false)?;
        let plain = is_txt(path);
        let bytes = if plain {
            // Preserve formatting by refusing a lossy Save As to plain text.
            // Ctrl+Shift+T exports a copy without changing the active document.
            if self
                .state
                .doc
                .units
                .iter()
                .any(|u| u.picture != 0 || u.style != Chp::default())
                || self.state.doc.paras.iter().any(|p| p.pap != Pap::default())
                || !self.state.doc.pages.is_empty()
                || self.state.doc.custom_page.is_some()
                || !self.state.doc.heads.is_empty()
            {
                return Err(
                    "Save as .wri to keep formatting. Ctrl+Shift+T exports a plain text copy."
                        .into(),
                );
            }
            self.plain_text()
        } else {
            if path
                .extension()
                .is_some_and(|e| !e.eq_ignore_ascii_case("wri"))
            {
                return Err("Use a .wri or .txt filename.".into());
            }
            match &self.original {
                Some(raw) if !self.dirty() => raw.clone(),
                _ => wri::save(&self.state.doc)?,
            }
        };
        write_file(path, &bytes)?;
        self.path = Some(path.to_owned());
        self.title = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        self.saved = self.state.rev;
        self.typing = false;
        self.original = (!plain).then_some(bytes);
        Ok(())
    }
    fn export(&self, op: &str, path: &Path) -> Result<(), String> {
        if op != "write_text" || !is_txt(path) {
            return Err("Use a .txt filename for the plain text copy.".into());
        }
        write_file(path, &self.plain_text())
    }
    fn new_document(&mut self) {
        *self = Self::default()
    }
}
fn is_txt(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"))
}

#[cfg(test)]
mod tests;
