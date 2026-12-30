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

/// The desktop size and zoom from the View menu, kept between sessions.
#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct View {
    pub mode: Mode,
    pub zoom: Option<u32>,
}

#[cfg(not(target_family = "wasm"))]
impl View {
    fn path() -> Option<std::path::PathBuf> {
        crate::platform::settings().map(|dir| dir.join("VIEW.INI"))
    }

    pub fn load() -> Self {
        let text = Self::path()
            .and_then(|p| crate::kernel::read_file(&p, 4096).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok());
        Self::parse(&text.unwrap_or_default())
    }

    pub fn save(self) {
        let Some(path) = Self::path() else { return };
        if let Some(dir) = path.parent() {
            let _ = crate::platform::fs::create_dir_all(dir);
        }
        if let Err(error) = crate::kernel::write_file(&path, self.encode().as_bytes()) {
            eprintln!("Could not save the view. {error}");
        }
    }

    fn encode(self) -> String {
        let desktop = match self.mode {
            Mode::Vga => "VGA",
            Mode::Resizable => "Resizable",
        };
        format!("Desktop={desktop}\nZoom={}\n", self.zoom.unwrap_or(0))
    }

    fn parse(text: &str) -> Self {
        let value = |key: &str| {
            text.lines()
                .filter_map(|line| line.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        };
        Self {
            mode: match value("Desktop") {
                Some("VGA") => Mode::Vga,
                _ => Mode::Resizable,
            },
            zoom: value("Zoom")
                .and_then(|v| v.parse().ok())
                .filter(|z| (1..=12).contains(z)),
        }
    }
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
                // Room for about 1024 x 768. A small Retina window keeps one
                // desktop pixel to a point.
                let roomy = (width / 1024).min(height / 768);
                let scale = zoom
                    .unwrap_or(roomy.max(density.round() as u32))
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
    fn a_large_screen_gets_a_larger_desktop_not_larger_pixels() {
        for (monitor, dpi, desktop, scale) in [
            // A 5K iMac or Studio Display, a MacBook Air, then a plain 1080p.
            ((5120, 2880), 2.0, (1066, 800), 3),
            ((2560, 1664), 2.0, (960, 720), 2),
            ((1920, 1080), 1.0, (1280, 960), 1),
        ] {
            let window = default_window(monitor.into(), dpi);
            let l = Layout::new(window, Mode::Resizable, dpi, None);
            assert_eq!((l.desktop, l.scale), (desktop.into(), scale));
        }
    }

    #[test]
    fn the_view_is_remembered_and_defaults_to_the_larger_desktop() {
        let fresh = View::parse("");
        assert_eq!((fresh.mode, fresh.zoom), (Mode::Resizable, None));
        for mode in [Mode::Vga, Mode::Resizable] {
            for zoom in [None, Some(4)] {
                let view = View { mode, zoom };
                assert_eq!(View::parse(&view.encode()), view);
            }
        }
        assert_eq!(View::parse("Desktop=VGA\nZoom=99\n").zoom, None);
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
