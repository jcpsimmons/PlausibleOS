//! `assets/manifest.tsv` lists every third-party file the project started
//! with. These tests hold the shipped pack to it.
use super::*;
use crate::{api::*, control, desktop::Desktop, gdi::Canvas};

const MANIFEST: &str = include_str!("../../assets/manifest.tsv");

fn rows() -> impl Iterator<Item = [&'static str; 6]> {
    MANIFEST.lines().skip(1).map(|line| {
        let fields: Vec<_> = line.split('\t').collect();
        fields.try_into().expect("six columns in manifest.tsv")
    })
}
fn digest(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(0xcbf29ce484222325u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    });
    format!("{hash:016x}")
}
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("plausibleos-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}
fn put(dir: &Path, name: &str, bytes: &[u8]) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}
fn screen(pack: &'static Pack) -> Canvas {
    select(pack);
    let mut d = Desktop::new(640, 480);
    d.launch(Kind::Paint);
    d.render().clone()
}

#[test]
fn the_manifest_covers_exactly_what_is_embedded() {
    let listed: Vec<_> = rows()
        .filter(|r| r[4] != "none")
        .map(|r| {
            assert_eq!(r[4], format!("assets/pdl/{}", r[0]));
            r[0]
        })
        .collect();
    let embedded: Vec<_> = EMBEDDED.iter().map(|&(name, _)| name).collect();
    assert_eq!(listed, embedded, "run assets/pdl/source/manifest.py");
}

#[test]
fn no_embedded_file_is_a_classic_file() {
    let classic: HashMap<_, _> = rows()
        .filter(|r| r[2] != "-")
        .map(|r| (r[2], r[0]))
        .collect();
    assert!(classic.len() > 150);
    for &(name, bytes) in EMBEDDED {
        if let Some(original) = classic.get(digest(bytes).as_str()) {
            panic!("{name} is the original {original}");
        }
    }
}

#[test]
fn the_classic_folder_matches_the_manifest_and_is_used_for_every_file() {
    let pack = classic_for_tests();
    let root = pack.folder().unwrap();
    let mut used = 0;
    for [name, size, hash, ..] in rows().filter(|r| r[2] != "-") {
        let bytes = fs::read(root.join(name)).unwrap();
        assert_eq!(
            (bytes.len().to_string(), digest(&bytes)),
            (size.into(), hash.into()),
            "{name}"
        );
        if let Some(wallpaper) = name.strip_prefix(WALLPAPER) {
            assert!(pack.wallpapers().contains(&(wallpaper, &bytes)));
            used += 1;
        } else if name != "control/CONFIG.BIN" {
            assert_eq!(pack.bytes(name), bytes, "{name}");
            used += 1;
        }
    }
    assert_eq!(pack.replaced(), used);
}

#[test]
fn the_built_in_pack_passes_its_own_checks() {
    for &(name, bytes) in EMBEDDED {
        if name.starts_with(WALLPAPER) {
            control::check_wallpaper(bytes).unwrap();
        } else {
            check::file(name, bytes, bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
    }
}

#[test]
fn a_folder_can_replace_one_file_and_keep_the_rest() {
    let dir = scratch("one-icon");
    let icon = classic_for_tests().bytes("icons/notepad.ico");
    put(&dir, "icons/notepad.ico", icon);
    put(&dir, "notes.txt", b"ignored");
    let pack = Pack::open(&dir).unwrap();
    assert_eq!(pack.replaced(), 1);
    assert_eq!(pack.bytes("icons/notepad.ico"), icon);
    let calc = "icons/calc.ico";
    assert_eq!(pack.bytes(calc), Pack::builtin().bytes(calc));
    assert_eq!(pack.wallpapers(), Pack::builtin().wallpapers());
    assert!(std::ptr::eq(pack, Pack::open(&dir).unwrap()));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn damaged_and_empty_folders_are_refused_by_name() {
    let empty = scratch("empty");
    assert!(
        Pack::open(&empty)
            .err()
            .unwrap()
            .contains("no PlausibleOS assets")
    );
    assert!(Pack::open(&empty.join("missing")).is_err());
    fs::remove_dir_all(empty).unwrap();
    // Every kind of file, cut short. Opening must fail and must not panic.
    for (i, name) in [
        "icons/calc.ico",
        "icons/bitmap.bmp",
        "cursors/WAIT.CUR",
        "vga/MIN.BMP",
        "groups/MAIN.GRP",
        "help/topics.bin",
        "fonts/system.bin",
        "fonts/HELVE12.FNT",
        "write/strikes.bin",
        "write/VGABTNS.BMP",
        "clock/arial-clock.ttf",
        "prompt/ega12.bin",
        "control/COLORTAB.BIN",
    ]
    .into_iter()
    .enumerate()
    {
        for source in [Pack::builtin(), classic_for_tests()] {
            let dir = scratch(&format!("bad-{i}-{}", source.id));
            let bytes = source.bytes(name);
            put(&dir, name, &bytes[..bytes.len() / 2]);
            let error = Pack::open(&dir).err().unwrap_or_else(|| panic!("{name}"));
            assert!(error.contains(name), "{error}");
            fs::remove_dir_all(dir).unwrap();
        }
    }
}

#[test]
fn choosing_a_pack_changes_the_screen_and_choosing_back_restores_it() {
    let classic = screen(classic_for_tests());
    let pdl = screen(Pack::builtin());
    assert_ne!(classic.pixels, pdl.pixels);
    assert_eq!(classic.pixels, screen(classic_for_tests()).pixels);
}

#[test]
fn system_colors_match_the_original_display_driver() {
    let bytes = fs::read(
        classic_for_tests()
            .folder()
            .unwrap()
            .join("control/CONFIG.BIN"),
    )
    .unwrap();
    // Nine WORD metrics come first, then 19 COLORREF values.
    let colors = control::DEFAULT_COLORS.iter().take(19);
    for (rgb, &color) in bytes[18..].chunks_exact(4).zip(colors) {
        assert_eq!(u32::from_be_bytes([0, rgb[0], rgb[1], rgb[2]]), color);
    }
}
