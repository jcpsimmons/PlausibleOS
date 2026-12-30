//! Paintbrush window procedures ported from WIN31/APPS/PBRUSH. Resources are
//! the original VGA pToolbox/pArrow DIBs named in MESSAGES/USA/PBRUSH.RC.
use super::*;
use crate::assets::Asset;
use layout::{Layout, SIZE_Y, SIZES};
use std::sync::LazyLock;

static TOOLS_BITMAP: Asset<Canvas> = Asset::new(|p| dib(p.bytes("paint/ctools.bmp")));
static ARROW: Asset<Canvas> = Asset::new(|p| dib(p.bytes("paint/arrow.bmp")));

fn dib(bytes: &[u8]) -> Canvas {
    let bmp = image::load_from_memory_with_format(bytes, image::ImageFormat::Bmp)
        .expect("invalid embedded Paintbrush bitmap")
        .into_rgb8();
    let mut c = Canvas::new(bmp.width() as i32, bmp.height() as i32);
    for (dst, p) in c.pixels.iter_mut().zip(bmp.pixels()) {
        *dst = (p[0] as Color) << 16 | (p[1] as Color) << 8 | p[2] as Color;
    }
    c
}

// InvertButton inverts the four-bit display index, before VGA color mapping.
fn invert_index(v: Color) -> Color {
    match v {
        0x800000 => 0x00ffff,
        0x00ffff => 0x800000,
        0x008000 => 0xff00ff,
        0xff00ff => 0x008000,
        0x808000 => 0x0000ff,
        0x0000ff => 0x808000,
        0x000080 => 0xffff00,
        0xffff00 => 0x000080,
        0x800080 => 0x00ff00,
        0x00ff00 => 0x800080,
        0x008080 => 0xff0000,
        0xff0000 => 0x008080,
        0x808080 => 0xc0c0c0,
        0xc0c0c0 => 0x808080,
        _ => v ^ WHITE,
    }
}

fn stretch_index(i: i32, src: i32, dst: i32, vertical: bool) -> i32 {
    // COLORONCOLOR reduction discards rows and columns using the
    // source-to-destination error accumulator, not point averaging.
    // CORE/GDI/STRETCHB.ASM y_elim_next_scan skips on JG, while
    // STRETCHS.ASM SMajorAscendDDA keeps a slice on JGE. Keep the
    // one-unit difference on exact ties when shrinking.
    let residual = if dst < src {
        src - dst / 2 - i32::from(vertical)
    } else {
        (src / 2 - i32::from(!vertical)).max(0)
    };
    ((i * src + residual) / dst).min(src - 1)
}

/// CORE/GDI/STRETCHB.ASM check_difference_of_1_in_y. If both
/// dimensions differ by at most one, SimpleBitBlt copies the overlap,
/// then repeats the rightmost/bottommost edges if needed. Only larger
/// differences reach the X/Y DDA, even if one dimension is off by one.
pub(super) fn stretch_point(src: &Canvas, dest: Rect, x: i32, y: i32) -> Pt {
    if src.w.abs_diff(dest.w) <= 1 && src.h.abs_diff(dest.h) <= 1 {
        (x.min(src.w - 1), y.min(src.h - 1))
    } else {
        (
            stretch_index(x, src.w, dest.w, false),
            stretch_index(y, src.h, dest.h, true),
        )
    }
}

/// TOOLWP.C xToolPaint + InvertButton
fn tools(c: &mut Canvas, r: Rect, tool: Tool) {
    if r.is_empty() {
        return;
    }
    let n = tool as i32;
    let half = r.w / 2;
    let left = 1 + (n & 1) * half;
    let top = 1 + (n / 2) * r.h / 9;
    let bottom = ((n / 2 + 1) * r.h / 9).min(r.h - 1);
    let bitmap = &*TOOLS_BITMAP;
    for y in 0..r.h {
        for x in 0..r.w {
            let mut color = raster::color_at(bitmap, stretch_point(bitmap, r, x, y));
            if y >= top && y < bottom && x >= left && x < left + half - 1 {
                color = invert_index(color);
            }
            c.pixel(r.x + x, r.y + y, vga(color));
        }
    }
    for i in 1..9 {
        let y = r.y + i * r.h / 9;
        c.line(r.x, y, r.right() - 1, y, BLACK);
    }
    c.line(r.x + half, r.y, r.x + half, r.bottom() - 1, BLACK);
    c.frame(r, BLACK);
}

/// SIZEWP.C InitDC + PaintSize. The logical mapping is always 58x86.
fn sizes(c: &mut Canvas, r: Rect, size: usize) {
    if r.is_empty() {
        return;
    }
    c.fill(r, WHITE);
    c.frame(r, BLACK);
    let sx = |v: i32| r.x + 1 + (v * (r.w - 1) + 29) / 58;
    let sy = |v: i32| r.y + 1 + (v * (r.h - 1) + 43) / 86;
    for (y, h) in SIZE_Y.into_iter().zip(SIZES) {
        c.fill(
            Rect::new(sx(19), sy(y), sx(51) - sx(19), (sy(y + h) - sy(y)).max(1)),
            BLACK,
        );
    }
    let b = &*ARROW;
    let top = SIZE_Y[size] + (SIZES[size] - b.h) / 2;
    let mark = Rect::new(sx(4), sy(top), sx(4 + b.w) - sx(4), sy(top + b.h) - sy(top));
    for y in 0..mark.h {
        for x in 0..mark.w {
            let point = stretch_point(b, mark, x, y);
            c.pixel(mark.x + x, mark.y + y, vga(raster::color_at(b, point)));
        }
    }
}

/// Color brushes use the driver's eight-pel dither patterns. Reuse the
/// stock patterns for drawing the page, including the enlarged thumbnail.
static BRUSHES: LazyLock<[[Color; 64]; 28]> = LazyLock::new(|| COLORS.map(color_dither));
fn brush_index(x: i32, y: i32) -> usize {
    ((y & 7) * 8 + (x & 7)) as usize
}

fn chip(c: &mut Canvas, r: Rect, value: Color, border: Color, mono: bool, origin: Pt) {
    let pattern = color_dither(value);
    c.frame(r, border);
    for y in r.y + 1..r.bottom() - 1 {
        for x in r.x + 1..r.right() - 1 {
            c.pixel(
                x,
                y,
                if mono {
                    mono_pixel(value, x - r.x, y - r.y)
                } else {
                    pattern[brush_index(x - origin.0, y - origin.1)]
                },
            );
        }
    }
}

/// COLORWP.C ColorWP paints a background rectangle and nested foreground
/// rectangle, then fourteen columns of swatches, ordered top/bottom in pairs.
fn palette(c: &mut Canvas, r: Rect, p: &Paint) {
    if r.is_empty() {
        return;
    }
    c.fill(r, BLACK);
    c.push_clip(r.inset(1));
    let w = r.w / 16;
    let h = r.h / 2;
    let x = r.x + 1;
    let y = r.y + 1;
    // The palette paints color brushes relative to its inner origin.
    let origin = (x, y);
    chip(
        c,
        Rect::new(x, y, 2 * w, 2 * h),
        p.bg,
        WHITE,
        p.doc.mono,
        origin,
    );
    chip(
        c,
        Rect::new(x + w / 2, y + h / 2, w, h),
        p.fg,
        WHITE,
        p.doc.mono,
        origin,
    );
    for (idx, col) in p.palette.iter().enumerate() {
        let sx = x + (2 + idx as i32 / 2) * w;
        let sy = y + (idx as i32 & 1) * (h - 1);
        chip(c, Rect::new(sx, sy, w, h), *col, BLACK, p.doc.mono, origin);
    }
    c.pop_clip();
}

impl Paint {
    pub(super) fn paint_window(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        let l = layout::calc_wnds(self, r.w, r.h).shifted(r.x, r.y);
        c.fill(r, WHITE);
        tools(c, l.tools, self.tool);
        sizes(c, l.sizes, self.size);
        palette(c, l.colors, self);
        c.preserve_rgb(l.colors);
        c.fill(l.display, if self.mode.overview() { DARK } else { GRAY });
        c.frame(l.display, BLACK);
        for bar in l.bars.into_iter().flatten() {
            let pressed = self
                .scroll_drag
                .filter(|d| d.0 == bar.vertical)
                .map(|d| d.1);
            bar.draw(c, pressed);
        }
        c.push_clip(l.paper);
        if self.mode.overview() {
            self.draw_overview(c, &l);
        } else {
            self.paint_page(c, &l);
            if self.mode.grid() {
                self.draw_grid(c, &l);
            }
        }
        if self.pick != Pick::Normal {
            self.draw_pick_target(c, &l);
        } else if let Some(sel) = &self.selection {
            let (x, y) = l.to_screen((sel.area.x, sel.area.y));
            let (u, v) = l.to_screen((sel.area.right(), sel.area.bottom()));
            let area = Rect::new(x, y, u - x, v - y);
            c.frame(area, WHITE);
            c.dotted(area, BLACK);
        }
        if let Gesture::Lasso(points) = &self.gesture {
            for pair in points.windows(2) {
                let (x, y) = l.to_screen(pair[0]);
                let (u, v) = l.to_screen(pair[1]);
                c.line(x, y, u, v, BLACK);
            }
        }
        if active
            && self.mode.overview()
            && let Some(pt) = self.hover
        {
            // XORCSR.C CROSScsr uses two complete 32-pixel XOR lines.
            let (x, y) = l.to_screen(pt);
            c.invert(Rect::new(x - 16, y, 32, 1));
            c.invert(Rect::new(x, y - 16, 1, 32));
        }
        if active && self.mode == Zoom::Aim {
            self.zoom_outline(c, &l);
        }
        if active && self.mode == Zoom::Normal {
            if let Gesture::Text { origin, text, .. } = &self.gesture {
                if now % 1000 < 500 {
                    let (x, y) = l.to_screen(self.style.caret(*origin, text));
                    let h = self.style.height() * l.zoom;
                    c.line(x, y, x, y + h - 1, BLACK);
                }
            } else if let Some(point) = self.hover {
                self.xor_cursor(c, l.to_screen(point), l.zoom);
            }
        }
        c.preserve_rgb(l.paper);
        c.pop_clip();
    }

    /// MOUSEDLG.C MouseDlg positions the coordinate window just left
    /// of the two caption buttons, with the decimal values right aligned.
    pub(super) fn position_box(&self, c: &mut Canvas, r: Rect) {
        let b = Rect::new(r.right() - 116, r.y - 39, 72, 37);
        c.fill(b, WHITE);
        c.frame(b, BLACK);
        c.line(b.x, b.y + 19, b.right() - 1, b.y + 19, BLACK);
        let title_icon = Rect::new(b.x + 1, b.y + 1, 18, 18);
        c.fill(title_icon, GRAY);
        c.fill(Rect::new(b.x + 4, b.y + 9, 13, 3), DARK);
        c.fill(Rect::new(b.x + 3, b.y + 8, 13, 3), BLACK);
        c.fill(Rect::new(b.x + 4, b.y + 9, 11, 1), WHITE);
        c.line(b.x + 19, b.y, b.x + 19, b.y + 19, BLACK);
        let (x, y) = self.hover.unwrap_or(self.scroll);
        c.push_clip(b.inset(1));
        for (s, right) in [
            (x.to_string(), 32),
            (",".to_owned(), 39),
            (y.to_string(), 67),
        ] {
            c.text(
                b.x + 1 + right - Font::NormalBold.width(&s),
                b.y + 22,
                &s,
                Font::NormalBold,
                BLACK,
            );
        }
        c.pop_clip();
    }

    fn paint_page(&self, c: &mut Canvas, l: &Layout) {
        let page = &self.doc.page;
        for row in 0..l.paper.h {
            let y = (row + l.offset.1) / l.zoom;
            if y >= page.h {
                break;
            }
            let pixels = &page.pixels[(page.w * y) as usize..];
            for col in 0..l.paper.w {
                let x = (col + l.offset.0) / l.zoom;
                if x >= page.w {
                    break;
                }
                let pixel = pixels[x as usize];
                let color = self.doc.display_pixel(pixel, x, y);
                c.pixel(l.paper.x + col, l.paper.y + row, color);
            }
        }
    }
}

/// XORCSR.C XorCsr uses R2_XORPEN, with a minimum visible tip of two pels.
/// Render feedback on the clipped display only, leaving saved pixels intact.
impl Paint {
    fn xor_cursor(&self, c: &mut Canvas, (x, y): Pt, zoom: i32) {
        let size = SIZES[self.size];
        if matches!(self.tool, Tool::Eraser | Tool::ColorEraser) {
            let w = (size + 1) * 4 * zoom;
            let left = x - w / 2;
            let top = y - w / 2;
            c.invert(Rect::new(left, top, w, 1));
            c.invert(Rect::new(left, top + w - 1, w, 1));
            c.invert(Rect::new(left, top + 1, 1, w - 2));
            c.invert(Rect::new(left + w - 1, top + 1, 1, w - 2));
            if self.tool == Tool::ColorEraser && !self.doc.mono {
                c.invert(Rect::new(x - 8, y, 16, 1));
                c.invert(Rect::new(x, y - 8, 1, 16));
            }
        } else if self.tool == Tool::Brush {
            let d = size.max(2) * zoom;
            match self.tip {
                Tip::Square => c.invert(Rect::new(x, y, d, d)),
                Tip::Round => {
                    let height = d + 2;
                    for row in 0..height {
                        let dy = 2 * row + 1 - height;
                        let inset = (0..d / 2)
                            .find(|i| {
                                let dx = 2 * i + 1 - d;
                                dx * dx * height * height + dy * dy * d * d
                                    <= d * d * height * height
                            })
                            .unwrap_or(d / 2);
                        c.invert(Rect::new(x + inset, y - 1 + row, d - 2 * inset, 1));
                    }
                }
                Tip::Horizontal => c.invert(Rect::new(x, y, d, 1)),
                Tip::Vertical => c.invert(Rect::new(x, y, 1, d)),
                Tip::Slash => {
                    for i in 0..d {
                        c.invert(Rect::new(x + i + 1, y + d - 1 - i, 1, 1));
                    }
                }
                Tip::Backslash => {
                    for i in 0..d {
                        c.invert(Rect::new(x + i, y + i, 1, 1));
                    }
                }
            }
        }
    }
}

impl Document {
    pub(super) fn display_pixel(&self, pixel: Color, x: i32, y: i32) -> Color {
        if self.mono {
            return mono_pixel(pixel, x, y);
        }
        // LOADIMG.C SetDIBits maps PCX indices to the nearest VGA color.
        // Keep all RGB values at full precision for subsequent saves.
        if self.indexed {
            return nearest_color(pixel);
        }
        if matches!(pixel, BLACK | WHITE) {
            return pixel;
        }
        if let Some(i) = COLORS.iter().position(|&c| c == pixel) {
            return BRUSHES[i][brush_index(x, y)];
        }
        pixel
    }
}
