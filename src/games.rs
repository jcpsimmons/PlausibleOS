//! PlausibleOS originals. Nothing here is translated from Windows or from
//! another game: both follow the public rules of their genre, with their own
//! art. To add a game, add a [`Game`] variant and its [`Info`] row. The
//! registry supplies the icon, Program Manager entry, window and Help book.
//! See docs/GAMES.md.
pub mod art;
pub mod declassify;
pub mod help;
pub mod panel;
pub mod patience;
pub mod rng;
pub mod skifree;

use crate::{api::App, gdi::Rect, help::topics::Book, icons::Icon};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Game {
    Patience,
    Declassify,
    Ski,
}

pub struct Info {
    pub name: &'static str,
    /// The name File, Run accepts and Program Manager saves in profiles.
    pub command: &'static str,
    /// Frame on a 640 by 480 desktop, then the smallest frame.
    pub window: Rect,
    pub min: (i32, i32),
    /// The app sizes its own window, so it has no maximize box or sizing frame.
    pub fixed: bool,
    pub(crate) icon: fn() -> &'static Icon,
    /// `dir` is the profile folder, or None for a headless session which
    /// reads and writes nothing and deals in a fixed order.
    pub(crate) create: fn(Option<&Path>) -> Box<dyn App>,
    pub(crate) help: fn() -> &'static Book,
}

static PATIENCE: Info = Info {
    name: "Janus Patience",
    command: "PATIENCE.EXE",
    window: Rect::new(12, 6, 616, 462),
    min: (520, 400),
    fixed: false,
    icon: art::patience_icon,
    create: |dir| Box::new(patience::Patience::new(dir.map(|d| d.join("PATIENCE.INI")))),
    help: help::patience,
};
static DECLASSIFY: Info = Info {
    name: "Declassify",
    command: "DECLASS.EXE",
    window: Rect::new(146, 100, 348, 274),
    min: (348, 220),
    fixed: true,
    icon: art::declassify_icon,
    create: |dir| {
        Box::new(declassify::Declassify::new(
            dir.map(|d| d.join("DECLASS.INI")),
        ))
    },
    help: help::declassify,
};
static SKI: Info = Info {
    name: "Plausible Ski",
    command: "SKI.EXE",
    window: Rect::new(8, 9, 624, 462),
    min: (624, 462),
    fixed: true,
    icon: skifree::art::icon,
    create: |dir| Box::new(skifree::Ski::new(dir.map(|d| d.join("SKI.INI")))),
    help: help::ski,
};

impl Game {
    /// Program Manager shows these in this order.
    pub const ALL: [Game; 3] = [Game::Patience, Game::Declassify, Game::Ski];

    pub fn info(self) -> &'static Info {
        match self {
            Self::Patience => &PATIENCE,
            Self::Declassify => &DECLASSIFY,
            Self::Ski => &SKI,
        }
    }

    pub(crate) fn create(self, profile: Option<PathBuf>) -> Box<dyn App> {
        (self.info().create)(profile.as_deref().and_then(Path::parent))
    }
}

/// `Key=Value` lines in the app's own profile folder.
pub(crate) fn load_values(path: &Path) -> Vec<(String, String)> {
    crate::kernel::read_file(path, 64 * 1024)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(|text| {
            text.lines()
                .filter_map(|line| line.split_once('='))
                .map(|(k, v)| (k.into(), v.into()))
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn save_values(path: &Path, values: &[(String, String)]) -> Result<(), String> {
    let text: String = values.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    if let Some(parent) = path.parent() {
        crate::platform::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    crate::kernel::write_file(path, text.as_bytes())
}

/// A live session starts somewhere new. A headless one starts at number 1.
pub(crate) fn first_number(live: bool) -> u32 {
    if !live {
        return 1;
    }
    let seed = crate::platform::random().map_or(1, |n| n as u64);
    (rng::Rng::new(seed).next() % 999_999) as u32 + 1
}
