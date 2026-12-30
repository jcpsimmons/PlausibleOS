//! Pixel comparisons with Windows 3.1. Every test here selects the classic
//! asset folder first. tests/pdl.rs covers the pack the app ships with.
use plausibleos::{api::*, assets, desktop::Desktop, gdi::*};
fn classic() {
    assets::select(assets::classic_for_tests());
}
fn save(c: &Canvas, path: &str) {
    let img = image::RgbImage::from_fn(c.w as u32, c.h as u32, |x, y| {
        let [_, r, g, b] = c.pixels[(x + y * c.w as u32) as usize].to_be_bytes();
        image::Rgb([r, g, b])
    });
    std::fs::create_dir_all("target/screens").unwrap();
    img.save(path).unwrap();
}
fn compare(d: &mut Desktop, name: &str) -> usize {
    compare_frame(d.render(), name)
}
fn compare_frame(c: &Canvas, name: &str) -> usize {
    let img = image::open(format!("tests/vga/{name}_clean.png"))
        .unwrap()
        .to_rgb8();
    assert_eq!((c.w, c.h), (640, 480));
    assert_eq!(img.dimensions(), (640, 480));
    let mut rect = (640, 480, 0, 0);
    let mut bad = 0;
    for (x, y, p) in img.enumerate_pixels() {
        let [_, r, g, b] = c.pixels[(y * 640 + x) as usize].to_be_bytes();
        if [r, g, b] != p.0 {
            bad += 1;
            rect = (rect.0.min(x), rect.1.min(y), rect.2.max(x), rect.3.max(y));
        }
    }
    println!("{name}: {bad} differing pixels {rect:?}");
    if bad > 0 || std::env::var_os("SAVE_SCREENS").is_some() {
        save(c, &format!("target/screens/{name}.png"))
    }
    bad
}
fn key(d: &mut Desktop, k: Key, m: Mods) {
    d.event(Input::Key(k, m));
}
fn alt(d: &mut Desktop, ch: char) {
    key(
        d,
        Key::Char(ch),
        Mods {
            alt: true,
            ..Default::default()
        },
    )
}
#[test]
fn vga() {
    classic();
    let mut d = Desktop::new(640, 480);
    let mut n = compare(&mut d, "stockvga");
    for (ch, name) in [
        ('f', "stockfile"),
        ('o', "stockoptions"),
        ('w', "stockwindow"),
        ('h', "stockhelp"),
    ] {
        alt(&mut d, ch);
        n += compare(&mut d, name);
        key(&mut d, Key::Escape, Mods::default());
    }
    alt(&mut d, 'w');
    key(&mut d, Key::Char('3'), Mods::default());
    n += compare(&mut d, "stockacc");
    for (kind, name) in [
        (Kind::Notepad, "np"),
        (Kind::Paint, "paint"),
        (Kind::Calc, "calc"),
    ] {
        let mut d = Desktop::standalone(kind);
        if kind == Kind::Notepad {
            d.event(Input::Tick(550));
        }
        d.event(Input::Move(320, 240, Mods::default()));
        n += compare(&mut d, name);
        if kind == Kind::Calc {
            alt(&mut d, 'v');
            key(&mut d, Key::Char('s'), Mods::default());
            n += compare(&mut d, "sci")
        }
    }
    for (kind, name) in [
        (Kind::Notepad, "stocknp"),
        (Kind::Paint, "stockpaint"),
        (Kind::Calc, "stockcalculator"),
        (Kind::Control, "stockcontrol"),
        (Kind::Clipboard, "stockclip"),
    ] {
        let mut d = Desktop::new(640, 480);
        if !matches!(kind, Kind::Control | Kind::Clipboard) {
            alt(&mut d, 'w');
            key(&mut d, Key::Char('3'), Mods::default());
        }
        d.launch(kind);
        d.event(Input::Move(320, 240, Mods::default()));
        if kind == Kind::Notepad {
            d.event(Input::Tick(550));
        }
        n += compare(&mut d, name);
    }
    let mut d = Desktop::new(640, 480);
    alt(&mut d, 'f');
    key(&mut d, Key::Char('r'), Mods::default());
    n += compare(&mut d, "stockrun2");
    for (kind, name) in [
        (Kind::Pif, "pif"),
        (Kind::Print, "print"),
        (Kind::Clipboard, "clip"),
        (Kind::Control, "ctrlres"),
        (Kind::Cardfile, "cards"),
        (Kind::Recorder, "recorder"),
        (Kind::Terminal, "tty"),
        (Kind::Packager, "packfull"),
        (Kind::MediaPlayer, "wavemedia"),
        (Kind::SoundRecorder, "wavesound"),
    ] {
        let mut d = Desktop::standalone(kind);
        n += compare(&mut d, name);
    }
    for (kind, name) in [
        (Kind::Pif, "stockpif"),
        (Kind::Print, "stockprint"),
        (Kind::Write, "stockwm"),
    ] {
        let mut d = Desktop::new(640, 480);
        if kind == Kind::Write {
            alt(&mut d, 'w');
            key(&mut d, Key::Char('3'), Mods::default());
        }
        d.launch(kind);
        n += compare(&mut d, name);
    }
    let mut d = Desktop::standalone(Kind::Write);
    n += compare(&mut d, "write");
    let mut d = Desktop::new(640, 480);
    alt(&mut d, '-');
    n += compare(&mut d, "stocksystem");
    key(&mut d, Key::Char('x'), Mods::default());
    n += compare(&mut d, "stockmax");
    let mut d = Desktop::new(640, 480);
    key(
        &mut d,
        Key::Char('m'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    n += compare(&mut d, "stockbkg");
    let mut d = Desktop::new(640, 480);
    alt(&mut d, 'f');
    key(&mut d, Key::Char('x'), Mods::default());
    n += compare(&mut d, "stockexit");
    let mut d = Desktop::standalone(Kind::Notepad);
    d.event(Input::Text("hi".into()));
    alt(&mut d, 'f');
    key(&mut d, Key::Char('x'), Mods::default());
    n += compare(&mut d, "npdirty");
    assert_eq!(n, 0)
}

#[test]
fn user_build_with_pointer() {
    classic();
    let mut d = Desktop::new(640, 480);
    let c = &mut d.render().clone();
    plausibleos::pointer::draw_cursor(c, 320, 240, Cursor::Arrow);
    if std::env::var_os("SAVE_SCREENS").is_some() {
        save(c, "target/screens/desktop_pointer.png")
    }
    let img = image::open("tests/vga/desktop_pointer.png")
        .unwrap()
        .to_rgb8();
    assert_eq!(img.dimensions(), (640, 480));
    for (expected, &pixel) in img.pixels().zip(&c.pixels) {
        assert_eq!(expected.0, pixel.to_be_bytes()[1..]);
    }
}

// Match the original, silent WAV inputs without depending on external files
// or audio devices. The old SB2 driver accepted mono 11 kHz unsigned PCM.
fn silent_wave(path: &std::path::Path, rate: u32, bits: u16) {
    let bps = rate * u32::from(bits / 8);
    let size = 6 * bps;
    let mut buf = Vec::with_capacity(44 + size as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(size + 36).to_le_bytes());
    buf.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    for n in [rate, bps] {
        buf.extend_from_slice(&n.to_le_bytes());
    }
    for n in [bits / 8, bits] {
        buf.extend_from_slice(&n.to_le_bytes());
    }
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&size.to_le_bytes());
    buf.resize(44 + size as usize, if bits == 8 { 128 } else { 0 });
    std::fs::write(path, buf).unwrap();
}

#[test]
fn loaded_media() {
    classic();
    let root = std::env::temp_dir().join(format!("plausible-wave-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let mut n = 0;
    for (kind, file, rate, bits, name) in [
        (
            Kind::MediaPlayer,
            "CHECK.WAV",
            22050,
            16,
            "waveplayerloaded",
        ),
        (Kind::SoundRecorder, "CHECK11.WAV", 11025, 8, "waverec11"),
    ] {
        let path = root.join(file);
        silent_wave(&path, rate, bits);
        let mut d = Desktop::standalone(kind);
        key(
            &mut d,
            Key::Char('o'),
            Mods {
                ctrl: true,
                ..Mods::default()
            },
        );
        d.event(Input::Opened(Some(path.clone())));
        n += compare(&mut d, name);
        if kind == Kind::MediaPlayer {
            alt(&mut d, 's');
            n += compare(&mut d, "waveplayerscale");
            key(&mut d, Key::Char('t'), Mods::default());
            n += compare(&mut d, "waveplayertime");
        }
        std::fs::remove_file(path).unwrap();
    }
    std::fs::remove_dir(root).unwrap();
    assert_eq!(n, 0);
}

fn sequence(d: &mut Desktop, keys: &str) {
    for k in keys.split_whitespace() {
        if let Some(ch) = k.strip_prefix("alt-") {
            alt(d, ch.chars().next().unwrap());
            continue;
        }
        let keycode = match k {
            "space" => Key::Space,
            "insert" => Key::Insert,
            "delete" => Key::Delete,
            "home" => Key::Home,
            "end" => Key::End,
            "f4" => Key::F(4),
            "f6" => Key::F(6),
            "f7" => Key::F(7),
            "f8" => Key::F(8),
            "f9" => Key::F(9),
            "f10" => Key::F(10),
            "left" => Key::Left,
            "right" => Key::Right,
            "up" => Key::Up,
            "down" => Key::Down,
            "tab" => Key::Tab,
            "enter" => Key::Enter,
            "esc" => Key::Escape,
            s if s.len() == 1 => Key::Char(s.chars().next().unwrap()),
            _ => panic!("unrecognized key {k}"),
        };
        key(d, keycode, Mods::default());
        if let Key::Char(ch) = keycode {
            d.event(Input::Text(ch.to_string()));
        }
        if matches!(keycode, Key::Insert | Key::Delete) {
            d.event(Input::KeyUp(keycode, Mods::default()));
        }
        if keycode == Key::Space {
            d.event(Input::Text(" ".into()));
        }
    }
}

#[test]
fn system_menus() {
    classic();
    let mut n = 0;
    for (name, keys) in [
        ("npsystem", "f10 left down"),
        ("npsizestart", "f10 left down s"),
        ("npsizing", "f10 left down s left left up up"),
        ("nptaskmove", "f10 left down w f10 down m right down"),
        ("npmove", "f10 left down m right down"),
        ("npsize", "f10 left down s right right down down"),
        ("stockparentmove", "f10 left left down m right down"),
        ("stockparentupleft", "f10 left left down m left up"),
        ("stockparentsize", "f10 left left down s right right"),
        (
            "stocknpparentmove",
            "f10 w 3 n enter f10 left down m right down",
        ),
        (
            "stocknpparentsize",
            "f10 w 3 n enter f10 left down s right right",
        ),
        ("npmaxsys", "f10 left down x f10 left down"),
        ("npiconsys", "f10 left down n f10 down"),
        ("npswitch", "f10 left down w"),
        ("stockparentsys", "f10 left left down"),
        ("stockparenticon", "f10 left left down n f10 down"),
        ("stockparenttask", "f10 left left down w"),
        ("stockparentmoved", "f10 left left down m right down enter"),
        ("stocknpsystem", "f10 w 3 n enter f10 left down"),
        ("stocknpswitch", "f10 w 3 n enter f10 left down w"),
    ] {
        let mut d = if name.starts_with("stock") {
            Desktop::new(640, 480)
        } else {
            Desktop::standalone(Kind::Notepad)
        };
        sequence(&mut d, keys);
        if !name.starts_with("stocknpparent") {
            d.event(Input::Tick(550));
        }
        n += compare(&mut d, name);
    }
    assert_eq!(n, 0)
}

/// Additional original captures with a fixed keyboard sequence. The
/// timestamp selects the recorded caret phase. When Windows itself
/// displays a cursor, composite the live VGA pointer at its hotspot.
#[test]
fn keyboard_workflows() {
    classic();
    let mut n = 0;
    for (kind, name, keys, ms, pointer) in [
        (Kind::Manager, "stocka", "f10 w 3 f10 w a", 0, false),
        (
            Kind::Control,
            "ctrlresDeskpats",
            "right right right right enter tab space",
            550,
            true,
        ),
        (
            Kind::Control,
            "ctrlresDeskRepeat",
            "right right right right enter",
            550,
            true,
        ),
        (Kind::Control, "ctrlresSetupPastel", "enter p", 0, false),
        (Kind::Paint, "painttab", "tab", 550, false),
        (
            Kind::Paint,
            "pbpick",
            "tab up up up insert f10 p",
            550,
            false,
        ),
        (Kind::Paint, "pbpicktool", "tab up up up insert", 550, false),
        (Kind::Paint, "pbcolors", "f10 o e", 550, true),
        (Kind::Paint, "pbcolorstab", "tab f10 o e", 550, false),
        (Kind::Paint, "pbcursor", "f10 v c", 550, false),
        (
            Kind::Paint,
            "pbzoomdone",
            "f10 v i right right down down insert",
            550,
            false,
        ),
        (
            Kind::Paint,
            "pbzoomin",
            "f10 v i right right down down",
            550,
            false,
        ),
        (Kind::Paint, "pbzoomout", "f10 v o", 550, false),
        (Kind::Paint, "pbbrushtab", "tab f10 o b", 550, false),
        (Kind::Paint, "pbimagesecond", "tab f10 o i", 550, false),
        (Kind::Paint, "pbpage", "tab f10 f t", 0, false),
        (
            Kind::Control,
            "ctrlresMixer",
            "enter tab space tab tab tab space",
            0,
            false,
        ),
        (Kind::Control, "ctrlresActualMouse", "f10 s m", 0, true),
        (
            Kind::Control,
            "ctrlresDeskHost",
            "right right right right enter",
            0,
            true,
        ),
        (
            Kind::Control,
            "ctrlresColorTuned",
            "enter tab space",
            0,
            false,
        ),
        (Kind::Control, "ctrlresDeskMenus", "f10 s", 0, false),
        (Kind::Control, "ctrlresMyColor", "enter", 0, false),
        (Kind::Control, "ctrlresMySound", "f10 s s", 0, false),
        (Kind::Control, "ctrlresRight", "f10 s right", 0, false),
        (Kind::Calc, "helpcalc", "f10 h c", 550, false),
        (Kind::Calc, "helpcalcsearch", "f10 h s", 550, false),
        (Kind::Calc, "helpcalctopic", "f10 h c tab enter", 550, false),
        (Kind::Paint, "helppaintsearch", "f10 h s", 550, true),
        (Kind::Notepad, "helphelp", "f10 h h", 550, false),
        (Kind::Notepad, "helpnp", "f10 h c", 550, false),
        (Kind::Notepad, "helpnpbook", "f10 h c f10 b", 550, false),
        (Kind::Notepad, "helpnpbookmark", "f10 h c f10 m", 550, false),
        (Kind::Notepad, "helpnpcopy", "f10 h c f10 e c", 550, false),
        (Kind::Notepad, "helpnpdefine", "f10 h c f10 m d", 550, false),
        (Kind::Notepad, "helpnpedit", "f10 h c f10 e", 550, false),
        (Kind::Notepad, "helpnpfile", "f10 h c f10 f", 550, false),
        (Kind::Notepad, "helpnpfirsthist", "f10 h c t", 550, false),
        (
            Kind::Notepad,
            "helpnphist",
            "f10 h c tab tab enter t",
            550,
            false,
        ),
        (
            Kind::Notepad,
            "helpnphistory",
            "f10 h c tab tab enter y",
            550,
            false,
        ),
        (Kind::Notepad, "helpnphmenu", "f10 h c f10 h", 550, false),
        (Kind::Notepad, "helpnpsearch", "f10 h s", 550, false),
        (
            Kind::Notepad,
            "helpnpsearchdate",
            "f10 h s d a t e enter",
            550,
            false,
        ),
        (Kind::Notepad, "helpnptab", "f10 h c tab", 550, false),
        (Kind::Paint, "helppaint", "f10 h c", 550, true),
        (Kind::Notepad, "npf10", "f10 f", 0, false),
        (Kind::Notepad, "npmenus", "f10 s f", 550, false),
        (Kind::Notepad, "nppage", "f10 f t", 550, false),
        (Kind::Notepad, "npprint", "f10 f r", 550, true),
        (
            Kind::Notepad,
            "npswitchdown",
            "f10 left down w down",
            0,
            false,
        ),
        (
            Kind::Notepad,
            "npswitchsys",
            "f10 left down w down tab tab f10 down",
            0,
            false,
        ),
        (
            Kind::Notepad,
            "npswitchtab",
            "f10 left down w down tab",
            0,
            false,
        ),
        (
            Kind::Notepad,
            "npswitchtab2",
            "f10 left down w down tab tab",
            0,
            false,
        ),
        (
            Kind::Notepad,
            "nptaskmoved",
            "f10 left down w f10 down m right down enter",
            0,
            false,
        ),
        (
            Kind::Notepad,
            "nptext",
            "h e l l o space w o r l d enter t e s t",
            550,
            false,
        ),
        (Kind::Notepad, "npwrap", "f10 e w", 0, false),
        (Kind::Paint, "pbbrush", "f10 o b", 550, true),
        (Kind::Paint, "pbfile", "f10 f", 550, true),
        (Kind::Paint, "pbfnttab", "tab f10 t f", 550, false),
        (Kind::Paint, "pbimage", "f10 o i", 550, true),
        (Kind::Paint, "pbopts", "f10 o", 550, true),
        (
            Kind::Pif,
            "pifadv",
            "tab tab tab tab tab tab tab tab tab tab tab tab tab tab tab space",
            0,
            false,
        ),
        (Kind::Pif, "pifstandard", "f10 m s enter", 550, false),
        (Kind::Manager, "stockcopy", "f8", 0, false),
        (Kind::Manager, "stockdel", "delete", 0, false),
        (Kind::Manager, "stockdrop", "f7 f4", 0, false),
        (Kind::Manager, "stockgrp", "f10 f n up enter", 0, false),
        (Kind::Manager, "stockhelpcontents", "f10 h c", 550, false),
        (
            Kind::Manager,
            "stockhelpmin",
            "f10 h c f10 left down n",
            550,
            false,
        ),
        (Kind::Manager, "stockhelpsearch", "f10 h s", 550, false),
        (Kind::Manager, "stockhelptab", "f10 h c tab", 550, false),
        (
            Kind::Manager,
            "stockhelptopic",
            "f10 h c tab enter",
            550,
            false,
        ),
        (Kind::Manager, "stockmove", "f7", 0, false),
        (Kind::Manager, "stocknew", "f10 f n", 0, false),
        (Kind::Manager, "stocknpi", "f10 f n enter", 0, false),
        // Properties was captured during the off half of the caret cycle.
        (
            Kind::Manager,
            "stockgamesprops",
            "f10 w 2 right f10 f p",
            550,
            false,
        ),
        (Kind::Manager, "stockpropc", "f10 f p", 0, false),
        (Kind::Write, "wfind", "a f10 n f", 0, false),
        (Kind::Write, "wfonts", "f10 c f", 0, false),
        (Kind::Write, "wfooter", "f10 d f", 0, false),
        (Kind::Write, "wfilenoprinter", "f10 f", 0, false),
        (Kind::Write, "wgo", "a f4", 550, false),
        (Kind::Write, "wheader", "f10 d h", 550, false),
        (Kind::Write, "windent", "f10 p i", 0, false),
        (Kind::Write, "wlayout", "f10 d p", 0, false),
        (
            Kind::Write,
            "wmenu",
            "f10 f right right right right right right",
            0,
            false,
        ),
        (Kind::Write, "wreplace", "a f10 n e", 0, false),
        (Kind::Write, "wruler", "f10 d r", 550, false),
        (Kind::Write, "wtabs", "f10 d t", 0, false),
        (
            Kind::Write,
            "wtype",
            "h e l l o space w o r l d enter t e s t",
            0,
            false,
        ),
    ] {
        let mut d = Desktop::standalone(kind);
        d.event(Input::Move(320, 240, Mods::default()));
        sequence(&mut d, keys);
        if ms > 0 {
            d.event(Input::Tick(ms));
        }
        if pointer {
            let cursor = d.cursor(320, 240);
            let mut c = d.render().clone();
            plausibleos::pointer::draw_cursor(&mut c, 320, 240, cursor);
            n += compare_frame(&c, name);
        } else {
            n += compare(&mut d, name);
        }
    }
    assert_eq!(n, 0);
}

/// Replay the autotype sequences from the corresponding db.conf files.
/// Wall times come from the source-built Clock and Calendar VGA captures.
#[test]
fn accessory_dialogs() {
    classic();
    use plausibleos::accessories::with_wall_time;
    use time::macros::datetime;

    let early = datetime!(2026-12-28 22:51 -07:00);
    let late = datetime!(2026-12-28 22:55 -07:00);
    let mut n = 0;
    for (kind, name, keys, at) in [
        (Kind::Calendar, "calalarm", "f10 a c", late),
        (Kind::Calendar, "calday", "f10 o d", late),
        (Kind::Calendar, "calmark", "f6", early),
        (Kind::Calendar, "calremove", "f10 e r", late),
        (Kind::Calendar, "calshow", "f4", early),
        (Kind::Calendar, "calspecial", "f7", early),
        (
            Kind::Clock,
            "clockfont",
            "f10 s f",
            datetime!(2026-12-28 22:56:20 -07:00),
        ),
    ] {
        n += with_wall_time(at, || {
            let mut d = Desktop::standalone(kind);
            sequence(&mut d, keys);
            compare(&mut d, name)
        });
    }
    assert_eq!(n, 0);
}

/// These five captures include the Windows mouse pointer at the VGA center.
#[test]
fn accessory_windows() {
    classic();
    use plausibleos::accessories::with_wall_time;
    use time::macros::datetime;
    let mut n = 0;
    for (kind, name, keys, at) in [
        (
            Kind::Clock,
            "clock",
            "",
            datetime!(2026-12-28 22:27:37 -07:00),
        ),
        (
            Kind::Clock,
            "clocka",
            "f10 s a",
            datetime!(2026-12-28 22:29:18 -07:00),
        ),
        (
            Kind::Calendar,
            "cal",
            "",
            datetime!(2026-12-28 22:27 -07:00),
        ),
        (
            Kind::Calendar,
            "calm",
            "f9",
            datetime!(2026-12-28 22:29 -07:00),
        ),
        (
            Kind::Charmap,
            "char",
            "",
            datetime!(2026-12-28 22:27 -07:00),
        ),
    ] {
        n += with_wall_time(at, || {
            let mut d = Desktop::standalone(kind);
            sequence(&mut d, keys);
            d.event(Input::Move(320, 240, Mods::default()));
            d.event(Input::Tick(550));
            let mut c = d.render().clone();
            plausibleos::pointer::draw_cursor(&mut c, 320, 240, d.cursor(320, 240));
            compare_frame(&c, name)
        });
    }
    assert_eq!(n, 0);
}
/// Replay CALSAVE's appointment and note edits. Supply the Save As result
/// through USER, then compare the original binary as well as the VGA image.
#[test]
fn calendar_saved() {
    classic();
    use plausibleos::accessories::with_wall_time;
    use time::macros::datetime;
    with_wall_time(datetime!(2026-12-28 22:29 -07:00), || {
        let mut d = Desktop::standalone(Kind::Calendar);
        sequence(&mut d, "home h e l l o tab n o t e s f10 f a");
        let dir =
            std::env::temp_dir().join(format!("plausible-calendar-replay-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("SAMPLE.CAL");
        d.event(Input::Saved(Some(path.clone())));
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        d.event(Input::Move(320, 240, Mods::default()));
        let mut c = d.render().clone();
        plausibleos::pointer::draw_cursor(&mut c, 320, 240, d.cursor(320, 240));
        let n = compare_frame(&c, "calsave");
        assert_eq!(
            bytes,
            std::fs::read("src/accessories/calendar/sample.cal").unwrap()
        );
        assert_eq!(n, 0);
    });
}

/// A known difference and a positive control for the difference viewer.
/// Tile all four real group files, including the original program items.
#[test]
fn program_groups() {
    classic();
    let mut changed = 0;
    for (name, keys) in [
        ("stockpit", "f10 w t"),
        ("stockgames", "f10 w 2"),
        ("stockgamesright", "f10 w 2 right"),
        ("stockgamessol", "f10 w 2 f10 f p"),
        ("stockstart", "f10 w 1"),
    ] {
        let mut d = Desktop::new(640, 480);
        sequence(&mut d, keys);
        changed += compare(&mut d, name);
    }
    assert_eq!(changed, 0);
}

/// Device-dependent menus. The reference used the generic TTY driver,
/// while the live Mac session supplies a PDF printer. Neither test spools.
#[test]
fn printer_installed() {
    classic();
    let mut n = 0;
    for (kind, name, keys, ms) in [
        (Kind::Notepad, "printtty_npf10", "f10 f", 0),
        (Kind::Paint, "printtty_pbfile", "f10 f", 550),
        (Kind::Write, "printtty_wfile", "f10 f", 0),
        (Kind::Notepad, "printtty_helpnpfile", "f10 h c f10 f", 550),
    ] {
        let mut d = Desktop::standalone(kind);
        d.attach_printer();
        d.event(Input::Move(320, 240, Mods::default()));
        sequence(&mut d, keys);
        d.event(Input::Tick(ms));
        let mut c = d.render().clone();
        if kind == Kind::Paint {
            plausibleos::pointer::draw_cursor(&mut c, 320, 240, d.cursor(320, 240));
        }
        n += compare_frame(&c, name);
    }
    assert_eq!(n, 0);
}
