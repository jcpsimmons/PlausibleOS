//! Integer VGA-pixel drawing. Coordinates are top-left based. Rectangles exclude
//! their right and bottom edges, while a line includes both of its endpoints.
//! CORE/USER/WINRECT.ASM maps onto Rect instead of segment pointers.
//! The active clip is a rectangular device region in VGA coordinates.
//! Metal presents the resulting RGB buffer at the host's backing scale.

#[path = "gdi/arc.rs"]
mod arc;
#[path = "gdi/button.rs"]
mod button;
#[path = "gdi/dither.rs"]
mod dither;
#[path = "gdi/line.rs"]
mod line;
#[path = "gdi/polygon.rs"]
mod polygon;
#[path = "gdi/raster.rs"]
mod raster;
pub use button::ButtonStyle;
pub use dither::{color_dither, nearest_color};
pub use raster::{PALETTE, Rop3, vga};
#[cfg(any(test, not(target_os = "macos")))]
#[path = "gdi/extended.rs"]
mod extended;
#[path = "gdi/text.rs"]
mod text;
#[cfg(target_os = "macos")]
#[path = "gdi/unicode.rs"]
mod unicode;
pub(crate) use text::FACES;
pub use text::Font;

pub type Color = u32;
pub const BLACK: Color = 0x000000;
pub const WHITE: Color = 0xffffff;
pub const GRAY: Color = 0xc3c7cb;
pub const DARK: Color = 0x868a8e;
pub const NAVY: Color = 0x0000aa;
pub const TEAL: Color = 0x55aaaa;
pub const TRANSPARENT: Color = 0xff000000;

#[derive(Copy, Clone, Debug, Default, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.w)
    }

    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.h)
    }

    pub const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    pub const fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn inset(self, n: i32) -> Self {
        let d = n.saturating_mul(2);
        Self::new(
            self.x.saturating_add(n),
            self.y.saturating_add(n),
            self.w.saturating_sub(d).max(0),
            self.h.saturating_sub(d).max(0),
        )
    }

    /// CORE/USER/WINRECT.ASM IntersectRect writes all-zero edges on failure.
    pub fn intersect(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if x >= right || y >= bottom {
            return Self::default();
        }
        Self::new(x, y, right - x, bottom - y)
    }

    /// Win16 accepts negative extents in PatBlt and reversed coordinates
    /// in Rectangle. Normalize those cases only at the affected entry points.
    fn ordered(self) -> Self {
        Self::new(
            self.x.min(self.right()),
            self.y.min(self.bottom()),
            self.w.saturating_abs(),
            self.h.saturating_abs(),
        )
    }

    pub const fn offset(self, dx: i32, dy: i32) -> Self {
        Self::new(
            self.x.saturating_add(dx),
            self.y.saturating_add(dy),
            self.w,
            self.h,
        )
    }
}

#[derive(Clone, Debug)]
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub pixels: Vec<Color>,
    clip: Rect,
    clips: Vec<Rect>,
    pub(crate) theming: bool,
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Self {
        assert!(w >= 0 && h >= 0);
        Self {
            w,
            h,
            pixels: vec![BLACK; w as usize * h as usize],
            clip: Rect::new(0, 0, w, h),
            clips: Vec::new(),
            theming: false,
        }
    }

    /// Tag artwork on the composited screen, never the backing document.
    /// Later windows overwrite tags as they cover earlier content.
    pub(crate) fn preserve_rgb(&mut self, area: Rect) {
        if !self.theming {
            return;
        }
        let r = self.clip.intersect(area);
        for y in r.y..r.bottom() {
            let i = self.index(r.x, y);
            for p in &mut self.pixels[i..i + r.w as usize] {
                *p |= 0x01000000;
            }
        }
    }

    pub(crate) fn artwork(&mut self, x: i32, y: i32, w: i32, h: i32, pixels: &[Color]) {
        if w <= 0 || h <= 0 || pixels.len() < w as usize * h as usize {
            return;
        }
        self.blit(x, y, w, h, pixels);
        if self.theming {
            let r = self.clip.intersect(Rect::new(x, y, w, h));
            for j in r.y..r.bottom() {
                for i in r.x..r.right() {
                    if pixels[((j - y) * w + i - x) as usize] != TRANSPARENT {
                        let index = self.index(i, j);
                        self.pixels[index] |= 0x01000000;
                    }
                }
            }
        }
    }

    pub fn clear(&mut self, color: Color) {
        self.pixels.fill(color);
    }

    /// CORE/GDI/CLIPMAN.ASM IIntersectClipRect / RectStuff with
    /// RGN_AND, preserving the previous clip for RestoreDC.
    pub fn push_clip(&mut self, area: Rect) {
        self.clips.push(self.clip);
        self.clip = self.clip.intersect(area);
    }

    pub fn pop_clip(&mut self) {
        self.clip = self.clips.pop().expect("unbalanced GDI clip stack");
    }

    #[inline]
    fn index(&self, x: i32, y: i32) -> usize {
        y as usize * self.w as usize + x as usize
    }

    /// CORE/GDI/SETPIXEL.ASM ISetPixel / IGetPixel, MM_TEXT.
    pub fn get_pixel(&self, x: i32, y: i32) -> Option<Color> {
        self.clip
            .contains(x, y)
            .then(|| self.pixels[self.index(x, y)])
    }

    #[inline]
    pub fn pixel(&mut self, x: i32, y: i32, color: Color) {
        if self.clip.contains(x, y) {
            let i = self.index(x, y);
            self.pixels[i] = color;
        }
    }

    fn edges(&mut self, r: Rect, upper: Color, lower: Color) {
        if r.is_empty() {
            return;
        }
        let right = r.right() - 1;
        let bottom = r.bottom() - 1;
        self.line(r.x, r.y, right, r.y, upper);
        self.line(r.x, r.y, r.x, bottom, upper);
        self.line(right, r.y, right, bottom, lower);
        self.line(r.x, bottom, right, bottom, lower);
    }

    pub fn frame(&mut self, r: Rect, color: Color) {
        if !r.is_empty() {
            self.rectangle(r, Some(color), None);
        }
    }

    pub fn dotted(&mut self, r: Rect, color: Color) {
        let visible = self.clip.intersect(r);
        if visible.is_empty() {
            return;
        }
        for y in [r.y, r.bottom() - 1] {
            for x in visible.x..visible.right() {
                if (x ^ y ^ r.x ^ r.y) & 1 == 0 {
                    self.pixel(x, y, color);
                }
            }
        }
        for x in [r.x, r.right() - 1] {
            for y in visible.y..visible.bottom() {
                if (x ^ y ^ r.x ^ r.y) & 1 == 0 {
                    self.pixel(x, y, color);
                }
            }
        }
    }

    /// Stroke a two-pixel raised or recessed border, preserving the interior.
    pub fn bevel(&mut self, r: Rect, pressed: bool) {
        if pressed {
            self.edges(r, DARK, WHITE);
            self.edges(r.inset(1), BLACK, GRAY);
        } else {
            self.edges(r, WHITE, BLACK);
            self.edges(r.inset(1), GRAY, DARK);
        }
    }
}

#[cfg(test)]
#[path = "gdi/tests.rs"]
mod tests;
