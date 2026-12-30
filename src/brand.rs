//! Plausible Deniability Labs desktop. All placement is in VGA pixels.
use crate::{assets::Asset, gdi::*};
use std::sync::LazyLock;

const INK: Color = 0x080f15;
const LIGHT: Color = 0xd9f4ee;
const MINT: Color = 0x82e6c2;
const TRAIL: [Color; 4] = [0xf57760, 0x6ddca8, 0x649fff, 0xffcb56];
const TAG: &str = "Security thru obscurity";

fn head(w: u32) -> Canvas {
    let gray = image::load_from_memory(include_bytes!("../assets/brand/Janus.png"))
        .unwrap()
        .resize_exact(w, w * 560 / 418, image::imageops::FilterType::Lanczos3)
        .into_luma8();
    let mut c = Canvas::new(w as i32, gray.height() as i32);
    for (dst, src) in c.pixels.iter_mut().zip(gray.pixels()) {
        *dst = match src[0] {
            0..=12 => TRANSPARENT,
            13..=60 => 0x245052,
            61..=115 => 0x478e82,
            116..=174 => 0x71c5ac,
            175..=211 => 0xa2edd5,
            _ => LIGHT,
        };
    }
    c
}
static LARGE: LazyLock<Canvas> = LazyLock::new(|| head(218));
static SMALL: LazyLock<Canvas> = LazyLock::new(|| head(46));
static TITLE: Asset<Canvas> = Asset::new(|_| {
    let mut c = Canvas::new(Font::System.width("PlausibleOS"), 16);
    c.clear(TRANSPARENT);
    c.text(0, 0, "PlausibleOS", Font::System, LIGHT);
    c
});

fn mark(c: &mut Canvas, cx: i32, cy: i32, logo: &Canvas, step: i32) {
    // The four broken ribbons converge on the engraved bust, as on the box.
    for n in 0..32 {
        let x = cx - logo.w / 4 - step * n;
        if x < 0 {
            break;
        }
        for (band, &ink) in TRAIL.iter().enumerate() {
            if n > 5 && ((n * 23 + band as i32 * 37) % 31) < n - 4 {
                continue;
            }
            let y = cy + (band as i32 - 1) * step + step * 2 - n * n * step / 62;
            let size = if n > 15 { step / 2 } else { step - 1 };
            c.fill(Rect::new(x, y, size, size), ink);
        }
    }
    c.blit(
        cx - logo.w / 2,
        cy - logo.h / 2,
        logo.w,
        logo.h,
        &logo.pixels,
    );
}
fn field(c: &mut Canvas, r: Rect) {
    c.fill(r, INK);
    for y in (r.y + 8..r.bottom()).step_by(16) {
        for x in (r.x + 8..r.right()).step_by(16) {
            c.pixel(x, y, 0x203139);
        }
    }
}
fn lockup(c: &mut Canvas, cx: i32, cy: i32) {
    mark(c, cx - 103, cy, &SMALL, 3);
    c.text(cx - 66, cy - 17, "PlausibleOS", Font::System, LIGHT);
    c.text(cx - 66, cy + 2, TAG, Font::Normal, MINT);
}
pub fn desktop(c: &mut Canvas, compact: bool) {
    let (w, h) = (c.w, c.h);
    field(c, Rect::new(0, 0, w, h));
    let cx = w / 2;
    if compact {
        lockup(c, cx + 32, h - 46);
        return;
    }
    let cy = h / 2 - 44;
    mark(c, cx, cy, &LARGE, 7);
    let y = cy + 151;
    for (i, &color) in TITLE.pixels.iter().enumerate() {
        if color != TRANSPARENT {
            let i = i as i32;
            c.fill(
                Rect::new(
                    cx - TITLE.w + 2 * (i % TITLE.w),
                    y + 2 * (i / TITLE.w),
                    2,
                    2,
                ),
                color,
            );
        }
    }
    c.center(Rect::new(0, y + 37, w, 18), TAG, Font::System, MINT);
}
pub fn workspace(c: &mut Canvas, r: Rect, free: i32) {
    field(c, r);
    if r.w >= 310 && free >= 62 {
        lockup(c, r.x + r.w / 2 + 32, r.bottom() - free / 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Kind, control, desktop::Desktop};

    #[test]
    fn dark_chrome_keeps_paint_paper_and_outputs_only_rgb() {
        control::use_brand();
        let mut d = Desktop::new(640, 480);
        let canvas = d.render();
        assert_eq!(canvas.pixels[0], INK);
        assert!(canvas.pixels.contains(&MINT));
        for color in TRAIL {
            assert!(canvas.pixels.contains(&color));
        }
        assert!(canvas.pixels.iter().all(|p| *p <= 0xffffff));
        d.launch(Kind::Paint);
        let r = d.active_client().unwrap();
        let canvas = d.render();
        assert_eq!(
            canvas.pixels[((r.y + 25) * canvas.w + r.x + 75) as usize],
            WHITE
        );
        assert!(canvas.pixels.iter().all(|p| *p <= 0xffffff));
    }
}
