//! Write a windowed app for PlausibleOS. Implement [`App`], then name the
//! type in [`app!`]. docs/APPS.md in the PlausibleOS repository describes the
//! package format, the capabilities and every function underneath this crate.
//!
//! ```ignore
//! use plausible_app::*;
//!
//! #[derive(Default)]
//! struct Hello;
//! impl App for Hello {
//!     fn draw(&self, g: &Painter, w: i32, h: i32) {
//!         g.center(0, 0, w, h, "Hello", Font::System, BLACK);
//!     }
//! }
//! app!(Hello);
//! ```

/// The raw host functions. Prefer the wrappers in the rest of the crate.
pub mod raw {
    #[link(wasm_import_module = "pos")]
    unsafe extern "C" {
        pub fn fill(x: i32, y: i32, w: i32, h: i32, color: i32);
        pub fn frame(x: i32, y: i32, w: i32, h: i32, color: i32);
        pub fn line(x0: i32, y0: i32, x1: i32, y1: i32, color: i32);
        pub fn pixel(x: i32, y: i32, color: i32);
        pub fn ellipse(x: i32, y: i32, w: i32, h: i32, pen: i32, brush: i32);
        pub fn polygon(points: *const i32, count: i32, color: i32);
        pub fn text(x: i32, y: i32, ptr: *const u8, len: i32, font: i32, color: i32);
        pub fn bevel(x: i32, y: i32, w: i32, h: i32, pressed: i32);
        pub fn button(x: i32, y: i32, w: i32, h: i32, ptr: *const u8, len: i32, flags: i32);
        pub fn bitmap(x: i32, y: i32, w: i32, h: i32, pixels: *const u32);
        pub fn bitmap16(x: i32, y: i32, w: i32, h: i32, indices: *const u8);
        pub fn invert(x: i32, y: i32, w: i32, h: i32);
        pub fn clip_push(x: i32, y: i32, w: i32, h: i32);
        pub fn clip_pop();
        pub fn text_width(font: i32, ptr: *const u8, len: i32) -> i32;
        pub fn font_height(font: i32) -> i32;
        pub fn sys_color(index: i32) -> i32;
        pub fn is_active() -> i32;
        pub fn mods() -> i32;
        pub fn ticks() -> i32;
        pub fn random() -> i32;
        pub fn data_len() -> i32;
        pub fn data_read(ptr: *mut u8, cap: i32) -> i32;
        pub fn redraw();
        pub fn set_title(ptr: *const u8, len: i32);
        pub fn set_cursor(cursor: i32);
        pub fn set_timer(ms: i32);
        pub fn menu_clear();
        pub fn menu_add(ptr: *const u8, len: i32) -> i32;
        pub fn menu_item(id: i32, ptr: *const u8, len: i32, flags: i32) -> i32;
        pub fn message(ptr: *const u8, len: i32) -> i32;
        pub fn resize(w: i32, h: i32) -> i32;
        pub fn close() -> i32;
        pub fn state_save(ptr: *const u8, len: i32) -> i32;
        pub fn log(ptr: *const u8, len: i32);
        pub fn fail(ptr: *const u8, len: i32);
        // files
        pub fn file_new() -> i32;
        pub fn file_open() -> i32;
        pub fn file_save() -> i32;
        pub fn file_save_as() -> i32;
        pub fn file_write(ptr: *const u8, len: i32) -> i32;
        pub fn file_name(ptr: *mut u8, cap: i32) -> i32;
        pub fn set_dirty(dirty: i32);
        // clipboard
        pub fn clipboard_copy(ptr: *const u8, len: i32) -> i32;
        pub fn clipboard_paste() -> i32;
        // clock
        pub fn local_time(ptr: *mut i32) -> i32;
    }
}

pub type Color = i32;
pub const BLACK: Color = 0x000000;
pub const WHITE: Color = 0xffffff;
pub const GRAY: Color = 0xc3c7cb;
pub const DARK: Color = 0x868a8e;
pub const NAVY: Color = 0x0000aa;
pub const TEAL: Color = 0x55aaaa;
/// The 16 VGA colors, in the order `Painter::bitmap16` indexes them.
pub const PALETTE: [Color; 16] = [
    BLACK, 0xaa0055, 0x00aa55, 0xaaaa55, NAVY, 0xaa55aa, TEAL, DARK, GRAY, 0xff0000, 0x00ff00,
    0xffff00, 0x0000ff, 0xff00ff, 0x00ffff, WHITE,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Font {
    System = 0,
    Small = 1,
    SmallBold = 2,
    Sans10 = 3,
    Fixed = 4,
    Serif = 5,
    Serif10 = 6,
    Serif12 = 7,
    Courier = 8,
    Arial21 = 9,
    Arial28 = 10,
    Times29 = 11,
}
impl Font {
    pub fn width(self, s: &str) -> i32 {
        unsafe { raw::text_width(self as i32, s.as_ptr(), s.len() as i32) }
    }
    pub fn height(self) -> i32 {
        unsafe { raw::font_height(self as i32) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Pointer {
    Arrow = 0,
    Text = 1,
    Cross = 2,
    Wait = 3,
    Move = 4,
    SizeNS = 5,
    SizeWE = 6,
    SizeNWSE = 7,
    SizeNESW = 8,
    Fill = 9,
    Pick = 10,
    Hand = 11,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Backspace,
    Tab,
    Enter,
    Escape,
    Space,
    Delete,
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
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub cmd: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Position, button and click count.
    Down(i32, i32, Button, i32),
    Up(i32, i32, Button),
    Move(i32, i32),
    /// Position, then columns and lines. Positive is up.
    Scroll(i32, i32, i32, i32),
    Key(Key),
    /// Typed characters. Draw text from these and treat `Key` as commands.
    Text(String),
    Paste(String),
    /// Milliseconds since the desktop started. Needs `set_timer`.
    Tick(i32),
    Resize(i32, i32),
    /// A menu item, by the id given to `Menus::item`.
    Command(i32),
    Blur,
    FileNew,
    FileSaved,
}

/// One window. Only `draw` is required.
pub trait App: Default {
    /// Runs once, before the first event. Set up menus and timers here.
    fn start(&mut self) {}
    /// Paint the whole client area. It starts out white.
    fn draw(&self, g: &Painter, w: i32, h: i32);
    /// Call [`redraw`] after changing anything that `draw` shows.
    fn event(&mut self, _event: Event) {}
    /// The user picked a file. Return false if it is not one of yours.
    fn open(&mut self, _name: &str, _bytes: &[u8]) -> bool {
        false
    }
    /// The bytes to write when the user saves.
    fn save(&self) -> Option<Vec<u8>> {
        None
    }
    /// State to hand to a newer copy of this app during a live reload.
    fn suspend(&self) -> Vec<u8> {
        Vec::new()
    }
    fn restore(&mut self, _state: &[u8]) {}
}

/// Drawing functions. The host only accepts them inside `App::draw`.
pub struct Painter(());
impl Painter {
    pub fn fill(&self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        unsafe { raw::fill(x, y, w, h, color) }
    }
    pub fn frame(&self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        unsafe { raw::frame(x, y, w, h, color) }
    }
    /// Includes both end points.
    pub fn line(&self, x0: i32, y0: i32, x1: i32, y1: i32, color: Color) {
        unsafe { raw::line(x0, y0, x1, y1, color) }
    }
    pub fn pixel(&self, x: i32, y: i32, color: Color) {
        unsafe { raw::pixel(x, y, color) }
    }
    pub fn ellipse(
        &self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        pen: Option<Color>,
        brush: Option<Color>,
    ) {
        unsafe { raw::ellipse(x, y, w, h, pen.unwrap_or(-1), brush.unwrap_or(-1)) }
    }
    pub fn polygon(&self, points: &[[i32; 2]], color: Color) {
        unsafe { raw::polygon(points.as_ptr().cast(), points.len() as i32, color) }
    }
    pub fn text(&self, x: i32, y: i32, s: &str, font: Font, color: Color) {
        unsafe { raw::text(x, y, s.as_ptr(), s.len() as i32, font as i32, color) }
    }
    /// Center one line of text in a rectangle.
    #[allow(clippy::too_many_arguments)]
    pub fn center(&self, x: i32, y: i32, w: i32, h: i32, s: &str, font: Font, color: Color) {
        let (tw, th) = (font.width(s), font.height());
        self.text(x + (w - tw) / 2, y + (h - th) / 2, s, font, color)
    }
    pub fn bevel(&self, x: i32, y: i32, w: i32, h: i32, pressed: bool) {
        unsafe { raw::bevel(x, y, w, h, pressed.into()) }
    }
    /// A push button. An ampersand underlines the next letter.
    pub fn button(&self, x: i32, y: i32, w: i32, h: i32, label: &str, pressed: bool) {
        let (p, n) = (label.as_ptr(), label.len() as i32);
        unsafe { raw::button(x, y, w, h, p, n, pressed.into()) }
    }
    /// 0xRRGGBB pixels. Anything in the top byte makes a pixel transparent.
    pub fn bitmap(&self, x: i32, y: i32, w: i32, h: i32, pixels: &[u32]) {
        assert!(pixels.len() >= (w * h) as usize, "bitmap is too short");
        unsafe { raw::bitmap(x, y, w, h, pixels.as_ptr()) }
    }
    /// One `PALETTE` index per byte. 16 and up are transparent.
    pub fn bitmap16(&self, x: i32, y: i32, w: i32, h: i32, indices: &[u8]) {
        assert!(indices.len() >= (w * h) as usize, "bitmap is too short");
        unsafe { raw::bitmap16(x, y, w, h, indices.as_ptr()) }
    }
    pub fn invert(&self, x: i32, y: i32, w: i32, h: i32) {
        unsafe { raw::invert(x, y, w, h) }
    }
    /// Draw inside a rectangle only.
    pub fn clip(&self, x: i32, y: i32, w: i32, h: i32, draw: impl FnOnce(&Self)) {
        unsafe { raw::clip_push(x, y, w, h) };
        draw(self);
        unsafe { raw::clip_pop() }
    }
}

/// Builds the menu bar. Call it again to change labels or check marks.
pub struct Menus(());
pub fn menus(build: impl FnOnce(&Menus)) {
    unsafe { raw::menu_clear() };
    build(&Menus(()))
}
impl Menus {
    /// Start a menu. The items that follow belong to it.
    pub fn menu(&self, title: &str) -> &Self {
        unsafe { raw::menu_add(title.as_ptr(), title.len() as i32) };
        self
    }
    /// `id` comes back in `Event::Command`. Put a key hint after a tab.
    pub fn item(&self, id: i32, label: &str) -> &Self {
        self.item_with(id, label, true, false)
    }
    pub fn item_with(&self, id: i32, label: &str, enabled: bool, checked: bool) -> &Self {
        let flags = i32::from(!enabled) | i32::from(checked) << 1;
        unsafe { raw::menu_item(id, label.as_ptr(), label.len() as i32, flags) };
        self
    }
    pub fn separator(&self) -> &Self {
        unsafe { raw::menu_item(0, core::ptr::null(), 0, 0) };
        self
    }
}

/// Ask for a call to `App::draw`.
pub fn redraw() {
    unsafe { raw::redraw() }
}
pub fn set_title(s: &str) {
    unsafe { raw::set_title(s.as_ptr(), s.len() as i32) }
}
pub fn set_cursor(p: Pointer) {
    unsafe { raw::set_cursor(p as i32) }
}
/// Send `Event::Tick` about every `ms` milliseconds, 50 at the fastest.
/// Zero stops it.
pub fn set_timer(ms: i32) {
    unsafe { raw::set_timer(ms) }
}
/// Show a message box captioned with the app's name.
pub fn message(s: &str) -> bool {
    unsafe { raw::message(s.as_ptr(), s.len() as i32) != 0 }
}
pub fn resize(w: i32, h: i32) -> bool {
    unsafe { raw::resize(w, h) != 0 }
}
/// Close the window. Unsaved work still gets its prompt.
pub fn close() -> bool {
    unsafe { raw::close() != 0 }
}
/// True while this window has the focus.
pub fn is_active() -> bool {
    unsafe { raw::is_active() != 0 }
}
pub fn mods() -> Mods {
    let m = unsafe { raw::mods() };
    Mods {
        shift: m & 1 != 0,
        ctrl: m & 2 != 0,
        alt: m & 4 != 0,
        cmd: m & 8 != 0,
    }
}
/// Milliseconds since the desktop started.
pub fn ticks() -> i32 {
    unsafe { raw::ticks() }
}
/// A number from 0 up to, not including, `n`. Not for secrets.
pub fn random(n: i32) -> i32 {
    unsafe { raw::random() % n.max(1) }
}
/// A Control Panel color, by its Windows 3.1 COLOR_ index.
pub fn sys_color(index: i32) -> Color {
    unsafe { raw::sys_color(index) }
}
/// Add a line to the log that `apps::status` returns.
pub fn log(s: &str) {
    unsafe { raw::log(s.as_ptr(), s.len() as i32) }
}

/// Documents. Needs the `files` capability. The desktop shows its own
/// dialogs and an app only ever sees the one file the user picked.
#[cfg(feature = "files")]
pub mod files {
    use super::raw;
    pub fn new() -> bool {
        unsafe { raw::file_new() != 0 }
    }
    pub fn open() -> bool {
        unsafe { raw::file_open() != 0 }
    }
    pub fn save() -> bool {
        unsafe { raw::file_save() != 0 }
    }
    pub fn save_as() -> bool {
        unsafe { raw::file_save_as() != 0 }
    }
    /// Unsaved work makes the desktop ask before closing.
    pub fn set_dirty(dirty: bool) {
        unsafe { raw::set_dirty(dirty.into()) }
    }
    /// The document's file name, without its folder. Empty when untitled.
    pub fn name() -> String {
        super::read_string(|p, n| unsafe { raw::file_name(p, n) })
    }
}

/// Text only. Needs the `clipboard` capability, and works only in answer to
/// a key, a click or a menu command.
#[cfg(feature = "clipboard")]
pub mod clipboard {
    use super::raw;
    pub fn copy(s: &str) -> bool {
        unsafe { raw::clipboard_copy(s.as_ptr(), s.len() as i32) != 0 }
    }
    /// The text arrives later as `Event::Paste`.
    pub fn paste() -> bool {
        unsafe { raw::clipboard_paste() != 0 }
    }
}

/// Needs the `clock` capability.
#[cfg(feature = "clock")]
pub mod clock {
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[repr(C)]
    pub struct LocalTime {
        pub year: i32,
        pub month: i32,
        pub day: i32,
        pub hour: i32,
        pub minute: i32,
        pub second: i32,
    }
    pub fn now() -> LocalTime {
        let mut t = LocalTime::default();
        unsafe { super::raw::local_time((&raw mut t).cast()) };
        t
    }
}

#[cfg(feature = "files")]
fn read_string(read: impl Fn(*mut u8, i32) -> i32) -> String {
    let n = read(core::ptr::null_mut(), 0).max(0);
    let mut bytes = vec![0; n as usize];
    read(bytes.as_mut_ptr(), n);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Support code for `app!`. Not part of the public interface.
#[doc(hidden)]
pub mod rt {
    use super::*;

    fn data() -> Vec<u8> {
        let n = unsafe { raw::data_len() }.max(0);
        let mut bytes = vec![0; n as usize];
        unsafe { raw::data_read(bytes.as_mut_ptr(), n) };
        bytes
    }
    fn string() -> String {
        String::from_utf8_lossy(&data()).into_owned()
    }
    fn button(b: i32) -> Button {
        match b {
            1 => Button::Right,
            2 => Button::Middle,
            _ => Button::Left,
        }
    }
    fn key(code: i32) -> Key {
        match code {
            8 => Key::Backspace,
            9 => Key::Tab,
            13 => Key::Enter,
            27 => Key::Escape,
            32 => Key::Space,
            127 => Key::Delete,
            0x110001 => Key::Left,
            0x110002 => Key::Right,
            0x110003 => Key::Up,
            0x110004 => Key::Down,
            0x110005 => Key::Home,
            0x110006 => Key::End,
            0x110007 => Key::PageUp,
            0x110008 => Key::PageDown,
            0x110009 => Key::Insert,
            0x110101..=0x1101ff => Key::F((code - 0x110100) as u8),
            _ => char::from_u32(code as u32).map_or(Key::Unknown, Key::Char),
        }
    }

    pub fn start<A: App>() -> A {
        // Without this a panic reaches the user as a bare "unreachable".
        std::panic::set_hook(Box::new(|info| {
            let s = info.to_string();
            unsafe { raw::fail(s.as_ptr(), s.len() as i32) }
        }));
        let mut app = A::default();
        app.start();
        app
    }

    pub fn draw<A: App>(app: &A, w: i32, h: i32) {
        app.draw(&Painter(()), w, h)
    }

    /// Returns nonzero to tell the host a file was refused.
    pub fn event<A: App>(app: &mut A, kind: i32, a: i32, b: i32, c: i32, d: i32) -> i32 {
        let event = match kind {
            1 => Event::Down(a, b, button(c), d),
            2 => Event::Up(a, b, button(c)),
            3 => Event::Move(a, b),
            4 => Event::Scroll(a, b, c, d),
            5 => Event::Key(key(a)),
            6 => Event::Text(string()),
            7 => Event::Paste(string()),
            8 => Event::Tick(a),
            9 => Event::Resize(a, b),
            10 => Event::Command(a),
            11 => Event::Blur,
            12 => Event::FileNew,
            #[cfg(feature = "files")]
            13 => return i32::from(!app.open(&files::name(), &data())),
            #[cfg(feature = "files")]
            14 => {
                if let Some(bytes) = app.save() {
                    unsafe { raw::file_write(bytes.as_ptr(), bytes.len() as i32) };
                }
                return 0;
            }
            15 => Event::FileSaved,
            16 => {
                let state = app.suspend();
                unsafe { raw::state_save(state.as_ptr(), state.len() as i32) };
                return 0;
            }
            17 => {
                app.restore(&data());
                return 0;
            }
            _ => return 0,
        };
        app.event(event);
        0
    }
}

/// Export an [`App`] as the module's entry points.
#[macro_export]
macro_rules! app {
    ($app:ty) => {
        ::std::thread_local! {
            static APP: ::std::cell::RefCell<::std::option::Option<$app>> =
                const { ::std::cell::RefCell::new(None) };
        }
        #[unsafe(no_mangle)]
        extern "C" fn pos_init() {
            let app = $crate::rt::start::<$app>();
            APP.with(|slot| *slot.borrow_mut() = Some(app));
        }
        #[unsafe(no_mangle)]
        extern "C" fn pos_event(kind: i32, a: i32, b: i32, c: i32, d: i32) -> i32 {
            APP.with(|slot| match slot.borrow_mut().as_mut() {
                Some(app) => $crate::rt::event(app, kind, a, b, c, d),
                None => 0,
            })
        }
        #[unsafe(no_mangle)]
        extern "C" fn pos_draw(w: i32, h: i32) {
            APP.with(|slot| {
                if let Some(app) = slot.borrow().as_ref() {
                    $crate::rt::draw(app, w, h)
                }
            })
        }
    };
}
