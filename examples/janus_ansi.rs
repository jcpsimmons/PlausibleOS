//! Draw the Janus mark as ANSI text for the PDL Net login screen.
//!
//! ```sh
//! cargo run --example janus_ansi > pdlnet/src/art/janus.ans
//! ```
use image::imageops::{FilterType, crop_imm, resize};

const COLUMNS: u32 = 28;
const ROWS: u32 = 20;
// Approximate brightness of the text colors used here.
const INK: [(&str, f32); 4] = [
    ("1;30", 0.34),
    ("0;36", 0.55),
    ("1;36", 0.80),
    ("1;37", 1.0),
];
const PAPER: [(&str, f32); 2] = [("40", 0.05), ("46", 0.55)];

fn main() {
    let image = image::load_from_memory(include_bytes!("../assets/brand/Janus.png"))
        .expect("Janus")
        .into_luma8();
    let bust = crop_imm(&image, 60, 56, 290, 430).to_image();
    // Two samples per character, one for each half block.
    let small = resize(&bust, COLUMNS, ROWS * 2, FilterType::Triangle);
    let level = |x, y| (f32::from(small.get_pixel(x, y)[0]) / 255.0).powf(1.35);
    for y in 0..ROWS {
        let mut line = String::new();
        let mut last = String::new();
        for x in 0..COLUMNS {
            let (top, bottom) = (level(x, 2 * y), level(x, 2 * y + 1));
            let mut best = (f32::MAX, ' ', String::new());
            for (ink, fg) in INK {
                for (paper, bg) in PAPER {
                    let mix = |n: f32| fg * n + bg * (1.0 - n);
                    for (glyph, a, b) in [
                        (' ', bg, bg),
                        ('░', mix(0.25), mix(0.25)),
                        ('▒', mix(0.5), mix(0.5)),
                        ('▓', mix(0.75), mix(0.75)),
                        ('█', fg, fg),
                        ('▀', fg, bg),
                        ('▄', bg, fg),
                    ] {
                        let error = (a - top).powi(2) + (b - bottom).powi(2);
                        if error + 0.0005 < best.0 {
                            best = (error, glyph, format!("\x1b[{ink};{paper}m"));
                        }
                    }
                }
            }
            if best.2 != last {
                line += &best.2;
                last = best.2;
            }
            line.push(best.1);
        }
        println!("{line}\x1b[0m");
    }
}
