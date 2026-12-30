//! The registry in `catalog/` and the Shareware window, with no network. Every
//! download goes through a fetcher the test supplies.
//!
//! `SHAREWARE_FRAMES=DIR cargo test --test catalog frames` writes the PNGs
//! used in the docs.
use plausibleos::{
    api::*,
    apps::{self, AppId, Package},
    desktop::Desktop,
    shareware::{
        Fetch, Shareware, Source,
        registry::{self, Entry},
    },
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const HELLO: &[u8] = include_bytes!("../catalog/packages/org.pdl.hello-1.0.0.pos");
// The client area of the Shareware window on a 640 by 480 desktop.
const W: i32 = 552;
const H: i32 = 354;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "pos-catalog-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    /// An empty Apps folder for tests that drive the window directly.
    fn attach(&self) {
        apps::attach(self.0.join("Apps"));
    }
    fn packages(&self) -> Vec<String> {
        let mut names: Vec<_> = std::fs::read_dir(self.0.join("Apps"))
            .into_iter()
            .flatten()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A small real app. Version and capabilities are the caller's.
fn package(version: &str, capabilities: &str) -> Vec<u8> {
    custom("org.example.tally", "Tally", version, capabilities, "")
}

fn custom(id: &str, name: &str, version: &str, capabilities: &str, extensions: &str) -> Vec<u8> {
    let manifest = format!(
        r#"{{"abi":1,"id":"{id}","name":"{name}","version":"{version}",
            "author":"A Tester","description":"Counts for the tests.",
            "window":{{"width":200,"height":100}},"capabilities":[{capabilities}],
            "extensions":[{extensions}]}}"#
    );
    let module = wat::parse_str(
        r#"(module (memory (export "memory") 1)
            (func (export "pos_init"))
            (func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32) i32.const 0)
            (func (export "pos_draw") (param i32 i32)))"#,
    )
    .unwrap();
    Package::from_parts(manifest.as_bytes(), &module, None)
        .unwrap()
        .encode()
        .unwrap()
}

fn index(entries: &[Entry]) -> Vec<u8> {
    let publishers: std::collections::BTreeMap<_, _> =
        entries.iter().map(|e| (&e.id, &e.author)).collect();
    serde_json::to_vec(&serde_json::json!({"format": 1, "publishers": publishers, "apps": entries}))
        .unwrap()
}

/// Answers the index address with `listing` and everything else with `body`.
fn server(listing: Vec<u8>, body: Vec<u8>) -> Fetch {
    Arc::new(move |url, _, _| {
        Ok(if url == registry::INDEX_URL {
            listing.clone()
        } else {
            body.clone()
        })
    })
}

/// A window whose only program has to be downloaded.
fn remote(entry: &Entry, body: Vec<u8>) -> Shareware {
    let listing = index(std::slice::from_ref(entry));
    let mut s = Shareware::new(Source {
        index: listing.clone(),
        seeds: vec![],
        fetch: Some(server(listing, body)),
    });
    settle(&mut s);
    s
}

fn send(s: &mut Shareware, command: &'static str) -> Action {
    s.event(Event::Command(command), W, H)
}
fn press(s: &mut Shareware, key: Key) -> Action {
    s.event(Event::Key(key, Mods::default()), W, H)
}
fn click(s: &mut Shareware, x: i32, y: i32) -> Action {
    s.event(Event::Down(x, y, Mouse::Left, Mods::default(), 1), W, H);
    s.event(Event::Up(x, y, Mouse::Left, Mods::default()), W, H)
}

/// Tick until the package has arrived and the screen changes.
fn wait_for_package(d: &mut Desktop) {
    let busy = d.render().pixels.clone();
    let end = Instant::now() + Duration::from_secs(60);
    let mut now = 0;
    while d.render().pixels == busy {
        assert!(Instant::now() < end, "the package never arrived");
        now += 50;
        d.event(Input::Tick(now));
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Tick until downloads finish, returning the last thing the window asked for.
fn settle(s: &mut Shareware) -> Action {
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let action = s.event(Event::Tick(0), W, H);
        let busy = s.status().ends_with("...");
        if !busy || !matches!(action, Action::None) {
            return action;
        }
        assert!(Instant::now() < end, "still busy: {}", s.status());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn refusal(action: Action) -> String {
    match action {
        Action::Message(_, text) => text,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn installed_version(id: &str) -> Option<String> {
    apps::list()
        .into_iter()
        .find(|a| a.id.as_str() == id)
        .map(|a| a.manifest.version.clone())
}

#[test]
fn the_registry_in_this_repository_is_valid() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("catalog");
    match registry::validate(&folder) {
        Ok(count) => assert!(count >= 2),
        Err(problems) => panic!("catalog/ is invalid:\n{}", problems.join("\n")),
    }
}

#[test]
fn the_validator_refuses_tampering() {
    let entry = Entry::describe(HELLO).unwrap();
    let file = registry::file_name(&entry.id, &entry.version);
    let check = |listing: &Entry, bytes: Option<&[u8]>, extra: Option<&str>| {
        let s = Scratch::new();
        std::fs::create_dir_all(s.0.join("packages")).unwrap();
        std::fs::write(s.0.join("index.json"), index(std::slice::from_ref(listing))).unwrap();
        if let Some(bytes) = bytes {
            std::fs::write(s.0.join("packages").join(&file), bytes).unwrap();
        }
        if let Some(name) = extra {
            std::fs::write(s.0.join("packages").join(name), HELLO).unwrap();
        }
        registry::validate(&s.0).map_err(|p| p.join("\n"))
    };
    assert_eq!(check(&entry, Some(HELLO), None), Ok(1));

    let fails = |result: Result<usize, String>, why: &str| {
        let text = result.expect_err(why);
        assert!(text.contains(why), "{why} not in {text}");
    };
    let mut flipped = HELLO.to_vec();
    *flipped.last_mut().unwrap() ^= 1;
    assert!(check(&entry, Some(&flipped), None).is_err());
    fails(check(&entry, None, None), "missing");
    fails(
        check(&entry, Some(HELLO), Some("stray.pos")),
        "no entry lists",
    );
    fails(
        check(&entry, Some(&package("1.0.0", "")), None),
        "name does not match",
    );
    let tamper = |change: fn(&mut Entry), why: &str| {
        let mut changed = entry.clone();
        change(&mut changed);
        fails(check(&changed, Some(HELLO), None), why);
    };
    tamper(|e| e.size += 1, "size does not match");
    tamper(|e| e.sha256 = "0".repeat(64), "sha256 does not match");
    tamper(
        |e| e.author = "Someone Else".into(),
        "author does not match",
    );
    tamper(
        |e| e.capabilities.push(apps::Capability::Clock),
        "capabilities does not match",
    );
    tamper(|e| e.icon.clear(), "icon does not match");
    tamper(
        |e| e.url = "https://example.org/a.pos".into(),
        "url must be",
    );
    tamper(|e| e.url = "http://example.org/a.pos".into(), "malformed");
}

#[test]
fn an_id_stays_with_its_publisher() {
    let entry = Entry::describe(HELLO).unwrap();
    let file = registry::file_name(&entry.id, &entry.version);
    let check = |publishers: serde_json::Value| {
        let s = Scratch::new();
        std::fs::create_dir_all(s.0.join("packages")).unwrap();
        std::fs::write(s.0.join("packages").join(&file), HELLO).unwrap();
        let listing = serde_json::json!({"format": 1, "publishers": publishers, "apps": [&entry]});
        std::fs::write(s.0.join("index.json"), listing.to_string()).unwrap();
        registry::validate(&s.0).map_err(|p| p.join("\n"))
    };
    // A removed app keeps its pin, and that is allowed.
    let held = serde_json::json!({
        "org.pdl.hello": "Dr. Josh C. Simmons",
        "org.example.gone": "A Tester",
    });
    assert_eq!(check(held), Ok(1));
    let taken = check(serde_json::json!({"org.pdl.hello": "Someone Else"})).unwrap_err();
    assert!(taken.contains("belongs to Someone Else"), "{taken}");
    let unpinned = check(serde_json::json!({})).unwrap_err();
    assert!(unpinned.contains("to publishers"), "{unpinned}");
}

#[test]
fn an_update_that_claims_new_file_types_says_so() {
    let s = Scratch::new();
    s.attach();
    let claim = |version, extensions| {
        custom(
            "org.example.tally",
            "Tally",
            version,
            r#""files""#,
            extensions,
        )
    };
    apps::install(&claim("1.0.0", "")).unwrap();
    let next = claim("1.1.0", r#""txt","log""#);
    let entry = Entry::describe(&next).unwrap();
    let mut w = remote(&entry, next.clone());
    send(&mut w, "update");
    let asked = w.question().expect("a question");
    assert!(asked.contains(".txt (new), .log (new)"), "{asked}");
    press(&mut w, Key::Escape);
    assert_eq!(
        installed_version("org.example.tally").as_deref(),
        Some("1.0.0")
    );
    // A listing that leaves the claim out is refused.
    let mut quiet = entry;
    quiet.extensions.clear();
    assert!(quiet.check(&next).unwrap_err().contains("does not match"));
}

#[test]
fn the_question_names_the_publisher_and_id() {
    let s = Scratch::new();
    s.attach();
    let mut w = Shareware::new(Source::bundled(false));
    send(&mut w, "install");
    settle(&mut w);
    let asked = w.question().expect("a question");
    assert!(
        asked.contains("Author, by its own account: \"Dr. Josh C. Simmons\""),
        "{asked}"
    );
    assert!(asked.contains("App id: org.pdl.hello"), "{asked}");
}

#[test]
fn enter_and_double_click_open_an_outdated_app() {
    let s = Scratch::new();
    s.attach();
    apps::install(&package("1.0.0", "")).unwrap();
    let next = package("1.1.0", "");
    let mut w = remote(&Entry::describe(&next).unwrap(), next);
    assert!(matches!(press(&mut w, Key::Enter), Action::Launch(_)));
    let double = w.event(Event::Down(60, 30, Mouse::Left, Mods::default(), 2), W, H);
    assert!(matches!(double, Action::Launch(_)));
    assert!(!w.asking());
    assert_eq!(
        installed_version("org.example.tally").as_deref(),
        Some("1.0.0")
    );
}

#[test]
fn remove_names_the_app_that_will_be_removed() {
    let s = Scratch::new();
    s.attach();
    apps::install(&custom("org.example.tally", "Ledger", "1.0.0", "", "")).unwrap();
    let other = package("2.0.0", "");
    let mut entry = Entry::describe(&other).unwrap();
    entry.name = "Game".into();
    entry.author = "Somebody Else".into();
    let mut w = remote(&entry, other);
    send(&mut w, "remove");
    let asked = w.question().expect("a question");
    assert!(
        asked.starts_with("Remove Ledger 1.0.0?\nBy A Tester"),
        "{asked}"
    );
    assert!(!asked.contains("Game"), "{asked}");
    // Swapped while the question was up: nothing is deleted.
    let id = AppId::new("org.example.tally").unwrap();
    apps::uninstall(id).unwrap();
    apps::install(&package("1.5.0", "")).unwrap();
    press(&mut w, Key::Tab);
    assert!(refusal(press(&mut w, Key::Enter)).contains("changed after you agreed"));
    assert_eq!(s.packages(), ["org.example.tally.pos"]);
}

#[test]
fn a_listing_cannot_point_somewhere_else() {
    let mut entry = Entry::describe(HELLO).unwrap();
    for url in [
        "https://192.168.0.1/admin",
        "https://raw.githubusercontent.com/someone/else/master/a.pos",
    ] {
        entry.url = url.into();
        let listed = registry::parse(&index(std::slice::from_ref(&entry))).unwrap();
        assert!(listed.is_empty(), "{url}");
    }
}

#[test]
fn look_alike_names_are_refused() {
    let hello = Entry::describe(HELLO).unwrap();
    for twin in ["Hel\u{200B}lo", "Hel lo", "HELLO!"] {
        let other = custom("org.pdl.twin", twin, "1.0.0", "", "");
        let entry = Entry::describe(&other).unwrap();
        let s = Scratch::new();
        std::fs::create_dir_all(s.0.join("packages")).unwrap();
        for (e, bytes) in [(&hello, HELLO), (&entry, other.as_slice())] {
            let file = registry::file_name(&e.id, &e.version);
            std::fs::write(s.0.join("packages").join(file), bytes).unwrap();
        }
        let listing = index(&[hello.clone(), entry]);
        std::fs::write(s.0.join("index.json"), listing).unwrap();
        let why = registry::validate(&s.0).unwrap_err().join("\n");
        assert!(
            why.contains("another app has this name") || why.contains("malformed"),
            "{twin}: {why}"
        );
    }
}

#[test]
fn a_bad_entry_does_not_blank_the_list() {
    let good = Entry::describe(HELLO).unwrap();
    let mut plain_http = Entry::describe(&package("1.0.0", "")).unwrap();
    plain_http.url = "http://example.org/a.pos".into();
    let mut listing: serde_json::Value =
        serde_json::from_slice(&index(&[good.clone(), plain_http, good.clone()])).unwrap();
    listing["apps"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"id": "org.example.future", "capabilities": ["network"]}));
    let entries = registry::parse(&serde_json::to_vec(&listing).unwrap()).unwrap();
    assert_eq!(entries, [good]);
}

#[test]
fn a_seed_installs_offline_and_runs_from_program_manager() {
    let s = Scratch::new();
    let mut d = Desktop::with_folder(640, 480, &s.0);
    d.open_shareware(Source::bundled(false));
    assert_eq!(d.active_title().as_deref(), Some("Shareware"));
    let client = d.active_client().unwrap();
    assert_eq!((client.w, client.h), (W, H));
    let listed = d.render().pixels.clone();

    let key = |d: &mut Desktop, k| {
        d.event(Input::Key(k, Mods::default()));
    };
    // Install asks first. Cancelling writes nothing.
    key(&mut d, Key::Enter);
    // The package is checked away from the desktop's thread.
    wait_for_package(&mut d);
    assert!(d.render().pixels != listed);
    key(&mut d, Key::Escape);
    assert!(s.packages().is_empty());
    key(&mut d, Key::Enter);
    wait_for_package(&mut d);
    assert!(s.packages().is_empty());
    key(&mut d, Key::Enter);
    assert_eq!(s.packages(), ["org.pdl.hello.pos"]);

    d.event(Input::Key(
        Key::Char('w'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    ));
    assert_eq!(d.active_kind(), Some(Kind::Manager));
    d.event(Input::Tick(100));
    // The Applications group is in front with Hello selected.
    key(&mut d, Key::Enter);
    assert_eq!(
        d.active_kind(),
        Some(Kind::App(AppId::new("org.pdl.hello").unwrap()))
    );
}

#[test]
fn an_app_that_asks_for_something_needs_a_deliberate_yes() {
    let s = Scratch::new();
    s.attach();
    let mut w = Shareware::new(Source::bundled(false));
    press(&mut w, Key::Down);
    press(&mut w, Key::Enter);
    settle(&mut w);
    assert!(w.asking());
    // Focus starts on Cancel, so a second Enter grants nothing.
    press(&mut w, Key::Enter);
    assert!(!w.asking());
    assert!(s.packages().is_empty());
    // With the mouse it is two clicks, Install and then Install.
    click(&mut w, 290, H - 49);
    settle(&mut w);
    assert!(w.asking());
    assert!(s.packages().is_empty());
    click(&mut w, 220, 300);
    assert_eq!(s.packages(), ["org.pdl.pixels.pos"]);
    assert_eq!(w.status(), "Pixels 1.0.0 is installed.");
    // Open launches it.
    let pixels = AppId::new("org.pdl.pixels").unwrap();
    assert!(matches!(
        send(&mut w, "open"),
        Action::Launch(Kind::App(id)) if id == pixels
    ));
}

#[test]
fn a_download_with_the_wrong_hash_is_refused() {
    let s = Scratch::new();
    s.attach();
    let bytes = package("1.0.0", "");
    let entry = Entry::describe(&bytes).unwrap();
    let mut wrong = bytes.clone();
    *wrong.last_mut().unwrap() ^= 1;
    let mut w = remote(&entry, wrong);
    send(&mut w, "install");
    let why = refusal(settle(&mut w));
    assert!(why.contains("SHA-256"), "{why}");
    assert!(s.packages().is_empty());
    assert!(apps::list().is_empty());
}

#[test]
fn an_oversized_download_is_refused() {
    let s = Scratch::new();
    s.attach();
    let bytes = package("1.0.0", "");
    let entry = Entry::describe(&bytes).unwrap();
    let mut long = bytes.clone();
    long.push(0);
    let mut w = remote(&entry, long);
    send(&mut w, "install");
    let why = refusal(settle(&mut w));
    assert!(why.contains("larger than the catalog allows"), "{why}");
    assert!(s.packages().is_empty());
}

#[test]
fn a_package_that_asks_for_more_than_listed_is_refused() {
    let s = Scratch::new();
    s.attach();
    let bytes = package("1.0.0", r#""clipboard""#);
    let mut entry = Entry::describe(&bytes).unwrap();
    entry.capabilities.clear();
    let mut w = remote(&entry, bytes);
    send(&mut w, "install");
    let why = refusal(settle(&mut w));
    assert!(why.contains("does not match its catalog entry"), "{why}");
    assert!(s.packages().is_empty());
}

#[test]
fn a_file_type_another_app_holds_is_refused() {
    let s = Scratch::new();
    s.attach();
    let holder = custom(
        "org.example.tally",
        "Tally",
        "1.0.0",
        r#""files""#,
        r#""pix""#,
    );
    apps::install(&holder).unwrap();
    let mut w = Shareware::new(Source::bundled(false));
    press(&mut w, Key::Down);
    send(&mut w, "install");
    let why = refusal(settle(&mut w));
    assert!(why.contains("pix belongs to Tally"), "{why}");
    assert!(!w.asking());
    assert_eq!(s.packages(), ["org.example.tally.pos"]);
}

#[test]
fn update_always_asks_and_remove_removes() {
    let s = Scratch::new();
    s.attach();
    let id = "org.example.tally";
    apps::install(&package("1.0.0", "")).unwrap();

    // Same permissions: it still asks.
    let next = package("1.1.0", "");
    let mut w = remote(&Entry::describe(&next).unwrap(), next);
    send(&mut w, "update");
    assert!(w.asking());
    press(&mut w, Key::Enter);
    assert!(matches!(settle(&mut w), Action::None));
    assert_eq!(installed_version(id).as_deref(), Some("1.1.0"));
    // Nothing left to do at the same version, and no downgrade.
    send(&mut w, "install");
    assert!(!w.asking());
    let old = package("1.0.0", "");
    let mut older = remote(&Entry::describe(&old).unwrap(), old);
    send(&mut older, "install");
    assert!(!older.asking());

    // A new permission is asked about, and no means no.
    let wider = package("2.0.0", r#""clock""#);
    let mut w = remote(&Entry::describe(&wider).unwrap(), wider);
    send(&mut w, "update");
    assert!(w.asking());
    press(&mut w, Key::Escape);
    assert_eq!(installed_version(id).as_deref(), Some("1.1.0"));
    send(&mut w, "update");
    press(&mut w, Key::Tab);
    press(&mut w, Key::Enter);
    settle(&mut w);
    assert_eq!(installed_version(id).as_deref(), Some("2.0.0"));

    send(&mut w, "remove");
    assert!(w.asking());
    press(&mut w, Key::Escape);
    assert_eq!(s.packages(), ["org.example.tally.pos"]);
    send(&mut w, "remove");
    press(&mut w, Key::Tab);
    press(&mut w, Key::Enter);
    assert!(s.packages().is_empty());
    assert_eq!(w.status(), "Tally is removed.");
}

#[test]
fn updating_an_open_app_asks_first() {
    let s = Scratch::new();
    let mut d = Desktop::with_folder(640, 480, &s.0);
    apps::install(&package("1.0.0", "")).unwrap();
    d.launch(Kind::App(AppId::new("org.example.tally").unwrap()));
    let next = package("1.1.0", "");
    let mut w = remote(&Entry::describe(&next).unwrap(), next);
    send(&mut w, "update");
    assert!(
        w.asking(),
        "the new version would take over the open window"
    );
    press(&mut w, Key::Enter);
    settle(&mut w);
    assert_eq!(
        installed_version("org.example.tally").as_deref(),
        Some("1.1.0")
    );
}

#[test]
fn an_app_opened_during_the_download_is_not_taken_over() {
    let s = Scratch::new();
    let mut d = Desktop::with_folder(640, 480, &s.0);
    apps::install(&package("1.0.0", "")).unwrap();
    let next = package("1.1.0", "");
    let mut w = remote(&Entry::describe(&next).unwrap(), next);
    send(&mut w, "update");
    press(&mut w, Key::Enter);
    d.launch(Kind::App(AppId::new("org.example.tally").unwrap()));
    let why = refusal(settle(&mut w));
    assert!(why.contains("changed after you agreed"), "{why}");
    assert_eq!(
        installed_version("org.example.tally").as_deref(),
        Some("1.0.0")
    );
}

#[test]
fn an_update_cannot_change_publisher() {
    let s = Scratch::new();
    s.attach();
    apps::install(&package("1.0.0", "")).unwrap();
    let next = package("1.1.0", "");
    let mut entry = Entry::describe(&next).unwrap();
    entry.author = "Somebody Else".into();
    let mut w = remote(&entry, next);
    send(&mut w, "update");
    press(&mut w, Key::Enter);
    assert!(!w.asking());
    assert_eq!(
        installed_version("org.example.tally").as_deref(),
        Some("1.0.0")
    );
}

#[test]
fn the_live_index_replaces_the_bundled_one_and_a_bad_one_does_not() {
    let s = Scratch::new();
    s.attach();
    let bundled = Source::bundled(false);
    let newer = Entry::describe(&package("3.0.0", "")).unwrap();
    let mut w = Shareware::new(Source {
        fetch: Some(server(index(&[newer]), vec![])),
        ..bundled.clone()
    });
    settle(&mut w);
    assert_eq!(w.listed(), [("org.example.tally", "3.0.0")]);

    for listing in [b"<html>404</html>".to_vec(), vec![b' '; 600 * 1024]] {
        let mut w = Shareware::new(Source {
            fetch: Some(server(listing, vec![])),
            ..bundled.clone()
        });
        settle(&mut w);
        assert_eq!(w.listed().len(), 2);
        assert!(w.status().starts_with("Showing the saved catalog."));
    }
}

#[test]
fn a_stalled_download_does_not_freeze_the_desktop() {
    let s = Scratch::new();
    let entry = Entry::describe(&package("1.0.0", "")).unwrap();
    let (cancelled, seen) = mpsc::channel();
    // Never answers. Reports when it is told to give up.
    let stall: Fetch = Arc::new(move |_, _, cancel: &AtomicBool| {
        while !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = cancelled.send(());
        Err("Stopped.".into())
    });
    let mut d = Desktop::with_folder(640, 480, &s.0);
    d.open_shareware(Source {
        index: index(&[entry]),
        seeds: vec![],
        fetch: Some(stall),
    });
    let started = Instant::now();
    d.event(Input::Key(Key::Enter, Mods::default()));
    d.event(Input::Key(Key::Enter, Mods::default()));
    for n in 1..100 {
        d.event(Input::Tick(n * 50));
        d.render();
    }
    d.launch(Kind::Notepad);
    d.event(Input::Text("still typing".into()));
    assert_eq!(d.active_kind(), Some(Kind::Notepad));
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(seen.try_recv().is_err(), "the download is still waiting");
    assert!(s.packages().is_empty());

    // Closing the window abandons both downloads.
    d.launch(Kind::Shareware);
    d.event(Input::Key(
        Key::Char('w'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    ));
    for _ in 0..2 {
        seen.recv_timeout(Duration::from_secs(30)).unwrap();
    }
}

#[test]
fn file_run_opens_it_and_f1_explains_it() {
    let mut d = Desktop::new(640, 480);
    let mods = Mods {
        alt: true,
        ..Mods::default()
    };
    d.event(Input::Key(Key::Char('f'), mods));
    d.event(Input::Key(Key::Char('r'), Mods::default()));
    d.event(Input::Text("SHAREWARE".into()));
    d.event(Input::Key(Key::Enter, Mods::default()));
    assert_eq!(d.active_kind(), Some(Kind::Shareware));
    let before = d.render().pixels.clone();
    d.event(Input::Key(Key::F(1), Mods::default()));
    assert_eq!(d.active_kind(), Some(Kind::Shareware));
    assert!(d.render().pixels != before, "F1 shows a message box");
}

fn save(d: &mut Desktop, path: &Path) {
    let c = d.render();
    image::RgbImage::from_fn(c.w as u32, c.h as u32, |x, y| {
        let [_, r, g, b] = c.pixels[(x + y * c.w as u32) as usize].to_be_bytes();
        image::Rgb([r, g, b])
    })
    .save(path)
    .unwrap();
}

#[test]
#[ignore = "writes PNGs for the docs; set SHAREWARE_FRAMES"]
fn frames() {
    let out = PathBuf::from(std::env::var_os("SHAREWARE_FRAMES").expect("SHAREWARE_FRAMES"));
    std::fs::create_dir_all(&out).unwrap();
    plausibleos::control::use_brand();
    let s = Scratch::new();
    let mut d = Desktop::with_folder(640, 480, &s.0);
    d.open_shareware(Source::bundled(false));
    save(&mut d, &out.join("Shareware.png"));
    let key = |d: &mut Desktop, k| {
        d.event(Input::Key(k, Mods::default()));
    };
    key(&mut d, Key::Down);
    key(&mut d, Key::Enter);
    wait_for_package(&mut d);
    save(&mut d, &out.join("SharewareAsk.png"));
    key(&mut d, Key::Tab);
    key(&mut d, Key::Enter);
    assert!(!s.packages().is_empty());
    save(&mut d, &out.join("SharewareInstalled.png"));
    // The same list after a newer index arrives.
    let mut entries = registry::parse(&Source::bundled(false).index).unwrap();
    entries[1].version = "1.1.0".into();
    let listing = index(&entries);
    d.event(Input::Key(
        Key::Char('w'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    ));
    d.open_shareware(Source {
        index: listing,
        ..Source::bundled(false)
    });
    key(&mut d, Key::Down);
    save(&mut d, &out.join("SharewareUpdate.png"));
    d.event(Input::Key(
        Key::Char('w'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    ));
    d.event(Input::Tick(100));
    save(&mut d, &out.join("SharewareGroup.png"));
    // Main, with Shareware among the programs.
    let alt = Mods {
        alt: true,
        ..Mods::default()
    };
    d.event(Input::Key(Key::Char('w'), alt));
    key(&mut d, Key::Char('4'));
    // It is on the third row.
    key(&mut d, Key::Down);
    key(&mut d, Key::Down);
    save(&mut d, &out.join("SharewareIcon.png"));
}
