//! APPS/WRITE/FORM1.C FormatLine, Justify and DxpFromCh.
//! Fixed 96 dpi VGA device, one level of font runs, no printer metrics.
//! Wrap at the text column, not the window edge. The last partial word
//! is retried on the next line and a long unbroken word always advances.
use super::{model::*, wri};
use crate::{assets::Asset, gdi::*};

pub const SEL: i32 = 19; // SCRNDEFS.H xaSelBar = 288 twips
pub const TOP: i32 = 4; // dyaWwInit = 60 twips
pub const SB: i32 = 16;
pub const RULER: i32 = 39;
pub fn px(twips: i32) -> i32 {
    (twips + 7) / 15
}
// FORMAT2.C CchExpPgn uses parentheses on the screen and expands
// to the current page number only on the printer path.
pub const PAGE_NUMBER: &str = "(page)";
pub fn is_page_number(unit: Unit) -> bool {
    unit.ch == '\x01' && unit.style.0[3] & 64 != 0
}
pub fn is_break(ch: char) -> bool {
    matches!(ch, '\n' | '\x0b' | '\x0c' | '\u{fffc}')
}

#[derive(Clone, Copy)]
pub struct Strike {
    pub ascent: i32,
    pub descent: i32,
    script: i32,
    native: Option<Font>,
    face: usize,
    px: i32,
    index: usize,
    base: i32,
}
fn pack() -> &'static [u8] {
    static PACK: Asset<&'static [u8]> = Asset::new(|p| p.bytes("write/strikes.bin"));
    PACK.get()
}
const SIZES_PX: [i32; 7] = [11, 13, 15, 16, 19, 24, 32];
const COUNT: usize = 3 * 4 * 7 * 224;
/// Every glyph offset and bitmap must lie inside a replacement file.
pub(crate) fn check(pack: &[u8]) -> Result<(), String> {
    let tail = 3 * (COUNT / 224);
    let inside = (0..COUNT).all(|i| {
        let glyph = pack
            .get(i * 4..i * 4 + 4)
            .map(|b| COUNT * 4 + u32::from_le_bytes(b.try_into().unwrap()) as usize)
            .and_then(|start| pack.get(start..));
        glyph.is_some_and(|g| {
            g.len() >= 5 + tail && {
                let (w, h) = (usize::from(g[3]), usize::from(g[4]));
                g.len() >= 5 + tail + w.div_ceil(8) * h
            }
        })
    });
    inside
        .then_some(())
        .ok_or_else(|| "damaged document font".into())
}
impl Strike {
    pub fn select(doc: &Doc, style: Chp) -> Self {
        let font = &doc.fonts[style.font()];
        let face = match font.name.as_str() {
            "Times New Roman" | "Tms Rmn" | "Times" | "MS Serif" => 1,
            "Courier New" | "Courier" | "Fixedsys" => 2,
            "Symbol" | "Wingdings" => 3,
            "Arial" | "MS Sans Serif" | "Helv" => 0,
            _ => match font.family & 0xf0 {
                0x10 => 1,
                0x30 => 2,
                _ => 0,
            },
        };
        let px = (i32::from(style.hps()).clamp(8, 254) * 2 + 1) / 3;
        let (size, &base) = SIZES_PX
            .iter()
            .enumerate()
            .min_by_key(|(_, p)| (**p - px).abs())
            .unwrap();
        let index = ((face * 4 + usize::from(style.0[1] & 3)) * 7 + size) * 224;
        let script = style.script().signum() as i32 * 4;
        let native = match (font.name.as_str(), style.0[1] & 3, px) {
            ("Tms Rmn" | "MS Serif", 0, 11) => Some(Font::Serif),
            ("Tms Rmn" | "MS Serif", 0, 13) => Some(Font::Serif10),
            ("Tms Rmn" | "MS Serif", 0, 16) => Some(Font::Serif12),
            ("Courier", 0, 11) => Some(Font::Courier),
            ("Courier", 0, 13) => Some(Font::Courier10),
            ("Courier", 0, 16) => Some(Font::Courier12),
            ("Fixedsys", _, _) => Some(Font::Fixed),
            ("Wingdings", _, _) => Some(Font::Wingdings),
            ("MS Sans Serif" | "Helv", 0, 11) => Some(Font::Normal),
            ("MS Sans Serif" | "Helv", 0, 13) => Some(Font::Sans10),
            _ => match (face, style.0[1] & 3, px) {
                (0, 0, 20) => Some(Font::Arial20),
                (0, 0, 21) => Some(Font::Arial21),
                (0, 0, 27) => Some(Font::Arial27),
                (0, 0, 28) => Some(Font::Arial28),
                _ => None,
            },
        };
        // FORM1.C uses tmAscent + tmExternalLeading. The final three
        // bytes per strike are the original VGA TEXTMETRIC values.
        let (ascent, descent) = if let Some(f) = native {
            (f.ascent() + f.external_leading(), f.height() - f.ascent())
        } else if face == 3 {
            (
                Font::Symbol.ascent(),
                Font::Symbol.height() - Font::Symbol.ascent(),
            )
        } else {
            let pack = pack();
            let i = pack.len() - 3 * (COUNT / 224) + 3 * (index / 224);
            let scaled = |n: i32| (n * px + base / 2) / base;
            (
                scaled(i32::from(pack[i]) + i32::from(pack[i + 2])),
                scaled(i32::from(pack[i + 1])),
            )
        };
        Self {
            ascent: ascent + script.max(0),
            descent: descent + (-script).max(0),
            script,
            face,
            px,
            index,
            base,
            native,
        }
    }
    fn glyph(&self, ch: char) -> Option<&'static [u8]> {
        if self.face == 3 {
            return None;
        }
        let byte = wri::ansi(ch)?;
        let pack = pack();
        let i = (self.index + usize::from(byte.checked_sub(32)?)) * 4;
        let start = COUNT * 4 + u32::from_le_bytes(pack[i..i + 4].try_into().unwrap()) as usize;
        Some(&pack[start..])
    }
    fn scale(&self, n: i32) -> i32 {
        (n.abs() * self.px + self.base / 2) / self.base * n.signum()
    }
    fn fallback(self) -> Font {
        if self.face == 3 {
            Font::Symbol
        } else {
            Font::Sans10
        }
    }
    pub fn width(self, ch: char) -> i32 {
        if let Some(f) = self.native {
            return f.advance(ch).max(1);
        }
        self.glyph(ch)
            .map_or_else(|| self.fallback().advance(ch), |g| self.scale(g[0] as i32))
            .max(1)
    }
    pub fn draw(self, c: &mut Canvas, x: i32, baseline: i32, ch: char, color: Color) {
        if ch.is_control() || ch == ' ' {
            return;
        }
        let baseline = baseline - self.script;
        if let Some(f) = self.native {
            c.text(
                x,
                baseline - f.ascent(),
                ch.encode_utf8(&mut [0; 4]),
                f,
                color,
            );
            return;
        }
        let Some(g) = self.glyph(ch) else {
            let f = self.fallback();
            c.text(
                x,
                baseline - f.ascent(),
                ch.encode_utf8(&mut [0; 4]),
                f,
                color,
            );
            return;
        };
        let x = x + self.scale(g[1] as i8 as i32);
        let y = baseline - self.scale(g[2] as i8 as i32);
        let w = g[3] as i32;
        let h = g[4] as i32;
        if w == 0 || h == 0 {
            return;
        }
        let sw = self.scale(w).max(1);
        let sh = self.scale(h).max(1);
        let stride = (w + 7) / 8;
        for dy in 0..sh {
            let row = 5 + (dy * h / sh) * stride;
            for dx in 0..sw {
                let ix = dx * w / sw;
                if g[(row + ix / 8) as usize] & (128 >> (ix & 7)) != 0 {
                    c.pixel(x + dx, y + dy, color)
                }
            }
        }
    }
}

#[derive(Debug)]
pub struct Line {
    pub start: usize,
    pub end: usize,
    pub top: i32,
    pub h: i32,
    pub descent: i32,
    pub page: i32,
    pub x: Vec<i32>,
}
impl Line {
    pub fn screen_x(&self, cp: usize) -> i32 {
        self.x[cp.clamp(self.start, self.end) - self.start]
    }
    pub fn hit(&self, x: i32) -> usize {
        let index = self
            .x
            .windows(2)
            .position(|p| x < (p[0] + p[1] + 1) / 2)
            .unwrap_or(self.x.len() - 1);
        self.start + index
    }
    pub fn limit(&self, doc: &Doc) -> usize {
        if self.end > self.start && is_break(doc.units[self.end - 1].ch) {
            self.end - 1
        } else {
            self.end
        }
    }
}

pub struct Layout {
    pub lines: Vec<Line>,
    pub height: i32,
    pub width: i32,
}
impl Layout {
    pub fn new(doc: &Doc) -> Self {
        let mut lines = Vec::new();
        let (mut start, mut top, mut page, mut page_y) = (0, 0i32, doc.page_start(), 0);
        let mut width = px(doc.width) + SEL * 2;
        let mut pages = doc.pages.iter().copied().peekable();
        loop {
            let mut line = format_line(doc, start, PAGE_NUMBER);
            while let Some(&(number, cp)) = pages.peek() {
                if cp >= line.end && cp != line.start {
                    break;
                }
                page = i32::from(number);
                page_y = 0;
                pages.next();
            }
            if doc.pages.is_empty() && page_y > 0 && page_y + line.h > px(doc.height) {
                page += 1;
                page_y = 0
            }
            line.top = top;
            line.page = page;
            top = top.saturating_add(line.h).min(i32::MAX - 65536);
            if doc.pages.is_empty() {
                page_y += line.h;
            }
            width = width.max(*line.x.last().unwrap() + SEL * 2);
            let next = line.end;
            lines.push(line);
            if start == doc.len() {
                break;
            }
            let last = doc.units[next - 1].ch;
            if next == doc.len() && !is_break(last) {
                break;
            }
            if doc.pages.is_empty() && last == '\x0c' {
                page += 1;
                page_y = 0
            }
            start = next;
        }
        Self {
            lines,
            height: top,
            width,
        }
    }
    pub fn index(&self, cp: usize) -> usize {
        self.lines
            .partition_point(|l| l.start <= cp)
            .saturating_sub(1)
    }
    pub fn line(&self, cp: usize) -> &Line {
        &self.lines[self.index(cp)]
    }
    pub fn at(&self, y: i32) -> &Line {
        &self.lines[self.lines.partition_point(|l| l.top <= y).saturating_sub(1)]
    }
}

fn tab(doc: &Doc, pap: &Pap, index: usize, x: i32) -> i32 {
    if let Some((t, decimal)) = pap.tabs().find(|&(p, _)| px(p) > x) {
        let mut end = px(t);
        if decimal {
            for u in doc.units[index + 1..]
                .iter()
                .take_while(|u| !matches!(u.ch, '.' | '\t' | '\n' | '\x0b' | '\x0c'))
            {
                end -= Strike::select(doc, u.style).width(u.ch);
                if end <= x {
                    break;
                }
            }
        }
        (end - x).max(1)
    } else {
        48 - x.rem_euclid(48)
    }
}

pub(super) fn format_line(doc: &Doc, start: usize, page_field: &str) -> Line {
    let para = &doc.paras[doc.para_index(start)];
    let pap = &para.pap;
    // PICTURE2.C FormatGraphics. USER clips successive picture bands.
    // Rust keeps them in one line and clips only the visible scanlines.
    if let Some(pic) = doc.units.get(start).and_then(|&u| doc.picture(u)) {
        let offset = match pap.align() {
            1 => (doc.width - pap.right() + pap.left() - pic.dx * 15) / 2,
            2 => doc.width - pap.right() - pic.dx * 15,
            _ => pic.offset,
        };
        let left = px(pap.left().max(offset));
        return Line {
            start,
            end: start + 1,
            top: 0,
            h: pic.dy,
            descent: 0,
            page: 0,
            x: vec![left, left + pic.dx],
        };
    }
    let indent = if para.start == start { pap.indent() } else { 0 };
    let left = px((pap.left() + indent).max(0));
    let right = px(doc.width - pap.right()).max(left + 1);
    let mut x = left;
    let mut widths = Vec::new();
    let mut break_at = 0;
    for (i, unit) in doc.units[start..].iter().take(255).enumerate() {
        let ch = unit.ch;
        if is_break(ch) {
            widths.push(0);
            break;
        }
        let w = if ch == '\t' {
            tab(doc, pap, start + i, x)
        } else if is_page_number(*unit) {
            let strike = Strike::select(doc, unit.style);
            page_field.chars().map(|ch| strike.width(ch)).sum()
        } else {
            Strike::select(doc, unit.style).width(ch)
        };
        if i > 0 && x + w > right && ch != ' ' {
            if break_at != 0 {
                widths.truncate(break_at)
            }
            break;
        }
        widths.push(w);
        x += w;
        if matches!(ch, ' ' | '-' | '\t') {
            break_at = i + 1
        }
    }
    let end = start + widths.len();
    let units = &doc.units[start..end];
    let wrap = end < doc.len() && units.last().is_some_and(|u| !is_break(u.ch));
    let shift = justify(pap.align(), units, &mut widths, right - left, wrap);
    let mut xpos = Vec::with_capacity(widths.len() + 1);
    let mut cursor = left + shift;
    xpos.push(cursor);
    for w in widths {
        cursor += w;
        xpos.push(cursor)
    }
    let mut ascent = 0;
    let mut descent = 0;
    let mut prev = None;
    for u in units {
        if prev == Some(u.style) {
            continue;
        }
        let font = Strike::select(doc, u.style);
        ascent = ascent.max(font.ascent);
        descent = descent.max(font.descent);
        prev = Some(u.style);
    }
    if units.is_empty() {
        let font = Strike::select(doc, doc.style(start));
        ascent = font.ascent;
        descent = font.descent
    }
    let mut h = ascent + descent;
    if pap.spacing() > 240 {
        h = h.max(px(pap.spacing()))
    }
    Line {
        start,
        end,
        top: 0,
        h,
        descent,
        page: 0,
        x: xpos,
    }
}

// FORM1.C Justify distributes extra pixels beginning at the final space.
// Ragged final lines are never expanded. Trailing white space is not part
// of xpReal, the line width used for alignment.
fn justify(jc: u8, units: &[Unit], widths: &mut [i32], room: i32, wrap: bool) -> i32 {
    let real = units
        .iter()
        .rposition(|u| !u.ch.is_whitespace())
        .map_or(0, |i| i + 1);
    let dx = (room - widths[..real].iter().sum::<i32>()).max(0);
    match jc {
        1 => dx / 2,
        2 => dx,
        3 if wrap => {
            let spaces = units[..real].iter().filter(|u| u.ch == ' ').count() as i32;
            if spaces > 0 {
                let extra = dx / spaces;
                let mut wide = dx % spaces;
                for i in (0..real).rev() {
                    if units[i].ch == ' ' {
                        widths[i] += extra + i32::from(wide > 0);
                        wide -= 1;
                    }
                }
            }
            0
        }
        _ => 0,
    }
}
