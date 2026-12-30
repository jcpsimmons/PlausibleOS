//! Keep presentation and hit testing on exactly the same physical pixel grid.
use dpi::{PhysicalPosition, PhysicalSize};

pub(crate) const VGA: PhysicalSize<u32> = PhysicalSize::new(640, 480);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub(crate) enum Mode {
    #[default]
    Vga,
    Resizable,
}

/// Screen rectangle in physical pixels. Black bars always cover whole pixels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Area {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Layout {
    pub desktop: PhysicalSize<u32>,
    pub area: Area,
    pub scale: u32,
}

pub(crate) fn vga_fit(size: PhysicalSize<u32>) -> u32 {
    (size.width / VGA.width)
        .min(size.height / VGA.height)
        .max(1)
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn vga_window(scale: u32) -> PhysicalSize<u32> {
    PhysicalSize::new(VGA.width * scale, VGA.height * scale)
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn default_window(monitor: PhysicalSize<u32>, dpi: f64) -> PhysicalSize<u32> {
    let room = PhysicalSize::new(
        monitor.width.saturating_sub((48.0 * dpi) as u32),
        monitor.height.saturating_sub((100.0 * dpi) as u32),
    );
    vga_window(vga_fit(room).min(6))
}

impl Layout {
    pub fn new(size: PhysicalSize<u32>, mode: Mode, density: f64, zoom: Option<u32>) -> Self {
        let width = size.width.max(1);
        let height = size.height.max(1);
        let max_scale = vga_fit(size);
        let (desktop, scale) = match mode {
            Mode::Vga => (VGA, zoom.unwrap_or(max_scale).clamp(1, max_scale)),
            Mode::Resizable => {
                // Avoid allocating enormous canvases on 6K displays at 1x.
                let min_scale = width
                    .div_ceil(4096)
                    .max(height.div_ceil(3072))
                    .min(max_scale);
                let scale = zoom
                    .unwrap_or(density.round() as u32)
                    .clamp(min_scale, max_scale);
                let desktop = PhysicalSize::new(
                    (width / scale).clamp(VGA.width, 4096),
                    (height / scale).clamp(VGA.height, 3072),
                );
                (desktop, scale)
            }
        };
        let mut w = desktop.width * scale;
        let mut h = desktop.height * scale;
        if w > width || h > height {
            // macOS can transiently size below the physical minimum during
            // full-screen transitions. Keep every control reachable then too.
            let ratio = (width as f64 / w as f64).min(height as f64 / h as f64);
            w = ((w as f64 * ratio) as u32).max(1);
            h = ((h as f64 * ratio) as u32).max(1);
        }
        let area = Area {
            x: (width - w) / 2,
            y: (height - h) / 2,
            w,
            h,
        };
        Self {
            desktop,
            area,
            scale,
        }
    }

    pub fn point(&self, point: PhysicalPosition<f64>) -> (i32, i32) {
        let area = self.area;
        // Keep negative positions for drags beyond the client, especially
        // releases just outside the screen. Truncation would read these as 0.
        let x = (point.x - area.x as f64) * self.desktop.width as f64 / area.w as f64;
        let y = (point.y - area.y as f64) * self.desktop.height as f64 / area.h as f64;
        (x.floor() as i32, y.floor() as i32)
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.desktop.width as i32 && y < self.desktop.height as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vga_retina_grid_is_exact_with_odd_bars() {
        let layout = Layout::new(PhysicalSize::new(1711, 1019), Mode::Vga, 2.0, None);
        assert_eq!(layout.desktop, VGA);
        assert_eq!(
            layout.area,
            Area {
                x: 215,
                y: 29,
                w: 1280,
                h: 960
            }
        );
        for (x, y, expected) in [
            (214.99, 28.99, (-1, -1)),
            (215., 29., (0, 0)),
            (216.99, 30.99, (0, 0)),
            (217., 31., (1, 1)),
            (1494.9, 988.9, (639, 479)),
            (1495., 989., (640, 480)),
        ] {
            assert_eq!(layout.point(PhysicalPosition::new(x, y)), expected);
        }
    }

    #[test]
    fn an_ultrawide_or_very_tall_resize_cannot_allocate_an_unbounded_surface() {
        for size in [PhysicalSize::new(32768, 640), PhysicalSize::new(640, 32768)] {
            let l = Layout::new(size, Mode::Resizable, 1.0, None);
            assert!(l.desktop.width <= 4096 && l.desktop.height <= 3072);
            assert!(l.area.w <= size.width && l.area.h <= size.height);
        }
    }

    #[test]
    fn resizing_is_opt_in() {
        let size = PhysicalSize::new(1963, 1505);
        let locked = Layout::new(size, Mode::Vga, 2.0, None);
        let unlocked = Layout::new(size, Mode::Resizable, 2.0, None);
        assert_eq!(locked.desktop, VGA);
        assert_eq!(locked.scale, 3);
        assert_eq!(unlocked.desktop, PhysicalSize::new(981, 752));
        assert_eq!(unlocked.scale, 2);
        assert_eq!(
            unlocked.area,
            Area {
                x: 0,
                y: 0,
                w: 1962,
                h: 1504
            }
        );
    }

    #[test]
    fn unusual_window_sizes_still_map_correctly() {
        for mode in [Mode::Vga, Mode::Resizable] {
            for (w, h) in [
                (0, 0),
                (120, 75),
                (320, 800),
                (640, 480),
                (800, 600),
                (3840, 2160),
                (6120, 3556),
            ] {
                let size = PhysicalSize::new(w, h);
                for zoom in [None, Some(1), Some(4), Some(10)] {
                    let layout = Layout::new(size, mode, 2.0, zoom);
                    let area = layout.area;
                    assert!(area.w > 0 && area.h > 0);
                    assert!(area.x + area.w <= w.max(1) && area.y + area.h <= h.max(1));
                    let last = PhysicalPosition::new(
                        (area.x + area.w) as f64 - 0.00001,
                        (area.y + area.h) as f64 - 0.00001,
                    );
                    let hit = layout.point(last);
                    assert_eq!(
                        hit,
                        (
                            layout.desktop.width as i32 - 1,
                            layout.desktop.height as i32 - 1
                        )
                    );
                    assert!(layout.contains(hit.0, hit.1));
                }
            }
        }
    }
}
