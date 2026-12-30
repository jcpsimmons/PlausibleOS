//! A running app. `Live` is the guest plus its retained picture, shared with
//! the reload registry. `GuestWindow` adapts it to the App trait, so USER
//! creates, focuses, paints and closes it like any built-in program.
use super::{
    AppId, Capability, DATA_LIMIT, Package, abi, abi::event, io::Io, runtime, runtime::Guest,
};
use crate::{api::*, gdi::*};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
};

pub(super) struct Live {
    pub id: AppId,
    package: Option<Package>,
    guest: Option<Guest>,
    /// Why the guest stopped. The window stays open so a reload can revive it.
    pub fault: Option<String>,
    reported: bool,
    surface: Option<Canvas>,
    painted: Option<(i32, i32, bool, bool)>,
    size: (i32, i32),
    /// Advances whenever the guest forgets its document.
    epoch: u32,
    next_tick: u64,
    /// Earliest time of the next paint. Costly paints are spaced like ticks.
    next_paint: u64,
    /// Fuel used by events since the last tick, set aside while painting.
    tick_spent: u64,
}

/// Milliseconds a guest waits after using this much fuel. A full allowance
/// costs a second. Anything under one tick is free.
fn pause(fuel: u64) -> u64 {
    match fuel * 1000 / runtime::CALL_FUEL {
        0..50 => 0,
        ms => ms,
    }
}

fn start(package: &Package) -> Result<Guest, String> {
    Guest::start(package, Io::new(Rc::new(package.manifest.clone())))
}

impl Live {
    pub fn new(id: AppId, package: Result<Package, String>) -> Self {
        let mut live = Self {
            id,
            package: None,
            guest: None,
            fault: None,
            reported: false,
            surface: None,
            painted: None,
            size: (0, 0),
            epoch: 0,
            next_tick: 0,
            next_paint: 0,
            tick_spent: 0,
        };
        match package {
            Ok(package) => {
                match start(&package) {
                    Ok(guest) => live.guest = Some(guest),
                    Err(e) => live.fault = Some(e),
                }
                live.package = Some(package);
            }
            Err(e) => live.fault = Some(e),
        }
        live
    }

    fn name(&self) -> &str {
        self.package
            .as_ref()
            .map_or(self.id.as_str(), |p| &p.manifest.name)
    }

    pub fn log(&self) -> Vec<String> {
        self.guest
            .as_ref()
            .map_or_else(Vec::new, |g| g.io().log.iter().cloned().collect())
    }

    fn stop(&mut self, why: String) {
        if let Some(g) = &mut self.guest {
            let io = g.io_mut();
            io.note(&format!("Stopped. {why}"));
            io.actions.clear();
            io.dirty = false;
            io.timer = 0;
            io.redraw = false;
        }
        self.fault = Some(super::io::message_text(&why));
        self.reported = false;
    }

    /// `gesture` is true only for direct input. An event the desktop sends in
    /// answer to the guest's own request must not let it make another one.
    fn deliver(&mut self, kind: i32, a: [i32; 4], data: Vec<u8>, gesture: bool) -> Option<i32> {
        if self.fault.is_some() {
            return None;
        }
        let g = self.guest.as_mut()?;
        let io = g.io_mut();
        io.data = data;
        io.gesture = gesture;
        if gesture {
            io.unprompted = 0;
        }
        let result = g.event(kind, a);
        let io = g.io_mut();
        io.data = Vec::new();
        io.gesture = false;
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                self.stop(e);
                None
            }
        }
    }

    fn sync_size(&mut self, w: i32, h: i32) {
        if self.size != (w, h) {
            self.size = (w, h);
            self.deliver(event::RESIZE, [w, h, 0, 0], Vec::new(), false);
        }
    }

    /// Returns the work the painting took.
    fn paint(&mut self, active: bool, theming: bool, now: u64) -> u64 {
        let (w, h) = self.size;
        let Some(g) = self.guest.as_mut().filter(|_| self.fault.is_none()) else {
            return 0;
        };
        if self.painted == Some((w, h, active, theming)) && !g.io().redraw {
            return 0;
        }
        // Keep showing the last picture until an expensive guest is due.
        if self.surface.is_some() && now < self.next_paint {
            g.io_mut().redraw = true;
            return 0;
        }
        let earlier = g.take_spent();
        g.io_mut().active = active;
        let mut c = Canvas::new(w, h);
        c.theming = theming;
        c.clear(WHITE);
        let (surface, result) = g.draw(c);
        let spent = g.take_spent();
        self.next_paint = now + pause(spent);
        self.tick_spent += earlier;
        self.surface = surface;
        self.painted = Some((w, h, active, theming));
        if let Err(e) = result {
            self.stop(e);
        }
        spent
    }

    /// Next queued request, or the report that the guest was stopped.
    fn action(&mut self) -> Action {
        if let Some(why) = &self.fault {
            if self.reported {
                return Action::None;
            }
            let text = format!("{} was stopped.\n\n{why}", self.name());
            let title = self.name().to_owned();
            self.reported = true;
            return Action::Message(title, text);
        }
        self.guest
            .as_mut()
            .and_then(|g| g.io_mut().actions.pop_front())
            .unwrap_or(Action::None)
    }

    /// Replace the module and keep the window. The new module must start,
    /// restore the old one's state and paint before the old one is dropped.
    pub fn reload(&mut self, package: &Package) -> Result<(), String> {
        let mut state = Vec::new();
        if self.fault.is_none() {
            self.deliver(event::SUSPEND, [0; 4], Vec::new(), false);
            if let Some(g) = &mut self.guest
                && self.fault.is_none()
            {
                state = std::mem::take(&mut g.io_mut().state);
            }
        }
        let mut next = Self::new(self.id, Ok(package.clone()));
        let kept = !state.is_empty();
        if let Some(g) = &mut next.guest {
            let io = g.io_mut();
            if let Some(old) = self.guest.as_ref().map(Guest::io) {
                io.now = old.now;
                if kept {
                    io.dirty = old.dirty;
                    io.file_name = old.file_name.clone();
                }
            }
        }
        if kept {
            next.deliver(event::RESTORE, [state.len() as i32, 0, 0, 0], state, false);
        }
        if self.size != (0, 0) {
            next.sync_size(self.size.0, self.size.1);
            next.paint(true, false, 0);
            // The trial picture used stand-in focus and theme settings.
            next.painted = None;
            next.next_paint = 0;
        }
        if let Some(why) = next.fault {
            return Err(why);
        }
        next.epoch = self.epoch + u32::from(!kept);
        next.next_tick = self.next_tick;
        *self = next;
        Ok(())
    }
}

/// What a test run may cost. The step that crosses the line is the last.
const REHEARSAL_FUEL: u64 = 4 * runtime::CALL_FUEL;
/// Every point of a window up to 400 by 320, and a spread over larger ones.
const REHEARSAL_CLICKS: i32 = 320;

impl Live {
    /// Start the app offscreen, paint it and poke it with clicks, keys and
    /// timer ticks. Nothing it asks for happens. The error says which step
    /// stopped it.
    /// This runs on the desktop's own thread, so both the work and the
    /// number of steps are bounded whatever the package holds.
    pub fn rehearse(package: &Package) -> Result<(), String> {
        Self::rehearsal(package).map(|_| ())
    }
    /// Returns the steps taken and the work they cost.
    pub fn rehearsal(package: &Package) -> Result<(i32, u64), String> {
        let mut live = Self::new(package.id(), Ok(package.clone()));
        let window = package.manifest.window;
        let (w, h) = (window.width, window.height);
        let (mut steps, mut spent) = (0, 0);
        let mut step = |live: &mut Self, what: &str, events: &[(i32, [i32; 4], &str)]| {
            for (kind, a, data) in events {
                live.deliver(*kind, *a, data.as_bytes().into(), true);
            }
            if let Some(g) = &mut live.guest {
                // Requests for dialogs, message boxes and closing end here.
                g.io_mut().actions.clear();
                spent += g.take_spent();
            }
            live.next_paint = 0;
            spent += live.paint(true, false, 0);
            steps += 1;
            match live.fault.take() {
                Some(why) => Err(format!("{what}: {why}")),
                // Enough to judge by. An app this slow is still allowed.
                None if spent >= REHEARSAL_FUEL => Ok(Some((steps, spent))),
                None => Ok(None),
            }
        };
        if let Some(why) = live.fault.take() {
            return Err(format!("When it started: {why}"));
        }
        live.size = (w, h);
        let first = [(event::RESIZE, [w, h, 0, 0], "")];
        if let Some(done) = step(&mut live, "When it first painted", &first)? {
            return Ok(done);
        }
        for i in 1..=4 {
            let tick = [(event::TICK, [i * 100, 0, 0, 0], "")];
            if let Some(done) = step(&mut live, "When its timer ran", &tick)? {
                return Ok(done);
            }
        }
        // Every button 20 pixels tall gets pressed. The points are taken
        // out of order, so a slow app or a large window is tried all over.
        let (columns, rows) = ((w / 20).max(1), (h / 20).max(1));
        let points = columns * rows;
        let stride = [7, 11, 13, 17].into_iter().find(|p| points % p != 0);
        for i in 0..points.min(REHEARSAL_CLICKS) {
            let n = i * stride.unwrap_or(1) % points;
            let (x, y) = (n % columns * 20 + 10, n / columns * 20 + 10);
            let what = format!("When the window was clicked at {x}, {y}");
            let click = [
                (event::MOUSE_DOWN, [x, y, 0, 1], ""),
                (event::MOUSE_UP, [x, y, 0, 0], ""),
            ];
            if let Some(done) = step(&mut live, &what, &click)? {
                return Ok(done);
            }
        }
        for (name, key) in [
            ("ArrowRight", Key::Right),
            ("ArrowUp", Key::Up),
            ("Enter", Key::Enter),
        ] {
            let what = format!("When {name} was pressed");
            let key = [(event::KEY, [abi::key_code(key), 0, 0, 0], "")];
            if let Some(done) = step(&mut live, &what, &key)? {
                return Ok(done);
            }
        }
        for text in [" ", "a", "1"] {
            let what = format!("When {text:?} was typed");
            if let Some(done) = step(&mut live, &what, &[(event::TEXT, [1, 0, 0, 0], text)])? {
                return Ok(done);
            }
        }
        Ok((steps, spent))
    }
}

pub(super) struct GuestWindow {
    live: Rc<RefCell<Live>>,
    /// The document's path and the epoch in which it was opened.
    document: Option<(u32, PathBuf)>,
}

impl GuestWindow {
    pub fn new(live: Rc<RefCell<Live>>) -> Self {
        Self {
            live,
            document: None,
        }
    }
    fn read<T>(&self, f: impl FnOnce(&Io) -> T) -> Option<T> {
        self.live.borrow().guest.as_ref().map(|g| f(g.io()))
    }
    fn files(&self) -> Result<(), String> {
        let live = self.live.borrow();
        if live.fault.is_some() {
            return Err(format!("{} is not running.", live.name()));
        }
        if live
            .guest
            .as_ref()
            .is_some_and(|g| g.io().has(Capability::Files))
        {
            Ok(())
        } else {
            Err(format!("{} does not work with files.", live.name()))
        }
    }
    /// A failure the caller is about to show needs no second message box.
    fn failure(live: &mut Live, other: &str) -> String {
        match &live.fault {
            Some(why) => {
                live.reported = true;
                format!("{} was stopped.\n\n{why}", live.name())
            }
            None => other.into(),
        }
    }
    fn name_document(&mut self, path: &Path) {
        let mut live = self.live.borrow_mut();
        self.document = Some((live.epoch, path.to_owned()));
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if let Some(g) = &mut live.guest {
            g.io_mut().file_name = name.into_owned();
        }
    }
}

impl App for GuestWindow {
    fn title(&self) -> String {
        self.read(|io| io.title.clone())
            .flatten()
            .unwrap_or_else(|| self.live.borrow().name().to_owned())
    }
    fn menus(&self) -> Vec<Menu> {
        self.read(|io| io.menus.clone()).unwrap_or_default()
    }
    fn layout(&self) -> Option<AppLayout> {
        let live = self.live.borrow();
        let m = &live.package.as_ref()?.manifest;
        Some(AppLayout {
            size: (m.window.width, m.window.height),
            min: m.min_size(),
            resizable: m.window.resizable,
        })
    }
    fn needs_paint(&self) -> bool {
        let live = self.live.borrow();
        live.guest
            .as_ref()
            .is_some_and(|g| g.io().redraw && g.io().now >= live.next_paint)
    }
    fn cursor(&self, _x: i32, _y: i32) -> Cursor {
        self.read(|io| io.cursor).unwrap_or_default()
    }

    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        let mut live = self.live.borrow_mut();
        live.sync_size(r.w, r.h);
        live.paint(active, c.theming, now);
        if live.fault.is_some() {
            c.fill(r, GRAY);
            let text = format!("{} is not running.", live.name());
            c.center(r, &text, Font::NormalBold, BLACK);
        } else if let Some(s) = &live.surface {
            c.blit(r.x, r.y, s.w, s.h, &s.pixels);
        }
    }

    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        let mut live = self.live.borrow_mut();
        if let Some(g) = &mut live.guest
            && let Event::Down(_, _, _, m, _)
            | Event::Up(_, _, _, m)
            | Event::Move(_, _, m)
            | Event::Scroll(_, _, _, _, m)
            | Event::Key(_, m) = &e
        {
            g.io_mut().mods = *m;
        }
        if let Event::Tick(now) = e
            && let Some(g) = &mut live.guest
        {
            g.io_mut().now = now;
        }
        live.sync_size(w, h);
        let blur = matches!(e, Event::Blur);
        let none = Vec::new;
        match e {
            Event::Down(x, y, b, _, n) => {
                live.deliver(event::MOUSE_DOWN, [x, y, b as i32, n.into()], none(), true);
            }
            Event::Up(x, y, b, _) => {
                live.deliver(event::MOUSE_UP, [x, y, b as i32, 0], none(), true);
            }
            Event::Move(x, y, _) => {
                live.deliver(event::MOUSE_MOVE, [x, y, 0, 0], none(), false);
            }
            Event::Scroll(x, y, dx, dy, _) => {
                live.deliver(event::SCROLL, [x, y, dx, dy], none(), false);
            }
            Event::Key(k, _) => {
                live.deliver(event::KEY, [abi::key_code(k), 0, 0, 0], none(), true);
            }
            Event::Text(s) => {
                live.deliver(event::TEXT, [s.len() as i32, 0, 0, 0], s.into(), true);
            }
            // Not a gesture: answering a paste with another paste would loop.
            Event::Paste(s) if s.len() <= DATA_LIMIT => {
                live.deliver(event::PASTE, [s.len() as i32, 0, 0, 0], s.into(), false);
            }
            // USER sends this for F1 and Help, Contents.
            Event::Command("help") => {
                live.deliver(
                    event::KEY,
                    [abi::key_code(Key::F(1)), 0, 0, 0],
                    none(),
                    true,
                );
            }
            Event::Command(s) => {
                if let Some(id) = s.strip_prefix('#').and_then(|s| s.parse().ok()) {
                    live.deliver(event::COMMAND, [id, 0, 0, 0], none(), true);
                }
            }
            Event::Blur => {
                live.deliver(event::BLUR, [0; 4], none(), false);
            }
            Event::Tick(now) => {
                let timer = live.guest.as_ref().map_or(0, |g| g.io().timer);
                if timer != 0 && now >= live.next_tick {
                    live.deliver(
                        event::TICK,
                        [(now & 0x7fff_ffff) as i32, 0, 0, 0],
                        none(),
                        false,
                    );
                    // Space out the ticks of an expensive app. It gets at
                    // most one full call's worth of work a second.
                    let spent = live.guest.as_mut().map_or(0, Guest::take_spent)
                        + std::mem::take(&mut live.tick_spent);
                    live.next_tick = now + timer.max(pause(spent));
                }
            }
            Event::Paste(_) | Event::PasteBitmap(_) => {}
        }
        // USER is switching windows during Blur. Whatever the guest asked for
        // waits in the queue until the next event.
        if blur { Action::None } else { live.action() }
    }

    fn dirty(&self) -> bool {
        self.read(|io| io.dirty).unwrap_or(false)
    }
    fn path(&self) -> Option<&Path> {
        let epoch = self.live.borrow().epoch;
        self.document
            .as_ref()
            .filter(|(e, _)| *e == epoch)
            .map(|(_, p)| p.as_path())
    }
    fn extensions(&self) -> Vec<&'static str> {
        self.read(|io| {
            io.manifest
                .extensions
                .iter()
                .map(|s| super::intern(s))
                .collect()
        })
        .unwrap_or_default()
    }
    fn load(&mut self, path: &Path) -> Result<(), String> {
        self.files()?;
        let bytes = crate::kernel::read_file(path, DATA_LIMIT)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        {
            let mut live = self.live.borrow_mut();
            let mut old = String::new();
            if let Some(g) = &mut live.guest {
                old = std::mem::replace(&mut g.io_mut().file_name, name.into_owned());
            }
            let answer = live.deliver(
                event::FILE_OPENED,
                [bytes.len() as i32, 0, 0, 0],
                bytes,
                false,
            );
            if answer != Some(0) {
                if let Some(g) = &mut live.guest {
                    g.io_mut().file_name = old;
                }
                let text = format!("{} cannot read this file.", live.name());
                return Err(Self::failure(&mut live, &text));
            }
            if let Some(g) = &mut live.guest {
                g.io_mut().dirty = false;
            }
        }
        self.name_document(path);
        Ok(())
    }
    fn save(&mut self, path: &Path) -> Result<(), String> {
        self.files()?;
        let bytes = {
            let mut live = self.live.borrow_mut();
            live.deliver(event::FILE_SAVE, [0; 4], Vec::new(), false);
            let bytes = live.guest.as_mut().and_then(|g| g.io_mut().written.take());
            match bytes.filter(|_| live.fault.is_none()) {
                Some(bytes) => bytes,
                None => {
                    let text = format!("{} did not provide a document to save.", live.name());
                    return Err(Self::failure(&mut live, &text));
                }
            }
        };
        crate::kernel::write_file(path, &bytes)?;
        self.name_document(path);
        let mut live = self.live.borrow_mut();
        if let Some(g) = &mut live.guest {
            g.io_mut().dirty = false;
        }
        live.deliver(event::FILE_SAVED, [0; 4], Vec::new(), false);
        Ok(())
    }
    fn new_document(&mut self) {
        self.document = None;
        let mut live = self.live.borrow_mut();
        if let Some(g) = &mut live.guest {
            let io = g.io_mut();
            io.file_name.clear();
            io.dirty = false;
        }
        live.deliver(event::FILE_NEW, [0; 4], Vec::new(), false);
    }
}
