//! Four WIN31/APPS programs. They share the native window and file interfaces.
//! Binary formats keep their original little-endian Win16 sizes and CP1252 bytes.
use crate::{
    api::*,
    gdi::*,
    kernel::{read_file, write_file},
};
use encoding_rs::WINDOWS_1252;
use std::path::{Path, PathBuf};
mod cardfile;
mod packager;
mod recorder;
pub mod terminal;
pub use cardfile::Cardfile;
pub use packager::Packager;
pub use recorder::Recorder;
pub use terminal::Terminal;

fn ansi(s: &str) -> Result<Vec<u8>, String> {
    let (v, _, loss) = WINDOWS_1252.encode(s);
    if loss || v.contains(&0) {
        return Err("Use characters from the Windows ANSI character set.".into());
    }
    Ok(v.into_owned())
}
fn decode(b: &[u8]) -> String {
    WINDOWS_1252.decode_without_bom_handling(b).0.into_owned()
}
fn caption(name: &str, path: Option<&Path>) -> String {
    format!(
        "{} - {}",
        name,
        path.and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or("(Untitled)")
    )
}

fn help(about: &'static str) -> Menu {
    (
        "&Help",
        vec![
            Item::new("&Contents", "help"),
            Item::new("&Search for Help On...", "search"),
            Item::new("&How to Use Help", "usage"),
            Item::sep(),
            Item::new(about, "about"),
        ],
    )
}
fn file_menu() -> Menu {
    (
        "&File",
        vec![
            Item::new("&New", "new"),
            Item::new("&Open...", "open"),
            Item::new("&Save", "save"),
            Item::new("Save &As...", "as"),
            Item::sep(),
            Item::new("E&xit", "close"),
        ],
    )
}
fn command(s: &str) -> Action {
    match s {
        "new" => Action::New,
        "open" => Action::Open,
        "save" => Action::Save,
        "as" => Action::SaveAs,
        "close" => Action::Close,
        "about" => Action::About,
        "paste" => Action::Paste,
        _ => Action::None,
    }
}
fn shortcut(k: Key) -> &'static str {
    match k {
        Key::Char('o') => "open",
        Key::Char('s') => "save",
        Key::Char('n') => "new",
        Key::Char('c') => "copy",
        Key::Char('v') => "paste",
        Key::Char('x') => "cut",
        Key::Char('a') => "all",
        Key::Char('z') => "undo",
        Key::Char('f') => "find",
        _ => "",
    }
}

// Safe equivalent of the programs' advancing Win16 MemRead and _lread cursors.
struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (bytes, tail) = self
            .0
            .split_at_checked(n)
            .ok_or("Unexpected end of file.")?;
        self.0 = tail;
        Ok(bytes)
    }
    fn word(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn dword(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn string(&mut self, limit: usize) -> Result<&'a [u8], String> {
        let len = self
            .0
            .iter()
            .take(limit)
            .position(|&b| b == 0)
            .ok_or("Invalid string length.")?;
        Ok(&self.take(len + 1)?[..len])
    }
}
fn word(out: &mut Vec<u8>, n: u16) {
    out.extend_from_slice(&n.to_le_bytes())
}
fn dword(out: &mut Vec<u8>, n: u32) {
    out.extend_from_slice(&n.to_le_bytes())
}

// Client-local replacement for modal single-field dialogs in the original .DLG files.
struct Prompt {
    id: &'static str,
    title: &'static str,
    text: String,
    selected: bool,
    limit: usize,
}
enum Reply {
    Accept,
    Cancel,
    Wait,
}
impl Prompt {
    fn new(id: &'static str, title: &'static str, text: String, limit: usize) -> Self {
        Self {
            id,
            title,
            text,
            selected: true,
            limit,
        }
    }
    fn bounds(r: Rect) -> Rect {
        let w = 320.min(r.w);
        Rect::new(r.x + (r.w - w) / 2, r.y + (r.h - 92) / 2, w, 92)
    }
    fn draw(&self, c: &mut Canvas, r: Rect) {
        let b = Self::bounds(r);
        c.fill(b, NAVY);
        c.frame(b, BLACK);
        c.fill(b.inset(5), WHITE);
        let bar = Rect::new(b.x + 5, b.y + 5, b.w - 10, 19);
        c.fill(bar, NAVY);
        c.center(bar, self.title, Font::System, WHITE);
        let input = Rect::new(b.x + 12, b.y + 31, b.w - 24, 20);
        c.frame(input, BLACK);
        c.push_clip(input.inset(2));
        let text_w = Font::Normal.width(&self.text);
        let x = (input.right() - 5 - text_w).min(input.x + 3);
        if self.selected {
            c.fill(Rect::new(x, input.y + 3, text_w, 14), NAVY)
        }
        c.text(
            x,
            input.y + 3,
            &self.text,
            Font::Normal,
            if self.selected { WHITE } else { BLACK },
        );
        c.fill(Rect::new(x + text_w, input.y + 3, 1, 14), BLACK);
        c.pop_clip();
        for (j, s) in ["OK", "Cancel"].iter().enumerate() {
            c.button(
                Rect::new(b.right() - 154 + 74 * j as i32, b.y + 58, 68, 22),
                s,
                false,
                j == 0,
            );
        }
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Reply {
        match e {
            Event::Key(Key::Enter, _) => return Reply::Accept,
            Event::Key(Key::Escape, _) => return Reply::Cancel,
            Event::Key(Key::Backspace | Key::Delete, _) if self.limit > 0 => {
                if self.selected {
                    self.text.clear()
                } else {
                    self.text.pop();
                }
                self.selected = false;
            }
            Event::Key(Key::Char('a'), m) if m.shortcut() => self.selected = true,
            Event::Text(t) | Event::Paste(t) if self.limit > 0 => {
                if self.selected {
                    self.text.clear()
                }
                self.selected = false;
                self.text.extend(
                    t.chars()
                        .filter(|ch| !ch.is_control())
                        .take(self.limit.saturating_sub(self.text.chars().count())),
                );
            }
            Event::Down(x, y, Mouse::Left, _, _) => {
                let b = Self::bounds(Rect::new(0, 0, w, h));
                if Rect::new(b.right() - 154, b.y + 58, 68, 22).contains(x, y) {
                    return Reply::Accept;
                }
                if Rect::new(b.right() - 80, b.y + 58, 68, 22).contains(x, y) {
                    return Reply::Cancel;
                }
                self.selected = false;
            }
            _ => (),
        }
        Reply::Wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // Set WIN31_VGA_REFS to the capture directory to compare the source-built
    // programs in the same VGA mode. No screenshot data is used in rendering.
    #[test]
    fn compare_vga_clients() {
        let Some(root) = std::env::var_os("WIN31_VGA_REFS") else {
            return;
        };
        let cases: [(&str, Rect, Box<dyn App>); 4] = [
            (
                "cards_clean",
                Rect::new(32, 64, 422, 277),
                Box::<Cardfile>::default(),
            ),
            (
                "tty_clean",
                Rect::new(26, 64, 606, 340),
                Box::<Terminal>::default(),
            ),
            (
                "recorder_clean",
                Rect::new(26, 64, 606, 340),
                Box::<Recorder>::default(),
            ),
            (
                "packfull_clean",
                Rect::new(26, 64, 493, 133),
                Box::<Packager>::default(),
            ),
        ];
        for (name, r, app) in cases {
            let image = image::open(Path::new(&root).join(format!("{name}.png")))
                .unwrap()
                .to_rgb8();
            let mut c = Canvas::new(640, 480);
            c.push_clip(r);
            app.draw(&mut c, r, true, 0);
            c.pop_clip();
            let mut diff = 0;
            let mut mismatches = std::collections::BTreeMap::new();
            for y in r.y..r.bottom() {
                for x in r.x..r.right() {
                    let [red, green, blue] = image.get_pixel(x as u32, y as u32).0;
                    let want = u32::from_be_bytes([0, red, green, blue]);
                    let got = c.pixels[(640 * y + x) as usize];
                    if want != got {
                        diff += 1;
                        *mismatches.entry((x / 50, y / 10)).or_insert(0) += 1;
                    }
                }
            }
            eprintln!("{name} {diff} pixels differ: {mismatches:?}");
            assert_eq!(diff, 0, "{name}");
        }
    }

    #[test]
    fn file_workflow() {
        let root = std::env::temp_dir().join(format!(
            "plausible-organizer-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let crd = root.join("cards.crd");
        let pkg = root.join("saved.pkg");
        let copy = root.join("export.crd");
        let mut cards = Cardfile::default();
        let m = Mods::default();
        cards.event(Event::Key(Key::F(6), m), 422, 277);
        cards.event(Event::Text("Address".into()), 422, 277);
        cards.event(Event::Key(Key::Enter, m), 422, 277);
        cards.event(Event::Paste("Café\r\n€5".into()), 422, 277);
        assert!(cards.dirty());
        cards.save(&crd).unwrap();
        assert!(!cards.dirty());
        let original = read_file(&crd, 128).unwrap();
        assert!(original.starts_with(b"MGC\x01\x00"));
        assert!(original.ends_with(b"Caf\xe9\r\n\x805"));
        let mut p = Packager::default();
        p.import("content", &crd).unwrap();
        p.event(Event::Command("icon"), 493, 133);
        p.event(Event::Key(Key::Right, m), 493, 133);
        p.event(Event::Key(Key::Enter, m), 493, 133);
        p.save(&pkg).unwrap();
        p.new_document();
        p.load(&pkg).unwrap();
        p.export("content", &copy).unwrap();
        assert_eq!(read_file(&copy, 128).unwrap(), original);
        cards.new_document();
        cards.load(&copy).unwrap();
        cards.event(Event::Command("all"), 422, 277);
        assert!(
            matches!(cards.event(Event::Command("copy"),422,277),Action::Copy(t) if t=="Café\n€5")
        );
        cards.import("merge", &crd).unwrap();
        cards.save(&copy).unwrap();
        assert_eq!(read_file(&copy, 512).unwrap()[3], 2);
        for path in [crd, pkg, copy] {
            std::fs::remove_file(path).unwrap()
        }
        std::fs::remove_dir(root).unwrap();
    }
}
