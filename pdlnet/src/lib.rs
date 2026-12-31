//! PDL Net, the bulletin board for PlausibleOS. One thread serves one caller,
//! so a slow or hostile line can only hold up itself.
pub mod conn;
mod door;
pub mod limit;
mod session;
pub mod store;
pub mod text;

use conn::{Conn, End, Notice, POLL, Stream, Timed};
use limit::{Limiter, Lines, Origin, OriginLimiter, Rate};
use rustls::{ServerConfig, ServerConnection, StreamOwned, pki_types::pem::PemObject};
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use store::Store;

#[derive(Clone, Debug)]
pub struct Limits {
    pub connections: usize,
    pub per_address: usize,
    /// New connections from one address.
    pub connects: Rate,
    /// Wrong passwords from one address, and against one account.
    pub guesses: Rate,
    pub account_guesses: Rate,
    pub signups: Rate,
    /// Handles tried while signing up, since each one shows if it is taken.
    pub probes: Rate,
    /// Per account.
    pub views: Rate,
    pub posts: Rate,
    pub mail: Rate,
    pub pages: Rate,
    pub wall: Rate,
    pub doors: Rate,
    /// Bytes from one connection.
    pub flood: Rate,
    pub handshake: Duration,
    pub login: Duration,
    pub idle: Duration,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 64,
            per_address: 4,
            connects: Rate::new(20, 60),
            guesses: Rate::new(10, 600),
            account_guesses: Rate::new(20, 900),
            signups: Rate::new(3, 3600),
            probes: Rate::new(20, 600),
            views: Rate::new(120, 60),
            posts: Rate::new(10, 600),
            mail: Rate::new(10, 600),
            pages: Rate::new(6, 60),
            wall: Rate::new(3, 600),
            doors: Rate::new(20, 600),
            flood: Rate::new(32 * 1024, 10),
            handshake: Duration::from_secs(10),
            login: Duration::from_secs(180),
            idle: Duration::from_secs(900),
        }
    }
}

pub struct Tls {
    pub listen: SocketAddr,
    pub cert: PathBuf,
    pub key: PathBuf,
}
#[derive(Default)]
pub struct Config {
    /// The database file. None keeps everything in memory.
    pub data: Option<PathBuf>,
    pub listen: Option<SocketAddr>,
    pub tls: Option<Tls>,
    pub limits: Limits,
}

struct Online {
    handle: String,
    since: i64,
    address: String,
    notices: SyncSender<Notice>,
    session: u64,
}

/// Two password hashes at a time, so logins cannot use up memory or CPU.
#[derive(Default)]
struct Gate {
    busy: Mutex<usize>,
    free: Condvar,
}
impl Gate {
    fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        let mut busy = self.busy.lock().unwrap();
        while *busy >= 2 {
            busy = self.free.wait(busy).unwrap()
        }
        *busy += 1;
        drop(busy);
        let result = f();
        *self.busy.lock().unwrap() -= 1;
        self.free.notify_one();
        result
    }
}

struct Limiters {
    connects: OriginLimiter,
    guesses: OriginLimiter,
    account_guesses: Limiter,
    signups: OriginLimiter,
    probes: OriginLimiter,
    views: Limiter,
    posts: Limiter,
    mail: Limiter,
    pages: Limiter,
    wall: Limiter,
    doors: Limiter,
}

struct Shared {
    store: Store,
    limits: Limits,
    rate: Limiters,
    gate: Gate,
    online: Mutex<HashMap<i64, Online>>,
    lines: Mutex<Lines>,
    sessions: AtomicU64,
    stop: Arc<AtomicBool>,
}
impl Shared {
    fn online(&self) -> MutexGuard<'_, HashMap<i64, Online>> {
        self.online.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn lines(&self) -> MutexGuard<'_, Lines> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn dismiss(&self, user: i64, why: &'static str) -> bool {
        // A full queue means the session is stuck. Its own timeouts end it.
        self.online()
            .get(&user)
            .is_some_and(|o| o.notices.try_send(Notice::Dismiss(why)).is_ok())
    }
}

/// A running board. Dropping it disconnects everybody and stops listening.
pub struct Server {
    pub address: Option<SocketAddr>,
    pub tls_address: Option<SocketAddr>,
    shared: Arc<Shared>,
    listeners: Vec<JoinHandle<()>>,
}
impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        for l in self.listeners.drain(..) {
            let _ = l.join();
        }
        let start = Instant::now();
        while self.shared.lines().total() > 0 && start.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(10))
        }
    }
}

fn other(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

fn tls_config(tls: &Tls) -> io::Result<Arc<ServerConfig>> {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer};
    let chain = CertificateDer::pem_file_iter(&tls.cert)
        .and_then(|i| i.collect::<Result<Vec<_>, _>>())
        .map_err(|e| other(format!("{}: {e}", tls.cert.display())))?;
    let key = PrivateKeyDer::from_pem_file(&tls.key)
        .map_err(|e| other(format!("{}: {e}", tls.key.display())))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(other)?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(other)?;
    Ok(Arc::new(config))
}

/// Check a new password against the board's rules and hash it.
pub fn password_hash(handle: &str, password: &str) -> Result<String, String> {
    session::check_password(handle, password)?;
    session::hash(password)
}

/// Create the file readable by its owner only, before SQLite opens it.
pub fn open_store(path: &Path) -> io::Result<Store> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    drop(options.open(path)?);
    // A restored copy keeps the mode it came with. Tighten it, and any journal
    // files beside it, before SQLite puts anything there.
    #[cfg(unix)]
    for end in ["", "-wal", "-shm"] {
        use std::os::unix::fs::PermissionsExt;
        let mut file = path.as_os_str().to_owned();
        file.push(end);
        match std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            other => other?,
        }
    }
    Store::open(path).map_err(other)
}

impl Server {
    pub fn start(config: Config) -> io::Result<Self> {
        let store = match &config.data {
            Some(path) => open_store(path)?,
            None => Store::memory().map_err(other)?,
        };
        let l = config.limits;
        let shared = Arc::new(Shared {
            store,
            rate: Limiters {
                connects: OriginLimiter::new(l.connects),
                guesses: OriginLimiter::new(l.guesses),
                account_guesses: Limiter::new(l.account_guesses),
                signups: OriginLimiter::new(l.signups),
                probes: OriginLimiter::new(l.probes),
                views: Limiter::new(l.views),
                posts: Limiter::new(l.posts),
                mail: Limiter::new(l.mail),
                pages: Limiter::new(l.pages),
                wall: Limiter::new(l.wall),
                doors: Limiter::new(l.doors),
            },
            limits: l,
            gate: Gate::default(),
            online: Mutex::default(),
            lines: Mutex::default(),
            sessions: AtomicU64::new(1),
            stop: Arc::new(AtomicBool::new(false)),
        });
        let mut server = Self {
            address: None,
            tls_address: None,
            shared,
            listeners: vec![],
        };
        if let Some(at) = config.listen {
            server.address = Some(server.listen(at, None)?);
        }
        if let Some(tls) = &config.tls {
            let secure = tls_config(tls)?;
            server.tls_address = Some(server.listen(tls.listen, Some(secure))?);
        }
        Ok(server)
    }

    pub fn store(&self) -> &Store {
        &self.shared.store
    }
    /// Callers connected now, logged in or not.
    pub fn callers(&self) -> usize {
        self.shared.lines().total()
    }

    fn listen(&mut self, at: SocketAddr, tls: Option<Arc<ServerConfig>>) -> io::Result<SocketAddr> {
        let listener = TcpListener::bind(at)?;
        listener.set_nonblocking(true)?;
        let at = listener.local_addr()?;
        let shared = self.shared.clone();
        self.listeners.push(thread::spawn(move || {
            while !shared.stop.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((socket, peer)) => admit(&shared, socket, peer.ip(), tls.clone()),
                    // Also covers running out of descriptors for a moment.
                    Err(_) => thread::sleep(Duration::from_millis(20)),
                }
            }
        }));
        Ok(at)
    }
}

/// Holds a caller's place in the connection counts.
struct Place {
    shared: Arc<Shared>,
    from: Origin,
}
impl Drop for Place {
    fn drop(&mut self) {
        self.shared.lines().leave(&self.from)
    }
}

fn admit(shared: &Arc<Shared>, socket: TcpStream, ip: IpAddr, tls: Option<Arc<ServerConfig>>) {
    let from = Origin::new(ip);
    // Refusals close the socket without a word. That costs the least.
    if !shared.rate.connects.take(&from) || shared.store.blocked(&from.address).unwrap_or(true) {
        return;
    }
    let limits = &shared.limits;
    if !shared
        .lines()
        .enter(&from, limits.connections, limits.per_address)
    {
        return;
    }
    let place = Place {
        shared: shared.clone(),
        from,
    };
    let ready = socket
        .set_nonblocking(false)
        .and_then(|_| socket.set_read_timeout(Some(POLL)))
        .and_then(|_| socket.set_write_timeout(Some(POLL)))
        .and_then(|_| socket.set_nodelay(true));
    if ready.is_err() {
        return;
    }
    let secure = tls.is_some();
    let _ = thread::Builder::new()
        .name("caller".into())
        .spawn(move || serve(place, socket, ip, secure, tls));
}

fn serve(
    place: Place,
    socket: TcpStream,
    ip: IpAddr,
    secure: bool,
    tls: Option<Arc<ServerConfig>>,
) {
    let shared = &place.shared;
    let stream = match tls {
        None => Stream::Plain(socket),
        Some(config) => {
            let Ok(conn) = ServerConnection::new(config) else {
                return;
            };
            let mut s = StreamOwned::new(conn, Timed::new(socket));
            let end = Instant::now() + shared.limits.handshake;
            while s.conn.is_handshaking() {
                if Instant::now() >= end || shared.stop.load(Ordering::Acquire) {
                    return;
                }
                s.sock.extend(Some(end));
                match s.conn.complete_io(&mut s.sock) {
                    Ok(_) => {}
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock
                                | io::ErrorKind::TimedOut
                                | io::ErrorKind::Interrupted
                        ) => {}
                    Err(_) => return,
                }
            }
            Stream::Tls(Box::new(s))
        }
    };
    let (tx, rx) = mpsc::sync_channel(16);
    let limits = &shared.limits;
    let mut conn = Conn::new(stream, rx, shared.stop.clone(), limits.flood, limits.idle);
    let id = shared.sessions.fetch_add(1, Ordering::Relaxed);
    let private = secure || ip.to_canonical().is_loopback();
    let end = session::run(shared, &mut conn, &place.from, private, id, tx);
    shared.online().retain(|_, o| o.session != id);
    let words = match end {
        End::Closed => return,
        End::Goodbye => "\x1b[0m\r\nSee you.\r\n",
        End::Idle => "\x1b[0m\r\n\r\nTimed out. Call back any time.\r\n",
        End::Flood => "\x1b[0m\r\n\r\nToo much at once.\r\n",
        End::Shutdown => "\x1b[0m\r\n\r\nPDL Net is going down. Try again soon.\r\n",
        End::Dismissed(why) => {
            conn.close(&format!("\x1b[0m\r\n\r\n{why}\r\n"));
            return;
        }
    };
    conn.close(words);
}
