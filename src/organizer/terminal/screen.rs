//! TERMINAL/MODEMINP.C modemInp, pCR, pLF, pBackSpace, pTab,
//! pCursHome and pCursRelative, extended with the ANSI and VT100 sequences
//! that bulletin boards use. Sequences can only paint this screen, move its
//! cursor or ask where the cursor is. Everything else is parsed and dropped.
use crate::mainapps::oem::from_oem;
use std::collections::VecDeque;

pub const WIDTH: usize = 80;
pub const HEIGHT: usize = 24;
const BUFFER: usize = 100; // DCUTIL1.C DEFBUFFERLINES
const ONLINE_BUFFER: usize = 1000;
const PARAMS: usize = 48;
/// A string sequence that never ends must not swallow the session.
const STRING_LIMIT: usize = 4096;
const REPLY_LIMIT: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell {
    pub ch: u8,
    /// Foreground in the low nibble, background in the high nibble.
    pub attr: u8,
}
const NORMAL: u8 = 7;
const BLANK: Cell = Cell {
    ch: b' ',
    attr: NORMAL,
};
pub type Row = [Cell; WIDTH];
const EMPTY: Row = [BLANK; WIDTH];

#[derive(Default)]
enum State {
    #[default]
    Normal,
    Escape,
    Charset(u8),
    Csi(Vec<u8>),
    /// OSC, DCS, APC, PM and SOS. The count is all that is kept.
    Text(usize),
    TextEscape,
}

#[derive(Clone, Copy)]
struct Pen {
    fg: u8,
    bg: u8,
    bold: bool,
    reverse: bool,
    hidden: bool,
}
impl Pen {
    const PLAIN: Self = Self {
        fg: 7,
        bg: 0,
        bold: false,
        reverse: false,
        hidden: false,
    };
    fn attr(self) -> u8 {
        let fg = self.fg | if self.bold { 8 } else { 0 };
        let (fg, bg) = if self.reverse {
            (self.bg, fg)
        } else {
            (fg, self.bg)
        };
        (bg << 4) | if self.hidden { bg } else { fg }
    }
}

pub struct Screen {
    pub rows: VecDeque<Row>,
    pub x: usize,
    pub y: usize,
    pub wrap: bool,
    pub vt: bool,
    /// Code page 437 on a dark screen, used for calls and .ANS files.
    pub oem: bool,
    pub cursor: bool,
    /// Answers to status requests. Empty unless a call is up.
    pub reply: Vec<u8>,
    state: State,
    pen: Pen,
    saved: (usize, usize),
    region: (usize, usize),
    graphics: bool,
}
impl Default for Screen {
    fn default() -> Self {
        Self {
            rows: VecDeque::from(vec![EMPTY; HEIGHT]),
            x: 0,
            y: 0,
            wrap: true,
            vt: true,
            oem: false,
            cursor: true,
            reply: Vec::new(),
            state: State::Normal,
            pen: Pen::PLAIN,
            saved: (0, 0),
            region: (0, HEIGHT - 1),
            graphics: false,
        }
    }
}

/// Nearest of the sixteen text colors, for 256 color and RGB requests.
fn nearest(r: u8, g: u8, b: u8) -> u8 {
    let top = r.max(g).max(b);
    if top < 48 {
        return 0;
    }
    let bit = |v: u8, n: u8| if v > top / 2 { n } else { 0 };
    let hue = bit(r, 1) | bit(g, 2) | bit(b, 4);
    match (hue, top) {
        (7, 48..=143) => 8,
        (_, 200..) => hue | 8,
        _ => hue,
    }
}
fn indexed(n: u8) -> u8 {
    match n {
        0..=15 => n,
        16..=231 => {
            let n = n - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            nearest(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        _ => {
            let v = 8 + 10 * (n - 232);
            nearest(v, v, v)
        }
    }
}

impl Screen {
    pub fn current(&self) -> usize {
        self.base() + self.y
    }
    fn base(&self) -> usize {
        self.rows.len() - HEIGHT
    }
    fn blank(&self) -> Row {
        [Cell {
            ch: b' ',
            attr: self.pen.bg << 4 | NORMAL,
        }; WIDTH]
    }
    pub fn clear(&mut self) {
        *self = Self {
            wrap: self.wrap,
            vt: self.vt,
            oem: self.oem,
            ..Self::default()
        }
    }
    /// Forget a partial sequence when the emulation changes.
    pub fn resync(&mut self) {
        self.state = State::Normal
    }
    /// Back to plain text on the whole screen, keeping what is on it.
    pub fn restore(&mut self) {
        self.state = State::Normal;
        self.pen = Pen::PLAIN;
        self.region = (0, HEIGHT - 1);
        self.graphics = false;
        self.wrap = true;
        self.cursor = true;
    }
    fn lf(&mut self) {
        let (top, bottom) = self.region;
        if self.y != bottom {
            self.y = (self.y + 1).min(HEIGHT - 1)
        } else if top == 0 && bottom == HEIGHT - 1 {
            let limit = if self.oem { ONLINE_BUFFER } else { BUFFER };
            while self.rows.len() >= limit {
                self.rows.pop_front();
            }
            self.rows.push_back(self.blank());
        } else {
            self.shift(top, true, 1)
        }
    }
    /// Move the lines from `top` to the bottom margin up or down.
    fn shift(&mut self, top: usize, up: bool, n: usize) {
        let bottom = self.region.1;
        if top > bottom {
            return;
        }
        let height = bottom - top + 1;
        let n = n.min(height);
        let (base, blank) = (self.base(), self.blank());
        for i in 0..height {
            let to = if up { top + i } else { bottom - i };
            let row = if i + n < height {
                self.rows[base + if up { to + n } else { to - n }]
            } else {
                blank
            };
            self.rows[base + to] = row;
        }
    }
    fn sgr(&mut self, values: &[usize]) {
        let mut i = 0;
        while i < values.len() {
            let v = values[i];
            i += 1;
            match v {
                0 => self.pen = Pen::PLAIN,
                1 => self.pen.bold = true,
                2 | 22 => self.pen.bold = false,
                7 => self.pen.reverse = true,
                27 => self.pen.reverse = false,
                8 => self.pen.hidden = true,
                28 => self.pen.hidden = false,
                30..=37 => self.pen.fg = v as u8 - 30,
                39 => self.pen.fg = 7,
                40..=47 => self.pen.bg = v as u8 - 40,
                49 => self.pen.bg = 0,
                90..=97 => self.pen.fg = v as u8 - 82,
                100..=107 => self.pen.bg = v as u8 - 92,
                38 | 48 => {
                    let at = |n: usize| values.get(i + n).map_or(0, |&v| v.min(255) as u8);
                    let color = match at(0) {
                        5 => indexed(at(1)),
                        2 => nearest(at(1), at(2), at(3)),
                        _ => return,
                    };
                    i += if at(0) == 5 { 2 } else { 4 };
                    if v == 38 {
                        self.pen.fg = color
                    } else {
                        self.pen.bg = color
                    }
                }
                _ => {}
            }
        }
    }
    fn answer(&mut self, text: &[u8]) {
        if self.reply.len() + text.len() <= REPLY_LIMIT {
            self.reply.extend_from_slice(text)
        }
    }
    fn csi(&mut self, params: &[u8], op: u8) {
        let private = params.first() == Some(&b'?');
        let list = if private { &params[1..] } else { params };
        // Sequences with other prefixes or intermediates are not ours.
        if !list.iter().all(|c| c.is_ascii_digit() || *c == b';') {
            return;
        }
        let values: Vec<usize> = list
            .split(|&c| c == b';')
            .map(|p| {
                std::str::from_utf8(p)
                    .ok()
                    .and_then(|s| s.parse::<u16>().ok())
                    .unwrap_or(0) as usize
            })
            .collect();
        let value = values[0];
        let n = value.max(1);
        let second = values.get(1).copied().unwrap_or(0);
        let row = self.current();
        if private {
            match (value, op) {
                (7, b'h' | b'l') => self.wrap = op == b'h',
                (25, b'h' | b'l') => self.cursor = op == b'h',
                _ => {}
            }
            return;
        }
        match op {
            b'A' => self.y = self.y.saturating_sub(n),
            b'B' | b'e' => self.y = (self.y + n).min(HEIGHT - 1),
            b'C' | b'a' => self.x = (self.x + n).min(WIDTH - 1),
            b'D' => self.x = self.x.saturating_sub(n),
            b'E' => {
                self.x = 0;
                self.y = (self.y + n).min(HEIGHT - 1)
            }
            b'F' => {
                self.x = 0;
                self.y = self.y.saturating_sub(n)
            }
            b'G' | b'`' => self.x = n.min(WIDTH) - 1,
            b'd' => self.y = n.min(HEIGHT) - 1,
            b'H' | b'f' => {
                self.y = n.min(HEIGHT) - 1;
                self.x = second.clamp(1, WIDTH) - 1;
            }
            b'K' | b'J' if value <= 2 => {
                let blank = self.blank();
                if value != 1 {
                    self.rows[row][self.x..].copy_from_slice(&blank[self.x..])
                }
                if value != 0 {
                    self.rows[row][..=self.x].copy_from_slice(&blank[..=self.x])
                }
                if op == b'J' {
                    for i in self.base()..self.rows.len() {
                        if (i < row && value != 0) || (i > row && value != 1) {
                            self.rows[i] = blank
                        }
                    }
                    // ANSI.SYS also homes the cursor and boards rely on it.
                    if value == 2 && self.oem {
                        (self.x, self.y) = (0, 0)
                    }
                }
            }
            b'X' | b'P' | b'@' => {
                let n = n.min(WIDTH - self.x);
                let (x, blank) = (self.x, self.blank());
                let line = &mut self.rows[row];
                match op {
                    b'P' => {
                        line.copy_within(x + n.., x);
                        line[WIDTH - n..].copy_from_slice(&blank[WIDTH - n..])
                    }
                    b'@' => {
                        line.copy_within(x..WIDTH - n, x + n);
                        line[x..x + n].copy_from_slice(&blank[x..x + n])
                    }
                    _ => line[x..x + n].copy_from_slice(&blank[x..x + n]),
                }
            }
            b'L' | b'M' if self.y >= self.region.0 => self.shift(self.y, op == b'M', n),
            b'S' | b'T' => self.shift(self.region.0, op == b'S', n),
            b'r' => {
                let bottom = if second == 0 {
                    HEIGHT
                } else {
                    second.min(HEIGHT)
                };
                if n < bottom {
                    self.region = (n - 1, bottom - 1);
                    (self.x, self.y) = (0, 0)
                }
            }
            b's' => self.saved = (self.x, self.y),
            b'u' => (self.x, self.y) = self.saved,
            b'm' => self.sgr(&values),
            b'n' if value == 5 => self.answer(b"\x1b[0n"),
            b'n' if value == 6 => {
                let at = format!("\x1b[{};{}R", self.y + 1, self.x + 1);
                self.answer(at.as_bytes())
            }
            b'c' if value == 0 => self.answer(b"\x1b[?1;2c"),
            _ => (),
        }
    }
    fn escape(&mut self, ch: u8) {
        match ch {
            b'[' => self.state = State::Csi(Vec::new()),
            b']' | b'P' | b'_' | b'^' | b'X' => self.state = State::Text(0),
            b'(' | b')' | b'*' | b'+' | b'#' | b' ' | b'%' => self.state = State::Charset(ch),
            b'D' => self.lf(),
            b'E' => {
                self.x = 0;
                self.lf()
            }
            b'M' => {
                if self.y == self.region.0 {
                    self.shift(self.y, false, 1)
                } else {
                    self.y = self.y.saturating_sub(1)
                }
            }
            b'7' => self.saved = (self.x, self.y),
            b'8' => (self.x, self.y) = self.saved,
            b'c' => {
                let (rows, reply) = (
                    std::mem::take(&mut self.rows),
                    std::mem::take(&mut self.reply),
                );
                self.clear();
                self.rows = rows;
                self.reply = reply;
                for i in self.base()..self.rows.len() {
                    self.rows[i] = EMPTY
                }
            }
            _ => (),
        }
    }
    pub fn feed(&mut self, bytes: &[u8]) {
        for &ch in bytes {
            // CAN and SUB abandon a sequence in every state.
            if self.vt && matches!(ch, 24 | 26) {
                self.state = State::Normal;
                continue;
            }
            match std::mem::take(&mut self.state) {
                State::Text(_) if ch == 7 => continue,
                State::Text(n) => {
                    if ch == 27 {
                        self.state = State::TextEscape
                    } else if n < STRING_LIMIT {
                        self.state = State::Text(n + 1)
                    }
                    continue;
                }
                State::TextEscape if ch == b'\\' => continue,
                // Any other escape ends the string and starts a sequence.
                State::TextEscape if ch != 27 => {
                    self.escape(ch);
                    continue;
                }
                _ if ch == 27 && self.vt => {
                    self.state = State::Escape;
                    continue;
                }
                State::Escape => {
                    self.escape(ch);
                    continue;
                }
                State::Charset(slot) => {
                    if slot == b'(' {
                        self.graphics = ch == b'0'
                    }
                    continue;
                }
                State::Csi(mut params) => {
                    if (0x40..=0x7e).contains(&ch) {
                        self.csi(&params, ch)
                    } else if params.len() < PARAMS && (0x20..0x40).contains(&ch) {
                        params.push(ch);
                        self.state = State::Csi(params)
                    }
                    continue;
                }
                State::Normal | State::TextEscape => (),
            }
            match ch {
                b'\r' => self.x = 0,
                b'\n' => self.lf(),
                12 if self.oem => {
                    self.csi(b"2", b'J');
                }
                8 => self.x = self.x.saturating_sub(1),
                b'\t' if self.vt => self.x = ((self.x / 8 + 1) * 8).min(WIDTH - 1),
                0..=31 | 127 => (),
                _ => {
                    let ch = match ch {
                        b'`'..=b'~' if self.graphics && self.oem => {
                            GRAPHICS[usize::from(ch - b'`')]
                        }
                        _ => ch,
                    };
                    let row = self.current();
                    let attr = self.pen.attr();
                    self.rows[row][self.x] = Cell { ch, attr };
                    if self.x < WIDTH - 1 {
                        self.x += 1
                    } else if self.wrap {
                        self.x = 0;
                        self.lf()
                    }
                }
            }
        }
    }
    pub fn text(&self) -> String {
        let lines: Vec<_> = self
            .rows
            .iter()
            .map(|row| {
                let bytes = row.map(|c| c.ch);
                let line = if self.oem {
                    bytes.iter().map(|&b| from_oem(b)).collect()
                } else {
                    super::super::decode(&bytes)
                };
                line.trim_end_matches([' ', '\u{a0}']).to_string()
            })
            .collect();
        lines.join("\r\n").trim_end_matches("\r\n").to_owned()
    }
}

/// DEC special graphics from ` to ~ in code page 437.
const GRAPHICS: [u8; 31] = [
    0xfe, 0xb1, b' ', b' ', b' ', b' ', 0xf8, 0xf1, b' ', b' ', 0xd9, 0xbf, 0xda, 0xc0, 0xc5, 0xc4,
    0xc4, 0xc4, 0xc4, 0xc4, 0xc3, 0xb4, 0xc1, 0xc2, 0xb3, 0xf3, 0xf2, 0xe3, b'!', 0x9c, 0xfa,
];

#[cfg(test)]
mod tests {
    use super::*;

    fn online() -> Screen {
        Screen {
            oem: true,
            ..Screen::default()
        }
    }

    #[test]
    fn input_sequences() {
        let mut a = Screen::default();
        a.feed(b"ABCD\x08X\rZ\r\n\t@");
        assert_eq!(a.text(), "ZBCX\r\n        @");
        a.feed(b"\x1b[2;2H#\x1b[K");
        assert_eq!(a.text(), "ZBCX\r\n #");
        a.feed(b"\x1b[2J");
        assert_eq!(a.text(), "");
    }
    #[test]
    fn wrap_scroll_and_bounds() {
        let mut a = Screen::default();
        a.feed(&[b'x'; WIDTH]);
        assert_eq!((a.x, a.y), (0, 1));
        a.feed(&[10; 120]);
        assert_eq!(a.rows.len(), BUFFER);
        assert_eq!(a.current(), BUFFER - 1);
        a.feed(b"\x1b[9999;9999H");
        assert_eq!((a.x, a.y), (79, 23));
        let mut a = online();
        a.feed(&[10; 5000]);
        assert_eq!(a.rows.len(), ONLINE_BUFFER);
    }
    #[test]
    fn colors_and_line_drawing() {
        let mut a = online();
        a.feed(b"\x1b[1;33;44mA\x1b[0;7mB\x1b[38;5;196;48;2;0;0;200mC\x1b[95mD\x1b[m\xc9\x1b(0q\x1b(Bq");
        let attrs: Vec<u8> = a.rows[0][..5].iter().map(|c| c.attr).collect();
        // Reverse stays set until SGR 0, so C and D swap their colors.
        assert_eq!(attrs, [0x4b, 0x70, 0x9c, 0xdc, 0x07]);
        assert_eq!(a.text(), "ABCD╔─q");
    }
    #[test]
    fn editing_and_margins() {
        let mut a = online();
        a.feed(b"one\r\ntwo\r\nthree\x1b[1;1H\x1b[L\x1b[2;2H\x1b[P\x1b[3;1H\x1b[2@");
        assert_eq!(a.text(), "\r\noe\r\n  two\r\nthree");
        a.feed(b"\x1b[2;3r\x1b[3;1H\n");
        assert_eq!(a.text(), "\r\n  two\r\n\r\nthree");
        assert_eq!(a.rows.len(), HEIGHT, "a partial region keeps no history");
        a.feed(b"\x1b[r\x1b[H\x1bM");
        assert_eq!(a.text(), "\r\n\r\n  two\r\n\r\nthree");
    }
    #[test]
    fn hostile_sequences_only_paint() {
        let mut a = online();
        // Clipboard, title, file download, hyperlink and device strings.
        a.feed(b"\x1b]52;c;ZXZpbA==\x07A\x1b]0;title\x1b\\B\x1b]1337;File=:AAAA\x07C");
        a.feed(b"\x1b]8;;file:///etc/passwd\x1b\\D\x1bP+q\x1b\\E\x1b_x\x1b\\F");
        a.feed(b"\x1b[21t\x1b[5i\x1b[?1049h\x1b[>c\x1b[!pG");
        assert_eq!(a.text(), "ABCDEFG");
        assert!(a.reply.is_empty());
        // Unterminated strings and endless parameters give the screen back.
        a.feed(b"\x1b]");
        a.feed(&vec![b'z'; STRING_LIMIT + 1]);
        a.feed(b"\x1b[");
        a.feed(&vec![b'1'; 100_000]);
        a.feed(b"\r\nok");
        assert!(a.text().ends_with("ok"));
        for _ in 0..10_000 {
            a.feed(b"\x1b[6n")
        }
        assert!(a.reply.len() <= REPLY_LIMIT);
    }
    #[test]
    fn arbitrary_bytes_never_panic() {
        let mut a = online();
        let mut seed = 0x2545_f491_u32;
        let pool = b"\x1b[;?0129ABCDEFGHJKLMPST@Xrsumhlnfd\x08\r\n\t\x1b]P\\\x07\x18(0c78Mz\xff";
        for _ in 0..300_000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            a.feed(&[pool[seed as usize % pool.len()]]);
            assert!(a.x < WIDTH && a.y < HEIGHT && a.rows.len() <= ONLINE_BUFFER);
        }
    }
}
