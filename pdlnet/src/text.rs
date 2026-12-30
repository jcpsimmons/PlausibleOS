//! Text from callers and its encoding for each terminal.
//!
//! Callers' words are stored as Unicode limited to the printable characters
//! of code page 437. That excludes every control character in every encoding,
//! so a stored message has nothing a terminal could act on.

use std::{collections::HashMap, sync::LazyLock};

const HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charset {
    Cp437,
    Utf8,
    Ascii,
}
impl Charset {
    /// Choose from the telnet terminal type. An unknown terminal gets ASCII,
    /// because bytes above 127 can be controls there.
    pub fn from_terminal(name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        let any = |list: &[&str]| list.iter().any(|s| name.contains(s));
        if any(&["ansi", "syncterm", "cp437", "netrunner"]) {
            Self::Cp437
        } else if any(&[
            "xterm", "vt1", "vt2", "linux", "screen", "tmux", "rxvt", "kitty", "ghostty", "putty",
        ]) {
            Self::Utf8
        } else {
            Self::Ascii
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Cp437 => "CP437 (BBS clients)",
            Self::Utf8 => "UTF-8 (modern terminals)",
            Self::Ascii => "ASCII only",
        }
    }
}

pub fn from_cp437(b: u8) -> Option<char> {
    match b {
        32..=126 => Some(b as char),
        128.. => HIGH.chars().nth(usize::from(b) - 128),
        _ => None,
    }
}
fn to_cp437(c: char) -> Option<u8> {
    if (' '..='~').contains(&c) {
        return Some(c as u8);
    }
    static CODES: LazyLock<HashMap<char, u8>> = LazyLock::new(|| HIGH.chars().zip(128..).collect());
    CODES.get(&c).copied()
}

/// One line of a caller's text, safe to show to anybody.
pub fn clean(text: &str, limit: usize) -> String {
    let line: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == '\t')
        .map(|c| match c {
            '\t' => ' ',
            c if to_cp437(c).is_some() => c,
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201c}' | '\u{201d}' => '"',
            '\u{2013}' | '\u{2014}' => '-',
            _ => '?',
        })
        .take(limit)
        .collect();
    line.trim_end().to_owned()
}

fn ascii(c: char) -> char {
    match c {
        ' '..='~' => c,
        '─' | '═' => '-',
        '│' | '║' | '▌' | '▐' => '|',
        '░' => '.',
        '▒' => ':',
        '▓' | '█' | '■' => '#',
        '▀' => '"',
        '▄' => '_',
        '·' | '∙' => '.',
        '┌'..='╬' => '+',
        _ => '?',
    }
}

/// Encode the server's own layout, with callers' text already cleaned.
/// Colors are removed for terminals that did not report ANSI support.
pub fn encode(text: &str, charset: Charset, color: bool, out: &mut Vec<u8>) {
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' if !color => {
                // Our own sequences are always CSI with an ASCII final byte.
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            '\x07' | '\x08' | '\r' | '\n' | '\x1b' => out.push(c as u8),
            c if c.is_control() => {}
            c => match charset {
                Charset::Cp437 => out.push(to_cp437(c).unwrap_or(b'?')),
                Charset::Ascii => out.push(ascii(c) as u8),
                Charset::Utf8 => {
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
            },
        }
    }
}

/// Break one line into rows of at most `width` characters, at spaces.
pub fn wrap(line: &str, width: usize) -> Vec<String> {
    let mut rows = vec![];
    let mut rest: Vec<char> = line.chars().collect();
    while rest.len() > width {
        let at = rest[..=width]
            .iter()
            .rposition(|c| *c == ' ')
            .filter(|&i| i > 0);
        let tail = rest.split_off(at.unwrap_or(width));
        rows.push(rest.iter().collect::<String>().trim_end().to_owned());
        rest = tail;
        if at.is_some() {
            rest.remove(0);
        }
    }
    rows.push(rest.into_iter().collect());
    rows
}

/// Handles are ASCII so that two of them can never look the same.
pub fn valid_handle(s: &str) -> Result<(), &'static str> {
    const RESERVED: [&str; 12] = [
        "new", "guest", "sysop", "admin", "root", "system", "pdl", "pdlnet", "pdl-net", "operator",
        "server", "janus",
    ];
    if !(2..=16).contains(&s.len()) {
        return Err("Handles are 2 to 16 characters.");
    }
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || !s.as_bytes()[0].is_ascii_alphanumeric()
    {
        return Err("Use letters, numbers, dashes, dots and underscores.");
    }
    if RESERVED.contains(&s.to_ascii_lowercase().as_str()) {
        return Err("That handle is reserved.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_text_has_no_controls_in_any_encoding() {
        let evil = "a\x1b[2J\u{9b}31m\u{9d}0;x\u{7}\u{202e}b\u{200b}\r\n\0\x7fé\u{a0}";
        let safe = clean(evil, 100);
        assert_eq!(safe, "a[2J31m0;x?b?é?");
        for set in [Charset::Cp437, Charset::Utf8, Charset::Ascii] {
            let mut out = vec![];
            encode(&safe, set, true, &mut out);
            assert!(!out.iter().any(|b| *b < 32 || *b == 127), "{set:?}");
        }
        // Raw bytes that spell C1 controls in UTF-8 arrive as two CP437
        // characters and leave as two characters.
        let typed: String = [0xc2, 0x9b].into_iter().filter_map(from_cp437).collect();
        let mut out = vec![];
        encode(&clean(&typed, 9), Charset::Utf8, true, &mut out);
        assert_eq!(std::str::from_utf8(&out).unwrap(), "┬¢");
        let mut out = vec![];
        encode(&clean(&typed, 9), Charset::Ascii, true, &mut out);
        assert!(out.is_ascii());
    }
    #[test]
    fn code_page_round_trip() {
        assert_eq!(HIGH.chars().count(), 127);
        for b in (32..=126).chain(128..=254) {
            assert_eq!(to_cp437(from_cp437(b).unwrap()), Some(b));
        }
        assert_eq!(from_cp437(255), None);
        assert_eq!(from_cp437(27), None);
    }
    #[test]
    fn wrapping_and_color_removal() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4), [""]);
        let mut out = vec![];
        encode("\x1b[1;36mHi\x1b[0m █", Charset::Ascii, false, &mut out);
        assert_eq!(out, b"Hi #");
    }
    #[test]
    fn handles() {
        for ok in ["Neo", "dr-j", "a1", "x.y_z"] {
            assert!(valid_handle(ok).is_ok());
        }
        for bad in [
            "",
            "a",
            "SysOp",
            "a b",
            "é2",
            "-ab",
            "12345678901234567",
            "a\x1b[m",
        ] {
            assert!(valid_handle(bad).is_err(), "{bad}");
        }
    }
}
