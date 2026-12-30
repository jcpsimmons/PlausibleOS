//! WIN386R/PIFEDIT/PIF.C SwitchAdvance386 and PifAdvWndProc.
//! Dialog positions here are relative to the main client even when the
//! secondary window extends past that client. USER supplies mouse capture.
use super::format::NameWarning;
use super::*;
use crate::chrome::{Frame, Hit};
use std::cell::Cell;

static NOTE: crate::assets::Asset<crate::icons::Icon> =
    crate::assets::Asset::new(|p| crate::icons::decode(p.bytes("vga/NOTE.ICO")));

static WARN: crate::assets::Asset<crate::icons::Icon> =
    crate::assets::Asset::new(|p| crate::icons::decode(p.bytes("vga/BANG.ICO")));

#[derive(Default)]
pub(super) struct Popup {
    pub confirm: Option<bool>,
    pub save_warning: Option<(NameWarning, bool)>,
    rect: Cell<Rect>,
    moved: Option<(i32, i32)>,
    drag: Option<(i32, i32)>,
    pressed: Option<bool>,
}

fn frame(r: Rect) -> Frame {
    Frame {
        thick: false,
        show_min: false,
        show_max: false,
        menu: false,
        ..Frame::standard(r)
    }
}

impl Popup {
    pub fn advanced_frame(&self) -> Frame {
        let r = self.rect.get();
        frame(if r.is_empty() {
            Rect::new(8, 13, 483, 385)
        } else {
            r
        })
    }
    fn button(&self, ok: bool) -> Rect {
        let r = self.rect.get();
        Rect::new(r.x + if ok { 135 } else { 209 }, r.y + 126, 58, 28)
    }
    fn position(&self, c: &Canvas, client: Rect) -> Rect {
        let mut r = if self.confirm.is_some() {
            Rect::new(
                (c.w - 402) / 2 + 1 - client.x,
                (c.h - 169) / 2 + 1 - client.y,
                402,
                169,
            )
        } else {
            Rect::new(8, 13, 483, 385)
        };
        if let Some((x, y)) = self.moved {
            r.x = x;
            r.y = y
        }
        let mut absolute = r.offset(client.x, client.y);
        absolute.x = absolute.x.clamp(0, (c.w - r.w).max(0));
        // GetAdvDlgSize permits a few status-line pixels below the screen.
        absolute.y = absolute.y.clamp(0, (c.h - r.h + 8).max(0));
        self.rect.set(absolute.offset(-client.x, -client.y));
        absolute
    }
    fn drag_title(&mut self, e: &Event) -> bool {
        match *e {
            Event::Move(x, y, _) if self.drag.is_some() => {
                let (dx, dy) = self.drag.unwrap();
                self.moved = Some((x - dx, y - dy));
                true
            }
            Event::Up(..) | Event::Blur => self.drag.take().is_some(),
            _ => false,
        }
    }
    fn start_drag(&mut self, x: i32, y: i32) {
        let r = self.rect.get();
        self.drag = Some((x - r.x, y - r.y))
    }
}

impl Pif {
    pub(super) fn draw_popup(&self, c: &mut Canvas, client: Rect, now: u64) {
        if !self.inactive_title() {
            return;
        }
        let r = self.popup.position(c, client);
        if let Some(ok) = self.popup.confirm {
            c.fill(r, NAVY);
            c.frame(r, BLACK);
            c.fill(Rect::new(r.x + 5, r.y + 4, r.w - 10, r.h - 9), WHITE);
            let f = frame(Rect::new(r.x + 5, r.y + 4, r.w - 10, r.h - 9));
            c.push_clip(f.caption());
            f.draw(c, "PIF Editor", true, None);
            c.pop_clip();
            let (icon, lines) = match self.popup.save_warning {
                Some((NameWarning::Extension, _)) => (
                    &*WARN,
                    [
                        "Invalid extension in program name.",
                        "Check to ensure the extension is .EXE,",
                        ".COM, or .BAT. Choose OK to ignore this",
                        "error.",
                    ],
                ),
                Some((NameWarning::Filename, _)) => (
                    &*WARN,
                    [
                        "Invalid program filename.",
                        "Check to ensure the name includes no",
                        "more than 8 valid characters. Choose OK",
                        "to ignore this error.",
                    ],
                ),
                None => (
                    &*NOTE,
                    [
                        "Windows is not running in standard mode. The",
                        "PIF information you enter may not be",
                        "appropriate. Are you sure you want to switch to",
                        "this mode?",
                    ],
                ),
            };
            c.blit(r.x + 23, r.y + 56, 32, 32, icon);
            for (line, s) in lines.into_iter().enumerate() {
                c.text(
                    r.x + 73,
                    r.y + 40 + line as i32 * 16,
                    s,
                    Font::System,
                    BLACK,
                )
            }
            for (id, name) in [(true, "OK"), (false, "Cancel")] {
                let b = self.popup.button(id).offset(client.x, client.y);
                c.button_with(
                    b,
                    name,
                    ButtonStyle {
                        pressed: self.popup.pressed == Some(id),
                        focused: id == ok,
                        default: id == ok,
                        font: Font::System,
                        ..Default::default()
                    },
                )
            }
        } else {
            let f = frame(r);
            f.draw(c, "Advanced Options", true, None);
            c.push_clip(f.client());
            self.draw_dialog(c, f.client(), true, now, true);
            c.pop_clip()
        }
    }

    pub(super) fn confirm_event(&mut self, e: Event) -> Result<Action, String> {
        if self.popup.drag_title(&e) {
            return Ok(Action::None);
        }
        let selected = self.popup.confirm.unwrap();
        let buttons = [self.popup.button(false), self.popup.button(true)];
        let hit = |x, y| {
            [true, false]
                .into_iter()
                .find(|&id| buttons[id as usize].contains(x, y))
        };
        let response = match e {
            Event::Down(x, y, Mouse::Left, _, n) => {
                match frame(self.popup.rect.get().inset(4)).hit(x, y) {
                    Hit::System if n >= 2 => Some(false),
                    Hit::Caption => {
                        self.popup.start_drag(x, y);
                        None
                    }
                    _ => {
                        self.popup.pressed = hit(x, y);
                        if self.popup.pressed.is_some() {
                            self.popup.confirm = self.popup.pressed
                        }
                        None
                    }
                }
            }
            Event::Up(x, y, Mouse::Left, _) => self
                .popup
                .pressed
                .take()
                .filter(|&id| hit(x, y) == Some(id)),
            Event::Blur => {
                self.popup.pressed = None;
                None
            }
            Event::Key(Key::Escape, _) => Some(false),
            Event::Key(Key::Enter | Key::Space, _) => Some(selected),
            Event::Key(Key::Tab | Key::Left | Key::Right, _) => {
                self.popup.confirm = Some(!selected);
                None
            }
            Event::Key(Key::F(4), m) if m.alt => Some(false),
            _ => None,
        };
        if let Some(ok) = response {
            let pending = self.popup.save_warning;
            self.popup = Popup::default();
            if ok {
                if let Some((_, save_as)) = pending {
                    self.accepted_name = Some(self.file.field(Field::Program, self.enhanced));
                    return Ok(if save_as {
                        Action::SaveAs
                    } else {
                        Action::Save
                    });
                }
                return self.change_page(false, false, false);
            }
        }
        Ok(Action::None)
    }

    pub(super) fn advanced_event(&mut self, e: Event) -> Result<Option<Event>, String> {
        if self.popup.drag_title(&e) {
            return Ok(None);
        }
        let f = self.popup.advanced_frame();
        let cl = f.client();
        let translated = match e {
            Event::Down(x, y, b, m, n) => match f.hit(x, y) {
                Hit::Caption => {
                    self.popup.start_drag(x, y);
                    return Ok(None);
                }
                Hit::System if n >= 2 => Event::Key(Key::Escape, Mods::default()),
                Hit::Client => Event::Down(x - cl.x, y - cl.y, b, m, n),
                _ => return Ok(None),
            },
            Event::Move(x, y, m) => Event::Move(x - cl.x, y - cl.y, m),
            Event::Up(x, y, b, m) => Event::Up(x - cl.x, y - cl.y, b, m),
            Event::Key(Key::F(4), m) if m.alt => Event::Key(Key::Escape, m),
            Event::Key(Key::Char('w'), m) if m.cmd => Event::Key(Key::Escape, m),
            Event::Key(Key::Char('n' | 's' | 'o'), m)
                if m.shortcut() && self.widgets()[self.selected].0 != Hotkey =>
            {
                return Ok(None);
            }
            Event::Command(_) => return Ok(None),
            _ => e,
        };
        Ok(Some(translated))
    }
}
