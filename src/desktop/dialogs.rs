//! USER/WINMSG.C SoftModalMessageBox and MB_DlgProc. The original template
//! allocator is replaced by a typed dialog carrying its pending operation.
use super::*;
use crate::sound::Cue;
use std::sync::LazyLock;
static JANUS: LazyLock<Vec<Color>> = LazyLock::new(|| {
    let head =
        image::load_from_memory(include_bytes!("../../assets/brand/Janus.png")).expect("Janus");
    let gray = head
        .resize_exact(90, 120, image::imageops::FilterType::Lanczos3)
        .into_luma8();
    gray.pixels()
        .map(|p| match p[0] {
            0..=40 => BLACK,
            41..=126 => DARK,
            127..=195 => GRAY,
            _ => WHITE,
        })
        .collect()
});
static BANG: crate::assets::Asset<crate::icons::Icon> =
    crate::assets::Asset::new(|p| crate::icons::decode(p.bytes("vga/BANG.ICO")));
static NOTE: crate::assets::Asset<crate::icons::Icon> =
    crate::assets::Asset::new(|p| crate::icons::decode(p.bytes("vga/NOTE.ICO")));
#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    Message,
    Save,
    EndSession,
    About,
    Install,
    Update,
}

pub(super) struct Dialog {
    title: String,
    lines: Vec<String>,
    buttons: &'static [&'static str],
    r: Rect,
    selected: usize,
    pressed: Option<usize>,
    style: Style,
    drag: Option<(i32, i32)>,
    bounds: (i32, i32),
    pending: Option<(Handle, Continuation)>,
    /// The package that Yes installs.
    package: Option<Box<crate::apps::Package>>,
}
impl Dialog {
    fn new(
        title: String,
        text: String,
        pending: Option<(Handle, Continuation)>,
        about: bool,
        (w, h): (i32, i32),
    ) -> Self {
        let buttons: &'static [&'static str] = if pending.is_some() {
            &["&Yes", "&No", "Cancel"]
        } else {
            &["OK"]
        };
        let font = Font::System;
        let cx_buttons = buttons.len() as i32 * (58 + 18) - 18;
        let cx_cap = (font.width(&title) + 36).max(cx_buttons);
        let icon = if about {
            108
        } else if pending.is_some() {
            50
        } else {
            0
        };
        let max_width = (w / 8 * 5 - 38 - icon).max(200);
        let mut lines = vec![];
        for para in text.lines() {
            let mut line = String::new();
            for s in para.split_inclusive(' ') {
                if !line.is_empty() && font.width(&line) + font.width(s) > max_width {
                    lines.push(std::mem::take(&mut line));
                }
                for ch in s.chars() {
                    if font.width(&line) + font.advance(ch) > max_width {
                        lines.push(std::mem::take(&mut line))
                    }
                    line.push(ch)
                }
            }
            lines.push(line);
            if lines.len() > 20 {
                break;
            }
        }
        let max_lines = ((h - 116) / 16) as usize;
        if lines.len() > max_lines {
            lines.truncate(max_lines - 1);
            lines.push("...".into())
        }
        let cx = lines.iter().map(|s| font.width(s)).max().unwrap_or(0);
        let width = (((cx_cap.max(cx) + 1) & !1) + 36 + icon + 8).clamp(185, w - 6);
        let height = 105
            + (lines.len() as i32 * 16).max(if about {
                120
            } else if pending.is_some() {
                32
            } else {
                0
            });
        let r = Rect::new(0, 0, width, height);
        let style = if about {
            Style::About
        } else if pending.is_some() {
            Style::Save
        } else {
            Style::Message
        };
        let mut dlg = Self {
            title,
            lines,
            buttons,
            r,
            selected: 0,
            pressed: None,
            style,
            pending,
            package: None,
            drag: None,
            bounds: (w, h),
        };
        dlg.recenter(w, h);
        dlg
    }
    // PROGMAN.DLG EXITDLG is a fixed 160 x 50 dialog in 7 x 13 units.
    pub(super) fn end_session((w, h): (i32, i32)) -> Self {
        let mut d = Self::new(
            if crate::control::brand_active() {
                "Exit PlausibleOS"
            } else {
                "Exit Windows"
            }
            .into(),
            if crate::control::brand_active() {
                "End your PlausibleOS session?"
            } else {
                "This will end your Windows session."
            }
            .into(),
            None,
            false,
            (w, h),
        );
        d.style = Style::EndSession;
        d.buttons = &["OK", "Cancel"];
        d.r = Rect::new(0, 0, 290, 110);
        d.recenter(w, h);
        d
    }
    pub(super) fn question(
        id: Handle,
        win: &Window,
        next: Continuation,
        bounds: (i32, i32),
    ) -> Self {
        // NOTEPAD.C CheckSave chooses the unqualified caption and the
        // current file name (or IDS_UNTITLED), then requests MB_YESNOCANCEL.
        let (title, text) = if win.kind == Kind::Notepad {
            let name = win
                .app
                .path()
                .map(|p| p.to_string_lossy())
                .unwrap_or_else(|| "(Untitled)".into());
            (
                "Notepad".into(),
                format!(
                    "The text in the {name} file has changed.\n\nDo you want to save the changes?"
                ),
            )
        } else {
            (
                win.app.title(),
                format!("Save changes to {}?", win.app.filename()),
            )
        };
        Self::new(title, text, Some((id, next)), false, bounds)
    }
    fn button(&self, i: usize) -> Rect {
        if self.style == Style::EndSession {
            return Rect::new(self.r.x + 58 + i as i32 * 105, self.r.y + 73, 70, 23);
        }
        // MB_AddPushButtons places controls at intervals of wMaxBtnSize +
        // bmFull.cx. DlgBegin rounds each coordinate to dialog units.
        let n = self.buttons.len() as i32;
        let x = (self.r.w - 10 - (n * 57 + (n - 1) * 18)) / 2 + i as i32 * 75;
        Rect::new(self.r.x + 5 + ((x + 1) & !1), self.r.bottom() - 43, 58, 28)
    }
    pub fn recenter(&mut self, w: i32, h: i32) {
        self.bounds = (w, h);
        self.drag = None;
        self.r.x = (w - self.r.w) / 2;
        self.r.y = (h - self.r.h) / 2;
        if matches!(self.style, Style::Save | Style::Message | Style::Install) {
            self.r.x -= 2;
            self.r.y += 1;
        }
    }
    pub(super) fn update_offer(text: String, bounds: (i32, i32)) -> Self {
        let mut d = Self::new("Software Update".into(), text, None, false, bounds);
        d.style = Style::Update;
        d.buttons = &["&Install", "Cancel"];
        d.r.w = d.r.w.max(240);
        d.recenter(bounds.0, bounds.1);
        d
    }
    pub(super) fn cue(&self) -> Cue {
        match self.style {
            Style::Message => Cue::Alert,
            Style::Save | Style::EndSession | Style::Install => Cue::Question,
            Style::About | Style::Update => Cue::Notice,
        }
    }
    pub(super) fn draw(&self, c: &mut Canvas) {
        let r = self.r;
        crate::notepad::dialogs::frame(c, r, &self.title, true);
        let mut left = r.x + 23;
        let mut top = r.y + 40;
        let font = match self.style {
            Style::EndSession => {
                c.blit(r.x + 14, r.y + 32, 32, 32, &*NOTE);
                left = r.x + 58;
                top = r.y + 40;
                Font::NormalBold
            }
            Style::About => {
                c.artwork(left, top, 90, 120, &JANUS);
                left += 108;
                top += ((120 - self.lines.len() as i32 * 16) / 2).max(0);
                Font::System
            }
            Style::Save => {
                let space = self.lines.len() as i32 * 16;
                c.blit(left, top + ((space - 32) / 2).max(0), 32, 32, &*BANG);
                left += 50;
                top += ((32 - space) / 2).max(0);
                Font::System
            }
            Style::Message | Style::Install | Style::Update => Font::System,
        };
        for line in &self.lines {
            c.text(left, top, line, font, BLACK);
            top += font.height()
        }
        for (i, &name) in self.buttons.iter().enumerate() {
            c.button_with(
                self.button(i),
                name,
                ButtonStyle {
                    pressed: self.pressed == Some(i),
                    focused: self.selected == i,
                    default: self.selected == i,
                    font,
                    ..Default::default()
                },
            );
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        (0..self.buttons.len()).find(|&i| self.button(i).contains(x, y))
    }
    fn input(&mut self, e: &Input) -> Option<usize> {
        let n = self.buttons.len();
        match *e {
            Input::Key(Key::Enter | Key::Space, _) => return Some(self.selected),
            Input::Key(Key::Escape, _) => return Some(n - 1),
            Input::Key(Key::Tab | Key::Left | Key::Right, m) => {
                let back = m.shift || matches!(e, Input::Key(Key::Left, _));
                self.selected = (self.selected + if back { n - 1 } else { 1 }) % n;
            }
            Input::Key(Key::Char(k), _) => {
                return self.buttons.iter().position(|s| {
                    s.trim_start_matches('&')
                        .to_ascii_lowercase()
                        .starts_with(k.to_ascii_lowercase())
                });
            }
            Input::Down(x, y, Mouse::Left, _)
                if Rect::new(self.r.x + 25, self.r.y + 5, self.r.w - 31, 18).contains(x, y) =>
            {
                self.drag = Some((x - self.r.x, y - self.r.y));
            }
            Input::Move(x, y, _) => {
                if let Some((dx, dy)) = self.drag {
                    self.r.x = (x - dx).clamp(0, self.bounds.0 - self.r.w);
                    self.r.y = (y - dy).clamp(0, self.bounds.1 - self.r.h)
                }
            }
            Input::Blur => {
                self.drag = None;
                self.pressed = None
            }
            Input::Up(_, _, Mouse::Left, _) if self.drag.is_some() => self.drag = None,
            Input::Key(Key::F(4), m) if m.alt => return Some(n - 1),
            Input::Down(x, y, Mouse::Left, _) => {
                self.pressed = self.hit(x, y);
                if let Some(i) = self.pressed {
                    self.selected = i
                }
            }
            Input::Up(x, y, Mouse::Left, _) => {
                return self.pressed.take().filter(|&i| Some(i) == self.hit(x, y));
            }
            _ => {}
        }
        None
    }
}
impl Desktop {
    pub(super) fn message(&mut self, title: String, text: String) {
        self.clear_menu();
        self.capture = None;
        let text = crate::platform::words::adapt(text);
        self.dialog = Some(Dialog::new(title, text, None, false, self.bounds()));
    }
    pub(super) fn ask_install(&mut self, question: String, package: crate::apps::Package) {
        self.message("Install".into(), question);
        if let Some(d) = &mut self.dialog {
            d.style = Style::Install;
            d.buttons = &["&Yes", "&No"];
            // A stray Enter installs nothing.
            d.selected = 1;
            d.package = Some(Box::new(package));
        }
    }
    pub(super) fn about(&mut self, app: String) {
        self.clear_menu();
        self.capture = None;
        self.dialog = Some(Dialog::new(
            "About PlausibleOS".into(),
            format!(
                "PlausibleOS {}\n{}\n\n{}\n\nPlausible Deniability Labs\nSecurity thru obscurity",
                env!("CARGO_PKG_VERSION"),
                app,
                crate::platform::words::ABOUT
            ),
            None,
            true,
            self.bounds(),
        ));
    }
    pub(super) fn modal(&mut self, e: &Input) {
        if let Some(answer) = self.dialog.as_mut().and_then(|d| d.input(e)) {
            let dialog = self.dialog.take().unwrap();
            if dialog.style == Style::Update {
                self.answer_update(answer == 0)
            } else if dialog.style == Style::EndSession && answer == 0 {
                self.quit()
            } else if let Some(package) = dialog.package {
                if answer == 0 {
                    self.install_answered(&package)
                }
            } else if let Some((id, next)) = dialog.pending {
                match answer {
                    0 => self.save(id, false, next),
                    1 => self.resume(id, next),
                    _ => {}
                }
            }
        }
    }
}
