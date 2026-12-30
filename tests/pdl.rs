//! Reference frames of the pack the app ships with. The Windows 3.1 frames
//! in tests/vga.rs prove the drawing code. These hold the PDL art, fonts and
//! Help text steady. After an intended change to the pack, run
//! `UPDATE_PDL=1 cargo test --test pdl` and look at the difference.
use plausibleos::{
    api::*,
    assets::{self, Pack},
    control,
    desktop::Desktop,
    update::{Feed, Manifest},
};
use std::{path::Path, sync::Arc};

fn desktop(brand: bool) -> Desktop {
    assets::select(Pack::builtin());
    if brand {
        control::use_brand();
    }
    Desktop::new(640, 480)
}

fn frame(d: &mut Desktop, name: &str) {
    let c = d.render();
    let got = image::RgbImage::from_fn(c.w as u32, c.h as u32, |x, y| {
        let [_, r, g, b] = c.pixels[(y * c.w as u32 + x) as usize].to_be_bytes();
        image::Rgb([r, g, b])
    });
    let path = format!("tests/pdl/{name}.png");
    if std::env::var_os("UPDATE_PDL").is_some() {
        std::fs::create_dir_all("tests/pdl").unwrap();
        got.save(&path).unwrap();
        return;
    }
    let want = image::open(Path::new(&path)).unwrap().to_rgb8();
    assert_eq!(got.dimensions(), want.dimensions(), "{name}");
    let bad = got.pixels().zip(want.pixels()).filter(|(a, b)| a != b);
    assert_eq!(bad.count(), 0, "{name} differs from {path}");
}

fn key(d: &mut Desktop, k: Key) {
    d.event(Input::Key(k, Mods::default()));
}

#[test]
fn desktops() {
    frame(&mut desktop(false), "desktop");
    frame(&mut desktop(true), "desktop-dark");
}

#[test]
fn accessories_group() {
    for (brand, name) in [(false, "accessories"), (true, "accessories-dark")] {
        let mut d = desktop(brand);
        d.event(Input::Key(
            Key::Char('w'),
            Mods {
                alt: true,
                ..Mods::default()
            },
        ));
        key(&mut d, Key::Char('3'));
        frame(&mut d, name);
    }
}

#[test]
fn games_group_and_update_menu() {
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    let mut d = desktop(true);
    d.event(Input::Key(Key::Char('w'), alt));
    key(&mut d, Key::Char('2'));
    frame(&mut d, "games-dark");
    d.event(Input::Key(Key::Char('h'), alt));
    frame(&mut d, "update-menu-dark");
}

struct Offer;
impl Feed for Offer {
    fn check(&self) -> Result<Option<Manifest>, String> {
        Ok(Some(Manifest::describe("9.9.9", "a.zip", b"a")))
    }
    fn install(&self, _: &Manifest) -> Result<(), String> {
        unreachable!("the test never accepts")
    }
}

#[test]
fn update_offer() {
    let mut d = desktop(true);
    d.attach_updates(Arc::new(Offer));
    let idle = d.render().pixels.clone();
    d.event(Input::CheckUpdates);
    for ms in 1..=500 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        d.event(Input::Tick(ms));
        if d.render().pixels != idle {
            return frame(&mut d, "update-offer-dark");
        }
    }
    panic!("no update dialog appeared");
}

#[test]
fn programs() {
    for (kind, name) in [
        (Kind::Notepad, "notepad"),
        (Kind::Paint, "paint"),
        (Kind::Calc, "calc"),
        (Kind::Write, "write"),
        (Kind::Charmap, "charmap"),
        (Kind::Control, "control"),
        (Kind::Help, "help"),
        (Kind::SoundRecorder, "soundrec"),
        (Kind::MediaPlayer, "mplayer"),
        (Kind::Cardfile, "cardfile"),
    ] {
        let mut d = desktop(false);
        d.launch(kind);
        frame(&mut d, name);
    }
}

#[test]
fn help_topic() {
    let mut d = desktop(false);
    d.launch(Kind::Paint);
    key(&mut d, Key::F(1));
    key(&mut d, Key::Tab);
    key(&mut d, Key::Tab);
    key(&mut d, Key::Enter);
    frame(&mut d, "help-paint");
}

/// Terminal's phone book, and the Help that explains it.
#[test]
fn terminal_phone_and_help() {
    let mut d = desktop(false);
    d.launch(Kind::Terminal);
    key(&mut d, Key::F(1));
    key(&mut d, Key::Tab);
    key(&mut d, Key::Enter);
    frame(&mut d, "help-terminal");
    for (brand, name) in [(false, "terminal-phone"), (true, "terminal-phone-dark")] {
        let mut d = desktop(brand);
        d.launch(Kind::Terminal);
        d.event(Input::Key(
            Key::Char('s'),
            Mods {
                alt: true,
                ..Mods::default()
            },
        ));
        key(&mut d, Key::Char('n'));
        frame(&mut d, name);
    }
}

/// Sample apps in the pack the app ships with. The frames double as the
/// pictures in docs/APPS.md.
#[cfg(feature = "apps")]
#[test]
fn installed_apps() {
    use plausibleos::apps::{self, AppId, Package};
    let folder = std::env::temp_dir().join(format!("plausible-pdl-apps-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    assets::select(Pack::builtin());
    let mut d = Desktop::with_folder(640, 480, &folder);
    apps::install(include_bytes!("apps/hello.pos")).unwrap();
    let file = folder.join("pixels.pos");
    std::fs::write(&file, include_bytes!("apps/pixels.pos")).unwrap();
    d.event(Input::Drop(file));
    frame(&mut d, "apps-install");
    key(&mut d, Key::Char('y'));
    key(&mut d, Key::Enter);
    d.event(Input::Tick(50));
    let rows = [
        "ffffff0000ffffff",
        "ffff00bbbb00ffff",
        "fff0bbbbbbbb0fff",
        "ff0bbbbbbbbbb0ff",
        "f0bbbbbbbbbbbb0f",
        "f0bb00bbbb00bb0f",
        "0bbb00bbbb00bbb0",
        "0bbbbbbbbbbbbbb0",
        "0bbbbbbbbbbbbbb0",
        "0bb0bbbbbbbb0bb0",
        "f0bb0bbbbbb0bb0f",
        "f0bbb000000bbb0f",
        "ff0bbbbbbbbbb0ff",
        "fff0bbbbbbbb0fff",
        "ffff00bbbb00ffff",
        "ffffff0000ffffff",
    ];
    let file = folder.join("smile.pix");
    std::fs::write(&file, rows.join("\n")).unwrap();
    d.event(Input::Drop(file));
    // Drag the window clear of the Applications group.
    let r = d.active_client().unwrap();
    let (x, y, m) = (r.x + 100, r.y - 30, Mods::default());
    d.event(Input::Down(x, y, Mouse::Left, m));
    d.event(Input::Move(x + 270, y + 195, m));
    d.event(Input::Up(x + 270, y + 195, Mouse::Left, m));
    frame(&mut d, "apps");
    control::use_brand();
    frame(&mut d, "apps-dark");

    let hello = AppId::new("org.pdl.hello").unwrap();
    d.launch(Kind::App(hello));
    frame(&mut d, "apps-hello-dark");

    // Offered again, an installed app needs a yes.
    let file = folder.join("hello.pos");
    std::fs::write(&file, include_bytes!("apps/hello.pos")).unwrap();
    d.event(Input::Drop(file));
    frame(&mut d, "apps-replace-dark");
    key(&mut d, Key::Escape);

    let manifest = br#"{"abi":1,"id":"test.runaway","name":"Runaway","version":"1.0.0",
        "window":{"width":240,"height":80}}"#;
    let wasm = wat::parse_str(
        r#"(module (memory (export "memory") 1) (func (export "pos_init"))
           (func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32)
             (loop $l (br $l)) i32.const 0)
           (func (export "pos_draw") (param i32 i32)))"#,
    )
    .unwrap();
    d.preview_app(Package::from_parts(manifest, &wasm, None).unwrap())
        .unwrap();
    d.render();
    d.event(Input::Tick(100));
    frame(&mut d, "apps-stopped-dark");
    drop(d);
    std::fs::remove_dir_all(folder).unwrap();
}
