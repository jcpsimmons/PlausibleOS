//! Shareware, the catalog of `.pos` apps. It lists the registry in `catalog/`,
//! shows what an app asks for and hands verified bytes to `crate::apps`.
//! A copy of the index and the seed packages ship inside the program, so
//! browsing and installing those works with the network off.
mod fetch;
pub mod registry;
mod view;
pub use fetch::Fetch;

use crate::{
    api::*,
    apps::{self, AppId, Capability},
    gdi::*,
    icons::Icon,
};
use fetch::Job;
use registry::Entry;
use std::rc::Rc;

const TITLE: &str = "Shareware";

/// Where a catalog window gets its listing and packages.
#[derive(Clone)]
pub struct Source {
    /// An index to show before, or instead of, the live one.
    pub index: Vec<u8>,
    /// Packages that need no download.
    pub seeds: Vec<&'static [u8]>,
    /// None keeps the window off the network.
    pub fetch: Option<Fetch>,
}

impl Source {
    pub fn bundled(online: bool) -> Self {
        Self {
            index: include_bytes!("../catalog/index.json").to_vec(),
            seeds: vec![
                include_bytes!("../catalog/packages/org.pdl.hello-1.0.0.pos"),
                include_bytes!("../catalog/packages/org.pdl.pixels-1.0.0.pos"),
            ],
            fetch: online.then(fetch::https),
        }
    }
}

struct Listing {
    entry: Entry,
    icon: Option<Box<Icon>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Available,
    Installed,
    Outdated,
    /// The installed app with this id is by someone else.
    Taken,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Install,
    Update,
    Remove,
}

/// A question on screen. It keeps its own copy of the entry, so a catalog
/// that arrives meanwhile cannot change what the answer applies to.
struct Confirm {
    change: Change,
    entry: Entry,
    before: Before,
    /// Keyboard focus is on Cancel.
    cancel: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Button {
    Get,
    Open,
    Remove,
    Yes,
    No,
}

pub struct Shareware {
    fetch: Option<Fetch>,
    seeds: Vec<(String, &'static [u8])>,
    list: Vec<Listing>,
    selected: usize,
    top: usize,
    refreshing: Option<Job>,
    download: Option<(Job, Entry, Before)>,
    confirm: Option<Confirm>,
    pressed: Option<Button>,
    status: String,
    repaint: bool,
}

fn listings(entries: Vec<Entry>) -> Vec<Listing> {
    entries
        .into_iter()
        .map(|entry| Listing {
            icon: entry.icon_pixels(),
            entry,
        })
        .collect()
}

fn installed(entry: &Entry) -> Option<apps::Installed> {
    apps::list().into_iter().find(|a| a.id.as_str() == entry.id)
}

/// The installed copy as it was when the person said yes.
#[derive(Clone)]
struct Before {
    manifest: Option<Rc<apps::Manifest>>,
    /// It had a window open, whose document a new version would take over.
    open: bool,
}

impl Before {
    fn of(entry: &Entry) -> Self {
        let app = installed(entry);
        Self {
            open: app.as_ref().is_some_and(|a| apps::status(a.id).windows > 0),
            manifest: app.map(|a| a.manifest),
        }
    }

    /// Whether that yes still covers what is installed now.
    fn still_holds(&self, entry: &Entry) -> bool {
        let now = Self::of(entry);
        now.manifest == self.manifest && (self.open || !now.open)
    }
}

fn state(entry: &Entry) -> State {
    match installed(entry) {
        None => State::Available,
        Some(a) if a.manifest.author != entry.author => State::Taken,
        Some(a) if a.manifest.version_numbers() < registry::version(&entry.version) => {
            State::Outdated
        }
        Some(_) => State::Installed,
    }
}

/// A click on Update is enough only when nothing about the app's standing
/// changes: the same name, the same permissions and no open document.
fn needs_a_question(entry: &Entry, before: &Before) -> bool {
    before.open
        || before.manifest.as_ref().is_none_or(|m| {
            m.name != entry.name
                || Capability::ALL
                    .iter()
                    .any(|&c| m.has(c) != entry.capabilities.contains(&c))
        })
}

fn explain(c: Capability) -> &'static str {
    match c {
        Capability::Files => "Open and save files you pick",
        Capability::Clipboard => "Copy and paste text",
        Capability::Clock => "Read the date and time",
    }
}

impl Shareware {
    /// Opening the window also asks for the live index, without waiting.
    pub fn new(source: Source) -> Self {
        let entries = registry::parse(&source.index).unwrap_or_default();
        let mut s = Self {
            fetch: source.fetch,
            seeds: source
                .seeds
                .iter()
                .map(|&bytes| (registry::sha256(bytes), bytes))
                .collect(),
            list: listings(entries),
            selected: 0,
            top: 0,
            refreshing: None,
            download: None,
            confirm: None,
            pressed: None,
            status: "This is the catalog that came with PlausibleOS.".into(),
            repaint: false,
        };
        s.refresh();
        s
    }

    /// The status line.
    pub fn status(&self) -> &str {
        &self.status
    }

    /// True while a question about permissions or removal is on screen.
    pub fn asking(&self) -> bool {
        self.confirm.is_some()
    }

    /// The listed programs in order, by id and version.
    pub fn listed(&self) -> Vec<(&str, &str)> {
        self.list
            .iter()
            .map(|l| (l.entry.id.as_str(), l.entry.version.as_str()))
            .collect()
    }

    fn entry(&self) -> Option<&Entry> {
        self.list.get(self.selected).map(|l| &l.entry)
    }

    fn refresh(&mut self) {
        let Some(fetch) = &self.fetch else {
            return;
        };
        self.refreshing = Some(Job::start(
            fetch,
            registry::INDEX_URL.into(),
            registry::INDEX_LIMIT,
        ));
        self.status = "Looking for new programs...".into();
    }

    fn stop(&mut self) {
        if self.download.take().is_some() || self.refreshing.take().is_some() {
            self.status = "Stopped.".into();
        }
    }

    fn enabled(&self, button: Button) -> bool {
        let Some(entry) = self.entry() else {
            return false;
        };
        let state = state(entry);
        match button {
            Button::Get => {
                self.download.is_none() && matches!(state, State::Available | State::Outdated)
            }
            Button::Open => state != State::Available,
            Button::Remove => self.download.is_none() && state != State::Available,
            Button::Yes | Button::No => self.confirm.is_some(),
        }
    }

    /// Install or update the selection, asking first where the rules say to.
    fn get(&mut self) -> Action {
        if !self.enabled(Button::Get) {
            return Action::None;
        }
        let Some(entry) = self.entry().cloned() else {
            return Action::None;
        };
        let before = Before::of(&entry);
        let change = match state(&entry) {
            State::Outdated if !needs_a_question(&entry, &before) => {
                return self.begin(entry, before);
            }
            State::Outdated => Change::Update,
            _ => Change::Install,
        };
        self.ask(change, entry);
        Action::None
    }

    fn ask(&mut self, change: Change, entry: Entry) {
        // Enter should not grant access, or delete, by habit.
        let cancel = change == Change::Remove || !entry.capabilities.is_empty();
        self.confirm = Some(Confirm {
            change,
            before: Before::of(&entry),
            entry,
            cancel,
        });
    }

    fn open(&self) -> Action {
        match self.entry().and_then(installed) {
            Some(a) => Action::Launch(Kind::App(a.id)),
            None => Action::None,
        }
    }

    fn answer(&mut self, yes: bool) -> Action {
        let Some(confirm) = self.confirm.take() else {
            return Action::None;
        };
        if !yes {
            return Action::None;
        }
        if confirm.change != Change::Remove {
            return self.begin(confirm.entry, confirm.before);
        }
        let name = confirm.entry.name;
        match AppId::new(&confirm.entry.id).map_or(Ok(()), apps::uninstall) {
            Ok(()) => {
                self.status = format!("{name} is removed.");
                Action::None
            }
            Err(e) => Action::Message(TITLE.into(), format!("{name} was not removed.\n\n{e}")),
        }
    }

    fn begin(&mut self, entry: Entry, before: Before) -> Action {
        if let Some(&(_, bytes)) = self.seeds.iter().find(|(hash, _)| *hash == entry.sha256) {
            return self.finish(entry, before, Ok(bytes.to_vec()));
        }
        let Some(fetch) = &self.fetch else {
            return self.finish(entry, before, Err("The network is off.".into()));
        };
        self.status = format!("Downloading {}...", entry.name);
        let job = Job::start(fetch, entry.url.clone(), entry.size as usize);
        self.download = Some((job, entry, before));
        Action::None
    }

    fn finish(&mut self, entry: Entry, before: Before, bytes: Result<Vec<u8>, String>) -> Action {
        let result = bytes.and_then(|bytes| {
            // The answer covered what was installed then, and nothing else.
            if !before.still_holds(&entry) {
                return Err("The installed copy changed after you agreed. Try again.".into());
            }
            let package = entry.check(&bytes)?;
            match apps::replacement(&package) {
                None => apps::install_package(&package),
                // Only an update the person chose reaches this: either they
                // answered the question or there was nothing to ask.
                Some(_) => apps::install_and_reload_approved(&package).map(|(id, _)| id),
            }
        });
        match result {
            Ok(_) => {
                self.status = format!("{} {} is installed.", entry.name, entry.version);
                Action::None
            }
            Err(e) => {
                self.status = format!("{} was not installed.", entry.name);
                Action::Message(TITLE.into(), format!("{}\n\n{e}", self.status))
            }
        }
    }

    /// Collect finished downloads. Called on every tick and never waits.
    fn poll(&mut self) -> Action {
        self.repaint = false;
        if let Some(result) = self.refreshing.as_ref().and_then(Job::poll) {
            self.refreshing = None;
            self.repaint = true;
            match result.and_then(|bytes| registry::parse(&bytes)) {
                Ok(entries) => {
                    let keep = self.entry().map(|e| e.id.clone());
                    self.list = listings(entries);
                    self.selected = self
                        .list
                        .iter()
                        .position(|l| Some(&l.entry.id) == keep.as_ref())
                        .unwrap_or(0);
                    self.top = self.top.min(self.selected);
                    self.status = "The catalog is up to date.".into();
                }
                Err(e) => self.status = format!("Showing the saved catalog. {e}"),
            }
        }
        if let Some(result) = self.download.as_ref().and_then(|(job, ..)| job.poll()) {
            let (_, entry, before) = self.download.take().expect("a download");
            self.repaint = true;
            return self.finish(entry, before, result);
        }
        Action::None
    }

    fn select(&mut self, index: usize, rows: usize) {
        self.selected = index.min(self.list.len().saturating_sub(1));
        self.top = self
            .top
            .min(self.selected)
            .max((self.selected + 1).saturating_sub(rows));
    }

    fn press(&mut self, button: Button) -> Action {
        match button {
            Button::Get => self.get(),
            Button::Open => self.open(),
            Button::Remove => {
                if let Some(entry) = self.entry().cloned()
                    && self.enabled(Button::Remove)
                {
                    self.ask(Change::Remove, entry);
                }
                Action::None
            }
            Button::Yes => self.answer(true),
            Button::No => self.answer(false),
        }
    }

    fn command(&mut self, command: &str) -> Action {
        match command {
            "exit" => return Action::Close,
            "about" => return Action::About,
            "help" => {
                let help = concat!(
                    "Pick a program and choose Install.\n",
                    "You see what it asks for first.\n",
                    "No program here gets the network.\n",
                    "Arrows select. Enter installs or opens.\n",
                    "F5 looks for new programs. Esc stops."
                );
                return Action::Message(TITLE.into(), help.into());
            }
            _ => {}
        }
        // A question is waiting. Answer it before starting something else.
        if self.confirm.is_some() {
            return Action::None;
        }
        match command {
            "refresh" => self.refresh(),
            "stop" => self.stop(),
            "install" | "update" => return self.get(),
            "remove" => return self.press(Button::Remove),
            "open" => return self.open(),
            _ => {}
        }
        Action::None
    }

    fn key(&mut self, key: Key, w: i32, h: i32) -> Action {
        if let Some(confirm) = &mut self.confirm {
            match key {
                Key::Tab | Key::Left | Key::Right => confirm.cancel = !confirm.cancel,
                Key::Enter | Key::Space => {
                    let yes = !confirm.cancel;
                    return self.answer(yes);
                }
                Key::Escape => return self.answer(false),
                Key::F(1) => return self.command("help"),
                _ => {}
            }
            return Action::None;
        }
        let rows = view::Layout::new(w, h).rows();
        let at = self.selected;
        match key {
            Key::Up => self.select(at.saturating_sub(1), rows),
            Key::Down => self.select(at + 1, rows),
            Key::Home => self.select(0, rows),
            Key::End => self.select(usize::MAX, rows),
            Key::PageUp => self.select(at.saturating_sub(rows), rows),
            Key::PageDown => self.select(at + rows, rows),
            Key::Enter if self.enabled(Button::Get) => return self.get(),
            Key::Enter => return self.open(),
            Key::Delete => return self.press(Button::Remove),
            Key::F(1) => return self.command("help"),
            Key::F(5) => self.refresh(),
            Key::Escape => self.stop(),
            _ => {}
        }
        Action::None
    }
}

impl App for Shareware {
    fn title(&self) -> String {
        TITLE.into()
    }

    fn menus(&self) -> Vec<Menu> {
        let asking = self.confirm.is_some();
        let can = |b| !asking && self.enabled(b);
        let update = self.entry().is_some_and(|e| state(e) == State::Outdated);
        vec![
            (
                "&File",
                vec![
                    Item::new("&Check for New Programs\tF5", "refresh")
                        .enabled(!asking && self.fetch.is_some()),
                    Item::new("&Stop\tEsc", "stop")
                        .enabled(self.download.is_some() || self.refreshing.is_some()),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Program",
                vec![
                    Item::new("&Install...", "install").enabled(can(Button::Get) && !update),
                    Item::new("&Update", "update").enabled(can(Button::Get) && update),
                    Item::new("&Remove...\tDel", "remove").enabled(can(Button::Remove)),
                    Item::sep(),
                    Item::new("&Open", "open").enabled(can(Button::Open)),
                ],
            ),
            (
                "&Help",
                vec![
                    Item::new("&Contents\tF1", "help"),
                    Item::sep(),
                    Item::new("&About Shareware...", "about"),
                ],
            ),
        ]
    }

    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, _now: u64) {
        self.paint(c, r, active);
    }

    fn needs_paint(&self) -> bool {
        self.repaint
    }

    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        let layout = view::Layout::new(w, h);
        match e {
            Event::Tick(_) => return self.poll(),
            Event::Command(command) => return self.command(command),
            Event::Key(key, _) => return self.key(key, w, h),
            Event::Down(x, y, Mouse::Left, _, clicks) => {
                self.pressed = self.button_at(&layout, x, y);
                if self.pressed.is_some() || self.confirm.is_some() {
                    return Action::None;
                }
                if let Some(row) = layout.row_at(x, y).map(|n| n + self.top)
                    && row < self.list.len()
                {
                    self.select(row, layout.rows());
                    if clicks == 2 {
                        return self.key(Key::Enter, w, h);
                    }
                } else if let Some(step) = self.scroll_at(&layout, x, y) {
                    self.scroll(step, layout.rows());
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                if let Some(button) = self.pressed.take()
                    && self.button_at(&layout, x, y) == Some(button)
                {
                    return self.press(button);
                }
            }
            Event::Scroll(_, _, _, dy, _) if self.confirm.is_none() => {
                self.scroll(-dy as isize, layout.rows())
            }
            Event::Blur => self.pressed = None,
            _ => {}
        }
        Action::None
    }
}
