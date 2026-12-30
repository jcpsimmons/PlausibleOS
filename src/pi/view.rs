//! PI.C FrameProc and ViewProc. Keep the original gutter strip, 16-pixel
//! rows, stacked Send/Stop controls and split status bar.
use super::*;
use crate::notepad::scroll::{Bar, Part};
use std::sync::LazyLock;
static GUTTER: LazyLock<Vec<Color>> = LazyLock::new(|| {
    image::load_from_memory(include_bytes!("../../assets/pi/PIGUT.BMP"))
        .unwrap()
        .to_rgb8()
        .pixels()
        .map(|p| u32::from_be_bytes([0, p[0], p[1], p[2]]))
        .collect()
});

pub(super) struct Layout {
    view: Rect,
    input: Rect,
    primary: Rect,
    pub(super) stop: Rect,
    provider: Rect,
    folder: Rect,
    status: Rect,
}
impl Layout {
    pub(super) fn new(r: Rect) -> Self {
        let at = |x, y, w, h| Rect::new(r.x + x, r.y + y, w, h);
        Self {
            view: at(7, 38, r.w - 14, r.h - 132),
            input: at(8, r.h - 74, r.w - 98, 23),
            primary: at(r.w - 82, r.h - 87, 74, 24),
            stop: at(r.w - 82, r.h - 59, 74, 24),
            provider: at(7, 6, 102, 25),
            folder: at(r.w - 117, 6, 110, 25),
            status: at(6, r.h - 25, r.w - 12, 20),
        }
    }
    // Separate Allow from Send so a second click never grants permission.
    pub(super) fn allow(&self) -> Rect {
        self.stop.offset(-84, 0)
    }
    fn rows(&self) -> usize {
        ((self.view.h - 4) / 16).max(1) as usize
    }
}

fn label(c: &mut Canvas, r: Rect, text: &str, font: Font, color: Color) {
    c.push_clip(r);
    c.text(r.x + 4, r.y + (r.h - font.height()) / 2, text, font, color);
    c.pop_clip();
}

type Row<'a> = (Speaker, bool, &'a str);
fn wrap<'a>(rows: &mut Vec<Row<'a>>, speaker: Speaker, text: &'a str, width: i32) {
    let mut first = true;
    for mut line in text.split('\n') {
        loop {
            let mut size = 0;
            let mut space = None;
            let mut end = line.len();
            for (i, ch) in line.char_indices() {
                size += Font::Normal.advance(ch);
                if size > width && i > 0 {
                    end = space.unwrap_or(i);
                    break;
                }
                if ch == ' ' {
                    space = Some(i + 1);
                }
            }
            rows.push((speaker, first, &line[..end]));
            first = false;
            if end == line.len() {
                break;
            }
            line = &line[end..];
        }
    }
}

impl Pi {
    fn review(&self) -> Option<String> {
        let req = self.pending.front()?;
        let root = self.folder.as_deref()?;
        let provider = &self.providers[self.active];
        let what = match req.call {
            Call::App(_) => "wants to work on an app from",
            _ => "requests file access in",
        };
        Some(format!(
            "{} {what} {}.\nThe result will go to {}.\n\n{}",
            provider.name,
            root.display(),
            provider.url,
            req.preview.as_deref()?
        ))
    }
    fn rows<'a>(&'a self, layout: &Layout, preview: Option<&'a str>) -> Vec<Row<'a>> {
        let mut rows = vec![];
        let width = layout.view.w - 56;
        if let Some(text) = preview {
            wrap(&mut rows, Speaker::Warning, text, width);
        } else {
            for (speaker, text) in &self.transcript {
                if !rows.is_empty() {
                    rows.push((Speaker::Pi, false, ""));
                }
                wrap(&mut rows, *speaker, text, width);
            }
        }
        rows
    }
    fn bar(&self, layout: &Layout, len: usize) -> Bar {
        let max = len.saturating_sub(layout.rows());
        let r = layout.view;
        Bar {
            rect: Rect::new(r.right() - 17, r.y, 17, r.h),
            vertical: true,
            max,
            position: if self.pending.is_empty() {
                max.saturating_sub(self.scroll)
            } else {
                self.scroll.min(max)
            },
        }
    }
    fn scroll_event(&mut self, e: &Event, l: &Layout) -> bool {
        match e {
            Event::Scroll(..)
            | Event::Key(Key::PageDown | Key::PageUp, _)
            | Event::Down(_, _, Mouse::Left, ..) => {}
            Event::Move(..) if self.drag.is_some() => {}
            _ => return false,
        }
        let bar = self.bar(l, self.rows(l, self.review().as_deref()).len());
        let page = l.rows() as i32 - 1;
        let delta = match *e {
            Event::Scroll(_, _, _, dy, _) => dy.saturating_neg(),
            Event::Key(Key::PageUp, _) => -page,
            Event::Key(Key::PageDown, _) => page,
            Event::Down(x, y, ..) if bar.rect.contains(x, y) => match bar.hit(bar.along(x, y)) {
                Part::Previous => -1,
                Part::Next => 1,
                Part::PageBack => -page,
                Part::PageForward => page,
                Part::Thumb(grab) => {
                    self.drag = Some(grab);
                    0
                }
            },
            Event::Move(x, y, _) => {
                bar.drag(bar.along(x, y), self.drag.unwrap()) as i32 - bar.position as i32
            }
            _ => return false,
        };
        let pos = bar
            .position
            .saturating_add_signed(delta as isize)
            .min(bar.max);
        self.scroll = if self.pending.is_empty() {
            bar.max - pos
        } else {
            pos
        };
        true
    }
    fn paint(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        let l = Layout::new(r);
        c.fill(r, GRAY);
        let review = self.review();
        let rows = self.rows(&l, review.as_deref());
        let bar = self.bar(&l, rows.len());
        let folder = self
            .folder
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("Chat only");
        let model = self
            .providers
            .get(self.active)
            .map(|p| format!("{}  /  {}", p.name, p.model))
            .unwrap_or_else(|| "No provider selected".into());
        let button = |c: &mut Canvas, rect, text, disabled| {
            c.button_with(
                rect,
                text,
                ButtonStyle {
                    disabled,
                    ..Default::default()
                },
            )
        };
        button(c, l.provider, "Providers...", self.busy());
        button(c, l.folder, "Workspace...", self.busy());
        label(
            c,
            Rect::new(
                l.provider.right() + 4,
                l.provider.y,
                l.folder.x - l.provider.right() - 8,
                25,
            ),
            &model,
            Font::System,
            BLACK,
        );
        c.fill(l.view, WHITE);
        c.frame(l.view, BLACK);
        c.push_clip(l.view.inset(1));
        for (i, &(who, first, line)) in rows.iter().skip(bar.position).take(l.rows()).enumerate() {
            let y = l.view.y + 3 + i as i32 * 16;
            let (idx, color) = match who {
                Speaker::Pi => (0, BLACK),
                Speaker::User => (1, NAVY),
                Speaker::Tool => (2, 0x008000),
                Speaker::Warning => (3, 0x800000),
            };
            if first {
                for j in 0..16 {
                    let start = j * 64 + idx * 16;
                    c.blit(
                        l.view.x + 6,
                        y + j as i32,
                        16,
                        1,
                        &GUTTER[start..start + 16],
                    );
                }
            }
            c.text(l.view.x + 30, y, line, Font::Normal, color);
        }
        c.pop_clip();
        crate::notepad::scrollbar(c, bar.rect, true, bar.position, bar.max);
        if review.is_some() {
            label(c, l.input, "Allow once? Esc stops Pi.", Font::System, BLACK);
            button(c, l.allow(), "Allow", false);
            button(c, l.stop, "Deny", false);
        } else {
            self.prompt
                .draw(c, l.input, active && self.settings.is_none(), now);
            button(c, l.primary, "Send", self.busy());
            button(c, l.stop, "Stop", !self.busy());
        }
        let mut status = l.status;
        status.w -= 166;
        let workspace = Rect::new(status.right() + 5, status.y, 161, status.h);
        for (rect, text) in [(status, self.status.as_str()), (workspace, folder)] {
            c.bevel(rect, true);
            label(c, rect, text, Font::Normal, BLACK);
        }
        if let Some(settings) = &self.settings {
            settings.draw(c, r);
        }
    }
}

impl App for Pi {
    fn inactive_title(&self) -> bool {
        self.settings.is_some()
    }
    fn title(&self) -> String {
        "Pi".into()
    }
    fn menus(&self) -> Vec<Menu> {
        let ready = self.settings.is_none() && !self.busy();
        let item = |label, cmd| Item::new(label, cmd).enabled(ready);
        vec![
            (
                "&File",
                vec![
                    item("&New Session", "new"),
                    item("&Save Transcript...", "save"),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Edit",
                vec![item("&Copy Transcript", "copy"), item("&Paste", "paste")],
            ),
            (
                "&Agent",
                vec![
                    Item::new("&Stop\tEsc", "stop").enabled(self.settings.is_none() && self.busy()),
                    Item::sep(),
                    item("&Choose Workspace...", "folder"),
                    item("Chat &Only", "chat").checked(self.folder.is_none()),
                ],
            ),
            ("&Model", vec![item("&Endpoint Settings...", "providers")]),
            ("&Help", vec![item("&About Pi...", "help")]),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        self.paint(c, r, active, now);
    }
    fn export(&self, _: &str, path: &Path) -> Result<(), String> {
        crate::kernel::write_file(path, self.transcript_text().as_bytes())
    }
    fn import(&mut self, op: &str, path: &Path) -> Result<(), String> {
        if op != "pi_workspace" || !crate::platform::fs::is_dir(path) || self.busy() {
            return Err("Choose a workspace folder.".into());
        }
        let folder = crate::platform::fs::canonicalize(path).map_err(|e| e.to_string())?;
        self.reset();
        self.folder = Some(folder);
        self.say(
            Speaker::Tool,
            "I'll ask before I touch a file or install an app.",
        );
        Ok(())
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Event::Tick(ms) = e {
            self.now = ms;
            self.poll();
            self.watch();
        }
        if matches!(e, Event::Command("exit")) {
            return Action::Close;
        }
        if self.settings.is_some() {
            return self.settings_event(e);
        }
        if matches!(e, Event::Tick(_)) {
            return Action::None;
        }
        let l = Layout::new(Rect::new(0, 0, w, h));
        if matches!(e, Event::Up(..) | Event::Blur) {
            self.drag = None;
        }
        if self.scroll_event(&e, &l) {
            return Action::None;
        }
        if self.busy() && matches!(e, Event::Key(Key::Escape, _) | Event::Command("stop")) {
            self.fail("Stopped.".into());
        } else if !self.pending.is_empty() {
            if let Event::Down(x, y, Mouse::Left, _, 1) = e {
                if l.allow().contains(x, y) {
                    return self.decide(true);
                } else if l.stop.contains(x, y) {
                    return self.decide(false);
                }
            }
        } else {
            match e {
                Event::Command("new") if !self.busy() => self.reset(),
                Event::Command("save") => return Action::Export("pi_transcript", "Pi.txt".into()),
                Event::Command("copy") => return Action::Copy(self.transcript_text()),
                Event::Command("paste") => return Action::Paste,
                Event::Command("folder") if !self.busy() => return Action::Import("pi_workspace"),
                Event::Command("chat") if !self.busy() => {
                    self.folder = None;
                    self.reset();
                }
                Event::Command("providers") if !self.busy() => self.configure(),
                Event::Command("help") => {
                    let help = concat!(
                        "Pi for PlausibleOS\n\n",
                        "Model > Endpoint Settings adds a provider.\n",
                        "Enter sends a message. Esc stops Pi.\n",
                        "Choose a workspace for file tools.\n",
                        "Then ask for an app, such as a dice roller."
                    );
                    return Action::Message("About Pi".into(), help.into());
                }
                Event::Key(Key::Enter, _) => self.send(),
                Event::Down(x, y, Mouse::Left, ..) if l.provider.contains(x, y) && !self.busy() => {
                    self.configure()
                }
                Event::Down(x, y, Mouse::Left, ..) if l.folder.contains(x, y) && !self.busy() => {
                    return Action::Import("pi_workspace");
                }
                Event::Down(x, y, Mouse::Left, ..) if l.primary.contains(x, y) => self.send(),
                Event::Down(x, y, Mouse::Left, ..) if l.stop.contains(x, y) && self.busy() => {
                    self.fail("Stopped.".into())
                }
                Event::Paste(t) => {
                    return self.prompt.event(
                        &Event::Paste(t.replace(['\n', '\r', '\t'], " ")),
                        l.input,
                        3900,
                        self.now,
                    );
                }
                _ => return self.prompt.event(&e, l.input, 3900, self.now),
            }
        }
        Action::None
    }
}
