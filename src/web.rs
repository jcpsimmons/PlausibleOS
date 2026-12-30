//! Browser host. `web/pos.js` owns the page and forwards raw events. This
//! module turns them into the desktop's typed messages, and answers its host
//! actions with browser services. The boundary is a flat C ABI, so the build
//! needs only cargo and the downloaded module holds no generated glue.
//!
//! JavaScript passes bytes by asking for a staging buffer, filling it and
//! then calling an export with the lengths. Imports never call back into an
//! export before they return.
use crate::{
    api::*,
    desktop::Desktop,
    gdi::Canvas,
    layout::{Layout, Mode},
    platform::fs::{self, Change},
    present,
};
use dpi::{PhysicalPosition, PhysicalSize};
use serde_json::Value;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    io,
    path::{Path, PathBuf},
};

#[link(wasm_import_module = "pos")]
unsafe extern "C" {
    safe fn clock() -> f64;
    safe fn timezone() -> i32;
    safe fn entropy() -> u32;
    safe fn beep();
    safe fn quit();
    safe fn paste();
    safe fn abort(id: u32);
    safe fn sound_play(id: u32);
    safe fn sound_pause(id: u32);
    safe fn sound_seek(id: u32, seconds: f64);
    safe fn sound_position(id: u32) -> f64;
    safe fn sound_playing(id: u32) -> i32;
    safe fn sound_close(id: u32);
    // Each pair is a live byte range that the page copies before returning.
    fn fail(text: *const u8, len: usize);
    fn copy(text: *const u8, len: usize);
    fn browse(url: *const u8, len: usize);
    fn pick(extensions: *const u8, len: usize);
    fn store(path: *const u8, len: usize, data: *const u8, size: usize) -> i32;
    fn forget(path: *const u8, len: usize) -> i32;
    fn download(name: *const u8, len: usize, data: *const u8, size: usize);
    fn fetch(id: u32, call: *const u8, len: usize);
    fn sound_open(id: u32, wave: *const u8, len: usize);
}

pub(crate) fn unix_ms() -> f64 {
    clock()
}
/// Minutes east of UTC.
pub(crate) fn offset_minutes() -> i32 {
    timezone()
}
pub(crate) fn random() -> u128 {
    (0..4).fold(0, |n, _| n << 32 | u128::from(entropy()))
}

/// Crates that want random bytes ask here. scripts/build-web.sh selects this
/// function, because the crate's own version needs wasm-bindgen's glue.
#[unsafe(no_mangle)]
unsafe extern "Rust" fn __getrandom_v03_custom(
    dest: *mut u8,
    len: usize,
) -> Result<(), getrandom::Error> {
    for i in 0..len {
        // SAFETY: getrandom passes a writable buffer of `len` bytes.
        unsafe { dest.add(i).write(entropy() as u8) };
    }
    Ok(())
}

thread_local! {
    static STAGING: RefCell<Vec<u8>> = RefCell::default();
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
    static REQUESTS: RefCell<HashMap<u32, Done>> = RefCell::default();
    static SERIAL: RefCell<u32> = const { RefCell::new(0) };
}

fn serial() -> u32 {
    SERIAL.with_borrow_mut(|n| {
        *n = n.wrapping_add(1);
        *n
    })
}
fn take_staging() -> Vec<u8> {
    STAGING.take()
}
fn take_text() -> String {
    String::from_utf8_lossy(&take_staging()).into_owned()
}

// --- HTTP ---------------------------------------------------------------

pub(crate) struct Call {
    pub url: String,
    pub headers: Value,
    pub body: Option<String>,
    pub seconds: u32,
    pub limit: usize,
    /// Follow redirects. A request with a body or key must not.
    pub redirect: bool,
}
pub(crate) struct Page {
    pub status: u16,
    pub url: String,
    pub content_type: String,
    pub data: Vec<u8>,
}
/// A browser reports a refused connection and a CORS refusal identically.
pub(crate) enum Failure {
    Blocked,
    TimedOut,
    TooLarge,
}
type Done = Box<dyn FnOnce(Result<Page, Failure>)>;

/// One cancellable request. Dropping it aborts the transfer.
pub(crate) struct Fetch(u32);
impl Fetch {
    pub fn start(call: Call, done: impl FnOnce(Result<Page, Failure>) + 'static) -> Self {
        let id = serial();
        REQUESTS.with_borrow_mut(|map| map.insert(id, Box::new(done)));
        let text = serde_json::json!({
            "url": call.url,
            "headers": call.headers,
            "body": call.body,
            "seconds": call.seconds,
            "limit": call.limit,
            "redirect": if call.redirect { "follow" } else { "error" },
        })
        .to_string();
        // SAFETY: the text outlives the call, and the page copies it.
        unsafe { fetch(id, text.as_ptr(), text.len()) };
        Self(id)
    }
}
impl Drop for Fetch {
    fn drop(&mut self) {
        if REQUESTS
            .with_borrow_mut(|map| map.remove(&self.0))
            .is_some()
        {
            abort(self.0);
        }
    }
}

/// `meta` JSON comes first in the staging buffer, then the body.
#[unsafe(no_mangle)]
pub extern "C" fn pos_fetched(id: u32, meta: usize) {
    let mut bytes = take_staging();
    let Some(done) = REQUESTS.with_borrow_mut(|map| map.remove(&id)) else {
        return;
    };
    let data = bytes.split_off(meta.min(bytes.len()));
    let meta: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    done(match meta["error"].as_str() {
        Some("timeout") => Err(Failure::TimedOut),
        Some("size") => Err(Failure::TooLarge),
        Some(_) => Err(Failure::Blocked),
        None => Ok(Page {
            status: meta["status"].as_u64().unwrap_or_default() as u16,
            url: meta["url"].as_str().unwrap_or_default().into(),
            content_type: meta["type"].as_str().unwrap_or_default().into(),
            data,
        }),
    });
}

// --- Sound --------------------------------------------------------------

pub(crate) fn audio_open(wave: &[u8]) -> u32 {
    let id = serial();
    // SAFETY: the page copies the wave into a Blob before returning.
    unsafe { sound_open(id, wave.as_ptr(), wave.len()) };
    id
}
pub(crate) fn audio_play(id: u32) {
    sound_play(id);
}
pub(crate) fn audio_pause(id: u32) {
    sound_pause(id);
}
pub(crate) fn audio_seek(id: u32, seconds: f64) {
    sound_seek(id, seconds);
}
pub(crate) fn audio_position(id: u32) -> f64 {
    sound_position(id)
}
pub(crate) fn audio_playing(id: u32) -> bool {
    sound_playing(id) != 0
}
pub(crate) fn audio_close(id: u32) {
    sound_close(id);
}

// --- Files --------------------------------------------------------------

fn kept(path: &Path) -> bool {
    !path.starts_with(fs::UPLOADS) && !path.starts_with(fs::DOWNLOADS)
}

/// Each code is a save that did not happen. The document stays unsaved.
fn stored(code: i32) -> io::Result<()> {
    let (kind, text) = match code {
        0 => return Ok(()),
        1 => (
            io::ErrorKind::StorageFull,
            "Browser storage is full. Save to Z: to download the file.",
        ),
        2 => (
            io::ErrorKind::PermissionDenied,
            "This browser blocks site storage.\nSave to Z: to download the file.",
        ),
        _ => (
            io::ErrorKind::ResourceBusy,
            "Another tab changed this file.\nUse Save As to keep both.",
        ),
    };
    Err(io::Error::new(kind, text))
}

/// Saved files go to localStorage. Uploads last until the tab closes. A file that lands in
/// Downloads becomes a real browser download.
fn changed(change: Change) -> io::Result<()> {
    match change {
        Change::Write(path, data) if kept(path) => {
            let name = path.to_string_lossy();
            // SAFETY: both ranges are live, and the page copies them.
            stored(unsafe { store(name.as_ptr(), name.len(), data.as_ptr(), data.len()) })?;
        }
        // A trailing slash marks a folder, so an empty one is kept too.
        Change::Folder(path) if kept(path) => {
            let name = format!("{}/", path.display());
            // SAFETY: as above. An empty range is never read.
            stored(unsafe { store(name.as_ptr(), name.len(), name.as_ptr(), 0) })?;
        }
        Change::Write(path, _) if path.starts_with(fs::UPLOADS) => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "Uploads close with this tab. Save to A: or Z: instead.",
            ));
        }
        Change::Write(path, data) if path.starts_with(fs::DOWNLOADS) => {
            send_download(
                &path.file_name().unwrap_or_default().to_string_lossy(),
                data,
            );
        }
        Change::Remove(path) if kept(path) => {
            let name = path.to_string_lossy();
            // SAFETY: as above.
            stored(unsafe { forget(name.as_ptr(), name.len()) })?;
        }
        _ => {}
    }
    Ok(())
}
fn send_download(name: &str, data: &[u8]) {
    // SAFETY: both ranges are live, and the page copies them into a Blob.
    unsafe { download(name.as_ptr(), name.len(), data.as_ptr(), data.len()) };
}

/// Keep a picked or dropped file's name, without letting it name a folder.
fn upload(name: &str, data: Vec<u8>) -> Option<PathBuf> {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:".contains(c) {
                '_'
            } else {
                c
            }
        })
        .take(200)
        .collect();
    let name = name.trim_start_matches('.');
    let path = Path::new(fs::UPLOADS).join(if name.is_empty() { "upload" } else { name });
    fs::restore(&path, data).ok()?;
    Some(path)
}

// --- Desktop session ----------------------------------------------------

struct Session {
    desktop: Desktop,
    size: PhysicalSize<u32>,
    density: f64,
    mode: Mode,
    layout: Layout,
    pointer: PhysicalPosition<f64>,
    inside: bool,
    wheel: (f64, f64),
    frame: Vec<u32>,
    dirty: bool,
    ended: bool,
    // The browser clipboard carries text. Pictures stay in this tab.
    picture: Option<Canvas>,
}

impl Session {
    fn layout(&mut self) {
        let next = Layout::new(self.size, self.mode, self.density, None);
        let changed = next.desktop != self.layout.desktop;
        self.layout = next;
        self.dirty = true;
        if changed {
            let (w, h) = (next.desktop.width as i32, next.desktop.height as i32);
            self.dispatch(Input::Resize(w, h));
        }
    }

    fn dispatch(&mut self, event: Input) {
        if self.ended {
            return;
        }
        self.dirty |= !matches!(event, Input::Tick(_));
        let mut queue = VecDeque::from(self.desktop.event(event));
        while let Some(action) = queue.pop_front() {
            let response = match action {
                HostAction::Quit => {
                    self.ended = true;
                    quit();
                    return;
                }
                HostAction::Redraw => {
                    self.dirty = true;
                    continue;
                }
                HostAction::Beep => {
                    beep();
                    continue;
                }
                HostAction::SetClipboard(text) => {
                    self.picture = None;
                    // SAFETY: the page copies the live text.
                    unsafe { copy(text.as_ptr(), text.len()) };
                    continue;
                }
                HostAction::SetClipboardBitmap(image) => {
                    self.picture = Some(image);
                    continue;
                }
                HostAction::GetClipboardBitmap if self.picture.is_some() => {
                    Input::PasteBitmap(self.picture.clone().unwrap())
                }
                // The browser may ask for permission. Text arrives later.
                HostAction::GetClipboard | HostAction::GetClipboardBitmap => {
                    paste();
                    continue;
                }
                HostAction::Print(document) => {
                    let name = format!("{}.pdf", document.title.replace(['/', '\\', ':'], "_"));
                    send_download(&name, &document.pdf);
                    continue;
                }
                HostAction::PrintSetup => {
                    self.desktop.print_error(
                        "Print downloads a Letter PDF. Print it from\nyour browser or PDF viewer."
                            .into(),
                    );
                    self.dirty = true;
                    continue;
                }
                HostAction::Browse(url) => {
                    // SAFETY: the page copies the live address.
                    unsafe { browse(url.as_ptr(), url.len()) };
                    continue;
                }
                // Pi works on the A: folder that this browser keeps.
                HostAction::Folder => Input::Opened(Some(fs::DOCUMENTS.into())),
                HostAction::Open(extensions) => {
                    let list = extensions.join(",");
                    // SAFETY: the page copies the live list.
                    unsafe { pick(list.as_ptr(), list.len()) };
                    continue;
                }
                HostAction::Save(name, extensions) => {
                    let mut path = Path::new(fs::DOWNLOADS)
                        .join(Path::new(&name).file_name().unwrap_or("Untitled".as_ref()));
                    if path.extension().is_none()
                        && let Some(ext) = extensions.first()
                    {
                        path.set_extension(ext);
                    }
                    Input::Saved(Some(path))
                }
            };
            self.dirty = true;
            queue.extend(self.desktop.event(response));
        }
    }

    fn at(&self) -> (i32, i32) {
        self.layout.point(self.pointer)
    }
}

fn with<T: Default>(run: impl FnOnce(&mut Session) -> T) -> T {
    SESSION.with_borrow_mut(|s| s.as_mut().map(run).unwrap_or_default())
}
fn mods(bits: u32) -> Mods {
    Mods {
        shift: bits & 1 != 0,
        ctrl: bits & 2 != 0,
        alt: bits & 4 != 0,
        cmd: bits & 8 != 0,
    }
}

/// Reserve `len` bytes for the next export that takes data.
#[unsafe(no_mangle)]
pub extern "C" fn pos_buffer(len: usize) -> *mut u8 {
    STAGING.with_borrow_mut(|bytes| {
        bytes.clear();
        bytes.resize(len, 0);
        bytes.as_mut_ptr()
    })
}

/// Put one saved file or folder on the disk, at boot or when another tab
/// saves it. A document that is open here then counts as changed.
#[unsafe(no_mangle)]
pub extern "C" fn pos_restore(name: usize) {
    let mut bytes = take_staging();
    let data = bytes.split_off(name.min(bytes.len()));
    let name = String::from_utf8_lossy(&bytes).into_owned();
    let path = Path::new(&name);
    if kept(path) {
        let _ = if name.ends_with('/') {
            fs::restore_folder(path)
        } else {
            fs::restore(path, data)
        };
    }
}
/// Another tab removed a file.
#[unsafe(no_mangle)]
pub extern "C" fn pos_forget() {
    let name = take_text();
    if kept(Path::new(&name)) {
        fs::forget(Path::new(&name));
    }
}

/// `reference` starts the stock VGA desktop with no profile, as the pixel
/// tests do. `fill` uses the resizable desktop instead of 640 x 480.
#[unsafe(no_mangle)]
pub extern "C" fn pos_boot(width: u32, height: u32, density: f64, reference: i32, fill: i32) {
    std::panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        // SAFETY: the page copies the live message.
        unsafe { fail(text.as_ptr(), text.len()) };
    }));
    fs::attach(changed);
    let size = PhysicalSize::new(width, height);
    let mode = if fill != 0 {
        Mode::Resizable
    } else {
        Mode::Vga
    };
    let layout = Layout::new(size, mode, density, None);
    let (w, h) = (layout.desktop.width as i32, layout.desktop.height as i32);
    let desktop = if reference != 0 {
        Desktop::new(w, h)
    } else {
        let mut desktop = Desktop::with_profile(w, h);
        desktop.attach_printer();
        desktop
    };
    SESSION.set(Some(Session {
        desktop,
        size,
        density,
        mode,
        layout,
        pointer: PhysicalPosition::new(-1., -1.),
        inside: false,
        wheel: (0., 0.),
        frame: vec![],
        dirty: true,
        ended: false,
        picture: None,
    }));
}

#[unsafe(no_mangle)]
pub extern "C" fn pos_resize(width: u32, height: u32, density: f64) {
    with(|s| {
        s.size = PhysicalSize::new(width, height);
        s.density = density;
        s.layout();
    });
}

/// Desktop width and height, then the picture's x, y, width and height on
/// the page's physical pixel grid.
#[unsafe(no_mangle)]
pub extern "C" fn pos_layout(field: u32) -> u32 {
    with(|s| {
        let (desktop, area) = (s.layout.desktop, s.layout.area);
        match field {
            0 => desktop.width,
            1 => desktop.height,
            2 => area.x,
            3 => area.y,
            4 => area.w,
            _ => area.h,
        }
    })
}

/// Opaque RGBA pixels for a changed desktop, or null when nothing changed.
#[unsafe(no_mangle)]
pub extern "C" fn pos_frame() -> *const u32 {
    SESSION.with_borrow_mut(|session| {
        let Some(s) = session.as_mut().filter(|s| s.dirty) else {
            return std::ptr::null();
        };
        s.dirty = false;
        let (x, y) = s.at();
        let pointer = (s.inside && s.layout.contains(x, y)).then(|| (x, y, s.desktop.cursor(x, y)));
        present::rgba(s.desktop.render(), pointer, &mut s.frame);
        s.frame.as_ptr()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn pos_tick(ms: f64) {
    with(|s| s.dispatch(Input::Tick(ms as u64)));
}

/// `kind` is 0 for a move, 1 for a press, 2 for a release and 3 for leaving.
/// The result is 1 while the desktop's own pointer is on the page.
#[unsafe(no_mangle)]
pub extern "C" fn pos_pointer(kind: u32, x: f64, y: f64, button: u32, bits: u32) -> i32 {
    with(|s| {
        let before = s.at();
        let entered = !s.inside;
        s.pointer = PhysicalPosition::new(x, y);
        s.inside = kind != 3;
        let (x, y) = s.at();
        let (inside, mods) = (s.layout.contains(x, y), mods(bits));
        let button = match button {
            1 => Mouse::Middle,
            2 => Mouse::Right,
            _ => Mouse::Left,
        };
        if kind == 3 {
            s.dirty = true;
            return 0;
        }
        if (x, y) != before || entered {
            s.dispatch(Input::Move(x, y, mods));
        }
        match kind {
            1 if inside => s.dispatch(Input::Down(x, y, button, mods)),
            2 => s.dispatch(Input::Up(x, y, button, mods)),
            _ => {}
        }
        i32::from(inside)
    })
}

/// Distances are lines, or physical pixels when `pixels` is set. Browsers
/// count down as positive.
#[unsafe(no_mangle)]
pub extern "C" fn pos_wheel(dx: f64, dy: f64, pixels: i32, bits: u32) {
    with(|s| {
        let (x, y) = s.at();
        if !s.layout.contains(x, y) {
            return;
        }
        let unit = if pixels != 0 {
            18.0 * s.layout.scale as f64
        } else {
            1.0
        };
        s.wheel.0 -= dx / unit;
        s.wheel.1 -= dy / unit;
        let (dx, dy) = (s.wheel.0 as i32, s.wheel.1 as i32);
        s.wheel = (s.wheel.0.fract(), s.wheel.1.fract());
        if dx != 0 || dy != 0 {
            s.dispatch(Input::Scroll(x, y, dx, dy, mods(bits)));
        }
    });
}

/// KeyboardEvent.key, then KeyboardEvent.code from `code` onward. Returns 1
/// when the desktop has a use for the key.
#[unsafe(no_mangle)]
pub extern "C" fn pos_key(down: i32, code: usize, bits: u32) -> i32 {
    let text = take_text();
    let (name, code) = text.split_at_checked(code).unwrap_or((&text, ""));
    let mods = mods(bits);
    let Some(key) = key(name, code, mods) else {
        return 0;
    };
    with(|s| {
        if down == 0 {
            if matches!(key, Key::Insert | Key::Delete) {
                s.dispatch(Input::KeyUp(key, mods));
            }
            return;
        }
        if key == Key::Char('.') && mods.cmd && !mods.shift && !mods.ctrl && !mods.alt {
            s.dispatch(Input::Key(Key::Escape, Mods::default()));
            return;
        }
        s.dispatch(Input::Key(key, mods));
        if matches!(key, Key::Char(_) | Key::Space) && !mods.shortcut() && !mods.alt {
            s.dispatch(Input::Text(name.into()));
        }
    });
    1
}

fn key(name: &str, code: &str, mods: Mods) -> Option<Key> {
    let mut chars = name.chars();
    if let (Some(ch), None) = (chars.next(), chars.next()) {
        if ch == ' ' {
            return Some(Key::Space);
        }
        // Option and Shift change the character. Menus and shortcuts need
        // the letter or digit printed on the key.
        let plain = code.strip_prefix("Key").or(code.strip_prefix("Digit"));
        let ch = plain
            .filter(|_| mods.alt || (mods.shortcut() && !ch.is_ascii()))
            .and_then(|s| s.chars().next())
            .unwrap_or(ch);
        return Some(Key::Char(ch.to_ascii_lowercase()));
    }
    Some(match name {
        "Enter" => Key::Enter,
        "Escape" => Key::Escape,
        "Tab" => Key::Tab,
        "Backspace" => Key::Backspace,
        "Delete" => Key::Delete,
        "Insert" => Key::Insert,
        "ArrowLeft" => Key::Left,
        "ArrowRight" => Key::Right,
        "ArrowUp" => Key::Up,
        "ArrowDown" => Key::Down,
        "Home" => Key::Home,
        "End" => Key::End,
        "PageUp" => Key::PageUp,
        "PageDown" => Key::PageDown,
        _ => {
            let n = name.strip_prefix('F')?.parse().ok()?;
            (1..=12).contains(&n).then_some(Key::F(n))?
        }
    })
}

/// Committed text from an input method, or clipboard text when `pasted`.
#[unsafe(no_mangle)]
pub extern "C" fn pos_text(pasted: i32) {
    let text = take_text();
    with(|s| {
        s.dispatch(if pasted != 0 {
            Input::Paste(text)
        } else {
            Input::Text(text)
        })
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn pos_blur() {
    with(|s| {
        s.wheel = (0., 0.);
        s.dispatch(Input::Blur);
    });
}

/// A picked file (`dropped` 0) or one dragged onto the page. The name comes
/// first in the staging buffer.
#[unsafe(no_mangle)]
pub extern "C" fn pos_file(name: usize, dropped: i32) {
    let mut bytes = take_staging();
    let data = bytes.split_off(name.min(bytes.len()));
    let path = upload(&String::from_utf8_lossy(&bytes), data);
    with(|s| match path {
        Some(path) if dropped != 0 => s.dispatch(Input::Drop(path)),
        path if dropped == 0 => s.dispatch(Input::Opened(path)),
        _ => {}
    });
}
#[unsafe(no_mangle)]
pub extern "C" fn pos_file_cancelled() {
    with(|s| s.dispatch(Input::Opened(None)));
}

#[unsafe(no_mangle)]
pub extern "C" fn pos_unsaved() -> i32 {
    with(|s| i32::from(!s.ended && s.desktop.unsaved()))
}
