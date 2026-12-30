//! A small dialog drawn inside a game's client area: a title, a few lines,
//! optional number fields and buttons. Tab moves, Enter accepts, Escape takes
//! the last button unless `escape` names a safer one.
use crate::{api::*, gdi::*};

const W: i32 = 252;

pub struct Panel {
    pub title: &'static str,
    pub lines: Vec<String>,
    pub fields: Vec<(&'static str, String)>,
    pub buttons: &'static [&'static str],
    escape: usize,
    focus: usize,
    fresh: bool,
}

impl Panel {
    pub fn new(
        title: &'static str,
        lines: Vec<String>,
        fields: Vec<(&'static str, String)>,
        buttons: &'static [&'static str],
    ) -> Self {
        Self {
            title,
            lines,
            fields,
            buttons,
            escape: buttons.len() - 1,
            focus: 0,
            fresh: true,
        }
    }

    /// Escape takes this button, for a panel whose last one is not a cancel.
    pub fn escape(mut self, button: usize) -> Self {
        self.escape = button;
        self
    }

    /// The number in a field, or 0 when it is empty.
    pub fn value(&self, i: usize) -> u32 {
        self.fields[i].1.parse().unwrap_or(0)
    }

    fn rect(&self, w: i32, h: i32) -> Rect {
        let height = 62 + 16 * self.lines.len() as i32 + 24 * self.fields.len() as i32;
        Rect::new((w - W) / 2, (h - height).max(0) / 2, W, height)
    }
    fn field(&self, r: Rect, i: usize) -> Rect {
        Rect::new(
            r.x + 120,
            r.y + 26 + 16 * self.lines.len() as i32 + 24 * i as i32,
            116,
            20,
        )
    }
    fn button(&self, r: Rect, i: usize) -> Rect {
        let n = self.buttons.len() as i32;
        let left = r.x + (r.w - n * 76 + 8) / 2;
        Rect::new(left + 76 * i as i32, r.bottom() - 30, 68, 22)
    }

    /// The chosen button, once one is chosen.
    pub fn event(&mut self, e: &Event, w: i32, h: i32) -> Option<usize> {
        let fields = self.fields.len();
        let count = fields + self.buttons.len();
        match *e {
            Event::Key(Key::Escape, _) => return Some(self.escape),
            Event::Key(Key::Enter | Key::Space, _) => {
                return Some(self.focus.saturating_sub(fields));
            }
            Event::Key(Key::Tab, m) => {
                self.focus = (self.focus + if m.shift { count - 1 } else { 1 }) % count;
                self.fresh = true;
            }
            Event::Key(Key::Backspace, _) => {
                if let Some((_, text)) = self.fields.get_mut(self.focus) {
                    text.pop();
                    self.fresh = false;
                }
            }
            Event::Text(ref typed) => {
                if let Some((_, text)) = self.fields.get_mut(self.focus) {
                    for c in typed.chars().filter(char::is_ascii_digit) {
                        // The first digit replaces what was there.
                        if self.fresh {
                            text.clear();
                            self.fresh = false;
                        }
                        if text.len() < 6 {
                            text.push(c);
                        }
                    }
                }
            }
            Event::Down(x, y, Mouse::Left, ..) => {
                let r = self.rect(w, h);
                if let Some(i) = (0..fields).find(|&i| self.field(r, i).contains(x, y)) {
                    self.focus = i;
                    self.fresh = true;
                }
                return (0..self.buttons.len()).find(|&i| self.button(r, i).contains(x, y));
            }
            _ => {}
        }
        None
    }

    pub fn draw(&self, c: &mut Canvas, client: Rect) {
        let r = self.rect(client.w, client.h).offset(client.x, client.y);
        c.fill(r.offset(4, 4), BLACK);
        c.fill(r, GRAY);
        c.frame(r, BLACK);
        c.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, 18), NAVY);
        c.center(
            Rect::new(r.x, r.y + 2, r.w, 16),
            self.title,
            Font::System,
            WHITE,
        );
        for (i, line) in self.lines.iter().enumerate() {
            let y = r.y + 25 + 16 * i as i32;
            c.text(r.x + 14, y, line, Font::System, BLACK);
        }
        for (i, (name, text)) in self.fields.iter().enumerate() {
            let f = self.field(r, i);
            c.text(r.x + 14, f.y + 2, name, Font::System, BLACK);
            c.fill(f, WHITE);
            c.frame(f, BLACK);
            c.text(f.x + 4, f.y + 2, text, Font::System, BLACK);
            if self.focus == i {
                let x = f.x + 5 + Font::System.width(text);
                c.fill(Rect::new(x, f.y + 3, 1, 14), BLACK);
            }
        }
        for (i, label) in self.buttons.iter().enumerate() {
            let focused = self.focus == self.fields.len() + i;
            c.button(self.button(r, i), label, false, focused);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_and_tab_reaches_buttons() {
        let mut p = Panel::new(
            "t",
            vec![],
            vec![("Number", "17".into())],
            &["OK", "Cancel"],
        );
        let key = |k| Event::Key(k, Mods::default());
        assert_eq!(p.event(&Event::Text("4".into()), 400, 300), None);
        p.event(&Event::Text("2x".into()), 400, 300);
        assert_eq!(p.value(0), 42);
        assert_eq!(p.event(&key(Key::Enter), 400, 300), Some(0));
        p.event(&key(Key::Tab), 400, 300);
        p.event(&key(Key::Tab), 400, 300);
        assert_eq!(p.event(&key(Key::Enter), 400, 300), Some(1));
        assert_eq!(p.event(&key(Key::Escape), 400, 300), Some(1));
    }
}
