//! WIN31/APPS/CHARMAP/CHARMAP.C and MESSAGES/USA/CHARMAP.DLG.
//! Raw character codes stay byte-oriented for the Win16 grid. A Symbol or Wingdings code
//! crossing into the macOS clipboard becomes its Unicode equivalent.
use super::line::Selection;
use crate::assets::Asset;
use crate::{api::*, gdi::*};

/// The grid has one position per byte 32..=255. Windows-1252's five
/// unassigned values stay blank instead of adding controls to the clipboard.
fn glyph(index: u8) -> Option<char> {
    match index {
        0..=31 | 127 | 129 | 141 | 143 | 144 | 157 => None,
        128..=159 => "€ ‚ƒ„…†‡ˆ‰Š‹Œ Ž  ‘’“”•–—˜™š›œ žŸ"
            .chars()
            .nth((index - 128) as usize),
        _ => Some(char::from(index)),
    }
}

const LABELS: [&str; 4] = ["Close", "&Select", "&Copy", "&Help"];
const FONTS: [(Font, &str); 10] = [
    (Font::Arial, "Arial"),
    (Font::Courier, "Courier"),
    (Font::CourierNew, "Courier New"),
    (Font::Fixed, "Fixedsys"),
    (Font::Normal, "MS Sans Serif"),
    (Font::Serif, "MS Serif"),
    (Font::Symbol, "Symbol"),
    (Font::System, "System"),
    (Font::Times, "Times New Roman"),
    (Font::Wingdings, "Wingdings"),
];

// The Symbol resource uses private-use codes F020..F0FF. This map comes
// from its glyph names, with Unicode bracket fragments for assembly glyphs.
const SYMBOL: &str = include_str!("fonts/symbol.txt");
// The Apple clipboard accepts Unicode. Use the closest scalar for ornaments
// without an exact equivalent, retaining Wingdings' U+F0FF for its logo.
const WINGDINGS: &str = include_str!("fonts/wingdings.txt");
fn ansi_code(ch: char) -> Option<u8> {
    match ch {
        ' '..='~' | '\u{a0}'..='ÿ' => Some(ch as u8),
        '\u{f020}'..='\u{f0ff}' => Some(ch as u8),
        _ => (128..=159).find(|&n| glyph(n) == Some(ch)),
    }
}
fn mapped(font: Font, code: u8) -> Option<char> {
    if matches!(font, Font::Symbol | Font::Wingdings) {
        (if font == Font::Symbol {
            SYMBOL
        } else {
            WINGDINGS
        })
        .chars()
        .nth(usize::from(code.checked_sub(FIRST)?))
        .filter(|&ch| ch != '�')
    } else {
        glyph(code)
    }
}
const COLUMNS: i32 = 32;
const ROWS: i32 = 7;
const FIRST: u8 = 32;
const LIMIT: usize = 4096;

#[derive(Copy, Clone, PartialEq, Eq, Default)]
enum Focus {
    #[default]
    Grid,
    Fonts,
    Field,
    Button(usize),
}

pub struct Charmap {
    code: u8,
    font: usize,
    text: String,
    cursor: Selection,
    focus: Focus,
    pressed: Option<Focus>,
    choosing: Option<usize>,
    inside_grid: bool,
}

impl Default for Charmap {
    fn default() -> Self {
        Self {
            code: FIRST,
            font: FONTS.iter().position(|f| f.0 == Font::Symbol).unwrap(),
            text: String::new(),
            cursor: Selection::with_encoding(ansi_code),
            focus: Focus::Grid,
            pressed: None,
            choosing: None,
            inside_grid: false,
        }
    }
}

struct Layout {
    grid: Rect,
    field: Rect,
    fonts: Rect,
    buttons: [Rect; 4],
}

impl Layout {
    fn new(r: Rect) -> Self {
        // 7 x 13 dialog base units, MulDiv rounding. CharGridWndProc
        // reserves one extra cell for the moving 2x magnifier.
        let x = |n: i32| r.x + (n * r.w + 174) / 348;
        let y = |n: i32| r.y + (n * 13 + 4) / 8;
        let fonts = Rect::new(x(28), y(4), x(125) - r.x, 19);
        let field = Rect::new(x(230), y(4), x(66) - r.x, 23);
        let buttons =
            std::array::from_fn(|i| Rect::new(x(307), y(4 + 17 * i as i32), x(38) - r.x, 23));
        let top = buttons[0].bottom() + 1;
        let w = buttons[0].x - r.x - 1;
        let h = r.bottom() - top - 22;
        let dx = ((w - 1) / (COLUMNS + 1)).max(1);
        let dy = ((h - 2) / (ROWS + 1)).max(1);
        let grid = Rect::new(
            r.x + (w - dx * COLUMNS) / 2 + 1,
            top + (h - dy * ROWS) / 2,
            dx * COLUMNS + 1,
            dy * ROWS + 1,
        );
        Self {
            grid,
            field,
            fonts,
            buttons,
        }
    }

    fn cell(&self, code: u8) -> Rect {
        let n = (code - FIRST) as i32;
        let (i, j) = (n % COLUMNS, n / COLUMNS);
        let x = |k| self.grid.x + k * (self.grid.w - 1) / COLUMNS;
        let y = |k| self.grid.y + k * (self.grid.h - 1) / ROWS;
        Rect::new(x(i), y(j), x(i + 1) - x(i) + 1, y(j + 1) - y(j) + 1)
    }

    fn hit(&self, x: i32, y: i32) -> Option<u8> {
        let g = self.grid;
        if !g.contains(x, y) || g.w <= 1 || g.h <= 1 {
            return None;
        }
        // ChFromSymLParam subtracts the one-pixel border before division.
        let i = ((x - g.x) / ((g.w - 1) / COLUMNS)).min(COLUMNS - 1);
        let j = ((y - g.y) / ((g.h - 1) / ROWS)).min(ROWS - 1);
        Some(FIRST + (j * COLUMNS + i) as u8)
    }

    fn choice(&self, index: usize) -> Rect {
        let mut r = self.fonts;
        r.y = r.bottom() - 1 + 16 * index as i32;
        r.h = 17;
        r
    }
}

// DrawFamilyComboItem and LoadBitmaps extract the 20 x 12 TrueType
// emblem from each half of the original bottom-up, 4-bit DIB.
pub(super) fn draw_family(c: &mut Canvas, r: Rect, name: &str, font: Font, selected: bool) {
    let (bg, fg) = if selected {
        (NAVY, WHITE)
    } else {
        (WHITE, BLACK)
    };
    c.fill(r, bg);
    c.push_clip(r);
    c.text(r.x + 20, r.y + (r.h - 13) / 2, name, Font::NormalBold, fg);
    if matches!(
        font,
        Font::Symbol | Font::Wingdings | Font::Arial | Font::CourierNew | Font::Times
    ) {
        static LOGO: Asset<&'static [u8]> = Asset::new(|p| p.bytes("write/FONT.BMP"));
        for row in 0..12 {
            let start = 118 + (23 - row - 12 * usize::from(selected)) * 20;
            for col in 0..20 {
                let byte = LOGO[start + col / 2];
                let nibble = if col % 2 == 0 { byte >> 4 } else { byte & 15 };
                let color = match nibble {
                    0 => BLACK,
                    7 => DARK,
                    8 => GRAY,
                    12 | 13 => bg,
                    15 => WHITE,
                    _ => fg,
                };
                c.pixel(r.x + col as i32, r.y + (r.h - 12) / 2 + row as i32, color);
            }
        }
    }
    c.pop_clip();
}

impl Charmap {
    // PaintStatusLine, UpdateHelpText and UpdateKeystrokeText. Keyboard
    // names here describe the US Windows layout rather than macOS modifiers.
    fn status(&self, c: &mut Canvas, r: Rect) {
        let help = match self.focus {
            Focus::Grid => "Table of available characters in the selected font.",
            Focus::Fonts => "Fonts available for character selection.",
            Focus::Field => "Accumulated characters to be copied to the clipboard.",
            Focus::Button(0) => "Closes the Character Map window.",
            Focus::Button(1) => "Places selected character in the Characters to Copy box.",
            Focus::Button(2) => "Copies contents of the Characters to Copy box to the clipboard.",
            Focus::Button(_) => "Provides Help for Character Map.",
        };
        let key = match self.code {
            FIRST => "Spacebar".into(),
            33..=126 => (self.code as char).to_string(),
            _ => format!("Alt+0{}", self.code),
        };
        let label = format!("Keystroke: {key}");
        let y = r.bottom() - 22;
        c.fill(Rect::new(r.x, y - 1, r.w, 1), BLACK);
        c.fill(Rect::new(r.x, y, r.w, 22), GRAY);
        let help_r = Rect::new(r.x + 8, y + 2, 22 * r.w / 32 + 1, 18);
        let keys = Rect::new(r.right() - 9 - r.w / 4, y + 2, r.w / 4 + 2, 18);
        for (bounds, s) in [(help_r, help), (keys, label.as_str())] {
            c.frame(bounds, DARK);
            c.line(
                bounds.x + i32::from(bounds == keys),
                bounds.bottom() - 1,
                bounds.right() - 1,
                bounds.bottom() - 1,
                WHITE,
            );
            c.line(
                bounds.right() - 1,
                bounds.y,
                bounds.right() - 1,
                bounds.bottom() - 1,
                WHITE,
            );
            c.push_clip(bounds.inset(1));
            c.text(
                bounds.x + if bounds == keys { 4 } else { 3 },
                bounds.y + 1,
                s,
                Font::Normal,
                BLACK,
            );
            c.pop_clip();
        }
    }

    // GetEditText keeps the selected portion if there is one. The edit
    // control stores Win16 character codes. Switching the font changes the
    // appearance of existing text as well as the table. Convert at copy time.
    fn copy(&self) -> Action {
        let selection = self.cursor.range();
        let text = if selection.is_empty() {
            self.text.as_str()
        } else {
            &self.text[selection]
        };
        let font = FONTS[self.font].0;
        let result: String = text
            .chars()
            .filter_map(|ch| match ansi_code(ch) {
                Some(byte) => mapped(font, byte),
                None => Some(ch),
            })
            .collect();
        if result.is_empty() {
            Action::None
        } else {
            Action::Copy(result)
        }
    }

    fn append(&mut self, text: &str) -> Action {
        if text.len() > LIMIT || self.text.len() - self.cursor.range().len() + text.len() > LIMIT {
            return Action::Message("Character Map".into(), "The text field is full.".into());
        }
        self.cursor.insert(&mut self.text, text);
        Action::None
    }

    fn button(&mut self, i: usize) -> Action {
        match i {
            0 => Action::Close,
            1 => {
                if mapped(FONTS[self.font].0, self.code).is_none() {
                    return Action::None;
                }
                let ch = glyph(self.code)
                    .unwrap_or_else(|| char::from_u32(0xf000 + u32::from(self.code)).unwrap());
                self.append(&ch.to_string())
            }
            2 => self.copy(),
            3 => Action::Message(
                "Character Map Help".into(),
                concat!(
                    "Pick a font, then double-click a character or press Enter to add it. ",
                    "Copy sends the collected text to the clipboard. ",
                    "The arrow keys move through the grid."
                )
                .into(),
            ),
            _ => Action::None,
        }
    }

    fn key(&mut self, k: Key, m: Mods) -> Action {
        if let Some(n) = self.choosing {
            self.choosing = match k {
                Key::Escape => None,
                Key::Enter | Key::Space => {
                    self.font = n;
                    None
                }
                Key::Up => Some(n.saturating_sub(1)),
                Key::Down => Some((n + 1).min(FONTS.len() - 1)),
                _ => Some(n),
            };
            return Action::None;
        }
        match k {
            Key::Tab => {
                let order = [
                    Focus::Grid,
                    Focus::Field,
                    Focus::Button(1),
                    Focus::Button(2),
                    Focus::Button(3),
                    Focus::Button(0),
                    Focus::Fonts,
                ];
                let i = order.iter().position(|f| *f == self.focus).unwrap_or(0);
                self.focus = order[(i + if m.shift { order.len() - 1 } else { 1 }) % order.len()];
            }
            Key::F(1) => return self.button(3),
            Key::Escape => return Action::Close,
            Key::Char('c') if m.shortcut() => return self.copy(),
            Key::Char('x') if m.shortcut() && !self.text.is_empty() => {
                let copy = self.copy();
                if self.cursor.range().is_empty() {
                    self.cursor.select_all(&self.text);
                }
                self.append("");
                return copy;
            }
            Key::Char('v') if m.shortcut() => return Action::Paste,
            Key::Char('a') if m.shortcut() => {
                self.focus = Focus::Field;
                self.cursor.select_all(&self.text);
            }
            Key::Char('f') if m.alt => {
                self.focus = Focus::Fonts;
                self.choosing = Some(self.font);
            }
            Key::Char('s') if m.alt => return self.button(1),
            Key::Char('c') if m.alt => return self.copy(),
            Key::Char('a') if m.alt => self.focus = Focus::Field,
            Key::Space | Key::Enter if self.focus == Focus::Fonts => {
                self.choosing = Some(self.font)
            }
            Key::Space if self.focus == Focus::Grid => {}
            Key::Enter | Key::Space if self.focus != Focus::Field => {
                if let Focus::Button(i) = self.focus {
                    return self.button(i);
                }
                return self.button(1);
            }
            Key::Enter => return self.copy(),
            Key::Backspace | Key::Delete => {
                self.cursor.key(k, m, &mut self.text);
            }
            _ if self.focus == Focus::Field => {
                self.cursor.key(k, m, &mut self.text);
            }
            Key::Up | Key::Down if self.focus == Focus::Fonts => {
                self.font =
                    (self.font + if k == Key::Down { 1 } else { FONTS.len() - 1 }) % FONTS.len();
            }
            Key::Left => self.code = self.code.saturating_sub(1).max(FIRST),
            Key::Right => self.code = self.code.saturating_add(1),
            Key::Up if self.code >= FIRST + COLUMNS as u8 => self.code -= COLUMNS as u8,
            Key::Down if self.code <= 255 - COLUMNS as u8 => self.code += COLUMNS as u8,
            Key::Home => self.code = FIRST,
            Key::End => self.code = 255,
            _ => {}
        }
        Action::None
    }
}

impl App for Charmap {
    fn title(&self) -> String {
        "Character Map".into()
    }
    fn menus(&self) -> Vec<Menu> {
        vec![]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        let l = Layout::new(r);
        let (font, name) = FONTS[self.font];
        let normal = Font::NormalBold;
        c.fill(r, WHITE);
        c.label(r.x + 5, r.y + 10, "&Font:", normal, BLACK);
        c.frame(l.fonts, BLACK);
        let arrow = Rect::new(l.fonts.right() - 17, l.fonts.y + 1, 16, l.fonts.h - 2);
        c.fill(arrow, DARK);
        c.line(arrow.x, arrow.y, arrow.x, arrow.bottom() - 1, BLACK);
        let down = i32::from(self.choosing.is_some());
        if down == 0 {
            c.fill(Rect::new(arrow.x + 1, arrow.y, 14, 1), WHITE);
            c.fill(Rect::new(arrow.x + 1, arrow.y, 1, 16), WHITE);
        }
        c.fill(
            Rect::new(arrow.x + 2, arrow.y + 1, 12 + 2 * down, 14 + 2 * down),
            GRAY,
        );
        // 4PLANE/RC_HIGH/COMBO.BMP, 7 x 9 bottom-up 1bpp.
        static COMBO: Asset<&'static [u8]> = Asset::new(|p| p.bytes("control/COMBO.BMP"));
        for row in 0..9 {
            let mask = COMBO[62 + (8 - row) * 4];
            for col in 0..7 {
                if mask & (0x80 >> col) == 0 {
                    c.pixel(
                        arrow.x + 5 + col + down,
                        arrow.y + 4 + row as i32 + down,
                        BLACK,
                    );
                }
            }
        }
        let focus = active && self.focus == Focus::Fonts;
        let choice = Rect::new(l.fonts.x + 3, l.fonts.y + 3, l.fonts.w - 22, l.fonts.h - 6);
        draw_family(c, choice, name, font, focus);
        c.label(
            r.x + (r.w * 163 + 174) / 348,
            r.y + 11,
            "Ch&aracters to Copy:",
            normal,
            BLACK,
        );
        c.frame(l.field, BLACK);
        self.cursor.draw(
            c,
            l.field.inset(1),
            &self.text,
            font,
            active && self.focus == Focus::Field,
            now,
        );
        // DrawSymbolGrid, RecalcCharMap, DrawSymbolChars.
        for code in FIRST..=255 {
            let cell = l.cell(code);
            c.frame(cell, BLACK);
            c.push_clip(cell.inset(1));
            let dx = (cell.w - 1 - font.ansi_width(&[code])) / 2;
            let dy = (cell.h + 3 - font.height()) / 2 - 1;
            c.ansi(cell.x + dx, cell.y + dy, &[code], font, BLACK);
            c.pop_clip();
        }
        let cell = l.cell(self.code);
        if self.pressed == Some(Focus::Grid) {
            // MoveSymbolSel uses an overlaid, double-sized glyph while held.
            let (dx, dy) = (cell.w - 1, cell.h - 1);
            let zoom = Rect::new(
                cell.x - (dx + 4) / 2 - 1,
                cell.y - (dy + 4) / 2 - 1,
                2 * dx + 4,
                2 * dy + 4,
            );
            c.fill(zoom, WHITE);
            c.frame(zoom, BLACK);
            c.frame(zoom.inset(1), BLACK);
            let w = font.ansi_width(&[self.code]);
            let mut mask = Canvas::new(w.max(1), font.height());
            mask.clear(WHITE);
            mask.ansi(0, 0, &[self.code], font, BLACK);
            c.push_clip(zoom.inset(2));
            let (ox, oy) = (zoom.x + zoom.w / 2 - w, zoom.y + zoom.h / 2 - font.height());
            for y in 0..font.height() {
                for x in 0..w {
                    if mask.get_pixel(x, y) == Some(BLACK) {
                        c.fill(Rect::new(ox + x * 2, oy + y * 2, 2, 2), BLACK);
                    }
                }
            }
            c.pop_clip();
        } else {
            // DrawSymChOutline extends the selection by one pixel on each side.
            let inr = cell.inset(1);
            for y in [cell.y - 1, cell.bottom()] {
                c.fill(Rect::new(inr.x, y, inr.w, 1), BLACK);
            }
            for x in [cell.x - 1, cell.right()] {
                c.fill(Rect::new(x, inr.y, 1, inr.h), BLACK);
            }
            if active && self.focus == Focus::Grid {
                c.focus_rect(inr);
            }
        }
        for (i, b) in l.buttons.iter().enumerate() {
            c.button_with(
                *b,
                LABELS[i],
                ButtonStyle {
                    default: i == 1,
                    pressed: self.pressed == Some(Focus::Button(i)),
                    focused: active && self.focus == Focus::Button(i),
                    disabled: i == 2 && self.text.is_empty(),
                    ..Default::default()
                },
            );
        }
        self.status(c, r);
        if let Some(n) = self.choosing {
            for (i, &(font, name)) in FONTS.iter().enumerate() {
                let choice = l.choice(i);
                c.frame(choice, BLACK);
                draw_family(c, choice.inset(1), name, font, i == n);
            }
        }
    }

    fn cursor(&self, x: i32, y: i32) -> Cursor {
        if self.pressed == Some(Focus::Grid) && self.inside_grid {
            Cursor::Hidden
        } else if Layout::new(Rect::new(0, 0, 609, 192)).field.contains(x, y) {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }

    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        let l = Layout::new(Rect::new(0, 0, w, h));
        match e {
            Event::Blur => {
                self.choosing = None;
                self.pressed = None;
            }
            Event::Key(k, m) => return self.key(k, m),
            Event::Text(s) if self.choosing.is_none() => {
                if self.focus == Focus::Field {
                    return self.append(&s);
                }
                // CharGridWndProc WM_CHAR moves selection *and* appends.
                if self.focus == Focus::Grid && self.pressed != Some(Focus::Grid) {
                    for ch in s.chars() {
                        if let Some(code) = ansi_code(ch) {
                            self.code = code;
                            let response = self.button(1);
                            if !matches!(response, Action::None) {
                                return response;
                            }
                        }
                    }
                }
            }
            Event::Paste(s) => {
                self.focus = Focus::Field;
                return self.append(&s);
            }
            Event::Down(x, y, Mouse::Left, m, clicks) => {
                if self.choosing.take().is_some() {
                    if let Some(i) = (0..FONTS.len()).find(|&i| l.choice(i).contains(x, y)) {
                        self.font = i;
                    }
                } else if l.fonts.contains(x, y) {
                    self.focus = Focus::Fonts;
                    self.choosing = Some(self.font);
                } else if l.field.contains(x, y) {
                    self.focus = Focus::Field;
                    self.pressed = Some(Focus::Field);
                    if clicks >= 2 {
                        self.cursor.select_all(&self.text);
                    } else {
                        self.cursor.place(
                            &self.text,
                            FONTS[self.font].0,
                            l.field.inset(1),
                            x,
                            m.shift,
                        );
                    }
                } else if let Some(i) = l.buttons.iter().position(|b| b.contains(x, y)) {
                    if i == 2 && self.text.is_empty() {
                        return Action::None;
                    }
                    self.focus = Focus::Button(i);
                    self.pressed = Some(self.focus);
                } else if let Some(code) = l.hit(x, y) {
                    self.focus = Focus::Grid;
                    self.pressed = Some(self.focus);
                    self.code = code;
                    self.inside_grid = true;
                    if clicks >= 2 {
                        return self.button(1);
                    }
                }
            }
            Event::Move(x, y, _) => match self.pressed {
                Some(Focus::Grid) => {
                    self.inside_grid = l.grid.contains(x, y);
                    if let Some(code) = l.hit(x, y) {
                        self.code = code;
                    }
                }
                Some(Focus::Field) => {
                    self.cursor
                        .place(&self.text, FONTS[self.font].0, l.field.inset(1), x, true)
                }
                _ => {}
            },
            Event::Up(x, y, Mouse::Left, _) => {
                if let Some(Focus::Button(i)) = self.pressed.take()
                    && l.buttons[i].contains(x, y)
                {
                    return self.button(i);
                }
            }
            _ => {}
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cp1252_includes_smart_quotes_and_blanks() {
        assert_eq!(glyph(128), Some('€'));
        assert_eq!(glyph(146), Some('’'));
        assert_eq!(glyph(156), Some('œ'));
        assert_eq!(glyph(157), None);
        assert_eq!(glyph(159), Some('Ÿ'));
        assert_eq!(glyph(255), Some('ÿ'));
    }

    #[test]
    fn current_face_converts_ansi_selection_for_the_host_clipboard() {
        let mut map = Charmap::default();
        let font = |f| FONTS.iter().position(|v| v.0 == f).unwrap();
        assert_eq!(SYMBOL.chars().count(), 224);
        assert_eq!(WINGDINGS.chars().count(), 224);
        map.event(Event::Text("pA".into()), 609, 192);
        assert!(matches!(map.copy(),Action::Copy(s) if s=="πΑ"));
        map.font = font(Font::Arial);
        assert!(matches!(map.copy(),Action::Copy(s) if s=="pA"));
        map.cursor.set(1, false);
        map.cursor.set(2, true);
        map.font = font(Font::Wingdings);
        assert!(matches!(map.copy(),Action::Copy(s) if s=="✌"));
        map.cursor.select_all(&map.text);
        map.code = 129;
        map.button(1);
        assert!(matches!(map.copy(),Action::Copy(s) if s=="①"));
        let layout = Layout::new(Rect::new(0, 0, 609, 192));
        assert!(layout.choice(FONTS.len() - 1).bottom() <= 192);
    }

    #[test]
    fn every_cell_roundtrips_and_double_click_copies() {
        let mut m = Charmap {
            font: 0,
            ..Default::default()
        };
        let l = Layout::new(Rect::new(0, 0, 564, 206));
        for code in FIRST..=255 {
            let cell = l.cell(code);
            assert_eq!(l.hit(cell.x + cell.w / 2, cell.y + cell.h / 2), Some(code));
        }
        for code in [b'A', 233] {
            let cell = l.cell(code);
            m.event(
                Event::Down(cell.x + 3, cell.y + 3, Mouse::Left, Mods::default(), 2),
                564,
                206,
            );
        }
        assert!(matches!(m.copy(),Action::Copy(s) if s=="Aé"));
    }

    #[test]
    fn keyboard_changes_font_and_grid_selection() {
        let mut m = Charmap {
            code: b'A',
            font: 0,
            ..Default::default()
        };
        m.key(
            Key::Char('f'),
            Mods {
                alt: true,
                ..Mods::default()
            },
        );
        m.key(Key::Down, Mods::default());
        m.key(Key::Enter, Mods::default());
        assert_eq!(m.font, 1);
        m.key(Key::Tab, Mods::default());
        m.key(Key::Down, Mods::default());
        m.key(Key::Enter, Mods::default());
        assert_eq!(m.text, "a");
    }
}

#[test]
fn original_charmap_default_metrics() {
    let l = Layout::new(Rect::new(16, 54, 609, 192));
    assert_eq!(l.grid, Rect::new(29, 95, 513, 120));
    assert_eq!(l.buttons[0], Rect::new(553, 61, 67, 23));
    assert_eq!(l.field, Rect::new(419, 61, 116, 23));
    assert_eq!(l.fonts, Rect::new(65, 61, 219, 19));
    let mut map = Charmap::default();
    assert!(matches!(map.copy(), Action::None));
    map.event(Event::Text("p".into()), 609, 192);
    assert!(matches!(map.copy(),Action::Copy(text) if text=="π"));
}

#[test]
fn vga_charmap() {
    let map = Charmap::default();
    let mut c = Canvas::new(640, 480);
    let r = Rect::new(16, 54, 609, 192);
    map.draw(&mut c, r, true, 0);
    crate::pointer::draw_cursor(&mut c, 320, 240, Cursor::Arrow);
    super::compare_reference(&c, r, "char");
}
