//! Program Manager's Main group. The tools here run entirely inside the Rust
//! process. DOS program launches and Windows driver installation are excluded.
pub(crate) mod oem;
mod pif;
mod print;
mod prompt;
mod setup;

pub use pif::Pif;
pub use print::Print;
pub use prompt::Prompt;
pub use setup::Setup;

use crate::api::*;
use crate::gdi::*;

fn help(about: &'static str) -> Menu {
    (
        "&Help",
        vec![
            Item::new("&Contents", "help"),
            Item::sep(),
            Item::new(about, "about"),
        ],
    )
}
fn full_help(about: &'static str) -> Menu {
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
fn message(title: &str, body: &str) -> Action {
    Action::Message(title.to_owned(), body.to_owned())
}

/// Replaces the distribution-specific README.WRI in Program Manager's Main
/// group. The ported Write engine owns selection, scrolling, editing and saving.
pub const README: &str = include_str!("mainapps/README.txt");

#[cfg(test)]
mod vga_tests {
    use super::*;

    // FNV-1a over 0x00RRGGBB pixels of the corresponding regions in stock
    // VGA captures. Pixel coordinates are relative to a 640x480 desktop.
    fn check(c: &Canvas, area: Rect, expected: u64) {
        let mut value = 0xcbf29ce484222325u64;
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                let rgb = c.pixels[(y * c.w + x) as usize];
                value = (value ^ u64::from(rgb)).wrapping_mul(0x100000001b3);
            }
        }
        assert_eq!(value, expected, "VGA region {area:?}");
    }

    fn client(app: &dyn App, area: Rect, time: u64, expected: u64) {
        let mut c = Canvas::new(640, 480);
        c.push_clip(area);
        app.draw(&mut c, area, true, time);
        c.pop_clip();
        check(&c, area, expected);
    }

    #[test]
    fn main_utility_clients() {
        client(
            &Print::default(),
            Rect::new(26, 64, 606, 340),
            0,
            0x4f108bbfe22e6bcd,
        );
        client(
            &Setup::default(),
            Rect::new(127, 161, 385, 74),
            0,
            0x1e9e639e6f7bc48e,
        );
    }

    #[test]
    fn pif_editor_and_auxiliary_windows() {
        let mut p = Pif::default();
        let r = Rect::new(16, 90, 447, 285);
        client(&p, r, 0, 0xb2015fdc7702f07e);
        let mut c = Canvas::new(640, 480);
        p.event(Event::Command("286"), r.w, r.h);
        p.overlay(&mut c, r, 0);
        check(&c, Rect::new(120, 156, 402, 169), 0xbcb0425eab37196f);
        let key = |k| Event::Key(k, Mods::default());
        assert!(matches!(
            p.event(key(Key::Enter), r.w, r.h),
            Action::ResizeClient(449, 322)
        ));
        client(&p, Rect::new(16, 90, 449, 322), 500, 0x86ae28d3ce656b3b);
        p.event(Event::Command("386"), 449, 322);
        p.event(
            Event::Down(230, 239, Mouse::Left, Mods::default(), 1),
            r.w,
            r.h,
        );
        p.event(Event::Up(230, 239, Mouse::Left, Mods::default()), r.w, r.h);
        p.overlay(&mut c, r, 0);
        check(&c, Rect::new(24, 103, 483, 377), 0x1d909bbf44649fc5);
        p.event(Event::Text("99".into()), r.w, r.h);
        assert!(p.dirty());
        p.event(
            Event::Down(439, 89, Mouse::Left, Mods::default(), 1),
            r.w,
            r.h,
        );
        p.event(Event::Up(439, 89, Mouse::Left, Mods::default()), r.w, r.h);
        assert!(!p.inactive_title());
        assert!(!p.dirty());
    }
}
