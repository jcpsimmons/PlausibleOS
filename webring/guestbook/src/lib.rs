//! A guestbook that needs no JavaScript. Signing is a GET form, which is what
//! Janus Navigator and 1994 browsers can send. Standard library only.
use std::{
    collections::{HashMap, VecDeque},
    fs,
    io::{Read, Write},
    net::{IpAddr, Ipv6Addr, TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

pub const NAME_LIMIT: usize = 32;
pub const MESSAGE_LIMIT: usize = 280;
const REQUEST_LIMIT: usize = 8 * 1024;
const SHOWN: usize = 50;
const CONNECTIONS: usize = 32;
const TRACKED: usize = 10_000;

pub struct Config {
    /// Where entries are kept. None keeps them in memory.
    pub data: Option<PathBuf>,
    /// Signatures allowed from one address in each window.
    pub rate: usize,
    pub window: Duration,
    /// Old entries beyond this many are dropped.
    pub keep: usize,
    /// Read the client address from X-Forwarded-For. Only behind your proxy.
    pub trust_proxy: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            data: None,
            rate: 3,
            window: Duration::from_secs(600),
            keep: 500,
            trust_proxy: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    name: String,
    message: String,
}

#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub body: String,
}

pub struct Book {
    config: Config,
    entries: VecDeque<Entry>,
    hits: HashMap<IpAddr, Vec<Instant>>,
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\'' => out += "&#39;",
            c => out.push(c),
        }
    }
    out
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(bytes.len()), 0);
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .filter(|h| bytes[i] == b'%' && h.iter().all(u8::is_ascii_hexdigit))
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (hex, bytes[i]) {
            (Some(byte), _) => {
                out.push(byte);
                i += 2;
            }
            (None, b'+') => out.push(b' '),
            (None, byte) => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// One line of text: control and direction-override characters become spaces.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
                ' '
            } else {
                c
            }
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// An IPv6 household usually holds a whole /64, so count it as one visitor.
fn visitor(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(ip) => IpAddr::V6(Ipv6Addr::from_bits(ip.to_bits() & (!0u128 << 64))),
        ip => ip,
    }
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim())
        .last()
}

fn page(status: u16, title: &str, body: &str) -> Response {
    Response {
        status,
        body: format!(
            "<!DOCTYPE HTML>\n<HTML><HEAD><TITLE>{title}</TITLE></HEAD>\n<BODY>\n<H2>{title}</H2>\n{body}\n\
             <P><A HREF=\"https://win.pdl.wtf/RING.HTM\">PlausibleOS webring</A>\n</BODY></HTML>\n"
        ),
    }
}

fn refusal(status: u16, why: &str) -> Response {
    page(
        status,
        "Not signed",
        &format!("<P>{why}\n<P><A HREF=\"./\">Back</A>"),
    )
}

impl Book {
    pub fn new(config: Config) -> std::io::Result<Self> {
        let mut entries = VecDeque::new();
        if let Some(path) = &config.data {
            match fs::read(path) {
                Ok(bytes) => {
                    for line in String::from_utf8_lossy(&bytes).lines() {
                        if let Some((name, message)) = line.split_once('\t') {
                            entries.push_back(Entry {
                                name: clean(name),
                                message: clean(message),
                            });
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        while entries.len() > config.keep {
            entries.pop_front();
        }
        Ok(Self {
            config,
            entries,
            hits: HashMap::new(),
        })
    }

    fn store(&self) -> std::io::Result<()> {
        let Some(path) = &self.config.data else {
            return Ok(());
        };
        let text: String = self
            .entries
            .iter()
            .map(|e| format!("{}\t{}\n", e.name, e.message))
            .collect();
        let temporary = path.with_extension("new");
        fs::write(&temporary, text)?;
        fs::rename(temporary, path)
    }

    fn allowed(&mut self, ip: IpAddr, now: Instant) -> bool {
        let window = self.config.window;
        let fresh = |t: &Instant| now.saturating_duration_since(*t) < window;
        if self.hits.len() >= TRACKED {
            self.hits.retain(|_, times| times.iter().any(&fresh));
            if self.hits.len() >= TRACKED {
                return false;
            }
        }
        let times = self.hits.entry(visitor(ip)).or_default();
        times.retain(&fresh);
        if times.len() >= self.config.rate {
            return false;
        }
        times.push(now);
        true
    }

    fn index(&self) -> Response {
        let mut body = format!(
            "<FORM ACTION=\"sign\" METHOD=\"get\">\n\
             <P>Name<BR><INPUT TYPE=\"text\" NAME=\"name\" SIZE=\"32\" MAXLENGTH=\"{NAME_LIMIT}\">\n\
             <P>Message<BR><INPUT TYPE=\"text\" NAME=\"message\" SIZE=\"60\" MAXLENGTH=\"{MESSAGE_LIMIT}\">\n\
             <P><INPUT TYPE=\"submit\" VALUE=\"Sign the guestbook\">\n</FORM>\n<HR>\n"
        );
        if self.entries.is_empty() {
            body += "<P>No one has signed yet.\n";
        }
        for entry in self.entries.iter().rev().take(SHOWN) {
            body += &format!(
                "<P><B>{}</B><BR>{}\n",
                escape(&entry.name),
                escape(&entry.message)
            );
        }
        page(200, "Guestbook", &body)
    }

    /// Answer one request. `head` is the request line and headers.
    pub fn respond(&mut self, head: &str, peer: IpAddr, now: Instant) -> Response {
        let mut words = head.lines().next().unwrap_or_default().split(' ');
        let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
        if method != "GET" {
            return refusal(405, "This guestbook takes GET requests.");
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        match path {
            "/" => self.index(),
            "/sign" => self.sign(head, query, peer, now),
            _ => page(404, "Not found", "<P><A HREF=\"./\">Guestbook</A>"),
        }
    }

    fn sign(&mut self, head: &str, query: &str, peer: IpAddr, now: Instant) -> Response {
        // A picture tag on another page must not be able to sign for a visitor.
        if header(head, "accept").is_some_and(|a| a.starts_with("image/")) {
            return refusal(400, "Sign with the form.");
        }
        let (mut name, mut message) = (String::new(), String::new());
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            match key {
                "name" => name = clean(&decode(value)),
                "message" => message = clean(&decode(value)),
                _ => {}
            }
        }
        if name.is_empty() || message.is_empty() {
            return refusal(400, "A name and a message are both needed.");
        }
        if name.chars().count() > NAME_LIMIT || message.chars().count() > MESSAGE_LIMIT {
            return refusal(
                400,
                &format!("Names stop at {NAME_LIMIT} characters and messages at {MESSAGE_LIMIT}."),
            );
        }
        let ip = header(head, "x-forwarded-for")
            .filter(|_| self.config.trust_proxy)
            .and_then(|list| list.rsplit(',').next()?.trim().parse().ok())
            .unwrap_or(peer);
        if !self.allowed(ip, now) {
            return refusal(
                429,
                "Too many signatures from your address. Try again later.",
            );
        }
        self.entries.push_back(Entry { name, message });
        while self.entries.len() > self.config.keep {
            self.entries.pop_front();
        }
        if let Err(e) = self.store() {
            eprintln!("Could not save the guestbook: {e}");
        }
        // 303 keeps a reload from signing twice.
        page(303, "Signed", "<P><A HREF=\"./\">Read the guestbook</A>")
    }
}

fn handle(mut stream: TcpStream, book: &Mutex<Book>) -> std::io::Result<()> {
    let peer = stream.peer_addr()?.ip();
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let started = Instant::now();
    let (mut head, mut chunk) = (Vec::new(), [0; 1024]);
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk)?;
        head.extend_from_slice(&chunk[..n]);
        if n == 0 || head.len() > REQUEST_LIMIT || started.elapsed() > Duration::from_secs(10) {
            return Ok(());
        }
    }
    let head = String::from_utf8_lossy(&head);
    let response = book
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .respond(&head, peer, Instant::now());
    let reason = match response.status {
        200 => "OK",
        303 => "See Other",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Too Many Requests",
    };
    let location = if response.status == 303 {
        "Location: ./\r\n"
    } else {
        ""
    };
    write!(
        stream,
        "HTTP/1.1 {} {reason}\r\nContent-Type: text/html; charset=utf-8\r\n{location}\
         Content-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; form-action 'self'\r\nConnection: close\r\n\r\n{}",
        response.status,
        response.body.len(),
        response.body
    )
}

/// Serve until the process ends.
pub fn serve(listener: TcpListener, book: Book) -> std::io::Result<()> {
    let book = Arc::new(Mutex::new(book));
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        if open.fetch_add(1, Ordering::SeqCst) >= CONNECTIONS {
            open.fetch_sub(1, Ordering::SeqCst);
            continue;
        }
        let (book, open) = (book.clone(), open.clone());
        thread::spawn(move || {
            let _ = handle(stream, &book);
            open.fetch_sub(1, Ordering::SeqCst);
        });
    }
    Ok(())
}
