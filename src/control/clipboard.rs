//! WIN31/APPS/CLIPBRD/CLIPBRD.C. Clipboard access on macOS is explicit.
//! F5 refreshes a private snapshot. Loading, saving or clearing a snapshot
//! never replaces global clipboard contents. Only Copy writes to the host.
use super::{clp::*, help_menu};
use crate::{
    api::*,
    gdi::*,
    kernel::{read_file, write_file},
    notepad::scroll::{Bar, Part},
};
use std::{cell::RefCell, path::Path};

const HELP_TEXT: &str = concat!(
    "Press F5 for text or an image from your Mac.\n",
    "Use Copy to send the current item to your Mac.\n",
    "Delete clears only this view.\n",
    "File opens and saves Windows 3.1 .CLP files."
);
const FORMATS: &[(u16, &str, &str)] = &[
    (TEXT, "&Text", "text"),
    (BITMAP, "&Bitmap", "bitmap"),
    (SYLK, "&Sylk", "sylk"),
    (DIF, "&DIF", "dif"),
    (TIFF, "T&IFF", "tiff"),
    (DSP_TEXT, "Disp&lay Text", "display"),
    (DSP_BITMAP, "Displa&y Bitmap", "display_bitmap"),
    (OEM_TEXT, "&OEM Text", "oem"),
    (UNICODE, "&Unicode Text", "unicode"),
    (DIB, "&DIB Bitmap", "dib"),
    (CF_PALETTE, "Pal&ette", "palette"),
    (PENDATA, "Pe&n Data", "pendata"),
    (RIFF, "&RIFF", "riff"),
    (WAVE, "&Wave Audio", "wave"),
];

#[derive(Default)]
struct Lines {
    width: i32,
    offsets: Vec<usize>,
}

/// CLIPBRD.C CchLine returns the input consumed separately from the
/// display characters. Preserve its 8-column tab stops, 200-character cap
/// and pairing of adjacent CR and LF bytes. The Rust cursor counts UTF-8
/// bytes, never slicing mid-codepoint, and always consumes an oversize glyph.
fn cch_line(s: &str, width: i32, font: Font, out: &mut String) -> usize {
    out.clear();
    let (mut offset, mut count, mut x) = (0, 0, 0);
    let mut chars = s.chars();
    while count < 200 {
        let Some(ch) = chars.next() else {
            break;
        };
        if ch == '\0' {
            break;
        }
        if matches!(ch, '\r' | '\n') {
            offset += 1;
            if matches!(chars.next(), Some('\r' | '\n')) {
                offset += 1;
            }
            break;
        }
        if ch == '\t' {
            offset += 1;
            let n = 8 - count % 8;
            if x + n * average_width(font) > width || count + n >= 200 {
                break;
            }
            out.push_str(&"        "[..n as usize]);
            count += n;
            x += n * font.advance(' ');
        } else {
            let next = x + font.advance(ch);
            if next > width && count != 0 {
                break;
            }
            out.push(ch);
            count += 1;
            offset += ch.len_utf8();
            x = next;
        }
        if x >= width {
            break;
        }
    }
    offset
}

// SetCharDimensions: tmAveCharWidth for SYSTEM and OEM_FIXED_FONT.
fn average_width(font: Font) -> i32 {
    if font == Font::Fixed { 8 } else { 7 }
}

#[derive(Clone, Copy)]
struct View {
    area: Rect,
    offset: [i32; 2],
    last: [i32; 2],
    step: [i32; 2],
    bars: [Bar; 2],
}

impl View {
    fn page(&self, axis: usize) -> i32 {
        let dimension = if axis == 0 { self.area.w } else { self.area.h };
        (dimension - self.step[axis]).max(self.step[axis])
    }
    // ClipbrdHScroll/ClipbrdVScroll round to the nearest character cell.
    fn align(&self, axis: usize, to: i32) -> i32 {
        let max = self.last[axis];
        let step = self.step[axis];
        if to <= 0 || max <= 0 {
            0
        } else if to >= max {
            max
        } else {
            ((to + (step - 1) / 2) / step * step).min(max)
        }
    }
}

pub struct Clipboard {
    clip: Clip,
    content: Content,
    selected: Option<u16>,
    lines: RefCell<Lines>,
    offset: [i32; 2],
    thumb: Option<(usize, i32)>,
}
impl Default for Clipboard {
    fn default() -> Self {
        Self {
            clip: Clip::default(),
            content: Content::Empty,
            selected: None,
            lines: RefCell::default(),
            offset: [0; 2],
            thumb: None,
        }
    }
}

impl Clipboard {
    fn select(&mut self, format: Option<u16>) {
        self.show(format, self.clip.display(format));
    }
    fn show(&mut self, format: Option<u16>, content: Content) {
        self.selected = format;
        self.content = content;
        *self.lines.get_mut() = Lines::default();
        self.offset = [0; 2];
        self.thumb = None;
    }
    fn font(&self) -> Font {
        if self.selected == Some(OEM_TEXT)
            || (self.selected.is_none()
                && self.clip.has(OEM_TEXT)
                && ![UNICODE, DSP_TEXT, TEXT]
                    .iter()
                    .any(|&id| self.clip.has(id)))
        {
            Font::Fixed
        } else {
            Font::System
        }
    }

    // SetCharDimensions, DrawStuff and ShowText. Keep just input offsets in
    // the reflow cache. Only the visible lines need expanded drawing buffers.
    fn view(&self, r: Rect) -> View {
        let font = self.font();
        let line = font.height();
        let margin = line / 4;
        let char_width = average_width(font);
        let left = char_width / 2;
        let mut area = Rect::new(
            r.x + left,
            r.y + margin,
            (r.w - 16 - 2 * left).max(1),
            (r.h - 16 - margin * 2).max(1),
        );
        let last = match &self.content {
            Content::Text(s) => {
                let mut lines = self.lines.borrow_mut();
                if lines.width != area.w {
                    lines.width = area.w;
                    lines.offsets.clear();
                    let mut output = String::new();
                    let mut i = 0;
                    while i < s.len() {
                        let len = cch_line(&s[i..], area.w, font, &mut output);
                        if len == 0 {
                            break;
                        }
                        lines.offsets.push(i);
                        i += len;
                    }
                }
                area.h = area.h / line * line;
                [0, ((lines.offsets.len() as i32 + 1) * line - area.h).max(0)]
            }
            Content::Image(c) => [(c.w - area.w).max(0), (c.h - area.h).max(0)],
            Content::Palette(colors) => {
                let columns = (area.w / line).max(1) as usize;
                [
                    0,
                    (colors.len().div_ceil(columns) as i32 * line - area.h).max(0),
                ]
            }
            _ => [0, 0],
        };
        let offset = [self.offset[0].min(last[0]), self.offset[1].min(last[1])];
        let bars = std::array::from_fn(|axis| {
            let vertical = axis == 1;
            let rect = if vertical {
                Rect::new(r.right() - 16, r.y - 1, 17, r.h - 14)
            } else {
                Rect::new(r.x - 1, r.bottom() - 16, r.w - 14, 17)
            };
            let position = offset[axis] as usize * 100 / last[axis].max(1) as usize;
            Bar {
                rect,
                vertical,
                position,
                max: 100,
            }
        });
        View {
            area,
            offset,
            last,
            step: [char_width, line],
            bars,
        }
    }

    fn copy(&self) -> Action {
        match &self.content {
            Content::Text(s) => Action::Copy(s.replace("\r\n", "\n")),
            Content::Image(bitmap) => Action::CopyBitmap(bitmap.clone()),
            _ => Action::None,
        }
    }

    fn set_snapshot(&mut self, clip: Clip) {
        self.clip = clip;
        self.select(None);
    }
}
impl App for Clipboard {
    fn title(&self) -> String {
        "Clipboard Viewer".into()
    }
    fn extensions(&self) -> Vec<&'static str> {
        vec!["clp"]
    }
    fn filename(&self) -> String {
        "DEFAULT.CLP".into()
    }
    fn load(&mut self, path: &Path) -> Result<(), String> {
        self.set_snapshot(Clip::parse(read_file(path, MAX_BYTES)?)?);
        Ok(())
    }
    fn save(&mut self, path: &Path) -> Result<(), String> {
        if self.clip.is_empty() {
            return Err("The Clipboard is empty.".into());
        }
        write_file(path, &self.clip.bytes)
    }
    fn menus(&self) -> Vec<Menu> {
        // UpdateCBMenu keeps unavailable formats out of the popup.
        let available = !self.clip.is_empty();
        let mut display = vec![
            Item::new("&Auto", "auto")
                .enabled(available)
                .checked(self.selected.is_none()),
        ];
        if available {
            display.push(Item::sep());
            for &(id, name, command) in FORMATS {
                if self.clip.has(id) {
                    display.push(Item::new(name, command).checked(self.selected == Some(id)));
                }
            }
        }
        vec![
            (
                "&File",
                vec![
                    Item::new("&Open...", "open"),
                    Item::new("Save &As...", "save").enabled(available),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Edit",
                vec![
                    Item::new("&Delete\tDel", "clear").enabled(available),
                    Item::sep(),
                    Item::new(crate::platform::words::REFRESH_CLIPBOARD, "refresh"),
                    Item::new(crate::platform::words::COPY_CLIPBOARD, "copy")
                        .enabled(matches!(self.content, Content::Text(_) | Content::Image(_))),
                ],
            ),
            ("&Display", display),
            help_menu("&About Clipboard Viewer..."),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, _active: bool, _now: u64) {
        let v = self.view(r);
        c.fill(r, WHITE);
        c.push_clip(v.area);
        match &self.content {
            Content::Empty => {}
            Content::Text(s) => {
                let lines = self.lines.borrow();
                let font = self.font();
                let start = (v.offset[1] / font.height()) as usize;
                let mut output = String::new();
                for (line, &byte) in lines
                    .offsets
                    .iter()
                    .skip(start)
                    .take((v.area.h / font.height()) as usize)
                    .enumerate()
                {
                    cch_line(&s[byte..], v.area.w, font, &mut output);
                    c.text(
                        v.area.x,
                        v.area.y + line as i32 * font.height(),
                        &output,
                        font,
                        BLACK,
                    );
                }
            }
            Content::Image(bitmap) => c.artwork(
                v.area.x - v.offset[0],
                v.area.y - v.offset[1],
                bitmap.w,
                bitmap.h,
                &bitmap.pixels,
            ),
            // CLIPBRD.C FShowPalette, with square DXPAL = DYPAL = cyLine.
            Content::Palette(colors) => {
                let side = self.font().height();
                let columns = (v.area.w / side).max(1);
                for (i, &color) in colors.iter().enumerate() {
                    let row = i as i32 / columns;
                    let y = v.area.y + row * side - v.offset[1];
                    if y >= v.area.bottom() {
                        break;
                    }
                    if y + side <= v.area.y {
                        continue;
                    }
                    let x = v.area.x + (i as i32 % columns) * side;
                    let cell = Rect::new(x, y, side, side);
                    c.frame(cell.inset(1), BLACK);
                    c.pattern_blt(
                        cell.inset(2),
                        &color_dither(color),
                        (r.x, r.y),
                        Rop3::PATCOPY,
                    );
                }
            }
            Content::Unsupported(text) => {
                let mut output = String::new();
                let mut rest = *text;
                let mut y = v.area.y;
                while !rest.is_empty() && y < v.area.bottom() {
                    let n = cch_line(rest, v.area.w, Font::System, &mut output);
                    c.text(v.area.x, y, &output, Font::System, BLACK);
                    y += 16;
                    rest = &rest[n..];
                }
            }
        }
        c.pop_clip();
        c.fill(Rect::new(r.right() - 16, r.bottom() - 16, 16, 16), GRAY);
        for bar in v.bars {
            bar.draw(c, None);
        }
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        match e {
            Event::Tick(_) => return Action::None,
            Event::Paste(s) => {
                match Clip::from_text(&s) {
                    Err(reason) => return Action::Message(self.title(), reason),
                    Ok(clip) => self.set_snapshot(clip),
                }
                return Action::None;
            }
            Event::PasteBitmap(c) => {
                match Clip::from_bitmap(&c) {
                    Err(reason) => return Action::Message(self.title(), reason),
                    Ok(clip) => {
                        self.clip = clip;
                        self.show(None, Content::Image(c));
                    }
                }
                return Action::None;
            }
            Event::Command("refresh") | Event::Key(Key::F(5), _) => return Action::PasteBitmap,
            Event::Key(Key::Char(ch), m) if m.shortcut() => {
                return match ch {
                    'v' => Action::PasteBitmap,
                    'c' => self.copy(),
                    'o' => Action::Open,
                    's' if !self.clip.is_empty() => Action::SaveAs,
                    _ => Action::None,
                };
            }
            Event::Command("copy") => return self.copy(),
            Event::Command("open") => return Action::Open,
            Event::Command("save") if !self.clip.is_empty() => return Action::SaveAs,
            Event::Command("exit") => return Action::Close,
            Event::Command("about") => return Action::About,
            Event::Command("usage" | "search" | "help") | Event::Key(Key::F(1), _) => {
                return Action::Message("Clipboard Viewer Help".into(), HELP_TEXT.into());
            }
            Event::Command("clear") | Event::Key(Key::Delete, _) => {
                *self = Self::default();
                return Action::None;
            }
            Event::Command("auto") => {
                self.select(None);
                return Action::None;
            }
            Event::Command(command) => {
                if let Some(&(format, _, _)) = FORMATS
                    .iter()
                    .find(|&&(id, _, cmd)| cmd == command && self.clip.has(id))
                {
                    self.select(Some(format));
                }
                return Action::None;
            }
            _ => {}
        }
        let v = self.view(Rect::new(0, 0, w, h));
        let mut to = v.offset;
        match e {
            Event::Key(key, m) => match key {
                Key::Up => to[1] -= v.step[1],
                Key::Down => to[1] += v.step[1],
                Key::Left => to[0] -= v.step[0],
                Key::Right => to[0] += v.step[0],
                Key::PageDown => to[1] += v.page(1),
                Key::PageUp => to[1] -= v.page(1),
                Key::Home => to = [0; 2],
                Key::End => to = v.last,
                Key::Tab => to[0] += if m.shift { -v.page(0) } else { v.page(0) },
                _ => {}
            },
            Event::Scroll(_, _, dx, dy, _) => {
                to[0] = to[0].saturating_sub(dx.saturating_mul(v.step[0]));
                to[1] = to[1].saturating_sub(dy.saturating_mul(v.step[1]));
            }
            Event::Down(x, y, Mouse::Left, _, _) => {
                for (axis, bar) in v.bars.iter().enumerate() {
                    if bar.rect.contains(x, y) {
                        match bar.hit(bar.along(x, y)) {
                            Part::Previous => to[axis] -= v.step[axis],
                            Part::Next => to[axis] += v.step[axis],
                            Part::PageBack => to[axis] -= v.page(axis),
                            Part::PageForward => to[axis] += v.page(axis),
                            Part::Thumb(grab) => self.thumb = Some((axis, grab)),
                        }
                        break;
                    }
                }
            }
            Event::Move(x, y, _) => {
                if let Some((axis, grab)) = self.thumb {
                    let bar = v.bars[axis];
                    let percent = bar.drag(bar.along(x, y), grab);
                    to[axis] = (percent * v.last[axis] as usize / 100) as i32;
                }
            }
            Event::Up(..) | Event::Blur => self.thumb = None,
            _ => {}
        }
        self.offset = [v.align(0, to[0]), v.align(1, to[1])];
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Original CLIPBRD.EXE File/Open on an independent synthetic .CLP.
    // The RGB expectations cover the full viewer client, including the
    // system text strike, margins, scrollbars and image clipping.
    fn check_vga(format: u16, block: Vec<u8>, expected: u64) {
        let mut file = vec![0; 93];
        file[..4].copy_from_slice(&[0x50, 0xc3, 1, 0]);
        file[4..6].copy_from_slice(&format.to_le_bytes());
        file[6..10].copy_from_slice(&(block.len() as u32).to_le_bytes());
        file[10] = 93;
        file.extend_from_slice(&block);
        let mut viewer = Clipboard::default();
        viewer.set_snapshot(Clip::parse(file).unwrap());
        let mut c = Canvas::new(640, 480);
        let r = Rect::new(32, 64, 312, 194);
        c.push_clip(r);
        viewer.draw(&mut c, r, true, 0);
        c.pop_clip();
        assert_eq!(super::super::tests::rgb_checksum(&c, r), expected);
    }

    #[test]
    fn vga_text_reflows_at_the_original_margin() {
        check_vga(TEXT,b"Windows 3.1\r\nPlausibleOS\tText\r\n\t\tThis long line tests how the original application handles its right margin and line breaks.\r\nLast row\0".to_vec(),0x0e328cfcdb1a5bd3);
    }

    #[test]
    fn vga_clipboard_palette_preserves_brush_origin() {
        let mut palette = vec![0, 3, 36, 0];
        for i in 0..36 {
            palette.extend_from_slice(&[(i * 43) as u8, (i * 17) as u8, (i * 79) as u8, 0]);
        }
        check_vga(CF_PALETTE, palette, 0xc769473d7c782b2e);
    }

    #[test]
    fn vga_device_bitmap_uses_the_original_segment_boundary() {
        for (w, h, expected) in [
            (128u16, 128u16, 0x968e9e0577e4ef9a),
            (512, 320, 0x3fb394a26f46c90c),
        ] {
            let mut bits = vec![0, 0];
            for n in [w, h, w / 8] {
                bits.extend_from_slice(&n.to_le_bytes());
            }
            bits.extend_from_slice(&[4, 1, 0, 0, 0, 0]);
            // Supply identical interleaved R,G,B,I runs. The second input
            // is >64KiB and the original viewer reads it plane by plane.
            for y in 0..h {
                for plane in 0..4 {
                    for x in 0..w / 8 {
                        let color = (y / 32) * 4 + x / 4;
                        bits.push(if color & (1 << plane) != 0 { 255 } else { 0 });
                    }
                }
            }
            check_vga(BITMAP, bits, expected);
        }
    }

    #[test]
    fn cchline_counts_input_bytes_and_tab_expansion() {
        let mut out = String::new();
        for end in ["\r", "\n", "\r\n", "\n\r"] {
            let line = format!("A\tB{end}X");
            assert_eq!(cch_line(&line, 320, Font::System, &mut out), 3 + end.len());
            assert_eq!(out, "A       B");
        }
        assert_eq!(cch_line("äpple", 1, Font::System, &mut out), 2);
        assert_eq!(out, "ä");
        assert_eq!(cch_line("A\tB", 30, Font::System, &mut out), 2);
        assert_eq!(out, "A");
        assert_eq!(
            cch_line(&"x".repeat(500), 3000, Font::System, &mut out),
            200
        );
    }
    #[test]
    fn clipboard_is_read_only_by_user_request() {
        let mut v = Clipboard::default();
        assert!(matches!(v.event(Event::Tick(250), 312, 194), Action::None));
        assert!(matches!(
            v.event(Event::Key(Key::F(5), Mods::default()), 312, 194),
            Action::PasteBitmap
        ));
        v.event(Event::Paste("hello\nworld".into()), 312, 194);
        assert!(
            matches!(v.event(Event::Command("copy"),312,194),Action::Copy(s) if s=="hello\nworld")
        );
        assert!(matches!(
            v.event(Event::Key(Key::Delete, Mods::default()), 312, 194),
            Action::None
        ));
        assert!(v.clip.is_empty());
    }
    #[test]
    fn clipboard_image_requires_user_and_copies_back_unchanged() {
        let mut v = Clipboard::default();
        let m = Mods {
            cmd: true,
            ..Default::default()
        };
        assert!(matches!(
            v.event(Event::Key(Key::Char('v'), m), 312, 194),
            Action::PasteBitmap
        ));
        let mut image = Canvas::new(3, 2);
        image.pixels = vec![0x800000, 0xff0000, 0x010203, 0x336699, 0x999999, 0xabcdef];
        v.event(Event::PasteBitmap(image.clone()), 312, 194);
        assert!(v.clip.has(DIB));
        for command in ["dib", "auto"] {
            v.event(Event::Command(command), 312, 194);
            assert!(
                matches!(v.event(Event::Key(Key::Char('c'),m),312,194),Action::CopyBitmap(copy) if copy.pixels==image.pixels)
            );
        }
    }
    #[test]
    fn scroll_and_disk_roundtrip() {
        let mut v = Clipboard::default();
        let s = "PlausibleOS\r\n".repeat(40);
        v.event(Event::Paste(s.clone()), 312, 194);
        v.event(Event::Key(Key::Down, Mods::default()), 312, 194);
        assert_eq!(v.offset[1], 16);
        v.event(Event::Key(Key::PageDown, Mods::default()), 312, 194);
        assert_eq!(v.offset[1], 160);
        let path = std::env::temp_dir().join(format!(
            "plausibleos-clip-{}-{}.clp",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        v.save(&path).unwrap();
        let mut new = Clipboard::default();
        new.load(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(v.clip.bytes, new.clip.bytes);
        assert!(matches!(new.content,Content::Text(t) if t==s));
    }
}
