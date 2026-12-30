//! Janus Navigator. JANUS.C Go/Step/Buttons, with a cancellable URL worker
//! in place of the serial modem. The SITE copy works when disconnected.
mod assets;
mod net;
mod page;
use crate::{
    api::*,
    gdi::*,
    notepad::{
        dialogs::Field,
        scroll::{Bar, Part},
    },
};
use page::Page;
#[cfg(not(target_family = "wasm"))]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::{cell::RefCell, sync::mpsc};
use url::Url;

fn home() -> Url {
    Url::parse("https://win.pdl.wtf/").unwrap()
}

pub(crate) fn external_url(raw: &str) -> Option<String> {
    if raw.chars().any(char::is_control) || raw.len() > 4096 || raw.contains('\\') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

struct Transfer {
    #[cfg(not(target_family = "wasm"))]
    cancel: Arc<AtomicBool>,
    #[cfg(target_family = "wasm")]
    _fetch: Option<crate::web::Fetch>,
    rx: mpsc::Receiver<Result<(Url, String), String>>,
}
#[cfg(target_family = "wasm")]
impl Transfer {
    fn start(url: Url) -> Self {
        let (tx, rx) = mpsc::channel();
        let failed = tx.clone();
        let fetch = net::start(&url, move |result| drop(tx.send(result)))
            .map_err(|e| drop(failed.send(Err(e))))
            .ok();
        Self { _fetch: fetch, rx }
    }
}
#[cfg(not(target_family = "wasm"))]
impl Transfer {
    fn start(url: Url) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(net::fetch(&url, &flag));
        });
        Self { cancel, rx }
    }
}
#[cfg(not(target_family = "wasm"))]
impl Drop for Transfer {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

const TOOLS: [&str; 5] = ["back", "forward", "home", "reload", "stop"];
const SITES: [(&str, &str); 13] = [
    ("&YouTube", "YT.HTM"),
    ("&X", "X.HTM"),
    ("&drjoshcsimmons.com", "HOME.HTM"),
    ("&Newsletter", "NEWS.HTM"),
    ("&GitHub", "GITHUB.HTM"),
    ("&LinkedIn", "LINKEDIN.HTM"),
    ("&Patreon", "PATREON.HTM"),
    ("Plausible Deniability La&bs", "PDL.HTM"),
    ("B&asedBench", "BASED.HTM"),
    ("&meshmog", "MESHMOG.HTM"),
    ("pane&mog", "PANEMOG.HTM"),
    ("&skrrt", "SKRRT.HTM"),
    ("Showreel &95", "SHOWREEL.HTM"),
];

pub struct Browser {
    live: bool,
    job: Option<Transfer>,
    history: Vec<Url>,
    at: usize,
    address: Field,
    focused: bool,
    html: String,
    layout: RefCell<(i32, Page)>,
    scroll: usize,
    grab: Option<i32>,
    hover: String,
    status: String,
    offline: bool,
    now: u64,
}
impl Browser {
    pub fn new(live: bool) -> Self {
        let mut b = Self {
            live,
            job: None,
            history: vec![home()],
            at: 0,
            address: Field::default(),
            focused: false,
            html: String::new(),
            layout: RefCell::default(),
            scroll: 0,
            grab: None,
            hover: String::new(),
            status: String::new(),
            offline: true,
            now: 0,
        };
        b.load();
        b
    }
    fn url(&self) -> &Url {
        &self.history[self.at]
    }
    fn set_html(&mut self, html: String, offline: bool) {
        self.html = html;
        self.offline = offline;
        *self.layout.get_mut() = (0, Page::default());
        self.scroll = 0;
        self.hover.clear();
        self.grab = None;
    }
    fn load(&mut self) {
        self.focused = false;
        self.job = None;
        let url = self.url().clone();
        self.address.set_text(url.as_str());
        let local = assets::local(&url);
        self.set_html(local.unwrap_or_default().to_owned(), local.is_some());
        if self.live {
            self.job = Some(Transfer::start(url));
            self.status = "Connecting...".into();
        } else {
            self.status = if local.is_some() {
                "Done"
            } else {
                "Network disabled"
            }
            .into();
        }
    }
    fn poll(&mut self) {
        let Some(job) = &self.job else {
            return;
        };
        let result = match job.rx.try_recv() {
            Ok(res) => res,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err("Connection interrupted.".into()),
        };
        self.job = None;
        match result {
            Ok((url, html)) => {
                let same = assets::local(&url).is_some_and(|s| s == html);
                if !self.focused {
                    self.address.set_text(url.as_str());
                }
                self.history[self.at] = url;
                if !same {
                    self.set_html(html, false);
                }
                self.offline = false;
                self.status = "Done".into();
            }
            Err(msg) => {
                self.status = if self.offline {
                    format!("Using saved page. {msg}")
                } else {
                    msg
                }
            }
        }
    }
    fn go(&mut self, raw: &str) {
        match net::address(raw) {
            Err(msg) => self.status = msg,
            Ok(url) => {
                if &url != self.url() {
                    self.history.truncate(self.at + 1);
                    self.history.push(url);
                    if self.history.len() > 64 {
                        self.history.remove(0);
                    }
                    self.at = self.history.len() - 1;
                }
                self.load();
            }
        }
    }
    fn enabled(&self, index: usize) -> bool {
        match index {
            0 => self.at > 0,
            1 => self.at + 1 < self.history.len(),
            4 => self.job.is_some(),
            _ => true,
        }
    }
    fn command(&mut self, cmd: &str) -> Action {
        match cmd {
            "location" => {
                self.focused = true;
                self.address.select_all();
            }
            "back" if self.enabled(0) => {
                self.at -= 1;
                self.load();
            }
            "forward" if self.enabled(1) => {
                self.at += 1;
                self.load();
            }
            "home" => self.go(home().as_str()),
            "reload" => self.load(),
            "stop" => {
                self.focused = false;
                self.job = None;
                self.status = "Stopped".into();
                self.address.set_text(self.history[self.at].as_str());
            }
            "external" => return Action::Browse(self.url().to_string()),
            "copy" => return Action::Copy(self.url().to_string()),
            "exit" => return Action::Close,
            "help" => {
                let help = concat!(
                    "Ctrl+L opens a location. F5 reloads.\n",
                    "Use HTTPS for simple HTML pages.\n",
                    "Janus displays the bundled site images.\n",
                    "Use File > Open in Mac Browser for\n",
                    "modern sites and scripts."
                );
                return Action::Message("Janus Navigator".into(), help.into());
            }
            name if SITES.iter().any(|(_, href)| *href == name) => {
                self.go(home().join(name).unwrap().as_str())
            }
            _ => {}
        }
        Action::None
    }
    fn field(w: i32) -> Rect {
        Rect::new(232, 9, w - 278, 22)
    }
    fn content(w: i32, h: i32) -> Rect {
        Rect::new(1, 41, w - 18, h - 64)
    }
    fn bar(&self, w: i32, h: i32) -> Bar {
        let r = Self::content(w, h);
        let mut layout = self.layout.borrow_mut();
        if layout.0 != r.w {
            *layout = (r.w, Page::parse(self.url(), &self.html, r.w));
        }
        let max = (layout.1.height - r.h).max(0) as usize;
        Bar {
            rect: Rect::new(r.right(), r.y - 1, 17, r.h + 2),
            vertical: true,
            position: self.scroll.min(max),
            max,
        }
    }
    fn link(&self, x: i32, y: i32, bar: Bar) -> Option<Url> {
        let rect = Rect::new(1, 41, bar.rect.x - 1, bar.rect.h - 2);
        if !rect.contains(x, y) {
            return None;
        }
        self.layout
            .borrow()
            .1
            .link(x - rect.x, y - rect.y + bar.position as i32)
            .cloned()
    }
    fn toolbar(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        let strip = |c: &mut Canvas, src: &Canvas, x: i32, y: i32, s: Rect| {
            for j in 0..s.h {
                let start = ((s.y + j) * src.w + s.x) as usize;
                c.blit(x, y + j, s.w, 1, &src.pixels[start..start + s.w as usize]);
            }
        };
        c.bevel(Rect::new(r.x, r.y, r.w, 40), false);
        for i in 0..5 {
            let button = Rect::new(r.x + 4 + i * 34, r.y + 4, 34, 32);
            c.frame(button, BLACK);
            c.bevel(button.inset(1), false);
            strip(
                c,
                &assets::TOOLS,
                button.x + 5,
                button.y + 5,
                Rect::new(
                    i * 24,
                    if self.enabled(i as usize) { 0 } else { 22 },
                    24,
                    22,
                ),
            );
        }
        c.text(r.x + 182, r.y + 13, "Location:", Font::Normal, BLACK);
        self.address.draw(
            c,
            Self::field(r.w).offset(r.x, r.y),
            self.focused && active,
            now,
        );
        let frame = if self.job.is_some() {
            ((now / 160) % 8) as i32
        } else {
            0
        };
        c.bevel(Rect::new(r.right() - 38, r.y + 3, 34, 34), true);
        strip(
            c,
            &assets::THROB,
            r.right() - 37,
            r.y + 4,
            Rect::new(frame * 32, 0, 32, 32),
        );
    }
}

impl App for Browser {
    fn title(&self) -> String {
        let layout = self.layout.borrow();
        if layout.1.title.is_empty() {
            "Janus Navigator".into()
        } else {
            format!("Janus Navigator - {}", layout.1.title)
        }
    }
    fn menus(&self) -> Vec<Menu> {
        vec![
            (
                "&File",
                vec![
                    Item::new("Open &Location...\tCtrl+L", "location"),
                    Item::new(crate::platform::words::OPEN_EXTERNAL, "external"),
                    Item::new("&Copy Address", "copy"),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Navigate",
                vec![
                    Item::new("&Back\tAlt+Left", "back").enabled(self.enabled(0)),
                    Item::new("&Forward\tAlt+Right", "forward").enabled(self.enabled(1)),
                    Item::new("&Home\tAlt+Home", "home"),
                    Item::sep(),
                    Item::new("&Reload\tF5", "reload"),
                    Item::new("&Stop\tEsc", "stop").enabled(self.enabled(4)),
                ],
            ),
            (
                "&Dr. J",
                SITES
                    .iter()
                    .map(|(name, cmd)| Item::new(name, cmd))
                    .collect(),
            ),
            ("&Help", vec![Item::new("&About Janus Navigator", "help")]),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        c.fill(r, GRAY);
        self.toolbar(c, r, active, now);
        let bar = self.bar(r.w, r.h);
        let content = Self::content(r.w, r.h).offset(r.x, r.y);
        c.frame(content.inset(-1), BLACK);
        self.layout.borrow().1.draw(c, content, bar.position as i32);
        crate::notepad::scrollbar(c, bar.rect.offset(r.x, r.y), true, bar.position, bar.max);
        let status = Rect::new(r.x + 4, r.bottom() - 19, r.w - 100, 17);
        c.bevel(status, true);
        c.push_clip(status.inset(1));
        c.text(
            status.x + 4,
            status.y + 2,
            if self.hover.is_empty() {
                &self.status
            } else {
                &self.hover
            },
            Font::Normal,
            BLACK,
        );
        c.pop_clip();
        let mode = Rect::new(r.right() - 92, status.y, 88, 17);
        c.bevel(mode, true);
        let (label, color) = if self.job.is_some() {
            ("loading", 0xffff00)
        } else if self.offline {
            ("offline copy", 0xffff00)
        } else if self.html.is_empty() {
            ("offline", DARK)
        } else {
            ("on line", 0x00ff00)
        };
        let led = Rect::new(mode.x + 5, mode.y + 4, 9, 9);
        c.fill(led, color);
        c.frame(led, BLACK);
        c.text(mode.x + 18, mode.y + 2, label, Font::Normal, BLACK);
    }
    fn cursor(&self, x: i32, y: i32) -> Cursor {
        if (9..31).contains(&y) && x >= 232 {
            Cursor::Text
        } else if !self.hover.is_empty() {
            Cursor::Hand
        } else {
            Cursor::Arrow
        }
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Event::Tick(now) = e {
            self.now = now;
            self.poll();
            return Action::None;
        }
        let bar = self.bar(w, h);
        let field = Self::field(w);
        let page = (bar.rect.h - 20).max(16);
        let delta = match e {
            Event::Command(cmd) => return self.command(cmd),
            Event::Key(Key::Char('l'), m) if m.shortcut() => return self.command("location"),
            Event::Key(Key::F(6) | Key::Tab, _) => return self.command("location"),
            Event::Key(Key::Char('r'), m) if m.shortcut() => return self.command("reload"),
            Event::Key(Key::F(5), _) => return self.command("reload"),
            Event::Key(Key::Escape, _) => return self.command("stop"),
            Event::Key(Key::Left, m) if m.alt => return self.command("back"),
            Event::Key(Key::Right, m) if m.alt => return self.command("forward"),
            Event::Key(Key::Home, m) if m.alt => return self.command("home"),
            Event::Key(Key::Enter, _) if self.focused => {
                let raw = self.address.text().to_owned();
                self.go(&raw);
                return Action::None;
            }
            Event::Down(x, y, Mouse::Left, ..) => {
                self.focused = field.contains(x, y);
                if self.focused {
                    return self.address.event(&e, field, 2048, self.now);
                }
                if (4..36).contains(&y) && (4..174).contains(&x) {
                    let idx = ((x - 4) / 34) as usize;
                    if self.enabled(idx) {
                        return self.command(TOOLS[idx]);
                    }
                    return Action::None;
                }
                if bar.rect.contains(x, y) {
                    match bar.hit(bar.along(x, y)) {
                        Part::Previous => -16,
                        Part::Next => 16,
                        Part::PageBack => -page,
                        Part::PageForward => page,
                        Part::Thumb(n) => {
                            self.grab = Some(n);
                            0
                        }
                    }
                } else if let Some(link) = self.link(x, y, bar) {
                    if let Some(raw) = external_url(link.as_str()) {
                        if link.origin() != self.url().origin() {
                            return Action::Browse(raw);
                        }
                        self.go(&raw);
                    } else {
                        self.status = "Only web links are supported.".into();
                    }
                    return Action::None;
                } else {
                    0
                }
            }
            Event::Up(..) | Event::Blur => {
                self.grab = None;
                return self.address.event(&e, field, 2048, self.now);
            }
            Event::Move(x, y, _) if self.grab.is_some() => {
                bar.drag(bar.along(x, y), self.grab.unwrap()) as i32 - bar.position as i32
            }
            Event::Move(x, y, _) => {
                self.hover = self.link(x, y, bar).map(String::from).unwrap_or_default();
                return self.address.event(&e, field, 2048, self.now);
            }
            Event::Scroll(_, _, _, dy, _) => dy.saturating_mul(-16),
            _ if self.focused => return self.address.event(&e, field, 2048, self.now),
            Event::Key(Key::Backspace, _) => return self.command("back"),
            Event::Key(Key::PageDown | Key::Space, _) => page,
            Event::Key(Key::PageUp, _) => -page,
            Event::Key(Key::Down, _) => 16,
            Event::Key(Key::Up, _) => -16,
            Event::Key(Key::Home, _) => -(bar.position as i32),
            Event::Key(Key::End, _) => bar.max as i32,
            _ => 0,
        };
        self.scroll = bar
            .position
            .saturating_add_signed(delta as isize)
            .min(bar.max);
        self.hover.clear();
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(b: &mut Browser, k: Key) {
        b.event(Event::Key(k, Mods::default()), 632, 434);
    }

    #[test]
    fn site_history_location_and_clickable_links() {
        let mut b = Browser::new(false);
        let mut c = Canvas::new(632, 434);
        b.draw(&mut c, Rect::new(0, 0, 632, 434), true, 0);
        assert!(b.title().contains("Dr. Josh C. Simmons"));
        assert!(b.offline && b.job.is_none());
        let bar = b.bar(632, 434);
        assert!(bar.max > 0);
        let (x, y) = (41..400)
            .flat_map(|y| (1..615).step_by(2).map(move |x| (x, y)))
            .find(|&(x, y)| b.link(x, y, bar).is_some_and(|u| u.path() == "/YT.HTM"))
            .unwrap();
        b.event(Event::Down(x, y, Mouse::Left, Mods::default(), 1), 632, 434);
        assert_eq!(b.url().path(), "/YT.HTM");
        assert!(b.offline && b.job.is_none());
        b.command("back");
        assert_eq!(b.url(), &home());
        key(&mut b, Key::PageDown);
        assert!(b.scroll > 0);
        b.command("forward");
        assert_eq!(b.url().path(), "/YT.HTM");
        b.command("location");
        b.event(Event::Paste("https://win.pdl.wtf/PDL.HTM".into()), 632, 434);
        key(&mut b, Key::Enter);
        assert_eq!(b.url().path(), "/PDL.HTM");
        b.command("back");
        b.command("home");
        assert!(!b.enabled(1));
        assert_eq!(b.url(), &home());
    }

    #[test]
    fn every_dr_j_menu_page_is_bundled_and_external_handoff_is_explicit() {
        let mut b = Browser::new(false);
        for (_, cmd) in SITES {
            assert!(matches!(b.command(cmd), Action::None));
            assert!(b.offline && !b.html.is_empty());
            b.bar(460, 275);
            assert!(b.layout.borrow().1.height > 80);
        }
        assert!(matches!(b.command("external"), Action::Browse(_)));
        for u in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "mailto:user@example.com",
            "ftp://example.com",
            "//example.com",
            "https://user@evil.com",
        ] {
            assert_eq!(external_url(u), None);
        }
    }
}
