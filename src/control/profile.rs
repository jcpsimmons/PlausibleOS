//! CONTROL.SRC sections and the USER/CONTROL profile calls used in
//! CPMOUSE.C, CPOTHER.C, CPCOLOR.C and SND.C. The installed resources
//! supply defaults. This UTF-8 profile belongs solely to PlausibleOS.
//! No filesystem paths in the profile are interpreted as wallpaper.
use super::{
    DEFAULT_COLORS, SETTINGS, Settings,
    color::{self, Presets},
    desktop::{self, Patterns, Wallpaper},
};
use crate::{
    api::Action,
    gdi::Color,
    kernel::{read_file, write_file},
};
use std::{cell::RefCell, collections::HashSet, fmt::Write, path::PathBuf, str::Lines};

const HEADER: &str = "; PlausibleOS Control Panel 1";
const LIMIT: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 1024;

struct File {
    path: PathBuf,
    loaded: Option<String>,
}

thread_local! {
    static FILE:RefCell<Option<File>>=const {RefCell::new(None)};
}

/// Called by the interactive desktop before it creates windows. Tests and
/// headless desktops use in-memory defaults unless they opt into a path.
/// Reject a malformed or unreadable file as a whole and leave it untouched.
pub fn load_settings(path: PathBuf) {
    // Replace all three tables together, including on a second invocation.
    FILE.replace(None);
    SETTINGS.set(Settings::DEFAULT);
    desktop::PROFILE.replace(desktop::Profile::default());
    color::PROFILE.replace(Presets::default());
    let loaded = match crate::platform::fs::exists(&path) {
        Ok(false) => {
            super::use_brand();
            None
        }
        Ok(true) => {
            let Some(text) = read_file(&path, LIMIT)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
            else {
                return;
            };
            let Some((settings, desktop, presets)) = parse(&text) else {
                return;
            };
            SETTINGS.set(settings);
            desktop::PROFILE.replace(desktop);
            color::PROFILE.replace(presets);
            Some(text)
        }
        Err(_) => return,
    };
    FILE.replace(Some(File { path, loaded }));
}

/// IDOK is the only write boundary, never a redraw, shutdown, or Cancel.
/// Preserve an existing file if a different session changed it underneath us.
pub(super) fn save() -> Action {
    FILE.with_borrow_mut(|slot| {
        let Some(file) = slot else {
            return Action::None;
        };
        match file.store() {
            Ok(()) => Action::None,
            Err(error) => Action::Message(
                "Control Panel".into(),
                format!("Changes apply to this session only.\nCould not save settings.\n{error}"),
            ),
        }
    })
}

impl File {
    fn store(&mut self) -> Result<(), String> {
        let next = encode()?;
        if self.loaded.as_ref() == Some(&next) {
            return Ok(());
        }
        match &self.loaded {
            None if crate::platform::fs::exists(&self.path).unwrap_or(true) => {
                return Err("Settings already exist.".into());
            }
            Some(last) if read_file(&self.path, LIMIT)? != last.as_bytes() => {
                return Err("Settings changed in another session.".into());
            }
            _ => {}
        }
        if let Some(parent) = self.path.parent() {
            crate::platform::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        write_file(&self.path, next.as_bytes())?;
        self.loaded = Some(next);
        Ok(())
    }
}

fn encode() -> Result<String, String> {
    let s = SETTINGS.get();
    let mut text = format!(
        "{HEADER}\n[Windows]\nBeep={}\nSwapMouseButtons={}\nDoubleClickSpeed={}\n",
        s.sound as u8, s.swap as u8, s.interval
    );
    let _ = writeln!(
        text,
        "[Desktop]\nIconSpacing={}\nIconTitleWrap={}\nGridGranularity={}\nCursorBlinkRate={}\nScreenSaveDelay={}\nScreenSaver={}\nTileWallpaper={}",
        s.spacing,
        s.wrap_titles as u8,
        s.grid,
        s.blink.unwrap_or(0),
        s.timeout,
        s.saver.name(),
        s.tile as u8
    );
    desktop::PROFILE.with_borrow(|profile| {
        let _ = writeln!(
            text,
            "Wallpaper={}\nPattern={}",
            profile.wall.installed_name(),
            profile.patterns.name()
        );
        let _ = writeln!(
            text,
            "PatternBits={:016X}\n[Patterns]",
            u64::from_be_bytes(s.pattern)
        );
        for (name, bits) in &profile.patterns.items {
            let _ = writeln!(text, "Pattern={name}\t{:016X}", u64::from_be_bytes(*bits));
        }
    });
    color::PROFILE.with_borrow(|profile| {
        let current = profile
            .current
            .map_or("", |i| profile.schemes[i].0.as_str());
        let _ = writeln!(text, "[Colors]\nCurrent={current}");
        fn colors(text: &mut String, values: &[Color]) {
            for color in values {
                let _ = write!(text, "{color:08X}");
            }
            text.push('\n');
        }
        text.push_str("Active=");
        colors(&mut text, &s.colors);
        text.push_str("Custom=");
        colors(&mut text, &profile.custom);
        text.push_str("[Color Schemes]\n");
        for (i, (name, scheme)) in profile.schemes.iter().enumerate() {
            // The extra presentation choice is not a second copy of the
            // Win16 default scheme. Only the Current field refers to it.
            if profile.has_brand && i == color::BRAND {
                continue;
            }
            let _ = write!(text, "Scheme={name}\t");
            colors(&mut text, scheme);
        }
    });
    text.push_str("[End]\n");
    if text.len() > LIMIT
        || desktop::PROFILE.with_borrow(|p| !valid_table(&p.patterns.items, 0))
        || color::PROFILE.with_borrow(|p| !valid_table(&p.schemes, usize::from(p.has_brand)))
    {
        return Err("Check the number and names of saved patterns and color schemes.".into());
    }
    Ok(text)
}

fn value<'a>(lines: &mut Lines<'a>, key: &str) -> Option<&'a str> {
    lines.next()?.strip_prefix(key)
}
fn flag(s: &str) -> Option<bool> {
    match s {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}
fn number(s: &str, min: i32, max: i32) -> Option<i32> {
    s.parse().ok().filter(|n| (min..=max).contains(n))
}
fn pattern(s: &str) -> Option<[u8; 8]> {
    (s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit())).then_some(())?;
    Some(u64::from_str_radix(s, 16).ok()?.to_be_bytes())
}
fn colors<const N: usize>(s: &str) -> Option<[Color; N]> {
    if s.len() != N * 8 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0; N];
    for (i, c) in out.iter_mut().enumerate() {
        *c = Color::from_str_radix(&s[i * 8..i * 8 + 8], 16).ok()?;
        // The VGA driver's light gray dither carries the 0x10 flag.
        if *c > 0xffffff && *c != 0x10e0e0e0 {
            return None;
        }
    }
    Some(out)
}

type Table<T> = (Vec<(String, T)>, Option<usize>);
fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && !name.chars().any(char::is_control) && name.len() <= 4096
}
fn valid_table<T>(items: &[(String, T)], unsaved: usize) -> bool {
    items.len() <= MAX_ENTRIES + unsaved && items.iter().all(|(name, _)| valid_name(name))
}
fn table<T>(
    lines: &mut Lines<'_>,
    prefix: &str,
    end: &str,
    current: &str,
    parse: fn(&str) -> Option<T>,
) -> Option<Table<T>> {
    let mut seen = HashSet::new();
    let mut values = Vec::new();
    let mut selected = None;
    loop {
        let line = lines.next()?;
        if line == end {
            break;
        }
        let (name, data) = line.strip_prefix(prefix)?.split_once('\t')?;
        if values.len() >= MAX_ENTRIES
            || !valid_name(name)
            || !seen.insert(name.to_ascii_lowercase())
        {
            return None;
        }
        if current == name {
            selected = Some(values.len());
        }
        values.push((name.to_owned(), parse(data)?));
    }
    if !current.is_empty() && selected.is_none() {
        return None;
    }
    Some((values, selected))
}

fn parse(s: &str) -> Option<(Settings, desktop::Profile, Presets)> {
    let mut lines = s.lines();
    if lines.next()? != HEADER || lines.next()? != "[Windows]" {
        return None;
    }
    let sound = flag(value(&mut lines, "Beep=")?)?;
    let swap = flag(value(&mut lines, "SwapMouseButtons=")?)?;
    let interval = number(value(&mut lines, "DoubleClickSpeed=")?, 100, 900)? as u64;
    if lines.next()? != "[Desktop]" {
        return None;
    }
    let spacing = number(value(&mut lines, "IconSpacing=")?, 32, 512)?;
    let wrap_titles = flag(value(&mut lines, "IconTitleWrap=")?)?;
    let grid = number(value(&mut lines, "GridGranularity=")?, 0, 49)?;
    let blink = match value(&mut lines, "CursorBlinkRate=")? {
        "0" => None,
        s => Some(number(s, 200, 1200)? as u64),
    };
    let timeout = number(value(&mut lines, "ScreenSaveDelay=")?, 1, 99)?;
    let next = lines.next()?;
    let (saver, tile_line) = if let Some(name) = next.strip_prefix("ScreenSaver=") {
        (super::Saver::from_name(name)?, lines.next()?)
    } else {
        (super::Saver::None, next)
    };
    let tile = flag(tile_line.strip_prefix("TileWallpaper=")?)?;
    let name = value(&mut lines, "Wallpaper=")?;
    let selected = value(&mut lines, "Pattern=")?;
    let bits = pattern(value(&mut lines, "PatternBits=")?)?;
    if lines.next()? != "[Patterns]" {
        return None;
    }
    let (items, current) = table(&mut lines, "Pattern=", "[Colors]", selected, pattern)?;
    if items.first()? != &("(None)".to_owned(), [0; 8]) {
        return None;
    }
    let patterns = Patterns { items, current };
    let selected = value(&mut lines, "Current=")?;
    let active = colors(value(&mut lines, "Active=")?)?;
    let custom = colors(value(&mut lines, "Custom=")?)?;
    if lines.next()? != "[Color Schemes]" {
        return None;
    }
    let (schemes, _) = table(&mut lines, "Scheme=", "[End]", "", colors::<21>)?;
    if lines.next().is_some() || schemes.first()? != &("Windows Default".to_owned(), DEFAULT_COLORS)
    {
        return None;
    }
    let mut presets = Presets {
        schemes,
        current: None,
        custom,
        has_brand: false,
    };
    presets.install_brand();
    if !selected.is_empty() {
        presets.current = Some(presets.schemes.iter().position(|(n, _)| n == selected)?);
    }
    if presets.branded() && active != DEFAULT_COLORS {
        return None;
    }
    // A wallpaper from another asset pack is not damage. Start without one.
    let wall = match Wallpaper::installed(name) {
        Some(wall) => wall,
        None if Wallpaper::plausible(name) => Wallpaper::default(),
        None => return None,
    };
    let settings = Settings {
        sound,
        swap,
        interval,
        colors: active,
        pattern: bits,
        spacing,
        wrap_titles,
        grid,
        blink,
        tile,
        timeout,
        saver,
    };
    Some((settings, desktop::Profile { patterns, wall }, presets))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        api::{App, Event, Key, Mods},
        control::{self, Control},
        gdi::{Canvas, GRAY},
    };
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            // Concurrent tests can observe the same wall-clock tick. Allocate
            // disjoint names and never adopt a directory left by an old run.
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir()
                    .join(format!("plausible-control-{}-{n}", std::process::id()));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => panic!("Unable to isolate Control Panel profile test: {e}"),
                }
            }
        }
        fn profile(&self) -> PathBuf {
            self.0.join("PlausibleOS/CONTROL.INI")
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            FILE.replace(None);
            SETTINGS.set(Settings::DEFAULT);
            desktop::PROFILE.replace(desktop::Profile::default());
            color::PROFILE.replace(Presets::default());
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn key(k: Key) -> Event {
        Event::Key(k, Mods::default())
    }
    fn alt(ch: char) -> Event {
        Event::Key(
            Key::Char(ch),
            Mods {
                alt: true,
                ..Mods::default()
            },
        )
    }
    fn applet(cmd: &'static str, events: impl IntoIterator<Item = Event>) {
        let mut panel = Control::default();
        panel.event(Event::Command(cmd), 422, 194);
        for e in events {
            if let Action::Message(_, error) = panel.event(e, 422, 194) {
                panic!("{error}")
            }
        }
        assert!(!panel.inactive_title());
    }

    #[test]
    fn fresh_profile_uses_dark_until_a_scheme_is_committed() {
        let temp = Temp::new();
        let path = temp.profile();
        load_settings(path.clone());
        assert!(control::brand_active());
        assert!(control::brand_wallpaper());
        assert!(!path.exists());
        applet("Color", [key(Key::Home), key(Key::Escape)]);
        assert!(control::brand_active());
        assert!(!path.exists());
        applet("Color", [key(Key::Home), key(Key::Enter)]);
        assert!(!control::brand_active());
        assert!(!control::brand_wallpaper());
        let classic = fs::read_to_string(&path).unwrap();
        assert!(classic.contains("Current=Windows Default\n"));
        load_settings(path.clone());
        assert!(!control::brand_active());
        applet("Color", [key(Key::Down), key(Key::Enter)]);
        assert!(control::brand_active());
        let dark = fs::read_to_string(&path).unwrap();
        assert!(dark.contains("Current=PlausibleOS Dark\n"));
        assert!(!dark.contains("Scheme=PlausibleOS Dark\t"));
        load_settings(path.clone());
        assert!(control::brand_active());
        assert_eq!(encode().unwrap(), dark);
        applet("Desktop", [Event::Text("b".into()), key(Key::Enter)]);
        assert!(control::brand_active());
        assert!(!control::brand_wallpaper());
        load_settings(path.clone());
        assert!(!control::brand_wallpaper());
        applet("Desktop", [key(Key::Home), key(Key::Enter)]);
        assert!(control::brand_wallpaper());
        applet("Desktop", [alt('f'), key(Key::Down), key(Key::Enter)]);
        assert!(!control::brand_wallpaper());
        load_settings(path);
        assert!(control::brand_active());
        assert!(!control::brand_wallpaper());
    }

    #[test]
    fn existing_custom_scheme_keeps_its_name_and_colors() {
        let temp = Temp::new();
        let path = temp.profile();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // A profile from before the presentation scheme existed may
        // already have a custom scheme called PlausibleOS Dark.
        let mut custom = DEFAULT_COLORS;
        custom[1] = 0x2e4080;
        let mut old = Presets::default();
        old.current = Some(old.schemes.len());
        old.schemes.push((color::BRAND_NAME.to_string(), custom));
        color::PROFILE.replace(old);
        SETTINGS.set(Settings {
            colors: custom,
            ..Settings::DEFAULT
        });
        let old = encode().unwrap();
        fs::write(&path, &old).unwrap();
        load_settings(path.clone());
        assert!(!control::brand_active());
        assert_eq!(SETTINGS.get().colors, custom);
        assert_eq!(encode().unwrap(), old);
        applet("Color", [key(Key::Home), key(Key::Down), key(Key::Enter)]);
        load_settings(path.clone());
        assert!(control::brand_active());
        applet("Color", [key(Key::End), key(Key::Enter)]);
        load_settings(path.clone());
        assert!(!control::brand_active());
        assert_eq!(SETTINGS.get().colors, custom);
        applet(
            "Color",
            [
                alt('m'),
                key(Key::Enter),
                key(Key::Home),
                key(Key::Down),
                key(Key::Enter),
            ],
        );
        assert!(control::brand_active());
        load_settings(path);
        assert!(control::brand_active());
        assert!(encode().unwrap().contains("Current=PlausibleOS Dark\n"));
    }

    #[test]
    fn ok_restores_janus_colors_patterns_and_active_parameters() {
        let temp = Temp::new();
        let path = temp.profile();
        load_settings(path.clone());
        assert!(!path.exists());
        applet("Desktop", [alt('f'), key(Key::End), key(Key::Escape)]);
        assert!(!path.exists(), "cancel must not create a settings file");
        applet(
            "Desktop",
            [
                alt('p'),
                Event::Text("Cancelled pattern".into()),
                alt('a'),
                key(Key::Enter),
                key(Key::Escape),
            ],
        );
        assert!(!path.exists());
        applet(
            "Desktop",
            [
                Event::Text("b".into()),
                alt('p'),
                Event::Text("My boxes ✓".into()),
                alt('a'),
                key(Key::Enter),
                alt('w'),
                alt('g'),
                key(Key::PageUp),
                alt('s'),
                Event::Text("124".into()),
                alt('r'),
                key(Key::Right),
                alt('f'),
                key(Key::End),
                key(Key::Enter),
            ],
        );
        applet(
            "Color",
            [
                Event::Text("h".into()),
                alt('p'),
                alt('a'),
                Event::Text("Home ✓".into()),
                key(Key::Enter),
                key(Key::Enter),
            ],
        );
        applet("Sound", [key(Key::Char('n')), key(Key::Enter)]);
        applet(
            "Mouse",
            [key(Key::Char('s')), key(Key::Right), key(Key::Enter)],
        );
        let expected = SETTINGS.get();
        assert!(!control::brand_active());
        assert_ne!(expected.colors, DEFAULT_COLORS);
        assert_eq!(expected.pattern, [127, 65, 65, 65, 65, 65, 127, 0]);
        assert!(!expected.tile);
        let saved = fs::read_to_string(&path).unwrap();
        assert!(!saved.contains("Cancelled pattern"));
        assert!(saved.contains("Wallpaper=Janus\n"));
        assert!(saved.contains("Current=Home ✓\n"));
        assert!(saved.contains("Pattern=My boxes ✓\n"));
        let mut before = Canvas::new(640, 480);
        control::paint_desktop(&mut before);
        load_settings(temp.0.join("different.ini"));
        assert!(control::brand_active());
        assert_eq!(SETTINGS.get(), Settings::DEFAULT);
        let mut after = Canvas::new(640, 480);
        control::paint_desktop(&mut after);
        assert!(after.pixels.iter().all(|&c| c == GRAY));
        load_settings(path.clone());
        assert_eq!(SETTINGS.get(), expected);
        assert!(!control::brand_active());
        assert_eq!(encode().unwrap(), saved);
        assert!(!control::sound_enabled());
        assert!(control::swap_mouse_buttons());
        assert_eq!(control::double_click_ms(), 436);
        assert_eq!(control::icon_spacing(), 124);
        assert!(!control::wrap_icon_titles());
        assert_eq!(control::grid_granularity(), 5);
        assert!(!control::caret_visible(510));
        control::paint_desktop(&mut after);
        assert_eq!(before.pixels, after.pixels);
        applet("Desktop", [alt('f'), key(Key::Home), key(Key::Escape)]);
        assert_eq!(fs::read_to_string(path).unwrap(), saved);
    }

    #[test]
    fn only_installed_names_are_restored() {
        let temp = Temp::new();
        let path = temp.profile();
        load_settings(path.clone());
        applet(
            "Desktop",
            [alt('f'), key(Key::Down), key(Key::Down), key(Key::Enter)],
        );
        load_settings(path.clone());
        assert_eq!(
            desktop::PROFILE.with_borrow(|p| p.wall.installed_name().to_owned()),
            "AIRMAIL.BMP"
        );
        let imported = temp.0.join("private-example.bmp");
        fs::write(&imported, crate::assets::current().wallpapers()[7].1).unwrap();
        let mut panel = Control::default();
        panel.event(Event::Command("Desktop"), 422, 194);
        panel.import("wallpaper", &imported).unwrap();
        panel.event(key(Key::Enter), 422, 194);
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("Wallpaper=(None)\n"));
        assert!(!saved.contains("private-example"));
        load_settings(path);
        assert_eq!(desktop::PROFILE.with_borrow(|p| p.wall.index), 0);
        let external = saved.replace(
            "Wallpaper=(None)",
            &format!("Wallpaper={}", imported.display()),
        );
        assert!(parse(&external).is_none());
    }

    #[test]
    fn invalid_profile_cannot_partially_apply_or_be_overwritten() {
        let temp = Temp::new();
        let path = temp.profile();
        load_settings(path.clone());
        applet("Sound", [key(Key::Char('n')), key(Key::Enter)]);
        let valid = fs::read_to_string(&path).unwrap();
        assert!(!control::sound_enabled());
        for bad in [
            valid.replace("IconSpacing=75", "IconSpacing=-1"),
            valid.replace("PatternBits=0000000000000000", "PatternBits=FF"),
            valid.replace("CursorBlinkRate=0", "CursorBlinkRate=1"),
            valid.replace("Wallpaper=(None)", "Wallpaper=../../BAD.BMP"),
            valid.replace("Current=PlausibleOS Dark\n", "Current=missing scheme\n"),
            valid.replace("Windows Default", "Missing default"),
            valid.replace("Active=", "Active=Z"),
            valid.replace("[End]", ""),
            valid.replace("[End]", "[End]\n[Extra]"),
        ] {
            assert!(parse(&bad).is_none());
            fs::write(&path, &bad).unwrap();
            load_settings(path.clone());
            assert_eq!(SETTINGS.get(), Settings::DEFAULT);
            applet("Mouse", [key(Key::Char('s')), key(Key::Enter)]);
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
        fs::write(&path, [0xff, 0xfe, 0xfd]).unwrap();
        load_settings(path.clone());
        assert_eq!(SETTINGS.get(), Settings::DEFAULT);
        assert!(FILE.with_borrow(Option::is_none));
        assert_eq!(fs::read(path).unwrap(), [0xff, 0xfe, 0xfd]);
    }

    #[test]
    fn changed_profile_stays_intact_when_another_instance_saves() {
        let temp = Temp::new();
        let path = temp.profile();
        load_settings(path.clone());
        applet("Sound", [key(Key::Enter)]);
        fs::write(&path, "edited elsewhere").unwrap();
        let mut d = Control::default();
        d.event(Event::Command("Sound"), 422, 194);
        d.event(key(Key::Char('n')), 422, 194);
        assert!(matches!(
            d.event(key(Key::Enter), 422, 194),
            Action::Message(_, _)
        ));
        assert_eq!(fs::read_to_string(path).unwrap(), "edited elsewhere");
    }

    #[test]
    fn screen_saver_round_trips_and_older_profiles_still_load() {
        let temp = Temp::new();
        let path = temp.profile();
        load_settings(path.clone());
        applet("Desktop", [alt('a'), key(Key::Down), key(Key::Enter)]);
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains("ScreenSaver=Starfield Simulation\n"));
        load_settings(path.clone());
        assert_eq!(control::screen_saver().0, control::Saver::Starfield);

        // Older profile without ScreenSaver= still loads cleanly as None.
        let older = saved.replace("ScreenSaver=Starfield Simulation\n", "");
        fs::write(&path, older).unwrap();
        load_settings(path);
        assert_eq!(control::screen_saver().0, control::Saver::None);
    }
}
