//! Third-party apps, driven through the same messages a native host sends.
//! Hostile guests are written as WebAssembly text so each one shows exactly
//! what it tries. The sample packages come from scripts/build-apps.sh.
#![cfg(feature = "apps")]
use plausibleos::{
    api::*,
    apps::{self, AppId, Package},
    desktop::Desktop,
    gdi::*,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

const HELLO: &[u8] = include_bytes!("apps/hello.pos");
const PIXELS: &[u8] = include_bytes!("apps/pixels.pos");

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("plausible-apps-{}-{n}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn desktop(&self) -> Desktop {
        Desktop::with_folder(640, 480, &self.0)
    }
    fn packages(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(self.0.join("Apps"))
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
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn key(d: &mut Desktop, k: Key) -> Vec<HostAction> {
    d.event(Input::Key(k, Mods::default()))
}
fn cmd(d: &mut Desktop, ch: char) -> Vec<HostAction> {
    let m = Mods {
        cmd: true,
        ..Mods::default()
    };
    d.event(Input::Key(Key::Char(ch), m))
}
fn alt(d: &mut Desktop, ch: char) {
    let m = Mods {
        alt: true,
        ..Mods::default()
    };
    d.event(Input::Key(Key::Char(ch), m));
}
fn typed(d: &mut Desktop, s: &str) {
    for c in s.chars() {
        let k = if c == ' ' {
            Key::Space
        } else {
            Key::Char(c.to_ascii_lowercase())
        };
        key(d, k);
        d.event(Input::Text(c.to_string()));
    }
}
fn run(d: &mut Desktop, command: &str) {
    alt(d, 'f');
    key(d, Key::Char('r'));
    typed(d, command);
    key(d, Key::Enter);
}
fn click(d: &mut Desktop, x: i32, y: i32) {
    d.event(Input::Move(x, y, Mods::default()));
    d.event(Input::Down(x, y, Mouse::Left, Mods::default()));
    d.event(Input::Up(x, y, Mouse::Left, Mods::default()));
}
/// Click at client coordinates of the active window.
fn press(d: &mut Desktop, x: i32, y: i32) {
    let r = d.active_client().unwrap();
    click(d, r.x + x, r.y + y);
}
fn at(d: &mut Desktop, x: i32, y: i32) -> Color {
    let r = d.active_client().unwrap();
    let c = d.render();
    c.pixels[((r.y + y) * c.w + r.x + x) as usize]
}
fn client(d: &mut Desktop) -> Vec<Color> {
    let r = d.active_client().unwrap();
    let c = d.render();
    (r.y..r.bottom())
        .flat_map(|y| (r.x..r.right()).map(move |x| (x, y)))
        .map(|(x, y)| c.pixels[(y * c.w + x) as usize])
        .collect()
}
fn wait(d: &mut Desktop, clock: &mut u64, ms: u64) {
    for _ in 0..ms / 50 {
        *clock += 50;
        d.event(Input::Tick(*clock));
    }
}
fn kind(id: &str) -> Kind {
    Kind::App(AppId::new(id).unwrap())
}

/// A package around a module written as text. The three required exports are
/// supplied unless the body defines them.
fn guest(id: &str, capabilities: &str, body: &str) -> Vec<u8> {
    build(id, capabilities, body).unwrap().encode().unwrap()
}
fn build(id: &str, capabilities: &str, body: &str) -> Result<Package, String> {
    let mut module = format!("(module {body}\n");
    for (name, default) in [
        ("memory", "(memory (export \"memory\") 1)"),
        ("pos_init", "(func (export \"pos_init\"))"),
        (
            "pos_event",
            "(func (export \"pos_event\") (param i32 i32 i32 i32 i32) (result i32) i32.const 0)",
        ),
        ("pos_draw", "(func (export \"pos_draw\") (param i32 i32))"),
    ] {
        if !body.contains(&format!("(export \"{name}\")")) {
            module += default;
        }
    }
    module.push(')');
    let manifest = format!(
        r#"{{"abi":1,"id":"{id}","name":"Guest","version":"1.0.0",
            "window":{{"width":200,"height":100}},"capabilities":[{capabilities}]}}"#
    );
    Package::from_parts(manifest.as_bytes(), &wat::parse_str(module).unwrap(), None)
}
/// A guest that fills its window with one color.
fn painted(id: &str, color: u32) -> Vec<u8> {
    guest(
        id,
        "",
        &format!(
            r#"(import "pos" "fill" (func $fill (param i32 i32 i32 i32 i32)))
            (func (export "pos_draw") (param i32 i32)
              (call $fill (i32.const 0) (i32.const 0) (local.get 0) (local.get 1) (i32.const {color})))"#
        ),
    )
}

#[test]
fn installed_app_runs_from_program_manager_and_survives_a_restart() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    let id = apps::install(HELLO).unwrap();
    assert_eq!(id.as_str(), "org.pdl.hello");
    assert_eq!(s.packages(), ["org.pdl.hello.pos"]);
    wait(&mut d, &mut clock, 100);

    // The new Applications group is in front with Hello selected.
    key(&mut d, Key::Enter);
    assert_eq!(d.active_kind(), Some(Kind::App(id)));
    assert_eq!(d.active_title().as_deref(), Some("Hello"));
    let r = d.active_client().unwrap();
    assert_eq!((r.w, r.h), (260, 110));

    // Pressing the drawn button repaints the counter. Elsewhere does not.
    let before = client(&mut d);
    assert_eq!(before[0], GRAY);
    press(&mut d, 200, 100);
    assert_eq!(client(&mut d), before);
    press(&mut d, 60, 76);
    assert_ne!(client(&mut d), before);

    // A menu command reaches the guest and its message box appears.
    let plain = d.render().pixels.clone();
    alt(&mut d, 'h');
    key(&mut d, Key::Char('a'));
    assert!(d.render().pixels != plain);
    key(&mut d, Key::Enter);
    alt(&mut d, 'f');
    key(&mut d, Key::Char('x'));
    assert_eq!(d.active_kind(), Some(Kind::Manager));

    // A new session finds it again, by icon and by File, Run.
    drop(d);
    let mut d = s.desktop();
    assert_eq!(apps::list().len(), 1);
    run(&mut d, "org.pdl.hello");
    assert_eq!(d.active_kind(), Some(Kind::App(id)));

    // Removing it leaves the open window alone and ends new launches.
    apps::uninstall(id).unwrap();
    assert!(s.packages().is_empty());
    wait(&mut d, &mut clock, 100);
    assert_eq!(d.active_kind(), Some(Kind::App(id)));
    cmd(&mut d, 'w');
    let mut d = s.desktop();
    run(&mut d, "org.pdl.hello");
    assert_ne!(d.active_kind(), Some(Kind::App(id)));
}

#[test]
fn a_layout_saved_with_apps_loads_after_they_are_gone() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    apps::install(HELLO).unwrap();
    wait(&mut d, &mut clock, 100);
    let with_app = d.render().pixels.clone();
    drop(d);
    let mut d = s.desktop();
    wait(&mut d, &mut clock, 50);
    assert!(d.render().pixels == with_app);
    drop(d);
    fs::remove_dir_all(s.0.join("Apps")).unwrap();
    let mut d = s.desktop();
    wait(&mut d, &mut clock, 50);
    let without = d.render().pixels.clone();
    assert!(without != with_app);
    // Same as a profile that never saw an app.
    let fresh = Scratch::new();
    assert!(fresh.desktop().render().pixels == without);
}

#[test]
fn deleting_the_last_shortcut_uninstalls_the_app() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    apps::install(HELLO).unwrap();
    wait(&mut d, &mut clock, 100);
    key(&mut d, Key::Delete);
    key(&mut d, Key::Escape);
    assert_eq!(s.packages().len(), 1);
    key(&mut d, Key::Delete);
    key(&mut d, Key::Enter);
    assert!(s.packages().is_empty());
    assert!(apps::list().is_empty());
}

#[test]
fn pixels_draws_saves_opens_and_copies() {
    let s = Scratch::new();
    let mut d = s.desktop();
    apps::install(PIXELS).unwrap();
    run(&mut d, "org.pdl.pixels");
    assert_eq!(d.active_title().as_deref(), Some("Pixels - (Untitled)"));

    // Cell 0,0 is 12 pixels wide at 12,12. Ink starts out black.
    assert_eq!(at(&mut d, 17, 17), WHITE);
    press(&mut d, 17, 17);
    assert_eq!(at(&mut d, 17, 17), BLACK);
    // Pick the second swatch and drag across three cells of row two.
    press(&mut d, 12 + 192 + 16 + 24 + 8, 20);
    let r = d.active_client().unwrap();
    let none = Mods::default();
    d.event(Input::Down(r.x + 17, r.y + 29, Mouse::Left, none));
    d.event(Input::Move(r.x + 29, r.y + 29, none));
    d.event(Input::Move(r.x + 41, r.y + 29, none));
    d.event(Input::Up(r.x + 41, r.y + 29, Mouse::Left, none));
    assert_eq!(at(&mut d, 41, 29), PALETTE[1]);

    let copied = cmd(&mut d, 'c')
        .into_iter()
        .find_map(|a| match a {
            HostAction::SetClipboard(s) => Some(s),
            _ => None,
        })
        .unwrap();
    assert!(copied.starts_with("0fffffffffffffff\n111fffff"));

    // Save goes through the common dialog, which owns the path.
    let path = s.0.join("face.pix");
    cmd(&mut d, 's');
    assert!(d.file_dialog_open());
    cmd(&mut d, 'a');
    typed(&mut d, path.to_str().unwrap());
    key(&mut d, Key::Enter);
    assert_eq!(fs::read_to_string(&path).unwrap(), copied);
    assert_eq!(d.active_title().as_deref(), Some("Pixels - face.pix"));

    // The extension now opens the app. A file it refuses is not opened.
    cmd(&mut d, 'w');
    assert_eq!(d.active_kind(), Some(Kind::Manager));
    d.event(Input::Drop(path));
    assert_eq!(d.active_title().as_deref(), Some("Pixels - face.pix"));
    assert_eq!(at(&mut d, 41, 29), PALETTE[1]);
    cmd(&mut d, 'w');
    let bad = s.0.join("bad.pix");
    fs::write(&bad, "not a picture").unwrap();
    d.event(Input::Drop(bad));
    assert_eq!(d.active_kind(), Some(Kind::Manager));
}

#[test]
fn a_looping_guest_is_stopped_and_the_desktop_carries_on() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    let spin = "(loop $l (br $l))";
    let event = format!(
        r#"(func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32)
             (if (i32.eq (local.get 0) (i32.const 1)) (then {spin})) (i32.const 0))"#
    );
    let draw = format!(r#"(func (export "pos_draw") (param i32 i32) {spin})"#);
    let init = format!(r#"(func (export "pos_init") {spin})"#);
    let start = format!(r#"(func $s {spin}) (start $s)"#);
    for (id, body) in [
        ("test.loop.event", &event),
        ("test.loop.draw", &draw),
        ("test.loop.init", &init),
        ("test.loop.start", &start),
    ] {
        apps::install(&guest(id, "", body)).unwrap();
        let began = Instant::now();
        run(&mut d, id);
        assert_eq!(d.active_kind(), Some(kind(id)), "{id}");
        press(&mut d, 5, 5);
        d.render();
        wait(&mut d, &mut clock, 100);
        assert!(began.elapsed() < Duration::from_secs(20), "{id}");
        let fault = apps::status(AppId::new(id).unwrap()).fault.unwrap();
        assert!(fault.contains("too long"), "{id}: {fault}");
        // The message box takes Enter. Then the window closes normally.
        key(&mut d, Key::Enter);
        assert_eq!(d.active_kind(), Some(kind(id)), "{id}");
        cmd(&mut d, 'w');
        assert_eq!(d.active_kind(), Some(Kind::Manager), "{id}");
    }
    run(&mut d, "notepad");
    assert_eq!(d.active_kind(), Some(Kind::Notepad));
}

#[test]
fn a_greedy_guest_is_stopped() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    let grow = r#"(func (export "pos_init") (drop (memory.grow (i32.const 300))))"#;
    apps::install(&guest("test.greedy", "", grow)).unwrap();
    run(&mut d, "test.greedy");
    wait(&mut d, &mut clock, 50);
    let status = apps::status(AppId::new("test.greedy").unwrap());
    assert!(status.fault.unwrap().contains("16 MB of memory"));
    key(&mut d, Key::Enter);
    cmd(&mut d, 'w');
    assert_eq!(d.active_kind(), Some(Kind::Manager));
    // Below the cap is fine.
    let grow = r#"(func (export "pos_init")
        (if (i32.eq (memory.grow (i32.const 200)) (i32.const -1)) (then unreachable)))"#;
    apps::install(&guest("test.modest", "", grow)).unwrap();
    run(&mut d, "test.modest");
    assert_eq!(apps::status(AppId::new("test.modest").unwrap()).fault, None);
    // A module that starts out over the cap never installs.
    let error = build("test.huge", "", r#"(memory (export "memory") 300)"#).unwrap_err();
    assert!(error.contains("more memory"), "{error}");
}

#[test]
fn expensive_drawing_is_charged_to_the_guest() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let body = r#"(import "pos" "fill" (func $f (param i32 i32 i32 i32 i32)))
      (func (export "pos_draw") (param i32 i32) (loop $l
        (call $f (i32.const 0) (i32.const 0) (i32.const 9999) (i32.const 9999) (i32.const 1))
        (br $l)))"#;
    apps::install(&guest("test.painter", "", body)).unwrap();
    let began = Instant::now();
    run(&mut d, "test.painter");
    d.render();
    assert!(began.elapsed() < Duration::from_secs(20));
    let status = apps::status(AppId::new("test.painter").unwrap());
    assert!(status.fault.unwrap().contains("too long"));
}

#[test]
fn bad_pointers_and_misuse_stop_the_guest_only() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    for (id, capability, body, reason) in [
        (
            "test.pointer",
            "",
            r#"(import "pos" "log" (func $f (param i32 i32)))
               (func (export "pos_init") (call $f (i32.const 65530) (i32.const 100)))"#,
            "outside its own memory",
        ),
        (
            "test.negative",
            "",
            r#"(import "pos" "set_title" (func $f (param i32 i32)))
               (func (export "pos_init") (call $f (i32.const -4) (i32.const -4)))"#,
            "outside its own memory",
        ),
        (
            "test.early",
            "",
            r#"(import "pos" "clip_pop" (func $f)) (func (export "pos_init") (call $f))"#,
            "outside pos_draw",
        ),
        (
            "test.recursion",
            "",
            r#"(func $f (call $f)) (func (export "pos_init") (call $f))"#,
            "stack",
        ),
        (
            "test.nagger",
            "",
            r#"(import "pos" "message" (func $m (param i32 i32) (result i32)))
               (import "pos" "set_timer" (func $t (param i32)))
               (func (export "pos_init") (call $t (i32.const 50)))
               (func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32)
                 (call $m (i32.const 0) (i32.const 1)))"#,
            "message boxes",
        ),
    ] {
        apps::install(&guest(id, capability, body)).unwrap();
        run(&mut d, id);
        for _ in 0..12 {
            wait(&mut d, &mut clock, 100);
            key(&mut d, Key::Enter);
        }
        let fault = apps::status(AppId::new(id).unwrap()).fault;
        assert!(
            fault.as_ref().is_some_and(|f| f.contains(reason)),
            "{id}: {fault:?}"
        );
        cmd(&mut d, 'w');
        assert_eq!(d.active_kind(), Some(Kind::Manager), "{id}");
    }
}

#[test]
fn a_guest_has_no_way_to_name_a_file_or_a_host() {
    // Everything a module can reach is in this list. No parameter anywhere
    // is a path, an address or a URL.
    for i in apps::abi::IMPORTS {
        for word in ["path", "url", "host", "addr", "socket", "exec", "env"] {
            assert!(
                !i.name.contains(word) && !i.params.contains(&word),
                "{}",
                i.name
            );
        }
    }
    for import in [
        r#"(import "wasi_snapshot_preview1" "fd_write" (func (param i32 i32 i32 i32) (result i32)))"#,
        r#"(import "wasi_snapshot_preview1" "path_open" (func (param i32 i32) (result i32)))"#,
        r#"(import "env" "system" (func (param i32) (result i32)))"#,
        r#"(import "pos" "socket" (func (param i32) (result i32)))"#,
        r#"(import "env" "table" (table 1 funcref))"#,
        r#"(import "pos" "fill" (global i32))"#,
        r#"(import "pos" "fill" (func (param i64)))"#,
    ] {
        let error = build("test.escape", r#""files","clipboard","clock""#, import).unwrap_err();
        assert!(error.contains("imports"), "{error}");
    }
    // Capabilities are checked at install time, by name.
    for (capability, import) in [
        ("files", r#"(import "pos" "file_open" (func (result i32)))"#),
        (
            "clipboard",
            r#"(import "pos" "clipboard_paste" (func (result i32)))"#,
        ),
        (
            "clock",
            r#"(import "pos" "local_time" (func (param i32) (result i32)))"#,
        ),
    ] {
        let error = build("test.quiet", "", import).unwrap_err();
        assert!(
            error.contains(&format!("the {capability} capability")),
            "{error}"
        );
        build("test.asks", &format!("\"{capability}\""), import).unwrap();
    }
}

#[test]
fn dialogs_and_the_clipboard_need_a_user_action() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    // Asks for the clipboard and a file on every tick, and on every paste.
    let body = r#"(import "pos" "clipboard_paste" (func $p (result i32)))
      (import "pos" "file_open" (func $o (result i32)))
      (import "pos" "set_timer" (func $t (param i32)))
      (func (export "pos_init") (call $t (i32.const 50)))
      (func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32)
        (drop (call $p)) (drop (call $o)) (i32.const 0))"#;
    apps::install(&guest("test.snoop", r#""files","clipboard""#, body)).unwrap();
    run(&mut d, "test.snoop");
    for _ in 0..20 {
        clock += 50;
        let host = d.event(Input::Tick(clock));
        assert!(host.iter().all(|a| matches!(a, HostAction::Redraw)));
        assert!(!d.file_dialog_open());
    }
    // A key press is a user action, and yields exactly one of each.
    let host = key(&mut d, Key::Char('x'));
    assert!(matches!(host[..], [HostAction::GetClipboard]));
    assert!(d.event(Input::Paste("secret".into())).is_empty());
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in files {
        z.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(data).unwrap();
    }
    z.finish().unwrap().into_inner()
}

#[test]
fn a_malformed_package_is_rejected_and_writes_nothing() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let good =
        br#"{"abi":1,"id":"a.b","name":"A","version":"1.0.0","window":{"width":99,"height":99}}"#;
    let text = |s: &str, from: &str, to: &str| s.replace(from, to).into_bytes();
    let base = std::str::from_utf8(good).unwrap();
    let wasm = wat::parse_str(
        r#"(module (memory (export "memory") 1) (func (export "pos_init"))
           (func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32) i32.const 0)
           (func (export "pos_draw") (param i32 i32)))"#,
    )
    .unwrap();
    let bomb = vec![0; apps::MODULE_LIMIT + 1];
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", vec![]),
        ("noise", vec![0x5a; 4000]),
        ("truncated", HELLO[..HELLO.len() / 2].into()),
        ("no module", zip(&[("manifest.json", good)])),
        ("no manifest", zip(&[("app.wasm", &wasm)])),
        (
            "junk module",
            zip(&[("manifest.json", good), ("app.wasm", b"\0asmjunk")]),
        ),
        (
            "no exports",
            zip(&[("manifest.json", good), ("app.wasm", b"\0asm\x01\0\0\0")]),
        ),
        (
            "too big",
            zip(&[("manifest.json", good), ("app.wasm", &bomb)]),
        ),
        (
            "junk icon",
            zip(&[
                ("manifest.json", good),
                ("app.wasm", &wasm),
                ("icon.png", b"x"),
            ]),
        ),
        (
            "extra",
            zip(&[
                ("manifest.json", good),
                ("app.wasm", &wasm),
                ("run.sh", b"x"),
            ]),
        ),
        (
            "traversal",
            zip(&[
                ("manifest.json", good),
                ("app.wasm", &wasm),
                ("../../evil", b"x"),
            ]),
        ),
        (
            "bad id",
            zip(&[
                ("manifest.json", &text(base, "a.b", "../a.b")),
                ("app.wasm", &wasm),
            ]),
        ),
        (
            "newer abi",
            zip(&[
                ("manifest.json", &text(base, ":1,", ":2,")),
                ("app.wasm", &wasm),
            ]),
        ),
        (
            "unknown field",
            zip(&[
                ("manifest.json", &text(base, "\"abi\"", "\"net\":1,\"abi\"")),
                ("app.wasm", &wasm),
            ]),
        ),
        (
            "unknown capability",
            zip(&[
                (
                    "manifest.json",
                    &text(base, "\"abi\"", "\"capabilities\":[\"network\"],\"abi\""),
                ),
                ("app.wasm", &wasm),
            ]),
        ),
        (
            "huge window",
            zip(&[
                ("manifest.json", &text(base, "99", "99999")),
                ("app.wasm", &wasm),
            ]),
        ),
    ];
    for (name, bytes) in &cases {
        assert!(apps::install(bytes).is_err(), "{name}");
        assert!(!s.0.join("Apps").exists(), "{name}");
    }
    // The control case, so the list above fails for the right reasons.
    let ok = zip(&[("manifest.json", good), ("app.wasm", &wasm)]);
    apps::install(&ok).unwrap();
    // A bad update leaves the installed copy byte for byte.
    let installed = fs::read(s.0.join("Apps/a.b.pos")).unwrap();
    let bad = zip(&[("manifest.json", good), ("app.wasm", b"\0asmjunk")]);
    assert!(apps::install(&bad).is_err());
    assert_eq!(fs::read(s.0.join("Apps/a.b.pos")).unwrap(), installed);
    assert_eq!(s.packages(), ["a.b.pos"]);

    // Dropping a package on the desktop runs the same check.
    let file = s.0.join("bad.pos");
    fs::write(&file, &bad).unwrap();
    d.event(Input::Drop(file));
    assert_eq!(s.packages(), ["a.b.pos"]);
    key(&mut d, Key::Enter);
    let file = s.0.join("hello.pos");
    fs::write(&file, HELLO).unwrap();
    d.event(Input::Drop(file));
    assert_eq!(s.packages(), ["a.b.pos", "org.pdl.hello.pos"]);
}

#[test]
fn reload_swaps_behavior_and_keeps_the_window() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    apps::install(&painted("test.swap", 0xff0000)).unwrap();
    run(&mut d, "test.swap");
    assert_eq!(at(&mut d, 50, 50), 0xff0000);
    let place = d.active_client().unwrap();

    // Installing alone changes nothing on screen. Reload does.
    let id = apps::install(&painted("test.swap", 0x00ff00)).unwrap();
    wait(&mut d, &mut clock, 100);
    assert_eq!(at(&mut d, 50, 50), 0xff0000);
    assert_eq!(apps::reload(id), Ok(1));
    wait(&mut d, &mut clock, 50);
    assert_eq!(at(&mut d, 50, 50), 0x00ff00);
    assert_eq!(d.active_kind(), Some(Kind::App(id)));
    assert_eq!(d.active_client(), Some(place));
    assert_eq!(apps::status(id).windows, 1);

    // A new version that cannot paint is refused by the window and the disk.
    let broken = guest(
        "test.swap",
        "",
        r#"(func (export "pos_draw") (param i32 i32) unreachable)"#,
    );
    let error = apps::install_and_reload(&broken).unwrap_err();
    assert!(error.contains("crashed"), "{error}");
    wait(&mut d, &mut clock, 50);
    assert_eq!(at(&mut d, 50, 50), 0x00ff00);
    assert_eq!(apps::status(id).fault, None);
    assert_eq!(apps::reload(id), Ok(1));

    // A stopped window comes back to life.
    apps::install(&broken).unwrap();
    cmd(&mut d, 'w');
    run(&mut d, "test.swap");
    d.render();
    assert!(apps::status(id).fault.is_some());
    wait(&mut d, &mut clock, 50);
    key(&mut d, Key::Enter);
    let (_, windows) = apps::install_and_reload(&painted("test.swap", 0x0000ff)).unwrap();
    assert_eq!(windows, 1);
    wait(&mut d, &mut clock, 50);
    assert_eq!(at(&mut d, 50, 50), 0x0000ff);
}

#[test]
fn reload_hands_over_the_document() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    let id = apps::install(PIXELS).unwrap();
    let path = s.0.join("dot.pix");
    fs::write(&path, format!("3{}", "f".repeat(255))).unwrap();
    d.event(Input::Drop(path.clone()));
    press(&mut d, 17 + 12, 17);
    assert_eq!(apps::reload(id), Ok(1));
    wait(&mut d, &mut clock, 50);
    assert_eq!(d.active_title().as_deref(), Some("Pixels - dot.pix"));
    assert_eq!(at(&mut d, 17, 17), PALETTE[3]);
    assert_eq!(at(&mut d, 17 + 12, 17), BLACK);
    // The unsaved edit and the path both survived. Save needs no dialog.
    cmd(&mut d, 's');
    assert!(!d.file_dialog_open());
    assert!(fs::read_to_string(&path).unwrap().starts_with("30ff"));
}

#[test]
fn apps_follow_the_dark_scheme_and_keep_their_pictures() {
    use plausibleos::control;
    let s = Scratch::new();
    let mut d = s.desktop();
    apps::install(PIXELS).unwrap();
    run(&mut d, "org.pdl.pixels");
    // The preview is a bitmap. The panel around it is a system color.
    let (panel, preview) = ((300, 200), (12 + 192 + 16 + 48 + 16 + 4, 34));
    assert_eq!(at(&mut d, panel.0, panel.1), GRAY);
    assert_eq!(at(&mut d, preview.0, preview.1), WHITE);
    control::use_brand();
    assert_eq!(at(&mut d, panel.0, panel.1), control::brand_color(GRAY));
    assert_eq!(at(&mut d, preview.0, preview.1), WHITE);
}

#[test]
fn headless_desktops_have_no_apps_folder() {
    let mut d = Desktop::new(640, 480);
    let stock = d.render().pixels.clone();
    assert!(apps::install(HELLO).is_err());
    d.event(Input::Tick(50));
    assert_eq!(d.render().pixels, stock);
    // A preview needs no folder and installs nothing.
    d.preview_app(Package::parse(HELLO).unwrap()).unwrap();
    assert_eq!(d.active_title().as_deref(), Some("Hello"));
    assert!(apps::list().is_empty());
}
