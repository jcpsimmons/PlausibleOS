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
