//! APPS/WRITE/MESSAGES/USA/WRITE.DLG, SEARCH.C, DIAPARA.C and
//! the Windows 3.1 common font chooser. Coordinates are the VGA dialog
//! manager's rounded rectangles relative to Write's client area.
//! The editor controls, modal frame and title drag come from USER's
//! Notepad port so keyboard navigation and clipboard behavior agree.
use super::*;
use crate::notepad::dialogs::{Field, LABEL, Position, button, frame, label};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Find,
    Replace,
    Go,
    Indent,
    Tabs,
    Page,
    Fonts,
}
use Mode::*;
type Button = (&'static str, Rect);
const FAMILIES: &[&str] = &[
    "Arial",
    "Courier",
    "Courier New",
    "Fixedsys",
    "Modern",
    "MS Sans Serif",
    "MS Serif",
    "Roman",
    "Symbol",
    "Times New Roman",
];
const STYLES: &[&str] = &["Regular", "Bold", "Italic", "Bold Italic"];
const POINTS: &[&str] = &[
    "8", "9", "10", "11", "12", "14", "16", "18", "20", "22", "24", "26", "28", "36", "48", "72",
];
// FONTDLG.C CF_NOSIMULATIONS filters the default style list.
const FNAMES: [&[&str]; 3] = [FAMILIES, &["Regular", "Bold"], POINTS];

// SDK/COMMDLG/FONT.C DrawFamilyComboItem. LoadBitmaps maps the
// blue and magenta backgrounds onto COLOR_WINDOW and COLOR_HIGHLIGHT.
pub(crate) fn tt_symbol(c: &mut Canvas, x: i32, y: i32, selected: bool) {
    use crate::assets::Asset;
    static IMAGE: Asset<image::RgbImage> = Asset::new(|p| {
        image::load_from_memory_with_format(p.bytes("write/FONT.BMP"), image::ImageFormat::Bmp)
            .expect("COMMDLG TrueType indicator")
            .to_rgb8()
    });
    for row in 0..12 {
        for col in 0..20 {
            let rgb = IMAGE.get_pixel(col, row + if selected { 12 } else { 0 }).0;
            let color = match rgb {
                [0, 0, 0] => BLACK,
                [128, 128, 128] => DARK,
                _ => continue,
            };
            c.pixel(x + col as i32, y + row as i32, color)
        }
    }
}

struct Entry {
    field: Field,
    rect: Rect,
}
pub(super) struct Dialog {
    mode: Mode,
    pos: Position,
    focus: usize,
    entries: Vec<Entry>,
    checks: Vec<(Rect, bool, &'static str)>,
    buttons: Vec<Button>,
    title: &'static str,
    labels: Vec<(i32, i32, &'static str)>,
    scroll: [usize; 3],
    last_search: String,
}
pub(super) fn inches(twips: i32) -> String {
    format!("{:.2}\"", twips as f64 / 1440.)
}
pub(super) fn measure(s: &str, metric: bool) -> Option<i32> {
    let s = s.trim();
    let (amount, unit) = if let Some(value) = s.strip_suffix("cm") {
        (value, 1440. / 2.54)
    } else if let Some(value) = s.strip_suffix('"').or_else(|| s.strip_suffix("in")) {
        (value, 1440.)
    } else {
        (s, if metric { 1440. / 2.54 } else { 1440. })
    };
    let val = (amount.trim().parse::<f64>().ok()? * unit).round();
    (-31680.0..=31680.0).contains(&val).then_some(val as i32)
}

impl Dialog {
    pub(super) fn new(app: &Write, cmd: &str) -> Self {
        let (mode, title, r) = match cmd {
            "find" => (Find, "Find", Rect::new(48, 95, 423, 130)),
            "replace" => (Replace, "Replace", Rect::new(56, 48, 460, 159)),
            "goto" => (Go, "Go To", Rect::new(144, 78, 176, 94)),
            "indents" => (Indent, "Indents", Rect::new(48, 35, 273, 114)),
            "tabs" => (Tabs, "Tabs", Rect::new(40, 43, 497, 187)),
            "page" => (Page, "Page Layout", Rect::new(40, 25, 325, 208)),
            _ => (Fonts, "Font", Rect::new(16, 64, 472, 268)),
        };
        let mut d = Self {
            mode,
            title,
            pos: Position::default(),
            focus: 0,
            entries: Vec::new(),
            checks: Vec::new(),
            buttons: Vec::new(),
            labels: Vec::new(),
            scroll: [0; 3],
            last_search: String::new(),
        };
        d.pos.open(r);
        let mut field = |x, y, w, text: &str| {
            let mut f = Field::default();
            f.set_text(text);
            d.entries.push(Entry {
                field: f,
                rect: Rect::new(x, y, w, 20),
            })
        };
        let mut check = |x, y, w, value, text| d.checks.push((Rect::new(x, y, w, 14), value, text));
        let mut btn = |x, y, w, text| d.buttons.push((text, Rect::new(x, y, w, 23)));
        let pap = app.pap();
        let doc = &app.state.doc;
        match mode {
            Find => {
                d.labels = vec![(12, 37, "Fi&nd What:")];
                field(87, 35, 224, &app.find);
                check(12, 69, 171, app.whole, "Match &Whole Word Only");
                check(12, 95, 112, app.case, "Match &Case");
                btn(324, 32, 88, "&Find Next");
                btn(324, 61, 88, "Cancel");
            }
            Replace => {
                d.labels = vec![(12, 39, "Fi&nd What:"), (12, 66, "Re&place With:")];
                field(100, 35, 200, &app.find);
                field(100, 63, 200, &app.replacement);
                check(14, 102, 182, app.whole, "Match &Whole Word Only");
                check(14, 128, 105, app.case, "Match &Case");
                for (y, text) in [
                    (31, "&Find Next"),
                    (58, "&Replace"),
                    (86, "Replace &All"),
                    (113, "C&lose"),
                ] {
                    btn(310, y, 135, text)
                }
            }
            Go => {
                d.labels = vec![(14, 35, "&Page Number:")];
                field(126, 32, 37, &app.layout.line(app.state.cp).page.to_string());
                btn(14, 60, 70, "OK");
                btn(93, 60, 70, "Cancel");
            }
            Indent => {
                d.labels = vec![
                    (10, 35, "&Left Indent:"),
                    (10, 60, "&First Line:"),
                    (10, 84, "&Right Indent:"),
                ];
                for (y, value) in [(32, pap.left()), (57, pap.indent()), (81, pap.right())] {
                    field(103, y, 70, &inches(value))
                }
                btn(189, 37, 70, "OK");
                btn(189, 68, 70, "Cancel");
            }
            Tabs => {
                d.labels = vec![
                    (10, 35, "&Positions:"),
                    (10, 60, "&Decimal:"),
                    (10, 92, "&Positions:"),
                    (10, 117, "&Decimal:"),
                ];
                let stops: Vec<_> = pap.tabs().collect();
                for i in 0..12 {
                    let col = i % 6;
                    let row = i / 6;
                    let x = [84, 150, 217, 283, 350, 416][col];
                    let (t, decimal) = stops.get(i).copied().unwrap_or_default();
                    field(
                        x,
                        32 + 57 * row as i32,
                        67,
                        &if t == 0 { String::new() } else { inches(t) },
                    );
                    check(
                        [94, 161, 227, 294, 360, 427][col],
                        60 + 56 * row as i32,
                        31,
                        decimal,
                        ".",
                    );
                }
                btn(40, 146, 88, "OK");
                btn(163, 146, 88, "Cancel");
                btn(285, 146, 88, "Clear &All");
            }
            Page => {
                d.labels = vec![
                    (14, 35, "&Start Page Numbers At:"),
                    (14, 78, "Margins:"),
                    (26, 102, "&Left:"),
                    (154, 102, "&Right:"),
                    (26, 130, "&Top:"),
                    (154, 130, "&Bottom:"),
                    (14, 161, "Measurements:"),
                ];
                field(171, 32, 53, &doc.page_start().to_string());
                let (w, h) = doc.paper_size();
                for (x, y, value) in [
                    (66, 99, doc.left),
                    (210, 99, w - doc.left - doc.width),
                    (66, 126, doc.top),
                    (210, 126, h - doc.top - doc.height),
                ] {
                    field(x, y, 70, &inches(value))
                }
                check(26, 180, 54, true, "&inch");
                check(82, 180, 54, false, "&cm");
                btn(241, 32, 70, "OK");
                btn(241, 61, 70, "Cancel");
            }
            Fonts => {
                d.labels = vec![
                    (16, 29, "&Font:"),
                    (194, 29, "Font St&yle:"),
                    (318, 29, "&Size:"),
                ];
                let style = app.state.style;
                let family = &doc.fonts[style.font()].name;
                let size = (style.hps() as f32 / 2.).to_string();
                field(16, 45, 165, family);
                field(194, 45, 112, STYLES[usize::from(style.0[1] & 3)]);
                field(318, 45, 56, &size);
                d.scroll[0] = FAMILIES
                    .iter()
                    .position(|f| f.eq_ignore_ascii_case(family))
                    .unwrap_or(0)
                    .min(FAMILIES.len() - 5);
                d.scroll[2] = POINTS
                    .iter()
                    .position(|f| f == &size)
                    .unwrap_or(0)
                    .min(POINTS.len() - 5);
                btn(387, 34, 70, "OK");
                btn(387, 61, 70, "Cancel");
            }
        }
        d
    }
    fn text(&self, i: usize) -> &str {
        self.entries[i].field.text()
    }
    fn set_focus(&mut self, i: usize) {
        self.focus = i;
        if let Some(e) = self.entries.get_mut(i) {
            e.field.select_all()
        }
    }
    fn checks_start(&self) -> usize {
        self.entries.len()
    }
    fn buttons_start(&self) -> usize {
        self.entries.len() + self.checks.len()
    }
    fn enabled(&self, i: usize) -> bool {
        !matches!(self.mode, Find | Replace)
            || i + 1 == self.buttons.len()
            || !self.text(0).is_empty()
    }
    fn measure(&self, i: usize) -> Result<i32, &'static str> {
        measure(self.text(i), self.mode == Page && self.checks[1].1)
            .ok_or("Not a valid measurement.")
    }
    fn toggle(&mut self, i: usize) {
        if self.mode == Page {
            if self.checks[i].1 {
                return;
            }
            for e in &mut self.entries[1..] {
                if let Some(t) = measure(e.field.text(), i == 0) {
                    e.field.set_text(&if i == 1 {
                        format!("{:.2} cm", t as f64 * 2.54 / 1440.)
                    } else {
                        inches(t)
                    });
                }
            }
            self.checks[0].1 = i == 0;
            self.checks[1].1 = i == 1;
        } else {
            self.checks[i].1 = !self.checks[i].1
        }
    }
    pub(super) fn hit_field(&self, x: i32, y: i32) -> bool {
        let r = self.pos.rect();
        self.entries
            .iter()
            .any(|e| e.rect.contains(x - r.x, y - r.y))
    }
    pub(super) fn draw(&self, c: &mut Canvas, client: Rect, now: u64) {
        let r = self.pos.place(c, client);
        let (x, y) = (r.x, r.y);
        frame(c, r, self.title, true);
        for &(dx, dy, s) in &self.labels {
            label(c, x + dx, y + dy, s)
        }
        for (i, e) in self.entries.iter().enumerate() {
            e.field.draw(c, e.rect.offset(x, y), self.focus == i, now)
        }
        for (i, &(q, on, s)) in self.checks.iter().enumerate() {
            let (xx, yy) = (x + q.x, y + q.y);
            if self.mode == Page {
                radio(c, xx, yy, on)
            } else {
                c.frame(Rect::new(xx, yy, 13, 13), BLACK);
                if on {
                    c.line(xx + 2, yy + 2, xx + 10, yy + 10, BLACK);
                    c.line(xx + 2, yy + 10, xx + 10, yy + 2, BLACK)
                }
            }
            label(c, xx + 18, yy + 1, s);
            if self.focus == self.checks_start() + i {
                c.dotted(Rect::new(xx + 16, yy, LABEL.width(s) - 1, 15), BLACK)
            }
        }
        for (i, &(s, q)) in self.buttons.iter().enumerate() {
            let default = if self.focus >= self.buttons_start() {
                self.focus == self.buttons_start() + i
            } else {
                i == 0
            };
            button(
                c,
                q.offset(x, y),
                s,
                default && self.enabled(i),
                self.enabled(i),
                self.focus == self.buttons_start() + i,
            )
        }
        if self.mode == Fonts {
            self.draw_fonts(c, x, y)
        }
    }
}

fn radio(c: &mut Canvas, x: i32, y: i32, checked: bool) {
    for (row, inset) in [5, 3, 2, 1, 1, 0, 0, 0, 1, 1, 2, 3, 5]
        .into_iter()
        .enumerate()
    {
        let len = if inset >= 3 { 2 } else { 1 };
        c.fill(Rect::new(x + inset, y + row as i32, len, 1), BLACK);
        c.fill(
            Rect::new(x + 13 - inset - len, y + row as i32, len, 1),
            BLACK,
        );
        if checked && (3..=9).contains(&row) {
            let dx = [2, 1, 0, 0, 0, 1, 2][row - 3];
            c.fill(Rect::new(x + 3 + dx, y + row as i32, 7 - 2 * dx, 1), BLACK)
        }
    }
}

impl Dialog {
    fn font_list(i: usize) -> Rect {
        [
            Rect::new(24, 64, 157, 67),
            Rect::new(202, 64, 104, 67),
            Rect::new(326, 64, 48, 67),
        ][i]
    }
    fn pick_font(&mut self, i: usize, n: usize) {
        let choices = FNAMES[i];
        let at = n.min(choices.len() - 1);
        self.entries[i].field.set_text(choices[at]);
        self.focus = i;
        self.scroll[i] = self.scroll[i].min(at).max(at.saturating_sub(4));
    }
    fn step_font(&mut self, i: usize, amount: i32) {
        let choices = FNAMES[i];
        let current = choices
            .iter()
            .position(|s| s.eq_ignore_ascii_case(self.text(i)))
            .unwrap_or(0);
        self.pick_font(i, current.saturating_add_signed(amount as isize))
    }
    fn font_settings(&self) -> Result<(&str, u8, u8), &'static str> {
        let name = FAMILIES
            .iter()
            .find(|s| s.eq_ignore_ascii_case(self.text(0).trim()))
            .ok_or("Select a font from the list.")?;
        let style = STYLES
            .iter()
            .position(|s| s.eq_ignore_ascii_case(self.text(1).trim()))
            .ok_or("This font style is not available.")?;
        let size = self.text(2).trim().parse::<f32>().unwrap_or(0.);
        if !(4.0..=127.0).contains(&size) {
            return Err("Size must be between 4 and 127 points.");
        }
        Ok((name, style as u8, (2. * size).round() as u8))
    }
    fn draw_fonts(&self, c: &mut Canvas, x: i32, y: i32) {
        for (i, &options) in FNAMES.iter().enumerate() {
            let r = Self::font_list(i).offset(x, y);
            c.frame(r, BLACK);
            c.push_clip(Rect::new(r.x + 1, r.y + 1, r.w - 18, r.h - 2));
            for (row, &item) in options.iter().skip(self.scroll[i]).take(5).enumerate() {
                let yy = r.y + 1 + 13 * row as i32;
                let selected = item.eq_ignore_ascii_case(self.text(i));
                if selected {
                    c.fill(Rect::new(r.x + 1, yy, r.w - 18, 13), NAVY)
                }
                let color = if selected { WHITE } else { BLACK };
                if i == 0 && matches!(item, "Arial" | "Courier New" | "Times New Roman") {
                    super::tt_symbol(c, r.x + 1, yy, selected);
                }
                c.text(r.x + [21, 3, 2][i], yy, item, LABEL, color)
            }
            c.pop_clip();
            crate::notepad::scrollbar(
                c,
                Rect::new(r.right() - 17, r.y, 17, r.h),
                true,
                self.scroll[i],
                options.len().saturating_sub(5),
            );
        }
        let sample = Rect::new(x + 177, y + 147, 280, 74);
        c.frame(sample, BLACK);
        c.fill(Rect::new(x + 184, y + 144, 46, 9), WHITE);
        label(c, x + 186, y + 144, "Sample");
        if let Ok((name, style, size)) = self.font_settings() {
            let mut doc = Doc::default();
            let font = doc.face_index(name).unwrap_or(0);
            let mut chp = Chp::default();
            chp.apply(CharLook::Font(font, size));
            chp.0[1] |= style;
            let strike = Strike::select(&doc, chp);
            let text = "AaBbYyZz";
            let w = text.chars().map(|ch| strike.width(ch)).sum::<i32>();
            let mut left = sample.x + (sample.w - w) / 2;
            let baseline = sample.y + 2 + (sample.h + strike.ascent - strike.descent) / 2;
            c.push_clip(sample.inset(1));
            for ch in text.chars() {
                strike.draw(c, left, baseline, ch, BLACK);
                left += strike.width(ch)
            }
            c.pop_clip();
        }
        if matches!(self.text(0), "Arial" | "Courier New" | "Times New Roman") {
            label(
                c,
                x + 183,
                y + 226,
                "This is a TrueType font. This same font will be",
            );
            label(
                c,
                x + 196,
                y + 239,
                "used on both your printer and your screen.",
            );
        }
    }
}

impl Write {
    fn apply_dialog(&mut self, d: &Dialog) -> Result<(), String> {
        match d.mode {
            Go => {
                let page = d.text(0).trim().parse::<i32>().unwrap_or(-1);
                let line = self
                    .layout
                    .lines
                    .iter()
                    .find(|l| l.page == page)
                    .ok_or("Not a valid page number.")?;
                self.y = line.top;
                self.select(line.start, line.start);
            }
            Indent => {
                let (l, f, r) = (d.measure(0)?, d.measure(1)?, d.measure(2)?);
                if l < 0 || r < 0 || l + f < 0 || l + f.max(0) + r >= self.state.doc.width {
                    return Err("Indents are too large.".into());
                }
                self.apply_para(ParaLook::Indents(l, f, r));
            }
            Tabs => {
                let mut stops = Vec::new();
                for i in 0..12 {
                    if d.text(i).trim().is_empty() {
                        continue;
                    }
                    let pos = d.measure(i)?;
                    if pos <= 0 || pos > self.state.doc.width {
                        return Err("Not a valid tab stop.".into());
                    }
                    stops.push((pos, d.checks[i].1))
                }
                self.remember(Change::Formatting);
                for p in &mut self.state.doc.paras {
                    p.pap.apply(ParaLook::ClearTabs);
                    for &(pos, dec) in &stops {
                        p.pap.apply(ParaLook::Tab(0, pos, dec))
                    }
                }
                self.refresh();
            }
            Page => {
                let page = d
                    .text(0)
                    .trim()
                    .parse::<u16>()
                    .ok()
                    .filter(|p| (1..=32767).contains(p))
                    .ok_or("Not a valid page number.")?;
                let (l, r, t, b) = (d.measure(1)?, d.measure(2)?, d.measure(3)?, d.measure(4)?);
                let (w, h) = self.state.doc.paper_size();
                if [l, r, t, b].into_iter().any(|v| v < 0)
                    || !(120..=31680).contains(&(w - l - r))
                    || !(120..=31680).contains(&(h - t - b))
                {
                    return Err("Margins are too large.".into());
                }
                self.remember(Change::Formatting);
                self.state.doc.set_page(page, l, r, t, b);
                self.refresh();
            }
            Fonts => {
                let (name, bits, size) = d.font_settings()?;
                let range = self.selection();
                let face = self.state.doc.face_index(name)?;
                let set = |chp: &mut Chp| {
                    chp.apply(CharLook::Font(face, size));
                    chp.0[1] = (chp.0[1] & !3) | bits;
                };
                if !range.is_empty() {
                    self.remember(Change::Formatting);
                    for u in &mut self.state.doc.units[range] {
                        if u.picture == 0 {
                            set(&mut u.style)
                        }
                    }
                }
                set(&mut self.state.style);
                self.refresh();
            }
            Find | Replace => {}
        }
        Ok(())
    }

    fn dialog_button(&mut self, mut d: Dialog, i: usize) -> Action {
        if !d.enabled(i) {
            self.dialog = Some(d);
            return Action::None;
        }
        if matches!(d.buttons[i].0, "Cancel" | "C&lose") {
            return Action::None;
        }
        if d.mode == Tabs && i == 2 {
            for e in &mut d.entries {
                e.field.set_text("")
            }
            for item in &mut d.checks {
                item.1 = false
            }
            d.set_focus(0);
            self.dialog = Some(d);
            return Action::None;
        }
        if matches!(d.mode, Find | Replace) {
            let repeat = d.last_search == d.text(0)
                && self.whole == d.checks[0].1
                && self.case == d.checks[1].1;
            self.find = d.text(0).into();
            self.whole = d.checks[0].1;
            self.case = d.checks[1].1;
            if d.mode == Replace {
                self.replacement = d.text(1).into()
            }
            d.last_search = self.find.clone();
            let a = if i == 0 {
                self.find_next(repeat)
            } else {
                self.replace_match(i == 2)
            };
            self.dialog = Some(d);
            return a;
        }
        if let Err(e) = self.apply_dialog(&d) {
            self.dialog = Some(d);
            return self.fail(e);
        }
        Action::None
    }
}

fn mnemonic(s: &str) -> Option<char> {
    s.split_once('&')?
        .1
        .chars()
        .next()
        .map(|c| c.to_ascii_lowercase())
}
impl Write {
    pub(super) fn handle_dialog(&mut self, mut d: Dialog, e: Event) -> Action {
        if d.pos.drag(&e) {
            self.dialog = Some(d);
            return Action::None;
        }
        let r = d.pos.rect();
        let mut action = Action::None;
        let buttons = d.buttons_start();
        let checks = d.checks_start();
        let mut forward = false;
        match e {
            Event::Key(Key::Escape, _) => return Action::None,
            Event::Key(Key::Enter, _) => {
                let i = d.focus.saturating_sub(buttons);
                return self.dialog_button(d, i);
            }
            Event::Key(Key::Space, _) if d.focus >= checks => {
                if d.focus >= buttons {
                    let i = d.focus - buttons;
                    return self.dialog_button(d, i);
                }
                d.toggle(d.focus - checks)
            }
            Event::Key(Key::Tab, m) => {
                let n = buttons + d.buttons.len();
                let mut i = d.focus;
                loop {
                    i = (i + if m.shift { n - 1 } else { 1 }) % n;
                    if i < buttons || d.enabled(i - buttons) {
                        break;
                    }
                }
                d.set_focus(i)
            }
            Event::Key(Key::F(3), _) if matches!(d.mode, Find | Replace) => {
                return self.dialog_button(d, 0);
            }
            Event::Key(Key::Char(c), m) if m.alt => {
                let ch = c.to_ascii_lowercase();
                if let Some(i) = d.buttons.iter().position(|(s, _)| mnemonic(s) == Some(ch)) {
                    return self.dialog_button(d, i);
                }
                if let Some(i) = d
                    .checks
                    .iter()
                    .position(|(_, _, s)| mnemonic(s) == Some(ch))
                {
                    d.toggle(i);
                    d.set_focus(checks + i)
                } else if let Some(i) = d
                    .labels
                    .iter()
                    .filter(|(_, _, s)| mnemonic(s).is_some())
                    .position(|(_, _, s)| mnemonic(s) == Some(ch))
                {
                    d.set_focus(i.min(checks - 1))
                }
            }
            Event::Key(key @ (Key::Up | Key::Down), _) if d.mode == Fonts && d.focus < 3 => {
                d.step_font(d.focus, if key == Key::Up { -1 } else { 1 })
            }
            Event::Scroll(x, y, _, dy, _) if d.mode == Fonts => {
                if let Some(i) = (0..3).find(|&i| Dialog::font_list(i).contains(x - r.x, y - r.y)) {
                    d.scroll[i] = d.scroll[i]
                        .saturating_add_signed(-(dy as isize))
                        .min(FNAMES[i].len().saturating_sub(5))
                }
            }
            Event::Down(x, y, Mouse::Left, _, n) => {
                let (x, y) = (x - r.x, y - r.y);
                if Rect::new(5, 4, 20, 21).contains(x, y) {
                    return Action::None;
                }
                if let Some(i) = d.buttons.iter().position(|(_, q)| q.contains(x, y)) {
                    return self.dialog_button(d, i);
                }
                if let Some(i) = d.checks.iter().position(|(q, _, _)| q.contains(x, y)) {
                    d.set_focus(checks + i);
                    d.toggle(i)
                } else if let Some(i) = d.entries.iter().position(|e| e.rect.contains(x, y)) {
                    d.focus = i;
                    forward = true;
                } else if d.mode == Fonts {
                    for (i, options) in FNAMES.iter().enumerate() {
                        let q = Dialog::font_list(i);
                        if !q.contains(x, y) {
                            continue;
                        }
                        if x >= q.right() - 17 {
                            let delta = if y < q.y + q.h / 2 { -1 } else { 1 };
                            d.scroll[i] = d.scroll[i]
                                .saturating_add_signed(delta)
                                .min(options.len().saturating_sub(5));
                        } else {
                            let row = ((y - q.y - 1).max(0) / 13) as usize;
                            if d.scroll[i] + row < options.len() {
                                d.pick_font(i, d.scroll[i] + row);
                                if n >= 2 {
                                    return self.dialog_button(d, 0);
                                }
                            }
                        }
                    }
                }
            }
            _ => forward = true,
        }
        if forward && let Some(entry) = d.entries.get_mut(d.focus) {
            let limit = if matches!(d.mode, Find | Replace) {
                255
            } else {
                32
            };
            action = entry
                .field
                .event(&e, entry.rect.offset(r.x, r.y), limit, self.now)
        }
        self.dialog = Some(d);
        action
    }
}
