//! Asset packs. The executable embeds one pack, `assets/pdl`, drawn and
//! written for PlausibleOS. A second pack can be a folder with the same
//! relative names, chosen at launch. Anything the folder leaves out comes
//! from the embedded pack, so a pack may replace a single icon.
//!
//! The interface runs on one thread. The active pack is therefore a thread
//! setting with a process-wide default, and parallel tests can each pick
//! their own. Decoded art is kept once per pack, not once per process.
use crate::gdi::FACES;
use std::{
    cell::Cell,
    collections::HashMap,
    fs,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, OnceLock, RwLock},
};

mod check;
#[cfg(test)]
mod tests;

/// A file bigger than this is not an icon, a font or a Help library.
const LIMIT: u64 = 16 * 1024 * 1024;
pub(crate) const WALLPAPER: &str = "control/wallpaper/";

// Paths are relative to embedded.rs, where the list is.
macro_rules! embed {
    ($($name:literal,)*) => {
        &[$(($name, include_bytes!(concat!("../../assets/pdl/", $name)))),*]
    };
}
/// The complete list of pack files in the shipped executable.
/// `assets/manifest.tsv` describes each one and the tests compare the two.
pub static EMBEDDED: &[(&str, &[u8])] = include!("assets/embedded.rs");

pub struct Pack {
    id: usize,
    root: Option<PathBuf>,
    files: HashMap<&'static str, &'static [u8]>,
    strikes: [&'static [u8]; FACES.len()],
    wallpapers: Vec<(&'static str, &'static [u8])>,
    replaced: usize,
}

static BUILTIN: LazyLock<&'static Pack> = LazyLock::new(|| {
    let wallpapers = EMBEDDED
        .iter()
        .filter_map(|&(name, bytes)| Some((name.strip_prefix(WALLPAPER)?, bytes)))
        .collect();
    Box::leak(Box::new(Pack::build(
        0,
        None,
        EMBEDDED.iter().copied().collect(),
        wallpapers,
        0,
    )))
});
static FOLDERS: Mutex<Vec<&'static Pack>> = Mutex::new(Vec::new());
static PROCESS: OnceLock<&'static Pack> = OnceLock::new();
thread_local! {
    static CURRENT: Cell<Option<&'static Pack>> = const { Cell::new(None) };
}

impl Pack {
    fn build(
        id: usize,
        root: Option<PathBuf>,
        files: HashMap<&'static str, &'static [u8]>,
        wallpapers: Vec<(&'static str, &'static [u8])>,
        replaced: usize,
    ) -> Self {
        let strikes = FACES.map(|name| files[format!("fonts/{name}.bin").as_str()]);
        Self {
            id,
            root,
            files,
            strikes,
            wallpapers,
            replaced,
        }
    }

    /// The PDL pack inside the executable.
    pub fn builtin() -> &'static Self {
        &BUILTIN
    }

    /// Read a pack folder. Every file with a known name is checked before
    /// any is used, so a damaged icon is an error here and not a crash later.
    /// Unknown names are ignored. A pack stays in memory until exit.
    pub fn open(folder: &Path) -> Result<&'static Self, String> {
        let root = folder
            .canonicalize()
            .map_err(|e| format!("Cannot open the asset folder {}: {e}", folder.display()))?;
        let mut packs = FOLDERS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pack) = packs.iter().find(|p| p.root.as_ref() == Some(&root)) {
            return Ok(pack);
        }
        let mut files = Self::builtin().files.clone();
        let mut replaced = 0;
        for &(name, original) in EMBEDDED {
            if name.starts_with(WALLPAPER) {
                continue;
            }
            if let Some(bytes) = read(&root.join(name))? {
                let bytes: &'static [u8] = bytes.leak();
                check::file(name, bytes, original).map_err(|e| format!("{name}: {e}"))?;
                files.insert(name, bytes);
                replaced += 1;
            }
        }
        let mut wallpapers = wallpapers(&root.join(WALLPAPER))?;
        replaced += wallpapers.len();
        if replaced == 0 {
            return Err(format!(
                "{} has no PlausibleOS assets. Expected folders such as icons, cursors and fonts.",
                folder.display()
            ));
        }
        if wallpapers.is_empty() {
            wallpapers.clone_from(&Self::builtin().wallpapers);
        }
        let pack: &'static Self = Box::leak(Box::new(Self::build(
            packs.len() + 1,
            Some(root),
            files,
            wallpapers,
            replaced,
        )));
        packs.push(pack);
        Ok(pack)
    }

    /// None for the pack inside the executable.
    pub fn folder(&self) -> Option<&Path> {
        self.root.as_deref()
    }
    /// How many files came from the folder.
    pub fn replaced(&self) -> usize {
        self.replaced
    }
    pub fn bytes(&self, name: &str) -> &'static [u8] {
        self.files
            .get(name)
            .unwrap_or_else(|| panic!("{name} is missing from src/assets/embedded.rs"))
    }
    pub(crate) fn strike(&self, face: usize) -> &'static [u8] {
        self.strikes[face]
    }
    pub(crate) fn wallpapers(&self) -> &[(&'static str, &'static [u8])] {
        &self.wallpapers
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let error = |e: std::io::Error| format!("{}: {e}", path.display());
    match fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(error(e)),
        Ok(m) if !m.is_file() || m.len() > LIMIT => {
            Err(format!("{}: not a usable asset file", path.display()))
        }
        Ok(_) => fs::read(path).map(Some).map_err(error),
    }
}

fn wallpapers(folder: &Path) -> Result<Vec<(&'static str, &'static [u8])>, String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Ok(vec![]);
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .map(|name| name.to_ascii_uppercase())
        .filter(|name| name.ends_with(".BMP") && !name.starts_with('.'))
        .collect();
    names.sort_unstable();
    let mut list = vec![];
    for name in names {
        if let Some(bytes) = read(&folder.join(&name))? {
            crate::control::check_wallpaper(&bytes).map_err(|e| format!("{name}: {e}"))?;
            list.push((&*name.leak(), &*bytes.leak()));
        }
    }
    Ok(list)
}

/// Library unit tests compare against Windows 3.1 captures. They select the
/// classic folder here, once. Tests of the PDL look call `select`.
#[cfg(test)]
fn initial() -> &'static Pack {
    static CLASSIC: LazyLock<&'static Pack> = LazyLock::new(classic_for_tests);
    &CLASSIC
}
#[cfg(not(test))]
fn initial() -> &'static Pack {
    Pack::builtin()
}

/// The classic folder in the source tree, or the one PLAUSIBLEOS_CLASSIC
/// names. Only tests and developer tools call this. The app never does.
pub fn classic_for_tests() -> &'static Pack {
    let folder = std::env::var_os("PLAUSIBLEOS_CLASSIC").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/classic"),
        PathBuf::from,
    );
    Pack::open(&folder).unwrap_or_else(|e| {
        panic!(
            "{e}\nThe reference tests need the classic pack. Set PLAUSIBLEOS_CLASSIC to its folder."
        )
    })
}

pub fn current() -> &'static Pack {
    CURRENT.get().unwrap_or_else(|| {
        let pack = PROCESS.get().copied().unwrap_or_else(initial);
        CURRENT.set(Some(pack));
        pack
    })
}

pub(crate) fn text(name: &str) -> &'static str {
    std::str::from_utf8(current().bytes(name)).expect("checked text asset")
}

/// Choose the pack for this thread. Call before creating a Desktop, because
/// settings lists are read from the pack when a desktop starts.
pub fn select(pack: &'static Pack) {
    CURRENT.set(Some(pack));
}

/// Choose the pack for the whole process, at launch.
pub fn install(pack: &'static Pack) {
    let _ = PROCESS.set(pack);
    select(pack);
}

/// Set when the folder in the settings directory could not be used.
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);
pub fn take_problem() -> Option<String> {
    PROBLEM.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Pick the launch pack. `--assets` wins, then PLAUSIBLEOS_ASSETS, then an
/// Assets folder beside the app's settings. A folder named on purpose must
/// work. A bad settings folder falls back to the PDL pack and says so.
/// Command-line exports and snapshots leave the settings folder alone.
pub fn launch(flag: Option<&Path>, settings: Option<&Path>) -> Result<(), String> {
    let named = flag.map(Path::to_owned).or_else(|| {
        std::env::var_os("PLAUSIBLEOS_ASSETS")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    });
    if let Some(folder) = named {
        install(Pack::open(&folder)?);
    } else if let Some(folder) = settings.map(|p| p.join("Assets"))
        && folder.is_dir()
    {
        match Pack::open(&folder) {
            Ok(pack) => install(pack),
            Err(e) => *PROBLEM.lock().unwrap_or_else(|e| e.into_inner()) = Some(e),
        }
    }
    Ok(())
}

/// A value decoded from the current pack on first use, then kept.
/// It dereferences like the LazyLock it replaces.
pub(crate) struct Asset<T: 'static> {
    make: fn(&'static Pack) -> T,
    ready: RwLock<Vec<Option<&'static T>>>,
}
impl<T> Asset<T> {
    pub const fn new(make: fn(&'static Pack) -> T) -> Self {
        Self {
            make,
            ready: RwLock::new(Vec::new()),
        }
    }
}
impl<T: Send + Sync> Asset<T> {
    pub fn get(&self) -> &'static T {
        let pack = current();
        let ready = self.ready.read().unwrap_or_else(|e| e.into_inner());
        if let Some(Some(value)) = ready.get(pack.id) {
            return value;
        }
        drop(ready);
        // Decode without the lock. An asset may be built from another one.
        let value: &'static T = Box::leak(Box::new((self.make)(pack)));
        let mut ready = self.ready.write().unwrap_or_else(|e| e.into_inner());
        if ready.len() <= pack.id {
            ready.resize(pack.id + 1, None);
        }
        ready[pack.id].get_or_insert(value)
    }
}
impl<T: Send + Sync> Deref for Asset<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.get()
    }
}
