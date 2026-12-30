//! SONIC/SOUNDREC/EDIT.C DeleteBefore/DeleteAfter and FILE.C FileRevert.
//! The calls to ErrorResBox become app-modal dialogs. A pending edit
//! resumes only after MB_DlgProc would have returned IDOK or IDYES.

use crate::{
    api::*,
    gdi::*,
    icons::{Icon, decode},
    notepad::dialogs::frame,
};
use std::cell::Cell;

// WIN31/DRIVERS/DISPLAY/4PLANE/RC_HIGH, the two OEM message box icons.
static BANG: crate::assets::Asset<Icon> =
    crate::assets::Asset::new(|p| decode(p.bytes("vga/BANG.ICO")));
static QUESTION: crate::assets::Asset<Icon> =
    crate::assets::Asset::new(|p| decode(p.bytes("media/QUES.ICO")));

pub(super) struct Confirm {
    pub command: &'static str,
    text: String,
    selected: usize,
    pressed: Option<usize>,
    buttons: Cell<[Rect; 2]>,
}

impl Confirm {
    pub fn new(command: &'static str, ms: usize) -> Self {
        let text = if command == "revert" {
            "Do you want to lose all changes since you last saved the file?".into()
        } else {
            let at = format!("{}.{:02}", ms / 1000, ms / 10 % 100);
            format!(
                "All data {command} the position {at} seconds will be deleted.  Do you want to continue?"
            )
        };
        Self {
            command,
            text,
            selected: 0,
            pressed: None,
            buttons: Cell::default(),
        }
    }

    pub fn input(&mut self, e: Event) -> Option<bool> {
        let hit = |x, y| self.buttons.get().iter().position(|r| r.contains(x, y));
        match e {
            Event::Key(Key::Enter | Key::Space, _) => return Some(self.selected == 0),
            Event::Key(Key::Escape, _) => return Some(false),
            Event::Key(Key::F(4), m) if m.alt => return Some(false),
            Event::Key(Key::Char(ch), _) if self.command == "revert" => {
                match ch.to_ascii_lowercase() {
                    'y' => return Some(true),
                    'n' => return Some(false),
                    _ => (),
                }
            }
            Event::Key(Key::Tab | Key::Left | Key::Right, _) => self.selected ^= 1,
            Event::Down(x, y, Mouse::Left, _, _) => {
                self.pressed = hit(x, y);
                if let Some(which) = self.pressed {
                    self.selected = which;
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                return self
                    .pressed
                    .take()
                    .filter(|&i| Some(i) == hit(x, y))
                    .map(|i| i == 0);
            }
            Event::Blur => self.pressed = None,
            _ => (),
        }
        None
    }

    pub fn draw(&self, c: &mut Canvas, client: Rect) {
        // USER/WINMSG.C SoftModalMessageBox, MB_AddPushButtons, VGA
        // metrics. Retain client coordinates for future mouse capture.
        let font = Font::System;
        let max_width = (c.w / 8 * 5 - 88).max(200);
        let mut lines = vec![String::new()];
        for word in self.text.split_inclusive(' ') {
            let last = lines.last_mut().unwrap();
            if font.width(last) + font.width(word) > max_width {
                lines.push(word.to_owned());
            } else {
                last.push_str(word);
            }
        }
        let width = (lines.iter().map(|s| font.width(s)).max().unwrap_or(0) + 1) & !1;
        let height = lines.len() as i32 * 16;
        let (w, h) = (width + 94, height.max(32) + 105);
        let r = Rect::new((c.w - w) / 2 - 2, (c.h - h) / 2 + 1, w, h);
        frame(c, r, "Sound Recorder", true);
        let (icon, labels) = if self.command == "revert" {
            (&*QUESTION, ["&Yes", "&No"])
        } else {
            (&*BANG, ["OK", "Cancel"])
        };
        let top = r.y + 40;
        c.blit(r.x + 23, top + ((height - 32) / 2).max(0), 32, 32, icon);
        for (i, line) in lines.iter().enumerate() {
            c.text(
                r.x + 73,
                top + ((32 - height) / 2).max(0) + 16 * i as i32,
                line,
                font,
                BLACK,
            );
        }
        self.buttons.set(std::array::from_fn(|i| {
            let x = (r.w - 10 - (57 * 2 + 18)) / 2 + i as i32 * 75;
            let b = Rect::new(r.x + 5 + ((x + 1) & !1), r.bottom() - 43, 58, 28);
            c.button_with(
                b,
                labels[i],
                ButtonStyle {
                    pressed: self.pressed == Some(i),
                    focused: self.selected == i,
                    default: self.selected == i,
                    font,
                    ..ButtonStyle::default()
                },
            );
            b.offset(-client.x, -client.y)
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_require_the_mouse_to_be_released_over_the_pressed_button() {
        let mut dialog = Confirm::new("before", 1234);
        assert!(dialog.text.contains("1.23 seconds"));
        let mut screen = Canvas::new(640, 480);
        let client = Rect::new(23, 61, 315, 100);
        dialog.draw(&mut screen, client);
        let [ok, cancel] = dialog.buttons.get();
        let m = Mods::default();
        let down = |r: Rect| Event::Down(r.x + 10, r.y + 8, Mouse::Left, m, 1);
        let up = |r: Rect| Event::Up(r.x + 10, r.y + 8, Mouse::Left, m);
        assert_eq!(dialog.input(down(ok)), None);
        assert_eq!(dialog.input(up(cancel)), None);
        assert_eq!(dialog.input(down(cancel)), None);
        assert_eq!(dialog.input(up(cancel)), Some(false));
        assert_eq!(dialog.input(down(ok)), None);
        assert_eq!(dialog.input(up(ok)), Some(true));
    }
    #[test]
    fn revert_uses_the_question_icon_and_yes_no_accelerators() {
        let mut dialog = Confirm::new("revert", 0);
        let mut screen = Canvas::new(640, 480);
        dialog.draw(&mut screen, Rect::new(23, 61, 315, 100));
        let m = Mods::default();
        assert_eq!(dialog.input(Event::Key(Key::Char('n'), m)), Some(false));
        assert_eq!(dialog.input(Event::Key(Key::Char('Y'), m)), Some(true));
        assert_eq!(dialog.input(Event::Key(Key::Tab, m)), None);
        assert_eq!(dialog.input(Event::Key(Key::Enter, m)), Some(false));
    }
}
