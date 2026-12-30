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
