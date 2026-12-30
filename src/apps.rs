//! Third-party apps. A `.pos` package holds a manifest and one WebAssembly
//! module. Installed packages live as single files in the profile's Apps
//! folder and launch through `Kind::App`, on the same window, focus, menu
//! and paint path as the programs in this crate. docs/APPS.md is the
//! contract for package authors and for callers of this module.
//!
//! The functions here belong to the desktop's thread. The catalog and the
//! list of running apps are thread-local, which keeps headless desktops in
//! parallel tests apart. `Package` has no such tie: parse one anywhere.
pub mod abi;
mod cli;
// Without an interpreter nothing calls into the guest boundary.
#[cfg_attr(not(feature = "apps"), allow(dead_code))]
mod io;
mod live;
mod package;
#[cfg(feature = "apps")]
mod runtime;
#[cfg(not(feature = "apps"))]
#[path = "apps/runtime_off.rs"]
mod runtime;

pub use cli::command_line;
pub use io::DATA_LIMIT;
pub(crate) use package::icon as decode_icon;
pub use package::{
    Capability, ICON_LIMIT, MANIFEST_LIMIT, MODULE_LIMIT, Manifest, PACKAGE_LIMIT, Package,
    WindowSpec,
};
pub use runtime::{CALL_FUEL, MEMORY_LIMIT};

use crate::{api::App, gdi::*, icons::Icon};
use live::{GuestWindow, Live};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    rc::{Rc, Weak},
    sync::{LazyLock, Mutex},
};

/// Program Manager holds 50 items in a group.
pub const APP_LIMIT: usize = 50;

/// A stable 'static copy of a short string. Built-in menus, kinds and file
/// filters are 'static, and this lets installed apps share those types.
fn intern(s: &str) -> &'static str {
    static STRINGS: LazyLock<Mutex<HashSet<&'static str>>> = LazyLock::new(Mutex::default);
    let mut set = STRINGS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(old) = set.get(s) {
        return old;
    }
    let new: &'static str = Box::leak(s.into());
    set.insert(new);
    new
}

/// Reverse-DNS app identifier, such as `com.example.hello`.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AppId(&'static str);

impl std::fmt::Debug for AppId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::fmt::Display for AppId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl AppId {
    /// Two to six dot-separated parts, each starting with a lowercase letter
    /// and continuing with letters, digits or hyphens. At most 64 bytes. The
    /// last part cannot be a program extension such as `exe`.
    pub fn valid(s: &str) -> bool {
        let parts: Vec<_> = s.split('.').collect();
        s.len() <= 64
            && (2..=6).contains(&parts.len())
            && parts.iter().all(|p| {
                p.starts_with(|c: char| c.is_ascii_lowercase())
                    && !p.ends_with('-')
                    && p.bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
            && !matches!(
                parts[parts.len() - 1],
                "exe" | "com" | "pif" | "bat" | "wri" | "pos"
            )
    }
    pub fn new(s: &str) -> Option<Self> {
        Self::valid(s).then(|| Self(intern(s)))
    }
    pub fn as_str(self) -> &'static str {
        self.0
    }
    /// Display name, or the id when the app is not installed.
    pub fn name(self) -> &'static str {
        CATALOG.with_borrow(|c| {
            c.entries
                .get(&self)
                .map_or(self.0, |e| intern(&e.manifest.name))
        })
    }
}

/// One installed app, as returned by `list`.
#[derive(Clone, Debug)]
pub struct Installed {
    pub id: AppId,
    pub manifest: Rc<Manifest>,
}

/// What the running windows of an app are doing.
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub windows: usize,
    /// Why a window was stopped, if one was.
    pub fault: Option<String>,
    /// Lines written with the `log` import, oldest first.
    pub log: Vec<String>,
}

struct Entry {
    manifest: Rc<Manifest>,
    icon: Option<Box<Icon>>,
}

#[derive(Default)]
struct Catalog {
    root: Option<PathBuf>,
    entries: BTreeMap<AppId, Entry>,
    generation: u64,
    live: Vec<Weak<RefCell<Live>>>,
}

impl Catalog {
    fn insert(&mut self, p: &Package) {
        self.entries.insert(
            p.id(),
            Entry {
                manifest: Rc::new(p.manifest.clone()),
                icon: p.icon.clone(),
            },
        );
        self.generation += 1;
    }
}

thread_local! {
    static CATALOG: RefCell<Catalog> = RefCell::default();
}

/// Use `root` as this session's Apps folder and read what is in it. A file
/// that does not validate is skipped and reported on stderr.
pub fn attach(root: PathBuf) {
    CATALOG.with_borrow_mut(|c| {
        c.root = Some(root);
        c.entries.clear();
        c.generation += 1;
    });
    refresh();
}

/// Read the Apps folder again, for packages changed by another process.
pub fn refresh() {
    let Some(root) = root() else { return };
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&root).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "pos") {
            continue;
        }
        let result = path
            .file_stem()
            .and_then(|s| AppId::new(s.to_str()?))
            .ok_or_else(|| "The file name is not an app id.".to_owned())
            .and_then(load);
        match result {
            Ok(package) => found.push(package),
            Err(e) => eprintln!("Skipped {}. {e}", path.display()),
        }
    }
    found.sort_by_key(Package::id);
    CATALOG.with_borrow_mut(|c| {
        c.entries.clear();
        c.generation += 1;
        for package in found.iter().take(APP_LIMIT) {
            c.insert(package);
        }
    });
}

/// The attached Apps folder. Headless desktops have none.
pub fn root() -> Option<PathBuf> {
    CATALOG.with_borrow(|c| c.root.clone())
}

fn file(id: AppId) -> Result<PathBuf, String> {
    root()
        .map(|r| r.join(format!("{id}.pos")))
        .ok_or_else(|| "This session has no Apps folder.".into())
}

fn load(id: AppId) -> Result<Package, String> {
    let package = Package::parse(&crate::kernel::read_file(&file(id)?, PACKAGE_LIMIT)?)?;
    if package.id() != id {
        return Err(format!("The package {id} contains {}.", package.id()));
    }
    Ok(package)
}

/// Changes whenever the set of installed apps may have changed.
pub(crate) fn generation() -> u64 {
    CATALOG.with_borrow(|c| c.generation)
}

/// Installed apps in id order.
pub fn list() -> Vec<Installed> {
    CATALOG.with_borrow(|c| {
        c.entries
            .iter()
            .map(|(&id, e)| Installed {
                id,
                manifest: e.manifest.clone(),
            })
            .collect()
    })
}

/// Find an installed app by id or by its display name, ignoring case.
pub fn find(text: &str) -> Option<AppId> {
    CATALOG.with_borrow(|c| {
        c.entries
            .iter()
            .find(|(id, _)| id.0.eq_ignore_ascii_case(text))
            .or_else(|| {
                c.entries
                    .iter()
                    .find(|(_, e)| e.manifest.name.eq_ignore_ascii_case(text))
            })
            .map(|(&id, _)| id)
    })
}

/// Validate a `.pos` package and install it. This never replaces an app: an
/// id that is already installed is an error, and `replacement` describes what
/// to ask the user. Any error leaves the disk and the catalog as they were.
pub fn install(bytes: &[u8]) -> Result<AppId, String> {
    install_package(&Package::parse(bytes)?)
}

/// `install` for a parsed package.
pub fn install_package(package: &Package) -> Result<AppId, String> {
    if let Some(r) = replacement(package) {
        return Err(format!(
            "{} ({}) is already installed.",
            r.installed.name, r.id
        ));
    }
    write(package)
}

/// Everything a package asks for, one fact to a line. The author comes last
/// and in quotes because the package can put any words there.
fn claims(m: &Manifest) -> String {
    let list = |v: Vec<&str>| match v[..] {
        [] => "none".to_owned(),
        _ => v.join(", "),
    };
    let access = list(m.capabilities.iter().map(|c| c.name()).collect());
    let mut s = format!("App id: {}\nAccess: {access}\n", m.id);
    let types = list(m.extensions.iter().map(String::as_str).collect());
    s += &format!("File types: {types}\n");
    let kept: Vec<_> = m
        .extensions
        .iter()
        .map(String::as_str)
        .filter(|e| crate::desktop::is_built_in_type(e))
        .collect();
    if !kept.is_empty() {
        s += &format!("Built-in programs still open: {}\n", kept.join(", "));
    }
    let author = plain(&m.author);
    if author.is_empty() {
        s + "Author: not stated"
    } else {
        s + &format!("Author, by its own account: \"{author}\"")
    }
}

/// Runs of spaces could push text onto a line of its own in a question.
fn plain(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The question to ask before installing this package, new or replacing.
/// It names the version, author, id, every capability and every file type.
pub fn install_question(package: &Package) -> String {
    let m = &package.manifest;
    replacement(package).map_or_else(
        || format!("Install {} {}?\n\n{}", plain(&m.name), m.version, claims(m)),
        |r| r.question(),
    )
}

/// Fails when another installed app already opens a file type this package
/// claims. Every install function makes this check. Types that belong to
/// built-in programs do not count, since no app opens those by default.
pub fn check_file_types(package: &Package) -> Result<(), String> {
    CATALOG.with_borrow(|c| {
        for e in &package.manifest.extensions {
            if crate::desktop::is_built_in_type(e) {
                continue;
            }
            let holder = c
                .entries
                .iter()
                .find(|(id, other)| **id != package.id() && other.manifest.extensions.contains(e));
            if let Some((id, other)) = holder {
                return Err(format!(
                    "The file type {e} belongs to {} ({id}). Remove that app first.",
                    other.manifest.name
                ));
            }
        }
        Ok(())
    })
}

/// What the user must agree to before a package replaces an installed app.
#[derive(Clone, Debug)]
pub struct Replacement {
    pub id: AppId,
    pub installed: Rc<Manifest>,
    pub offered: Manifest,
    /// Capabilities the installed copy does not have.
    pub added: Vec<Capability>,
    /// File types the installed copy does not claim.
    pub added_extensions: Vec<String>,
    /// Open windows, whose state and documents a reload hands over.
    pub windows: usize,
}

impl Replacement {
    /// The question to show, ready for a message box.
    pub fn question(&self) -> String {
        let (old, new) = (&self.installed, &self.offered);
        let mut s = format!(
            "Replace {} {} with {} {}?\n",
            plain(&old.name),
            old.version,
            plain(&new.name),
            new.version
        );
        if !self.added.is_empty() {
            let names: Vec<_> = self.added.iter().map(|c| c.name()).collect();
            s += &format!("\nNew access: {}", names.join(", "));
        }
        if !self.added_extensions.is_empty() {
            s += &format!("\nNew file types: {}", self.added_extensions.join(", "));
        }
        s += &format!("\n{}", claims(new));
        if self.windows > 0 {
            s += "\n\nThe app is open. The new version takes over its window and document.";
        }
        s
    }
}

/// None when the package's id is free and `install` will accept it.
pub fn replacement(package: &Package) -> Option<Replacement> {
    let id = package.id();
    let installed = CATALOG.with_borrow(|c| c.entries.get(&id).map(|e| e.manifest.clone()))?;
    let offered = package.manifest.clone();
    Some(Replacement {
        id,
        added: offered
            .capabilities
            .iter()
            .copied()
            .filter(|&c| !installed.has(c))
            .collect(),
        added_extensions: offered
            .extensions
            .iter()
            .filter(|e| !installed.extensions.contains(e))
            .cloned()
            .collect(),
        installed,
        offered,
        windows: running(id).len(),
    })
}

/// Install, replacing any older copy. Call this only after the user has
/// agreed to this package. Windows running an older copy keep it until
/// `reload`.
pub fn install_approved(package: &Package) -> Result<AppId, String> {
    write(package)
}

/// Reload any open windows, then install, replacing any older copy. Call
/// this only after the user has agreed to this package: the new module
/// receives the old one's state and document. If an open window refuses the
/// module, the installed copy is left alone as well.
pub fn install_and_reload_approved(package: &Package) -> Result<(AppId, usize), String> {
    check_file_types(package)?;
    let windows = reload_package(package)?;
    Ok((write(package)?, windows))
}

fn write(package: &Package) -> Result<AppId, String> {
    check_file_types(package)?;
    let id = package.id();
    let path = file(id)?;
    let bytes = package.encode()?;
    CATALOG.with_borrow(|c| {
        if c.entries.len() >= APP_LIMIT && !c.entries.contains_key(&id) {
            return Err(format!("At most {APP_LIMIT} apps can be installed."));
        }
        Ok(())
    })?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}\n{e}", dir.display()))?;
    }
    // One file, written beside the target and renamed over it. There is no
    // moment at which half an app is installed.
    crate::kernel::write_file(&path, &bytes)?;
    CATALOG.with_borrow_mut(|c| c.insert(package));
    Ok(id)
}

/// Remove an installed app. Its open windows keep running until closed.
pub fn uninstall(id: AppId) -> Result<(), String> {
    let path = file(id)?;
    std::fs::remove_file(&path).map_err(|e| format!("{}\n{e}", path.display()))?;
    CATALOG.with_borrow_mut(|c| {
        c.entries.remove(&id);
        c.generation += 1;
    });
    Ok(())
}

fn running(id: AppId) -> Vec<Rc<RefCell<Live>>> {
    CATALOG.with_borrow_mut(|c| {
        c.live.retain(|w| w.strong_count() > 0);
        c.live
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|l| l.try_borrow().is_ok_and(|l| l.id == id))
            .collect()
    })
}

/// Swap the installed module into every open window of the app and keep the
/// windows. Returns how many changed. If the new module fails to start or
/// to paint, that window keeps its old module and the reason is returned.
pub fn reload(id: AppId) -> Result<usize, String> {
    reload_package(&load(id)?)
}

/// `reload` with a package that need not be installed. The new module gets
/// the old one's state and document, so the user must have agreed to it.
pub fn reload_package(package: &Package) -> Result<usize, String> {
    let windows = running(package.id());
    for live in &windows {
        live.borrow_mut().reload(package)?;
    }
    Ok(windows.len())
}

/// Run a package offscreen for a moment and report what stops it, if
/// anything does. Installs nothing and opens nothing. Its requests for
/// dialogs, message boxes and the clipboard are dropped.
pub fn rehearse(package: &Package) -> Result<(), String> {
    Live::rehearse(package)
}

/// The steps a test run took and the work they cost.
#[cfg(test)]
pub(crate) fn rehearsal(package: &Package) -> Result<(i32, u64), String> {
    Live::rehearsal(package)
}

/// Open windows, the last fault and the log of one app.
pub fn status(id: AppId) -> Status {
    let mut s = Status::default();
    for live in running(id) {
        let live = live.borrow();
        s.windows += 1;
        s.log.extend(live.log());
        s.fault = live.fault.clone().or(s.fault);
    }
    s
}

fn open(id: AppId, package: Result<Package, String>) -> Box<dyn App> {
    let live = Rc::new(RefCell::new(Live::new(id, package)));
    CATALOG.with_borrow_mut(|c| c.live.push(Rc::downgrade(&live)));
    Box::new(GuestWindow::new(live))
}

/// Window factory for `Kind::App`. A package that will not start still gets
/// a window, which reports the reason.
pub(crate) fn create(id: AppId) -> Box<dyn App> {
    open(id, load(id))
}

/// Window factory for a package that is not installed.
pub(crate) fn preview(package: Package) -> Box<dyn App> {
    open(package.id(), Ok(package))
}

pub(crate) fn draw_icon(c: &mut Canvas, x: i32, y: i32, id: AppId) {
    let drawn = CATALOG.with_borrow(|catalog| {
        let icon = catalog.entries.get(&id).and_then(|e| e.icon.as_deref());
        if let Some(icon) = icon {
            c.artwork(x, y, 32, 32, icon);
        }
        icon.is_some()
    });
    if drawn {
        return;
    }
    // A plain window for apps that bring no icon.
    let r = Rect::new(x + 3, y + 5, 26, 22);
    c.rectangle(r, Some(BLACK), Some(WHITE));
    c.fill(Rect::new(r.x + 1, r.y + 1, r.w - 2, 5), NAVY);
    c.line(r.x, r.y + 6, r.right() - 1, r.y + 6, BLACK);
    c.line(r.x + 1, r.bottom(), r.right(), r.bottom(), DARK);
    c.line(r.right(), r.y + 1, r.right(), r.bottom(), DARK);
    for (i, w) in [16, 12, 18].into_iter().enumerate() {
        let y = r.y + 10 + i as i32 * 4;
        c.line(r.x + 4, y, r.x + 3 + w, y, DARK);
    }
}

/// The installed app that claims a file extension, first by id.
pub(crate) fn for_extension(extension: &str) -> Option<AppId> {
    CATALOG.with_borrow(|c| {
        c.entries
            .iter()
            .find(|(_, e)| {
                e.manifest
                    .extensions
                    .iter()
                    .any(|x| x.eq_ignore_ascii_case(extension))
            })
            .map(|(&id, _)| id)
    })
}

/// True for a path USER should install instead of opening as a document.
pub(crate) fn is_package(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pos"))
}

#[cfg(test)]
mod tests;
