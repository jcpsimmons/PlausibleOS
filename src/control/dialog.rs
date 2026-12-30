//! Native applet subset. The packed dialog-unit positions below are scaled
//! from CONTROL/MESSAGES/USA/CONTROL.RC using VGA's 7x13 Helv metrics.
//! In particular, system-wide speed, drivers and mouse capture remain the
//! responsibility of macOS. The applet never calls a host settings API.

use super::{SETTINGS, Settings, panel::Applet};
use crate::{
    api::*,
    gdi::*,
    notepad::{
        dialogs::{LABEL, Position, button, frame, label},
        scroll::{Bar, Part},
    },
};

const CLICK_MIN: i32 = 100;
const CLICK_MAX: i32 = 900;
const CLICK_RANGE: i32 = CLICK_MAX - CLICK_MIN;
pub(super) trait Modal {
    fn event(&mut self, e: Event) -> bool;
    fn draw(&self, c: &mut Canvas, r: Rect);
    fn take_request(&mut self) -> Action {
        Action::None
    }
    fn import(&mut self, _: &std::path::Path) -> Result<(), String> {
        Err("Open the Desktop applet to set wallpaper.".into())
    }
}

pub(super) struct Dialog {
    applet: Applet,
    title: &'static str,
    pos: Position,
    staged: Settings,
    focus: usize,
    grab: Option<i32>,
    last_test: Option<(u64, Mouse, i32, i32)>,
    mouse_down: Option<Mouse>,
    held_button: Option<(usize, bool)>,
    test_invert: bool,
    time: u64,
    help: bool,
    request: Option<Action>,
}

const TEST: Rect = Rect::new(59, 154, 63, 26);
const SWAP: Rect = Rect::new(187, 151, 162, 20);
const TRACKING: Rect = Rect::new(16, 66, 161, 20);
const TRAILS: Rect = Rect::new(187, 174, 105, 20);
const CHECK: Rect = Rect::new(14, 170, 190, 16);

impl Dialog {
    pub(super) fn new(applet: Applet, name: &'static str) -> Self {
        let staged = SETTINGS.get();
        let mut pos = Position::default();
        let rect = match applet {
            Applet::Mouse => Rect::new(14, -8, 360, 205),
            Applet::Sound => Rect::new(30, 9, 432, 200),
            _ => unreachable!(),
        };
        pos.open(rect);
        Self {
            applet,
            title: name,
            pos,
            staged,
            focus: 0,
            grab: None,
            last_test: None,
            mouse_down: None,
            held_button: None,
            test_invert: false,
            time: 0,
            help: false,
            request: None,
        }
    }

    fn buttons(&self) -> [Rect; 3] {
        let (x, y, cx, dy, dh) = match self.applet {
            Applet::Mouse => (285, 31, 63, 26, 58),
            Applet::Sound => (348, 34, 70, 27, 83),
            _ => unreachable!(),
        };
        [
            Rect::new(x, y, cx, 23),
            Rect::new(x, y + dy, cx, 23),
            Rect::new(x, y + dh, cx, 23),
        ]
    }

    fn mouse_bar(&self) -> Bar {
        Bar {
            rect: Rect::new(16, 131, 161, 20),
            vertical: false,
            position: (CLICK_MAX - self.staged.interval as i32) as usize,
            max: CLICK_RANGE as usize,
        }
    }

    // CPMOUSE.C MouseDlg WM_HSCROLL: reversed double-click interval.
    // Left (slow) adds 16 milliseconds, a page adds 160 milliseconds.
    fn change_click(&mut self, part: Part) {
        let delta = match part {
            Part::Previous => CLICK_RANGE / 50,
            Part::Next => -CLICK_RANGE / 50,
            Part::PageBack => CLICK_RANGE / 5,
            Part::PageForward => -CLICK_RANGE / 5,
            Part::Thumb(grab) => {
                self.grab = Some(grab);
                return;
            }
        };
        self.staged.interval =
            (self.staged.interval as i32 + delta).clamp(CLICK_MIN, CLICK_MAX) as u64;
    }
    /// Commit only the owning applet's field on IDOK. Cancel leaves
    /// the process setting unchanged, including after a dragged preview.
    fn finish(&mut self, which: usize) -> bool {
        if which == 3 {
            self.help = !self.help;
            return false;
        }
        if which == 1 {
            let mut settings = SETTINGS.get();
            match self.applet {
                Applet::Mouse => {
                    settings.interval = self.staged.interval;
                    settings.swap = self.staged.swap;
                }
                Applet::Sound => settings.sound = self.staged.sound,
                _ => {}
            }
            SETTINGS.set(settings);
            self.request = Some(super::profile::save());
        }
        true
    }
}
impl Modal for Dialog {
    fn take_request(&mut self) -> Action {
        self.request.take().unwrap_or(Action::None)
    }
    fn event(&mut self, e: Event) -> bool {
        if self.pos.drag(&e) {
            return false;
        }
        let r = self.pos.rect();
        if self.help {
            if matches!(e, Event::Key(..) | Event::Down(..)) {
                self.help = false;
            }
            return false;
        }
        // CPMOUSE.C MousePaint / WM_[LR]BUTTONDBLCLK. The TEST box
        // measures physical clicks against the staged interval, while the
        // parent desktop continues to use the committed interval until OK.
        if self.applet == Applet::Mouse
            && let Event::Down(x, y, button @ (Mouse::Left | Mouse::Right), ..) = e
        {
            self.mouse_down = Some(button);
            if TEST.contains(x - r.x, y - r.y) {
                if self.last_test.is_some_and(|(then, last, u, v)| {
                    button == last
                        && u.abs_diff(x) < 4
                        && v.abs_diff(y) < 4
                        && self.time.saturating_sub(then) <= self.staged.interval
                }) {
                    self.test_invert = !self.test_invert;
                    self.last_test = None;
                } else {
                    self.last_test = Some((self.time, button, x, y));
                }
                return false;
            }
            self.last_test = None;
        }
        match e {
            Event::Tick(t) => self.time = t,
            Event::Key(Key::Escape, _) => return true,
            Event::Key(Key::Enter, _) => return self.finish(self.focus.max(1)),
            Event::Key(Key::F(1), _) => self.help = true,
            Event::Key(Key::Tab, m) => self.focus = (self.focus + if m.shift { 3 } else { 1 }) % 4,
            Event::Key(Key::Space, _) if self.focus > 0 => return self.finish(self.focus),
            Event::Key(key, _) => {
                self.focus = 0;
                match self.applet {
                    Applet::Sound if matches!(key, Key::Space | Key::Char('n')) => {
                        self.staged.sound = !self.staged.sound
                    }
                    Applet::Mouse => match key {
                        Key::Space | Key::Char('s') => self.staged.swap = !self.staged.swap,
                        Key::Char('t' | 'm') => self.help = true,
                        Key::Left => self.change_click(Part::Previous),
                        Key::Right => self.change_click(Part::Next),
                        Key::Home => self.staged.interval = CLICK_MIN as u64,
                        Key::End => self.staged.interval = CLICK_MAX as u64,
                        Key::PageUp => self.change_click(Part::PageBack),
                        Key::PageDown => self.change_click(Part::PageForward),
                        _ => {}
                    },
                    _ => {}
                }
            }
            Event::Down(x, y, Mouse::Left, _, n) => {
                let (x, y) = (x - r.x, y - r.y);
                if n >= 2 && Rect::new(5, 4, 20, 20).contains(x, y) {
                    return true;
                }
                if let Some(index) = self.buttons().iter().position(|b| b.contains(x, y)) {
                    self.focus = index + 1;
                    self.held_button = Some((index, true));
                    return false;
                }
                self.focus = 0;
                match self.applet {
                    Applet::Sound if CHECK.contains(x, y) => self.staged.sound = !self.staged.sound,
                    Applet::Mouse if SWAP.contains(x, y) => self.staged.swap = !self.staged.swap,
                    Applet::Mouse if TRACKING.contains(x, y) || TRAILS.contains(x, y) => {
                        self.help = true
                    }
                    Applet::Mouse => {
                        let bar = self.mouse_bar();
                        if bar.rect.contains(x, y) {
                            self.change_click(bar.hit(bar.along(x, y)));
                        }
                    }
                    _ => {}
                }
            }
            Event::Move(x, y, _) => {
                if let Some((index, _)) = self.held_button {
                    self.held_button =
                        Some((index, self.buttons()[index].contains(x - r.x, y - r.y)));
                }
                if let Some(grab) = self.grab {
                    let bar = self.mouse_bar();
                    self.staged.interval =
                        CLICK_MAX as u64 - bar.drag(bar.along(x - r.x, y - r.y), grab) as u64;
                }
            }
            Event::Up(..) | Event::Blur => {
                self.grab = None;
                self.mouse_down = None;
                if let Some((index, _)) = self.held_button.take()
                    && let Event::Up(x, y, Mouse::Left, _) = e
                    && self.buttons()[index].contains(x - r.x, y - r.y)
                {
                    return self.finish(index + 1);
                }
            }
            _ => {}
        }
        false
    }

    fn draw(&self, c: &mut Canvas, client: Rect) {
        let r = self.pos.place(c, client);
        frame(c, r, self.title, true);
        if self.help {
            let lines = match self.applet {
                Applet::Mouse => [
                    "Move the slider to set the time between clicks.",
                    "Double-click TEST to try the new speed.",
                    crate::platform::words::POINTER_HELP,
                ],
                _ => [
                    "Toggle sound alerts for PlausibleOS.",
                    crate::platform::words::SOUND_HELP,
                    "",
                ],
            };
            for (i, line) in lines
                .iter()
                .chain(["", "Press a key or click to return."].iter())
                .enumerate()
            {
                label(c, r.x + 24, r.y + 45 + i as i32 * 20, line);
            }
            return;
        }
        let at = |rect: Rect| rect.offset(r.x, r.y);
        for (index, (b, text)) in self
            .buttons()
            .into_iter()
            .zip(["OK", "Cancel", "&Help"])
            .enumerate()
        {
            let focus = self.focus == index + 1
                || (index == 0 && self.focus == 0 && self.applet == Applet::Sound);
            c.button_with(
                at(b),
                text,
                ButtonStyle {
                    default: index == 0,
                    focused: focus,
                    pressed: self.held_button == Some((index, true)),
                    ..Default::default()
                },
            );
        }
        match self.applet {
            Applet::Mouse => self.draw_mouse(c, r),
            Applet::Sound => self.draw_sound(c, r),
            _ => {}
        }
    }
}
impl Dialog {
    fn draw_mouse(&self, c: &mut Canvas, r: Rect) {
        let at = |rect: Rect| rect.offset(r.x, r.y);
        for (top, height, text) in [
            (37, 53, "&Mouse Tracking Speed"),
            (102, 92, "&Double Click Speed"),
        ] {
            let area = at(Rect::new(12, top, 168, height));
            c.frame(area, BLACK);
            c.fill(
                Rect::new(
                    area.x + 7,
                    area.y,
                    LABEL.width(&text.replace('&', "")) + 4,
                    1,
                ),
                WHITE,
            );
            label(c, area.x + 9, area.y - 3, text);
            label(c, area.x + 4, area.y + 13, "Slow");
            label(
                c,
                area.right() - 3 - LABEL.width("Fast"),
                area.y + 13,
                "Fast",
            );
        }
        let mut bar = self.mouse_bar();
        bar.rect = at(bar.rect);
        mouse_slider(c, bar);
        let test = at(TEST);
        c.frame(test, BLACK);
        if self.test_invert {
            c.fill(test.inset(1), BLACK);
        }
        c.center(
            test.offset(0, 1),
            "TEST",
            LABEL,
            if self.test_invert { WHITE } else { BLACK },
        );
        // The tracking indicator is read-only. macOS supplies an absolute
        // pointer, so applying the old DOS speed transform here would
        // separate the real cursor from the pointer in the app.
        mouse_slider(
            c,
            Bar {
                rect: at(TRACKING),
                vertical: false,
                position: 3,
                max: 6,
            },
        );
        c.frame(at(Rect::new(194, 58, 74, 81)), BLACK);
        for (x, left) in [(194, true), (231, false)] {
            let half = at(Rect::new(x, 58, 37, 23));
            c.frame(half, BLACK);
            let text = if left ^ self.staged.swap { "L" } else { "R" };
            let pressed = self.mouse_down
                == Some(if left ^ SETTINGS.get().swap {
                    Mouse::Left
                } else {
                    Mouse::Right
                });
            if pressed {
                c.fill(half.inset(1), BLACK);
            }
            c.center(half, text, LABEL, if pressed { WHITE } else { BLACK });
        }
        check(c, r.x + 187, r.y + 154, self.staged.swap);
        label(c, r.x + 205, r.y + 155, "&Swap Left/Right Buttons");
        // Retain the VGA driver's MOUSETRAILS label. The control opens
        // the same explanation as tracking speed instead of calling
        // Escape on the display driver.
        check(c, r.x + 187, r.y + 177, false);
        label(c, r.x + 205, r.y + 178, "Mouse &Trails");
    }

    fn draw_sound(&self, c: &mut Canvas, r: Rect) {
        // SND.RC DLG_SOUND and SND.C ID_BEEP. No WinMM file playback
        // drivers are installed, so its two sound-assignment lists are
        // disabled. The session warning beep remains independently usable.
        let at = |rect: Rect| rect.offset(r.x, r.y);
        for (x, w, title, items, sel) in [
            (
                13,
                181,
                "&Events:",
                [
                    "Asterisk",
                    "Critical Stop",
                    "Default Beep",
                    "Exclamation",
                    "Question",
                    "Windows Exit",
                    "Windows Start",
                    "",
                ],
                0,
            ),
            (
                205,
                133,
                "&Files:",
                [
                    "<none>",
                    "chimes.wav",
                    "chord.wav",
                    "ding.wav",
                    "tada.wav",
                    "[..]",
                    "[system]",
                    "[temp]",
                ],
                2,
            ),
        ] {
            c.label(r.x + x + 1, r.y + 31, title, LABEL, GRAY);
            let list = at(Rect::new(x, 47, w, 106));
            c.frame(list, BLACK);
            for (i, text) in items.into_iter().enumerate() {
                let y = list.y + 1 + i as i32 * 13;
                if i == sel {
                    c.fill(Rect::new(list.x + 1, y, list.w - 17, 13), NAVY);
                }
                c.text(list.x + 3, y, text, LABEL, GRAY);
            }
            let bar = Bar {
                rect: Rect::new(list.right() - 17, list.y, 17, 106),
                vertical: true,
                position: 0,
                max: 1,
            };
            if x == 13 {
                bar.draw_disabled(c)
            } else {
                bar.draw(c, None)
            }
        }
        button(
            c,
            at(Rect::new(348, 89, 70, 23)),
            "&Test",
            false,
            false,
            false,
        );
        check(c, r.x + 14, r.y + 170, self.staged.sound);
        label(c, r.x + 32, r.y + 171, "E&nable System Sounds");
        label(c, r.x + 206, r.y + 170, "c:\\windows");
    }
}

// USER/WINSB.C stretches the standard 17-pixel VGA arrow bitmap to
// the height of the dialog's scrollbar control. The track thumb is
// drawn separately and retains its two lines of shadow.
fn mouse_slider(c: &mut Canvas, bar: Bar) {
    let r = bar.rect;
    let mut src = Canvas::new(r.w, 17);
    Bar {
        rect: Rect::new(0, 0, r.w, 17),
        ..bar
    }
    .draw(&mut src, None);
    for (dy, sy) in [
        0, 1, 2, 2, 3, 4, 5, 6, 7, 8, 8, 9, 10, 11, 12, 13, 13, 14, 15, 16,
    ]
    .into_iter()
    .enumerate()
    {
        let start = sy * r.w as usize;
        c.blit(
            r.x,
            r.y + dy as i32,
            r.w,
            1,
            &src.pixels[start..start + r.w as usize],
        );
    }
    for x in [r.x + 2, r.right() - 15] {
        c.line(x, r.bottom() - 4, x + 12, r.bottom() - 4, DARK);
    }
}

pub(super) fn check(c: &mut Canvas, x: i32, y: i32, checked: bool) {
    c.frame(Rect::new(x, y, 13, 13), BLACK);
    if checked {
        c.line(x + 1, y + 1, x + 11, y + 11, BLACK);
        c.line(x + 1, y + 11, x + 11, y + 1, BLACK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn staged_mouse_speed_and_cancel() {
        let old = SETTINGS.get();
        let mut dialog = Dialog::new(Applet::Mouse, "Mouse");
        dialog.change_click(Part::Next);
        assert_eq!(dialog.staged.interval, 436);
        assert!(dialog.event(Event::Key(Key::Escape, Mods::default())));
        assert_eq!(SETTINGS.get(), old);
        for _ in 0..4 {
            dialog.change_click(Part::PageBack);
        }
        assert_eq!(dialog.staged.interval, 900);
        dialog.finish(1);
        assert_eq!(super::super::double_click_ms(), 900);
        SETTINGS.set(old);
    }
}
