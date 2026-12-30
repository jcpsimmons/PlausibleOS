//! Windowed DOS prompt. WIN386R/VMDOSAPP/TTYPARSE.ASM GetPureName,
//! SetDirectory and GetExtension, TTYEXEC.ASM IsCommandCom and TTYCLIP.ASM
//! TTYPaste are translated below. COMMAND.COM and a virtual DOS machine are
//! not part of the Rust app. A bounded, read-only native command interpreter
//! handles common commands and never forwards input to a shell.
use super::*;
use crate::assets::Asset;
use crate::kernel::read_file;
use crate::platform::fs;
use std::{collections::VecDeque, path::PathBuf};

// WIN386R/VMDOSAPP/FONTS/EGA12.FNT. The 8x12 strike's glyphs are
// packed as twelve one-byte big-endian rows per OEM code, indexed by code.
static GLYPHS: Asset<&'static [u8]> = Asset::new(|p| p.bytes("prompt/ega12.bin"));
const LINE_LIMIT: usize = 2048;
const BYTE_LIMIT: usize = 256 * 1024;
const INPUT_LIMIT: usize = 255;
const COMMANDS: &str = "CD     CLS    DATE   DIR    ECHO   EXIT   HELP   TIME   TYPE   VER";
#[cfg(target_os = "macos")]
const VERSION: &str = "PlausibleOS 3.1  Native ARM64 command interpreter";
#[cfg(not(target_os = "macos"))]
const VERSION: &str = "PlausibleOS 3.1  Command interpreter";
const INTRO: &str = "Type HELP for commands. DOS programs are not executed.";

pub struct Prompt {
    home: PathBuf,
    drive: char,
    cwd: PathBuf,
    output: VecDeque<String>,
    output_bytes: usize,
    drive_dirs: [Option<PathBuf>; 3],
    input: String,
    point: usize,
    history: VecDeque<String>,
    history_index: usize,
    offset: usize,
}
impl Default for Prompt {
    fn default() -> Self {
        let home = crate::platform::home();
        Self {
            cwd: home.clone(),
            home,
            drive: 'C',
            output: [VERSION.into(), INTRO.into(), String::new()].into(),
            output_bytes: VERSION.len() + INTRO.len(),
            drive_dirs: Default::default(),
            input: String::new(),
            point: 0,
            history: VecDeque::new(),
            history_index: 0,
            offset: 0,
        }
    }
}

fn get_pure_name(path: &str) -> &str {
    path.rsplit(['\\', '/', ':']).next().unwrap_or(path)
}
fn is_command_com(path: &str) -> bool {
    let bytes = path.as_bytes();
    let path = if bytes.get(1) == Some(&b':') && bytes[0].is_ascii_alphabetic() {
        &path[2..]
    } else {
        path
    };
    path.eq_ignore_ascii_case("COMMAND.COM")
}
fn get_extension(path: &str) -> bool {
    path.as_bytes()
        .last_chunk::<4>()
        .is_some_and(|s| s.eq_ignore_ascii_case(b".bat"))
}
fn tty_paste(data: &str) -> String {
    let mut out = String::new();
    let mut prev = '\0';
    for ch in data.chars().take(INPUT_LIMIT * 2) {
        if ch == '\0' {
            break;
        }
        if ch != '\n' || prev != '\r' {
            out.push(ch)
        }
        prev = ch;
    }
    out
}

// A DOS file specification is anchored at both ends, with *.* also
// matching names without an extension. Backtrack only to the last star.
fn matches_spec(name: &str, pattern: &str) -> bool {
    if matches!(pattern, "*" | "*.*") {
        return true;
    }
    let chars: Vec<_> = name.chars().collect();
    let spec: Vec<_> = pattern.chars().collect();
    let (mut i, mut j) = (0, 0);
    let mut star = None;
    while i < chars.len() {
        match spec.get(j) {
            Some('*') => {
                j += 1;
                star = Some((i, j))
            }
            Some(c) if *c == '?' || c.eq_ignore_ascii_case(&chars[i]) => {
                i += 1;
                j += 1
            }
            _ => {
                let Some((start, resume)) = star else {
                    return false;
                };
                i = start + 1;
                j = resume;
                star = Some((i, j))
            }
        }
    }
    spec[j..].iter().all(|&c| c == '*')
}

fn draw_cell(c: &mut Canvas, x: i32, y: i32, ch: char) {
    if ch == ' ' || ch.is_control() {
        return;
    }
    let code = if let Some(code) = oem::to_oem(ch) {
        code as usize
    } else {
        // Allow Unicode filenames without changing the OEM character pitch.
        c.push_clip(Rect::new(x, y, 8, 12));
        c.text(x, y - 1, &ch.to_string(), Font::Fixed, GRAY);
        c.pop_clip();
        return;
    };
    for row in 0..12 {
        let mut bits = GLYPHS[code * 12 + row];
        while bits != 0 {
            let bit = bits.leading_zeros();
            c.pixel(x + bit as i32, y + row as i32, GRAY);
            bits &= !(0x80 >> bit);
        }
    }
}

impl Prompt {
    fn line(&mut self, line: impl Into<String>) {
        let mut line = line.into();
        if line.len() > BYTE_LIMIT {
            line.truncate(line.floor_char_boundary(BYTE_LIMIT))
        }
        while self.output.len() >= LINE_LIMIT || self.output_bytes + line.len() > BYTE_LIMIT {
            self.output_bytes -= self.output.pop_front().unwrap().len();
        }
        self.output_bytes += line.len();
        self.output.push_back(line);
    }
    fn clear_screen(&mut self) {
        self.output.clear();
        self.output_bytes = 0;
        self.offset = 0;
    }
    fn drive_slot(drive: char) -> usize {
        match drive {
            'A' => 0,
            'C' => 1,
            'Z' => 2,
            _ => unreachable!(),
        }
    }
    fn current_dir(&self, drive: char, root: &std::path::Path) -> PathBuf {
        if drive == self.drive {
            self.cwd.clone()
        } else {
            self.drive_dirs[Self::drive_slot(drive)]
                .clone()
                .unwrap_or_else(|| root.to_owned())
        }
    }
    fn root(&self, drive: char) -> Result<PathBuf, &'static str> {
        // Match File Manager's drive map, scoped to this prompt instance.
        match drive {
            'A' => Ok(self.home.join("Documents")),
            'C' => Ok(PathBuf::from("/")),
            'Z' => Ok(self.home.join("Downloads")),
            _ => Err("Invalid drive specification"),
        }
    }
    fn display_path(&self) -> String {
        let root = self.root(self.drive).unwrap();
        let path = self
            .cwd
            .strip_prefix(root)
            .unwrap_or(&self.cwd)
            .to_string_lossy();
        format!("{}:\\{}", self.drive, path.replace('/', "\\"))
    }
    fn resolve(&self, spec: &str) -> Result<(char, PathBuf), &'static str> {
        let spec = spec.trim().trim_matches('"');
        let (drive, tail) = if spec.as_bytes().get(1) == Some(&b':') {
            (
                char::from(spec.as_bytes()[0]).to_ascii_uppercase(),
                &spec[2..],
            )
        } else {
            (self.drive, spec)
        };
        let root = self.root(drive)?;
        let mut path = if tail.starts_with(['\\', '/']) {
            root.clone()
        } else {
            self.current_dir(drive, &root)
        };
        for part in tail.split(['\\', '/']) {
            match part {
                "" | "." => (),
                ".." => {
                    if path != root {
                        path.pop();
                    }
                }
                _ => path.push(part),
            }
        }
        Ok((drive, path))
    }
    fn set_directory(&mut self, arg: &str) -> Result<(), &'static str> {
        let (drive, path) = self.resolve(arg)?;
        if !fs::is_dir(&path) {
            return Err("Invalid directory");
        }
        self.drive_dirs[Self::drive_slot(self.drive)] = Some(self.cwd.clone());
        self.cwd = path;
        self.drive = drive;
        Ok(())
    }

    fn directory(&mut self, arg: &str) -> Result<(), &'static str> {
        let (bare, arg) = if arg.eq_ignore_ascii_case("/b") {
            (true, "")
        } else if arg.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("/b ")) {
            (true, arg[3..].trim())
        } else if let Some(s) = arg.get(..arg.len().saturating_sub(3))
            && arg[s.len()..].eq_ignore_ascii_case(" /b")
        {
            (true, s.trim())
        } else {
            (false, arg)
        };
        let (drive, mut path) = self.resolve(arg)?;
        let pattern = if fs::is_dir(&path) {
            "*".to_owned()
        } else {
            let mask = path
                .file_name()
                .ok_or("File not found")?
                .to_string_lossy()
                .into_owned();
            path.pop();
            mask
        };
        let files = fs::read_dir(&path).map_err(|_| "File not found")?;
        let mut sorted = files
            .filter_map(Result::ok)
            .filter(|e| {
                let name = e.file_name();
                let s = name.to_string_lossy();
                !s.starts_with('.') && matches_spec(&s, &pattern)
            })
            .take(1001)
            .collect::<Vec<_>>();
        sorted.sort_by_key(|e| e.file_name().to_ascii_lowercase());
        if !bare {
            let root = self.root(drive)?;
            let rel = path.strip_prefix(root).unwrap_or(&path);
            self.line(format!(
                " Directory of {drive}:\\{}",
                rel.to_string_lossy().replace('/', "\\")
            ));
            self.line("");
        }
        let mut n = 0;
        let mut total = 0u64;
        for entry in sorted.iter().take(1000) {
            let name = entry
                .file_name()
                .to_string_lossy()
                .replace(['\r', '\n'], " ");
            if bare {
                self.line(name);
                continue;
            }
            let kind = entry.file_type().ok();
            let size = if kind.is_some_and(|ft| ft.is_dir()) {
                "<DIR>".into()
            } else if kind.is_some_and(|ft| ft.is_symlink()) {
                "<LINK>".into()
            } else {
                let size = entry.metadata().map_or(0, |m| m.len());
                total = total.saturating_add(size);
                n += 1;
                size.to_string()
            };
            self.line(format!("{size:>13}  {name}"));
        }
        if sorted.len() > 1000 {
            self.line("Directory display limited to 1000 entries.")
        }
        if !bare {
            self.line(format!("{n:>6} file(s) {total:>14} bytes"))
        }
        Ok(())
    }

    fn command(&mut self, text: &str) -> Result<Action, &'static str> {
        let text = text.trim();
        let (cmd, arg) = text
            .split_once(char::is_whitespace)
            .map_or((text, ""), |(cmd, arg)| (cmd, arg.trim()));
        if cmd.is_empty() {
            return Ok(Action::None);
        }
        if cmd.len() == 2 && cmd.ends_with(':') {
            self.set_directory(cmd)?;
            return Ok(Action::None);
        }
        match cmd.to_ascii_lowercase().as_str() {
            "cd" | "chdir" if arg.is_empty() => self.line(self.display_path()),
            "cd" | "chdir" => self.set_directory(arg)?,
            "cd.." | "cd\\" | "cd/" => self.set_directory(&cmd[2..])?,
            "cls" => self.clear_screen(),
            "ver" => self.line(VERSION),
            "echo" => self.line(arg),
            "exit" => return Ok(Action::Close),
            "dir" => self.directory(arg)?,
            "help" | "/?" => {
                self.line(COMMANDS);
                let volume = crate::platform::words::VOLUME;
                self.line(format!("A: Documents    C: {volume}    Z: Downloads"));
                self.line("DIR [path] [/B] lists files. Try DIR *.TXT or CD ..");
                self.line("TYPE displays UTF-8 or DOS text. Use quotes around paths.");
                self.line("Up/Down: history    PgUp/PgDn: scroll    ESC: clear input");
            }
            "type" => {
                let (_, path) = self.resolve(arg)?;
                let bytes = read_file(&path, 65_536)
                    .map_err(|_| "Cannot read this file (64 KB maximum).")?;
                if bytes.contains(&0) {
                    return Err("Binary file");
                }
                // DOS uses ^Z as the logical end of a text file.
                let bytes = bytes.split(|&b| b == 0x1a).next().unwrap_or_default();
                let text = String::from_utf8(bytes.to_vec())
                    .unwrap_or_else(|e| e.into_bytes().into_iter().map(oem::from_oem).collect());
                for line in text.lines() {
                    self.line(line.replace('\t', "    "))
                }
            }
            "time" | "date" => {
                let now = crate::platform::now();
                self.line(if cmd.eq_ignore_ascii_case("date") {
                    format!(
                        "{:?} {:02}/{:02}/{}",
                        now.weekday(),
                        now.month() as u8,
                        now.day(),
                        now.year()
                    )
                } else {
                    format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second())
                })
            }
            _ if is_command_com(cmd) => self.line(VERSION),
            _ if get_extension(cmd)
                || get_pure_name(cmd).to_ascii_lowercase().ends_with(".exe")
                || get_pure_name(cmd).to_ascii_lowercase().ends_with(".com") =>
            {
                return Err("This command requires a DOS runtime.");
            }
            _ => return Err("Bad command or file name"),
        }
        Ok(Action::None)
    }

    fn enter(&mut self) -> Action {
        let text = std::mem::take(&mut self.input);
        self.point = 0;
        self.offset = 0;
        self.line(format!("{}>{text}", self.display_path()));
        if !text.trim().is_empty() && self.history.back() != Some(&text) {
            if self.history.len() == 80 {
                self.history.pop_front();
            }
            self.history.push_back(text.clone());
        }
        self.history_index = self.history.len();
        self.command(&text).unwrap_or_else(|err| {
            self.line(err);
            Action::None
        })
    }
    fn insert(&mut self, s: &str) {
        let n = INPUT_LIMIT.saturating_sub(self.input.chars().count());
        let text: String = s.chars().filter(|ch| !ch.is_control()).take(n).collect();
        self.input.insert_str(self.point, &text);
        self.point += text.len();
        self.offset = 0;
    }
    // Allocate character cells only for the visible area. Wrapping a
    // 64 KiB file at one column must not allocate 65,536 separate vectors.
    fn screen(&self, cols: usize, visible: usize) -> Screen {
        let prompt = format!("{}>", self.display_path());
        let at = prompt.chars().count() + self.input[..self.point].chars().count();
        let input = format!("{prompt}{} ", self.input);
        let height = |s: &str| s.chars().count().max(1).div_ceil(cols);
        let output_rows = self.output.iter().map(|s| height(s)).sum::<usize>();
        let max_scroll = (output_rows + height(&input)).saturating_sub(visible);
        let first = if self.offset == 0 {
            max_scroll.min(output_rows + at / cols)
        } else {
            max_scroll.saturating_sub(self.offset)
        };
        let mut skip = first;
        let mut rows = Vec::new();
        for line in self.output.iter().chain(std::iter::once(&input)) {
            if rows.len() >= visible {
                break;
            }
            let n = height(line);
            if skip >= n {
                skip -= n;
                continue;
            }
            let mut chars = line.chars().skip(skip * cols);
            for _ in skip..n {
                if rows.len() >= visible {
                    break;
                }
                rows.push(chars.by_ref().take(cols).collect())
            }
            skip = 0;
        }
        Screen {
            rows,
            max_scroll,
            cursor: (
                at % cols,
                (output_rows + at / cols)
                    .checked_sub(first)
                    .unwrap_or(usize::MAX),
            ),
        }
    }
}

struct Screen {
    rows: Vec<String>,
    max_scroll: usize,
    cursor: (usize, usize),
}

impl App for Prompt {
    fn title(&self) -> String {
        "MS-DOS Prompt".into()
    }
    fn menus(&self) -> Vec<Menu> {
        vec![
            (
                "&Edit",
                vec![
                    Item::new("&Copy Screen", "copy"),
                    Item::new("&Paste", "paste"),
                    Item::new("C&lear", "clear"),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            help("&About MS-DOS Prompt..."),
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        c.fill(r, BLACK);
        let cols = (r.w / 8).max(1) as usize;
        let visible = (r.h / 12).max(1) as usize;
        let screen = self.screen(cols, visible);
        let (cx, cy) = screen.cursor;
        for (i, s) in screen.rows.iter().enumerate() {
            let y = r.y + 12 * i as i32;
            for (j, ch) in s.chars().enumerate() {
                draw_cell(c, r.x + 8 * j as i32, y, ch)
            }
            if active && now % 1000 < 500 && i == cy {
                c.fill(Rect::new(r.x + cx as i32 * 8, y + 10, 8, 2), GRAY)
            }
        }
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        let visible = (h / 12).max(1) as usize;
        match e {
            Event::Text(s) => self.insert(&s),
            Event::Paste(s) => {
                // Keep return strokes explicit. Pasted lines can be inspected
                // before Enter, and can never trigger a second command.
                self.insert(&tty_paste(&s).replace(['\r', '\n'], " "));
            }
            Event::Command("copy") => {
                return Action::Copy(
                    self.screen((w / 8).max(1) as usize, visible)
                        .rows
                        .join("\n"),
                );
            }
            Event::Command("paste") => return Action::Paste,
            Event::Command("clear") => self.clear_screen(),
            Event::Command("exit") => return Action::Close,
            Event::Command("help") | Event::Key(Key::F(1), _) => {
                return message("MS-DOS Prompt", &format!("{INTRO}\n\n{COMMANDS}"));
            }
            Event::Command("about") => return Action::About,
            Event::Scroll(_, _, _, dy, _) => {
                let max = self.screen((w / 8).max(1) as usize, visible).max_scroll;
                self.offset = self.offset.saturating_add_signed(dy as isize).min(max)
            }
            Event::Key(Key::Char('v'), m) if m.shortcut() => return Action::Paste,
            Event::Key(Key::Char('c'), m) if m.cmd => {
                return self.event(Event::Command("copy"), w, h);
            }
            Event::Key(Key::Enter, _) => return self.enter(),
            Event::Key(Key::PageUp, _) => {
                return self.event(
                    Event::Scroll(0, 0, 0, visible as i32, Mods::default()),
                    w,
                    h,
                );
            }
            Event::Key(Key::PageDown, _) => self.offset = self.offset.saturating_sub(visible),
            Event::Key(key, m) => {
                self.offset = 0;
                let prev = self.input[..self.point]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i);
                let next = self.input[self.point..]
                    .chars()
                    .next()
                    .map_or(self.point, |c| self.point + c.len_utf8());
                match key {
                    Key::Escape => {
                        self.input.clear();
                        self.point = 0
                    }
                    Key::Char('c') if m.ctrl => {
                        self.input.clear();
                        self.point = 0;
                        self.line("^C")
                    }
                    Key::Home => self.point = 0,
                    Key::End => self.point = self.input.len(),
                    Key::Left => self.point = prev,
                    Key::Right => self.point = next,
                    Key::Backspace => {
                        self.input.drain(prev..self.point);
                        self.point = prev
                    }
                    Key::Delete => {
                        self.input.drain(self.point..next);
                    }
                    Key::Up | Key::Down => {
                        self.history_index = if key == Key::Up {
                            self.history_index.saturating_sub(1)
                        } else {
                            (self.history_index + 1).min(self.history.len())
                        };
                        self.input = self
                            .history
                            .get(self.history_index)
                            .cloned()
                            .unwrap_or_default();
                        self.point = self.input.len()
                    }
                    _ => (),
                }
            }
            _ => (),
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tty_parse_and_paste() {
        assert!(get_extension("C:\\TOOLS\\GO.BaT"));
        assert_eq!(get_pure_name("a:foo/bar\\BAZ.COM"), "BAZ.COM");
        assert!(is_command_com("d:COMMAND.COM"));
        assert!(!is_command_com("C:\\COMMAND.COM"));
        assert_eq!(tty_paste("one\r\ntwo\0zzz"), "one\rtwo");
        let mut p = Prompt::default();
        p.event(Event::Paste("exit\r\necho hi".into()), 640, 375);
        assert_eq!(p.input, "exit echo hi");
        assert!(p.history.is_empty());
    }
    #[test]
    fn wildcard_and_scrollback() {
        assert!(matches_spec("README", "*.*"));
        assert!(matches_spec("sample.txt", "S*?.TXT"));
        assert!(!matches_spec("sample", "*.TXT"));
        assert!(matches_spec("Übersicht", "?bersicht"));
        let mut p = Prompt::default();
        p.clear_screen();
        for _ in 0..7 {
            p.line("a".repeat(65536))
        }
        assert_eq!(p.output_bytes, BYTE_LIMIT);
        assert_eq!(p.screen(1, 5).rows.len(), 5);
        p.command("cls").unwrap();
        assert_eq!(p.output_bytes, 0);
    }
    #[test]
    fn read_only_commands_and_history() {
        let temp =
            std::env::temp_dir().join(format!("plausible-prompt-{}-test", std::process::id()));
        fs::create_dir(&temp).unwrap();
        fs::write(temp.join("sample file.txt"), "First\r\nSecond").unwrap();
        let mut p = Prompt {
            cwd: temp.clone(),
            ..Default::default()
        };
        p.insert("type \"sample file.txt\"");
        p.enter();
        assert_eq!(p.output.back().unwrap(), "Second");
        p.command("dir *.TXT /B").unwrap();
        assert_eq!(p.output.back().unwrap(), "sample file.txt");
        p.event(Event::Key(Key::Up, Mods::default()), 640, 375);
        assert!(p.input.starts_with("type "));
        assert!(p.command("del sample file.txt").is_err());
        assert!(p.command("nc.exe").is_err());
        assert!(p.command("echo Ü").is_ok());
        assert!(matches!(p.command("exit"), Ok(Action::Close)));
        fs::write(temp.join("sample file.txt"), b"Caf\x82\x1aunused").unwrap();
        p.command("type sample file.txt").unwrap();
        assert_eq!(p.output.back().unwrap(), "Café");
        fs::remove_file(temp.join("sample file.txt")).unwrap();
        fs::remove_dir(temp).unwrap();
    }
}
