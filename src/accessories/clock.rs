//! Port of WIN31/APPS/CLOCK. GETTIME.ASM uses DOS interrupts, replaced here
//! by the host local wall clock. CLOCKDAT.ASM's fixed-point table intentionally
//! retains asymmetric 7999/8000 and 3999/4000 entries from the original.
mod font;
mod settings;
use super::local_time;
use crate::assets::Asset;
use crate::{api::*, gdi::*};
use ab_glyph::{Font as _, FontRef, ScaleFont, point};
use font::{FontDialog, Reply};
use time::{Date, Time};

// A scaled bitmap stays on the same pixel grid as a 1x character.
fn magnify(c: &mut Canvas, area: Rect, text: &str, font: Font, scale_limit: i32) {
    let (w, h) = (font.width(text), font.height());
    if w == 0 {
        return;
    }
    let scale = (area.w / w).min(area.h / h).clamp(1, scale_limit);
    let x = area.x + (area.w - w * scale) / 2;
    let y = area.y + (area.h - h * scale) / 2;
    let mut mask = Canvas::new(w, h);
    mask.clear(WHITE);
    mask.text(0, 0, text, font, BLACK);
    c.push_clip(area);
    for (i, pixel) in mask.pixels.iter().enumerate() {
        if *pixel == BLACK {
            let (col, row) = (i as i32 % w, i as i32 / w);
            c.fill(
                Rect::new(x + col * scale, y + row * scale, scale, scale),
                BLACK,
            );
        }
    }
    c.pop_clip();
}

const CIRCLE: [(i32, i32); 60] = [
    (0, -7999),
    (836, -7956),
    (1663, -7825),
    (2472, -7608),
    (3253, -7308),
    (3999, -6928),
    (4702, -6472),
    (5353, -5945),
    (5945, -5353),
    (6472, -4702),
    (6928, -4000),
    (7308, -3253),
    (7608, -2472),
    (7825, -1663),
    (7956, -836),
    (8000, 0),
    (7956, 836),
    (7825, 1663),
    (7608, 2472),
    (7308, 3253),
    (6928, 4000),
    (6472, 4702),
    (5945, 5353),
    (5353, 5945),
    (4702, 6472),
    (3999, 6928),
    (3253, 7308),
    (2472, 7608),
    (1663, 7825),
    (836, 7956),
    (0, 7999),
    (-836, 7956),
    (-1663, 7825),
    (-2472, 7608),
    (-3253, 7308),
    (-4000, 6928),
    (-4702, 6472),
    (-5353, 5945),
    (-5945, 5353),
    (-6472, 4702),
    (-6928, 3999),
    (-7308, 3253),
    (-7608, 2472),
    (-7825, 1663),
    (-7956, 836),
    (-7999, 0),
    (-7956, -836),
    (-7825, -1663),
    (-7608, -2472),
    (-7308, -3253),
    (-6928, -4000),
    (-6472, -4702),
    (-5945, -5353),
    (-5353, -5945),
    (-4702, -6472),
    (-3999, -6928),
    (-3253, -7308),
    (-2472, -7608),
    (-1663, -7825),
    (-836, -7956),
];

fn mul_div(n: i32, m: i32, d: i32) -> i32 {
    let p = n * m;
    (p + p.signum() * (d / 2)) / d
}

// ClockSize, CompClockDim and DrawFace. The logical screen is a square-pixel
// VGA device, regardless of the Mac's Retina backing scale.
struct Face {
    x: i32,
    y: i32,
    radius: i32,
    blob: i32,
}
impl Face {
    fn new(r: Rect) -> Self {
        let side = r.w.min(r.h);
        let blob = mul_div(25, side, 640).max(2);
        let radius = (side - 2 * (blob / 2) - 8) / 2;
        Self {
            x: r.x + (r.w - side) / 2 + blob / 2 + radius + 3,
            y: r.y + (r.h - side) / 2 + side / 2 - 1,
            radius,
            blob,
        }
    }
    fn point(&self, pos: usize, scale: i32) -> (i32, i32) {
        let (dx, dy) = CIRCLE[pos % 60];
        let radius = mul_div(self.radius, scale, 100);
        (
            self.x + mul_div(dx, radius, 8000),
            self.y + mul_div(dy, radius, 8000),
        )
    }
    fn draw(&self, c: &mut Canvas) {
        for i in 0..60 {
            let (x, y) = self.point(i, 100);
            if i % 5 != 0 {
                if self.blob > 2 {
                    c.fill(Rect::new(x, y, 2, 2), WHITE);
                    c.fill(Rect::new(x - 1, y - 1, 2, 2), DARK);
                    c.pixel(x, y, GRAY);
                }
            } else {
                let b = self.blob;
                let p = Rect::new(x - b / 2, y - b / 2, b, b);
                c.fill(p, TEAL);
                c.frame(p, BLACK);
                c.line(p.x, p.bottom() - 1, p.x, p.y, 0x00ffff);
                c.line(p.x, p.y, p.right() - 2, p.y, 0x00ffff);
            }
        }
    }
    // DrawFatHand: two opposing shoulders at right angles to the hand.
    fn fat_hand(&self, c: &mut Canvas, pos: usize, hour: bool) {
        let (width, length, tail) = if hour { (7, 65, 15) } else { (5, 80, 20) };
        let tip = self.point(pos, length);
        let back = self.point(pos + 30, tail);
        let (u, v) = self.point(pos + 15, width);
        for (x, y) in [(u, v), (2 * self.x - u, 2 * self.y - v)] {
            c.line_to(x, y, tip.0, tip.1, BLACK);
            c.line_to(x, y, back.0, back.1, BLACK);
        }
    }
    // DrawHand uses R2_NOT. Rebuild a fresh dial each frame instead of
    // inverting the previous second hand a second time to erase it.
    fn second_hand(&self, c: &mut Canvas, pos: usize) {
        let (end_x, end_y) = self.point(pos, 80);
        let dx = end_x - self.x;
        let dy = end_y - self.y;
        let steps = dx.abs().max(dy.abs());
        for i in 0..steps {
            let x = self.x + mul_div(dx, i, steps);
            let y = self.y + mul_div(dy, i, steps);
            if let Some(old) = c.get_pixel(x, y) {
                c.pixel(x, y, Rop3::DSTINVERT.apply(BLACK, BLACK, old));
            }
        }
    }
}

/// CLKINIT.C, ParseSavedFlags, starts in digital mode when CLOCK.INI is absent.
pub struct Clock {
    digital: bool,
    seconds: bool,
    date: bool,
    twenty_four: bool,
    no_title: bool,
    no_shadow: bool,
    topmost: bool,
    iconic: bool,
    placement: Option<(Rect, bool)>,
    profile: Option<settings::Profile>,
    font: Font,
    font_dialog: Option<FontDialog>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            digital: true,
            seconds: true,
            date: true,
            twenty_four: false,
            no_title: false,
            no_shadow: false,
            topmost: false,
            iconic: false,
            placement: None,
            profile: None,
            font: Font::Arial,
            font_dialog: None,
        }
    }
}

fn date_text(date: Date) -> String {
    format!(
        "{:02}/{:02}/{:02}",
        date.month() as u8,
        date.day(),
        date.year() % 100
    )
}

// SizeFont and PrintShadowText use the original US face outlines. Each
// subset needs only 16 glyphs from WIN31/CORE/FONTS/TRUETYPE.
struct Digits {
    font: Font,
    face: &'static FontRef<'static>,
}
impl Digits {
    fn new(font: Font) -> Option<Self> {
        fn face(bytes: &'static [u8]) -> FontRef<'static> {
            FontRef::try_from_slice(bytes).expect("checked clock font")
        }
        static ARIAL: Asset<FontRef<'static>> =
            Asset::new(|p| face(p.bytes("clock/arial-clock.ttf")));
        static COURIER: Asset<FontRef<'static>> =
            Asset::new(|p| face(p.bytes("clock/courier-new-clock.ttf")));
        static TIMES: Asset<FontRef<'static>> =
            Asset::new(|p| face(p.bytes("clock/times-clock.ttf")));
        let face = match font {
            Font::Arial => ARIAL.get(),
            Font::CourierNew => COURIER.get(),
            Font::Times => TIMES.get(),
            _ => return None,
        };
        Some(Self { font, face })
    }
    fn scale(&self, em: i32) -> f32 {
        em as f32 * self.face.height_unscaled() / self.face.units_per_em().unwrap_or(2048.)
    }
    // Use Win3.1's hinted strikes when available. Arbitrary resized clock
    // windows use the same outlines through a native Rust scan converter.
    fn strike(&self, em: i32) -> Option<Font> {
        match (self.font, em) {
            (Font::Arial, 13) => Some(Font::Arial13),
            (Font::Arial, 19) => Some(Font::Arial19),
            (Font::Arial, 20) => Some(Font::Arial20),
            (Font::Arial, 21) => Some(Font::Arial21),
            (Font::Arial, 27) => Some(Font::Arial27),
            (Font::Arial, 28) => Some(Font::Arial28),
            (Font::CourierNew, 18) => Some(Font::CourierNew18),
            (Font::CourierNew, 25) => Some(Font::CourierNew25),
            (Font::Times, 13) => Some(Font::Times13),
            (Font::Times, 15) => Some(Font::Times15),
            (Font::Times, 21) => Some(Font::Times21),
            (Font::Times, 29) => Some(Font::Times29),
            _ => None,
        }
    }
    fn height(&self, em: i32) -> i32 {
        self.strike(em)
            .map_or_else(|| self.scale(em).round() as i32, Font::height)
    }
    fn width(&self, s: &str, em: i32) -> i32 {
        if let Some(font) = self.strike(em) {
            return font.width(s);
        }
        let font = self.face.as_scaled(self.scale(em));
        s.chars()
            .map(|ch| font.h_advance(font.glyph_id(ch)).round() as i32)
            .sum()
    }
    fn print_shadow_text(&self, c: &mut Canvas, x: i32, y: i32, em: i32, s: &str, shadow: bool) {
        let f = self.face.as_scaled(self.scale(em));
        let layers: &[(i32, Color)] = if shadow {
            &[(-2, WHITE), (2, DARK), (0, GRAY)]
        } else {
            &[(0, BLACK)]
        };
        for &(offset, color) in layers {
            if let Some(font) = self.strike(em) {
                c.text(x + offset, y + offset, s, font, color);
                continue;
            }
            let mut cursor = x + offset;
            for ch in s.chars() {
                let mut glyph = f.scaled_glyph(ch);
                glyph.position = point(cursor as f32, (y + offset) as f32 + f.ascent().round());
                cursor += f.h_advance(glyph.id).round() as i32;
                if let Some(outline) = f.outline_glyph(glyph) {
                    let b = outline.px_bounds().min;
                    outline.draw(|x, y, cover| {
                        if cover >= 0.44 {
                            c.pixel(b.x as i32 + x as i32, b.y as i32 + y as i32, color);
                        }
                    });
                }
            }
        }
    }
}
impl Clock {
    // ConvTime in GETTIME.ASM represents midnight/noon as hour 0 on the dial,
    // hour 12 in digital mode, and derives AM/PM before reducing the hour.
    fn digits(&self, t: Time) -> String {
        let mut s = if self.twenty_four {
            format!("{:02}:{:02}", t.hour(), t.minute())
        } else {
            format!("{}:{:02}", (t.hour() + 11) % 12 + 1, t.minute())
        };
        if self.seconds {
            s.push_str(&format!(":{:02}", t.second()));
        }
        if !self.twenty_four {
            s.push_str(if t.hour() < 12 { " AM" } else { " PM" });
        }
        s
    }

    fn digital(&self, c: &mut Canvas, r: Rect, t: Time, date: Date) {
        let s = self.digits(t);
        let d = date_text(date);
        // FormatTimeStr reserves enough room for the widest AM/PM label.
        let mut pattern = if self.seconds { "88:88:88" } else { "88:88" }.to_owned();
        if !self.twenty_four {
            pattern.push_str(" MM");
        }
        let desired_width = (r.w * 7 / 8).max(1);
        let desired_height = ((if self.date { 3 } else { 7 }) * r.h / 8).max(3);
        let Some(digits) = Digits::new(self.font) else {
            let (font, date_font) = match self.font {
                Font::Courier if Font::Courier12.width(&pattern) <= desired_width => {
                    (Font::Courier12, Font::Courier10)
                }
                Font::Courier if Font::Courier10.width(&pattern) <= desired_width => {
                    (Font::Courier10, Font::Courier)
                }
                face => (face, face),
            };
            let factor = (desired_width / font.width(&pattern))
                .min(desired_height / font.height())
                .max(1);
            let date_scale = (factor * 3 / 4).max(1);
            let offset = if self.date {
                date_font.height() * date_scale / 2
            } else {
                0
            };
            magnify(c, r.offset(0, -offset), &s, font, factor);
            if self.date {
                magnify(
                    c,
                    r.offset(0, font.height() * factor / 2),
                    &d,
                    date_font,
                    date_scale,
                );
            }
            return;
        };
        let mut em =
            mul_div(1000, desired_width, digits.width(&pattern, 1000)).clamp(3, desired_height);
        while em > 3 && digits.width(&pattern, em) > desired_width {
            em -= 2;
        }
        let time_h = digits.height(em);
        let mut date_em =
            mul_div(1000, desired_width, digits.width(&d, 1000)).clamp(2, (em * 3 / 4).max(2));
        while date_em > 3 && digits.width(&d, date_em) >= desired_width {
            date_em -= 2;
        }
        let date_h = if self.date { digits.height(date_em) } else { 0 };
        let x = r.x + (r.w - digits.width(&pattern, em)) / 2;
        let y = r.y + (r.h - time_h - date_h) / 2;
        let digit = digits.width("8", em);
        let padding = if (1..10).contains(&(t.hour() % 12)) && !self.twenty_four {
            digit
        } else {
            0
        };
        let shadow = !self.no_shadow && digit + time_h >= 90;
        digits.print_shadow_text(c, x + padding, y, em, &s, shadow);
        if self.date {
            digits.print_shadow_text(
                c,
                r.x + (r.w - digits.width(&d, date_em)) / 2,
                y + time_h,
                date_em,
                &d,
                shadow,
            );
        }
    }

    fn analog(&self, c: &mut Canvas, r: Rect, t: Time) {
        let face = Face::new(r);
        if face.radius <= 0 {
            return;
        }
        face.draw(c);
        // ClockPaint advances the hour hand in five discrete steps per hour.
        face.fat_hand(c, usize::from((t.hour() % 12) * 5 + t.minute() / 12), true);
        face.fat_hand(c, usize::from(t.minute()), false);
        if self.seconds {
            face.second_hand(c, usize::from(t.second()));
        }
    }
}

impl App for Clock {
    fn title(&self) -> String {
        if self.date && !self.digital {
            format!("Clock - {}", date_text(local_time().date()))
        } else {
            "Clock".into()
        }
    }
    fn always_on_top(&self) -> bool {
        self.topmost
    }
    fn iconic(&self) -> bool {
        self.iconic
    }
    fn set_iconic(&mut self, value: bool) {
        self.iconic = value
    }
    fn placement(&self) -> Option<(Rect, bool)> {
        self.placement
    }
    fn save_placement(&mut self, r: Rect, maximized: bool) {
        if !r.is_empty() {
            self.placement = Some((r, maximized));
        }
    }
    fn frameless(&self) -> bool {
        self.no_title
    }
    fn menus(&self) -> Vec<Menu> {
        if self.no_title {
            return vec![];
        }
        vec![(
            "&Settings",
            vec![
                Item::new("&Analog", "analog").checked(!self.digital),
                Item::new("&Digital", "digital").checked(self.digital),
                Item::sep(),
                Item::new("Set &Font...", "font").enabled(self.digital),
                Item::sep(),
                Item::new("&No Title", "title").checked(self.no_title),
                Item::sep(),
                Item::new("&Seconds", "seconds").checked(self.seconds),
                Item::new("Da&te", "date").checked(self.date),
                Item::sep(),
                Item::new("A&bout Clock...", "about"),
            ],
        )]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, _active: bool, _ticks: u64) {
        let now = local_time();
        c.fill(r, GRAY);
        if self.digital {
            self.digital(c, r, now.time(), now.date());
        } else {
            self.analog(c, r, now.time());
        }
    }
    fn inactive_title(&self) -> bool {
        self.font_dialog.is_some()
    }
    fn overlay(&self, c: &mut Canvas, r: Rect, ticks: u64) {
        if let Some(dialog) = &self.font_dialog {
            dialog.draw(c, r, ticks);
        }
    }
    fn cursor(&self, x: i32, y: i32) -> Cursor {
        self.font_dialog
            .as_ref()
            .map_or(Cursor::Arrow, |dialog| dialog.cursor(x, y))
    }
    fn event(&mut self, e: Event, _w: i32, _h: i32) -> Action {
        if let Some(dialog) = &mut self.font_dialog {
            match dialog.event(e) {
                Reply::Continue(action) => return action,
                Reply::Accept(font) => self.font = font,
                Reply::Cancel => {}
            }
            self.font_dialog = None;
            return Action::None;
        }
        match e {
            Event::Down(_, _, Mouse::Left, _, 2)
            | Event::Key(Key::Escape, _)
            | Event::Command("title") => self.no_title = !self.no_title,
            Event::Key(Key::Space, _) => self.digital = !self.digital,
            Event::Command("analog") => self.digital = false,
            Event::Command("digital") => self.digital = true,
            Event::Command("clock_topmost") => self.topmost = !self.topmost,
            Event::Command("seconds") => self.seconds = !self.seconds,
            Event::Command("date") => self.date = !self.date,
            // A local shortcut for the regional time-format setting while
            // preserving CLOCK.RC's Settings menu and accelerators.
            Event::Key(Key::Char('h'), m) if m.ctrl => self.twenty_four = !self.twenty_four,
            Event::Command("24h") => self.twenty_four = !self.twenty_four,
            Event::Command("font") if self.digital => {
                self.font_dialog = Some(FontDialog::new(self.font))
            }
            Event::Command("about") => return Action::About,
            Event::Key(Key::Char('c'), m) if m.shortcut() => {
                return Action::Copy(self.digits(local_time().time()));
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
    fn conv_time_noon_midnight_and_military_time() {
        let mut clock = Clock::default();
        assert_eq!(clock.digits(Time::MIDNIGHT), "12:00:00 AM");
        let noon = Time::from_hms(12, 4, 59).unwrap();
        assert_eq!(clock.digits(noon), "12:04:59 PM");
        assert!(clock.digital && clock.date);
        clock.event(Event::Command("seconds"), 200, 180);
        clock.event(Event::Command("24h"), 200, 180);
        assert_eq!(clock.digits(Time::MIDNIGHT), "00:00");
        assert_eq!(clock.digits(noon), "12:04");
        clock.event(Event::Key(Key::Escape, Mods::default()), 200, 180);
        assert!(clock.frameless() && clock.menus().is_empty());
    }

    #[test]
    fn selecting_a_face_resizes_without_changing_the_clock_mode() {
        let mut clock = Clock::default();
        let mut canvas = Canvas::new(640, 480);
        for (name, face) in [
            ("Courier New", Font::CourierNew),
            ("Times New Roman", Font::Times),
            ("Arial", Font::Arial),
            ("Courier", Font::Courier),
        ] {
            clock.event(Event::Command("font"), 200, 180);
            clock.event(Event::Text(name.into()), 200, 180);
            clock.event(Event::Key(Key::Enter, Mods::default()), 200, 180);
            assert_eq!(clock.font, face);
            assert!(clock.digital && !clock.inactive_title());
            for (w, h) in [(124, 106), (200, 180), (611, 413)] {
                canvas.clear(GRAY);
                clock.digital(
                    &mut canvas,
                    Rect::new(0, 0, w, h),
                    Time::MIDNIGHT,
                    time::macros::date!(2026 - 12 - 28),
                );
                assert!(canvas.pixels.iter().any(|&color| color != GRAY));
            }
        }
        let last = clock.font;
        clock.event(Event::Command("font"), 200, 180);
        clock.event(Event::Text("Arial".into()), 200, 180);
        clock.event(Event::Key(Key::Escape, Mods::default()), 200, 180);
        assert!(!clock.no_title && clock.font == last);
    }

    #[test]
    fn draw_face_vga_default_geometry() {
        let mut c = Canvas::new(200, 180);
        let clock = Clock::default();
        let r = Rect::new(0, 0, 200, 180);
        c.clear(GRAY);
        clock.analog(&mut c, r, Time::from_hms(3, 0, 30).unwrap());
        let color = |x: usize, y: usize| c.pixels[y * 200 + x];
        assert_eq!(color(99, 6), TEAL);
        assert_eq!(color(99, 24), BLACK);
        assert_eq!(color(152, 89), BLACK);
        assert_eq!(color(99, 154), DARK);
    }

    #[test]
    fn clock_font_includes_every_character_in_template() {
        for font in [Font::Arial, Font::CourierNew, Font::Times] {
            let digits = Digits::new(font).unwrap();
            for ch in " AMPM:0123456789/".chars() {
                assert_ne!(digits.face.glyph_id(ch).0, 0);
            }
        }
    }
}

#[test]
fn vga_clock() {
    let clock = Clock::default();
    let mut c = Canvas::new(640, 480);
    let r = Rect::new(26, 64, 200, 180);
    c.clear(GRAY);
    clock.digital(
        &mut c,
        r,
        Time::from_hms(22, 27, 37).unwrap(),
        time::macros::date!(2026 - 12 - 28),
    );
    super::compare_reference(&c, r, "clock");
    c.clear(GRAY);
    clock.analog(&mut c, r, Time::from_hms(22, 29, 18).unwrap());
    super::compare_reference(&c, r, "clocka");
}
