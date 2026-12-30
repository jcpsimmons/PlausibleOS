//! One caller's line: telnet, terminal encoding, bounded input and output,
//! timeouts, and messages that arrive from other sessions.
use crate::{
    limit::Rate,
    text::{Charset, encode, from_cp437},
};
use rustls::{ServerConnection, StreamOwned};
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::TcpStream,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};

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
/// Private option understood by PlausibleOS Terminal. See docs/PDLNET.md.
const NOTIFY: u8 = 200;

pub const POLL: Duration = Duration::from_millis(50);
const INPUT_LIMIT: usize = 4096;
const SUB_LIMIT: usize = 64;
/// Output held back while queued keys are still being answered.
const OUT_LIMIT: usize = 64 * 1024;
/// Longest single read or write, so nothing outlasts a ban for long.
const SLICE: Duration = Duration::from_millis(200);
/// All queued output has to leave within this time, however it trickles.
const STALL: Duration = Duration::from_secs(20);

/// Why a session is over.
#[derive(Debug)]
pub enum End {
    Closed,
    Idle,
    Flood,
    Shutdown,
    Dismissed(&'static str),
    Goodbye,
}

/// Sent to a session by other sessions.
pub enum Notice {
    Page { from: String, text: String },
    Dismiss(&'static str),
}

/// A socket with a deadline of its own. rustls keeps reading inside one call
/// while bytes arrive, so a check between calls is not enough.
pub struct Timed {
    pub socket: TcpStream,
    pub until: Instant,
}
impl Timed {
    pub fn new(socket: TcpStream) -> Self {
        let until = Instant::now() + SLICE;
        Self { socket, until }
    }
    /// Allow one more slice, but nothing past `end`.
    pub fn extend(&mut self, end: Option<Instant>) {
        let next = Instant::now() + SLICE;
        self.until = end.map_or(next, |e| e.min(next))
    }
    fn check(&self) -> io::Result<()> {
        if Instant::now() >= self.until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}
impl Read for Timed {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.check()?;
        self.socket.read(buf)
    }
}
impl Write for Timed {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.check()?;
        self.socket.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}

pub enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ServerConnection, Timed>>),
}
impl Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => {
                s.sock.extend(None);
                s.read(buf)
            }
        }
    }
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => {
                s.sock.extend(None);
                s.write(buf)
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Back,
    Kill,
}

enum State {
    Data,
    Command,
    Option(u8),
    Sub,
    SubCommand,
}

pub struct Conn {
    stream: Stream,
    stop: Arc<AtomicBool>,
    notices: Receiver<Notice>,
    /// Messages that arrived while output was still leaving.
    pages: VecDeque<(String, String)>,
    stall: Duration,
    state: State,
    sub: Vec<u8>,
    refused: [bool; 256],
    asked: [bool; 256],
    input: VecDeque<u8>,
    cr: bool,
    out: Vec<u8>,
    pub charset: Charset,
    color: bool,
    known: bool,
    pub rows: usize,
    boxes: bool,
    pub quiet: bool,
    /// The prompt on screen, drawn again after an inline message.
    prompt: String,
    last: Instant,
    pub idle: Duration,
    /// Time allowed to finish logging in.
    pub deadline: Option<Instant>,
    flood: Rate,
    window: (Instant, usize),
}

fn waiting(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

impl Conn {
    pub fn new(
        stream: Stream,
        notices: Receiver<Notice>,
        stop: Arc<AtomicBool>,
        flood: Rate,
        idle: Duration,
    ) -> Self {
        let mut c = Self {
            stream,
            stop,
            notices,
            pages: VecDeque::new(),
            stall: STALL,
            state: State::Data,
            sub: vec![],
            refused: [false; 256],
            asked: [false; 256],
            input: VecDeque::new(),
            cr: false,
            out: vec![],
            charset: Charset::Ascii,
            color: false,
            known: false,
            rows: 24,
            boxes: false,
            quiet: false,
            prompt: String::new(),
            last: Instant::now(),
            idle,
            deadline: None,
            flood,
            window: (Instant::now(), 0),
        };
        for (command, option) in [
            (WILL, ECHO),
            (WILL, SGA),
            (DO, SGA),
            (WILL, BINARY),
            (DO, BINARY),
            (DO, TTYPE),
            (DO, NAWS),
        ] {
            c.asked[option as usize] = true;
            c.out.extend([IAC, command, option]);
        }
        c
    }

    /// Give the caller's telnet a moment to say what it is.
    pub fn settle(&mut self) -> Result<(), End> {
        let start = Instant::now();
        while !self.known && start.elapsed() < Duration::from_millis(1500) {
            self.pump()?
        }
        Ok(())
    }

    fn telnet(&mut self, b: u8) {
        match self.state {
            State::Data if b == IAC => self.state = State::Command,
            State::Data => {
                let pair = self.cr && matches!(b, b'\n' | 0);
                self.cr = b == b'\r';
                if !pair {
                    self.input.push_back(if b == b'\n' { b'\r' } else { b })
                }
            }
            State::Command => {
                self.state = match b {
                    IAC => {
                        self.input.push_back(b);
                        State::Data
                    }
                    WILL..=DONT => State::Option(b),
                    SB => {
                        self.sub.clear();
                        State::Sub
                    }
                    _ => State::Data,
                }
            }
            State::Option(command) => {
                self.state = State::Data;
                match (command, b) {
                    (WILL, TTYPE) => self.out.extend([IAC, SB, TTYPE, 1, IAC, SE]),
                    (WONT, TTYPE) => self.known = true,
                    (DO, NOTIFY) if self.asked[NOTIFY as usize] => self.boxes = true,
                    (DONT, NOTIFY) => self.boxes = false,
                    // Refuse anything we did not raise, once per option.
                    (WILL | DO, _)
                        if !self.asked[b as usize]
                            && !std::mem::replace(&mut self.refused[b as usize], true) =>
                    {
                        let no = if command == WILL { DONT } else { WONT };
                        self.out.extend([IAC, no, b])
                    }
                    _ => {}
                }
            }
            State::Sub if b == IAC => self.state = State::SubCommand,
            State::Sub => {
                if self.sub.len() < SUB_LIMIT {
                    self.sub.push(b)
                }
            }
            State::SubCommand => {
                self.state = State::Sub;
                if b == SE {
                    self.state = State::Data;
                    self.subnegotiation()
                }
            }
        }
    }
    fn subnegotiation(&mut self) {
        match self.sub.as_slice() {
            [TTYPE, 0, name @ ..] if !self.known => {
                let name = String::from_utf8_lossy(name).into_owned();
                self.known = true;
                self.charset = Charset::from_terminal(&name);
                self.color = self.charset != Charset::Ascii;
                if name.contains("PLAUSIBLEOS") {
                    self.asked[NOTIFY as usize] = true;
                    self.out.extend([IAC, WILL, NOTIFY])
                }
            }
            [NAWS, _, _, hi, lo] => {
                let rows = usize::from(*hi) << 8 | usize::from(*lo);
                self.rows = if rows == 0 { 24 } else { rows.clamp(16, 60) }
            }
            _ => {}
        }
    }

    pub fn put(&mut self, text: &str) {
        encode(text, self.charset, self.color, &mut self.out)
    }

    /// Everything that ends a call from outside. Every wait checks this.
    fn check(&mut self) -> Result<(), End> {
        if self.stop.load(Ordering::Acquire) {
            return Err(End::Shutdown);
        }
        while let Ok(n) = self.notices.try_recv() {
            match n {
                Notice::Dismiss(why) => return Err(End::Dismissed(why)),
                Notice::Page { from, text } if !self.quiet && self.pages.len() < 16 => {
                    self.pages.push_back((from, text))
                }
                Notice::Page { .. } => {}
            }
        }
        if self.last.elapsed() > self.idle || self.deadline.is_some_and(|d| Instant::now() > d) {
            return Err(End::Idle);
        }
        Ok(())
    }

    /// Write everything queued. Only this caller waits for a slow line.
    pub fn flush(&mut self) -> Result<(), End> {
        let start = Instant::now();
        while !self.out.is_empty() {
            match self.stream.write(&self.out) {
                Ok(0) => return Err(End::Closed),
                Ok(n) => {
                    self.out.drain(..n);
                }
                Err(e) if waiting(&e) => {}
                Err(_) => return Err(End::Closed),
            }
            self.check()?;
            if start.elapsed() > self.stall {
                return Err(End::Closed);
            }
        }
        Ok(())
    }

    /// Flush, wait briefly for input, and deliver messages.
    fn pump(&mut self) -> Result<(), End> {
        self.flush()?;
        self.check()?;
        while let Some((from, text)) = self.pages.pop_front() {
            self.show(&from, &text)
        }
        if self.input.len() >= INPUT_LIMIT {
            return Ok(());
        }
        let mut buf = [0; 1024];
        match self.stream.read(&mut buf) {
            Ok(0) => Err(End::Closed),
            Ok(n) => {
                if self.window.0.elapsed() > self.flood.window {
                    self.window = (Instant::now(), 0)
                }
                self.window.1 += n;
                if self.window.1 > self.flood.count {
                    return Err(End::Flood);
                }
                let before = self.input.len();
                for &b in &buf[..n] {
                    self.telnet(b)
                }
                // Telnet housekeeping does not count as activity.
                if self.input.len() > before {
                    self.last = Instant::now()
                }
                Ok(())
            }
            Err(e) if waiting(&e) => Ok(()),
            Err(_) => Err(End::Closed),
        }
    }

    fn show(&mut self, from: &str, text: &str) {
        if self.boxes {
            let mut body = vec![];
            encode(from, Charset::Cp437, false, &mut body);
            body.push(0);
            encode(text, Charset::Cp437, false, &mut body);
            self.out.extend([IAC, SB, NOTIFY]);
            for b in body {
                self.out.push(b);
                if b == IAC {
                    self.out.push(b)
                }
            }
            self.out.extend([IAC, SE]);
        } else {
            let line = format!(
                "\r\n\x1b[1;33m* Message from {from}:\x1b[0m {text}\r\n{}",
                self.prompt
            );
            self.put(&line)
        }
    }

    fn byte(&mut self) -> Result<u8, End> {
        loop {
            // Queued keys can each draw a page. Do not let the pages pile up.
            if self.out.len() > OUT_LIMIT {
                self.flush()?
            }
            self.check()?;
            if let Some(b) = self.input.pop_front() {
                return Ok(b);
            }
            self.pump()?
        }
    }

    /// The next key. Arrow keys and other sequences are swallowed.
    pub fn key(&mut self) -> Result<Key, End> {
        loop {
            let b = self.byte()?;
            return Ok(match b {
                b'\r' => Key::Enter,
                8 | 127 => Key::Back,
                21 => Key::Kill,
                27 => {
                    // A lone Escape has nothing behind it yet.
                    if matches!(self.input.front(), Some(b'[' | b'O')) {
                        self.input.pop_front();
                        for _ in 0..16 {
                            match self.input.pop_front() {
                                Some(b) if !(0x40..0x7f).contains(&b) => {}
                                _ => break,
                            }
                        }
                    }
                    continue;
                }
                0..=31 => continue,
                128.. if self.charset == Charset::Utf8 => {
                    let more = match b {
                        0xc2..=0xdf => 1,
                        0xe0..=0xef => 2,
                        0xf0..=0xf4 => 3,
                        _ => continue,
                    };
                    let mut bytes = vec![b];
                    for _ in 0..more {
                        bytes.push(self.byte()?)
                    }
                    match std::str::from_utf8(&bytes) {
                        Ok(s) => match s.chars().next() {
                            Some(c) if !c.is_control() => Key::Char(c),
                            _ => continue,
                        },
                        Err(_) => continue,
                    }
                }
                _ => match from_cp437(b) {
                    Some(c) => Key::Char(c),
                    None => continue,
                },
            });
        }
    }

    /// Show a prompt and wait for one key.
    pub fn ask_key(&mut self, prompt: &str) -> Result<Key, End> {
        self.prompt = prompt.to_owned();
        self.put(prompt);
        let key = self.key();
        self.prompt.clear();
        key
    }

    /// A line editor with a hard limit. Extra typing is dropped.
    pub fn line(&mut self, prompt: &str, limit: usize, secret: bool) -> Result<String, End> {
        self.put(prompt);
        self.edit(prompt, String::new(), limit, secret, false)
            .map(|(line, _)| line)
    }

    /// The body editor's line. A full line carries its last word down.
    pub fn wrapped_line(
        &mut self,
        prompt: &str,
        start: String,
        limit: usize,
    ) -> Result<(String, Option<String>), End> {
        self.put(prompt);
        self.put(&start);
        self.edit(prompt, start, limit, false, true)
    }

    fn edit(
        &mut self,
        prompt: &str,
        mut text: String,
        limit: usize,
        secret: bool,
        wrap: bool,
    ) -> Result<(String, Option<String>), End> {
        let mut count = text.chars().count();
        loop {
            self.prompt = if secret {
                format!("{prompt}{}", "*".repeat(count))
            } else {
                format!("{prompt}{text}")
            };
            let key = self.key()?;
            match key {
                Key::Enter => break,
                Key::Back => {
                    if text.pop().is_some() {
                        count -= 1;
                        self.put("\x08 \x08")
                    }
                }
                Key::Kill => {
                    self.put(&"\x08 \x08".repeat(count));
                    text.clear();
                    count = 0
                }
                Key::Char(c) if count < limit => {
                    text.push(c);
                    count += 1;
                    if secret {
                        self.put("*")
                    } else {
                        self.put(c.encode_utf8(&mut [0; 4]))
                    }
                }
                Key::Char(c) if wrap => {
                    let tail = match text.rfind(' ') {
                        Some(i) if c != ' ' => text.split_off(i + 1),
                        _ => String::new(),
                    };
                    self.put(&"\x08 \x08".repeat(tail.chars().count()));
                    self.put("\r\n");
                    self.prompt.clear();
                    let next = if c == ' ' {
                        String::new()
                    } else {
                        format!("{tail}{c}")
                    };
                    return Ok((text, Some(next)));
                }
                Key::Char(_) => {}
            }
        }
        self.prompt.clear();
        self.put("\r\n");
        Ok((text, None))
    }

    /// Last words. Never waits long, whatever the caller is doing.
    pub fn close(mut self, text: &str) {
        self.put(text);
        let start = Instant::now();
        while !self.out.is_empty() && start.elapsed() < Duration::from_millis(500) {
            match self.stream.write(&self.out) {
                Ok(n) if n > 0 => {
                    self.out.drain(..n);
                }
                Err(e) if waiting(&e) => {}
                _ => break,
            }
        }
        let socket = match &mut self.stream {
            Stream::Plain(s) => s,
            Stream::Tls(s) => {
                s.conn.send_close_notify();
                s.sock.extend(None);
                let _ = s.conn.write_tls(&mut s.sock);
                &mut s.sock.socket
            }
        };
        let _ = socket.shutdown(std::net::Shutdown::Write);
        // Read what is already in flight so the goodbye is not lost to a reset.
        // A flood gets no more than a few reads.
        let mut buf = [0; 1024];
        for _ in 0..64 {
            if start.elapsed() > Duration::from_millis(700) {
                break;
            }
            match socket.read(&mut buf) {
                Ok(0) => break,
                Err(e) if !waiting(&e) => break,
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        net::TcpListener,
        sync::mpsc::{self, SyncSender},
        thread,
    };

    fn call() -> (Conn, TcpStream, SyncSender<Notice>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let peer = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(POLL)).unwrap();
        s.set_write_timeout(Some(POLL)).unwrap();
        let (tx, rx) = mpsc::sync_channel(16);
        let c = Conn::new(
            Stream::Plain(s),
            rx,
            Arc::default(),
            Rate::new(1 << 20, 10),
            Duration::from_secs(60),
        );
        (c, peer, tx)
    }
    /// Keeps reading, so every write makes a little progress.
    fn sip(mut peer: TcpStream) {
        thread::spawn(move || {
            let mut buf = [0; 4096];
            while peer.read(&mut buf).is_ok_and(|n| n > 0) {
                thread::sleep(Duration::from_millis(20))
            }
        });
    }
    const LOT: usize = 64 << 20;

    #[test]
    fn a_slow_reader_cannot_outlast_a_ban() {
        let (mut c, peer, tx) = call();
        sip(peer);
        c.out = vec![b'x'; LOT];
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            tx.send(Notice::Dismiss("Banned.")).unwrap();
        });
        // The stall limit would end this with Closed.
        assert!(matches!(c.flush(), Err(End::Dismissed("Banned."))));
    }
    #[test]
    fn a_slow_reader_cannot_outlast_the_timeouts() {
        let (mut c, peer, _tx) = call();
        sip(peer);
        c.out = vec![b'x'; LOT];
        c.stall = Duration::from_millis(300);
        let start = Instant::now();
        assert!(matches!(c.flush(), Err(End::Closed)));
        assert!(start.elapsed() < STALL);
        // From here on a call that outlasts its own limit ends with Closed.
        c.stall = STALL;
        c.deadline = Some(Instant::now() + Duration::from_millis(300));
        assert!(matches!(c.flush(), Err(End::Idle)));
        c.deadline = None;
        c.idle = Duration::from_millis(300);
        assert!(matches!(c.flush(), Err(End::Idle)));
    }
    #[test]
    fn queued_keys_cannot_pile_up_output() {
        let (mut c, mut peer, _tx) = call();
        thread::spawn(move || io::copy(&mut peer, &mut io::sink()));
        c.input = vec![b'x'; 1024].into();
        for _ in 0..1024 {
            c.key().unwrap();
            assert!(c.out.len() <= OUT_LIMIT);
            c.put(&"y".repeat(4000));
        }
    }
}
