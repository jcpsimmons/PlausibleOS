//! Native counterpart of WINHELP/HELP3.1/SRC/FRAME paragraph layout.
//! Rebuild a topic's display frames from its typed runs when the viewport
//! changes. Keep all positions in unscrolled client pixels for hit testing.
mod print;

use super::topics::{self, Run, Target, Topic};
use crate::{assets::Asset, gdi::*};
use std::collections::HashMap;

const JUMP: Color = 0x00aa55;
const ORIGIN: i32 = 8;
static HELVE12: Asset<&'static [u8]> = Asset::new(|p| p.bytes("fonts/HELVE12.FNT"));

// The three Helv sizes in WIN31/HELP use the VGA bitmap strikes. The 12 pt
// face is stored in the native Windows 2.x FNT format, eight-column strips
// in top to bottom order, with offsets following the file header.
fn large(ch: char) -> (i32, usize) {
    let code = u8::try_from(ch).ok().filter(|&c| c >= 32).unwrap_or(128);
    let i = 118 + 4 * (code - 32) as usize;
    (
        u16::from_le_bytes([HELVE12[i], HELVE12[i + 1]]) as i32,
        u16::from_le_bytes([HELVE12[i + 2], HELVE12[i + 3]]) as usize,
    )
}

#[derive(Clone, Copy)]
struct Face {
    font: Font,
    large: bool,
    bold: bool,
    italic: bool,
}
impl Face {
    fn of(run: &Run) -> Self {
        Self {
            font: if run.small {
                Font::Normal
            } else {
                Font::Sans10
            },
            large: run.large,
            bold: run.bold,
            italic: run.italic,
        }
    }
    fn ascent(self) -> i32 {
        if self.large { 16 } else { self.font.ascent() }
    }
    fn height(self) -> i32 {
        if self.large { 20 } else { self.font.height() }
    }
    fn advance(self, ch: char) -> i32 {
        (if self.large {
            large(ch).0
        } else {
            self.font.advance(ch)
        }) + i32::from(self.bold)
    }
    fn width(self, s: &str) -> i32 {
        s.chars().map(|ch| self.advance(ch)).sum()
    }
    fn draw(self, c: &mut Canvas, mut x: i32, y: i32, text: &str, color: Color) {
        if !self.large && !self.bold && !self.italic {
            c.text(x, y, text, self.font, color);
            return;
        }
        for ch in text.chars() {
            let advance = self.advance(ch);
            if self.large {
                let (width, offset) = large(ch);
                for row in 0..20 {
                    for col in 0..width {
                        let byte = HELVE12[offset + (row + col / 8 * 20) as usize];
                        if byte & (0x80 >> (col & 7)) != 0 {
                            let px = x + col + if self.italic { (16 - row) / 3 } else { 0 };
                            c.pixel(px, y + row, color);
                            if self.bold {
                                c.pixel(px + 1, y + row, color);
                            }
                        }
                    }
                }
            } else {
                let mut bytes = [0; 4];
                let s = ch.encode_utf8(&mut bytes);
                // Simulate the VGA one-dot overstrike, preserving an extra
                // pixel of advance per glyph. Italics shift by scanline.
                if self.italic {
                    for row in 0..self.height() {
                        let start = x + (self.ascent() - row) / 3;
                        c.push_clip(Rect::new(start, y + row, advance, 1));
                        c.text(start, y, s, self.font, color);
                        if self.bold {
                            c.text(start + 1, y, s, self.font, color);
                        }
                        c.pop_clip();
                    }
                } else {
                    c.text(x, y, s, self.font, color);
                    if self.bold {
                        c.text(x + 1, y, s, self.font, color);
                    }
                }
            }
            x += advance;
        }
    }
}

struct Picture {
    w: i32,
    h: i32,
    pixels: Vec<Color>,
}
impl Picture {
    fn read(name: &str) -> Option<Self> {
        let bytes = topics::bitmap(name)?;
        let source = image::load_from_memory_with_format(bytes, image::ImageFormat::Bmp)
            .ok()?
            .to_rgb8();
        let pixels = source
            .pixels()
            .map(|p| vga(u32::from_be_bytes([0, p[0], p[1], p[2]])))
            .collect();
        Some(Self {
            w: source.width() as i32,
            h: source.height() as i32,
            pixels,
        })
    }
}

enum Object {
    Text(&'static str, Face),
    Image(&'static str),
    Rule,
}
struct Frame {
    area: Rect,
    object: Object,
    link: Option<usize>,
}
#[derive(Clone, Copy)]
enum Output {
    Screen(Option<usize>),
    Printer,
}
pub(super) struct Page {
    frames: Vec<Frame>,
    images: HashMap<&'static str, Picture>,
    pub links: Vec<&'static Target>,
    pub height: i32,
    pub width: i32,
}
struct Line {
    x: i32,
    start: i32,
    end: i32,
    y: i32,
    first: usize,
    ascent: i32,
    descent: i32,
}
impl Line {
    fn add(
        &mut self,
        page: &mut Page,
        object: Object,
        w: i32,
        h: i32,
        ascent: i32,
        link: Option<usize>,
    ) {
        self.ascent = self.ascent.max(ascent);
        self.descent = self.descent.max(h - ascent);
        page.frames.push(Frame {
            area: Rect::new(self.x, self.y - ascent, w, h),
            object,
            link,
        });
        self.x += w;
    }
    fn finish(&mut self, page: &mut Page) {
        for f in &mut page.frames[self.first..] {
            f.area.y += self.ascent;
        }
        self.y += (self.ascent + self.descent).max(1);
        self.ascent = 0;
        self.descent = 0;
        self.first = page.frames.len();
        self.x = self.start;
    }
}

impl Page {
    pub fn build(topic: &'static Topic, width: i32) -> Self {
        let mut page = Self {
            frames: Vec::new(),
            images: HashMap::new(),
            links: Vec::new(),
            height: 0,
            width,
        };
        for p in &topic.paragraphs {
            let mut line = Line {
                x: ORIGIN + p.left + p.first,
                start: ORIGIN + p.left,
                end: (width - p.right).max(ORIGIN + p.left + 1),
                y: page.height + p.before,
                first: page.frames.len(),
                ascent: 0,
                descent: 0,
            };
            let mut prev_link = None;
            for run in &p.runs {
                let face = Face::of(run);
                let link = run.link.as_ref().map(|target| {
                    if prev_link != Some(target) {
                        page.links.push(target);
                    }
                    page.links.len() - 1
                });
                prev_link = run.link.as_ref();
                if let Some(name) = run.bitmap.as_deref() {
                    if !page.images.contains_key(name)
                        && let Some(pic) = Picture::read(name)
                    {
                        page.images.insert(name, pic);
                    }
                    if let Some(pic) = page.images.get(name) {
                        let (w, h) = (pic.w, pic.h);
                        if line.x + w > line.end && line.first < page.frames.len() {
                            line.finish(&mut page);
                        }
                        line.add(&mut page, Object::Image(name), w, h, h, link);
                        continue;
                    }
                }
                let mut text = run.text.as_str();
                while !text.is_empty() {
                    let split = text.find([' ', '\t', '\r', '\n']).unwrap_or(text.len());
                    let mut word = &text[..split];
                    text = &text[split..];
                    if !word.is_empty() {
                        let mut w = face.width(word);
                        // FRPARAGP.C::WGetNextWord treats spaces as suffix
                        // characters when measuring a possible line break.
                        let suffix = text.bytes().take_while(|&b| b == b' ').count() as i32
                            * face.advance(' ');
                        if line.x + w + suffix > line.end && line.first < page.frames.len() {
                            line.finish(&mut page);
                        }
                        // A long, unbreakable word must still advance at
                        // least one character at every viewport width.
                        while w > line.end - line.x {
                            let (mut size, mut bytes) = (0, 0);
                            for ch in word.chars() {
                                let a = face.advance(ch);
                                if size + a > line.end - line.x && bytes > 0 {
                                    break;
                                }
                                size += a;
                                bytes += ch.len_utf8();
                            }
                            let (head, tail) = word.split_at(bytes);
                            line.add(
                                &mut page,
                                Object::Text(head, face),
                                size,
                                face.height(),
                                face.ascent(),
                                link,
                            );
                            if tail.is_empty() {
                                word = "";
                                break;
                            }
                            line.finish(&mut page);
                            word = tail;
                            w -= size;
                        }
                        if !word.is_empty() {
                            line.add(
                                &mut page,
                                Object::Text(word, face),
                                w,
                                face.height(),
                                face.ascent(),
                                link,
                            );
                        }
                    }
                    if text.is_empty() {
                        break;
                    }
                    let space = &text[..1];
                    text = &text[1..];
                    match space {
                        "\t" => {
                            // FRCOMM.C::XNextTab runs after StoreTextFrame.
                            // GetTextExtent includes the one-pixel trailing
                            // overhang of a synthesized bold face.
                            if let Some(Frame {
                                object: Object::Text(_, prev),
                                ..
                            }) = page.frames[line.first..].last()
                            {
                                line.x += i32::from(prev.bold);
                            }
                            let stop = p.tabs.iter().map(|p| *p + ORIGIN).find(|x| *x > line.x);
                            line.x = stop.unwrap_or_else(|| {
                                if line.x < line.start {
                                    line.start
                                } else {
                                    ORIGIN + ((line.x - ORIGIN) / 48 + 1) * 48
                                }
                            });
                        }
                        "\r" | "\n" => {
                            if space == "\r" {
                                text = text.strip_prefix('\n').unwrap_or(text);
                            }
                            if line.first == page.frames.len() {
                                line.ascent = face.height();
                            }
                            line.finish(&mut page);
                        }
                        _ => line.add(
                            &mut page,
                            Object::Text(space, face),
                            face.advance(' '),
                            face.height(),
                            face.ascent(),
                            link,
                        ),
                    }
                }
            }
            if line.first < page.frames.len() {
                line.finish(&mut page);
            }
            if p.rule {
                // FRMISC.C::DxBoxBorder and DrawBoxFrame. The normal
                // bottom border is drawn right to left, omitting the
                // endpoint of the Win16 LineTo.
                let left = line.start + p.first.min(0);
                line.y += 5;
                page.frames.push(Frame {
                    area: Rect::new(left + 2, line.y - 2, line.end - left - 3, 1),
                    object: Object::Rule,
                    link: None,
                });
            }
            page.height = line.y + p.after;
        }
        page
    }
    // HCTC.C::FCopyToClipboardHwnd exports the rendered lines, keeping
    // larger vertical gaps between headings as paragraph separators.
    pub fn copy_text(&self) -> String {
        let mut out = String::new();
        let mut last = None;
        let mut heading = false;
        for frame in &self.frames {
            if let Object::Text(s, face) = frame.object {
                let y = frame.area.y + face.ascent();
                if let Some(prev) = last
                    && prev != y
                {
                    while out.ends_with(' ') {
                        out.pop();
                    }
                    out.push('\n');
                    if heading || y - prev > 22 {
                        out.push('\n');
                    }
                    heading = false;
                }
                if !s.is_empty() && last != Some(y) {
                    heading = face.bold;
                }
                last = Some(y);
                out.push_str(s);
            }
        }
        out
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.frames
            .iter()
            .find(|f| f.link.is_some() && f.area.contains(x, y))
            .and_then(|f| f.link)
    }
    pub fn bounds(&self, i: usize) -> Option<Rect> {
        self.frames
            .iter()
            .find(|f| f.link == Some(i))
            .map(|f| f.area)
    }
    pub fn paint(&self, c: &mut Canvas, viewport: Rect, offset: i32, selected: Option<usize>) {
        self.draw_frames(c, viewport, offset, Output::Screen(selected));
    }
    fn draw_frames(&self, c: &mut Canvas, viewport: Rect, offset: i32, output: Output) {
        c.push_clip(viewport);
        for f in &self.frames {
            let r = f.area.offset(viewport.x, viewport.y - offset);
            if r.intersect(viewport).is_empty() {
                continue;
            }
            match f.object {
                Object::Image(name) => {
                    let pic = &self.images[name];
                    c.artwork(r.x, r.y, pic.w, pic.h, &pic.pixels);
                }
                Object::Rule => c.fill(r, BLACK),
                Object::Text(text, face) => {
                    let color = if f.link.is_some() { JUMP } else { BLACK };
                    face.draw(c, r.x, r.y, text, color);
                    if let Some(i) = f.link {
                        let line = r.y + face.ascent() + 1;
                        // WINPMLYR/TEXTOUT.C DisplaySplText prints a note
                        // hotspot in the same solid underline as a jump.
                        if self.links[i].popup && matches!(output, Output::Screen(_)) {
                            let origin = self.bounds(i).map_or(r.x, |a| viewport.x + a.x);
                            for x in r.x..r.right() {
                                if (x - origin) & 3 < 2 {
                                    c.pixel(x, line, JUMP);
                                }
                            }
                        } else {
                            c.fill(Rect::new(r.x, line, r.w, 1), JUMP);
                        }
                    }
                }
            }
            if let Output::Screen(Some(selected)) = output
                && f.link == Some(selected)
            {
                c.invert(r);
            }
        }
        c.pop_clip();
    }
}
