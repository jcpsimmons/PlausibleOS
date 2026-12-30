//! Port of RULER.C FCreateRuler, RulerPaint, RulerStateFromPt,
//! RulerMouse, MergeRulerMark, FPointNear and XaQuantize (inch branch).
//! The two OEM bitmaps are the original 96 dpi resources from WRITE.RC.
use super::*;
use crate::assets::Asset;
fn masks(data: &[u8]) -> Vec<u8> {
    image::load_from_memory_with_format(data, image::ImageFormat::Bmp)
        .expect("Write ruler bitmap")
        .to_luma8()
        .into_raw()
}
static BUTTONS: Asset<Vec<u8>> = Asset::new(|p| masks(p.bytes("write/VGABTNS.BMP")));
static MARKS: Asset<Vec<u8>> = Asset::new(|p| masks(p.bytes("write/VGAMARKS.BMP")));
fn buttons() -> [Rect; 9] {
    let mut x = SEL + 72;
    std::array::from_fn(|i| {
        let r = Rect::new(x, 1, 22, 15);
        x += 22 + if matches!(i, 1 | 4) { 48 } else { 12 };
        r
    })
}
#[derive(Debug, Clone, Copy)]
pub(super) enum Mark {
    Indent,
    Left,
    Right,
    Tab(i32, bool),
}
impl Write {
    pub(super) fn draw_ruler(&self, c: &mut Canvas, r: Rect, scroll: i32) {
        let pap = self.pap();
        let origin = r.x + SEL - scroll;
        let tick = r.y + RULER - 13;
        c.push_clip(Rect::new(r.x + SEL, r.y, r.w - SEL - SB, RULER));
        for y in [tick, r.y + RULER - 1] {
            c.line(r.x + SEL, y, r.right(), y, BLACK)
        }
        for (i, x) in (origin..r.right()).step_by(12).enumerate() {
            let dy = match i % 8 {
                0 => 9,
                4 => 7,
                2 | 6 => 5,
                _ => 3,
            };
            c.line(x, tick - dy, x, tick, BLACK);
            if i % 8 == 0 {
                c.text(x + 1, tick - 11, &(i / 8).to_string(), Font::Normal, BLACK)
            }
        }
        let choices = [
            usize::from(self.decimal),
            ((pap.spacing() - 240) / 120 + 2) as usize,
            5 + pap.align() as usize,
        ];
        for (i, rect) in buttons().into_iter().enumerate() {
            let offset = (i + if choices.contains(&i) { 9 } else { 0 }) * 22;
            for y in 0..15 {
                for x in 0..22 {
                    if BUTTONS[y * 396 + offset + x] == 0 {
                        c.pixel(r.x + rect.x + x as i32, r.y + rect.y + y as i32, BLACK)
                    }
                }
            }
        }
        let mut mark = |i: usize, twips: i32| {
            let x0 = origin + px(twips) - 6;
            for y in 0..11 {
                for x in 0..12 {
                    if MARKS[y * 60 + i * 12 + x] == 0 {
                        c.invert(Rect::new(x0 + x as i32, tick + 1 + y as i32, 1, 1));
                    }
                }
            }
        };
        mark(0, pap.left() + pap.indent());
        mark(1, pap.left());
        mark(2, self.state.doc.width - pap.right());
        for (p, decimal) in pap.tabs() {
            mark(3 + usize::from(decimal), p)
        }
        if let Some(Drag::Ruler(_, p)) = self.drag {
            c.invert(Rect::new(origin + px(p), tick - 9, 1, 21))
        }
        c.pop_clip();
    }
    pub(super) fn ruler_down(&mut self, x: i32, y: i32) {
        if let Some(index) = buttons().iter().position(|r| r.contains(x, y)) {
            match index {
                0 | 1 => self.decimal = index == 1,
                2..=4 => self.apply_para(ParaLook::Spacing(240 + (index as u16 - 2) * 120)),
                5..=8 => self.apply_para(ParaLook::Align(index as u8 - 5)),
                _ => {}
            }
            return;
        }
        if y < RULER - 13 || x < SEL - 6 {
            return;
        }
        let xa = (x - SEL + self.x) * 15;
        let p = self.pap();
        let near = |twips: i32| (twips - xa).abs() < 90;
        let which = if near(p.left() + p.indent()) && y < RULER - 6 {
            Mark::Indent
        } else if near(p.left()) {
            Mark::Left
        } else if near(self.state.doc.width - p.right()) {
            Mark::Right
        } else if let Some((pos, dec)) = p.tabs().find(|&(pos, _)| near(pos)) {
            Mark::Tab(pos, dec)
        } else {
            Mark::Tab(0, self.decimal)
        };
        self.drag = Some(Drag::Ruler(which, self.quantize(x)));
    }
    pub(super) fn quantize(&self, x: i32) -> i32 {
        let twips = (x - SEL + self.x) * 15;
        ((twips + 45) / 90 * 90).clamp(0, self.state.doc.width)
    }
    pub(super) fn end_mark(&mut self, mark: Mark, x: i32, y: i32) {
        let p = self.pap();
        let width = self.state.doc.width;
        let t = self.quantize(x);
        let a = match mark {
            Mark::Tab(old, dec) => {
                ParaLook::Tab(old, if (0..RULER + 11).contains(&y) { t } else { 0 }, dec)
            }
            Mark::Indent => {
                ParaLook::Indents(p.left(), t.min(width - p.right()) - p.left(), p.right())
            }
            Mark::Left => {
                let left = t.min(width - p.right()).max(0);
                ParaLook::Indents(left, p.indent().max(-left), p.right())
            }
            Mark::Right => {
                ParaLook::Indents(p.left(), p.indent(), (width - t.max(p.left())).max(0))
            }
        };
        self.apply_para(a);
    }
}
