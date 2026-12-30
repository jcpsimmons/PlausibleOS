//! Monochrome VGA pointers. Unlike an RGBA cursor, a Windows 3.1 I-beam
//! inverts the pixels beneath it. Compose after the desktop is painted,
//! without leaving cursor pixels in a document or its undo history.
//!
//! Data layout: each 32x32 resource has two one-byte hotspot coordinates
//! followed by 32 rows of big-endian AND / XOR bit masks, top to bottom.
//! The 4PLANE VGA makefile selects RC_HIGH. The move pointer comes from
//! CORE/USER/SIZEALL, Paintbrush supplies FLOOD and PICK and WinHelp
//! uses WINAPP/WINRES/BRHAND. Preserve the original bytes on disk.

use crate::{
    api::Cursor,
    assets::Asset,
    gdi::{Canvas, Color, Rect, WHITE},
};

const RECORD: usize = 2 + 32 * 8;
// One monochrome CUR directory entry and BITMAPINFOHEADER, followed
// by two palette entries, the XOR plane and finally the AND plane.
// Resource rows have a bottom-left origin. Convert once per asset pack.
pub(crate) fn unpack(cur: &[u8]) -> Option<[u8; RECORD]> {
    if cur.len() != 326
        || !(cur[2] == 2 && cur[4] == 1 && cur[6] == 32 && cur[7] == 32 && cur[18] == 22)
        || !(cur[10] < 32 && cur[12] < 32 && cur[36] == 1)
    {
        return None;
    }
    let mut record = [0; RECORD];
    record[0] = cur[10];
    record[1] = cur[12];
    for i in 0..128 {
        let row = i / 4;
        let byte = i % 4;
        let src = 70 + (31 - row) * 4 + byte;
        record[2 + 8 * row + byte] = cur[src + 128];
        record[6 + 8 * row + byte] = cur[src];
    }
    Some(record)
}
fn mask(cursor: Cursor) -> Option<&'static [u8]> {
    macro_rules! cursor_mask {
        ($name:literal) => {{
            static MASK: Asset<[u8; RECORD]> = Asset::new(|p| {
                unpack(p.bytes(concat!("cursors/", $name, ".CUR"))).expect("checked cursor")
            });
            MASK.get()
        }};
    }
    Some(match cursor {
        Cursor::Arrow => cursor_mask!("NORMAL"),
        Cursor::Text => cursor_mask!("IBEAM"),
        Cursor::Cross => cursor_mask!("CROSS"),
        Cursor::Wait => cursor_mask!("WAIT"),
        Cursor::Move => cursor_mask!("SIZEALL"),
        Cursor::SizeNS => cursor_mask!("SIZENS"),
        Cursor::SizeWE => cursor_mask!("SIZEWE"),
        Cursor::SizeNWSE => cursor_mask!("SIZENWSE"),
        Cursor::SizeNESW => cursor_mask!("SIZENESW"),
        Cursor::Fill => cursor_mask!("FLOOD"),
        Cursor::Pick => cursor_mask!("PICK"),
        Cursor::Hand => cursor_mask!("BRHAND"),
        Cursor::Hidden => return None,
    })
}

/// A clipped cursor rectangle suitable for a second small texture upload.
pub(crate) struct Patch {
    pub rect: Rect,
    pub pixels: [Color; 32 * 32],
}

pub(crate) fn overlay(c: &Canvas, x: i32, y: i32, cursor: Cursor) -> Option<Patch> {
    let data = mask(cursor)?;
    let left = x.saturating_sub(i32::from(data[0]));
    let top = y.saturating_sub(i32::from(data[1]));
    let rect = Rect::new(left, top, 32, 32).intersect(Rect::new(0, 0, c.w, c.h));
    if rect.is_empty() {
        return None;
    }
    let mut pixels = [0; 32 * 32];
    for row in 0..rect.h {
        let line = 2 + (rect.y + row - top) as usize * 8;
        let and = u32::from_be_bytes(data[line..line + 4].try_into().unwrap());
        let xor = u32::from_be_bytes(data[line + 4..line + 8].try_into().unwrap());
        let source = (rect.y + row) as usize * c.w as usize + rect.x as usize;
        for col in 0..rect.w {
            let bit = 1u32 << (31 - (rect.x + col - left));
            let old = c.pixels[source + col as usize];
            let keep = if and & bit != 0 { old } else { 0 };
            pixels[(row * rect.w + col) as usize] =
                if xor & bit != 0 { keep ^ WHITE } else { keep };
        }
    }
    Some(Patch { rect, pixels })
}

/// Place the original hotspot at (x, y), clipping at all four image edges.
pub fn draw_cursor(c: &mut Canvas, x: i32, y: i32, cursor: Cursor) {
    if let Some(Patch { rect: r, pixels }) = overlay(c, x, y, cursor) {
        c.blit(r.x, r.y, r.w, r.h, &pixels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdi::BLACK;

    #[test]
    fn hidden_cursor_preserves_a_paintbrush_preview() {
        let mut c = Canvas::new(32, 32);
        c.clear(0x0a2842);
        draw_cursor(&mut c, 5, 5, Cursor::Hidden);
        assert!(c.pixels.iter().all(|p| *p == 0x0a2842));
    }

    #[test]
    fn vga_arrow_has_white_fill_black_outline_and_clear_surroundings() {
        let mut c = Canvas::new(64, 50);
        c.clear(0x92bbff);
        draw_cursor(&mut c, 10, 2, Cursor::Arrow);
        assert_eq!(c.pixels[2 * 64 + 10], BLACK);
        assert_eq!(c.pixels[3 * 64 + 11], WHITE);
        assert_eq!(c.pixels[3 * 64 + 12], BLACK);
        assert_eq!(c.pixels[3 * 64 + 13], 0x92bbff);
        assert_eq!(c.pixels[21 * 64 + 18], BLACK);
        assert_eq!(c.pixels[22 * 64 + 18], 0x92bbff);
    }

    #[test]
    fn xor_ibeam_reverses_before_restoring_identical_pixels() {
        let mut c = Canvas::new(32, 32);
        c.clear(0x579bdd);
        let before = c.pixels.clone();
        draw_cursor(&mut c, 15, 16, Cursor::Text);
        assert!(c.pixels.contains(&(0x579bdd ^ WHITE)));
        draw_cursor(&mut c, 15, 16, Cursor::Text);
        assert_eq!(c.pixels, before);
    }

    #[test]
    fn all_hotspots_clip_safely_and_gpu_patch_matches_snapshot() {
        for cursor in [
            Cursor::Arrow,
            Cursor::Text,
            Cursor::Cross,
            Cursor::Wait,
            Cursor::Move,
            Cursor::SizeNS,
            Cursor::SizeWE,
            Cursor::SizeNWSE,
            Cursor::SizeNESW,
            Cursor::Fill,
            Cursor::Pick,
            Cursor::Hand,
        ] {
            for (x, y) in [(0, 0), (15, 15), (32, 0), (0, 32), (32, 32)] {
                let mut c = Canvas::new(33, 33);
                c.clear(0x804020);
                let patch = overlay(&c, x, y, cursor).unwrap();
                assert!(c.pixels.iter().all(|p| *p == 0x804020));
                draw_cursor(&mut c, x, y, cursor);
                let r = patch.rect;
                for row in 0..r.h {
                    let src = (row * r.w) as usize;
                    let dst = ((r.y + row) * c.w + r.x) as usize;
                    assert_eq!(
                        &patch.pixels[src..src + r.w as usize],
                        &c.pixels[dst..dst + r.w as usize]
                    );
                }
            }
        }
    }
}
