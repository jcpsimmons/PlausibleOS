//! End to end checks. Every server listens on an ephemeral localhost port.
//! Callers use the Terminal in a headless desktop, its connection code, or a
//! raw socket when they need to misbehave.
use pdlnet::{
    Config, Limits, Server, Tls,
    limit::Rate,
    store::{BODY, BODY_LINES},
};
use plausibleos::{
    api::{HostAction, Input, Key, Kind, Mods},
    control,
    desktop::Desktop,
    organizer::terminal::net::{Address, Event, Link, Trust},
};
use std::{
    io::{ErrorKind, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::PathBuf,
    thread::sleep,
    time::{Duration, Instant},
};

/// Only a hang takes this long, even on a busy machine with a debug build.
const PATIENCE: Duration = Duration::from_secs(90);

/// Limits that stay out of the way of tests about something else.
fn relaxed() -> Limits {
    Limits {
        per_address: 32,
        connects: Rate::new(1000, 60),
        signups: Rate::new(100, 60),
        guesses: Rate::new(100, 60),
        ..Limits::default()
    }
}
fn board(limits: Limits) -> (Server, SocketAddr) {
    let server = Server::start(Config {
        listen: Some(([127, 0, 0, 1], 0).into()),
        limits,
        ..Config::default()
    })
    .unwrap();
    let at = server.address.unwrap();
    (server, at)
}

/// PlausibleOS with Terminal open, driven by the same input a person gives it.
struct Desk {
    os: Desktop,
    start: Instant,
    ms: u64,
    redrew: bool,
}
impl Desk {
    fn dial(at: SocketAddr) -> Self {
        control::use_brand();
        let mut os = Desktop::new(640, 480);
        os.launch(Kind::Terminal);
        let mut d = Self {
            os,
            start: Instant::now(),
            ms: 0,
            redrew: false,
        };
        d.alt('s');
        d.key(Key::Char('n'));
        d.alt('n');
        d.text("Test node");
        d.alt('d');
        d.text(&at.to_string());
        d.key(Key::Enter);
        d
    }
    fn alt(&mut self, c: char) {
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        self.os.event(Input::Key(Key::Char(c), alt));
    }
    fn key(&mut self, k: Key) {
        self.os.event(Input::Key(k, Mods::default()));
    }
    fn text(&mut self, s: &str) {
        self.os.event(Input::Text(s.into()));
    }
    /// Real time, so a slow machine does not reach the dial timeout early.
    fn tick(&mut self) {
        self.ms = (self.ms + 1).max(self.start.elapsed().as_millis() as u64);
        let actions = self.os.event(Input::Tick(self.ms));
        self.redrew = actions.iter().any(|a| matches!(a, HostAction::Redraw));
    }
    /// What Edit, Copy puts on the clipboard. Empty while a dialog is up.
    fn screen(&mut self) -> String {
        let cmd = Mods {
            cmd: true,
            ..Mods::default()
        };
        for a in self.os.event(Input::Key(Key::Char('c'), cmd)) {
            if let HostAction::SetClipboard(s) = a {
                return s;
            }
        }
        String::new()
    }
    fn see(&mut self, want: &str) -> String {
        let start = Instant::now();
        loop {
            let before = self.screen();
            self.tick();
            let text = self.screen();
            // New text has to reach the Mac window without waiting for a key.
            assert!(self.redrew || before == text, "no redraw for\n{text}");
            if text.contains(want) {
                return text;
            }
            assert!(
                start.elapsed() < PATIENCE,
                "waiting for {want:?} in\n{text}"
            );
            sleep(Duration::from_millis(3));
        }
    }
    fn enter(&mut self, s: &str) {
        self.text(s);
        self.key(Key::Enter);
    }
    fn sign_up(&mut self, name: &str) {
        self.see("Handle:");
        self.enter("new");
        self.see("Pick a handle:");
        self.enter(name);
        self.see(&format!("{name}\r\n Password:"));
        self.enter("hunter2hunter2");
        self.see("Again:");
        self.enter("hunter2hunter2");
        self.see("Your choice:");
    }
    /// Keep a frame when SAVE_SCREENS is set, as the VGA tests do.
    fn save(&mut self, name: &str) {
        if std::env::var_os("SAVE_SCREENS").is_none() {
            return;
        }
        let c = self.os.render();
        let frame = image_of(c.w as u32, c.h as u32, &c.pixels);
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/screens");
        std::fs::create_dir_all(&dir).unwrap();
        frame.save(dir.join(name)).unwrap();
    }
}
fn image_of(w: u32, h: u32, pixels: &[u32]) -> image::RgbImage {
    image::RgbImage::from_fn(w, h, |x, y| {
        let [_, r, g, b] = pixels[(y * w + x) as usize].to_be_bytes();
        image::Rgb([r, g, b])
    })
}

/// Terminal's connection code without the desktop.
struct Wire {
    link: Link,
    data: Vec<u8>,
    signals: Vec<String>,
    closed: Option<String>,
}
impl Wire {
    fn dial(address: &str, trust: Trust) -> Self {
        Self {
            link: Link::dial(Address::parse(address).unwrap(), trust),
            data: vec![],
            signals: vec![],
            closed: None,
        }
    }
    fn poll(&mut self) {
        while let Some(e) = self.link.poll() {
            match e {
                Event::Data(d) => self.data.extend(d),
                Event::Closed(why) => {
                    self.closed = Some(why);
                    return;
                }
                other => self.signals.push(format!("{other:?}")),
            }
        }
    }
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        loop {
            self.poll();
            if done(self) {
                return;
            }
            assert!(
                start.elapsed() < PATIENCE && self.closed.is_none(),
                "waiting for {what}: {:?} {}",
                self.closed,
                String::from_utf8_lossy(&self.data)
            );
            sleep(Duration::from_millis(3));
        }
    }
    /// Wait for text after everything already answered, then reply.
    fn answer(&mut self, want: &str, reply: &[u8]) -> Vec<u8> {
        let has = |d: &[u8]| d.windows(want.len()).any(|w| w == want.as_bytes());
        self.until(want, |w| has(&w.data));
        let seen = std::mem::take(&mut self.data);
        assert!(self.link.send(reply));
        seen
    }
    fn sign_up(&mut self, name: &str) {
        self.answer("Handle:", b"new\r");
        self.answer("Pick a handle:", format!("{name}\r").as_bytes());
        self.answer("Password:", b"hunter2hunter2\r");
        self.answer("Again:", b"hunter2hunter2\r");
    }
}

/// A socket with no manners.
fn raw(at: SocketAddr) -> TcpStream {
    let s = TcpStream::connect(at).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
    s.set_write_timeout(Some(Duration::from_millis(200)))
        .unwrap();
    s
}
fn read_until(s: &mut TcpStream, want: &str) -> Vec<u8> {
    let (start, mut all, mut buf) = (Instant::now(), vec![], [0; 4096]);
    while !all.windows(want.len()).any(|w| w == want.as_bytes()) {
        assert!(
            start.elapsed() < PATIENCE,
            "waiting for {want:?} in {}",
            String::from_utf8_lossy(&all)
        );
        match s.read(&mut buf) {
            Ok(0) => panic!("closed: {}", String::from_utf8_lossy(&all)),
            Ok(n) => all.extend(&buf[..n]),
            Err(e) => assert!(matches!(
                e.kind(),
                ErrorKind::WouldBlock | ErrorKind::TimedOut
            )),
        }
    }
    all
}
/// Read until the server hangs up.
fn hung_up(s: &mut TcpStream) -> Vec<u8> {
    let (start, mut all, mut buf) = (Instant::now(), vec![], [0; 4096]);
    loop {
        match s.read(&mut buf) {
            Ok(0) => return all,
            Ok(n) => all.extend(&buf[..n]),
            Err(e) if !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                return all;
            }
            _ => assert!(start.elapsed() < PATIENCE, "still connected"),
        }
    }
}

#[test]
fn sign_up_post_read_mail_and_net_send() {
    let (server, at) = board(relaxed());
    let mut ann = Desk::dial(at);
    let splash = ann.see("Handle:");
    assert!(splash.contains("The PlausibleOS bulletin board") && splash.contains('█'));
    assert_eq!(ann.os.active_title().unwrap(), "Terminal - Test node");
    ann.save("PdlNetLogin.png");
    ann.sign_up("Ann");
    ann.text("b");
    ann.see("Board number");
    ann.save("PdlNetBoards.png");
    ann.enter("1");
    ann.see("Nothing here yet");
    ann.enter("n");
    ann.see("Subject:");
    ann.enter("First light");
    ann.see("A period alone");
    ann.enter("Hello from a desktop that is thirty four years late.");
    ann.enter("Caf\u{e9} is open.");
    ann.enter(".");
    ann.see("#1 Ann");
    ann.save("PdlNetThread.png");

    let mut bob = Desk::dial(at);
    bob.sign_up("bob");
    bob.text("b");
    bob.see("Board number");
    bob.enter("1");
    bob.see("First light");
    bob.enter("1");
    let text = bob.see("R reply");
    assert!(text.contains("│ Café is open."), "{text}");
    bob.enter("r");
    bob.see("A period alone");
    // Longer than a line, so the editor wraps it between words.
    bob.enter(&"wrapping ".repeat(12));
    bob.enter(".");
    let text = bob.see("#2 bob");
    assert!(!text.contains("wrappi\r\n"), "{text}");
    for _ in 0..3 {
        bob.key(Key::Enter)
    }
    bob.see("Net send");
    bob.text("m");
    bob.see("Your mailbox is empty");
    bob.enter("n");
    bob.see("To:");
    bob.enter("ANN");
    bob.see("Subject:");
    bob.enter("Private");
    bob.see("A period alone");
    bob.enter("Just for you.");
    bob.enter(".");
    bob.see("Sent to Ann.");

    ann.key(Key::Enter);
    ann.see("Number to read");
    ann.key(Key::Enter);
    ann.see("Board number");
    ann.key(Key::Enter);
    ann.see("1 new");
    ann.save("PdlNetMenu.png");
    ann.text("m");
    ann.see("Private");
    ann.enter("1");
    ann.see("Just for you.");
    ann.enter("d");
    ann.see("Your mailbox is empty");
    ann.key(Key::Enter);
    ann.see("Who is online");
    ann.text("w");
    let text = ann.see("Press Enter");
    assert!(
        text.contains("bob") && !text.contains("127.0.0.1"),
        "{text}"
    );

    // A net send arrives as a message box that owns the keyboard.
    bob.key(Key::Enter);
    bob.see("Number to read");
    bob.key(Key::Enter);
    bob.see("Goodbye");
    bob.text("n");
    bob.see("To:");
    bob.enter("ann");
    bob.see("Message:");
    bob.enter("Dinner is ready.");
    bob.see("Sent.");
    let start = Instant::now();
    while !ann.screen().is_empty() {
        ann.tick();
        assert!(start.elapsed() < PATIENCE, "no message box");
        sleep(Duration::from_millis(3));
    }
    ann.save("PdlNetSend.png");
    ann.key(Key::Enter);
    assert!(ann.see("Press Enter").contains("Who is online"));

    ann.key(Key::Enter);
    ann.see("Your choice:");
    ann.text("g");
    let text = ann.see("NO CARRIER");
    assert!(text.contains("See you."));
    assert_eq!(ann.os.active_title().unwrap(), "Terminal - (Untitled)");
    drop(bob);
    let start = Instant::now();
    while server.callers() > 0 {
        assert!(start.elapsed() < PATIENCE);
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn phone_dialog_looks_right_and_checks_its_input() {
    control::use_brand();
    let mut os = Desktop::new(640, 480);
    os.launch(Kind::Terminal);
    let mut d = Desk {
        os,
        start: Instant::now(),
        ms: 0,
        redrew: false,
    };
    d.alt('s');
    d.key(Key::Char('n'));
    d.save("PdlNetPhone.png");
    // A mistake keeps the dialog open, so nothing reaches the screen.
    d.alt('d');
    d.text("not a host");
    d.key(Key::Enter);
    assert!(d.screen().is_empty());
    d.key(Key::Escape);
    d.text("offline");
    assert!(d.screen().contains("offline"));
}

/// The board's own layout uses these four sequences and nothing else.
fn assert_harmless(data: &[u8]) {
    let mut i = 0;
    while i < data.len() {
        match data[i] {
            27 => {
                assert_eq!(data.get(i + 1), Some(&b'['), "{:?}", &data[i..]);
                let mut j = i + 2;
                while data
                    .get(j)
                    .is_some_and(|b| b.is_ascii_digit() || *b == b';')
                {
                    j += 1
                }
                let last = data.get(j).copied().unwrap_or(b'm');
                assert!(b"mJHK".contains(&last), "{:?}", last as char);
                i = j;
            }
            b if b < 32 => assert!(matches!(b, 8 | 10 | 13), "control {b}"),
            127 => panic!("delete"),
            _ => {}
        }
        i += 1;
    }
}

#[test]
fn one_caller_cannot_put_escapes_on_anothers_screen() {
    let (_server, at) = board(relaxed());
    let mut victim = Wire::dial(&at.to_string(), Trust::default());
    victim.sign_up("victim");
    // The account exists once the menu is up. Leave the menu unread.
    victim.until("the menu", |w| {
        String::from_utf8_lossy(&w.data).contains("Your choice:")
    });

    let evil: &[u8] = b"A\x1b]52;c;ZXZpbA==\x07\x1b[2J\x9b2J\xc2\x9b31m\x90q\x9c\x1b_x\x1b\\Z";
    let line = |tail: &[u8]| [evil, tail].concat();
    let mut eve = raw(at);
    // Claim a code page 437 terminal, so high bytes are taken literally.
    eve.write_all(b"\xff\xfb\x18\xff\xfa\x18\x00ANSI\xff\xf0")
        .unwrap();
    read_until(&mut eve, "Handle:");
    for (reply, want) in [
        (&b"new\r"[..], "Pick a handle:"),
        // Escapes are swallowed as keys, and the rest is not a legal handle.
        (b"\x1b]0;x\x07\r", "Use letters"),
        (b"eve\r", "Password:"),
        (b"hunter2hunter2\r", "Again:"),
        (b"hunter2hunter2\r", "Your choice:"),
        (b"o", "Your line"),
        (&line(b"wall\r"), "Your choice:"),
        (b"b", "Board number"),
        (b"1\r", "Number to read"),
        (b"n\r", "Subject:"),
        (&line(b"subject\r"), "A period alone"),
        (&line(b"body\r.\r"), "Enter back:"),
        (b"\r", "Number to read"),
        (b"\r", "Board number"),
        (b"\r", "Your choice:"),
        (b"m", "Enter back:"),
        (b"n\r", "To:"),
        (b"victim\r", "Subject:"),
        (&line(b"mail\r"), "A period alone"),
        (&line(b"letter\r.\r"), "Sent to"),
        (b"\r", "Enter back:"),
        (b"\r", "Your choice:"),
        (b"n", "To:"),
        (b"victim\r", "Message:"),
        (&line(b"page\r"), "Sent."),
    ] {
        eve.write_all(reply).unwrap();
        read_until(&mut eve, want);
    }

    let mut seen = victim.answer("Your choice:", b"o");
    seen.extend(victim.answer("wall", b"\r"));
    for (want, reply) in [
        ("Your choice:", &b"b"[..]),
        ("Board number", b"1\r"),
        ("subject", b"1\r"),
        ("body", b"\r"),
        ("Number to read", b"\r"),
        ("Board number", b"\r"),
        ("Your choice:", b"m"),
        ("mail", b"1\r"),
        ("letter", b"\r"),
    ] {
        seen.extend(victim.answer(want, reply));
    }
    assert_harmless(&seen);
    assert!(!seen.windows(2).any(|w| w == b"\x1b]"));
    victim.until("the page", |w| w.signals.iter().any(|s| s.contains("page")));
    let page = victim.signals.iter().find(|s| s.contains("page")).unwrap();
    assert!(
        page.contains("from: \"eve\"") && !page.contains("\\u{1b}") && !page.contains("\\u{7}"),
        "{page}"
    );

    // The same post on a UTF-8 terminal holds no C1 controls either.
    let mut modern = raw(at);
    modern
        .write_all(b"\xff\xfb\x18\xff\xfa\x18\x00XTERM-256COLOR\xff\xf0")
        .unwrap();
    read_until(&mut modern, "Handle:");
    modern.write_all(b"victim\rhunter2hunter2\rb").unwrap();
    read_until(&mut modern, "Board number");
    modern.write_all(b"1\r").unwrap();
    read_until(&mut modern, "Number to read");
    modern.write_all(b"1\r").unwrap();
    let page = read_until(&mut modern, "Enter back:");
    let page = String::from_utf8(page).unwrap();
    assert!(page.contains("body"));
    assert!(!page.chars().any(|c| ('\u{80}'..='\u{9f}').contains(&c)));
    assert_harmless(page.as_bytes());
}

#[test]
fn a_flood_ends_that_call_and_no_other() {
    let (server, at) = board(Limits {
        per_address: 6,
        ..relaxed()
    });
    let mut calm = Desk::dial(at);
    calm.sign_up("calm");
    let mut loud = raw(at);
    read_until(&mut loud, "Handle:");
    let block = [b'x'; 8192];
    let start = Instant::now();
    let mut sent = 0;
    while let Ok(n) = loud.write(&block) {
        sent += n;
        assert!(sent < 64 << 20 && start.elapsed() < PATIENCE, "never cut");
    }
    hung_up(&mut loud);

    // Too many lines from one address are refused, and room comes back.
    let start = Instant::now();
    while server.callers() > 1 {
        assert!(start.elapsed() < PATIENCE);
        sleep(Duration::from_millis(5))
    }
    let mut lines: Vec<_> = (0..5).map(|_| raw(at)).collect();
    for l in &mut lines {
        read_until(l, "Handle:");
    }
    hung_up(&mut raw(at));
    assert_eq!(server.callers(), 6);
    calm.text("w");
    calm.see("Who is online");
    calm.see("Press Enter");
}

#[test]
fn accounts_have_posting_password_and_signup_limits() {
    let (_server, at) = board(Limits {
        posts: Rate::new(1, 600),
        signups: Rate::new(1, 600),
        account_guesses: Rate::new(3, 600),
        ..relaxed()
    });
    let mut a = Wire::dial(&at.to_string(), Trust::default());
    a.sign_up("poster");
    a.answer("Your choice:", b"b");
    a.answer("Board number", b"1\r");
    a.answer("Number to read", b"n\rOne\r");
    a.answer("A period alone", b"text\r.\r");
    a.answer("Enter back:", b"r\r");
    a.answer("A period alone", b"again\r.\r");
    a.answer("posting too fast", b"\r");

    let mut b = Wire::dial(&at.to_string(), Trust::default());
    b.sign_up("second");
    b.answer("Too many new accounts", b"\r");

    // Three guesses, then even the right password has to wait.
    for i in 0..4 {
        let mut c = Wire::dial(&at.to_string(), Trust::default());
        c.answer("Handle:", b"poster\r");
        let guess: &[u8] = if i < 3 {
            b"wrong\r"
        } else {
            b"hunter2hunter2\r"
        };
        c.answer("Password:", guess);
        let want = if i < 3 {
            "do not match"
        } else {
            "Too many attempts"
        };
        c.answer(want, b"");
    }
}

#[test]
fn reading_and_handle_guessing_have_limits() {
    let (server, at) = board(Limits {
        views: Rate::new(6, 600),
        probes: Rate::new(5, 600), // One goes to the sign up below.
        ..relaxed()
    });
    let mut a = Wire::dial(&at.to_string(), Trust::default());
    a.sign_up("reader");
    a.until("the menu", |w| {
        String::from_utf8_lossy(&w.data).contains("Your choice:")
    });
    let user = server.store().user("reader").unwrap().unwrap();
    let thread = server.store().start_thread(1, &user, "Long", "1").unwrap();
    for i in 2..=11 {
        server
            .store()
            .reply(thread, &user, &format!("post {i}"))
            .unwrap();
    }
    a.answer("Your choice:", b"b");
    a.answer("Board number", b"1\r");
    a.answer("Number to read", b"1\r");
    // Ten posts, then one more on the second page.
    a.answer("-- more --", b" ");
    a.answer("M more,", b"m\r");
    let page = a.answer("P earlier,", b"\r");
    assert!(String::from_utf8_lossy(&page).contains("post 11"));
    a.answer("Number to read", b"1\r");
    a.answer("-- more --", b"q");
    a.answer("M more,", b"m\r");
    a.answer("reading too fast", b"");

    let mut b = Wire::dial(&at.to_string(), Trust::default());
    b.answer("Handle:", b"new\r");
    b.answer("Pick a handle:", b"READER\r");
    for reply in [&b"READER\r"[..], b"READER\r", b"READER\r", b"free\r"] {
        let seen = b.answer("Pick a handle:", reply);
        assert!(String::from_utf8_lossy(&seen).contains("That handle is taken."));
    }
    b.answer("Too many tries.", b"");
}

/// One byte at a time keeps rustls inside a single read.
#[test]
fn trickled_tls_bytes_do_not_hold_a_line() {
    let dir = scratch("trickle");
    let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    std::fs::write(&cert, made.cert.pem()).unwrap();
    std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
    let server = Server::start(Config {
        tls: Some(Tls {
            listen: ([127, 0, 0, 1], 0).into(),
            cert,
            key,
        }),
        limits: Limits {
            handshake: Duration::from_secs(1),
            ..relaxed()
        },
        ..Config::default()
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    let mut s = raw(server.tls_address.unwrap());
    // A hello that promises 16 KB.
    s.write_all(&[22, 3, 1, 0x40, 0, 1, 0, 0x3f, 0xfc]).unwrap();
    let start = Instant::now();
    while server.callers() == 0 {
        assert!(start.elapsed() < PATIENCE);
        sleep(Duration::from_millis(2));
    }
    while server.callers() > 0 {
        // The whole hello would take over five minutes.
        assert!(start.elapsed() < PATIENCE, "still held");
        let _ = s.write(&[0]);
        sleep(Duration::from_millis(20));
    }
    assert!(start.elapsed() >= Duration::from_millis(800));
}

#[test]
fn oversized_input_is_cut_to_size() {
    let (server, at) = board(Limits {
        flood: Rate::new(1 << 30, 10),
        ..relaxed()
    });
    let mut s = raw(at);
    read_until(&mut s, "Handle:");
    // One endless line, one endless subnegotiation, then a normal login.
    s.set_write_timeout(None).unwrap();
    s.write_all(&vec![b'n'; 1 << 20]).unwrap();
    s.write_all(b"\xff\xfa\x18").unwrap();
    s.write_all(&vec![b'z'; 1 << 20]).unwrap();
    s.write_all(b"\xff\xf0\r").unwrap();
    s.write_all(b"\r").unwrap();
    read_until(&mut s, "do not match");
    s.write_all(b"new\rbig\rhunter2hunter2\rhunter2hunter2\r")
        .unwrap();
    read_until(&mut s, "Your choice:");
    s.write_all(b"b1\rn\r").unwrap();
    read_until(&mut s, "Subject:");
    s.write_all(&vec![b's'; 5000]).unwrap();
    s.write_all(b"\r").unwrap();
    read_until(&mut s, "A period alone");
    s.write_all(&b"word ".repeat(40_000)).unwrap();
    read_until(&mut s, "the longest message");
    s.write_all(b"\r").unwrap();
    let start = Instant::now();
    let posts = loop {
        let posts = server.store().posts(1, 0, 10).unwrap();
        if !posts.is_empty() {
            break posts;
        }
        assert!(start.elapsed() < PATIENCE);
        sleep(Duration::from_millis(5));
    };
    assert_eq!(posts.len(), 1);
    assert!(posts[0].body.chars().count() <= BODY);
    assert!(posts[0].body.lines().count() <= BODY_LINES);
    assert_eq!(server.store().thread(1).unwrap().unwrap().subject.len(), 56);
}

#[test]
fn a_stalled_network_never_holds_the_desktop() {
    // Accepts the call and then says nothing at all.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut d = Desk::dial(silent.local_addr().unwrap());
    let (mut peer, _) = silent.accept().unwrap();
    d.see("CONNECT, not encrypted");
    // Nothing arrives until this loop is over, so a desktop that waited for
    // the other side would never leave it. How much one tick may take from a
    // flood is counted in Terminal's own tests.
    let start = Instant::now();
    for _ in 0..200 {
        d.text("typing into the void");
        d.key(Key::Enter);
        d.tick();
    }
    // Then sends far more than anybody can read.
    peer.set_write_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    let block = b"\x1b[31mnoise\x1b[2J\x1b[6n\x1b[5L".repeat(2000);
    for _ in 0..100 {
        let _ = peer.write(&block);
        d.tick();
    }
    d.alt('p');
    d.key(Key::Char('h'));
    assert!(start.elapsed() < PATIENCE);
    d.see("NO CARRIER");

    // A port that never answers the telephone at all gives up by itself.
    let mut d = Desk::dial(([127, 0, 0, 1], 1).into());
    d.see("not answering on port 1");
}

#[test]
fn a_silent_caller_is_timed_out() {
    // Each limit on its own, with the other out of reach.
    let short = Duration::from_secs(2);
    for limits in [
        Limits {
            login: short,
            ..relaxed()
        },
        Limits {
            idle: short,
            ..relaxed()
        },
    ] {
        let (server, at) = board(limits);
        let said = hung_up(&mut raw(at));
        assert!(String::from_utf8_lossy(&said).contains("Timed out"));
        let start = Instant::now();
        while server.callers() > 0 {
            assert!(start.elapsed() < PATIENCE);
            sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn sysop_tools_and_live_bans() {
    let (server, at) = board(relaxed());
    let mut pest = Wire::dial(&at.to_string(), Trust::default());
    pest.sign_up("pest");
    pest.answer("Your choice:", b"b");
    pest.answer("Board number", b"1\r");
    pest.answer("Number to read", b"n\rSpam\r");
    pest.answer("A period alone", b"buy\r.\r");
    pest.answer("Enter back:", b"\r");

    let mut boss = Wire::dial(&at.to_string(), Trust::default());
    boss.sign_up("boss");
    // The menu key does nothing before the promotion.
    boss.answer("Your choice:", b"s");
    boss.answer("Your choice:", b"");
    let id = server.store().user("boss").unwrap().unwrap().id;
    server.store().set_sysop(id, true).unwrap();
    assert!(boss.link.send(b"b"));
    boss.answer("Board number", b"1\r");
    boss.answer("Spam", b"1\r");
    boss.answer("L lock", b"l\r");
    boss.answer("L unlock", b"k\r");
    boss.answer("whole thread", b"y");
    boss.answer("Nothing here yet", b"\r");
    boss.answer("Board number", b"\r");
    boss.answer("Your choice:", b"s");
    boss.answer("Your choice, or Enter:", b"b");
    boss.answer("Handle:", b"pest\r");
    boss.answer("Ban pest?", b"y");
    boss.answer("Done.", b"\r");
    pest.until("the ban", |w| {
        String::from_utf8_lossy(&w.data).contains("This account is banned.")
    });
    let mut again = Wire::dial(&at.to_string(), Trust::default());
    again.answer("Handle:", b"pest\r");
    again.answer("Password:", b"hunter2hunter2\r");
    again.answer("This account is banned.", b"");
    let log = server.store().log(10).unwrap();
    assert_eq!(log[0].text, "banned pest");
    assert!(log.iter().any(|e| e.text == "deleted the thread Spam"));
}

#[test]
fn a_plain_line_client_gets_plain_text() {
    let (_server, at) = board(relaxed());
    let mut nc = raw(at);
    let splash = read_until(&mut nc, "Handle:");
    // The opening bytes are telnet options. The rest is printable ASCII.
    let text = &splash[splash.iter().position(|b| *b == b'\r').unwrap_or(0)..];
    assert!(text.is_ascii() && !text.contains(&27));
    nc.write_all(b"new\nlinus\nhunter2hunter2\nhunter2hunter2\n")
        .unwrap();
    let menu = read_until(&mut nc, "Your choice:");
    assert!(menu.is_ascii() && !menu.contains(&27));
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pdlnet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn accounts_survive_a_restart_and_passwords_are_not_stored() {
    let dir = scratch("data");
    let file = dir.join("board.db");
    let config = || Config {
        data: Some(file.clone()),
        listen: Some(([127, 0, 0, 1], 0).into()),
        limits: relaxed(),
        ..Config::default()
    };
    let server = Server::start(config()).unwrap();
    let mut a = Wire::dial(&server.address.unwrap().to_string(), Trust::default());
    a.sign_up("keeper");
    a.answer("Your choice:", b"");
    drop(server);
    a.until("the shutdown", |w| {
        String::from_utf8_lossy(&w.data).contains("going down")
    });
    for entry in std::fs::read_dir(&dir).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        assert!(!bytes.windows(7).any(|w| w == b"hunter2"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0);
    }
    #[cfg(unix)]
    {
        // As if somebody restored a readable copy.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, PermissionsExt::from_mode(0o644)).unwrap();
    }
    let server = Server::start(config()).unwrap();
    #[cfg(unix)]
    for entry in std::fs::read_dir(&dir).unwrap() {
        use std::os::unix::fs::PermissionsExt;
        let entry = entry.unwrap();
        let mode = entry.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{:?}", entry.path());
    }
    let mut a = Wire::dial(&server.address.unwrap().to_string(), Trust::default());
    a.answer("Handle:", b"KEEPER\r");
    a.answer("Password:", b"hunter2hunter2\r");
    a.answer("Your choice:", b"g");
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn tls_calls_check_the_certificate() {
    let dir = scratch("tls");
    let made = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
    let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
    std::fs::write(&cert, made.cert.pem()).unwrap();
    std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
    let server = Server::start(Config {
        tls: Some(Tls {
            listen: ([127, 0, 0, 1], 0).into(),
            cert,
            key,
        }),
        limits: relaxed(),
        ..Config::default()
    })
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    assert!(server.address.is_none());
    let port = server.tls_address.unwrap().port();
    let address = format!("tls://localhost:{port}");
    let mut good = Wire::dial(&address, Trust::only(made.cert.der()).unwrap());
    good.sign_up("secret");
    good.answer("Your choice:", b"g");
    good.until("goodbye", |w| {
        String::from_utf8_lossy(&w.data).contains("See you.")
    });
    assert!(good.signals.iter().any(|s| s.contains("secure: true")));

    // The built in roots do not know this certificate.
    let mut wary = Wire::dial(&address, Trust::default());
    let start = Instant::now();
    while wary.closed.is_none() {
        wary.poll();
        assert!(start.elapsed() < PATIENCE);
        sleep(Duration::from_millis(3));
    }
    assert!(wary.closed.unwrap().contains("could not be verified"));
    assert!(wary.data.is_empty());
}

#[test]
fn door_game_plays_to_end_and_keeps_scores_across_restarts() {
    let dir = scratch("door");
    let data = dir.join("board.db");
    let config = || Config {
        data: Some(data.clone()),
        listen: Some(([127, 0, 0, 1], 0).into()),
        limits: relaxed(),
        ..Config::default()
    };
    let server = Server::start(config()).unwrap();
    let mut a = Wire::dial(&server.address.unwrap().to_string(), Trust::default());
    a.sign_up("runner");
    a.answer("Your choice:", b"d");
    a.answer("Your choice:", b"p");
    a.answer("Move:", b"r");
    a.answer("Move:", b"e");
    a.answer("Press Enter for high scores.", b"\r");
    a.until("scores shown", |w| {
        String::from_utf8_lossy(&w.data).contains("runner")
            && String::from_utf8_lossy(&w.data).contains("high scores")
    });
    a.answer("Press Enter to go on.", b"\r");
    a.answer("Your choice:", b"q");
    a.answer("Your choice:", b"g");
    drop(server);

    // Restart the board against the same database and confirm the score survived.
    let server = Server::start(config()).unwrap();
    let mut b = Wire::dial(&server.address.unwrap().to_string(), Trust::default());
    b.answer("Handle:", b"runner\r");
    b.answer("Password:", b"hunter2hunter2\r");
    b.answer("Your choice:", b"d");
    b.answer("Your choice:", b"h");
    b.until("persisted score", |w| {
        String::from_utf8_lossy(&w.data).contains("runner")
    });
    b.answer("Press Enter to go on.", b"\r");
    b.answer("Your choice:", b"q");
    b.answer("Your choice:", b"g");
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}
