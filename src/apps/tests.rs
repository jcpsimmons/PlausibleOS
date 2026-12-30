use super::*;

/// The table in abi.rs is what the loader enforces. A function missing from
/// the reference or the C header is a function nobody can call.
#[test]
fn reference_and_header_list_every_import() {
    let docs = include_str!("../../docs/APPS.md");
    let header = include_str!("../../sdk/c/pos.h");
    let sdk = include_str!("../../sdk/plausible-app/src/lib.rs");
    for i in abi::IMPORTS {
        let result = if i.returns { " -> i32" } else { "" };
        let row = format!("`{}({}){result}`", i.name, i.params.join(", "));
        assert!(docs.contains(&row), "docs/APPS.md needs {row}");
        let result = if i.returns { "int" } else { "void" };
        let start = format!("POS_IMPORT({}) {result} pos_{}(", i.name, i.name);
        let line = header.lines().find(|l| l.starts_with(&start));
        let line = line.unwrap_or_else(|| panic!("pos.h needs {start}"));
        let count = if line.contains("(void)") {
            0
        } else {
            line[start.len()..].matches(',').count() + 1
        };
        assert_eq!(count, i.params.len(), "{line}");
        assert!(sdk.contains(&format!("pub fn {}(", i.name)), "{}", i.name);
    }
    for c in Capability::ALL {
        assert!(docs.contains(&format!("`{}`", c.name())));
    }
    for (limit, unit) in [
        (PACKAGE_LIMIT, "MB"),
        (MODULE_LIMIT, "MB"),
        (MANIFEST_LIMIT, "KB"),
        (ICON_LIMIT, "KB"),
        (DATA_LIMIT, "MB"),
    ] {
        let size = limit / if unit == "MB" { 1 << 20 } else { 1 << 10 };
        assert!(docs.contains(&format!("{size} {unit}")), "{size} {unit}");
    }
}

#[test]
fn ids_are_reverse_dns_and_safe_file_names() {
    for good in ["org.pdl.hello", "a.b", "com.example.my-app2"] {
        assert!(AppId::valid(good), "{good}");
    }
    for bad in [
        "",
        "hello",
        "Org.pdl.x",
        "a..b",
        ".a.b",
        "a.b.",
        "../a.b",
        "a/b.c",
        "a.b.exe",
        "write.pos",
        "a.2b",
        "a.b-",
        "a b.c",
        "é.b",
    ] {
        assert!(!AppId::valid(bad), "{bad}");
    }
    assert!(!AppId::valid(&format!("a.{}", "b".repeat(64))));
}

/// USER measures message text per character outside any fuel limit, so the
/// bound that matters is how much text it is handed. This checks the Action
/// itself, for a message box and for the report about a stopped app.
#[cfg(feature = "apps")]
#[test]
fn message_text_cannot_stall_the_desktop() {
    use crate::api::{Action, Event, Mods, Mouse};
    let manifest = br#"{"abi":1,"id":"test.message","name":"Guest","version":"1.0.0",
        "window":{"width":200,"height":100}}"#;
    for (fill, call, kept) in [
        ("\\01", "message", Some(0)),
        // Its width depends on the fallback font. Only the cap is certain.
        ("\\e2\\80\\8b", "message", None),
        ("\\0a", "message", Some(1000)),
        ("A", "message", Some(1000)),
        ("\\01", "fail", Some(0)),
        ("A", "fail", Some(1000)),
    ] {
        let (result, discard) = match call {
            "message" => ("(result i32)", "drop"),
            _ => ("", ""),
        };
        let module = format!(
            r#"(module (import "pos" "{call}" (func $m (param i32 i32) {result}))
            (memory (export "memory") 1) (data (i32.const 0) "{}")
            (func (export "pos_init")) (func (export "pos_draw") (param i32 i32))
            (func (export "pos_event") (param $k i32) (param i32 i32 i32 i32) (result i32)
              (if (i32.eq (local.get $k) (i32.const 1))
                (then (call $m (i32.const 0) (i32.const 16383)) {discard})) (i32.const 0)))"#,
            fill.repeat(16383 / fill.len().div_ceil(3))
        );
        let wasm = wat::parse_str(module).unwrap();
        let mut app = preview(Package::from_parts(manifest, &wasm, None).unwrap());
        let click = Event::Down(5, 5, Mouse::Left, Mods::default(), 1);
        let Action::Message(title, text) = app.event(click, 200, 100) else {
            panic!("{call} {fill} showed nothing");
        };
        assert_eq!(title, "Guest");
        let body = match call {
            "fail" => text.strip_prefix("Guest was stopped.\n\n").unwrap(),
            _ => &text,
        };
        let count = body.chars().count();
        assert!(count <= 1000, "{call} {fill}: {count}");
        assert!(kept.is_none_or(|n| n == count), "{call} {fill}: {count}");
        let visible = |c| c == '\n' || Font::System.advance(c) > 0;
        assert!(body.chars().all(visible), "{call} {fill}");
    }
}
