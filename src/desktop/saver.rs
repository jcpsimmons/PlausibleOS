//! Retro desktop screen savers: Starfield Simulation and Mystify Your Mind.
//! Drawn strictly inside the PlausibleOS desktop canvas with preserved RGB
//! colors so dark mode never inverts the black backdrop.
use crate::{
    control::Saver,
    gdi::{Canvas, Color, Rect},
};

pub(super) const DEFAULT_SEED: u64 = 0x51a4_f1e1_d003_1992;
const STARS: usize = 120;
const POLYS: usize = 2;
const VERTS: usize = 4;
const TRAIL: usize = 8;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0.max(1);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        let span = (hi - lo).max(1) as u64;
        lo + (self.next() % span) as i32
    }
}

#[derive(Clone, Copy)]
struct Star {
    x: f32,
    y: f32,
    z: f32,
}

#[derive(Clone, Copy)]
struct Vertex {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
}

#[derive(Clone)]
struct Poly {
    color: Color,
    verts: [Vertex; VERTS],
    history: Vec<[(i32, i32); VERTS]>,
}

pub(super) struct ScreenSaver {
    kind: Saver,
    w: i32,
    h: i32,
    rng: Rng,
    stars: Vec<Star>,
    polys: Vec<Poly>,
    accum_ms: u64,
}

impl ScreenSaver {
    pub fn new(kind: Saver, w: i32, h: i32, seed: u64) -> Self {
        let w = w.max(64);
        let h = h.max(64);
        let mut rng = Rng(seed);
        let stars = (0..STARS)
            .map(|_| Star {
                x: rng.range(-w / 2, w / 2) as f32,
                y: rng.range(-h / 2, h / 2) as f32,
                z: rng.range(10, 1000) as f32 / 1000.0,
            })
            .collect();
        let palette = [0x00ffff, 0xff55ff];
        let polys = (0..POLYS)
            .map(|i| {
                let verts = std::array::from_fn(|_| {
                    let sx = if rng.next() & 1 == 0 { 1.0 } else { -1.0 };
                    let sy = if rng.next() & 1 == 0 { 1.0 } else { -1.0 };
                    Vertex {
                        x: rng.range(8, w - 8) as f32,
                        y: rng.range(8, h - 8) as f32,
                        dx: sx * rng.range(2, 6) as f32,
                        dy: sy * rng.range(2, 6) as f32,
                    }
                });
                Poly {
                    color: palette[i % palette.len()],
                    verts,
                    history: Vec::with_capacity(TRAIL),
                }
            })
            .collect();
        let mut saver = Self {
            kind,
            w,
            h,
            rng,
            stars,
            polys,
            accum_ms: 0,
        };
        if kind == Saver::Mystify {
            saver.record_polys();
        }
        saver
    }

    pub fn resize(&mut self, w: i32, h: i32) {
        self.w = w.max(64);
        self.h = h.max(64);
        for poly in &mut self.polys {
            for v in &mut poly.verts {
                v.x = v.x.clamp(0.0, (self.w - 1) as f32);
                v.y = v.y.clamp(0.0, (self.h - 1) as f32);
            }
        }
    }

    pub fn step(&mut self, dt_ms: u64) {
        self.accum_ms += dt_ms.min(200);
        const FRAME_MS: u64 = 40;
        while self.accum_ms >= FRAME_MS {
            self.accum_ms -= FRAME_MS;
            match self.kind {
                Saver::None => {}
                Saver::Starfield => self.step_stars(),
                Saver::Mystify => self.step_polys(),
            }
        }
    }

    fn step_stars(&mut self) {
        for star in &mut self.stars {
            star.z -= 0.022;
            if star.z <= 0.04 {
                star.x = self.rng.range(-self.w / 2, self.w / 2) as f32;
                star.y = self.rng.range(-self.h / 2, self.h / 2) as f32;
                star.z = 1.0;
            }
        }
    }

    fn step_polys(&mut self) {
        let max_x = (self.w - 1) as f32;
        let max_y = (self.h - 1) as f32;
        for poly in &mut self.polys {
            for v in &mut poly.verts {
                v.x += v.dx;
                v.y += v.dy;
                if v.x <= 0.0 {
                    v.x = 0.0;
                    v.dx = v.dx.abs();
                } else if v.x >= max_x {
                    v.x = max_x;
                    v.dx = -v.dx.abs();
                }
                if v.y <= 0.0 {
                    v.y = 0.0;
                    v.dy = v.dy.abs();
                } else if v.y >= max_y {
                    v.y = max_y;
                    v.dy = -v.dy.abs();
                }
            }
        }
        self.record_polys();
    }

    fn record_polys(&mut self) {
        for poly in &mut self.polys {
            let snap = std::array::from_fn(|i| (poly.verts[i].x as i32, poly.verts[i].y as i32));
            if poly.history.len() >= TRAIL {
                poly.history.remove(0);
            }
            poly.history.push(snap);
        }
    }

    pub fn draw(&self, c: &mut Canvas) {
        let r = Rect::new(0, 0, c.w, c.h);
        c.fill(r, 0x000000);
        match self.kind {
            Saver::None => {}
            Saver::Starfield => {
                let cx = c.w / 2;
                let cy = c.h / 2;
                for star in &self.stars {
                    let sx = cx + (star.x / star.z) as i32;
                    let sy = cy + (star.y / star.z) as i32;
                    if !(0..c.w).contains(&sx) || !(0..c.h).contains(&sy) {
                        continue;
                    }
                    let color = if star.z < 0.35 {
                        0xffffff
                    } else if star.z < 0.68 {
                        0xc0c0c0
                    } else {
                        0x808080
                    };
                    c.pixel(sx, sy, color);
                    if star.z < 0.35 {
                        c.pixel(sx + 1, sy, color);
                        c.pixel(sx, sy + 1, color);
                        c.pixel(sx + 1, sy + 1, color);
                    }
                }
            }
            Saver::Mystify => {
                for poly in &self.polys {
                    let n = poly.history.len();
                    for (age, verts) in poly.history.iter().enumerate() {
                        let scale = 60 + 195 * (age + 1) / n.max(1);
                        let color = dim_rgb(poly.color, scale as u32);
                        for i in 0..VERTS {
                            let (x0, y0) = verts[i];
                            let (x1, y1) = verts[(i + 1) % VERTS];
                            c.line(x0, y0, x1, y1, color);
                        }
                    }
                }
            }
        }
        c.preserve_rgb(r);
    }
}

fn dim_rgb(color: Color, scale: u32) -> Color {
    let r = (((color >> 16) & 0xff) * scale / 255).min(0xff);
    let g = (((color >> 8) & 0xff) * scale / 255).min(0xff);
    let b = ((color & 0xff) * scale / 255).min(0xff);
    (r << 16) | (g << 8) | b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_draws_identical_frames() {
        for kind in [Saver::Starfield, Saver::Mystify] {
            let mut a = ScreenSaver::new(kind, 640, 480, DEFAULT_SEED);
            let mut b = ScreenSaver::new(kind, 640, 480, DEFAULT_SEED);
            a.step(200);
            b.step(200);
            let mut ca = Canvas::new(640, 480);
            let mut cb = Canvas::new(640, 480);
            a.draw(&mut ca);
            b.draw(&mut cb);
            assert_eq!(ca.pixels, cb.pixels);
            assert!(ca.pixels.iter().any(|&p| (p & 0xffffff) != 0));
        }
    }
}
