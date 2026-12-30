//! CORE/SHELL/CONTROL/CPCOLOR.C. ColorDlg, InitColor, InitTuning, SaveScheme
//! and the 21-entry Xlat map from profile fields to Win16 COLOR_* indices.
//! CONTROL.SRC is the installer template. IDOK updates the app profile.
mod diagram;
mod mixer;
use super::{
    DEFAULT_COLORS, SETTINGS,
    dialog::Modal,
    widgets::{DropList, DropResult, combo, group, move_index},
};
use crate::{
    api::*,
    gdi::*,
    notepad::dialogs::{Field, LABEL, Position, button, frame, label},
};
use std::cell::RefCell;

const XLAT: [usize; 21] = [
    1, 12, 5, 8, 4, 7, 2, 3, 9, 10, 11, 6, 0, 15, 16, 18, 17, 13, 14, 19, 20,
];
const ELEMENTS: [(usize, &str); 21] = [
    (1, "Desktop"),
    (12, "Application Workspace"),
    (5, "Window Background"),
    (8, "Window Text"),
    (4, "Menu Bar"),
    (7, "Menu Text"),
    (2, "Active Title Bar"),
    (3, "Inactive Title Bar"),
    (9, "Active Title Bar Text"),
    (19, "Inactive Title Bar Text"),
    (10, "Active Border"),
    (11, "Inactive Border"),
    (6, "Window Frame"),
    (0, "Scroll Bars"),
    (15, "Button Face"),
    (16, "Button Shadow"),
    (18, "Button Text"),
    (20, "Button Highlight"),
    (17, "Disabled Text"),
    (13, "Highlight"),
    (14, "Highlighted Text"),
];
const SCHEMES: Rect = Rect::new(16, 47, 235, 19);
const ELEMENT: Rect = Rect::new(275, 44, 200, 20);
const SAVE: usize = 1;
const REMOVE: usize = 2;
const EXPAND: usize = 3;
const OK: usize = 4;
const CANCEL: usize = 5;
const HELP: usize = 6;
const SCREEN: usize = 7;
const BASIC: usize = 8;
const CUSTOM: usize = 9;
const MIX: usize = 10;
const BUTTONS: [(usize, Rect, &str); 7] = [
    (SAVE, Rect::new(16, 73, 112, 23), "S&ave Scheme"),
    (REMOVE, Rect::new(138, 73, 112, 23), "Re&move Scheme"),
    (EXPAND, Rect::new(12, 287, 242, 23), "Color &Palette >>"),
    (OK, Rect::new(12, 313, 70, 23), "OK"),
    (CANCEL, Rect::new(98, 313, 70, 23), "Cancel"),
    (HELP, Rect::new(184, 313, 70, 23), "&Help"),
    (
        MIX,
        Rect::new(275, 313, 245, 23),
        "&Define Custom Colors...",
    ),
];

pub(super) const BRAND: usize = 1;
pub(super) const BRAND_NAME: &str = "PlausibleOS Dark";

#[derive(Clone)]
pub(super) struct Presets {
    pub schemes: Vec<(String, [Color; 21])>,
    pub current: Option<usize>,
    pub custom: [Color; 16],
    pub has_brand: bool,
}
fn parse_scheme(rhs: &str) -> Option<[Color; 21]> {
    let mut scheme = DEFAULT_COLORS;
    for (value, index) in rhs.split(',').zip(XLAT) {
        let raw = Color::from_str_radix(value.trim(), 16).ok()?;
        let [red, green, blue, flags] = raw.to_le_bytes();
        scheme[index] = u32::from_be_bytes([flags, red, green, blue]);
    }
    Some(scheme)
}
pub(crate) fn check_schemes(text: &str) -> Result<(), String> {
    for (name, rhs) in text.lines().filter_map(|l| l.split_once('=')) {
        parse_scheme(rhs).ok_or_else(|| format!("bad color in {name}"))?;
    }
    Ok(())
}
impl Default for Presets {
    fn default() -> Self {
        let mut schemes = vec![("Windows Default".into(), DEFAULT_COLORS)];
        for line in crate::assets::text("control/SCHEMES.INI").lines() {
            if let Some((name, rhs)) = line.split_once('=') {
                let scheme = parse_scheme(rhs).expect("checked color scheme");
                schemes.push((name.to_owned(), scheme));
            }
        }
        Self {
            schemes,
            current: None,
            custom: [WHITE; 16],
            has_brand: false,
        }
    }
}

impl Presets {
    // Keep Windows Default at zero. Only interactive profiles and explicit
    // requests add the presentation choice to the original installer list.
    pub fn install_brand(&mut self) {
        if self.has_brand {
            return;
        }
        self.schemes
            .insert(BRAND, (self.brand_label(), DEFAULT_COLORS));
        if let Some(current) = &mut self.current
            && *current >= BRAND
        {
            *current += 1;
        }
        self.has_brand = true;
    }
    fn brand_label(&self) -> String {
        // A legacy profile may already have a user scheme by this name.
        let mut label = BRAND_NAME.to_owned();
        let mut suffix = 1;
        while self.schemes.iter().enumerate().any(|(i, (name, _))| {
            !(self.has_brand && i == BRAND) && name.eq_ignore_ascii_case(&label)
        }) {
            suffix += 1;
            label = format!("{BRAND_NAME} ({suffix})");
        }
        label
    }
    pub fn branded(&self) -> bool {
        self.has_brand && self.current == Some(BRAND)
    }
    fn editable(&self) -> Option<usize> {
        self.current.filter(|&i| i != 0 && !self.branded())
    }
}

thread_local! {
    pub(super) static PROFILE: RefCell<Presets>=RefCell::new(Presets::default());
}

fn swatch(i: usize) -> Rect {
    let (start, base) = if i < 48 { (95, 0) } else { (261, 48) };
    Rect::new(
        278 + (i % 8) as i32 * 29,
        start + ((i - base) / 8) as i32 * 22,
        24,
        17,
    )
}

enum Prompt {
    Save(Field, &'static str),
    Remove(usize),
    Help,
}

pub(super) struct ColorDialog {
    pos: Position,
    profile: Presets,
    colors: [Color; 21],
    expanded: bool,
    element: usize,
    basic: usize,
    custom: usize,
    focus: usize,
    held: Option<(usize, bool)>,
    list: Option<DropList>,
    prompt: Option<Prompt>,
    mixer: Option<mixer::Mixer>,
    time: u64,
    request: Option<Action>,
}

impl ColorDialog {
    pub fn new() -> Self {
        let mut pos = Position::default();
        pos.open(Rect::new(-2, -24, 274, 344));
        Self {
            pos,
            profile: PROFILE.with_borrow(Clone::clone),
            colors: SETTINGS.get().colors,
            expanded: false,
            element: 0,
            basic: 45,
            custom: 48,
            focus: 0,
            held: None,
            list: None,
            prompt: None,
            mixer: None,
            time: 0,
            request: None,
        }
    }
    fn enabled(&self, id: usize) -> bool {
        match id {
            SAVE | SCREEN | BASIC | CUSTOM | MIX => self.expanded,
            EXPAND => !self.expanded,
            REMOVE => self.profile.editable().is_some(),
            _ => true,
        }
    }
    fn toggle_list(&mut self) {
        let (r, count, selected) = if self.focus == SCREEN {
            (ELEMENT, ELEMENTS.len(), Some(self.element))
        } else {
            self.focus = 0;
            (SCHEMES, self.profile.schemes.len(), self.profile.current)
        };
        self.list = Some(DropList::new(r, count, selected, 5));
    }
    fn select(&mut self, index: usize) {
        if self.focus == SCREEN {
            self.element = index;
        } else {
            self.profile.current = Some(index);
            self.colors = self.profile.schemes[index].1;
        }
        self.sync_box();
    }

    fn current(&self) -> Color {
        self.colors[ELEMENTS[self.element].0]
    }

    // LoadResource(2, "OEMBIN") from the VGA driver. COLORTAB.BIN
    // contains 48 RGB triples stored in DWORDs after a WORD count.
    fn box_color(&self, i: usize) -> Color {
        if i >= 48 {
            return self.profile.custom[i - 48];
        }
        let bytes = crate::assets::current().bytes("control/COLORTAB.BIN");
        let k = 2 + 4 * i;
        u32::from_be_bytes([0, bytes[k], bytes[k + 1], bytes[k + 2]])
    }
    fn match_box(&self) -> Option<usize> {
        (0..64).find(|&i| self.box_color(i) == self.current())
    }
    fn sync_box(&mut self) {
        if let Some(i) = self.match_box() {
            if i < 48 {
                self.basic = i
            } else {
                self.custom = i
            }
        }
    }
    fn choose_box(&mut self, i: usize) {
        if i < 48 {
            self.basic = i;
            self.focus = BASIC
        } else {
            self.custom = i;
            self.focus = CUSTOM
        }
        let next = self.box_color(i);
        if self.profile.branded() && self.current() == next {
            return;
        }
        self.colors[ELEMENTS[self.element].0] = next;
        self.profile.current = self
            .profile
            .schemes
            .iter()
            .position(|(_, scheme)| *scheme == self.colors);
    }
    // ColorKeyDown moves focus without selecting the color. Space applies
    // the focused box. Basic and custom arrays each have their own bounds.
    fn color_key(&mut self, k: Key) {
        let (which, first, end) = if self.focus == BASIC {
            (&mut self.basic, 0, 47)
        } else {
            (&mut self.custom, 48, 63)
        };
        let i = *which;
        *which = match k {
            Key::Home => first,
            Key::End => end,
            Key::Left if !i.is_multiple_of(8) => i - 1,
            Key::Right if i % 8 != 7 => i + 1,
            Key::Up if i >= first + 8 => i - 8,
            Key::Down if i + 8 <= end => i + 8,
            _ => i,
        };
    }

    fn activate(&mut self, id: usize) -> bool {
        if !self.enabled(id) {
            return false;
        }
        match id {
            OK => {
                let mut settings = SETTINGS.get();
                settings.colors = self.colors;
                PROFILE.with_borrow_mut(|profile| *profile = self.profile.clone());
                SETTINGS.set(settings);
                self.request = Some(super::profile::save());
                return true;
            }
            CANCEL => return true,
            HELP => self.prompt = Some(Prompt::Help),
            EXPAND => {
                self.expanded = true;
                let mut r = self.pos.rect();
                r.w = 535;
                self.pos.open(r);
                self.focus = SCREEN;
                self.sync_box();
            }
            SAVE => {
                let mut field = Field::default();
                if let Some(i) = self.profile.editable() {
                    field.set_text(&self.profile.schemes[i].0);
                }
                self.prompt = Some(Prompt::Save(field, ""));
            }
            REMOVE => {
                if let Some(i) = self.profile.editable() {
                    self.prompt = Some(Prompt::Remove(i))
                }
            }
            BASIC => self.choose_box(self.basic),
            CUSTOM => self.choose_box(self.custom),
            MIX => self.mixer = Some(mixer::Mixer::new(self.current())),
            _ => self.toggle_list(),
        }
        false
    }

    fn prompt_rect(&self) -> Rect {
        let r = self.pos.rect();
        Rect::new(r.x + (r.w - 262) / 2, r.y + 92, 262, 149)
    }
    fn prompt_event(&mut self, e: Event) {
        let rect = self.prompt_rect();
        let at = |r: Rect| r.offset(rect.x, rect.y);
        let yes = matches!(e, Event::Key(Key::Enter, _))
            || matches!(e,Event::Down(x,y,Mouse::Left,..) if at(Rect::new(28,113,56,23)).contains(x,y));
        let cancel = matches!(e, Event::Key(Key::Escape, _))
            || matches!(e,Event::Down(x,y,Mouse::Left,..) if at(Rect::new(98,113,56,23)).contains(x,y));
        if cancel {
            self.prompt = None;
            return;
        }
        match &mut self.prompt {
            Some(Prompt::Save(field, msg)) if yes => {
                let name = field.text().trim();
                if name.is_empty()
                    || name.contains(['=', '[', ']'])
                    || name.eq_ignore_ascii_case("Windows Default")
                    || self.profile.has_brand
                        && name.eq_ignore_ascii_case(&self.profile.schemes[BRAND].0)
                {
                    *msg = "Specify a new name for the color scheme.";
                    return;
                }
                let list = &mut self.profile.schemes;
                let i = if let Some(i) = list.iter().position(|(n, _)| n.eq_ignore_ascii_case(name))
                {
                    list[i].1 = self.colors;
                    i
                } else {
                    list.push((name.to_owned(), self.colors));
                    list.len() - 1
                };
                self.profile.current = Some(i);
                self.prompt = None;
            }
            Some(Prompt::Save(field, msg)) => {
                if matches!(e,Event::Down(x,y,Mouse::Left,..) if at(Rect::new(168,113,56,23)).contains(x,y))
                {
                    *msg = "Use a unique name without =, [ or ].";
                } else {
                    self.request =
                        Some(field.event(&e, at(Rect::new(23, 79, 217, 23)), 32, self.time));
                }
            }
            Some(Prompt::Remove(index)) if yes => {
                self.profile.schemes.remove(*index);
                if self.profile.has_brand {
                    // Keep the synthetic name consistent with the next reload.
                    self.profile.schemes[BRAND].0 = self.profile.brand_label();
                }
                self.profile.current = None;
                self.focus = 0;
                self.prompt = None;
            }
            Some(Prompt::Help) if matches!(e, Event::Key(..) | Event::Down(..)) => {
                self.prompt = None
            }
            _ => {}
        }
    }
    fn draw_prompt(&self, c: &mut Canvas, client: Rect, prompt: &Prompt) {
        let r = self.prompt_rect().offset(client.x, client.y);
        let at = |rc: Rect| rc.offset(r.x, r.y);
        let title = match prompt {
            Prompt::Save(..) => "Save Scheme",
            Prompt::Remove(..) => "Remove Scheme",
            Prompt::Help => "Color Help",
        };
        frame(c, r, title, true);
        match prompt {
            Prompt::Save(field, message) => {
                c.center(
                    at(Rect::new(5, 32, 252, 14)),
                    "Save this color scheme as",
                    LABEL,
                    BLACK,
                );
                c.center(at(Rect::new(5, 54, 252, 14)), message, LABEL, BLACK);
                field.draw(c, at(Rect::new(23, 79, 217, 23)), true, self.time);
                button(
                    c,
                    at(Rect::new(168, 113, 56, 23)),
                    "&Help",
                    false,
                    true,
                    false,
                );
            }
            Prompt::Remove(i) => {
                label(c, r.x + 20, r.y + 36, "Remove this color scheme?");
                label(c, r.x + 20, r.y + 60, &self.profile.schemes[*i].0);
            }
            Prompt::Help => {
                for (j, line) in [
                    "Choose a scheme or open Color Palette.",
                    "Click a screen element in the sample,",
                    "then choose its color. Select OK to",
                    "save your PlausibleOS colors.",
                    "Press a key or click to return.",
                ]
                .iter()
                .enumerate()
                {
                    label(c, r.x + 13, r.y + 36 + j as i32 * 19, line);
                }
                return;
            }
        }
        button(c, at(Rect::new(28, 113, 56, 23)), "OK", true, true, false);
        button(
            c,
            at(Rect::new(98, 113, 56, 23)),
            "Cancel",
            false,
            true,
            false,
        );
    }
}

impl Modal for ColorDialog {
    fn take_request(&mut self) -> Action {
        self.request.take().unwrap_or(Action::None)
    }
    fn event(&mut self, e: Event) -> bool {
        if let Event::Tick(time) = e {
            self.time = time;
        }
        if self.prompt.is_some() {
            self.prompt_event(e);
            return false;
        }
        if let Some(mixer) = &mut self.mixer {
            match mixer.event(&e) {
                mixer::Result::Add(value) => {
                    self.profile.custom[self.custom - 48] = value;
                    self.custom = 48 + (self.custom - 48 + 1) % 16;
                }
                mixer::Result::Close => {
                    self.mixer = None;
                    self.focus = CUSTOM;
                }
                mixer::Result::Pending => {}
            }
            return false;
        }
        let r = self.pos.rect();
        if let Some(list) = &mut self.list {
            match list.event(&e, r) {
                DropResult::Cancel => self.list = None,
                DropResult::Select(i) => {
                    self.select(i);
                    self.list = None;
                }
                DropResult::Pending => {}
            }
            return false;
        }
        if self.pos.drag(&e) {
            return false;
        }
        match e {
            Event::Key(Key::Escape, _) => return true,
            Event::Key(Key::F(1), _) => return self.activate(HELP),
            Event::Key(Key::Tab, m) => loop {
                self.focus = (self.focus + if m.shift { 10 } else { 1 }) % 11;
                if self.enabled(self.focus) {
                    break;
                }
            },
            Event::Key(Key::Enter, _) => {
                let id = if matches!(self.focus, 0 | SCREEN | BASIC | CUSTOM) {
                    OK
                } else {
                    self.focus
                };
                return self.activate(id);
            }
            Event::Key(Key::Space, _) => return self.activate(self.focus),
            Event::Key(Key::F(4), _) | Event::Key(Key::Down, Mods { alt: true, .. }) => {
                self.toggle_list()
            }
            Event::Key(Key::Char(ch), m) if m.alt => match ch {
                'p' => return self.activate(EXPAND),
                'a' => return self.activate(SAVE),
                'm' => return self.activate(REMOVE),
                'd' => return self.activate(MIX),
                'e' if self.expanded => self.focus = SCREEN,
                'b' if self.expanded => self.focus = BASIC,
                'c' if self.expanded => self.focus = CUSTOM,
                's' => self.focus = 0,
                _ => {}
            },
            Event::Key(k, _)
                if matches!(
                    k,
                    Key::Home
                        | Key::End
                        | Key::Left
                        | Key::Right
                        | Key::Down
                        | Key::Up
                        | Key::PageUp
                        | Key::PageDown
                ) =>
            {
                match self.focus {
                    SCREEN => self.select(move_index(k, Some(self.element), ELEMENTS.len(), 5)),
                    BASIC | CUSTOM => self.color_key(k),
                    0 => self.select(move_index(
                        k,
                        self.profile.current,
                        self.profile.schemes.len(),
                        5,
                    )),
                    _ => {}
                }
            }
            Event::Text(s) if self.focus == 0 => {
                if let Some(ch) = s.chars().next() {
                    let len = self.profile.schemes.len();
                    let start = self.profile.current.map_or(0, |i| i + 1);
                    if let Some(i) = (0..len).map(|i| (i + start) % len).find(|&i| {
                        self.profile.schemes[i]
                            .0
                            .chars()
                            .next()
                            .is_some_and(|a| a.eq_ignore_ascii_case(&ch))
                    }) {
                        self.select(i);
                    }
                }
            }
            Event::Down(x, y, Mouse::Left, _, count) => {
                let (x, y) = (x - r.x, y - r.y);
                if count >= 2 && Rect::new(5, 4, 20, 20).contains(x, y) {
                    return true;
                }
                if SCHEMES.contains(x, y) || self.expanded && ELEMENT.contains(x, y) {
                    self.focus = if SCHEMES.contains(x, y) { 0 } else { SCREEN };
                    self.toggle_list();
                } else if let Some(&(id, ..)) = BUTTONS
                    .iter()
                    .find(|(id, b, _)| self.enabled(*id) && b.contains(x, y))
                {
                    self.held = Some((id, true));
                    self.focus = id;
                } else if self.expanded {
                    if let Some(i) = (0..64).find(|&i| swatch(i).contains(x, y)) {
                        self.choose_box(i);
                    } else if let Some(element) =
                        diagram::element_from_pt(x, y, ELEMENTS[self.element].0)
                    {
                        self.element = ELEMENTS.iter().position(|&(id, _)| id == element).unwrap();
                        self.sync_box();
                        self.focus = SCREEN;
                    }
                }
            }
            Event::Move(x, y, _) => {
                if let Some((id, _)) = self.held {
                    self.held = Some((
                        id,
                        BUTTONS
                            .iter()
                            .any(|&(i, b, _)| i == id && b.contains(x - r.x, y - r.y)),
                    ));
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                if let Some((id, _)) = self.held.take()
                    && BUTTONS
                        .iter()
                        .any(|&(i, b, _)| i == id && b.contains(x - r.x, y - r.y))
                {
                    return self.activate(id);
                }
            }
            Event::Blur => self.held = None,
            _ => {}
        }
        false
    }

    fn draw(&self, c: &mut Canvas, client: Rect) {
        let r = self.pos.place(c, client);
        let at = |b: Rect| b.offset(r.x, r.y);
        frame(c, r, "Color", self.prompt.is_none() && self.mixer.is_none());
        group(c, at(Rect::new(12, 33, 242, 66)), "Color &Schemes");
        let scheme = self
            .profile
            .current
            .map_or("", |i| self.profile.schemes[i].0.as_str());
        combo(c, at(SCHEMES), scheme, self.focus == 0, true);
        for (id, b, name) in BUTTONS {
            if id == MIX && !self.expanded {
                continue;
            }
            c.button_with(
                at(b),
                name,
                ButtonStyle {
                    default: id == OK && !self.expanded,
                    focused: self.focus == id && self.mixer.is_none(),
                    pressed: self.held == Some((id, true)),
                    disabled: !self.enabled(id) || (id == MIX && self.mixer.is_some()),
                    ..Default::default()
                },
            );
        }
        diagram::draw(c, r, &self.colors);
        // The sample reflects the staged scheme before OK, independently
        // of the scheme being used for the surrounding desktop. The final
        // presentation pass handles a dark sample on a dark desktop.
        let sample = at(Rect::new(12, 102, 242, 182));
        if !self.profile.branded() {
            c.preserve_rgb(sample);
        } else if !c.theming {
            for y in sample.y..sample.bottom() {
                for x in sample.x..sample.right() {
                    if let Some(px) = c.get_pixel(x, y) {
                        c.pixel(x, y, super::brand_color(px));
                    }
                }
            }
        }
        if self.expanded {
            label(c, r.x + 275, r.y + 27, "Screen &Element:");
            combo(
                c,
                at(ELEMENT),
                ELEMENTS[self.element].1,
                self.focus == SCREEN,
                false,
            );
            label(c, r.x + 275, r.y + 76, "&Basic Colors:");
            label(c, r.x + 275, r.y + 242, "&Custom Colors:");
            let selected = self.match_box();
            for i in 0..64 {
                let b = at(swatch(i));
                c.pattern_blt(
                    b,
                    &color_dither(self.box_color(i)),
                    (r.x + 5, r.y + 24),
                    Rop3::PATCOPY,
                );
                c.frame(b, BLACK);
                c.preserve_rgb(b.inset(1));
                if selected == Some(i) {
                    c.frame(b.inset(-1), BLACK)
                }
                if (self.focus == BASIC && self.basic == i)
                    || (self.focus == CUSTOM && self.custom == i)
                {
                    c.focus_rect_from(b.inset(-3), r.x + 5, r.y + 24)
                }
            }
        }
        if let Some(list) = &self.list {
            if self.focus == SCREEN {
                list.draw(c, r, |i| ELEMENTS[i].1)
            } else {
                list.draw(c, r, |i| self.profile.schemes[i].0.as_str())
            }
        }
        if let Some(prompt) = &self.prompt {
            self.draw_prompt(c, client, prompt)
        }
        if let Some(mixer) = &self.mixer {
            mixer.draw(c, client)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scheme_preview_and_swatches_keep_their_own_palette() {
        let mut d = ColorDialog::new();
        d.profile.install_brand();
        let client = Rect::new(26, 64, 422, 194);
        let mut c = Canvas::new(640, 480);
        d.select(BRAND);
        assert!(!d.enabled(REMOVE));
        d.draw(&mut c, client);
        let dialog = d.pos.rect().offset(client.x, client.y);
        let (x, y) = (dialog.x + 13, dialog.y + 103);
        assert_eq!(c.get_pixel(x, y), Some(super::super::brand_color(GRAY)));
        d.select(0);
        d.activate(EXPAND);
        c.theming = true;
        d.draw(&mut c, client);
        assert_eq!(super::super::brand_color(c.get_pixel(x, y).unwrap()), GRAY);
        let white = swatch(48).offset(dialog.x, dialog.y);
        assert_eq!(
            super::super::brand_color(c.get_pixel(white.x + 2, white.y + 2).unwrap()),
            WHITE
        );
        assert_eq!(
            super::super::brand_color(c.get_pixel(white.x, white.y).unwrap()),
            super::super::brand_color(BLACK)
        );
    }

    #[test]
    fn palette_focus_never_wraps() {
        let mut d = ColorDialog::new();
        d.activate(EXPAND);
        d.focus = BASIC;
        d.color_key(Key::End);
        d.color_key(Key::Right);
        assert_eq!(d.basic, 47);
        d.color_key(Key::Down);
        assert_eq!(d.basic, 47);
        d.color_key(Key::Home);
        d.color_key(Key::Left);
        assert_eq!(d.basic, 0);
        d.focus = CUSTOM;
        d.color_key(Key::Up);
        assert_eq!(d.custom, 48);
    }
    #[test]
    fn vga_defaults_and_colorref_translation() {
        let mut d = ColorDialog::new();
        assert_eq!(d.profile.schemes.len(), 23);
        assert_eq!(d.box_color(45), DEFAULT_COLORS[1]);
        assert_eq!(d.box_color(9), 0xffff80);
        let hotdog = d
            .profile
            .schemes
            .iter()
            .position(|(name, _)| name == "Hotdog Stand")
            .unwrap();
        d.select(hotdog);
        assert_eq!(d.colors[1], 0xffff00);
        assert_eq!(d.colors[5], 0xff0000);
        assert_eq!(d.colors[9], WHITE);
        assert!(d.activate(CANCEL));
        assert_eq!(crate::control::system_color(1), GRAY);
    }

    #[test]
    fn scheme_apply_and_restore_changes_shared_colors() {
        let old = SETTINGS.get();
        let profile = PROFILE.with_borrow(Clone::clone);
        let mut d = ColorDialog::new();
        d.event(Event::Text("h".into()));
        assert_eq!(
            d.profile.schemes[d.profile.current.unwrap()].0,
            "Hotdog Stand"
        );
        assert!(d.event(Event::Key(Key::Enter, Mods::default())));
        assert_eq!(crate::control::system_color(1), 0xffff00);
        assert_eq!(crate::control::system_color(2), BLACK);
        let mut d = ColorDialog::new();
        d.event(Event::Key(Key::Home, Mods::default()));
        d.event(Event::Key(Key::Enter, Mods::default()));
        assert_eq!(SETTINGS.get().colors, DEFAULT_COLORS);
        PROFILE.with_borrow_mut(|p| *p = profile);
        SETTINGS.set(old);
    }
}
