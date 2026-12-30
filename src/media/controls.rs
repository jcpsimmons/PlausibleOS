//! SONIC/{MPLAYER,SOUNDREC}/SBUTTON.C DrawGrayButton and DrawButtonFace,
//! SFRAME.C DrawShadowFrame and NFTEXT.C NFTextPaint. The small monochrome
//! button faces are the supplied BMP and DIB resources, embedded as-is.

use super::sys;
use crate::{
    api::*,
    gdi::*,
    notepad::scroll::{Bar, Part},
};

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(super) enum Cmd {
    Rewind,
    Forward,
    Play,
    Pause,
    Stop,
    Eject,
    Record,
}
use Cmd::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Media,
    Sound,
}
impl Panel {
    pub fn buttons(self) -> &'static [Cmd] {
        match self {
            Self::Media => &[Play, Pause, Stop, Eject],
            Self::Sound => &[Rewind, Forward, Play, Stop, Record],
        }
    }
    // MPLAYER.RC 198 x 44 and SOUNDREC/DIALOG.DLG NEW_STUFF 180 x 62.
    // Coordinates use their original 8x16 and 7x13 dialog base units.
    fn button(self, index: usize) -> Rect {
        match self {
            Self::Media => Rect::new(10 + 60 * index as i32, 50, 48, 28),
            Self::Sound => Rect::new([11, 70, 130, 189, 249][index], 72, 56, 23),
        }
    }
    fn target(self, x: i32, y: i32) -> Option<Cmd> {
        self.buttons()
            .iter()
            .enumerate()
            .find(|&(i, _)| self.button(i).contains(x, y))
            .map(|(_, cmd)| *cmd)
    }
    fn rect(self) -> Rect {
        match self {
            Self::Media => Rect::new(8, 26, 380, 17),
            Self::Sound => Rect::new(11, 50, 294, 17),
        }
    }
    pub fn range(self) -> usize {
        match self {
            Self::Media => 4096,
            Self::Sound => 10000,
        }
    }
    // MPLAYER/SSCROLL.C SizePhys and SSCROLLT.C TrackThumb use a
    // truncating MulDiv macro from SSCROLLI.H. SOUNDREC uses the
    // ordinary Windows USER scrollbar, with its rounded travel.
    fn thumb(bar: Bar) -> i32 {
        17 + ((bar.rect.w - 50) as usize * bar.position / bar.max) as i32
    }
    fn hit(self, bar: Bar, x: i32) -> Part {
        if self == Self::Sound {
            return bar.hit(x);
        }
        let thumb = Self::thumb(bar);
        if x < 17 {
            Part::Previous
        } else if x >= bar.rect.w - 17 {
            Part::Next
        } else if x < thumb {
            Part::PageBack
        } else if x > thumb + 17 {
            Part::PageForward
        } else {
            Part::Thumb(x - thumb)
        }
    }
    fn drag(self, bar: Bar, x: i32, grab: i32) -> usize {
        if self == Self::Sound {
            return bar.drag(x, grab);
        }
        let travel = bar.rect.w - 50;
        ((x - grab - 17).clamp(0, travel) as usize * bar.max) / travel as usize
    }
    fn glyph(self, cmd: Cmd) -> &'static [u8] {
        crate::assets::current().bytes(match (self, cmd) {
            (Self::Media, Play) => "media/PLAY.DIB",
            (Self::Media, Pause) => "media/PAUSE.DIB",
            (Self::Media, Stop) => "media/STOP.DIB",
            (Self::Media, Eject) => "media/EJECT.DIB",
            (Self::Sound, Play) => "media/SDRECPLY.BMP",
            (Self::Sound, Stop) => "media/SDRECST.BMP",
            (Self::Sound, Forward) => "media/SDRECFOR.BMP",
            (Self::Sound, Rewind) => "media/SDRECREW.BMP",
            (Self::Sound, Record) => "media/SDRECMIC.BMP",
            _ => unreachable!(),
        })
    }
}

pub(super) struct Controls {
    panel: Panel,
    focus: Option<Cmd>,
    pushed: Option<Cmd>,
    inside: bool,
    drag: Option<(i32, usize)>,
    scroll: Option<(Part, u64)>,
    pointer: (i32, i32),
    now: u64,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(super) enum Request {
    Button(Cmd),
    Step(i32),
    Seek(usize),
    None,
}
impl Controls {
    pub fn new(panel: Panel) -> Self {
        Self {
            panel,
            focus: if panel == Panel::Sound {
                Some(Record)
            } else {
                None
            },
            pushed: None,
            inside: false,
            drag: None,
            scroll: None,
            pointer: (0, 0),
            now: 0,
        }
    }
    pub fn focus(&mut self, cmd: Cmd) {
        self.focus = Some(cmd);
    }
    pub fn tracking(&self) -> bool {
        self.drag.is_some() || self.scroll.is_some()
    }
    pub fn cancel(&mut self) {
        self.pushed = None;
        self.drag = None;
        self.scroll = None;
    }
    fn bar(&self, position: usize) -> Bar {
        Bar {
            rect: self.panel.rect(),
            vertical: false,
            position: self.drag.map(|(_, x)| x).unwrap_or(position),
            max: self.panel.range(),
        }
    }
    fn pressed_part(&self, bar: Bar) -> Option<Part> {
        // SSCROLLT.C AutoScroll: stop repeating as the thumb catches
        // up to a page click or when the mouse leaves the captured part.
        let (part, _) = self.scroll?;
        let (x, y) = self.pointer;
        (bar.rect.contains(x, y) && self.panel.hit(bar, bar.along(x, y)) == part).then_some(part)
    }
    fn step(part: Part) -> Request {
        match part {
            Part::Previous => Request::Step(-1),
            Part::Next => Request::Step(1),
            Part::PageBack => Request::Step(-2),
            Part::PageForward => Request::Step(2),
            Part::Thumb(_) => Request::None,
        }
    }

    // SBUTTON.C fnButton plus the shared scrollbar's thumb capture.
    pub fn event(&mut self, e: Event, position: usize, enabled: impl Fn(Cmd) -> bool) -> Request {
        let bar = self.bar(position);
        let buttons = self.panel.buttons();
        match e {
            Event::Down(x, y, Mouse::Left, _, _) => {
                if let Some(cmd) = self.panel.target(x, y).filter(|&cmd| enabled(cmd)) {
                    self.pushed = Some(cmd);
                    self.inside = true;
                    self.focus = Some(cmd);
                } else if bar.rect.contains(x, y) {
                    self.focus = None;
                    self.pointer = (x, y);
                    match self.panel.hit(bar, bar.along(x, y)) {
                        Part::Thumb(grab) => self.drag = Some((grab, position)),
                        part => {
                            let first = if self.panel == Panel::Media { 100 } else { 360 };
                            self.scroll = Some((part, self.now + first));
                            return Self::step(part);
                        }
                    }
                }
            }
            Event::Move(x, y, _) => {
                self.pointer = (x, y);
                self.inside = self.panel.target(x, y) == self.pushed;
                if let Some((grab, _)) = self.drag {
                    let current = self.panel.drag(bar, bar.along(x, y), grab);
                    self.drag = Some((grab, current));
                    // MPLAYER.C commits only at SB_ENDSCROLL. Sound Recorder
                    // updates the wave display while dragging.
                    if self.panel == Panel::Sound {
                        return Request::Seek(current);
                    }
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                self.scroll = None;
                if let Some((grab, _)) = self.drag.take() {
                    return Request::Seek(self.panel.drag(bar, bar.along(x, y), grab));
                }
                if let Some(cmd) = self.pushed.take()
                    && self.panel.target(x, y) == Some(cmd)
                    && enabled(cmd)
                {
                    return Request::Button(cmd);
                }
            }
            Event::Blur => self.cancel(),
            Event::Tick(now) => {
                self.now = now;
                if let Some((part, next)) = self.scroll
                    && now >= next
                {
                    let delay = if self.panel == Panel::Media { 100 } else { 80 };
                    self.scroll = Some((part, now + delay));
                    if self.pressed_part(bar).is_some() {
                        return Self::step(part);
                    }
                }
            }
            Event::Key(Key::Tab, m) => {
                let count = buttons.len() + 1;
                let old = self
                    .focus
                    .and_then(|k| buttons.iter().position(|&c| c == k))
                    .unwrap_or(count - 1);
                for n in 1..=count {
                    let i = if m.shift {
                        (old + count - n) % count
                    } else {
                        (old + n) % count
                    };
                    if i == count - 1 {
                        self.focus = None;
                        break;
                    }
                    if enabled(buttons[i]) {
                        self.focus = Some(buttons[i]);
                        break;
                    }
                }
            }
            Event::Key(k, m) if !m.shortcut() && !m.alt => {
                return match k {
                    Key::Left | Key::Down => Request::Step(-1),
                    Key::Right | Key::Up => Request::Step(1),
                    Key::PageUp => Request::Step(-2),
                    Key::PageDown => Request::Step(2),
                    Key::Home => Request::Seek(0),
                    Key::End => Request::Seek(self.panel.range()),
                    Key::Escape => Request::Button(Stop),
                    Key::Space | Key::Enter => {
                        // Recording is only started by clicking Record.
                        let cmd = self
                            .focus
                            .filter(|&c| c != Record && enabled(c))
                            .unwrap_or(Play);
                        if enabled(cmd) {
                            Request::Button(cmd)
                        } else {
                            Request::None
                        }
                    }
                    _ => Request::None,
                };
            }
            _ => (),
        }
        Request::None
    }
    pub fn draw(
        &self,
        c: &mut Canvas,
        r: Rect,
        active: bool,
        position: usize,
        enabled: impl Fn(Cmd) -> bool,
    ) {
        let mut bar = self.bar(position);
        let pressed = self.pressed_part(bar);
        bar.rect = bar.rect.offset(r.x, r.y);
        bar.draw(c, pressed);
        if self.panel == Panel::Media {
            // MPLAYER/SSCROLL.C custom notched thumb.
            let x = bar.rect.x + Panel::thumb(bar);
            let t = Rect::new(x, bar.rect.y, 17, 17);
            c.fill(
                Rect::new(bar.rect.x + 17, bar.rect.y + 1, bar.rect.w - 34, 15),
                sys(15),
            );
            c.frame(t, sys(6));
            c.fill(t.inset(1), sys(16));
            c.fill(Rect::new(t.x + 1, t.y + 1, 14, 1), sys(20));
            c.fill(Rect::new(t.x + 1, t.y + 1, 1, 14), sys(20));
            c.fill(Rect::new(t.x + 2, t.y + 2, 12, 12), sys(15));
            c.fill(Rect::new(t.x + 7, t.y + 2, 1, 12), sys(16));
            c.fill(Rect::new(t.x + 8, t.y + 2, 1, 12), sys(20));
            let left = bar.rect.x + 17;
            let right = bar.rect.right() - 17;
            let (a, b) = match pressed {
                Some(Part::PageBack) => (left, t.x + 1),
                Some(Part::PageForward) => (t.right() + 1, right),
                _ => (0, 0),
            };
            if b > a {
                c.invert(Rect::new(a, t.y + 1, b - a, 15));
            }
        }
        for (i, &b) in self.panel.buttons().iter().enumerate() {
            let rect = self.panel.button(i).offset(r.x, r.y);
            gray_button(
                c,
                rect,
                self.panel.glyph(b),
                enabled(b),
                self.pushed == Some(b) && self.inside,
                active && self.focus == Some(b),
            );
        }
    }
}

pub(super) fn shadow(c: &mut Canvas, r: Rect) {
    c.frame(r, sys(16));
    c.fill(Rect::new(r.right() - 1, r.y + 1, 1, r.h - 1), sys(20));
    c.fill(Rect::new(r.x + 1, r.bottom() - 1, r.w - 1, 1), sys(20));
}
pub(super) fn text(c: &mut Canvas, r: Rect, label: &str) {
    let font = Font::Normal;
    c.text(
        r.x + (r.w - font.width(label)) / 2,
        r.y,
        label,
        font,
        sys(18),
    );
}

fn gray_button(c: &mut Canvas, r: Rect, bmp: &[u8], enabled: bool, down: bool, focus: bool) {
    // SBUTTON.C ControlInit obtains these brushes from USER.
    let face = sys(15);
    let shadow = sys(16);
    let text = sys(18);
    let light = sys(20);
    c.frame(r, sys(6));
    for x in [r.x, r.right() - 1] {
        for y in [r.y, r.bottom() - 1] {
            c.pixel(x, y, face);
        }
    }
    if down {
        c.fill(Rect::new(r.x + 1, r.y + 1, 1, r.h - 2), shadow);
        c.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, 1), shadow);
    } else {
        for n in [1, 2] {
            let inner = r.inset(n);
            c.frame(inner, light);
            c.fill(
                Rect::new(inner.right() - 1, inner.y + 1, 1, inner.h - 1),
                shadow,
            );
            c.fill(
                Rect::new(inner.x + 1, inner.bottom() - 1, inner.w - 1, 1),
                shadow,
            );
        }
    }
    // All nine original 1bpp resources have 32-bit row stride.
    let (width, height) = (bmp[18] as i32, bmp[22] as i32);
    let x = r.x + (r.w - width) / 2 + 2 * i32::from(down);
    let y = r.y + (r.h - height) / 2 + 2 * i32::from(down);
    for j in 0..height {
        for i in 0..width {
            let byte = bmp[62 + ((height - j - 1) * 4 + i / 8) as usize];
            let ink = byte & (0x80 >> (i & 7)) == 0;
            // DPSoa uses a checkerboard in the button's bottom-up memory DC.
            let black = ((x + i - r.x) + (r.bottom() - 1 - y - j)) & 1 == 1;
            if focus && enabled && (i == 0 || j == 0 || i == width - 1 || j == height - 1) {
                c.pixel(x + i, y + j, if black { text } else { face });
            } else if ink && (enabled || black) {
                c.pixel(x + i, y + j, text);
            }
        }
    }
}
