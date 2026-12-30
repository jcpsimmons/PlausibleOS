//! Turns a script into an app package without a compiler. The interpreter
//! ships prebuilt as a WebAssembly module with an empty slot in its data.
//! Building an app copies the module and writes the script into the slot, so
//! the result is an ordinary package under the ordinary sandbox.
use super::script::{self, SCRIPT_LIMIT, SLOT_HEADER, SLOT_MAGIC};
use crate::{apps::Package, gdi::*};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::Cursor;

static PLAIN: &[u8] = include_bytes!("../../assets/pi/script.wasm");
/// The same interpreter with the clock import, for scripts that call clock().
static CLOCK: &[u8] = include_bytes!("../../assets/pi/script-clock.wasm");

/// `app.json` in an app's workspace folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Settings {
    pub title: String,
    pub width: i32,
    pub height: i32,
    /// Rows of color letters, stretched over the 32 by 32 icon.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub icon: Vec<String>,
}

fn slot(module: &[u8]) -> Option<usize> {
    module
        .windows(SLOT_MAGIC.len())
        .position(|w| w == SLOT_MAGIC)
        .filter(|at| at + SLOT_HEADER + SCRIPT_LIMIT <= module.len())
}

fn module(source: &str, clock: bool) -> Result<Vec<u8>, String> {
    let mut m = if clock { CLOCK } else { PLAIN }.to_vec();
    let at = slot(&m).ok_or("The script runner is damaged. Reinstall PlausibleOS.")?;
    let length = at + SLOT_HEADER - 4;
    m[length..length + 4].copy_from_slice(&(source.len() as u32).to_le_bytes());
    let body = at + SLOT_HEADER;
    m[body..body + source.len()].copy_from_slice(source.as_bytes());
    Ok(m)
}

fn ink(c: char) -> Option<Color> {
    Some(match c.to_ascii_lowercase() {
        'k' => BLACK,
        'w' => WHITE,
        's' => GRAY,
        'd' => DARK,
        'r' => 0xff0000,
        'g' => 0x00aa00,
        'b' => 0x0000ff,
        'n' => NAVY,
        'y' => 0xffff00,
        'o' => 0xffa500,
        'p' => 0xff00ff,
        'c' => 0x00ffff,
        't' => 0x55aaaa,
        'm' => 0x800000,
        _ => return None,
    })
}

fn icon(settings: &Settings, id: &str) -> Result<Vec<u8>, String> {
    let mut c = Canvas::new(32, 32);
    c.clear(TRANSPARENT);
    let columns = settings.icon.iter().map(|r| r.chars().count()).max();
    match columns.filter(|&n| n > 0) {
        Some(columns) => {
            let size = columns.max(settings.icon.len()).min(32);
            for (y, row) in settings.icon.iter().take(size).enumerate() {
                for (x, color) in row.chars().take(size).map(ink).enumerate() {
                    if let Some(color) = color {
                        let edge = |i: usize| (i * 32 / size) as i32;
                        let (l, t) = (edge(x), edge(y));
                        c.fill(Rect::new(l, t, edge(x + 1) - l, edge(y + 1) - t), color);
                    }
                }
            }
        }
        None => {
            // A colored tile with the app's initial.
            let tiles = [NAVY, 0x800000, 0x006400, 0x800080, 0x55aaaa, 0xa52a2a];
            let color = tiles[(script::hash(0, id.as_bytes()) % 6) as usize];
            let r = Rect::new(2, 2, 28, 28);
            c.rectangle(r, Some(BLACK), Some(color));
            let initial: String = settings
                .title
                .chars()
                .take(1)
                .flat_map(char::to_uppercase)
                .collect();
            c.center(r, &initial, Font::Arial21, WHITE);
        }
    }
    let image = image::RgbaImage::from_fn(32, 32, |x, y| {
        let p = c.pixels[(y * 32 + x) as usize];
        if p == TRANSPARENT {
            return image::Rgba([0; 4]);
        }
        let [_, r, g, b] = p.to_be_bytes();
        image::Rgba([r, g, b, 255])
    });
    let mut png = Cursor::new(Vec::new());
    image
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(|e| e.to_string())?;
    Ok(png.into_inner())
}

/// Build the package for a script. `builds` counts earlier versions.
pub(super) fn package(
    id: &str,
    settings: &Settings,
    source: &str,
    builds: u32,
) -> Result<Package, String> {
    let program = script::compile(source).map_err(|e| e.to_string())?;
    let manifest = json!({
        "abi": crate::apps::abi::VERSION,
        "id": id,
        "name": settings.title,
        "version": format!("1.0.{}", builds.min(999_999)),
        "author": "Pi",
        "window": {
            "width": settings.width,
            "height": settings.height,
            "min_width": settings.width.min(120),
            "min_height": settings.height.min(60),
        },
        "capabilities": if program.clock { vec!["clock"] } else { vec![] },
    });
    Package::from_parts(
        manifest.to_string().as_bytes(),
        &module(source, program.clock)?,
        Some(&icon(settings, id)?),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checked_in_modules_match_the_interpreter_source() {
        for m in [PLAIN, CLOCK] {
            let at = slot(m).expect("the module has a script slot") + SLOT_MAGIC.len();
            assert_eq!(
                m[at..at + 8],
                script::VERSION.to_le_bytes(),
                "run scripts/build-apps.sh after changing src/pi/script or sdk/apps/script"
            );
        }
    }

    #[test]
    fn only_scripts_that_read_the_clock_ask_for_it() {
        let settings = Settings {
            title: "T".into(),
            width: 100,
            height: 80,
            icon: vec![],
        };
        let p = package("pi.t", &settings, "function draw(w, h) {}", 0).unwrap();
        assert!(p.manifest.capabilities.is_empty());
        let source = "function draw(w, h) { text(clock().hour, 0, 0) }";
        let p = package("pi.t", &settings, source, 3).unwrap();
        assert_eq!(p.manifest.capabilities, [crate::apps::Capability::Clock]);
        assert_eq!(p.manifest.version, "1.0.3");
    }

    /// Both limits in the interpreter must trip before the sandbox's own,
    /// because only the interpreter knows the line.
    #[test]
    fn runaway_scripts_stop_with_a_line_number() {
        let settings = Settings {
            title: "Test".into(),
            width: 100,
            height: 80,
            icon: vec![],
        };
        let deep = "function f(n) { if (n > 0) { for (const a of [1]) { return Math.max(1, [f(n - 1)].map(x => x + 1)[0]) } } return 0 }";
        let mut failed = vec![];
        for (body, want) in [
            ("while (true) {}", "Line 1: This ran for too long."),
            (
                "let s = ''; while (true) s = `${s.length}`",
                "Line 1: This ran for too long.",
            ),
            (
                "const l = [3, 1, 2]; while (true) l.sort((a, b) => a - b)",
                "Line 1: This ran for too long.",
            ),
            (
                "const o = {}; let i = 0; while (true) o['k' + i++] = [i]",
                "Line 1: ",
            ),
            ("while (true) rect(0, 0, w, h, 'red')", "Line 1: "),
            ("while (true) text('hello there', 0, 0)", "Line 1: "),
            ("f(1e9)", "f calls itself too many times"),
        ] {
            let source =
                format!("function draw(w, h) {{ {body} }}\n{deep}\nfunction h2(x) {{ return x }}");
            let p = package("pi.test", &settings, &source, 0).unwrap();
            let e = crate::apps::rehearse(&p).unwrap_err();
            if !e.contains(want) {
                failed.push(format!("{body}: {e}"));
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
        let source = format!("function draw(w, h) {{ f(100) }}\n{deep}");
        crate::apps::rehearse(&package("pi.test", &settings, &source, 0).unwrap()).unwrap();
    }

    /// Programs of the size and style models write, inside every limit.
    /// The test run happens before the user has agreed to anything, on the
    /// thread that draws the desktop.
    #[test]
    fn a_test_run_is_bounded_whatever_the_script_does() {
        const CALL: u64 = 50_000_000;
        let settings = Settings {
            title: "Test".into(),
            width: 1024,
            height: 768,
            icon: vec![],
        };
        let run = |n: u32| {
            let source = format!(
                "let x = 0; function draw(w, h) {{ for (let i = 0; i < {n}; i++) x += i; rect(0, 0, 9, 9, \"red\") }}"
            );
            crate::apps::rehearsal(&package("pi.test", &settings, &source, 0).unwrap()).unwrap()
        };
        // Cheap paints reach every kind of step, but not all 1,938 points.
        let (steps, cheap) = run(0);
        assert_eq!(steps, 1 + 4 + 320 + 6);
        // A paint this small used to count as free.
        let (steps, spent) = run(250);
        let each = spent / steps as u64;
        assert!((500_000..2_500_000).contains(&each), "{each}");
        assert!(cheap < spent && steps < 331, "{steps}");
        for n in [250, 2000, 5000] {
            let (_, spent) = run(n);
            assert!((4 * CALL..8 * CALL).contains(&spent), "{n}: {spent}");
        }
    }

    #[test]
    fn whole_games_fit() {
        for (title, source) in [
            ("Snake", include_str!("../../tests/pi/snake.js")),
            ("Mines", include_str!("../../tests/pi/mines.js")),
            ("Life", include_str!("../../tests/pi/life.js")),
        ] {
            let settings = Settings {
                title: title.into(),
                width: 240,
                height: 272,
                icon: vec![],
            };
            let p = package("pi.game", &settings, source, 0).unwrap();
            crate::apps::rehearse(&p).unwrap_or_else(|e| panic!("{title}: {e}"));
        }
    }
}
