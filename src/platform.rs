//! The services below USER, GDI and the applications that change with the
//! host. Desktop code asks this module for files, folders, clocks, workers
//! and URLs. Windowing and presentation live in `host` or `web`.
//!
//! macOS and Linux use POSIX files directly. Windows adapts the same calls.
//! A browser tab has no filesystem, threads or clock in Rust's standard
//! library, so `memory` and the JavaScript imports in `web` supply them.

#[cfg_attr(target_family = "wasm", path = "platform/memory.rs")]
#[cfg_attr(not(target_family = "wasm"), path = "platform/native.rs")]
pub mod fs;

// The browser disk is plain Rust. Test it with the rest of the suite.
#[cfg(all(test, not(target_family = "wasm")))]
#[path = "platform/memory.rs"]
#[allow(dead_code)]
mod memory;

use std::{io, path::PathBuf};
use time::{OffsetDateTime, UtcOffset};

/// Words for the machine outside the desktop, used in a few menu labels.
pub mod words {
    #[cfg(target_os = "macos")]
    mod host {
        pub const ABOUT: &str = "Windows 3.1 for Apple Silicon\nRust   •   Metal   •   ARM64";
        pub const REFRESH_CLIPBOARD: &str = "&Refresh from Mac\tF5";
        pub const COPY_CLIPBOARD: &str = "&Copy to Mac\tCtrl+C";
        pub const NATIVE_PICKER: &str = "&Mac...";
        pub const OPEN_EXTERNAL: &str = "Open in &Mac Browser";
        pub const VOLUME: &str = "Macintosh HD";
        pub const VOLUME_MENU: &str = "&C  Macintosh HD";
        pub const POINTER_HELP: &str = "macOS controls pointer speed and trails.";
        pub const SOUND_HELP: &str = "The Mac's sound settings stay unchanged.";
        pub const PI_KEYS: &str = "Pi saves API keys in macOS Keychain.";
        pub const DISPLAY: &str = "Metal";
        pub const DISPLAY_DRIVER: &str = "Metal / VGA pixel buffer";
        pub const SYSTEM: &str = "macOS";
        pub const KEYBOARD_DRIVER: &str = "macOS keyboard and text input";
        pub const MOUSE_DRIVER: &str = "macOS pointer and trackpad";
        pub const NO_UPDATES: &str = "Updates are unavailable in this session.";
    }
    #[cfg(target_family = "wasm")]
    mod host {
        pub const ABOUT: &str = "Windows 3.1 in a browser tab\nRust   •   Canvas   •   WebAssembly";
        pub const REFRESH_CLIPBOARD: &str = "&Refresh\tF5";
        pub const COPY_CLIPBOARD: &str = "&Copy\tCtrl+C";
        pub const DISK: &str = "this tab's disk";
        pub const NATIVE_PICKER: &str = "&Upload...";
        pub const NATIVE_SAVE: &str = "Do&wnload";
        pub const OPEN_EXTERNAL: &str = "Open in &New Tab";
        pub const VOLUME: &str = "This Browser";
        pub const VOLUME_MENU: &str = "&C  This Browser";
        pub const POINTER_HELP: &str = "Your system controls pointer speed.";
        pub const SOUND_HELP: &str = "Your system's sound settings stay unchanged.";
        pub const PI_KEYS: &str = "Pi forgets API keys when this tab closes.";
        pub const DISPLAY: &str = "Canvas";
        pub const DISPLAY_DRIVER: &str = "Canvas / VGA pixel buffer";
        pub const SYSTEM: &str = "Browser";
        pub const KEYBOARD_DRIVER: &str = "Browser keyboard and text input";
        pub const MOUSE_DRIVER: &str = "Browser pointer and touch";
        pub const NO_UPDATES: &str =
            "This page updates when its site does.\nReload it to get the newest version.";
    }
    #[cfg(not(any(target_os = "macos", target_family = "wasm")))]
    mod host {
        pub const ABOUT: &str =
            "Windows 3.1 for Linux and Windows\nRust   •   winit   •   softbuffer";
        pub const REFRESH_CLIPBOARD: &str = "&Refresh\tF5";
        pub const COPY_CLIPBOARD: &str = "&Copy\tCtrl+C";
        pub const DISK: &str = "the system disk";
        pub const NATIVE_PICKER: &str = "&System...";
        pub const OPEN_EXTERNAL: &str = "Open in &System Browser";
        pub const VOLUME: &str = "System Disk";
        pub const VOLUME_MENU: &str = "&C  System Disk";
        pub const POINTER_HELP: &str = "Your system controls pointer speed.";
        pub const SOUND_HELP: &str = "Your system's sound settings stay unchanged.";
        pub const PI_KEYS: &str = "Pi forgets API keys when PlausibleOS closes.";
        pub const DISPLAY: &str = "Software";
        pub const DISPLAY_DRIVER: &str = "Software / VGA pixel buffer";
        pub const SYSTEM: &str = "System";
        pub const KEYBOARD_DRIVER: &str = "System keyboard and text input";
        pub const MOUSE_DRIVER: &str = "System pointer";
        pub const NO_UPDATES: &str = "Only the Mac app updates itself.\nTo update this copy, get the newest source and build it again.";
    }
    pub use host::*;
    #[cfg(not(target_family = "wasm"))]
    pub const NATIVE_SAVE: &str = NATIVE_PICKER;

    /// Message boxes were written for the Mac app. Other hosts swap the few
    /// phrases that name it, so the original text has one source.
    #[cfg(target_os = "macos")]
    pub fn adapt(text: String) -> String {
        text
    }
    #[cfg(not(target_os = "macos"))]
    pub fn adapt(text: String) -> String {
        let external = OPEN_EXTERNAL.replace('&', "");
        [
            ("the Mac filesystem", DISK),
            ("Open in Mac Browser", &external),
            ("from this Mac", "from PlausibleOS"),
            ("your Mac browser", "another browser"),
            ("your Mac", "the system clipboard"),
            ("copies Mac paths", "copies paths"),
            ("the Mac path", "the path"),
            (
                "macOS controls key repeat and delay.\nChange them in System Settings under Keyboard.",
                "Your system controls key repeat and delay.",
            ),
            ("The Mac supplies", "Your system supplies"),
            (
                "PlausibleOS runs native ARM64 code.",
                "PlausibleOS runs without an emulator.",
            ),
            ("Metal, 16-color", &format!("{DISPLAY}, 16-color")),
            ("macOS keyboard and mouse", "system keyboard and mouse"),
            ("macOS file system", DISK),
            ("macOS drivers", "system drivers"),
            (
                "F5 refreshes your macOS print queues. Double-click a job for details. Manage jobs in Print Center.",
                "Print saves a PDF in Downloads. The queue viewer requires macOS.",
            ),
            (
                "Use System Settings > Printers & Scanners to configure Mac printers.\n",
                "",
            ),
        ]
        .iter()
        .fold(text, |text, (from, to)| text.replace(from, to))
    }
}

/// Provider keys go to Keychain on macOS. Other hosts keep them in memory
/// until the app or tab closes, and Pi says so.
pub const KEYS_LAST_ONE_SESSION: bool = !cfg!(target_os = "macos");

/// Home holds the A: (Documents) and Z: (Downloads) aliases.
pub fn home() -> PathBuf {
    home_dir()
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[cfg(unix)]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}
#[cfg(windows)]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}
#[cfg(target_family = "wasm")]
fn home_dir() -> Option<PathBuf> {
    None
}

/// The folder for PROGMAN.INI, CONTROL.INI and the other settings files.
#[cfg(target_os = "macos")]
pub fn settings() -> Option<PathBuf> {
    home_dir().map(|h| h.join("Library/Application Support/PlausibleOS"))
}
#[cfg(all(unix, not(target_os = "macos")))]
pub fn settings() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home_dir().map(|h| h.join(".config")))
        .map(|p| p.join("PlausibleOS"))
}
#[cfg(windows)]
pub fn settings() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("PlausibleOS"))
}
#[cfg(target_family = "wasm")]
pub fn settings() -> Option<PathBuf> {
    Some(fs::SETTINGS.into())
}

/// Rust never calls a path absolute on wasm32-unknown-unknown, where it knows
/// of no filesystem. The browser disk starts at `/`.
pub fn absolute(path: &std::path::Path) -> bool {
    if cfg!(target_family = "wasm") {
        path.has_root()
    } else {
        path.is_absolute()
    }
}

/// A document opened from here has no lasting home, so Save asks for one.
pub fn session_only(path: &std::path::Path) -> bool {
    #[cfg(target_family = "wasm")]
    return path.starts_with(fs::UPLOADS);
    #[cfg(not(target_family = "wasm"))]
    {
        let _ = path;
        false
    }
}

/// Local wall-clock time.
#[cfg(not(target_family = "wasm"))]
pub fn now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}
#[cfg(not(target_family = "wasm"))]
pub fn utc_offset() -> UtcOffset {
    UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC)
}
#[cfg(target_family = "wasm")]
pub fn now() -> OffsetDateTime {
    let ms = crate::web::unix_ms() as i128;
    OffsetDateTime::from_unix_timestamp_nanos(ms * 1_000_000)
        .unwrap_or(OffsetDateTime::UNIX_EPOCH)
        .to_offset(utc_offset())
}
#[cfg(target_family = "wasm")]
pub fn utc_offset() -> UtcOffset {
    UtcOffset::from_whole_seconds(crate::web::offset_minutes() * 60).unwrap_or(UtcOffset::UTC)
}

/// Milliseconds from a fixed point, for measuring how long work takes.
#[cfg(not(target_family = "wasm"))]
pub fn elapsed_ms() -> u64 {
    use std::{sync::OnceLock, time::Instant};
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}
#[cfg(target_family = "wasm")]
pub fn elapsed_ms() -> u64 {
    crate::web::unix_ms() as u64
}

/// Run blocking work away from the event loop. A browser tab has one thread
/// and its disk is memory, so the same work completes before this returns.
#[cfg(not(target_family = "wasm"))]
pub fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(work)
        .map(drop)
}
#[cfg(target_family = "wasm")]
pub fn spawn(_: &str, work: impl FnOnce() + 'static) -> io::Result<()> {
    work();
    Ok(())
}

/// An unpredictable name for one saved credential set.
#[cfg(unix)]
pub fn random() -> io::Result<u128> {
    use std::io::Read;
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(u128::from_le_bytes(bytes))
}
/// This only names an entry in the in-memory session vault. It is seeded by
/// the system generator but must not be used as key material.
#[cfg(windows)]
pub fn random() -> io::Result<u128> {
    use std::hash::{BuildHasher, RandomState};
    let half = || u128::from(RandomState::new().hash_one(std::time::SystemTime::now()));
    Ok(half() << 64 | half())
}
#[cfg(target_family = "wasm")]
pub fn random() -> io::Result<u128> {
    Ok(crate::web::random())
}

/// The system HTTP client, which loads pages and talks to Pi's providers.
#[cfg(not(target_family = "wasm"))]
pub fn curl() -> std::process::Command {
    #[cfg(windows)]
    {
        // Winsock cannot start without SystemRoot. Pass only that name on.
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut command =
            std::process::Command::new(PathBuf::from(&root).join(r"System32\curl.exe"));
        command.env_clear().env("SystemRoot", root);
        command
    }
    #[cfg(not(windows))]
    {
        let mut command = std::process::Command::new("/usr/bin/curl");
        command.env_clear();
        command
    }
}
