//! USER's non-client area. Port of WMCAP3.C DrawCaption (normal, non-cached
//! path), WMNCHIT.C FindNCHit, INCTLPAN.C and INLOADW.C VGA metrics.
//! Window rectangles are absolute. The child system-menu glyph comes from
//! the right half of the same OEM resource as its parent.
use crate::assets::Asset;
use crate::control::system_color as sys;
use crate::gdi::*;

pub const BORDER: i32 = 4;
pub const CAPTION: i32 = 19;
pub const MENU: i32 = 19;
const BUTTON: i32 = 19;
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Client,
    System,
    Min,
    Max,
    Caption,
    Menu,
    Size(i32, i32),
    Nowhere,
}
#[derive(Copy, Clone, Debug)]
pub struct Frame {
    pub r: Rect,
    pub thick: bool,
    pub show_min: bool,
    pub show_max: bool,
    pub child: bool,
    pub maxed: bool,
    pub bare: bool,
    pub menu: bool,
}
impl Frame {
    pub fn standard(r: Rect) -> Self {
        Self {
            r,
            thick: true,
            show_min: true,
            show_max: true,
            child: false,
            maxed: false,
            bare: false,
            menu: true,
        }
    }
    pub fn border(self) -> i32 {
        if self.bare {
            0
        } else if self.thick {
            BORDER
        } else {
            1
        }
    }
    pub fn caption(self) -> Rect {
        let rc = self.r.inset(self.border());
        Rect::new(rc.x, rc.y, rc.w, if self.bare { 0 } else { CAPTION })
    }
    pub fn menubar(self) -> Rect {
        let rc = self.caption();
        Rect::new(
            rc.x,
            rc.bottom(),
            rc.w,
            if self.menu && !self.bare { MENU } else { 0 },
        )
    }
    pub fn client(self) -> Rect {
        let rc = self.menubar();
        Rect::new(
            rc.x,
            rc.bottom(),
            rc.w,
            (self.r.bottom() - self.border() - rc.bottom()).max(0),
        )
    }
    pub fn control(self, which: Hit) -> Rect {
        let bar = self.caption();
        let x = match which {
            Hit::System => bar.x,
            Hit::Min if self.show_min => bar.right() - BUTTON * (1 + self.show_max as i32),
            Hit::Max if self.show_max => bar.right() - BUTTON,
            _ => return Rect::default(),
        };
        Rect::new(x, bar.y, BUTTON, bar.h)
    }
    pub fn hit(self, x: i32, y: i32) -> Hit {
        if !self.r.contains(x, y) {
            return Hit::Nowhere;
        }
        if self.client().contains(x, y) {
            return Hit::Client;
        }
        let rc = self.r.inset(self.border());
        if self.thick && !rc.contains(x, y) && !self.maxed {
            let axis = |v: i32, a: i32, b: i32| {
                if v <= a + 18 {
                    -1
                } else if v >= b - 18 {
                    1
                } else {
                    0
                }
            };
            return if y >= rc.bottom() {
                Hit::Size(axis(x, rc.x, rc.right()), 1)
            } else if y <= rc.y {
                Hit::Size(axis(x, rc.x, rc.right()), -1)
            } else {
                Hit::Size(if x <= rc.x { -1 } else { 1 }, axis(y, rc.y, rc.bottom()))
            };
        }
        if self.caption().contains(x, y) {
            for h in [Hit::System, Hit::Max, Hit::Min] {
                if self.control(h).contains(x, y) {
                    return h;
                }
            }
            return Hit::Caption;
        }
        if self.menubar().contains(x, y) {
            Hit::Menu
        } else {
            Hit::Nowhere
        }
    }
    pub fn draw(self, c: &mut Canvas, title: &str, active: bool, down: Option<Hit>) {
        if self.bare {
            return;
        }
        let r = self.r;
        c.frame(r, sys(6));
        if self.thick {
            let edge = sys(if active { 10 } else { 11 });
            c.frame(r.inset(1), edge);
            c.frame(r.inset(2), edge);
            c.frame(r.inset(3), sys(6));
            for x in [r.x + 22, r.right() - 23] {
                for y in [r.y + 1, r.bottom() - 3] {
                    c.fill(Rect::new(x, y, 1, 2), BLACK)
                }
            }
            for y in [r.y + 22, r.bottom() - 23] {
                for x in [r.x + 1, r.right() - 3] {
                    c.fill(Rect::new(x, y, 2, 1), BLACK)
                }
            }
        }
        let cap = self.caption();
        c.fill(cap, BLACK);
        let sys_button = self.control(Hit::System);
        c.push_clip(Rect::new(sys_button.x, sys_button.y, 18, 18));
        c.blit(
            sys_button.x - if self.child { 18 } else { 0 },
            sys_button.y,
            36,
            18,
            &SYS,
        );
        c.pop_clip();
        let mut right = cap.right();
        for h in [Hit::Max, Hit::Min] {
            let button = self.control(h);
            if button.is_empty() {
                continue;
            }
            let image = match (h, self.maxed, down == Some(h)) {
                (Hit::Min, _, false) => &MIN,
                (Hit::Min, _, true) => &MIND,
                (_, true, false) => &RESTORE,
                (_, true, true) => &RESTORED,
                (_, false, false) => &MAX,
                (_, false, true) => &MAXD,
            };
            c.blit(button.x, button.y, 19, 18, image);
            right = button.x;
        }
        let face = Rect::new(sys_button.right(), cap.y, right - sys_button.right(), 18);
        if face.is_empty() {
            return;
        }
        c.fill(face, sys(if active { 2 } else { 3 }));
        let name: String = title.chars().take(79).collect();
        let dx = ((face.w - Font::System.width(&name)) / 2 - 1).max(0);
        c.push_clip(face);
        c.text(
            face.x + dx + 1,
            face.y + 1,
            &name,
            Font::System,
            sys(if active { 9 } else { 19 }),
        );
        c.pop_clip();
    }
}
macro_rules! oem {
    ($($sprite:ident),*) => { $(static $sprite:Asset<Vec<Color>>=Asset::new(|p|{
        let bytes=p.bytes(concat!("vga/",stringify!($sprite),".BMP"));
        image::load_from_memory_with_format(bytes,image::ImageFormat::Bmp).expect("valid VGA resource")
        .to_rgb8().pixels().map(|p|vga(u32::from_be_bytes([0,p[0],p[1],p[2]]))).collect()
    });)* }
}
oem!(MIN, MAX, RESTORE, MIND, MAXD, RESTORED, SYSMENU);
use SYSMENU as SYS;
pub fn window(
    c: &mut Canvas,
    r: Rect,
    title: &str,
    active: bool,
    maximized: bool,
    resizable: bool,
) {
    Frame {
        child: true,
        maxed: maximized,
        thick: resizable,
        ..Frame::standard(r)
    }
    .draw(c, title, active, None)
}
pub fn client(r: Rect, menu: bool) -> Rect {
    Frame {
        menu,
        ..Frame::standard(r)
    }
    .client()
}
pub fn caption(r: Rect) -> Rect {
    Frame::standard(r).caption()
}
pub fn system(r: Rect) -> Rect {
    Frame::standard(r).control(Hit::System)
}
pub fn minimize(r: Rect) -> Rect {
    Frame::standard(r).control(Hit::Min)
}
pub fn maximize(r: Rect) -> Rect {
    Frame::standard(r).control(Hit::Max)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vga_hit_and_frame() {
        let f = Frame::standard(Rect::new(68, 48, 512, 336));
        assert_eq!(f.client(), Rect::new(72, 90, 504, 290));
        assert_eq!(f.hit(69, 49), Hit::Size(-1, -1));
        assert_eq!(f.hit(572, 58), Hit::Max);
        assert_eq!(f.hit(546, 55), Hit::Min);
        assert_eq!(f.hit(72, 71), Hit::Menu);
        let mut c = Canvas::new(640, 480);
        f.draw(&mut c, "Program Manager", true, None);
        assert_eq!(c.pixels[61 * 640 + 100], NAVY);
        assert_eq!(c.pixels[61 * 640 + 76], BLACK);
    }
}
