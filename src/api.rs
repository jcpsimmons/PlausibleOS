//! Portable input and app contracts. Coordinates are desktop pixels or client-local pixels.
use crate::gdi::*;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub cmd: bool,
}
impl Mods {
    pub fn shortcut(self) -> bool {
        self.cmd || self.ctrl
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Escape,
    Backspace,
    Delete,
    Tab,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    F(u8),
    Space,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mouse {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone)]
pub enum Input {
    Down(i32, i32, Mouse, Mods),
    Up(i32, i32, Mouse, Mods),
    Move(i32, i32, Mods),
    Scroll(i32, i32, i32, i32, Mods), // point, then dx,dy in lines (positive up)
    Key(Key, Mods),
    KeyUp(Key, Mods),
    Text(String), // typed text only, exclude shortcuts, include space
    Paste(String),
    PasteBitmap(Canvas), // response to GetClipboard
    Tick(u64),           // monotonic ms from launch
    Resize(i32, i32),
    Drop(PathBuf),
    Quit,
    Blur,
    About,
    CheckUpdates,
    Opened(Option<PathBuf>),
    Saved(Option<PathBuf>), // paths from native dialogs, None on cancel
}
#[derive(Debug, Clone)]
pub enum HostAction {
    Print(crate::printing::PrintDocument),
    PrintSetup,
    Quit,
    SetClipboard(String),
    GetClipboard,
    Beep,
    SetClipboardBitmap(Canvas),
    GetClipboardBitmap,
    Browse(String), // user-selected HTTP(S) link in the default Mac browser
    Folder,         // responds with Input::Opened, like the file picker
    Open(Vec<&'static str>),
    Save(String, Vec<&'static str>), // filename, extensions without dot
    Redraw,                          // desktop changed, if app uses this for ticks
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Manager,
    Notepad,
    Paint,
    Calc,
    Clock,
    Files,
    Control,
    Clipboard,
    Charmap,
    Write,
    Calendar,
    Print,
    Prompt,
    Setup,
    Pif,
    Readme,
    Terminal,
    Recorder,
    Cardfile,
    Packager,
    MediaPlayer,
    SoundRecorder,
    Help,
    Pi,
    Browser,
    Shareware,
    /// Opens Janus Navigator at the webring directory.
    Webring,
    /// An installed package. See `crate::apps`.
    App(crate::apps::AppId),
    /// A PlausibleOS original from the registry in src/games.rs.
    Game(crate::games::Game),
}
#[derive(Debug, Clone)]
pub enum Action {
    None,
    Close,
    Import(&'static str),
    Export(&'static str, String),
    ResizeClient(i32, i32),
    Launch(Kind),
    LaunchMinimized(Kind),
    /// Open next to this window, which keeps the focus when both fit.
    LaunchBeside(Kind),
    Browse(String),
    OpenFile(PathBuf),
    LaunchFile(Kind, PathBuf),
    LaunchFileMinimized(Kind, PathBuf),
    Open,
    Save,
    SaveAs,
    New,
    Copy(String),
    CopyBitmap(Canvas),
    PasteBitmap,
    Paste,
    Message(String, String),
    About,
    CheckUpdates,
    PreviewSaver(crate::control::Saver),
}
#[derive(Clone, Debug)]
pub enum Event {
    Down(i32, i32, Mouse, Mods, u8), // last arg click count
    Up(i32, i32, Mouse, Mods),
    Move(i32, i32, Mods),
    Scroll(i32, i32, i32, i32, Mods),
    Key(Key, Mods),
    Text(String),
    Paste(String),
    PasteBitmap(Canvas),
    Tick(u64),
    Command(&'static str),
    Blur,
}
#[derive(Clone, Debug)]
pub struct Item {
    pub label: &'static str,
    pub command: &'static str,
    pub enabled: bool,
    pub checked: bool,
}
impl Item {
    pub fn new(label: &'static str, command: &'static str) -> Self {
        Self {
            label,
            command,
            enabled: true,
            checked: false,
        }
    }
    pub fn sep() -> Self {
        Self::new("", "")
    }
    pub fn enabled(mut self, v: bool) -> Self {
        self.enabled = v;
        self
    }
    pub fn checked(mut self, v: bool) -> Self {
        self.checked = v;
        self
    }
}
pub type Menu = (&'static str, Vec<Item>); // labels use & for accelerator and tab before key hint
/// Window metrics an app supplies itself. Sizes cover the client area.
#[derive(Clone, Copy, Debug)]
pub struct AppLayout {
    pub size: (i32, i32),
    pub min: (i32, i32),
    pub resizable: bool,
}
pub trait App {
    fn title(&self) -> String;
    fn menus(&self) -> Vec<Menu>;
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64); // absolute client, clipped by caller
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action; // local client coords; capture until up
    /// A physical release ends simulated mouse buttons in Paintbrush.
    fn key_up(&mut self, _key: Key, _m: Mods, _w: i32, _h: i32) -> Action {
        Action::None
    }
    /// None uses the CreateWindow dimensions recorded for the Kind.
    fn layout(&self) -> Option<AppLayout> {
        None
    }
    /// Asks for a repaint after a tick outside the usual caret interval.
    fn needs_paint(&self) -> bool {
        false
    }
    /// During initial HELP_PARTIALKEY only the search dialog is visible.
    fn overlay_only(&self) -> bool {
        false
    }
    fn overlay_hit(&self, _x: i32, _y: i32) -> bool {
        false
    }
    fn overlay(&self, _c: &mut Canvas, _r: Rect, _now: u64) {}
    fn cursor(&self, _x: i32, _y: i32) -> Cursor {
        Cursor::Arrow
    }
    fn inactive_title(&self) -> bool {
        false
    }
    fn mdi_maximized(&self) -> bool {
        false
    }
    fn frameless(&self) -> bool {
        false
    }
    fn iconic(&self) -> bool {
        false
    }
    fn set_iconic(&mut self, _value: bool) {}
    fn always_on_top(&self) -> bool {
        false
    }
    fn startup_items(&self) -> Vec<(Kind, bool)> {
        vec![]
    }
    fn placement(&self) -> Option<(Rect, bool)> {
        None
    }
    fn save_placement(&mut self, _r: Rect, _maximized: bool) {}
    fn minimize_on_use(&self) -> bool {
        false
    }
    /// Asks for frequent repaints while something is moving.
    fn animating(&self) -> bool {
        false
    }
    fn audible(&self) -> bool {
        true
    }
    /// Print a snapshot. A native sheet can outlive this window.
    fn print_job(&self) -> Result<crate::printing::PrintJob, String> {
        Err("Printing is unavailable in this application.".into())
    }
    fn dirty(&self) -> bool {
        false
    }
    fn path(&self) -> Option<&Path> {
        None
    }
    fn extensions(&self) -> Vec<&'static str> {
        vec![]
    }
    fn save_extensions(&self) -> Vec<&'static str> {
        self.extensions()
    }
    fn filename(&self) -> String {
        self.path()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".into())
    }
    fn export(&self, _op: &str, _path: &Path) -> Result<(), String> {
        Err("Unable to export.".into())
    }
    fn import(&mut self, _operation: &str, _path: &Path) -> Result<(), String> {
        Err("Cannot import this file.".into())
    }
    fn load(&mut self, _path: &Path) -> Result<(), String> {
        Err("Cannot open this file.".into())
    }
    fn save(&mut self, _path: &Path) -> Result<(), String> {
        Err("Cannot save this file.".into())
    }
    fn new_document(&mut self) {}
}

/// VGA cursor, anchored by its original resource hotspot.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Arrow,
    Text,
    Cross,
    Wait,
    Move,
    SizeNS,
    SizeWE,
    SizeNWSE,
    SizeNESW,
    Fill,
    Pick,
    Hand,
    Hidden,
}
