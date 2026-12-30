//! Replays the Win16 driver's operations against the shipping CPU app and VGA paths.
//! No application initialization, file I/O, input pacing, or presentation in the timer.
#[path = "benchmark/viewport.rs"]
mod viewport;

use plausibleos::{
    api::{Action, App, Event},
    calc::Calc,
    gdi::{BLACK, Canvas, PALETTE, Rect, WHITE},
    notepad::Notepad,
    paint::Paint,
};
use std::{env, hint::black_box, path::Path, time::Instant};

const NOTE: &str = "PlausibleOS 123 ";
const KEYS: &str = "q123+456="; // q is the original Clear accelerator.
const PAPER: Rect = Rect::new(63, 3, 320, 200);

fn draw(app: &dyn App, c: &mut Canvas, clip: Rect) {
    c.push_clip(clip);
    app.draw(c, Rect::new(0, 0, c.w, c.h), true, 0);
    c.pop_clip();
    black_box(&c.pixels);
}

fn characters(app: &mut dyn App, c: &mut Canvas, clip: Rect, batch: &str) -> u128 {
    draw(app, c, Rect::new(0, 0, c.w, c.h));
    let before = c.pixels.clone();
    let start = Instant::now();
    for ch in black_box(batch).chars() {
        black_box(app.event(Event::Text(ch.to_string()), c.w, c.h));
        draw(app, c, clip);
    }
    let elapsed = start.elapsed().as_nanos();
    assert_ne!(
        before.as_slice(),
        c.pixels.as_slice(),
        "missing client update"
    );
    elapsed
}

fn notepad() -> u128 {
    let mut app = Notepad::default();
    // Includes scroll bars. The child EDIT client is exactly 569 x 320.
    let mut c = Canvas::new(600, 340);
    let text = NOTE.repeat(16);
    assert_eq!(text.len(), 256);
    let ns = characters(&mut app, &mut c, Rect::new(8, 2, 569, 320), &text);
    app.event(Event::Command("select_all"), c.w, c.h);
    let Action::Copy(readback) = app.event(Event::Command("copy"), c.w, c.h) else {
        panic!("Notepad did not return a selection")
    };
    assert_eq!(readback, text);
    ns
}

fn calc() -> u128 {
    let mut app = Calc::default();
    let mut c = Canvas::new(259, 229);
    let text = KEYS.repeat(32);
    assert_eq!(text.len(), 288);
    let ns = characters(&mut app, &mut c, Rect::new(50, 12, 186, 16), &text);
    assert_eq!(app.display(), "579.");
    ns
}

fn paint(path: &Path) -> u128 {
    let mut app = Paint::default();
    app.load(path).expect("load BENCH.BMP");
    let mut c = Canvas::new(606, 340);
    draw(&app, &mut c, Rect::new(0, 0, 606, 340));
    let (x, y) = (PAPER.x + 10, PAPER.y + 10);
    assert_eq!(c.get_pixel(x, y), Some(BLACK));
    c.pixel(x, y, WHITE);
    assert_eq!(c.get_pixel(x, y), Some(WHITE));
    let start = Instant::now();
    for _ in 0..100 {
        draw(&app, &mut c, PAPER);
    }
    let ns = start.elapsed().as_nanos();
    for y in 0..PAPER.h {
        for x in 0..PAPER.w {
            let color = PALETTE[((x / 20 + 3 * (y / 20)) % 16) as usize];
            assert_eq!(
                c.get_pixel(x + PAPER.x, y + PAPER.y),
                Some(color),
                "({x},{y})"
            );
        }
    }
    ns
}

fn main() {
    // Compare like with like. The Windows side draws the original art.
    plausibleos::assets::select(plausibleos::assets::classic_for_tests());
    let args: Vec<String> = env::args().collect();
    let (mode, path) = (args[1].as_str(), args.get(2));
    let ns = match mode {
        "NP" => notepad(),
        "CALC" => calc(),
        "PAINT" => paint(Path::new(path.expect("expected BENCH.BMP"))),
        "GDI" => {
            let folder = Path::new(path.expect("expected fixture directory"));
            let mut work = viewport::Workload::load(folder).expect("load scrolling scene");
            assert_eq!(work.frames(), 128);
            let start = Instant::now();
            work.run();
            let ns = start.elapsed().as_nanos();
            work.save(folder).expect("save logical pixel indices");
            ns
        }
        _ => panic!("Usage: benchmark NP | CALC | PAINT <BENCH.BMP> | GDI <folder>"),
    };
    println!("{mode} {ns}");
}

#[test]
fn calculator_steps() {
    let mut app = Calc::default();
    for _ in 0..32 {
        for (ch, expected) in KEYS.chars().zip([
            "0.", "1.", "12.", "123.", "123.", "4.", "45.", "456.", "579.",
        ]) {
            app.event(Event::Text(ch.to_string()), 259, 229);
            assert_eq!(app.display(), expected);
        }
    }
}
