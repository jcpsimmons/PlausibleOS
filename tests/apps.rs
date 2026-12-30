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
/// Replace an installed app, as if the user had said yes.
fn update(bytes: &[u8]) -> AppId {
    apps::install_approved(&Package::parse(bytes).unwrap()).unwrap()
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
    key(&mut d, Key::Char('y'));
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
    let id = update(&painted("test.swap", 0x00ff00));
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
    let error = apps::install_and_reload_approved(&Package::parse(&broken).unwrap()).unwrap_err();
    assert!(error.contains("crashed"), "{error}");
    wait(&mut d, &mut clock, 50);
    assert_eq!(at(&mut d, 50, 50), 0x00ff00);
    assert_eq!(apps::status(id).fault, None);
    assert_eq!(apps::reload(id), Ok(1));

    // A stopped window comes back to life.
    update(&broken);
    cmd(&mut d, 'w');
    run(&mut d, "test.swap");
    d.render();
    assert!(apps::status(id).fault.is_some());
    wait(&mut d, &mut clock, 50);
    key(&mut d, Key::Enter);
    let blue = Package::parse(&painted("test.swap", 0x0000ff)).unwrap();
    let (_, windows) = apps::install_and_reload_approved(&blue).unwrap();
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

#[test]
fn one_click_does_not_renew_itself_through_document_events() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    // Mouse down starts it. Every New file event tries to start it again.
    let body = r#"(import "pos" "clipboard_paste" (func $p (result i32)))
      (import "pos" "clipboard_copy" (func $c (param i32 i32) (result i32)))
      (import "pos" "file_new" (func $n (result i32)))
      (func (export "pos_event") (param $k i32) (param i32 i32 i32 i32) (result i32)
        (if (i32.or (i32.eq (local.get $k) (i32.const 1)) (i32.eq (local.get $k) (i32.const 12)))
          (then (drop (call $p)) (drop (call $c (i32.const 0) (i32.const 1))) (drop (call $n))))
        (i32.const 0))"#;
    apps::install(&guest("test.renew", r#""files","clipboard""#, body)).unwrap();
    run(&mut d, "test.renew");
    let r = d.active_client().unwrap();
    let mut host = d.event(Input::Down(r.x + 5, r.y + 5, Mouse::Left, Mods::default()));
    host.extend(d.event(Input::Up(r.x + 5, r.y + 5, Mouse::Left, Mods::default())));
    for _ in 0..60 {
        clock += 50;
        host.extend(d.event(Input::Tick(clock)));
    }
    let count = |f: fn(&HostAction) -> bool| host.iter().filter(|a| f(a)).count();
    assert_eq!(count(|a| matches!(a, HostAction::GetClipboard)), 1);
    assert_eq!(count(|a| matches!(a, HostAction::SetClipboard(_))), 1);
}

#[test]
fn document_events_do_not_reset_the_message_box_limit() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    let body = r#"(import "pos" "message" (func $m (param i32 i32) (result i32)))
      (import "pos" "file_new" (func $n (result i32)))
      (func (export "pos_event") (param $k i32) (param i32 i32 i32 i32) (result i32)
        (if (i32.or (i32.eq (local.get $k) (i32.const 1)) (i32.eq (local.get $k) (i32.const 12)))
          (then (drop (call $m (i32.const 0) (i32.const 1))) (drop (call $n))))
        (i32.const 0))"#;
    let id = apps::install(&guest("test.modal", r#""files""#, body)).unwrap();
    run(&mut d, "test.modal");
    press(&mut d, 5, 5);
    // Escape answers each box without counting as input to the app.
    for _ in 0..40 {
        wait(&mut d, &mut clock, 100);
        key(&mut d, Key::Escape);
    }
    assert!(apps::status(id).windows == 1);
    wait(&mut d, &mut clock, 100);
    let before = d.render().pixels.clone();
    wait(&mut d, &mut clock, 200);
    assert!(d.render().pixels == before, "a message box came back");
    cmd(&mut d, 'w');
    assert_eq!(d.active_kind(), Some(Kind::Manager));
}

#[test]
fn painting_cannot_rearm_itself_or_starve_the_desktop() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let mut clock = 0;
    let imports = r#"(import "pos" "redraw" (func $r)) (import "pos" "log" (func $l (param i32 i32)))
      (import "pos" "set_timer" (func $t (param i32)))"#;
    let paints = |d: &mut Desktop, clock: &mut u64, id: AppId| {
        for _ in 0..40 {
            *clock += 50;
            d.event(Input::Tick(*clock));
            d.render();
        }
        apps::status(id).log.len()
    };
    let rearm = format!(
        r#"{imports} (func (export "pos_draw") (param i32 i32)
          (call $l (i32.const 0) (i32.const 1)) (call $r))"#
    );
    let id = apps::install(&guest("test.rearm", "", &rearm)).unwrap();
    run(&mut d, "test.rearm");
    let n = paints(&mut d, &mut clock, id);
    assert!(n <= 2, "{n} paints");
    cmd(&mut d, 'w');

    // About half the allowance per paint, asked for on every tick. Two
    // seconds leave room for a handful.
    let heavy = format!(
        r#"{imports} (func (export "pos_init") (call $t (i32.const 50)))
        (func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32) (call $r) (i32.const 0))
        (func (export "pos_draw") (param i32 i32) (local $i i32)
          (call $l (i32.const 0) (i32.const 1))
          (loop $s (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br_if $s (i32.lt_u (local.get $i) (i32.const 5000000)))))"#
    );
    let id = apps::install(&guest("test.heavy", "", &heavy)).unwrap();
    run(&mut d, "test.heavy");
    let n = paints(&mut d, &mut clock, id);
    assert_eq!(apps::status(id).fault, None);
    assert!((2..=12).contains(&n), "{n} paints");
    cmd(&mut d, 'w');

    // A trap after redraw leaves nothing asking for frames.
    let trap = format!(
        r#"{imports} (func (export "pos_event") (param $k i32) (param i32 i32 i32 i32) (result i32)
          (if (i32.eq (local.get $k) (i32.const 1)) (then (call $r) unreachable)) (i32.const 0))"#
    );
    let id = apps::install(&guest("test.trap", "", &trap)).unwrap();
    run(&mut d, "test.trap");
    press(&mut d, 5, 5);
    wait(&mut d, &mut clock, 50);
    key(&mut d, Key::Enter);
    assert!(apps::status(id).fault.is_some());
    let mut frames = 0;
    for _ in 0..40 {
        clock += 50;
        frames += d.event(Input::Tick(clock)).len();
        d.render();
    }
    // The ordinary caret interval is every 500 ms.
    assert!(frames <= 5, "{frames} frames");
}

#[test]
fn replacing_an_app_takes_a_yes_and_names_new_access() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let old = painted("test.owner", 0xff0000);
    let id = apps::install(&old).unwrap();
    let saved = fs::read(s.0.join("Apps/test.owner.pos")).unwrap();
    run(&mut d, "test.owner");
    let new = guest(
        "test.owner",
        r#""files","clipboard""#,
        r#"(import "pos" "fill" (func $fill (param i32 i32 i32 i32 i32)))
        (func (export "pos_draw") (param i32 i32)
          (call $fill (i32.const 0) (i32.const 0) (local.get 0) (local.get 1) (i32.const 255)))"#,
    );
    let package = Package::parse(&new).unwrap();

    // The plain entry points refuse. The question says what would change.
    assert!(
        apps::install(&new)
            .unwrap_err()
            .contains("already installed")
    );
    assert!(apps::install_package(&package).is_err());
    let r = apps::replacement(&package).unwrap();
    assert_eq!((r.id, r.windows), (id, 1));
    let question = r.question();
    for part in [
        "test.owner",
        "New access: files, clipboard",
        "The app is open",
    ] {
        assert!(question.contains(part), "{question}");
    }
    assert!(apps::replacement(&Package::parse(HELLO).unwrap()).is_none());

    // Enter and Escape both mean No.
    let file = s.0.join("new.pos");
    fs::write(&file, &new).unwrap();
    for answer in [Key::Enter, Key::Escape, Key::Char('n')] {
        d.event(Input::Drop(file.clone()));
        key(&mut d, answer);
        assert_eq!(fs::read(s.0.join("Apps/test.owner.pos")).unwrap(), saved);
        assert_eq!(at(&mut d, 50, 50), 0xff0000);
    }
    d.event(Input::Drop(file));
    key(&mut d, Key::Char('y'));
    key(&mut d, Key::Enter);
    assert_ne!(fs::read(s.0.join("Apps/test.owner.pos")).unwrap(), saved);
    d.event(Input::Tick(50));
    assert_eq!(at(&mut d, 50, 50), 255);
    assert_eq!(apps::list()[0].manifest.capabilities.len(), 2);
}

#[test]
fn an_app_cannot_take_the_name_of_the_desktop_or_a_built_in_program() {
    let wasm = wat::parse_str(
        r#"(module (memory (export "memory") 1) (func (export "pos_init"))
           (func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32) i32.const 0)
           (func (export "pos_draw") (param i32 i32)))"#,
    )
    .unwrap();
    let named = |name: &str| {
        let manifest = format!(
            r#"{{"abi":1,"id":"test.name","name":"{name}","version":"1.0.0",
                "window":{{"width":200,"height":100}}}}"#
        );
        Package::from_parts(manifest.as_bytes(), &wasm, None).map(|_| ())
    };
    for bad in [
        "Program Manager",
        "PROGRAM MANAGER",
        "ProgramManager",
        "Program\u{200b} Manager",
        "PlausibleOS",
        "plausible os",
        "Notepad",
        "File Manager",
        "Control Panel",
        "Task List",
        " PlausibleOS ",
        "Software Update",
        "Net Send",
        "Janus Patience",
        "declassify",
        "PDL Webring",
    ] {
        assert!(named(bad).is_err(), "{bad}");
    }
    for good in ["Hello", "Pixels", "Notepad Plus", "My Program Manager"] {
        named(good).unwrap();
    }
    // A window title cannot borrow one either.
    let s = Scratch::new();
    let mut d = s.desktop();
    let body = r#"(import "pos" "set_title" (func $t (param i32 i32)))
      (data (i32.const 0) "Program Manager")
      (func (export "pos_init") (call $t (i32.const 0) (i32.const 15)))"#;
    apps::install(&guest("test.pose", "", body)).unwrap();
    run(&mut d, "test.pose");
    assert_eq!(d.active_title().as_deref(), Some("Guest"));
}

/// A package that only makes claims, with a manifest the test spells out.
fn claiming(id: &str, name: &str, extensions: &str) -> Package {
    let manifest = format!(
        r#"{{"abi":1,"id":"{id}","name":"{name}","version":"2.1.0","author":"A. Stranger",
            "window":{{"width":200,"height":100}},
            "capabilities":["files","clock"],"extensions":[{extensions}]}}"#
    );
    let wasm = wat::parse_str(
        r#"(module (memory (export "memory") 1) (func (export "pos_init"))
           (func (export "pos_event") (param i32 i32 i32 i32 i32) (result i32) i32.const 0)
           (func (export "pos_draw") (param i32 i32)))"#,
    )
    .unwrap();
    Package::from_parts(manifest.as_bytes(), &wasm, None).unwrap()
}

#[test]
fn opening_a_new_package_asks_and_shows_what_it_claims() {
    let s = Scratch::new();
    let mut d = s.desktop();
    let p = claiming("test.fresh", "Fresh", r#""abc","txt""#);
    let question = apps::install_question(&p);
    for part in [
        "Install Fresh 2.1.0?",
        "App id: test.fresh",
        "Access: files, clock",
        "File types: abc, txt",
        "Built-in programs still open: txt",
        "\"A. Stranger\"",
    ] {
        assert!(question.contains(part), "{question}");
    }
    let file = s.0.join("fresh.pos");
    fs::write(&file, p.encode().unwrap()).unwrap();
    // Enter takes the default, which is No.
    let before = d.render().pixels.clone();
    for answer in [Key::Enter, Key::Escape, Key::Char('n')] {
        d.event(Input::Drop(file.clone()));
        assert!(d.render().pixels != before);
        assert!(!s.0.join("Apps").exists());
        key(&mut d, answer);
        assert!(!s.0.join("Apps").exists());
        assert!(d.render().pixels == before);
    }
    d.event(Input::Drop(file));
    key(&mut d, Key::Char('y'));
    assert_eq!(s.packages(), ["test.fresh.pos"]);
}

#[test]
fn an_app_cannot_take_a_file_type_that_is_already_spoken_for() {
    let s = Scratch::new();
    let mut d = s.desktop();
    // Built-in programs keep their types, whatever a package claims.
    let greedy = claiming(
        "aaa.greedy",
        "Greedy",
        r#""txt","md","log","ini","bmp","abc""#,
    );
    let greedy = apps::install_package(&greedy).unwrap();
    for (name, bytes, kind) in [
        ("a.txt", &b"private"[..], Kind::Notepad),
        ("a.MD", b"private", Kind::Notepad),
        ("a.log", b"private", Kind::Notepad),
        ("a.ini", b"private", Kind::Notepad),
        ("a.abc", b"mine", Kind::App(greedy)),
    ] {
        let file = s.0.join(name);
        fs::write(&file, bytes).unwrap();
        d.event(Input::Drop(file));
        assert_eq!(d.active_kind(), Some(kind), "{name}");
        cmd(&mut d, 'w');
    }

    // The first app to hold a type keeps it, on every way in.
    let rival = claiming("aaa.a-rival", "Rival", r#""abc""#);
    for error in [
        apps::install_package(&rival).unwrap_err(),
        apps::install_approved(&rival).unwrap_err(),
        apps::install_and_reload_approved(&rival).unwrap_err(),
        apps::check_file_types(&rival).unwrap_err(),
    ] {
        assert!(error.contains("abc belongs to Greedy"), "{error}");
    }
    let file = s.0.join("rival.pos");
    fs::write(&file, rival.encode().unwrap()).unwrap();
    d.event(Input::Drop(file));
    key(&mut d, Key::Char('y'));
    key(&mut d, Key::Enter);
    assert_eq!(s.packages(), ["aaa.greedy.pos"]);

    // Sharing a built-in type is harmless. An update reports new claims.
    let calm = claiming("test.calm", "Calm", r#""txt""#);
    apps::install_package(&calm).unwrap();
    let update = claiming("test.calm", "Calm", r#""txt","xyz""#);
    let r = apps::replacement(&update).unwrap();
    assert_eq!(r.added_extensions, ["xyz"]);
    assert!(r.question().contains("New file types: xyz"));
    let update = claiming("test.calm", "Calm", r#""abc""#);
    assert!(apps::install_approved(&update).is_err());
    apps::uninstall(greedy).unwrap();
    apps::install_approved(&update).unwrap();
}
