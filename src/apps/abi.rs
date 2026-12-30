//! Version 1 of the guest interface. This table is the single definition of
//! what a module may import. Package validation, the linker, the C header
//! test and the documentation test all read it.
use super::Capability::{self, *};

/// The only ABI version this build accepts in a manifest.
pub const VERSION: u32 = 1;
/// Import module name for every host function.
pub const MODULE: &str = "pos";

/// One host function. Every parameter and result is an i32.
#[derive(Clone, Copy, Debug)]
pub struct Import {
    pub op: Op,
    pub name: &'static str,
    pub params: &'static [&'static str],
    pub returns: bool,
    pub capability: Option<Capability>,
}

macro_rules! imports {
    ($($op:ident $name:literal ($($param:literal)*) $returns:literal $capability:expr;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Op { $($op),* }
        pub const IMPORTS: &[Import] = &[$(Import {
            op: Op::$op,
            name: $name,
            params: &[$($param),*],
            returns: $returns,
            capability: $capability,
        }),*];
    };
}

imports! {
    // Painting. Valid only while the host is inside pos_draw.
    Fill "fill" ("x" "y" "w" "h" "color") false None;
    Frame "frame" ("x" "y" "w" "h" "color") false None;
    Line "line" ("x0" "y0" "x1" "y1" "color") false None;
    Pixel "pixel" ("x" "y" "color") false None;
    Ellipse "ellipse" ("x" "y" "w" "h" "pen" "brush") false None;
    Polygon "polygon" ("points" "count" "color") false None;
    Text "text" ("x" "y" "ptr" "len" "font" "color") false None;
    Bevel "bevel" ("x" "y" "w" "h" "pressed") false None;
    Button "button" ("x" "y" "w" "h" "ptr" "len" "flags") false None;
    Bitmap "bitmap" ("x" "y" "w" "h" "pixels") false None;
    Bitmap16 "bitmap16" ("x" "y" "w" "h" "indices") false None;
    Invert "invert" ("x" "y" "w" "h") false None;
    ClipPush "clip_push" ("x" "y" "w" "h") false None;
    ClipPop "clip_pop" () false None;
    // Measurement, colors and state. Valid at any time.
    TextWidth "text_width" ("font" "ptr" "len") true None;
    FontHeight "font_height" ("font") true None;
    SysColor "sys_color" ("index") true None;
    IsActive "is_active" () true None;
    Mods "mods" () true None;
    Ticks "ticks" () true None;
    Random "random" () true None;
    DataLen "data_len" () true None;
    DataRead "data_read" ("ptr" "cap") true None;
    // The window. Requests return 1 when accepted and 0 when refused.
    Redraw "redraw" () false None;
    SetTitle "set_title" ("ptr" "len") false None;
    SetCursor "set_cursor" ("cursor") false None;
    SetTimer "set_timer" ("ms") false None;
    MenuClear "menu_clear" () false None;
    MenuAdd "menu_add" ("ptr" "len") true None;
    MenuItem "menu_item" ("id" "ptr" "len" "flags") true None;
    Message "message" ("ptr" "len") true None;
    Resize "resize" ("w" "h") true None;
    Close "close" () true None;
    // Reload and diagnostics.
    StateSave "state_save" ("ptr" "len") true None;
    Log "log" ("ptr" "len") false None;
    Fail "fail" ("ptr" "len") false None;
    // Documents, through the desktop's own dialogs.
    FileNew "file_new" () true Some(Files);
    FileOpen "file_open" () true Some(Files);
    FileSave "file_save" () true Some(Files);
    FileSaveAs "file_save_as" () true Some(Files);
    FileWrite "file_write" ("ptr" "len") true Some(Files);
    FileName "file_name" ("ptr" "cap") true Some(Files);
    SetDirty "set_dirty" ("dirty") false Some(Files);
    ClipboardCopy "clipboard_copy" ("ptr" "len") true Some(Clipboard);
    ClipboardPaste "clipboard_paste" () true Some(Clipboard);
    LocalTime "local_time" ("ptr") true Some(Clock);
}

/// First argument of `pos_event`.
pub mod event {
    pub const MOUSE_DOWN: i32 = 1;
    pub const MOUSE_UP: i32 = 2;
    pub const MOUSE_MOVE: i32 = 3;
    pub const SCROLL: i32 = 4;
    pub const KEY: i32 = 5;
    pub const TEXT: i32 = 6;
    pub const PASTE: i32 = 7;
    pub const TICK: i32 = 8;
    pub const RESIZE: i32 = 9;
    pub const COMMAND: i32 = 10;
    pub const BLUR: i32 = 11;
    pub const FILE_NEW: i32 = 12;
    pub const FILE_OPENED: i32 = 13;
    pub const FILE_SAVE: i32 = 14;
    pub const FILE_SAVED: i32 = 15;
    pub const SUSPEND: i32 = 16;
    pub const RESTORE: i32 = 17;
}

/// Characters use their Unicode scalar value. Keys without one start above
/// the last scalar value, U+10FFFF.
pub fn key_code(key: crate::api::Key) -> i32 {
    use crate::api::Key::*;
    match key {
        Char(c) => c as i32,
        Backspace => 8,
        Tab => 9,
        Enter => 13,
        Escape => 27,
        Space => 32,
        Delete => 127,
        Left => 0x110001,
        Right => 0x110002,
        Up => 0x110003,
        Down => 0x110004,
        Home => 0x110005,
        End => 0x110006,
        PageUp => 0x110007,
        PageDown => 0x110008,
        Insert => 0x110009,
        F(n) => 0x110100 + i32::from(n),
    }
}
