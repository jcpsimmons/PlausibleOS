//! TERMINAL.EXE. The screen follows MODEMINP.C. In place of the serial port,
//! Phone, Dial opens one TCP call to a bulletin board. Nothing the remote
//! system sends can reach the clipboard, a file or another program.
use super::*;
use crate::{
    mainapps::oem::to_oem,
    notepad::scroll::{Bar, Part},
};
mod address;
#[cfg_attr(target_family = "wasm", path = "terminal/net_off.rs")]
pub mod net;
mod phone;
mod screen;
// A browser tab keeps the types and never receives a byte.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
mod telnet;
pub use phone::PDL_NET;
use phone::{Book, Dialog, Outcome};
use screen::{Cell, HEIGHT, Screen, WIDTH};
use telnet::Signal;

/// Screen bytes accepted in one tick, so a fast sender cannot hold the desktop.
const TICK_BYTES: usize = 32 * 1024;
/// Milliseconds before an unanswered call is dropped.
const TIMEOUT: u64 = 30_000;
/// Message boxes from one call appear at most this often.
const BOX_INTERVAL: u64 = 10_000;
const PASTE_LIMIT: usize = 16 * 1024;

/// The sixteen text colors in the PlausibleOS Dark palette.
const COLORS: [Color; 16] = [
    0x080f15, 0xc8524a, 0x4fae83, 0xc99a3c, 0x3f6fc4, 0xa65a9e, 0x4fa093, 0xb7ccc7, 0x4a5f6b,
    0xf57760, 0x6ddca8, 0xffcb56, 0x649fff, 0xef82ab, 0x82e6c2, 0xf2fffb,
];
/// 256 characters of 13 rows. See assets/pdl/source/oem.py.
const FACE: &str = "fonts/oem7x13.bin";

struct Call {
    link: net::Link,
    name: String,
    started: u64,
    connected: bool,
    secure: bool,
    remote_echo: bool,
}

#[derive(Default)]
pub struct Terminal {
    screen: Screen,
    top: usize,
    left: usize,
    local: Local,
    selected: bool,
    drag: Option<(bool, i32)>,
    path: Option<PathBuf>,
    book: Book,
    dialog: Option<Dialog>,
    call: Option<Call>,
    now: u64,
    boxed: Option<u64>,
    stale: bool,
    /// Remote bytes accepted in the last tick.
    #[cfg(test)]
    taken: usize,
}
/// Settings that apply with no call in progress.
struct Local {
    echo: bool,
    crlf: bool,
}
impl Default for Local {
    fn default() -> Self {
        Self {
            echo: true,
            crlf: true,
        }
    }
}
impl Terminal {
    /// Keep the phone book in a profile. Headless instances do no file I/O.
    pub fn with_settings(path: PathBuf) -> Self {
        Self {
            book: Book::with_settings(path),
            ..Self::default()
        }
    }
    fn text(&self) -> String {
        self.screen.text()
    }
    /// Character cell in pixels. Online text doubles when the window has room
    /// for the whole page at that size.
    fn cell(&self, r: Rect) -> (i32, i32) {
        if self.screen.oem {
            let fit = ((r.w - 17) / (7 * WIDTH as i32)).min((r.h - 17) / (13 * HEIGHT as i32));
            let scale = fit.clamp(1, 4);
            (7 * scale, 13 * scale)
        } else {
            (8, 15)
        }
    }
    /// Rows on view. A page of a call always starts at the top of the window,
    /// so taller windows leave room below it.
    fn lines(&self, h: i32, ch: i32) -> usize {
        let fit = ((h - 17) / ch).max(1) as usize;
        if self.screen.oem {
            fit.min(HEIGHT)
        } else {
            fit
        }
    }
    fn bars(&self, r: Rect) -> [Bar; 2] {
        let (cw, ch) = self.cell(r);
        let max_y = self.screen.rows.len().saturating_sub(self.lines(r.h, ch));
        let max_x = WIDTH.saturating_sub(((r.w - 17) / cw).max(1) as usize);
        [
            Bar {
                rect: Rect::new(r.x, r.bottom() - 17, r.w - 16, 17),
                vertical: false,
                position: self.left.min(max_x),
                max: max_x,
            },
            Bar {
                rect: Rect::new(r.right() - 17, r.y, 17, r.h - 16),
                vertical: true,
                position: self.top.min(max_y),
                max: max_y,
            },
        ]
    }
    fn scroll(&mut self, bar: Bar, part: Part, at: i32) {
        let page = (if bar.vertical {
            bar.rect.h / 15
        } else {
            bar.rect.w / 8
        })
        .max(1) as usize;
        let value = match part {
            Part::Previous => bar.position.saturating_sub(1),
            Part::Next => bar.position + 1,
            Part::PageBack => bar.position.saturating_sub(page),
            Part::PageForward => bar.position + page,
            Part::Thumb(n) => {
                self.drag = Some((bar.vertical, n));
                bar.drag(at, n)
            }
        }
        .min(bar.max);
        if bar.vertical {
            self.top = value
        } else {
            self.left = value
        }
    }
    fn clear(&mut self) {
        self.screen.clear();
        self.selected = false;
        self.left = 0;
        self.top = 0;
        self.drag = None;
    }
    fn encode(&self, text: &str) -> Result<Vec<u8>, String> {
        if self.screen.oem {
            Ok(text.chars().map(|c| to_oem(c).unwrap_or(b'?')).collect())
        } else {
            ansi(text)
        }
    }

    fn dial(&mut self) {
        let entry = self.book.entry();
        let address = match net::Address::parse(&entry.dial) {
            Ok(a) => a,
            Err(e) => return self.note(&e),
        };
        let name = entry.name.clone();
        self.path = None;
        self.screen.oem = true;
        self.clear();
        self.note(&format!("Dialing {}:{}...", address.host, address.port));
        crate::sound::play(crate::sound::Cue::Dial);
        self.call = Some(Call {
            link: net::Link::dial(address, net::Trust::default()),
            name,
            started: self.now,
            connected: false,
            secure: false,
            remote_echo: false,
        });
    }
    fn hang_up(&mut self, why: &str) {
        if self.call.take().is_some() {
            crate::sound::play(crate::sound::Cue::HangUp);
            self.note(why);
            self.note("NO CARRIER");
        }
    }
    /// A line from Terminal itself, after any colors or partial sequence the
    /// remote system left behind.
    fn note(&mut self, text: &str) {
        let line: Vec<u8> = text.chars().map(|c| to_oem(c).unwrap_or(b'?')).collect();
        self.screen.restore();
        if self.screen.x > 0 {
            self.screen.feed(b"\r\n")
        }
        self.screen.feed(b"\x1b[1;36m");
        self.screen.feed(&line);
        self.screen.feed(b"\x1b[0m\r\n");
        self.top = usize::MAX;
        self.stale = true;
    }
    fn send(&mut self, bytes: &[u8]) {
        let Some(call) = self.call.as_ref().filter(|c| c.connected) else {
            return;
        };
        let echo = self.local.echo && !call.remote_echo;
        for part in bytes.chunks(net::CHUNK) {
            if !call.link.send(part) {
                return;
            }
        }
        if echo {
            for &b in bytes {
                self.screen.feed(if b == b'\r' {
                    b"\r\n"
                } else {
                    std::slice::from_ref(&b)
                })
            }
            self.stale = true;
        }
        self.top = usize::MAX;
    }
    fn poll(&mut self, w: i32, h: i32) -> Action {
        let bar = self.bars(Rect::new(0, 0, w, h))[1];
        let follow = bar.position == bar.max;
        let mut budget = TICK_BYTES;
        #[cfg(test)]
        {
            self.taken = 0
        }
        while budget > 0
            && let Some(call) = &mut self.call
        {
            let Some(event) = call.link.poll() else {
                if !call.connected && self.now.saturating_sub(call.started) > TIMEOUT {
                    self.hang_up("No answer.")
                }
                break;
            };
            self.stale = true;
            match event {
                net::Event::Connected { secure } => {
                    crate::sound::play(crate::sound::Cue::Connect);
                    call.connected = true;
                    call.secure = secure;
                    self.note(if secure {
                        "CONNECT, encrypted"
                    } else {
                        "CONNECT, not encrypted"
                    });
                }
                net::Event::Data(bytes) => {
                    budget = budget.saturating_sub(bytes.len());
                    #[cfg(test)]
                    {
                        self.taken += bytes.len()
                    }
                    self.selected = false;
                    self.screen.feed(&bytes);
                    let reply = std::mem::take(&mut self.screen.reply);
                    call.link.send(&reply);
                    if follow {
                        self.top = usize::MAX
                    }
                }
                net::Event::Signal(Signal::Echo(on)) => call.remote_echo = on,
                net::Event::Signal(Signal::Notice { from, text }) => {
                    let due = self
                        .boxed
                        .is_none_or(|t| self.now.saturating_sub(t) >= BOX_INTERVAL);
                    if self.book.boxes && due {
                        self.boxed = Some(self.now);
                        let body = format!("Message from {from} on {}:\n\n{text}", call.name);
                        return Action::Message("Net Send".into(), body);
                    }
                    self.note(&format!("Message from {from}: {text}"));
                }
                net::Event::Closed(why) => self.hang_up(&why),
            }
        }
        Action::None
    }
    fn dialog_event(&mut self, e: Event) -> Action {
        let Some(dialog) = &mut self.dialog else {
            return Action::None;
        };
        match dialog.event(&mut self.book, e) {
            Outcome::None => {}
            Outcome::Action(a) => return a,
            Outcome::Cancel => self.dialog = None,
            Outcome::Dial => {
                self.dialog = None;
                self.dial()
            }
        }
        Action::None
    }
    /// Keys during a call. Command keeps the Mac shortcuts and Control goes to
    /// the other system.
    fn online_key(&mut self, k: Key, m: Mods) {
        let bytes: &[u8] = match k {
            Key::Char(c) if m.ctrl && c.is_ascii_alphabetic() => {
                &[c.to_ascii_lowercase() as u8 & 0x1f]
            }
            Key::Enter => b"\r",
            Key::Backspace => b"\x08",
            Key::Delete => b"\x7f",
            Key::Tab => b"\t",
            Key::Escape => b"\x1b",
            Key::Left => b"\x1b[D",
            Key::Right => b"\x1b[C",
            Key::Up => b"\x1b[A",
            Key::Down => b"\x1b[B",
            Key::Home => b"\x1b[H",
            Key::End => b"\x1b[F",
            _ => return,
        };
        self.send(bytes)
    }
    fn draw_online(&self, c: &mut Canvas, r: Rect, area: Rect, bars: &[Bar; 2], cursor: bool) {
        let (cw, ch) = self.cell(r);
        let scale = cw / 7;
        let face = crate::assets::current().bytes(FACE);
        c.fill(area, COLORS[0]);
        let x0 = r.x - bars[0].position as i32 * cw;
        for (i, row) in self.screen.rows.iter().enumerate().skip(bars[1].position) {
            let y = r.y + ch * (i - bars[1].position) as i32;
            if y >= area.bottom() {
                break;
            }
            for (j, &Cell { ch: code, attr }) in row.iter().enumerate() {
                let x = x0 + j as i32 * cw;
                let (mut ink, mut paper) = (attr & 15, attr >> 4);
                if self.selected {
                    (ink, paper) = (0, 14)
                }
                if paper != 0 {
                    c.fill(Rect::new(x, y, cw, ch), COLORS[paper as usize])
                }
                let glyph = &face[code as usize * 13..][..13];
                for (dy, &bits) in glyph.iter().enumerate() {
                    let mut bits = bits;
                    while bits != 0 {
                        let dx = bits.leading_zeros() as i32;
                        bits &= !(0x80 >> dx);
                        let (px, py) = (x + dx * scale, y + dy as i32 * scale);
                        if scale == 1 {
                            c.pixel(px, py, COLORS[ink as usize])
                        } else {
                            c.fill(Rect::new(px, py, scale, scale), COLORS[ink as usize])
                        }
                    }
                }
            }
            if cursor && self.screen.cursor && i == self.screen.current() {
                let x = x0 + self.screen.x as i32 * cw;
                c.fill(Rect::new(x, y + ch - 2 * scale, cw, 2 * scale), COLORS[14])
            }
        }
        c.preserve_rgb(area);
    }
}
impl App for Terminal {
    fn title(&self) -> String {
        match &self.call {
            Some(call) => format!("Terminal - {}", call.name),
            None => caption("Terminal", self.path.as_deref()),
        }
    }
    fn extensions(&self) -> Vec<&'static str> {
        vec!["txt", "log", "ans"]
    }
    fn load(&mut self, p: &Path) -> Result<(), String> {
        let mut text = read_file(p, 4 * 1024 * 1024)?;
        self.call = None;
        // ANSI art uses the DOS character set. Ctrl+Z ends the picture and
        // starts an optional description record.
        self.screen.oem = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ans"));
        if self.screen.oem
            && let Some(end) = text.iter().position(|&b| b == 26)
        {
            text.truncate(end)
        }
        self.clear();
        self.path = Some(p.into());
        // The View Text File command accepts native LF as well as DOS CRLF.
        for line in text.split_inclusive(|&b| b == b'\n') {
            self.screen.feed(line);
            if line.ends_with(b"\n") {
                self.screen.x = 0
            }
        }
        self.screen.reply.clear();
        self.top = self.screen.rows.len() - HEIGHT;
        Ok(())
    }
    fn export(&self, _: &str, p: &Path) -> Result<(), String> {
        write_file(p, &self.encode(&self.text())?)
    }
    fn new_document(&mut self) {
        *self = Self {
            book: std::mem::take(&mut self.book),
            now: self.now,
            boxed: self.boxed,
            ..Self::default()
        }
    }
    fn needs_paint(&self) -> bool {
        self.stale
    }
    fn inactive_title(&self) -> bool {
        self.dialog.is_some()
    }
    fn overlay(&self, c: &mut Canvas, r: Rect, _: u64) {
        if let Some(d) = &self.dialog {
            d.draw(&self.book, c, r)
        }
    }
    fn overlay_hit(&self, x: i32, y: i32) -> bool {
        self.dialog.as_ref().is_some_and(|d| d.contains(x, y))
    }
    fn menus(&self) -> Vec<Menu> {
        let ready = self.dialog.is_none();
        let offline = ready && self.call.is_none();
        let status = match &self.call {
            None => "Offline",
            Some(c) if !c.connected => "Dialing",
            Some(c) if c.secure => "Connected, encrypted",
            Some(_) => "Connected, not encrypted",
        };
        vec![
            (
                "&File",
                vec![
                    Item::new("&New", "new"),
                    Item::new("&Open Text...", "open").enabled(offline),
                    Item::new("Save &Buffer...", "export"),
                    Item::sep(),
                    Item::new("E&xit", "close"),
                ],
            ),
            (
                "&Edit",
                vec![
                    Item::new("&Copy\tCtrl+C", "copy"),
                    Item::new("&Paste\tCtrl+V", "paste"),
                    Item::new("Select &All", "all"),
                    Item::sep(),
                    Item::new("Cl&ear Buffer", "clear"),
                ],
            ),
            (
                "&Settings",
                vec![
                    Item::new("Phone &Number...", "number").enabled(offline),
                    Item::new("&Message Boxes", "boxes").checked(self.book.boxes),
                    Item::sep(),
                    Item::new("&Local Echo", "echo").checked(self.local.echo),
                    Item::new("Line &Wrap", "wrap").checked(self.screen.wrap),
                    Item::new("&Append LF to Enter", "crlf").checked(self.local.crlf),
                    Item::sep(),
                    Item::new("&TTY", "tty").checked(!self.screen.vt),
                    Item::new("&VT100 (ANSI)", "vt").checked(self.screen.vt),
                ],
            ),
            (
                "&Phone",
                vec![
                    Item::new("&Dial", "dial").enabled(offline),
                    Item::new("&Hangup", "hangup").enabled(ready && self.call.is_some()),
                    Item::sep(),
                    Item::new(status, "").enabled(false),
                ],
            ),
            (
                "&Transfers",
                vec![Item::new("&View Text File...", "open").enabled(offline)],
            ),
            help("&About Terminal..."),
        ]
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Event::Tick(ms) = e {
            self.now = ms;
            self.stale = false;
            if let Some(d) = &mut self.dialog {
                d.tick(ms)
            }
            return self.poll(w, h);
        }
        if self.dialog.is_some() && !matches!(e, Event::Command("close")) {
            return self.dialog_event(e);
        }
        let online = self.call.is_some();
        let bars = self.bars(Rect::new(0, 0, w, h));
        let (cw, ch) = self.cell(Rect::new(0, 0, w, h));
        match e {
            Event::Key(k @ Key::Char(_), m) if online && m.ctrl && !m.cmd => self.online_key(k, m),
            Event::Key(k, m) if m.shortcut() => {
                return self.event(Event::Command(shortcut(k)), w, h);
            }
            Event::Command(s) => match s {
                "save" | "export" => return Action::Export("buffer", "Terminal.txt".into()),
                "open" if online => {}
                "number" if !online => self.dialog = Some(Dialog::new(&self.book, w, h)),
                "dial" if !online => self.dial(),
                "hangup" => self.hang_up("Call ended."),
                "boxes" => {
                    self.book.boxes = !self.book.boxes;
                    if let Err(e) = self.book.save() {
                        return Action::Message("Terminal".into(), e);
                    }
                }
                "echo" => self.local.echo = !self.local.echo,
                "wrap" => self.screen.wrap = !self.screen.wrap,
                "crlf" => self.local.crlf = !self.local.crlf,
                "vt" | "tty" => {
                    self.screen.vt = s == "vt";
                    self.screen.resync()
                }
                "clear" => self.clear(),
                "all" => self.selected = true,
                "copy" => return Action::Copy(self.text()),
                _ => return command(s),
            },
            Event::Down(x, y, Mouse::Left, _, _) => {
                self.selected = false;
                for bar in bars {
                    if bar.rect.contains(x, y) {
                        let at = bar.along(x, y);
                        self.scroll(bar, bar.hit(at), at);
                        break;
                    }
                }
            }
            Event::Move(x, y, _) => {
                if let Some((v, grab)) = self.drag {
                    let bar = bars[v as usize];
                    self.scroll(bar, Part::Thumb(grab), bar.along(x, y))
                }
            }
            Event::Up(..) | Event::Blur => self.drag = None,
            Event::Scroll(_, _, _, dy, _) => {
                self.top = bars[1]
                    .position
                    .saturating_add_signed(-(dy as isize))
                    .min(bars[1].max)
            }
            Event::Key(Key::PageUp, _) => self.scroll(bars[1], Part::PageBack, 0),
            Event::Key(Key::PageDown, _) => self.scroll(bars[1], Part::PageForward, 0),
            Event::Text(t) if online => {
                self.selected = false;
                let bytes: Vec<u8> = t.chars().filter_map(to_oem).filter(|b| *b >= 32).collect();
                self.send(&bytes)
            }
            Event::Paste(t) if online => {
                let bytes: Vec<u8> = t
                    .replace("\r\n", "\r")
                    .replace('\n', "\r")
                    .chars()
                    .filter_map(to_oem)
                    .filter(|b| *b >= 32 || matches!(b, b'\r' | b'\t'))
                    .take(PASTE_LIMIT)
                    .collect();
                self.send(&bytes)
            }
            Event::Key(k, m) if online => {
                self.selected = false;
                self.online_key(k, m)
            }
            Event::Text(_) | Event::Paste(_) | Event::Key(..) if self.local.echo => {
                self.selected = false;
                match e {
                    Event::Text(t) | Event::Paste(t) => {
                        let t = t.replace("\r\n", "\n");
                        let data = if self.local.crlf {
                            t.replace('\n', "\r\n")
                        } else {
                            t
                        };
                        match self.encode(&data) {
                            Ok(b) => self.screen.feed(&b),
                            Err(msg) => return Action::Message(self.title(), msg),
                        }
                    }
                    Event::Key(k, _) => self.screen.feed(match k {
                        Key::Enter if self.local.crlf => b"\r\n",
                        Key::Enter => b"\r",
                        Key::Backspace => b"\x08",
                        Key::Tab => b"\t",
                        Key::Left if self.screen.vt => b"\x1b[D",
                        Key::Right if self.screen.vt => b"\x1b[C",
                        Key::Up if self.screen.vt => b"\x1b[A",
                        Key::Down if self.screen.vt => b"\x1b[B",
                        _ => return Action::None,
                    }),
                    _ => (),
                }
                self.top = self.top.min(self.screen.current()).max(
                    (self.screen.current() + 1).saturating_sub(((h - 17) / ch).max(1) as usize),
                );
                self.left = self
                    .left
                    .min(self.screen.x)
                    .max((self.screen.x + 1).saturating_sub(((w - 17) / cw).max(1) as usize));
            }
            _ => (),
        }
        Action::None
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        let bars = self.bars(r);
        c.fill(r, GRAY);
        let area = Rect::new(r.x, r.y, r.w - 17, r.h - 17);
        if self.screen.oem {
            c.push_clip(area);
            self.draw_online(c, r, area, &bars, active && now % 1000 < 500);
            c.pop_clip();
            for bar in bars {
                bar.draw(c, None)
            }
            return;
        }
        c.fill(area, if self.selected { NAVY } else { WHITE });
        c.push_clip(area);
        let x = r.x - bars[0].position as i32 * 8;
        for (i, row) in self.screen.rows.iter().enumerate().skip(bars[1].position) {
            let y = r.y + 15 * (i - bars[1].position) as i32;
            if y >= area.bottom() {
                break;
            }
            c.ansi(
                x,
                y,
                &row.map(|c| c.ch),
                Font::Fixed,
                if self.selected { WHITE } else { BLACK },
            );
            if i == self.screen.current() && active && !self.selected && now % 1000 < 500 {
                c.fill(Rect::new(x + self.screen.x as i32 * 8, y, 1, 15), BLACK)
            }
        }
        c.pop_clip();
        for bar in bars {
            bar.draw(c, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        net::TcpListener,
        thread,
        time::{Duration, Instant},
    };

    #[test]
    fn a_flood_gets_a_fixed_share_of_each_tick() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap().to_string();
        thread::spawn(move || {
            let (mut peer, _) = server.accept().unwrap();
            let block = b"\x1b[31mnoise\x1b[2J\x1b[6n\x1b[5L".repeat(2000);
            while peer.write_all(&block).is_ok() {}
        });
        let mut t = Terminal {
            call: Some(Call {
                link: net::Link::dial(net::Address::parse(&at).unwrap(), net::Trust::default()),
                name: "Flood".into(),
                started: 0,
                connected: false,
                secure: false,
                remote_echo: false,
            }),
            ..Terminal::default()
        };
        let (start, mut total, mut most) = (Instant::now(), 0, 0);
        while total < 1 << 20 {
            // Let the queue fill, so that the limit is what stops each tick.
            thread::sleep(Duration::from_millis(5));
            t.event(Event::Tick(1), 600, 400);
            assert!(t.taken < TICK_BYTES + net::CHUNK, "{}", t.taken);
            assert!(start.elapsed() < Duration::from_secs(60), "{total}");
            total += t.taken;
            most = most.max(t.taken);
        }
        assert!(most > 0);
    }
}
