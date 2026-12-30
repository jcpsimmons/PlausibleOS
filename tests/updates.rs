//! Check for Updates through the desktop, with an in-memory release feed.
use plausibleos::{
    api::*,
    desktop::Desktop,
    update::{Feed, Manifest},
};
use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

struct Fake {
    answer: Result<Option<Manifest>, String>,
    installed: Mutex<Vec<String>>,
}
impl Fake {
    fn new(answer: Result<Option<Manifest>, String>) -> Arc<Self> {
        Arc::new(Self {
            answer,
            installed: Mutex::default(),
        })
    }
}
impl Feed for Fake {
    fn check(&self) -> Result<Option<Manifest>, String> {
        self.answer.clone()
    }
    fn install(&self, update: &Manifest) -> Result<(), String> {
        self.installed.lock().unwrap().push(update.version.clone());
        Ok(())
    }
}

fn pixels(d: &mut Desktop) -> Vec<u32> {
    d.render().pixels.clone()
}

/// Tick until the worker thread's answer changes the screen.
fn settle(d: &mut Desktop, ms: &mut u64) {
    let before = pixels(d);
    for _ in 0..500 {
        thread::sleep(Duration::from_millis(10));
        *ms += 1;
        d.event(Input::Tick(*ms));
        if pixels(d) != before {
            return;
        }
    }
    panic!("no update dialog appeared");
}

fn enter(d: &mut Desktop) {
    d.event(Input::Key(Key::Enter, Mods::default()));
}

#[test]
fn accepting_an_offer_installs_it_once() {
    plausibleos::control::use_brand();
    let feed = Fake::new(Ok(Some(Manifest::describe("9.9.9", "a.zip", b"a"))));
    let mut d = Desktop::new(640, 480);
    d.attach_updates(feed.clone());
    let idle = pixels(&mut d);
    let mut ms = 0;
    d.event(Input::CheckUpdates);
    settle(&mut d, &mut ms);
    enter(&mut d);
    settle(&mut d, &mut ms);
    assert_eq!(*feed.installed.lock().unwrap(), ["9.9.9"]);
    enter(&mut d);
    assert_eq!(pixels(&mut d), idle);
}

#[test]
fn the_help_menu_reaches_the_check_and_cancel_installs_nothing() {
    plausibleos::control::use_brand();
    let feed = Fake::new(Ok(Some(Manifest::describe("9.9.9", "a.zip", b"a"))));
    let mut d = Desktop::new(640, 480);
    d.attach_updates(feed.clone());
    let idle = pixels(&mut d);
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    d.event(Input::Key(Key::Char('h'), alt));
    d.event(Input::Key(Key::Char('u'), Mods::default()));
    let mut ms = 0;
    settle(&mut d, &mut ms);
    d.event(Input::Key(Key::Escape, Mods::default()));
    assert_eq!(pixels(&mut d), idle);
    assert!(feed.installed.lock().unwrap().is_empty());
}

#[test]
fn an_offline_check_ends_in_one_dismissable_message() {
    plausibleos::control::use_brand();
    let mut d = Desktop::new(640, 480);
    d.attach_updates(Fake::new(Err(
        "GitHub did not return a release. Try again later.".into(),
    )));
    let idle = pixels(&mut d);
    let mut ms = 0;
    d.event(Input::CheckUpdates);
    // The request is in flight and the desktop still takes input.
    d.launch(Kind::Calc);
    assert_eq!(d.active_kind(), Some(Kind::Calc));
    settle(&mut d, &mut ms);
    enter(&mut d);
    assert_eq!(d.active_kind(), Some(Kind::Calc));
    assert_ne!(pixels(&mut d), idle);
}

#[test]
fn a_headless_desktop_has_no_feed() {
    plausibleos::control::use_brand();
    let mut d = Desktop::new(640, 480);
    let idle = pixels(&mut d);
    d.event(Input::CheckUpdates);
    assert_ne!(pixels(&mut d), idle);
    enter(&mut d);
    assert_eq!(pixels(&mut d), idle);
}
