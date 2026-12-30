//! Original 16-color art for the PlausibleOS games: the display palette,
//! hand-set pixel shapes, a halftone of the Janus bust and the two icons.
use crate::{
    gdi::{Canvas, Color, PALETTE, Rect, TEAL, TRANSPARENT},
    icons::Icon,
};
use std::sync::LazyLock;

pub const INK: Color = PALETTE[0];
pub const WINE: Color = PALETTE[1];
pub const MOSS: Color = PALETTE[2];
pub const OLIVE: Color = PALETTE[3];
pub const NIGHT: Color = PALETTE[4];
pub const PLUM: Color = PALETTE[5];
pub const SLATE: Color = PALETTE[7];
pub const SILVER: Color = PALETTE[8];
pub const RED: Color = PALETTE[9];
pub const YELLOW: Color = PALETTE[11];
pub const BLUE: Color = PALETTE[12];
pub const CYAN: Color = PALETTE[14];
pub const PAPER: Color = PALETTE[15];

/// Draw rows of characters. Spaces and unknown letters stay clear.
pub fn stamp(c: &mut Canvas, x: i32, y: i32, rows: &[&str], scale: i32, color: Color) {
    for (j, row) in rows.iter().enumerate() {
        for (i, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                c.fill(
                    Rect::new(x + i as i32 * scale, y + j as i32 * scale, scale, scale),
                    color,
                );
            }
        }
    }
}

/// A stable pseudo-random value for the censor mosaic.
pub fn noise(x: i32, y: i32) -> u32 {
    let mut n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca77);
    n ^= n >> 13;
    n = n.wrapping_mul(0xc2b2_ae35);
    n ^ (n >> 16)
}

/// Blocks of `colors`, chosen by position, as over a censored picture.
pub fn mosaic(c: &mut Canvas, r: Rect, block: i32, salt: i32, colors: &[Color]) {
    c.push_clip(r);
    for j in 0..(r.h + block - 1) / block {
        for i in 0..(r.w + block - 1) / block {
            let pick = noise(i + salt * 31, j + salt * 17) as usize % colors.len();
            c.fill(
                Rect::new(r.x + i * block, r.y + j * block, block, block),
                colors[pick],
            );
        }
    }
    c.pop_clip();
}

/// The two-faced bust from the PlausibleOS mark, screened with an ordered
/// dither into `shades` from dark to light. The black ground stays clear.
pub fn janus(w: i32, h: i32, shades: &[Color]) -> Canvas {
    let gray = image::load_from_memory(include_bytes!("../../assets/brand/Janus.png"))
        .expect("Janus")
        .crop_imm(60, 70, 300, 400)
        .resize_exact(w as u32, h as u32, image::imageops::FilterType::Triangle)
        .into_luma8();
    let mut c = Canvas::new(w, h);
    for (x, y, p) in gray.enumerate_pixels() {
        const BAYER: [u32; 4] = [0, 2, 3, 1];
        let threshold = BAYER[((y % 2) * 2 + x % 2) as usize] * 64 + 32;
        let steps = shades.len() as u32;
        let level = (u32::from(p[0]) * steps + threshold) / 256;
        c.pixels[(y * w as u32 + x) as usize] = if p[0] < 24 || level == 0 {
            TRANSPARENT
        } else {
            shades[(level.min(steps) - 1) as usize]
        };
    }
    c
}

fn icon(draw: impl FnOnce(&mut Canvas)) -> Icon {
    let mut c = Canvas::new(32, 32);
    c.clear(TRANSPARENT);
    draw(&mut c);
    c.pixels.try_into().expect("32 by 32")
}

/// Two cards: a halftone back behind an ace.
pub fn patience_icon() -> &'static Icon {
    static ICON: LazyLock<Icon> = LazyLock::new(|| {
        icon(|c| {
            c.fill(Rect::new(3, 2, 18, 25), INK);
            c.fill(Rect::new(4, 3, 16, 23), NIGHT);
            for y in (5..24).step_by(3) {
                for x in (6..19).step_by(3) {
                    c.fill(Rect::new(x + (y / 3) % 2, y, 1, 1), CYAN);
                }
            }
            c.fill(Rect::new(11, 6, 19, 25), INK);
            c.fill(Rect::new(12, 7, 17, 23), PAPER);
            stamp(c, 14, 9, &[" # ", "# #", "###", "# #", "# #"], 1, WINE);
            stamp(
                c,
                15,
                15,
                &[
                    "     #     ",
                    "    ###    ",
                    "   #####   ",
                    "  #######  ",
                    " ######### ",
                    "###########",
                    "###########",
                    " ### # ### ",
                    "    ###    ",
                    "   #####   ",
                ],
                1,
                INK,
            );
        })
    });
    &ICON
}

/// A page with a dog-ear, a censored block and a red seal.
pub fn declassify_icon() -> &'static Icon {
    static ICON: LazyLock<Icon> = LazyLock::new(|| {
        icon(|c| {
            c.fill(Rect::new(4, 1, 23, 30), INK);
            c.fill(Rect::new(5, 2, 21, 28), PAPER);
            c.fill(Rect::new(20, 1, 7, 7), TRANSPARENT);
            for n in 0..7 {
                c.fill(Rect::new(20, 1 + n, n + 1, 1), INK);
                if n > 1 {
                    c.fill(Rect::new(21, 1 + n, n - 1, 1), SILVER);
                }
            }
            for y in [6, 9] {
                c.fill(Rect::new(8, y, 10, 1), SLATE);
            }
            mosaic(c, Rect::new(8, 12, 15, 9), 3, 3, &[INK, SLATE, TEAL, NIGHT]);
            c.fill(Rect::new(8, 24, 8, 1), SLATE);
            c.fill(Rect::new(8, 27, 6, 1), SLATE);
            stamp(
                c,
                17,
                21,
                &[
                    "  #####  ",
                    " ####### ",
                    "#########",
                    "#########",
                    "#########",
                    "#########",
                    "#########",
                    " ####### ",
                    "  #####  ",
                ],
                1,
                RED,
            );
            stamp(c, 20, 24, &["# #", " # ", "# #"], 1, YELLOW);
        })
    });
    &ICON
}
