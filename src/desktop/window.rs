//! Rust window records carry the WMMINMAX.C checkpoint in the window
//! itself. Keeping the normal rectangle intact while maximized also preserves
//! fWasMaximizedBeforeMinimized without a second set of position flags.
use super::*;
use crate::{
    api::{App, Kind::*},
    chrome::{CAPTION, MENU},
};

pub fn create_app(kind: Kind, profile: Option<PathBuf>) -> Box<dyn App> {
    match kind {
        Manager => Box::new(match profile {
            Some(p) => crate::manager::Manager::with_settings(p),
            None if crate::control::brand_active() => crate::manager::Manager::native(),
            None => crate::manager::Manager::default(),
        }),
        Browser | Webring => Box::new(match profile {
            Some(p) => crate::browser::Browser::with_settings(true, &p),
            None => crate::browser::Browser::new(false),
        }),
        Kind::Shareware => Box::new(crate::shareware::Shareware::new(
            crate::shareware::Source::bundled(profile.is_some()),
        )),
        Pi => Box::new(crate::pi::Pi::new(profile.is_some())),
        Calc => Box::new(crate::calc::Calc::default()),
        Notepad => Box::new(crate::notepad::Notepad::default()),
        Paint => Box::new(crate::paint::Paint::default()),
        Clock => Box::new(match profile {
            Some(p) => crate::accessories::Clock::with_settings(p.with_file_name("CLOCK.INI")),
            None => crate::accessories::Clock::default(),
        }),
        Calendar => Box::new(crate::accessories::Calendar::default()),
        Charmap => Box::new(crate::accessories::Charmap::default()),
        Files => Box::new(crate::files::Files::default()),
        Control => Box::new(crate::control::Control::default()),
        Clipboard => Box::new(crate::control::Clipboard::default()),
        Print => Box::new(crate::mainapps::Print::default()),
        Prompt => Box::new(crate::mainapps::Prompt::default()),
        Setup => Box::new(crate::mainapps::Setup::default()),
        Pif => Box::new(crate::mainapps::Pif::default()),
        Readme => Box::new(crate::write::Write::document(
            "README.WRI",
            crate::mainapps::README,
        )),
        Write => Box::new(crate::write::Write::default()),
        Cardfile => Box::new(crate::organizer::Cardfile::default()),
        Packager => Box::new(crate::organizer::Packager::default()),
        Recorder => Box::new(crate::organizer::Recorder::default()),
        Terminal => Box::new(match profile {
            Some(p) => crate::organizer::Terminal::with_settings(p.with_file_name("TERMINAL.INI")),
            None => crate::organizer::Terminal::default(),
        }),
        MediaPlayer => Box::new(crate::media::MediaPlayer::default()),
        SoundRecorder => Box::new(crate::media::SoundRecorder::default()),
        Help => Box::new(crate::help::Help::new(Kind::Help)),
        Kind::App(id) => crate::apps::create(id),
        Game(game) => game.create(profile),
    }
}

pub struct Window {
    pub kind: Kind,
    pub help_for: Option<Kind>,
    pub app: Box<dyn App>,
    pub normal: Rect,
    pub maxed: bool,
    pub icon: Option<Rect>,
    pub min_size: (i32, i32),
    pub revision: Option<crate::platform::fs::Metadata>,
}
impl Window {
    pub fn new(kind: Kind, app: Box<dyn App>, w: i32, h: i32) -> Self {
        // Program-specific CreateWindow dimensions, including non-client areas.
        let (x, y, width, height, mw, mh) = match kind {
            Manager => (68, 48, 512, 336, 360, 240),
            // HINIT.C starts WinHelp in the right two thirds of the display.
            Help => (w / 3, 2, w - w / 3 - 2, h - 4, 332, 194),
            // JANUS.C WinMain centers a 660 by 520 frame on larger displays.
            Browser | Webring => (
                (w - 660).max(0) / 2,
                (h - 520).max(0) / 2,
                w.min(660),
                h.min(520),
                468,
                321,
            ),
            Pi => (16, 32, 608, 406, 538, 361),
            Kind::Shareware => (40, 30, 560, 400, 488, 360),
            Calc => (154, 110, 261, 269, 261, 269),
            Notepad => (28, 22, 608, 386, 224, 156),
            Paint => (22, 22, 614, 386, 308, 262),
            Clock => (22, 22, 208, 226, 132, 152),
            Calendar => (28, 22, 427, 413, 332, 272),
            Charmap => (15, 34, 611, 213, 611, 213),
            Files => (0, 0, 640, 480, 328, 206),
            Control => (22, 22, 430, 240, 224, 152),
            Clipboard => (28, 22, 320, 240, 200, 120),
            Print => (22, 22, 614, 386, 313, 199),
            Setup => (126, 122, 387, 114, 387, 114),
            Pif => (12, 48, 455, 331, 455, 331),
            Prompt => (4, 22, 632, 421, 328, 196),
            Readme | Write => (28, 22, 608, 386, 328, 226),
            Cardfile => (28, 22, 430, 323, 300, 200),
            Terminal | Recorder => (22, 22, 614, 386, 300, 200),
            Packager => (22, 22, 501, 179, 350, 155),
            MediaPlayer => (22, 22, 398, 127, 398, 127),
            SoundRecorder => (22, 22, 317, 140, 317, 140),
            Kind::App(_) => {
                let (size, min, border) = match app.layout() {
                    Some(l) => (l.size, l.min, if l.resizable { 4 } else { 1 }),
                    None => ((320, 120), (120, 60), 4),
                };
                let dx = 2 * border;
                let dy = dx + CAPTION + if app.menus().is_empty() { 0 } else { MENU };
                (22, 22, size.0 + dx, size.1 + dy, min.0 + dx, min.1 + dy)
            }
            Game(game) => {
                let info = game.info();
                let r = info.window;
                (r.x, r.y, r.w, r.h, info.min.0, info.min.1)
            }
        };
        let (dx, dy) = if matches!(kind, Help | Browser) {
            (0, 0)
        } else {
            ((w - 640) / 2, (h - 480) / 2)
        };
        let revision = app
            .path()
            .and_then(|p| crate::platform::fs::symlink_metadata(p).ok());
        Self {
            kind,
            app,
            revision,
            help_for: None,
            normal: Rect::new(x + dx, y + dy, width, height),
            maxed: false,
            icon: None,
            min_size: (mw, mh),
        }
    }
    pub fn mark_revision(&mut self) {
        self.revision = self
            .app
            .path()
            .and_then(|p| crate::platform::fs::symlink_metadata(p).ok());
    }
    pub fn frame(&self, w: i32, h: i32) -> Frame {
        let fixed = matches!(
            self.kind,
            Calc | Setup | Charmap | MediaPlayer | SoundRecorder
        ) || matches!(self.kind, Game(game) if game.info().fixed)
            || self.app.layout().is_some_and(|l| !l.resizable);
        let mut f = Frame {
            show_max: !fixed && self.kind != Control,
            thick: !fixed,
            menu: !self.app.menus().is_empty(),
            bare: self.app.frameless(),
            maxed: self.maxed,
            ..Frame::standard(self.normal)
        };
        if self.maxed {
            let b = f.border();
            f.r = Rect::new(-b, -b, w + 2 * b, h + 2 * b);
        }
        f
    }
    pub fn aligned(&self) -> bool {
        matches!(
            self.kind,
            Manager | Notepad | Calendar | Write | Readme | Clipboard | Pif | Cardfile
        )
    }
    pub fn clamp(&mut self, w: i32, h: i32) {
        let r = &mut self.normal;
        r.w = r.w.clamp(self.min_size.0.min(w), w);
        r.h = r.h.clamp(self.min_size.1.min(h), h);
        r.x = r.x.clamp(0, w - r.w);
        r.y = r.y.clamp(0, h - r.h);
    }
    pub fn draw_icon(&self, c: &mut Canvas, slot: Rect, selected: bool) {
        let center = slot.x + slot.w / 2 + 2;
        crate::icons::draw(c, center - 16, slot.y + 2, self.kind);
        let name = self.app.title();
        let label = match self.kind {
            Manager if crate::control::brand_active() => "PlausibleOS",
            // An arbitrary page title can overflow the parked icon slot.
            Browser | Webring => "Janus Navigator",
            _ => name.trim_end(),
        };
        let f = Font::Normal;
        let top = slot.y + 36;
        let mut lines = vec![];
        let mut line = String::new();
        for word in label.split_whitespace() {
            if crate::control::wrap_icon_titles()
                && !line.is_empty()
                && f.width(&format!("{line} {word}")) > slot.w - 2
            {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ')
            }
            line.push_str(word);
        }
        if !line.is_empty() {
            lines.push(line)
        }
        // WMTITLE.C PositionIconTitle: paint the whole multiline label in one
        // highlight rectangle. Center the text independently on each line.
        let width = |i: usize| {
            f.width(&lines[i])
                + if i + 1 == lines.len() {
                    0
                } else {
                    f.advance(' ')
                }
        };
        let max_width = (0..lines.len()).map(width).max().unwrap_or(0);
        let bg = Rect::new(
            center - 2 - max_width / 2,
            top,
            max_width + 4,
            lines.len() as i32 * f.height(),
        );
        let fg = if selected {
            crate::control::system_color(14)
        } else {
            BLACK
        };
        if selected {
            c.fill(bg, crate::control::system_color(13))
        }
        for (i, line) in lines.iter().enumerate() {
            // PaintIconTitle insets the rectangle by one pixel on the left
            // and two on the right. CTLMGR.C TabText centers a wrapped
            // line with the separating space still in its advance.
            let x = bg.x + 1 + ((bg.w - 3 - width(i)) >> 1);
            c.text(x, top + i as i32 * f.height(), line, f, fg);
        }
    }
}

/// USER/DTTILE.C SetTiledRect, with original VGA defaults for granularity,
/// the caption step and the icon strip. WMCREATE.C only advances the count
/// when the caller actually requested CW_USEDEFAULT for the position.
pub(super) fn set_tiled_rect(win: &mut Window, stack: &mut i32, w: i32, h: i32) {
    let size_default = matches!(
        win.kind,
        Notepad | Write | Readme | Paint | Print | Recorder | Terminal
    );
    if !size_default
        && !matches!(
            win.kind,
            Clock
                | Control
                | Clipboard
                | Cardfile
                | Calendar
                | MediaPlayer
                | SoundRecorder
                | Packager
                | Kind::App(_)
        )
    {
        return;
    }
    if *stack * 22 > w / 3 || *stack * 22 > h / 3 {
        *stack = 0
    }
    let y = *stack * 22;
    let x = if matches!(
        win.kind,
        Notepad | Write | Readme | Clipboard | Cardfile | Calendar
    ) {
        ((y + 4 + 7) & !7) - 4
    } else {
        y
    };
    *stack += 1;
    win.normal.x = x;
    win.normal.y = y;
    if size_default {
        win.normal.w = (w - 4 - x).max(win.min_size.0);
        win.normal.h = (h - 72 - y).max(win.min_size.1);
    }
}
impl Window {
    pub fn bar(&self, f: Frame) -> Rect {
        let mut r = f.menubar();
        if self.app.mdi_maximized() {
            r.x += 19;
            r.w -= 38
        }
        r
    }
}
