//! The built executable, checked from outside: what it contains, and what
//! `--assets` does.
use plausibleos::assets;
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
    process::Command,
};

const EXE: &str = env!("CARGO_BIN_EXE_plausibleos");
const WINDOW: usize = 48;

/// The busiest stretch of a file. Blank rows would match by accident, and so
/// would the header of any bitmap of the same size, so start past it. Bitmaps
/// too small to sample are still covered by the digests in the library tests.
fn sample(bytes: &[u8]) -> Option<usize> {
    let busy = |i: usize| {
        let distinct = bytes[i..i + WINDOW].iter().collect::<HashSet<_>>().len();
        let lead = bytes[i..i + 8].iter().collect::<HashSet<_>>().len();
        (lead, distinct)
    };
    let start = if bytes.starts_with(b"BM") {
        usize::from(bytes[10])
    } else {
        0
    };
    (start..(bytes.len() + 1).saturating_sub(WINDOW))
        .step_by(4)
        .max_by_key(|&i| busy(i))
        .filter(|&i| busy(i).0 >= 4)
}

#[test]
fn the_executable_contains_no_classic_file() {
    let root = assets::classic_for_tests().folder().unwrap();
    let mut wanted: HashMap<[u8; 8], Vec<(String, Vec<u8>)>> = HashMap::new();
    let mut checked = 0;
    for line in include_str!("../assets/manifest.tsv").lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        if fields[2] == "-" {
            continue;
        }
        let bytes = fs::read(root.join(fields[0])).unwrap();
        if let Some(i) = sample(&bytes) {
            let part = bytes[i..i + WINDOW].to_vec();
            let head = part[..8].try_into().unwrap();
            wanted
                .entry(head)
                .or_default()
                .push((fields[0].to_owned(), part));
            checked += 1;
        }
    }
    assert!(checked > 100, "only {checked} files have a usable sample");
    let exe = fs::read(EXE).unwrap();
    // The PDL pack must be found, or this search proves nothing.
    let (own, bytes) = assets::EMBEDDED
        .iter()
        .find(|(name, _)| *name == "help/topics.bin")
        .unwrap();
    let i = sample(bytes).unwrap();
    let part = bytes[i..i + WINDOW].to_vec();
    let head = part[..8].try_into().unwrap();
    wanted
        .entry(head)
        .or_default()
        .push((own.to_string(), part));

    let first: HashSet<[u8; 2]> = wanted.keys().map(|k| [k[0], k[1]]).collect();
    let mut starts = vec![false; 1 << 16];
    for [a, b] in first {
        starts[usize::from(a) << 8 | usize::from(b)] = true;
    }
    let mut found = HashSet::new();
    for (i, pair) in exe.windows(2).enumerate() {
        if starts[usize::from(pair[0]) << 8 | usize::from(pair[1])]
            && let Some(head) = exe.get(i..i + 8)
            && let Some(parts) = wanted.get(head)
        {
            for (name, part) in parts {
                if exe[i..].starts_with(part) {
                    found.insert(name.as_str());
                }
            }
        }
    }
    assert_eq!(found, HashSet::from(["help/topics.bin"]));
}

fn snapshot(args: &[&str], name: &str) -> image::RgbImage {
    fs::create_dir_all("target/screens").unwrap();
    let out = format!("target/screens/{name}.png");
    let status = Command::new(EXE)
        .args(args)
        .args(["--snapshot", "desktop", &out])
        .env_remove("PLAUSIBLEOS_ASSETS")
        .status()
        .unwrap();
    assert!(status.success());
    image::open(out).unwrap().to_rgb8()
}

#[test]
fn the_assets_flag_restores_the_windows_31_desktop() {
    let classic = assets::classic_for_tests().folder().unwrap();
    let original = image::open("tests/vga/stockvga_clean.png")
        .unwrap()
        .to_rgb8();
    let with = snapshot(&["--assets", classic.to_str().unwrap()], "flag_classic");
    assert!(with == original, "--assets differs from the VGA capture");
    let without = snapshot(&[], "flag_pdl");
    assert!(without == image::open("tests/pdl/desktop.png").unwrap().to_rgb8());
}

#[test]
fn a_bad_assets_folder_is_an_error() {
    let out = Command::new(EXE)
        .args(["--assets", "tests/no-such-folder", "--version"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no-such-folder"));
    assert!(!Path::new("tests/no-such-folder").exists());
}
