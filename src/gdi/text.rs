//! Fixed and proportional VGA raster fonts. Uses the non-justified,
//! non-rotated branch of CORE/GDI/TEXTOUT.C (IExtTextOut, TextWalk)
//! and DRIVERS/DISPLAY/4PLANE/BUILDSTR.ASM (non_justified_text).
//! The original hardware-specific glyph run builder produced temporary
//! offsets for a planar blitter. Here a row mask writes directly to RGB.

use super::{Canvas, Color, Rect};
use crate::assets;
use unicode_segmentation::UnicodeSegmentation;

// Width byte followed by the largest supported 32-bit mask rows.
pub(super) const MASK_SIZE: usize = 1 + 33 * 4;

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum Font {
    System,
    Normal,
    NormalBold,
    Sans10,
    Fixed,
    Serif,
    Serif10,
    Serif12,
    SymbolRaster,
    Symbol,
    Wingdings,
    Arial,
    ArialBold,
    Arial13,
    Arial13Bold,
    Arial15Bold,
    Arial16Bold,
    Arial19,
    Arial20,
    Arial21,
    Arial27,
    Arial28,
    Courier,
    Courier10,
    Courier12,
    CourierNew,
    CourierNew18,
    CourierNew25,
    Times,
    Times13,
    Times15,
    Times15Italic,
    Times21,
    Times29,
}

/// Glyph files under fonts/ in an asset pack, indexed by Font.
pub(crate) const FACES: [&str; 34] = [
    "system",
    "normal",
    "normal-bold",
    "sans10",
    "fixed",
    "serif",
    "serif10",
    "serif12",
    "symbol-vga",
    "symbol",
    "wingding",
    "arial",
    "arialb",
    "arial13",
    "arial13b",
    "arial15b",
    "arial16b",
    "arial19",
    "arial20",
    "arial21",
    "arial27",
    "arial28",
    "courier-vga",
    "courier-vga10",
    "courier-vga12",
    "courier",
    "cour18",
    "cour25",
    "times",
    "times13",
    "times15",
    "times15i",
    "times21",
    "times29",
];
const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    i == a.len() && i == b.len()
}

// Fixed-width row payloads make ANSI lookup constant time. The left margin
// reserves space for a negative TrueType A width. Advancing still uses the
// original GetCharWidth result and does not depend on the ink bounds.
struct Strike {
    height: i32,
    ascent: i32,
    internal: i32,
    external: i32,
    margin: i32,
    pitch: usize,
}

macro_rules! strike {
    ($face:ident,$name:literal,$height:literal,$ascent:literal,$internal:literal,$external:literal,$margin:literal,$pitch:literal) => {{
        const _: () = assert!($height * $pitch < MASK_SIZE);
        // FACES names the glyph file for each variant, in the same order.
        const _: () = assert!(same(FACES[Font::$face as usize], $name));
        Strike {
            height: $height,
            ascent: $ascent,
            internal: $internal,
            external: $external,
            margin: $margin,
            pitch: $pitch,
        }
    }};
}

impl Font {
    const fn strike(self) -> Strike {
        match self {
            // Name, height, ascent, internal/external leading, margin, row bytes.
            Self::System => strike!(System, "system", 16, 13, 3, 0, 0, 2),
            Self::Normal => strike!(Normal, "normal", 13, 11, 2, 0, 0, 2),
            Self::NormalBold => strike!(NormalBold, "normal-bold", 13, 11, 2, 0, 0, 2),
            Self::Sans10 => strike!(Sans10, "sans10", 16, 13, 3, 0, 0, 2),
            Self::Fixed => strike!(Fixed, "fixed", 15, 12, 3, 0, 0, 2),
            Self::Serif => strike!(Serif, "serif", 13, 11, 2, 0, 0, 2),
            Self::Serif10 => strike!(Serif10, "serif10", 16, 13, 3, 0, 0, 2),
            Self::Serif12 => strike!(Serif12, "serif12", 19, 15, 3, 0, 0, 2),
            Self::SymbolRaster => strike!(SymbolRaster, "symbol-vga", 13, 11, 2, 0, 0, 2),
            Self::Symbol => strike!(Symbol, "symbol", 13, 11, 2, 0, 2, 2),
            Self::Wingdings => strike!(Wingdings, "wingding", 14, 11, 2, 0, 1, 4),
            Self::Arial => strike!(Arial, "arial", 14, 11, 3, 0, 1, 2),
            Self::ArialBold => strike!(ArialBold, "arialb", 14, 11, 3, 0, 1, 2),
            Self::Arial13 => strike!(Arial13, "arial13", 16, 13, 3, 0, 1, 2),
            Self::Arial13Bold => strike!(Arial13Bold, "arial13b", 16, 13, 3, 0, 1, 2),
            Self::Arial15Bold => strike!(Arial15Bold, "arial15b", 18, 14, 3, 0, 1, 4),
            Self::Arial16Bold => strike!(Arial16Bold, "arial16b", 19, 15, 3, 1, 1, 4),
            Self::Arial19 => strike!(Arial19, "arial19", 22, 18, 3, 1, 1, 4),
            Self::Arial20 => strike!(Arial20, "arial20", 23, 19, 3, 1, 1, 4),
            Self::Arial21 => strike!(Arial21, "arial21", 24, 19, 3, 1, 1, 4),
            Self::Arial27 => strike!(Arial27, "arial27", 32, 26, 5, 1, 1, 4),
            Self::Arial28 => strike!(Arial28, "arial28", 32, 26, 4, 1, 1, 4),
            Self::Courier => strike!(Courier, "courier-vga", 13, 11, 0, 0, 0, 2),
            Self::Courier10 => strike!(Courier10, "courier-vga10", 16, 13, 0, 0, 0, 2),
            Self::Courier12 => strike!(Courier12, "courier-vga12", 20, 16, 0, 0, 0, 2),
            Self::CourierNew18 => strike!(CourierNew18, "cour18", 20, 15, 2, 0, 1, 2),
            Self::CourierNew25 => strike!(CourierNew25, "cour25", 29, 22, 4, 0, 1, 4),
            Self::CourierNew => strike!(CourierNew, "courier", 14, 11, 3, 0, 1, 2),
            Self::Times => strike!(Times, "times", 14, 11, 3, 0, 1, 2),
            Self::Times13 => strike!(Times13, "times13", 15, 12, 2, 1, 1, 2),
            Self::Times15 => strike!(Times15, "times15", 17, 13, 2, 1, 1, 2),
            Self::Times21 => strike!(Times21, "times21", 23, 18, 2, 1, 2, 4),
            Self::Times29 => strike!(Times29, "times29", 33, 26, 4, 1, 2, 4),
            Self::Times15Italic => strike!(Times15Italic, "times15i", 16, 13, 1, 1, 2, 4),
        }
    }

    pub const fn height(self) -> i32 {
        self.strike().height
    }
    pub const fn ascent(self) -> i32 {
        self.strike().ascent
    }
    pub const fn descent(self) -> i32 {
        self.height() - self.ascent()
    }
    pub const fn internal_leading(self) -> i32 {
        self.strike().internal
    }
    pub const fn external_leading(self) -> i32 {
        self.strike().external
    }
    pub const fn left_margin(self) -> i32 {
        self.strike().margin
    }
    pub const fn row_bytes(self) -> usize {
        self.strike().pitch
    }

    /// Advance byte followed by height() big-endian rows of row_bytes()
    /// bytes each. The top bit starts left_margin() pixels before the pen.
    pub fn ansi_glyph(self, byte: u8) -> Option<&'static [u8]> {
        let index = usize::from(byte.checked_sub(32)?);
        let strike = self.strike();
        let stride = 1 + strike.height as usize * strike.pitch;
        let start = index * stride;
        Some(&assets::current().strike(self as usize)[start..start + stride])
    }

    // DRIVERS/DISPLAY/4PLANE/CHARWDTH.ASM GetCharWidth, no simulated
    // weights. The VGA strikes specify #128 as their default glyph.
    fn ansi_or_default(self, byte: u8) -> &'static [u8] {
        self.ansi_glyph(byte)
            .unwrap_or_else(|| self.ansi_glyph(128).unwrap())
    }

    // BUILDSTR.ASM reserves the final pixel of simulated bold strings.
    pub fn overhang(self) -> i32 {
        i32::from(self == Self::NormalBold)
    }

    pub fn ansi_width(self, bytes: &[u8]) -> i32 {
        if self == Self::Fixed {
            return i32::try_from(bytes.len())
                .unwrap_or(i32::MAX)
                .saturating_mul(8);
        }
        bytes
            .iter()
            .map(|&b| i32::from(self.ansi_or_default(b)[0]))
            .fold(
                if bytes.is_empty() { 0 } else { self.overhang() },
                i32::saturating_add,
            )
    }

    pub fn advance(self, ch: char) -> i32 {
        self.cluster_width(ch.encode_utf8(&mut [0; 4]))
    }

    pub fn width(self, text: &str) -> i32 {
        if plain_ascii(text) {
            return self.ansi_width(text.as_bytes());
        }
        text.graphemes(true)
            .map(|s| self.cluster_width(s))
            .fold(self.overhang(), i32::saturating_add)
    }

    fn cluster_width(self, s: &str) -> i32 {
        if s == "\t" {
            return 4 * i32::from(self.ansi_or_default(b' ')[0]);
        }
        if s.starts_with(char::is_control) {
            return 0;
        }
        if self == Self::Fixed {
            return 8;
        }
        match self.ansi_code(s) {
            Some(byte) => i32::from(self.ansi_or_default(byte)[0]),
            None => i32::from(self.fallback(s)[0]),
        }
    }

    /// The VGA bitmap faces carry only the two C1 curly apostrophes.
    /// The original TrueType tables include the older Windows ANSI set,
    /// before later additions such as the euro. Keep absent glyphs on
    /// the host fallback path. Symbol fonts use Canvas::ansi directly.
    fn ansi_code(self, s: &str) -> Option<u8> {
        let ch = s.chars().next()?;
        if s.len() != ch.len_utf8() {
            return None;
        }
        match ch {
            ' '..='~' | '\u{a0}'..='ÿ' => Some(ch as u8),
            '‘' => Some(0x91),
            '’' => Some(0x92),
            _ if self.left_margin() == 0 || matches!(self, Self::Symbol | Self::Wingdings) => None,
            _ => {
                let index = "‚ƒ„…†‡ˆ‰Š‹Œ"
                    .chars()
                    .position(|c| c == ch)
                    .map(|i| 0x82 + i as u8)
                    .or_else(|| {
                        "“”•–—˜™š›œ"
                            .chars()
                            .position(|c| c == ch)
                            .map(|i| 0x93 + i as u8)
                    })
                    .or_else(|| (ch == 'Ÿ').then_some(0x9f))?;
                (self.ansi_glyph(index) != self.ansi_glyph(128)).then_some(index)
            }
        }
    }

    fn fallback(self, s: &str) -> [u8; MASK_SIZE] {
        #[cfg(target_os = "macos")]
        if let Some(glyph) = super::unicode::rasterize(self, s) {
            return glyph;
        }
        #[cfg(not(target_os = "macos"))]
        if let Some(glyph) = super::extended::rasterize(self, s) {
            return glyph;
        }
        let _ = s;
        let default = self.ansi_or_default(128);
        let mut mask = [0; MASK_SIZE];
        mask[..default.len()].copy_from_slice(default);
        mask
    }
}

fn plain_ascii(text: &str) -> bool {
    text.bytes().all(|c| (b' '..=b'~').contains(&c))
}

impl Canvas {
    fn text_visible(&self, x: i32, y: i32, font: Font) -> bool {
        !self.clip.is_empty()
            && x.saturating_sub(font.left_margin()) < self.clip.right()
            && y < self.clip.bottom()
            && y.saturating_add(font.height()) > self.clip.y
    }

    /// Raw Windows ANSI text. As in 4PLANE/BUILDSTR.ASM, skip fully clipped
    /// characters, mask partial glyphs, and stop at the far edge of the clip.
    pub fn ansi(&mut self, mut x: i32, y: i32, bytes: &[u8], font: Font, color: Color) {
        if !self.text_visible(x, y, font) {
            return;
        }
        for &byte in bytes {
            if x.saturating_sub(font.left_margin()) >= self.clip.right() {
                break;
            }
            let glyph = font.ansi_or_default(byte);
            self.output_glyph(x, y, glyph, font, color);
            x = x.saturating_add(i32::from(glyph[0]));
        }
    }

    /// UTF-8 entry point. A grapheme outside the Win16 strikes uses
    /// a host-rendered monochrome mask in the same cell.
    pub fn text(&mut self, mut x: i32, y: i32, text: &str, font: Font, color: Color) {
        if !self.text_visible(x, y, font) {
            return;
        }
        if plain_ascii(text) {
            self.ansi(x, y, text.as_bytes(), font, color);
            return;
        }
        for cluster in text.graphemes(true) {
            if x.saturating_sub(font.left_margin()) >= self.clip.right() {
                break;
            }
            let extra;
            let glyph = if let Some(byte) = font.ansi_code(cluster) {
                font.ansi_or_default(byte)
            } else if cluster.starts_with(char::is_control) {
                x = x.saturating_add(font.cluster_width(cluster));
                continue;
            } else {
                extra = font.fallback(cluster);
                &extra
            };
            self.output_glyph(x, y, glyph, font, color);
            x = x.saturating_add(i32::from(glyph[0]));
        }
    }

    fn output_glyph(&mut self, x: i32, y: i32, glyph: &[u8], font: Font, color: Color) {
        let x = x.saturating_sub(font.left_margin());
        let pitch = font.row_bytes();
        let width = if font.left_margin() == 0 {
            i32::from(glyph[0])
        } else {
            (pitch * 8) as i32
        };
        let r = Rect::new(x, y, width, font.height()).intersect(self.clip);
        if r.is_empty() {
            return;
        }
        for row in r.y..r.bottom() {
            let source = 1 + (row - y) as usize * pitch;
            let mut mask = if pitch == 2 {
                u32::from_be_bytes([glyph[source], glyph[source + 1], 0, 0])
            } else {
                u32::from_be_bytes(glyph[source..source + 4].try_into().unwrap())
            } << (r.x - x);
            let dest = self.index(r.x, row);
            // Use the CPU's leading-zero instruction to skip transparent runs.
            while mask != 0 {
                let col = mask.leading_zeros();
                if col >= r.w as u32 {
                    break;
                }
                self.pixels[dest + col as usize] = color;
                mask &= !(0x8000_0000 >> col);
            }
        }
    }

    pub fn center(&mut self, r: Rect, text: &str, font: Font, color: Color) {
        if !r.is_empty() {
            self.push_clip(r);
            self.text(
                r.x.saturating_add((r.w - font.width(text)) / 2),
                r.y.saturating_add((r.h - font.height()) / 2),
                text,
                font,
                color,
            );
            self.pop_clip();
        }
    }
}
