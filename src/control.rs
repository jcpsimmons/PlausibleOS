//! The CPL host and Clipboard Viewer. Paths below are relative to WIN31
//! unless marked SONIC. The macOS boundary is deliberately narrow:
//! clipboard access is user initiated, CPLs are statically dispatched,
//! and only the production desktop opts in to an app-local settings file.
mod clipboard;
mod clp;
mod color;
mod desktop;
mod dialog;
mod panel;
mod profile;
pub(crate) mod widgets;

pub use clipboard::Clipboard;
pub use panel::Control;
pub use profile::load_settings;
pub(crate) use {color::check_schemes, desktop::check_wallpaper};

use crate::gdi::{BLACK, Canvas, Color, DARK, GRAY, NAVY, WHITE, color_dither, nearest_color};
use std::cell::Cell;

// CPCOLOR.C InitColor takes nineteen system colors from the display driver.
// These are the VGA values, checked against the driver's CONFIG.BIN in the
// tests. InactiveTitleText and ButtonHilight are added by the applet.
pub(crate) const DEFAULT_COLORS: [Color; 21] = [
    0xc0c0c0, 0xc0c0c0, 0x000080, WHITE, WHITE, WHITE, BLACK, BLACK, BLACK, WHITE, 0xc0c0c0,
    0xc0c0c0, WHITE, 0x000080, WHITE, 0xc0c0c0, 0x808080, 0xc0c0c0, BLACK, BLACK, WHITE,
];

/// Built-in desktop screen savers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Saver {
    #[default]
    None,
    Starfield,
    Mystify,
}
impl Saver {
    pub const ALL: [Self; 3] = [Self::None, Self::Starfield, Self::Mystify];
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "(None)",
            Self::Starfield => "Starfield Simulation",
            Self::Mystify => "Mystify Your Mind",
        }
    }
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// Replaces Get/WriteProfileString and SystemParametersInfo. All GUI
/// messages and painting run on the same thread. Each GUI thread
/// (including a parallel test) gets its own settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Settings {
    sound: bool,
    swap: bool,
    interval: u64,
    colors: [Color; 21],
    pattern: [u8; 8],
    spacing: i32,
    wrap_titles: bool,
    grid: i32,
    blink: Option<u64>,
    tile: bool,
    timeout: i32,
    saver: Saver,
}

impl Settings {
    const DEFAULT: Self = Self {
        // APPS/SETUP/WIN.SRC, [windows] DoubleClickSpeed.
        sound: true,
        swap: false,
        interval: 452,
        colors: DEFAULT_COLORS,
        pattern: [0; 8],
        spacing: 75,
        wrap_titles: true,
        grid: 0,
        blink: None,
        tile: true,
        timeout: 2,
        saver: Saver::None,
    };
}
thread_local! {
    static SETTINGS: Cell<Settings> = const { Cell::new(Settings::DEFAULT) };
}

/// The dark presentation uses the original logical VGA colors. Apply the
/// device palette once, when the desktop presents the completed frame.
pub fn use_brand() {
    color::PROFILE.with_borrow_mut(|p| {
        p.install_brand();
        p.current = Some(color::BRAND);
    });
    SETTINGS.set(Settings {
        colors: DEFAULT_COLORS,
        ..SETTINGS.get()
    });
}

pub fn brand_active() -> bool {
    color::PROFILE.with_borrow(color::Presets::branded)
}

pub fn brand_wallpaper() -> bool {
    brand_active()
        && SETTINGS.get().pattern == [0; 8]
        && desktop::PROFILE
            .with_borrow(|p| p.wall.index == 0 && p.patterns.current.unwrap_or(0) == 0)
}

/// Canvas::preserve_rgb marks original image and palette pixels in the
/// spare high byte. Return those in their original RGB color space.
#[inline]
pub const fn brand_color(color: Color) -> Color {
    match color {
        0x01000000..=0x01ffffff => color & 0xffffff,
        BLACK => 0xe3ede9,
        WHITE => 0x141c23,
        GRAY => 0x34434e,
        DARK => 0x617381,
        NAVY | 0x000080 => 0x82e6c2,
        0x0000ff => 0x83b8ff,
        0xff0000 => 0xff8585,
        0xaa0055 => 0xef82ab,
        0x008000 => 0x7de9ae,
        0x00aa55 => 0x77c99f,
        0x008080 => 0x74c0cf,
        0x800000 => 0xff8a8a,
        _ => color,
    }
}

pub fn sound_enabled() -> bool {
    SETTINGS.get().sound
}

pub fn screen_saver() -> (Saver, u64) {
    let s = SETTINGS.get();
    (s.saver, s.timeout.clamp(1, 99) as u64 * 60_000)
}

pub fn double_click_ms() -> u64 {
    SETTINGS.get().interval
}

pub fn swap_mouse_buttons() -> bool {
    SETTINGS.get().swap
}

pub fn icon_spacing() -> i32 {
    SETTINGS.get().spacing
}

pub fn wrap_icon_titles() -> bool {
    SETTINGS.get().wrap_titles
}

pub fn grid_granularity() -> i32 {
    SETTINGS.get().grid
}

/// A new edit control starts with its caret visible. Keep USER's default
/// half-second cadence until the Desktop applet calls SetCaretBlinkTime.
pub fn caret_visible(elapsed: u64) -> bool {
    let interval = SETTINGS.get().blink.unwrap_or(500);
    elapsed % (2 * interval) < interval
}

/// Win16 GetSysColor, returned in the Canvas device palette.
pub fn system_color(index: usize) -> Color {
    nearest_color(SETTINGS.get().colors.get(index).copied().unwrap_or(BLACK))
}

/// CORE/SHELL/CONTROL/CPOTHER.C CreateBkPatBrush and PatternPaint.
/// An original one-bit pattern has its leftmost pixel in the high bit
/// of each row. The screen origin anchors the repeating 8 x 8 brush.
pub fn paint_desktop(c: &mut Canvas) {
    let settings = SETTINGS.get();
    let mut brush = color_dither(settings.colors[1]);
    let text = system_color(8);
    for (i, px) in brush.iter_mut().enumerate() {
        if settings.pattern[i / 8] & (0x80 >> (i & 7)) != 0 {
            *px = text
        }
    }
    if brush.iter().all(|&c| c == brush[0]) {
        c.clear(brush[0]);
    } else {
        c.pattern_blt(
            crate::gdi::Rect::new(0, 0, c.w, c.h),
            &brush,
            (0, 0),
            crate::gdi::Rop3::PATCOPY,
        );
    }
    desktop::paint_wallpaper(c, settings.tile);
}

// Both original apps use the same three WinHelp commands.
fn help_menu(about: &'static str) -> crate::api::Menu {
    use crate::api::Item;
    (
        "&Help",
        vec![
            Item::new("&Contents", "help"),
            Item::new("&Search for Help On...", "search"),
            Item::new("&How to Use Help", "usage"),
            Item::sep(),
            Item::new(about, "about"),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdi::GRAY;
    use crate::{
        api::{App, Event, Key, Mods},
        gdi::Rect,
    };

    // FNV-1a of RGB triplets, row-major. Expected values were taken
    // independently from the 640x480 VGA screen of the rebuilt programs
    // (including CONTROL.RES linked into MAIN.CPL). Coordinates exclude
    // the shell-owned caption, menu, frame and the mouse pointer.
    pub(super) fn rgb_checksum(c: &Canvas, rect: Rect) -> u64 {
        rgb_except(c, rect, Rect::default())
    }

    fn rgb_except(c: &Canvas, rect: Rect, omit: Rect) -> u64 {
        let mut result = 0xcbf29ce484222325_u64;
        for y in rect.y..rect.bottom() {
            let offset = (y * c.w + rect.x) as usize;
            for (x, color) in c.pixels[offset..offset + rect.w as usize]
                .iter()
                .enumerate()
            {
                if omit.contains(x as i32 + rect.x, y) {
                    continue;
                }
                for &byte in &color.to_be_bytes()[1..] {
                    result = (result ^ u64::from(byte)).wrapping_mul(0x100000001b3);
                }
            }
        }
        result
    }

    #[test]
    fn dark_presentation_maps_ui_once_and_leaves_artwork_untouched() {
        assert!(!brand_active());
        assert!(!brand_wallpaper());
        for (from, to) in [
            (BLACK, 0xe3ede9),
            (WHITE, 0x141c23),
            (GRAY, 0x34434e),
            (DARK, 0x617381),
            (NAVY, 0x82e6c2),
            (0x000080, 0x82e6c2),
            (0x0000ff, 0x83b8ff),
            (0xff0000, 0xff8585),
            (0xaa0055, 0xef82ab),
            (0x008000, 0x7de9ae),
            (0x00aa55, 0x77c99f),
            (0x008080, 0x74c0cf),
            (0x800000, 0xff8a8a),
            (0x123456, 0x123456),
        ] {
            assert_eq!(brand_color(from), to);
            assert_eq!(brand_color(to), to);
            assert_eq!(brand_color(0x01000000 | from), from);
        }
        use_brand();
        use_brand();
        assert!(brand_active());
        assert!(brand_wallpaper());
        assert_eq!(SETTINGS.get(), Settings::DEFAULT);
        assert_eq!(system_color(1), GRAY);
        assert_eq!(system_color(2), NAVY);
        color::PROFILE.replace(color::Presets::default());
    }

    #[test]
    fn vga_control_panel_and_clipboard_viewer() {
        let mut c = Canvas::new(640, 480);
        let panel = Control::default();
        let viewer = Clipboard::default();
        for (app, rect, expected) in [
            (
                &panel as &dyn App,
                Rect::new(26, 64, 422, 194),
                0x97f12a44f624ca51,
            ),
            (
                &viewer as &dyn App,
                Rect::new(32, 64, 312, 194),
                0xe50865f47d7ba79a,
            ),
        ] {
            c.clear(GRAY);
            c.push_clip(rect);
            app.draw(&mut c, rect, true, 0);
            c.pop_clip();
            assert_eq!(rgb_checksum(&c, rect), expected, "{}", app.title());
        }
    }

    #[test]
    fn vga_applet_dialogs() {
        let mut c = Canvas::new(640, 480);
        let client = Rect::new(26, 64, 422, 194);
        for (cmd, rect, expected) in [
            ("Sound", Rect::new(56, 73, 432, 200), 0x146e502f62d04dd2),
            ("Color", Rect::new(24, 40, 274, 344), 0x19afc43601cf8cb5),
        ] {
            let mut panel = Control::default();
            panel.event(Event::Command(cmd), client.w, client.h);
            panel.overlay(&mut c, client, 0);
            assert_eq!(rgb_checksum(&c, rect), expected, "{cmd}");
        }
    }

    #[test]
    fn vga_color_scheme_from_setup_profile() {
        // The rebuilt CONTROL.EXE used APPS/SETUP/CONTROL.SRC as its
        // CONTROL.INI. With the installer presets, P selects Pastel.
        let mut panel = Control::default();
        let mut c = Canvas::new(640, 480);
        let client = Rect::new(26, 64, 422, 194);
        for e in [
            Event::Key(Key::Enter, Mods::default()),
            Event::Key(Key::Char('p'), Mods::default()),
            Event::Text("p".into()),
        ] {
            panel.event(e, client.w, client.h);
        }
        panel.overlay(&mut c, client, 0);
        assert_eq!(
            rgb_checksum(&c, Rect::new(24, 40, 274, 344)),
            0x0fe8f804e08ac202
        );
    }

    #[test]
    fn vga_basic_custom_and_mixer_palettes() {
        let mut c = Canvas::new(640, 480);
        let client = Rect::new(26, 64, 422, 194);
        let mut panel = Control::default();
        panel.event(Event::Command("Color"), client.w, client.h);
        for (tabs, expected) in [(1, 0x859a492caef8de4a), (3, 0x6a527f55c5489202)] {
            for _ in 0..tabs {
                panel.event(Event::Key(Key::Tab, Mods::default()), client.w, client.h);
            }
            panel.event(Event::Key(Key::Space, Mods::default()), client.w, client.h);
            panel.event(Event::Text(" ".into()), client.w, client.h);
            panel.overlay(&mut c, client, 0);
            assert_eq!(rgb_checksum(&c, Rect::new(24, 40, 535, 344)), expected);
        }
    }

    #[test]
    fn vga_mouse_desktop_and_pattern_editor() {
        let mut c = Canvas::new(640, 480);
        let client = Rect::new(26, 64, 422, 194);
        let dialog = Rect::new(32, 43, 360, 367);
        // NOMOUSE.DRV disables the pattern editor. These captures use
        // the mouse driver, so omit its stationary arrow at screen center.
        let pointer = Rect::new(320, 240, 12, 20);
        let mut mouse = Control::default();
        mouse.event(Event::Command("Mouse"), client.w, client.h);
        mouse.overlay(&mut c, client, 0);
        assert_eq!(
            rgb_except(&c, Rect::new(40, 56, 360, 205), pointer),
            0xfd11b00377f4223b
        );
        let mut panel = Control::default();
        panel.event(Event::Command("Desktop"), client.w, client.h);
        panel.overlay(&mut c, client, 0);
        assert_eq!(rgb_except(&c, dialog, pointer), 0x655774711a8b5262);
        for event in [
            Event::Key(Key::Tab, Mods::default()),
            Event::Key(Key::Space, Mods::default()),
            Event::Tick(550),
        ] {
            panel.event(event, client.w, client.h);
        }
        panel.overlay(&mut c, client, 550);
        assert_eq!(rgb_except(&c, dialog, pointer), 0x174fb31f56f64cd8);
    }

    #[test]
    fn desktop_bits_repeat_at_screen_origin() {
        let original = SETTINGS.get();
        let mut c = Canvas::new(17, 9);
        paint_desktop(&mut c);
        assert_eq!(c.pixels, vec![GRAY; 153]);
        SETTINGS.set(Settings {
            pattern: [128, 1, 0, 0, 0, 0, 0, 0],
            ..original
        });
        paint_desktop(&mut c);
        SETTINGS.set(original);
        for y in 0..9 {
            for x in 0..17 {
                let expected = match (x % 8, y % 8) {
                    (0, 0) | (7, 1) => BLACK,
                    _ => GRAY,
                };
                assert_eq!(c.pixels[y * 17 + x], expected, "({x},{y})");
            }
        }
    }
}
