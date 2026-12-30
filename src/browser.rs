//! Janus Navigator. JANUS.C Go/Step/Buttons, with a cancellable URL worker
//! in place of the serial modem. The SITE copy works when disconnected.
//! The webring, Hotlist, pictures and GET forms are native additions.
mod assets;
mod hotlist;
mod net;
mod page;
mod parse;
pub mod ring;
use crate::{
    api::*,
    gdi::*,
    notepad::{
        dialogs::Field,
        scroll::{Bar, Part},
    },
};
use hotlist::Hotlist;
use page::{Entry, Images, Page};
use parse::Document;
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::{
    cell::RefCell,
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, mpsc},
};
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

/// A page as the worker hands it over: fetched, parsed and classified.
struct Loaded {
    url: Url,
    html: String,
    document: Document,
    public: bool,
}
enum Reply {
    Page(Result<Box<Loaded>, String>),
    Picture(Url, Canvas),
}
impl Loaded {
    fn new(page: net::Fetched, document: Document) -> Box<Self> {
        Box::new(Self {
            url: page.url,
            html: page.html,
            document,
            public: page.public,
        })
    }
}

#[cfg(not(target_family = "wasm"))]
struct Transfer {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Reply>,
}
#[cfg(not(target_family = "wasm"))]
impl Transfer {
    fn start(url: Url, guarded: bool) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || retrieve(url, guarded, &flag, &tx));
        Self { cancel, rx }
    }
}
#[cfg(not(target_family = "wasm"))]
impl Drop for Transfer {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

/// Fetch and parse a page, then the pictures it names that are not bundled.
/// `guarded` means a public page asked for it.
#[cfg(not(target_family = "wasm"))]
fn retrieve(url: Url, guarded: bool, cancel: &AtomicBool, tx: &mpsc::Sender<Reply>) {
    let mut wanted = vec![];
    let mut public = true;
    let result = net::fetch(&url, cancel, guarded).map(|page| {
        let document = parse::document(&page.html, Some(cancel));
        wanted = pictures(&page.url, &document.html);
        public = page.public;
        Loaded::new(page, document)
    });
    if tx.send(Reply::Page(result)).is_err() {
        return;
    }
    let mut budget = ring::TOTAL_LIMIT * 2;
    for url in wanted {
        let limit = budget.min(ring::IMAGE_LIMIT * 2);
        if limit == 0 || cancel.load(Ordering::Relaxed) {
            return;
        }
        let Ok(data) = net::fetch_image(&url, cancel, limit, public) else {
            continue;
        };
        budget = budget.saturating_sub(data.len());
        if let Some(picture) = assets::decode(&data)
            && tx.send(Reply::Picture(url, picture)).is_err()
        {
            return;
        }
    }
}

/// A browser tab runs the same steps as a chain of callbacks. The slot holds
/// the request in progress, and emptying it ends the chain.
#[cfg(target_family = "wasm")]
type Slot = std::rc::Rc<RefCell<Option<crate::web::Fetch>>>;
#[cfg(target_family = "wasm")]
struct Transfer {
    slot: Slot,
    rx: mpsc::Receiver<Reply>,
}
#[cfg(target_family = "wasm")]
impl Transfer {
    fn start(url: Url, guarded: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let slot = Slot::default();
        let (next, replies) = (slot.clone(), tx.clone());
        let fetch = net::fetch(&url, guarded, move |result| {
            let mut queue = Pictures {
                slot: next,
                tx: replies,
                wanted: vec![],
                budget: ring::TOTAL_LIMIT * 2,
                public: true,
            };
            let result = result.map(|page| {
                let document = parse::document(&page.html, None);
                queue.wanted = pictures(&page.url, &document.html);
                queue.wanted.reverse();
                queue.public = page.public;
                Loaded::new(page, document)
            });
            if queue.tx.send(Reply::Page(result)).is_ok() {
                queue.next();
            }
        });
        match fetch {
            Ok(fetch) => drop(slot.replace(Some(fetch))),
            Err(e) => drop(tx.send(Reply::Page(Err(e)))),
        }
        Self { slot, rx }
    }
}
#[cfg(target_family = "wasm")]
impl Drop for Transfer {
    fn drop(&mut self) {
        // The callback owns the slot too, so empty it before letting go.
        let fetch = self.slot.take();
        drop(fetch);
    }
}

#[cfg(target_family = "wasm")]
struct Pictures {
    slot: Slot,
    tx: mpsc::Sender<Reply>,
    /// Last one first.
    wanted: Vec<Url>,
    budget: usize,
    public: bool,
}
#[cfg(target_family = "wasm")]
impl Pictures {
    fn next(mut self) {
        let limit = self.budget.min(ring::IMAGE_LIMIT * 2);
        let slot = self.slot.clone();
        if limit == 0 {
            return;
        }
        let Some(url) = self.wanted.pop() else {
            return;
        };
        let (at, public) = (url.clone(), self.public);
        let fetch = net::fetch_image(&at, limit, public, move |result| {
            if let Ok(data) = result {
                self.budget = self.budget.saturating_sub(data.len());
                if let Some(picture) = assets::decode(&data)
                    && self.tx.send(Reply::Picture(url, picture)).is_err()
                {
                    return;
                }
            }
            self.next();
        });
        // `pictures` drops the addresses that this call would refuse.
        if let Ok(fetch) = fetch {
            drop(slot.replace(Some(fetch)));
        }
    }
}

fn pictures(base: &Url, doc: &scraper::Html) -> Vec<Url> {
    let images = scraper::Selector::parse("img[src]").expect("selector");
    let mut found: Vec<Url> = vec![];
    for img in doc.select(&images) {
        let Some(url) = img.value().attr("src").and_then(|s| base.join(s).ok()) else {
            continue;
        };
        if found.len() < ring::IMAGE_COUNT
            && assets::picture(&url).is_none()
            && !net::crosses_to_local(base, &url)
            && !found.contains(&url)
        {
            found.push(url);
        }
    }
    found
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
    document: Document,
    /// The page on screen came from the public web.
    public: bool,
    /// Addresses a public page led to. They must resolve to public hosts.
    from_public: HashSet<Url>,
    layout: RefCell<(i32, Page)>,
    scroll: usize,
    grab: Option<i32>,
    hover: String,
    status: String,
    offline: bool,
    now: u64,
    images: Images,
    /// One edit box per form control, rebuilt with each page.
    values: RefCell<Vec<Field>>,
    input: Option<usize>,
    ring: Vec<ring::Site>,
    ring_cache: Option<PathBuf>,
    ring_html: Option<String>,
    hotlist: Hotlist,
}
impl Browser {
    pub fn new(live: bool) -> Self {
        Self::open(live, Hotlist::default(), None)
    }
    /// A desktop session keeps its Hotlist and the last downloaded ring
    /// list beside Program Manager's settings.
    pub fn with_settings(live: bool, profile: &std::path::Path) -> Self {
        Self::open(
            live,
            Hotlist::open(profile.with_file_name("HOTLIST.TXT")),
            Some(profile.with_file_name("RING.HTM")),
        )
    }
    fn open(live: bool, hotlist: Hotlist, ring_cache: Option<PathBuf>) -> Self {
        let ring_html = ring_cache
            .as_deref()
            .and_then(|p| crate::kernel::read_file(p, 64 * 1024).ok())
            .and_then(|b| String::from_utf8(b).ok())
            .filter(|html| !ring::members(&parse::document(html, None).html).is_empty());
        let ring = ring_html.as_deref().map_or_else(ring::bundled, |html| {
            ring::members(&parse::document(html, None).html)
        });
        let mut b = Self {
            images: Images::new(),
            values: RefCell::default(),
            input: None,
            ring,
            ring_cache,
            ring_html,
            hotlist,
            live,
            job: None,
            history: vec![home()],
            at: 0,
            address: Field::default(),
            focused: false,
            html: String::new(),
            document: Document::default(),
            public: true,
            from_public: HashSet::new(),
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
    fn set_html(&mut self, html: String, document: Document, offline: bool) {
        self.html = html;
        self.document = document;
        self.offline = offline;
        *self.layout.get_mut() = (0, Page::default());
        self.images.clear();
        self.values.get_mut().clear();
        self.input = None;
        self.scroll = 0;
        self.hover.clear();
        self.grab = None;
    }
    fn load(&mut self) {
        self.focused = false;
        self.job = None;
        let url = self.url().clone();
        self.address.set_text(url.as_str());
        self.public = true;
        if url.as_str() == hotlist::PAGE {
            let html = self.hotlist.html();
            let document = parse::document(&html, None);
            self.set_html(html, document, true);
            self.status = "Done".into();
            return;
        }
        let local = match &self.ring_html {
            Some(cached) if url.as_str() == ring::DIRECTORY => Some(cached.clone()),
            _ => assets::local(&url).map(str::to_owned),
        };
        let saved = local.is_some();
        // Saved pages ship with the app, or are a ring list of at most 64 KB.
        let html = local.unwrap_or_default();
        let document = parse::document(&html, None);
        self.set_html(html, document, saved);
        if self.live {
            let guarded = self.from_public.contains(&url);
            self.job = Some(Transfer::start(url, guarded));
            self.status = "Connecting...".into();
        } else {
            self.status = if saved { "Done" } else { "Network disabled" }.into();
        }
    }
    fn poll(&mut self) {
        loop {
            let Some(job) = &self.job else {
                return;
            };
            match job.rx.try_recv() {
                Ok(Reply::Page(result)) => self.arrived(result),
                Ok(Reply::Picture(url, picture)) => {
                    self.images.insert(url.into(), Arc::new(picture));
                    // Lay the page out again around the picture.
                    self.layout.get_mut().0 = 0;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    if self.status == "Connecting..." {
                        self.failed("Connection interrupted.".into());
                    }
                }
            }
        }
    }
    fn failed(&mut self, msg: String) {
        self.status = if self.offline {
            format!("Using saved page. {msg}")
        } else {
            msg
        };
    }
    fn arrived(&mut self, result: Result<Box<Loaded>, String>) {
        match result {
            Ok(page) => {
                let Loaded {
                    url,
                    html,
                    document,
                    public,
                } = *page;
                let same = html == self.html;
                let cut = document.truncated;
                if !self.focused {
                    self.address.set_text(url.as_str());
                }
                if url.as_str() == ring::DIRECTORY && !cut {
                    self.refresh_ring(&html, &document);
                }
                // Reload and Back stay held to the public web.
                if public {
                    self.from_public.insert(url.clone());
                }
                self.history[self.at] = url;
                self.public = public;
                if !same {
                    self.set_html(html, document, false);
                }
                self.offline = false;
                self.status = if cut {
                    "Page too complex. Showing the start."
                } else {
                    "Done"
                }
                .into();
            }
            Err(msg) => self.failed(msg),
        }
    }
    fn refresh_ring(&mut self, html: &str, document: &Document) {
        let members = ring::members(&document.html);
        if members.is_empty() {
            return;
        }
        self.ring = members;
        self.ring_html = Some(html.to_owned());
        if let Some(path) = &self.ring_cache
            && let Some(parent) = path.parent()
            && crate::platform::fs::create_dir_all(parent).is_ok()
            && let Err(err) = crate::kernel::write_file(path, html.as_bytes())
        {
            eprintln!("Could not save the ring list. {err}");
        }
    }
    fn visit(&mut self, url: Url) {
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
    /// An address the person chose: typed, or picked from a menu.
    fn go(&mut self, raw: &str) {
        match net::address(raw) {
            Err(msg) => self.status = msg,
            Ok(url) => {
                self.from_public.remove(&url);
                if let Some((step, from)) = ring_request(&url) {
                    self.ring_step(step, from.as_deref());
                } else {
                    self.visit(url);
                }
            }
        }
    }
    fn ring_step(&mut self, step: ring::Step, from: Option<&str>) {
        let seed = crate::platform::random().map_or(self.now, |n| n as u64);
        match ring::step(&self.ring, self.url(), from, step, seed) {
            Some(url) => {
                // Members are other people's addresses.
                self.from_public.insert(url.clone());
                self.visit(url);
            }
            None => self.status = "The ring is empty.".into(),
        }
    }
    /// Follow an address that the page on screen supplied.
    fn open_from_page(&mut self, raw: &str) {
        let public = self.public;
        match net::address(raw) {
            Ok(url) if public && ring_request(&url).is_none() => {
                self.from_public.insert(url.clone());
                self.visit(url);
            }
            _ => self.go(raw),
        }
    }
    /// A clicked link. Bundled site pages hand modern sites to the Mac
    /// browser, as before. Ring members and links on other sites stay here.
    fn follow(&mut self, link: Url) -> Action {
        if let Some(index) = hotlist_removal(&link)
            && self.url().as_str() == hotlist::PAGE
        {
            self.hotlist.remove(index);
            self.load();
            return Action::None;
        }
        let Some(raw) = external_url(link.as_str()) else {
            self.status = "Only web links are supported.".into();
            return Action::None;
        };
        let leaving = link.origin() != self.url().origin();
        if net::crosses_to_local(self.url(), &link) {
            // The address under the pointer would cover the reason.
            self.hover.clear();
            self.status = "A web page cannot open an address on your network.".into();
        } else if leaving
            && ((self.url().origin() == home().origin() && !self.saved_or_listed(&link))
                || (link.scheme() == "http" && !net::local(&link)))
        {
            return Action::Browse(raw);
        } else if self.url().as_str() == hotlist::PAGE {
            self.go(&raw);
        } else {
            self.open_from_page(&raw);
        }
        Action::None
    }
    fn saved_or_listed(&self, link: &Url) -> bool {
        ring::contains(&self.ring, link) || self.url().as_str() == hotlist::PAGE
    }
    fn submit(&mut self, by: usize) {
        let Some(url) = self.layout.borrow().1.submission(by, &self.values.borrow()) else {
            return;
        };
        if net::crosses_to_local(self.url(), &url) {
            // The address under the pointer would cover the reason.
            self.hover.clear();
            self.status = "A web page cannot open an address on your network.".into();
        } else {
            self.input = None;
            self.open_from_page(url.as_str());
        }
    }
    /// Move typing to the next text box, or back out to the page.
    fn next_input(&mut self, after: usize) {
        let next = (after + 1..self.values.get_mut().len())
            .find(|&i| self.layout.borrow().1.control_rect(i).is_some());
        self.input = next;
        if let Some(i) = next {
            self.values.get_mut()[i].select_all();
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
                self.input = None;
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
            "ring" => self.go(ring::DIRECTORY),
            "ring_prev" => self.ring_step(ring::Step::Previous, None),
            "ring_next" => self.ring_step(ring::Step::Next, None),
            "ring_random" => self.ring_step(ring::Step::Random, None),
            "hot_add" => {
                let title = self.layout.borrow().1.title.clone();
                let url = self.url().clone();
                self.status = if url.as_str() == hotlist::PAGE {
                    "This is the Hotlist.".into()
                } else {
                    self.hotlist.add(&url, &title)
                };
            }
            "hot_show" => {
                if let Ok(url) = Url::parse(hotlist::PAGE) {
                    self.visit(url);
                }
            }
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
                    "Ring walks the PlausibleOS webring.\n",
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
            *layout = (
                r.w,
                Page::layout(self.url(), &self.document, r.w, &self.images),
            );
        }
        // One edit box per control, ready before the first paint.
        let mut values = self.values.borrow_mut();
        if values.len() != layout.1.inputs.len() {
            *values = layout
                .1
                .inputs
                .iter()
                .map(|input| {
                    let mut field = Field::default();
                    field.set_text(&input.value);
                    field
                })
                .collect();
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
    /// The form control under a client point, with its client rectangle.
    fn control(&self, x: i32, y: i32, bar: Bar) -> Option<(usize, Rect)> {
        if !Rect::new(1, 41, bar.rect.x - 1, bar.rect.h - 2).contains(x, y) {
            return None;
        }
        let top = 41 - bar.position as i32;
        let layout = self.layout.borrow();
        let (i, rect) = layout.1.control_at(x - 1, y - top)?;
        (i < self.values.borrow().len()).then(|| (i, rect.offset(1, top)))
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
                "&Ring",
                vec![
                    Item::new("Ring &Directory", "ring"),
                    Item::sep(),
                    Item::new("&Previous Site", "ring_prev"),
                    Item::new("&Next Site", "ring_next"),
                    Item::new("&Random Site", "ring_random"),
                ],
            ),
            (
                "Hot&list",
                vec![
                    Item::new("&Add This Page", "hot_add"),
                    Item::new("&Show Hotlist", "hot_show"),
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
        self.layout.borrow().1.draw(
            c,
            content,
            bar.position as i32,
            &self.values.borrow(),
            self.input.filter(|_| active),
            now,
        );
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
        let layout = self.layout.borrow();
        let control = layout.1.control_at(x - 1, y - 41 + self.scroll as i32);
        if let Some((i, _)) = control.filter(|_| y >= 41) {
            match layout.1.inputs[i].kind {
                Entry::Text => Cursor::Text,
                _ => Cursor::Hand,
            }
        } else if (9..31).contains(&y) && x >= 232 {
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
        // A focused text box on the page takes typing before the shortcuts.
        if let Some(i) = self.input.filter(|&i| i < self.values.get_mut().len()) {
            let rect = self.layout.borrow().1.control_rect(i);
            if let Some(rect) = rect {
                let rect = rect.offset(1, 41 - bar.position as i32);
                let max = self.layout.borrow().1.inputs[i].max;
                match e {
                    Event::Key(Key::Enter, _) => {
                        // Enter presses the form's first button.
                        let by = self.layout.borrow().1.default_button(i);
                        self.submit(by);
                        return Action::None;
                    }
                    Event::Key(Key::Tab, _) => {
                        self.next_input(i);
                        return Action::None;
                    }
                    Event::Key(Key::Escape, _) => {
                        self.input = None;
                        return Action::None;
                    }
                    Event::Key(Key::F(_), _) => {}
                    Event::Key(k, m) if m.alt && matches!(k, Key::Home) => {}
                    Event::Key(Key::Char('l' | 'r'), m) if m.shortcut() => {}
                    Event::Key(..) | Event::Text(_) | Event::Paste(_) => {
                        return self.values.get_mut()[i].event(&e, rect, max, self.now);
                    }
                    Event::Move(..) | Event::Up(..) => {
                        self.values.get_mut()[i].event(&e, rect, max, self.now);
                    }
                    _ => {}
                }
            }
        }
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
                self.input = None;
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
                } else if let Some((i, rect)) = self.control(x, y, bar) {
                    if self.layout.borrow().1.inputs[i].kind == Entry::Submit {
                        self.submit(i);
                    } else {
                        self.input = Some(i);
                        let max = self.layout.borrow().1.inputs[i].max;
                        return self.values.get_mut()[i].event(&e, rect, max, self.now);
                    }
                    return Action::None;
                } else if let Some(link) = self.link(x, y, bar) {
                    return self.follow(link);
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

/// `RING.HTM?go=next&from=id`, which pages use for their ring links.
fn ring_request(url: &Url) -> Option<(ring::Step, Option<String>)> {
    let mut page = url.clone();
    page.set_query(None);
    if page.as_str() != ring::DIRECTORY {
        return None;
    }
    let value = |key| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    let step = match value("go")?.as_str() {
        "prev" => ring::Step::Previous,
        "next" => ring::Step::Next,
        "random" => ring::Step::Random,
        _ => return None,
    };
    Some((step, value("from")))
}

fn hotlist_removal(url: &Url) -> Option<usize> {
    let mut page = url.clone();
    page.set_query(None);
    (page.as_str() == hotlist::PAGE)
        .then(|| url.query()?.strip_prefix("remove=")?.parse().ok())
        .flatten()
}

#[cfg(test)]
mod ring_tests;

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
