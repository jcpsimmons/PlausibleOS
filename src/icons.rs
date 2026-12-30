//! Program Manager's 32-pixel VGA resources. Decode each icon only once.
//! The data is embedded so the app also works outside its bundle.
//! PlausibleOS embeds the original .ico files and WINFILE/BITMAP.BMP from
//! the supplied archive. Most are under WIN31/{APPS,CORE/SHELL}, with
//! PIFEDIT in WIN31/WIN386R and MPLAYER and SOUNDREC in SONIC.
//! The Pi and Janus Navigator ports use their own PI.ICO and JANUS.ICO.
//!
//! WIN31/CORE/SHELL/PROGMAN/PMGROUP.C caches a strip of icons rendered on
//! the window background. The Rust equivalent caches individual masked
//! rasters, so they can be blitted over a different desktop background too.
use crate::{
    api::Kind,
    assets::Asset,
    gdi::{Canvas, Color, TRANSPARENT, vga},
};
use image::ImageFormat;

pub(crate) type Icon = [Color; 32 * 32];

/// WIN31/CORE/USER/WMICON.C, IDrawIcon and BltIcon, compose the destination
/// as (background AND mask) XOR color. In these VGA resources every masked
/// color is black, so the masked pixels always preserve the destination.
/// The ICO decoder exposes the AND plane as inverted alpha. A transparent
/// sentinel lets Canvas::blit perform the same operation in one pass.
pub(crate) fn decode(bytes: &[u8]) -> Icon {
    try_decode(bytes).expect("checked icon")
}

pub(crate) fn try_decode(bytes: &[u8]) -> Option<Icon> {
    // Old RC directory entries can leave wPlanes and wBitCount zero.
    // Select by bColorCount as on the 16-color display. In particular
    // HELPICON.ICO puts its color variant first and monochrome last.
    let count = u16::from_le_bytes([*bytes.get(4)?, *bytes.get(5)?]) as usize;
    let entry = bytes
        .get(6..6 + count * 16)?
        .chunks_exact(16)
        .find(|e| e[0..3] == [32, 32, 16]);
    let mut directory;
    let bytes = if let Some(entry) = entry {
        directory = bytes.to_vec();
        directory[4..6].copy_from_slice(&1u16.to_le_bytes());
        directory[6..22].copy_from_slice(entry);
        &directory[..]
    } else {
        bytes
    };
    let image = image::load_from_memory_with_format(bytes, ImageFormat::Ico)
        .ok()?
        .into_rgba8();
    if image.dimensions() != (32, 32) {
        return None;
    }
    let mut pixels = [TRANSPARENT; 32 * 32];
    for (dst, src) in pixels.iter_mut().zip(image.pixels()) {
        let [r, g, b, a] = src.0;
        // A colored pixel under the mask would invert the desktop. No icon
        // in either pack has one, so treat it as clear.
        if a != 0 {
            *dst = vga(Color::from_be_bytes([0, r, g, b]));
        }
    }
    Some(pixels)
}

macro_rules! icon {
    ($name:literal) => {{
        static ICON: Asset<Icon> =
            Asset::new(|p| decode(p.bytes(concat!("icons/", $name, ".ico"))));
        ICON.get()
    }};
}

fn program(kind: Kind) -> &'static Icon {
    match kind {
        Kind::Manager => icon!("progman"),
        Kind::Notepad => icon!("notepad"),
        Kind::Paint => icon!("pbrush"),
        Kind::Calc => icon!("calc"),
        Kind::Clock => icon!("clock"),
        Kind::Files => icon!("winfile"),
        Kind::Control => icon!("cpl"),
        Kind::Clipboard => icon!("clipbrd"),
        Kind::Charmap => icon!("charmap"),
        Kind::Write | Kind::Readme => icon!("write"),
        Kind::Calendar => icon!("calendar"),
        Kind::Print => icon!("printman"),
        Kind::Prompt => icon!("msdos"),
        Kind::Setup => icon!("setup"),
        Kind::Pif => icon!("pifedit"),
        Kind::Terminal => icon!("terminal"),
        Kind::Recorder => icon!("recorder"),
        Kind::Cardfile => icon!("cardfile"),
        Kind::Packager => icon!("packager"),
        Kind::MediaPlayer => icon!("mplayer"),
        Kind::SoundRecorder => icon!("soundrec"),
        Kind::Help => icon!("winhelp"),
        Kind::Pi => icon!("pi"),
        Kind::Browser | Kind::Webring => icon!("janus"),
        Kind::Shareware => icon!("shareware"),
        // draw() asks the app catalog for these.
        Kind::App(_) => icon!("pmgroup"),
        Kind::Game(game) => (game.info().icon)(),
    }
}

pub fn draw(c: &mut Canvas, x: i32, y: i32, kind: Kind) {
    if let Kind::App(id) = kind {
        return crate::apps::draw_icon(c, x, y, id);
    }
    c.artwork(x, y, 32, 32, program(kind));
}

pub fn group(c: &mut Canvas, x: i32, y: i32) {
    c.artwork(x, y, 32, 32, icon!("pmgroup"));
}

// WINFILE/WFINIT.C LoadBitmaps replaces blue with the window background.
// A transparent pixel picks up the already-painted background at draw time.
// WINFILE.H assigns BM_IND_CLOSE and BM_IND_OPEN to tiles 5 and 7.
struct Folder {
    small: [Color; 16 * 16],
    large: Icon,
}

static FOLDERS: Asset<[Folder; 2]> = Asset::new(|p| {
    let strip = image::load_from_memory_with_format(p.bytes("icons/bitmap.bmp"), ImageFormat::Bmp)
        .expect("valid embedded File Manager bitmap")
        .into_rgb8();
    [5, 7].map(|tile| {
        let small = std::array::from_fn(|i| {
            let [r, g, b] = strip
                .get_pixel(tile * 16 + (i % 16) as u32, (i / 16) as u32)
                .0;
            if [r, g, b] == [0, 0, 255] {
                TRANSPARENT
            } else {
                vga(Color::from_be_bytes([0, r, g, b]))
            }
        });
        let large = std::array::from_fn(|i| small[(i / 64) * 16 + (i % 32) / 2]);
        Folder { small, large }
    })
});

pub fn folder(c: &mut Canvas, x: i32, y: i32, open: bool) {
    c.artwork(x, y, 32, 32, &FOLDERS[usize::from(open)].large);
}

pub fn folder_small(c: &mut Canvas, x: i32, y: i32, open: bool) {
    c.artwork(x, y, 16, 16, &FOLDERS[usize::from(open)].small);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn original_color_rasters_are_distinct_and_masked() {
        let mut seen = HashSet::new();
        for kind in [
            Kind::Manager,
            Kind::Notepad,
            Kind::Paint,
            Kind::Calc,
            Kind::Clock,
            Kind::Files,
            Kind::Control,
            Kind::Clipboard,
            Kind::Charmap,
            Kind::Write,
            Kind::Calendar,
            Kind::Print,
            Kind::Prompt,
            Kind::Setup,
            Kind::Pif,
            Kind::Terminal,
            Kind::Recorder,
            Kind::Cardfile,
            Kind::Packager,
            Kind::MediaPlayer,
            Kind::SoundRecorder,
            Kind::Help,
            Kind::Pi,
            Kind::Browser,
            Kind::Game(crate::games::Game::Patience),
            Kind::Game(crate::games::Game::Declassify),
            Kind::Game(crate::games::Game::Ski),
        ] {
            let p = program(kind);
            assert!(seen.insert(p), "duplicate icon for {kind:?}");
            assert!(p.contains(&TRANSPARENT), "missing mask for {kind:?}");
            assert!(
                p.iter()
                    .any(|&c| c != TRANSPARENT && (c & 0xff) != ((c >> 16) & 0xff)),
                "monochrome {kind:?}"
            );
        }
    }

    fn check_capture(kind: Kind, width: usize, height: usize, expected: u32) {
        let mut c = Canvas::new(32, 32);
        c.clear(crate::gdi::WHITE);
        draw(&mut c, 0, 0, kind);
        let fingerprint = c
            .pixels
            .chunks_exact(32)
            .take(height)
            .flat_map(|row| &row[..width])
            .fold(0x811c9dc5u32, |h, &p| (h ^ p).wrapping_mul(0x01000193));
        assert_eq!(fingerprint, expected, "{kind:?}");
    }

    #[test]
    fn main_group_matches_vga_capture() {
        // White-backed icons in the original 640x480 desktop capture at
        // (165, 181) with 75x72 pitch. Setup shows only its first 10 columns.
        for (kind, width, expected) in [
            (Kind::Files, 32, 0x354c4a72),
            (Kind::Control, 32, 0xb575c2cc),
            (Kind::Print, 32, 0x4997d282),
            (Kind::Clipboard, 32, 0xfeb67ccd),
            (Kind::Prompt, 32, 0x73e6d064),
            (Kind::Setup, 10, 0xcc1d3272),
            (Kind::Pif, 32, 0xa976c498),
            (Kind::Readme, 32, 0x9c8a31e0),
        ] {
            check_capture(kind, width, 32, expected);
        }
    }

    #[test]
    fn accessories_group_matches_vga_capture() {
        // pmaccess_clean.png at (143, 159), five columns, 75x72 pitch.
        // The last row ends at the client edge after 29 visible scanlines.
        for (kind, height, expected) in [
            (Kind::Write, 32, 0x9c8a31e0),
            (Kind::Paint, 32, 0x90590ceb),
            (Kind::Terminal, 32, 0x942237cd),
            (Kind::Notepad, 32, 0x6d0ef5a5),
            (Kind::Recorder, 32, 0x3d844654),
            (Kind::Cardfile, 32, 0xff7b8fd0),
            (Kind::Calendar, 32, 0xf9577885),
            (Kind::Calc, 32, 0x9d7cfb93),
            (Kind::Clock, 32, 0x0e2a35da),
            (Kind::Packager, 32, 0x1f4abcf8),
            (Kind::Charmap, 29, 0xc3f6c326),
            (Kind::MediaPlayer, 29, 0xef919f21),
            (Kind::SoundRecorder, 29, 0x8d14e61b),
        ] {
            check_capture(kind, 32, height, expected);
        }
    }

    #[test]
    fn group_and_folders_preserve_the_destination_and_respect_clipping() {
        let background = 0x012345;
        let mut c = Canvas::new(48, 48);
        c.clear(background);
        group(&mut c, 8, 8);
        assert_eq!(c.pixels[8 * 48 + 8], background);
        assert!(c.pixels.contains(&0));
        assert_ne!(FOLDERS[0].small, FOLDERS[1].small);
        for i in 0..2 {
            let mut large = Canvas::new(32, 32);
            let mut small = Canvas::new(16, 16);
            large.clear(background);
            small.clear(background);
            folder(&mut large, 0, 0, i != 0);
            folder_small(&mut small, 0, 0, i != 0);
            assert!(large.pixels.contains(&0xffff00));
            for (n, &pixel) in large.pixels.iter().enumerate() {
                assert_eq!(pixel, small.pixels[(n / 64) * 16 + (n % 32) / 2]);
            }
        }
        c.clear(background);
        c.push_clip(crate::gdi::Rect::new(10, 10, 2, 2));
        draw(&mut c, -4, -4, Kind::Clock);
        c.pop_clip();
        assert_eq!(c.pixels.iter().filter(|&&p| p != background).count(), 4);
    }
}
