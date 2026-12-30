//! One call to a remote system. A worker thread owns the socket. The desktop
//! only touches two bounded queues, so a stalled network cannot stop it.
//! Dropping the Link hangs up.
use super::telnet::{Signal, Telnet};
use rustls::{
    ClientConfig, ClientConnection, RootCertStore, StreamOwned, pki_types::CertificateDer,
    pki_types::ServerName,
};
use std::{
    collections::VecDeque,
    io::{self, Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    },
    thread,
    time::{Duration, Instant},
};

const PLAIN_PORT: u16 = 23;
const TLS_PORT: u16 = 992;
/// Socket waits. Short enough for typing, and for noticing a hang up.
const POLL: Duration = Duration::from_millis(20);
const CONNECT: Duration = Duration::from_secs(10);
const HANDSHAKE: Duration = if cfg!(test) {
    Duration::from_secs(3)
} else {
    Duration::from_secs(20)
};
/// Longest single TLS read or write.
const SLICE: Duration = Duration::from_millis(200);
const QUIET: Duration = Duration::from_secs(60);
pub const CHUNK: usize = 4096;
/// Unread screen data waiting for the desktop is at most this many chunks.
const EVENTS: usize = 16;
const SENDS: usize = 64;
/// Unsent bytes. A peer that stops reading while asking for replies is cut.
const OUT_LIMIT: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub port: u16,
    pub tls: bool,
}

/// Loopback, private, link-local and unique local addresses.
fn nearby(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(v4) => nearby(v4.into()),
            None => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        },
    }
}

impl Address {
    /// `host`, `host:port` or `[ipv6]:port`. TLS is chosen from the name as
    /// typed, never from what DNS returns, so a forged answer cannot turn
    /// encryption off. A `tls://` prefix asks for TLS on a local address.
    pub fn parse(text: &str) -> Result<Self, String> {
        const BAD: &str = "Enter a host name and port, such as localhost:2323.";
        let text = text.trim();
        let (forced, rest) = match text.strip_prefix("tls://") {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
            let (host, tail) = v6.split_once(']').ok_or(BAD)?;
            host.parse::<std::net::Ipv6Addr>().map_err(|_| BAD)?;
            match tail {
                "" => (host, None),
                _ => (host, Some(tail.strip_prefix(':').ok_or(BAD)?)),
            }
        } else if rest.parse::<std::net::Ipv6Addr>().is_ok() {
            (rest, None)
        } else {
            match rest.split_once(':') {
                Some((host, port)) => (host, Some(port)),
                None => (rest, None),
            }
        };
        let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':');
        if host.is_empty()
            || host.len() > 253
            || !host.chars().all(valid)
            || host.starts_with(['-', '.'])
        {
            return Err(BAD.into());
        }
        let host = host.to_ascii_lowercase();
        let local = match host.parse::<IpAddr>() {
            Ok(ip) => nearby(ip),
            Err(_) => !host.contains('.') || host.ends_with(".local"),
        };
        let tls = forced || !local;
        let port = match port {
            Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => {
                p.parse().ok().filter(|p| *p != 0).ok_or(BAD)?
            }
            Some(_) => return Err(BAD.into()),
            None if tls => TLS_PORT,
            None => PLAIN_PORT,
        };
        Ok(Self { host, port, tls })
    }

    fn resolve(&self) -> Result<Vec<SocketAddr>, String> {
        let found: Vec<_> = if self.host == "localhost" {
            // Never ask a resolver where this machine is.
            vec![
                (std::net::Ipv4Addr::LOCALHOST, self.port).into(),
                (std::net::Ipv6Addr::LOCALHOST, self.port).into(),
            ]
        } else {
            (self.host.as_str(), self.port)
                .to_socket_addrs()
                .map_err(|_| format!("Could not find {}.", self.host))?
                .collect()
        };
        let mut usable: Vec<_> = found
            .iter()
            .copied()
            .filter(|a| self.tls || nearby(a.ip()))
            .collect();
        usable.truncate(4);
        if usable.is_empty() {
            return Err(if found.is_empty() {
                format!("Could not find {}.", self.host)
            } else {
                format!(
                    "{} is outside your local network. Dial its full name to use an encrypted connection.",
                    self.host
                )
            });
        }
        Ok(usable)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Connected { secure: bool },
    Data(Vec<u8>),
    Signal(Signal),
    Closed(String),
}

/// Certificate roots for TLS. The default is the Mozilla set built into the
/// app. Tests and private networks can supply their own.
#[derive(Clone)]
pub struct Trust(Arc<ClientConfig>);
impl Default for Trust {
    fn default() -> Self {
        Self::new(RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.into(),
        })
    }
}
impl Trust {
    fn new(roots: RootCertStore) -> Self {
        let config = ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .expect("TLS versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
        Self(Arc::new(config))
    }
    pub fn only(der: &[u8]) -> Result<Self, String> {
        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from(der.to_vec()))
            .map_err(|e| e.to_string())?;
        Ok(Self::new(roots))
    }
}

pub struct Link {
    events: Receiver<Event>,
    keys: SyncSender<Vec<u8>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Link {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release)
    }
}
impl Link {
    pub fn dial(address: Address, trust: Trust) -> Self {
        let (tx, events) = mpsc::sync_channel(EVENTS);
        let (keys, rx) = mpsc::sync_channel(SENDS);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        thread::spawn(move || {
            let mut line = Line {
                tx,
                waiting: VecDeque::new(),
                stop: flag,
            };
            let reason = match call(&address, trust, &mut line, &rx) {
                Ok(()) => "The other system hung up.".into(),
                Err(e) => e,
            };
            line.waiting.push_back(Event::Closed(reason));
            while !line.stop.load(Ordering::Acquire) && !line.flush() {
                thread::sleep(POLL);
            }
        });
        Self { events, keys, stop }
    }
    pub fn poll(&self) -> Option<Event> {
        match self.events.try_recv() {
            Ok(e) => Some(e),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Event::Closed("The call ended.".into())),
        }
    }
    /// Queue typed bytes. False means the line is backed up and nothing was
    /// queued. This never waits.
    pub fn send(&self, bytes: &[u8]) -> bool {
        bytes.is_empty() || (bytes.len() <= CHUNK && self.keys.try_send(bytes.to_vec()).is_ok())
    }
}

/// Events on their way to the desktop.
struct Line {
    tx: SyncSender<Event>,
    waiting: VecDeque<Event>,
    stop: Arc<AtomicBool>,
}
impl Line {
    /// True when everything has been handed over.
    fn flush(&mut self) -> bool {
        while let Some(e) = self.waiting.pop_front() {
            match self.tx.try_send(e) {
                Ok(()) => {}
                Err(TrySendError::Full(e)) => {
                    self.waiting.push_front(e);
                    return false;
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.waiting.clear();
                    self.stop.store(true, Ordering::Release)
                }
            }
        }
        true
    }
}

fn idle(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted
    )
}

/// A socket with a deadline of its own. rustls keeps reading inside one call
/// while bytes arrive, so a check between calls is not enough.
struct Timed {
    socket: TcpStream,
    until: Instant,
}
impl Timed {
    fn extend(&mut self) {
        self.until = Instant::now() + SLICE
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

enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, Timed>>),
}
impl Stream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => {
                s.sock.extend();
                s.read(buf)
            }
        }
    }
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => {
                s.sock.extend();
                s.write(buf)
            }
        }
    }
}

fn connect(address: &Address, stop: &AtomicBool) -> Result<TcpStream, String> {
    let mut error = String::new();
    for target in address.resolve()? {
        if stop.load(Ordering::Acquire) {
            break;
        }
        match TcpStream::connect_timeout(&target, CONNECT) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                s.set_read_timeout(Some(POLL))
                    .and_then(|_| s.set_write_timeout(Some(POLL)))
                    .map_err(|e| e.to_string())?;
                return Ok(s);
            }
            Err(e) => {
                error = match e.kind() {
                    io::ErrorKind::ConnectionRefused => {
                        format!(
                            "{} is not answering on port {}.",
                            address.host, address.port
                        )
                    }
                    io::ErrorKind::TimedOut => format!("{} did not answer.", address.host),
                    _ => format!("Could not reach {}.", address.host),
                }
            }
        }
    }
    Err(error)
}

fn secure(
    address: &Address,
    trust: Trust,
    socket: TcpStream,
    stop: &AtomicBool,
) -> Result<Stream, String> {
    let name = ServerName::try_from(address.host.clone())
        .map_err(|_| "That name cannot be used for TLS.")?;
    let conn = ClientConnection::new(trust.0, name).map_err(|e| e.to_string())?;
    let mut tls = StreamOwned::new(
        conn,
        Timed {
            socket,
            until: Instant::now(),
        },
    );
    let started = Instant::now();
    while tls.conn.is_handshaking() {
        if stop.load(Ordering::Acquire) {
            return Err("Canceled.".into());
        }
        if started.elapsed() > HANDSHAKE {
            return Err("No encrypted connection was offered in time.".into());
        }
        tls.sock.extend();
        match tls.conn.complete_io(&mut tls.sock) {
            Ok(_) => {}
            Err(e) if idle(&e) => {}
            Err(e) => {
                let certificate = e
                    .get_ref()
                    .and_then(|e| e.downcast_ref::<rustls::Error>())
                    .is_some_and(|e| matches!(e, rustls::Error::InvalidCertificate(_)));
                return Err(if certificate {
                    format!(
                        "The certificate for {} could not be verified. No data was sent.",
                        address.host
                    )
                } else {
                    "That system does not offer an encrypted connection. Terminal only uses plain telnet on your own network.".into()
                });
            }
        }
    }
    Ok(Stream::Tls(Box::new(tls)))
}

fn call(
    address: &Address,
    trust: Trust,
    line: &mut Line,
    keys: &Receiver<Vec<u8>>,
) -> Result<(), String> {
    let stop = line.stop.clone();
    let socket = connect(address, &stop)?;
    let mut stream = if address.tls {
        secure(address, trust, socket, &stop)?
    } else {
        Stream::Plain(socket)
    };
    line.waiting.push_back(Event::Connected {
        secure: address.tls,
    });
    let mut telnet = Telnet::default();
    let mut out: Vec<u8> = Vec::new();
    let mut buf = [0; CHUNK];
    let mut last = Instant::now();
    loop {
        let ready = line.flush();
        if stop.load(Ordering::Acquire) {
            if let Stream::Tls(s) = &mut stream {
                s.conn.send_close_notify();
                s.sock.extend();
                let _ = s.conn.write_tls(&mut s.sock);
            }
            return Ok(());
        }
        while out.len() < OUT_LIMIT / 2
            && let Ok(bytes) = keys.try_recv()
        {
            telnet.encode(&bytes, &mut out)
        }
        if last.elapsed() > QUIET {
            last = Instant::now();
            telnet.keepalive(&mut out)
        }
        if out.len() > OUT_LIMIT {
            return Err("The other system stopped listening.".into());
        }
        if !out.is_empty() {
            match stream.write(&out) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    out.drain(..n);
                    last = Instant::now()
                }
                Err(e) if idle(&e) => {}
                Err(_) => return Ok(()),
            }
        }
        // Leave bytes in the kernel until the desktop catches up. TCP then
        // slows the sender down.
        if !ready {
            thread::sleep(POLL);
            continue;
        }
        match stream.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                let (mut data, mut signals) = (Vec::new(), Vec::new());
                telnet.receive(&buf[..n], &mut data, &mut signals, &mut out);
                if !data.is_empty() {
                    line.waiting.push_back(Event::Data(data))
                }
                line.waiting.extend(signals.into_iter().map(Event::Signal));
            }
            Err(e) if idle(&e) => {}
            Err(_) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn wait(link: &Link) -> Event {
        let start = Instant::now();
        loop {
            if let Some(e) = link.poll() {
                return e;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "no event");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn trickled_bytes_do_not_extend_the_handshake() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            // A handshake record that promises 16 KB and arrives by the byte.
            let _ = s.write_all(&[22, 3, 3, 0x40, 0, 2, 0, 0x3f, 0xfc]);
            while s.write_all(&[0]).is_ok() {
                thread::sleep(Duration::from_millis(2))
            }
        });
        let address = Address::parse(&format!("tls://localhost:{port}")).unwrap();
        let link = Link::dial(address, Trust::default());
        let Event::Closed(why) = wait(&link) else {
            panic!("connected")
        };
        // At this pace the whole record takes over 30 seconds. wait gives up
        // well before that.
        assert!(why.contains("in time"), "{why}");
    }

    #[test]
    fn addresses_choose_encryption_by_name() {
        let a = |s: &str| Address::parse(s).map(|a| (a.host, a.port, a.tls));
        let ok = |h: &str, p, t| Ok((h.to_string(), p, t));
        assert_eq!(a("localhost:2323"), ok("localhost", 2323, false));
        assert_eq!(a(" 192.168.1.9 "), ok("192.168.1.9", 23, false));
        assert_eq!(a("attic.local:23"), ok("attic.local", 23, false));
        assert_eq!(a("[::1]:2323"), ok("::1", 2323, false));
        assert_eq!(a("BBS.example.com"), ok("bbs.example.com", 992, true));
        assert_eq!(a("8.8.8.8:23"), ok("8.8.8.8", 23, true));
        assert_eq!(a("[2606:4700::1]:23"), ok("2606:4700::1", 23, true));
        assert_eq!(a("[::ffff:8.8.8.8]:23"), ok("::ffff:8.8.8.8", 23, true));
        assert_eq!(a("tls://localhost:992"), ok("localhost", 992, true));
        for bad in [
            "",
            ":23",
            "a b",
            "host:0",
            "host:99999",
            "host:+5",
            "user@host",
            "a:b:c",
            "-x",
            "host/..",
            "[::1",
            "[::1]5",
            "telnet://x",
        ] {
            assert!(a(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn unread_data_is_bounded_and_does_not_block_a_hang_up() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        let link = Link::dial(Address::parse(&at.to_string()).unwrap(), Trust::default());
        let (mut peer, _) = server.accept().unwrap();
        peer.set_write_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        // A firehose stops at the kernel buffers once the queue is full.
        let block = [b'x'; 65536];
        let mut sent = 0;
        while let Ok(n) = peer.write(&block) {
            sent += n;
            assert!(sent < 64 << 20, "client kept reading without a consumer");
        }
        assert_eq!(wait(&link), Event::Connected { secure: false });
        assert!(matches!(wait(&link), Event::Data(d) if d.len() <= CHUNK));
        // The worker still has a full queue. Dropping the link must not wait
        // for anybody to empty it.
        drop(link);
        peer.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        // Unread data turns the close into a reset on some systems.
        assert!(matches!(peer.read(&mut [0; 8]), Ok(0) | Err(_)));
    }

    #[test]
    fn a_peer_that_never_reads_cannot_grow_the_queue() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        let link = Link::dial(Address::parse(&at.to_string()).unwrap(), Trust::default());
        let (_peer, _) = server.accept().unwrap();
        assert_eq!(wait(&link), Event::Connected { secure: false });
        let start = Instant::now();
        let mut accepted = 0usize;
        while accepted < 256 << 20 && start.elapsed() < Duration::from_secs(5) {
            if link.send(&[b'x'; CHUNK]) {
                accepted += CHUNK
            } else {
                thread::sleep(Duration::from_millis(1))
            }
        }
        assert!(accepted < 32 << 20, "{accepted}");
        assert!(!link.send(&[0; CHUNK + 1]));
    }

    #[test]
    fn plain_systems_never_receive_a_tls_downgrade() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let address = Address::parse(&format!("tls://localhost:{port}")).unwrap();
        let link = Link::dial(address, Trust::default());
        let (mut peer, _) = server.accept().unwrap();
        peer.write_all(b"login: ").unwrap();
        assert!(matches!(wait(&link), Event::Closed(s) if s.contains("encrypted")));
    }
}
