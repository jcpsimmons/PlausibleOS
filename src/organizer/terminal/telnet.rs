//! The client side of RFC 854 option negotiation. A reply is sent only when
//! an option changes state, so a peer cannot start a negotiation loop. Every
//! buffer has a fixed limit because the other end is not trusted.
use super::screen::{HEIGHT, WIDTH};
use crate::mainapps::oem::from_oem;

const SE: u8 = 240;
const SB: u8 = 250;
const WILL: u8 = 251;
const WONT: u8 = 252;
const DO: u8 = 253;
const DONT: u8 = 254;
const IAC: u8 = 255;

const BINARY: u8 = 0;
const ECHO: u8 = 1;
const SGA: u8 = 3;
const TTYPE: u8 = 24;
const NAWS: u8 = 31;
/// Private option for PDL Net messages. A node asks with WILL, then sends
/// SB NOTIFY sender NUL text SE. Other systems never see it.
pub const NOTIFY: u8 = 200;

const SUB_LIMIT: usize = 512;
const NAME_LIMIT: usize = 24;
const TEXT_LIMIT: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// The remote system took over echo, or gave it back.
    Echo(bool),
    /// A short message from another caller, already reduced to plain text.
    Notice { from: String, text: String },
}

enum State {
    Data,
    Command,
    Option(u8),
    Sub,
    SubCommand,
}

pub struct Telnet {
    state: State,
    sub: Vec<u8>,
    remote: [bool; 256],
    local: [bool; 256],
    cr: bool,
    /// Set once the peer has spoken telnet.
    seen: bool,
}
impl Default for Telnet {
    fn default() -> Self {
        Self {
            state: State::Data,
            sub: Vec::new(),
            remote: [false; 256],
            local: [false; 256],
            cr: false,
            seen: false,
        }
    }
}

/// Text from another person: printable code page 437 only, in one line.
fn plain(bytes: &[u8], limit: usize) -> String {
    bytes
        .iter()
        .filter(|&&b| b >= 32 && b != 127)
        .take(limit)
        .map(|&b| from_oem(b))
        .collect()
}

impl Telnet {
    /// Split received bytes into screen data and signals. Replies are
    /// appended to `out`, which the caller bounds.
    pub fn receive(
        &mut self,
        bytes: &[u8],
        data: &mut Vec<u8>,
        signals: &mut Vec<Signal>,
        out: &mut Vec<u8>,
    ) {
        for &b in bytes {
            match self.state {
                State::Data if b == IAC => self.state = State::Command,
                State::Data => {
                    let padding = self.cr && b == 0 && self.seen;
                    self.cr = b == b'\r';
                    if !padding {
                        data.push(b)
                    }
                }
                State::Command => {
                    self.state = match b {
                        IAC => {
                            data.push(b);
                            State::Data
                        }
                        WILL..=DONT => State::Option(b),
                        SB => {
                            self.sub.clear();
                            State::Sub
                        }
                        _ => State::Data,
                    };
                    self.seen |= b != IAC;
                }
                State::Option(command) => {
                    self.state = State::Data;
                    self.option(command, b, signals, out)
                }
                State::Sub if b == IAC => self.state = State::SubCommand,
                State::Sub => self.append(b),
                State::SubCommand => {
                    self.state = State::Sub;
                    match b {
                        IAC => self.append(b),
                        SE => {
                            self.state = State::Data;
                            self.subnegotiation(signals, out)
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    /// One byte past the limit marks the message as oversized.
    fn append(&mut self, b: u8) {
        if self.sub.len() <= SUB_LIMIT {
            self.sub.push(b)
        }
    }
    fn option(&mut self, command: u8, opt: u8, signals: &mut Vec<Signal>, out: &mut Vec<u8>) {
        let on = matches!(command, WILL | DO);
        let theirs = matches!(command, WILL | WONT);
        let (table, supported, yes, no) = if theirs {
            let ok = matches!(opt, BINARY | ECHO | SGA | NOTIFY);
            (&mut self.remote, ok, DO, DONT)
        } else {
            let ok = matches!(opt, BINARY | SGA | TTYPE | NAWS);
            (&mut self.local, ok, WILL, WONT)
        };
        if on && !supported {
            out.extend([IAC, no, opt]);
            return;
        }
        if table[opt as usize] == on {
            return;
        }
        table[opt as usize] = on;
        out.extend([IAC, if on { yes } else { no }, opt]);
        if theirs && opt == ECHO {
            signals.push(Signal::Echo(on))
        }
        if !theirs && opt == NAWS && on {
            out.extend([IAC, SB, NAWS, 0, WIDTH as u8, 0, HEIGHT as u8, IAC, SE])
        }
    }
    fn subnegotiation(&mut self, signals: &mut Vec<Signal>, out: &mut Vec<u8>) {
        if self.sub.len() > SUB_LIMIT {
            return;
        }
        match self.sub.as_slice() {
            [TTYPE, 1] if self.local[TTYPE as usize] => {
                out.extend([IAC, SB, TTYPE, 0]);
                out.extend(b"ANSI-PLAUSIBLEOS");
                out.extend([IAC, SE]);
            }
            [NOTIFY, body @ ..] if self.remote[NOTIFY as usize] => {
                let mut parts = body.splitn(2, |&b| b == 0);
                let from = plain(parts.next().unwrap_or_default(), NAME_LIMIT);
                let text = plain(parts.next().unwrap_or_default(), TEXT_LIMIT);
                if !from.is_empty() && !text.is_empty() {
                    signals.push(Signal::Notice { from, text })
                }
            }
            _ => {}
        }
    }

    /// Encode typed bytes. CR is the Enter key.
    pub fn encode(&self, bytes: &[u8], out: &mut Vec<u8>) {
        for &b in bytes {
            match b {
                b'\r' if self.seen => out.extend(b"\r\0"),
                b'\r' => out.extend(b"\r\n"),
                IAC if self.seen => out.extend([IAC, IAC]),
                _ => out.push(b),
            }
        }
    }
    /// A no-operation command, sent on a quiet line to find a dead peer.
    pub fn keepalive(&self, out: &mut Vec<u8>) {
        if self.seen {
            out.extend([IAC, 241])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(t: &mut Telnet, input: &[u8]) -> (Vec<u8>, Vec<Signal>, Vec<u8>) {
        let (mut data, mut signals, mut out) = Default::default();
        // One byte at a time also covers every split across packets.
        for b in input {
            t.receive(&[*b], &mut data, &mut signals, &mut out);
        }
        (data, signals, out)
    }

    #[test]
    fn answers_once_and_refuses_the_rest() {
        let mut t = Telnet::default();
        let hello = [IAC, WILL, ECHO, IAC, DO, NAWS, IAC, DO, 35, IAC, WILL, 86];
        let (data, signals, out) = run(&mut t, &hello);
        assert!(data.is_empty());
        assert_eq!(signals, [Signal::Echo(true)]);
        let mut want = vec![IAC, DO, ECHO, IAC, WILL, NAWS];
        want.extend([IAC, SB, NAWS, 0, 80, 0, 24, IAC, SE]);
        want.extend([IAC, WONT, 35, IAC, DONT, 86]);
        assert_eq!(out, want);
        assert!(run(&mut t, &hello[..6]).2.is_empty());
        let (_, signals, out) = run(&mut t, &[IAC, WONT, ECHO]);
        assert_eq!(signals, [Signal::Echo(false)]);
        assert_eq!(out, [IAC, DONT, ECHO]);
    }

    #[test]
    fn data_escapes_and_line_ends() {
        let mut t = Telnet::default();
        let (data, ..) = run(&mut t, b"a\r\0b");
        assert_eq!(data, b"a\r\0b", "raw until the peer speaks telnet");
        let mut out = vec![];
        t.encode(b"x\r", &mut out);
        assert_eq!(out, b"x\r\n");
        let (data, ..) = run(&mut t, b"\xff\xf1a\r\0b\xff\xffc");
        assert_eq!(data, b"a\rb\xffc");
        out.clear();
        t.encode(b"x\xff\r", &mut out);
        assert_eq!(out, b"x\xff\xff\r\0");
    }

    #[test]
    fn notices_need_consent_and_carry_plain_text() {
        let mut t = Telnet::default();
        let mut msg = vec![IAC, SB, NOTIFY];
        msg.extend(b"Eve\x1b[2J\0hi\x1b]52;c;AAAA\x07\r\nthere");
        msg.extend([IAC, SE]);
        assert!(run(&mut t, &msg).1.is_empty());
        run(&mut t, &[IAC, WILL, NOTIFY]);
        assert_eq!(
            run(&mut t, &msg).1,
            [Signal::Notice {
                from: "Eve[2J".into(),
                text: "hi]52;c;AAAAthere".into()
            }]
        );
        let mut big = vec![IAC, SB, NOTIFY, b'a', 0];
        big.extend(vec![b'x'; 1 << 20]);
        big.extend([IAC, SE]);
        assert!(run(&mut t, &big).1.is_empty());
        assert!(t.sub.capacity() < 4096);
        assert_eq!(run(&mut t, b"ok").0, b"ok");
    }
}
