//! Shareware, the catalog of `.pos` apps. It lists the registry in `catalog/`,
//! shows what an app asks for and hands verified bytes to `crate::apps`.
//! A copy of the index and the seed packages ship inside the program, so
//! browsing and installing those works with the network off.
#[cfg_attr(target_family = "wasm", path = "shareware/fetch_web.rs")]
mod fetch;
pub mod registry;
mod view;
pub use fetch::Fetch;

use crate::{
    api::*,
    apps::{self, AppId, Capability, Package},
    gdi::*,
    icons::Icon,
};
use fetch::Job;
use registry::Entry;
use std::rc::Rc;

const TITLE: &str = "Shareware";
const TOO_BIG: &str = "The download is larger than the catalog allows.";

fn https_only(url: &str) -> Result<(), String> {
    if !url.starts_with("https://") || url.chars().any(char::is_control) {
        return Err("The catalog only downloads over HTTPS.".into());
    }
    Ok(())
}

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

/// One line of a question, and how to set it.
struct Line {
    text: String,
    bold: bool,
    /// Leave space above.
    gap: bool,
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
    /// A first install is asked about once the package is in hand.
    package: Option<Box<Package>>,
    /// Keyboard focus is on Cancel.
    cancel: bool,
}

impl Confirm {
    /// The name in the title bar: the installed one when it is being removed.
    fn name(&self) -> &str {
        match (self.change, &self.before.manifest) {
            (Change::Remove, Some(m)) => &m.name,
            _ => &self.entry.name,
        }
    }

    fn verb(&self) -> &'static str {
        match self.change {
            Change::Install => "Install",
            Change::Update => "Update",
            Change::Remove => "Remove",
        }
    }

    fn lines(&self) -> Vec<Line> {
        // A first install shows the words every install shows.
        if let Some(package) = &self.package {
            return loader_lines(&apps::install_question(package));
        }
        let mut lines = Vec::new();
        let mut add = |text: String, bold: bool, gap: bool| {
            lines.push(Line { text, bold, gap });
        };
        let (entry, old) = (&self.entry, self.before.manifest.as_deref());
        let (version, author) = match (self.change, old) {
            (Change::Remove, Some(m)) => (&m.version, &m.author),
            _ => (&entry.version, &entry.author),
        };
        let heading = format!("{} {} {version}?", self.verb(), self.name());
        add(heading, true, false);
        add(format!("By {author}"), false, false);
        add(format!("App id: {}", entry.id), false, false);
        if self.change == Change::Remove {
            add("Files you saved with it stay.".into(), false, true);
            return lines;
        }
        if entry.capabilities.is_empty() {
            let nothing = "It asks for nothing beyond its own window.";
            add(nothing.into(), false, true);
        } else {
            add("It will be allowed to:".into(), false, true);
        }
        for &c in &entry.capabilities {
            let new = old.is_some_and(|m| !m.has(c));
            let mark = if new { " (new)" } else { "" };
            add(format!("{}{mark}", explain(c)), true, false);
        }
        if !entry.extensions.is_empty() {
            let types: Vec<_> = entry
                .extensions
                .iter()
                .map(|e| {
                    let new = old.is_some_and(|m| !m.extensions.contains(e));
                    format!(".{e}{}", if new { " (new)" } else { "" })
                })
                .collect();
            add(
                format!("It opens files ending {}", types.join(", ")),
                true,
                false,
            );
        }
        add("It cannot reach the network.".into(), false, true);
        if let Some(old) = old {
            if old.name != entry.name {
                add(format!("It replaces {}.", old.name), false, false);
            }
            if self.before.open {
                let open = "It is open. The new version takes over its window and document.";
                add(open.into(), false, true);
            }
        }
        lines
    }
}

/// The app loader's question, with the one thing a catalog app cannot do.
fn loader_lines(question: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut gap = false;
    for text in question.lines() {
        if text.is_empty() {
            gap = true;
            continue;
        }
        let bold = lines.is_empty() || text.starts_with("Access:");
        lines.push(Line {
            text: text.into(),
            bold,
            gap: std::mem::take(&mut gap),
        });
    }
    lines.push(Line {
        text: "It cannot reach the network.".into(),
        bold: false,
        gap: true,
    });
    lines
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
    refreshing: Option<Job<Vec<u8>>>,
    download: Option<(Job<Package>, Entry, Before)>,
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

    /// The words of the question on screen.
    pub fn question(&self) -> Option<String> {
        let confirm = self.confirm.as_ref()?;
        let lines: Vec<_> = confirm.lines().into_iter().map(|l| l.text).collect();
        Some(lines.join("\n"))
    }

    fn entry(&self) -> Option<&Entry> {
        self.list.get(self.selected).map(|l| &l.entry)
    }

    fn refresh(&mut self) {
        let Some(fetch) = &self.fetch else {
            return;
        };
        let (url, limit) = (registry::INDEX_URL, registry::INDEX_LIMIT);
        self.refreshing = Some(Job::download(fetch, url, limit, Ok));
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

    /// Install or update the selection. Both ask first, every time: a first
    /// install after the package arrives, an update before it is fetched.
    fn get(&mut self) -> Action {
        if !self.enabled(Button::Get) {
            return Action::None;
        }
        if let Some(entry) = self.entry().cloned() {
            if state(&entry) == State::Outdated {
                self.ask(Change::Update, entry);
            } else {
                let before = Before::of(&entry);
                return self.begin(entry, before);
            }
        }
        Action::None
    }

    fn ask(&mut self, change: Change, entry: Entry) {
        // Enter should not grant access, or delete, by habit.
        let cancel = change == Change::Remove || !entry.capabilities.is_empty();
        self.confirm = Some(Confirm {
            change,
            before: Before::of(&entry),
            entry,
            package: None,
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
            if confirm.package.is_some() {
                self.status = format!("{} was not installed.", confirm.entry.name);
            }
            return Action::None;
        }
        match (confirm.change, confirm.package) {
            (Change::Remove, _) => self.remove(confirm.entry, confirm.before),
            (_, Some(package)) => self.install(&confirm.entry, &confirm.before, &package),
            (_, None) => self.begin(confirm.entry, confirm.before),
        }
    }

    fn remove(&mut self, entry: Entry, before: Before) -> Action {
        // The question named the installed app, which the listing may not.
        let name = before
            .manifest
            .as_ref()
            .map_or_else(|| entry.name.clone(), |m| m.name.clone());
        let result = if before.still_holds(&entry) {
            AppId::new(&entry.id).map_or(Ok(()), apps::uninstall)
        } else {
            Err("The installed copy changed after you agreed. Try again.".into())
        };
        match result {
            Ok(()) => {
                self.status = format!("{name} is removed.");
                Action::None
            }
            Err(e) => Action::Message(TITLE.into(), format!("{name} was not removed.\n\n{e}")),
        }
    }

    /// Fetch if need be, and check the package, away from the desktop's
    /// thread. Unpacking and compiling a module takes a while.
    fn begin(&mut self, entry: Entry, before: Before) -> Action {
        let listed = entry.clone();
        let seed = self.seeds.iter().find(|(hash, _)| *hash == entry.sha256);
        let job = if let Some(&(_, bytes)) = seed {
            self.status = format!("Installing {}...", entry.name);
            Job::start(move |_| listed.check(bytes))
        } else if let Some(fetch) = &self.fetch {
            self.status = format!("Downloading {}...", entry.name);
            let (url, limit) = (entry.url.clone(), entry.size as usize);
            Job::download(fetch, &url, limit, move |bytes| listed.check(&bytes))
        } else {
            return self.finish(entry, before, Err("The network is off.".into()));
        };
        self.download = Some((job, entry, before));
        Action::None
    }

    /// The checked package has arrived. An update already has its yes.
    fn finish(&mut self, entry: Entry, before: Before, package: Result<Package, String>) -> Action {
        let checked = package.and_then(|package| {
            apps::check_file_types(&package)?;
            Ok(package)
        });
        match checked {
            Err(e) => self.refused(&entry, &e),
            Ok(package) if before.manifest.is_none() && apps::replacement(&package).is_none() => {
                self.status = format!("{} is ready to install.", entry.name);
                // Enter should not grant access by habit.
                let cancel = !entry.capabilities.is_empty();
                self.confirm = Some(Confirm {
                    change: Change::Install,
                    entry,
                    before,
                    package: Some(Box::new(package)),
                    cancel,
                });
                Action::None
            }
            Ok(package) => self.install(&entry, &before, &package),
        }
    }

    fn install(&mut self, entry: &Entry, before: &Before, package: &Package) -> Action {
        // The answer covered what was installed then, and nothing else.
        let result = if !before.still_holds(entry) {
            Err("The installed copy changed after you agreed. Try again.".into())
        } else {
            match apps::replacement(package) {
                None => apps::install_package(package),
                // Only an update the person answered yes to reaches this.
                Some(_) => apps::install_and_reload_approved(package).map(|(id, _)| id),
            }
        };
        match result {
            Ok(_) => {
                self.status = format!("{} {} is installed.", entry.name, entry.version);
                Action::None
            }
            Err(e) => self.refused(entry, &e),
        }
    }

    fn refused(&mut self, entry: &Entry, why: &str) -> Action {
        self.status = format!("{} was not installed.", entry.name);
        Action::Message(TITLE.into(), format!("{}\n\n{why}", self.status))
    }

    /// Collect finished downloads. Called on every tick and never waits.
    fn poll(&mut self) -> Action {
        self.repaint = false;
        if let Some(result) = self.refreshing.as_ref().and_then(|job| job.poll()) {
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
                    "Arrows select. Enter opens or installs.\n",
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
            // Enter and a double click open. Updating takes its button.
            Key::Enter if self.enabled(Button::Open) => return self.open(),
            Key::Enter => return self.get(),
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
