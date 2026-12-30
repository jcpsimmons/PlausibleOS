//! Software presentation for hosts without the Metal path. One desktop
//! pixel becomes one square block, with the same pointer patch, integer
//! scale and black bars that the shader produces.
//!
//! A browser scales a finished frame on its own canvas and calls only `rgba`.
#![cfg_attr(target_os = "macos", allow(dead_code))]
#[cfg(not(target_family = "wasm"))]
use crate::layout::Layout;
use crate::{
    api::Cursor,
    gdi::{Canvas, Color},
    pointer,
};

type Pointer = Option<(i32, i32, Cursor)>;

fn composed(canvas: &Canvas, pointer: Pointer, out: &mut Vec<Color>) {
    out.clear();
    out.extend_from_slice(&canvas.pixels);
    if let Some((x, y, kind)) = pointer
        && let Some(patch) = pointer::overlay(canvas, x, y, kind)
    {
        let r = patch.rect;
        for row in 0..r.h {
            let from = (row * r.w) as usize;
            let to = ((r.y + row) * canvas.w + r.x) as usize;
            out[to..to + r.w as usize].copy_from_slice(&patch.pixels[from..from + r.w as usize]);
        }
    }
}

/// Fill a whole window of 0x00RRGGBB pixels. `scratch` is reused each frame.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn nearest(
    canvas: &Canvas,
    layout: &Layout,
    pointer: Pointer,
    scratch: &mut Vec<Color>,
    target: &mut [u32],
    (width, height): (u32, u32),
) {
    composed(canvas, pointer, scratch);
    let area = layout.area;
    let (w, h) = (canvas.w as u32, canvas.h as u32);
    if width == 0 || target.len() != (width * height) as usize || area.x + area.w > width {
        target.fill(0);
        return;
    }
    let mut last = None;
    for y in 0..height {
        let start = (y * width) as usize;
        let row = y.wrapping_sub(area.y);
        if row >= area.h {
            target[start..start + width as usize].fill(0);
            continue;
        }
        // Sample pixel centers, as the shader does, so a shrunken window
        // picks the same source rows and columns.
        let source = ((2 * row + 1) * h / (2 * area.h)) as usize;
        if last == Some(source) {
            target.copy_within(start - width as usize..start, start);
            continue;
        }
        last = Some(source);
        let line = &scratch[source * w as usize..(source + 1) * w as usize];
        let out = &mut target[start..start + width as usize];
        out.fill(0);
        let image = &mut out[area.x as usize..(area.x + area.w) as usize];
        if area.w == w * layout.scale {
            for (block, &color) in image.chunks_exact_mut(layout.scale as usize).zip(line) {
                block.fill(color & 0x00ff_ffff);
            }
        } else {
            for (x, pixel) in image.iter_mut().enumerate() {
                let column = (2 * x as u32 + 1) * w / (2 * area.w);
                *pixel = line[column as usize] & 0x00ff_ffff;
            }
        }
    }
}

/// One frame at desktop size, as opaque RGBA bytes for a browser ImageData.
#[cfg(any(test, target_family = "wasm"))]
pub(crate) fn rgba(canvas: &Canvas, pointer: Pointer, out: &mut Vec<u32>) {
    composed(canvas, pointer, out);
    for color in out {
        *color = (color.swap_bytes() >> 8) | 0xff00_0000;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Mode;
    use dpi::PhysicalSize;

    fn pattern() -> Canvas {
        let mut c = Canvas::new(640, 480);
        for (i, px) in c.pixels.iter_mut().enumerate() {
            *px = 0x0080_0000 | i as u32;
        }
        c
    }

    /// The same frame and expectations as `--metal-test`.
    #[test]
    fn software_frame_matches_the_metal_probe() {
        let mut source = pattern();
        let (w, h) = (1711, 1019);
        let layout = Layout::new(PhysicalSize::new(w, h), Mode::Vga, 2.0, None);
        let mut out = vec![1; (w * h) as usize];
        let pointer = Some((320, 240, Cursor::Arrow));
        nearest(&source, &layout, pointer, &mut vec![], &mut out, (w, h));
        pointer::draw_cursor(&mut source, 320, 240, Cursor::Arrow);
        for (i, &pixel) in out.iter().enumerate() {
            let (x, y) = (i % 1711, i / 1711);
            let expected = if (215..1495).contains(&x) && (29..989).contains(&y) {
                source.pixels[(y - 29) / 2 * 640 + (x - 215) / 2]
            } else {
                0
            };
            assert_eq!(pixel, expected, "({x},{y})");
        }
    }

    #[test]
    fn every_presented_pixel_is_the_one_a_click_there_would_hit() {
        let source = pattern();
        for (w, h) in [(640, 480), (320, 800), (501, 377), (1300, 999), (1, 1)] {
            let layout = Layout::new(PhysicalSize::new(w, h), Mode::Vga, 1.0, None);
            let mut out = vec![1; (w * h) as usize];
            nearest(&source, &layout, None, &mut vec![], &mut out, (w, h));
            for (i, &pixel) in out.iter().enumerate() {
                let center = dpi::PhysicalPosition::new(
                    (i as u32 % w) as f64 + 0.5,
                    (i as u32 / w) as f64 + 0.5,
                );
                let (x, y) = layout.point(center);
                let expected = if layout.contains(x, y) {
                    source.pixels[(y * 640 + x) as usize]
                } else {
                    0
                };
                assert_eq!(pixel, expected, "{w}x{h} at {center:?}");
            }
        }
    }

    #[test]
    fn a_browser_frame_is_opaque_and_keeps_channel_order() {
        let mut c = Canvas::new(2, 1);
        c.pixels.copy_from_slice(&[0x0012_3456, 0x00ff_8001]);
        let mut out = vec![];
        rgba(&c, None, &mut out);
        let bytes: Vec<_> = out.iter().flat_map(|p| p.to_le_bytes()).collect();
        assert_eq!(bytes, [0x12, 0x34, 0x56, 0xff, 0xff, 0x80, 0x01, 0xff]);
    }
}
