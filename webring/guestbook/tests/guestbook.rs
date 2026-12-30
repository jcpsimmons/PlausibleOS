use guestbook::{Book, Config, MESSAGE_LIMIT, NAME_LIMIT, escape, serve};
use std::{
    io::{Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    time::{Duration, Instant},
};

fn book(config: Config) -> Book {
    Book::new(config).unwrap()
}
fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}
fn get(b: &mut Book, target: &str, from: &str, now: Instant) -> (u16, String) {
    let head = format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n");
    let r = b.respond(&head, ip(from), now);
    (r.status, r.body)
}

#[test]
fn everything_a_visitor_types_is_escaped() {
    assert_eq!(
        escape(r#"<a href='x'>&""#),
        "&lt;a href=&#39;x&#39;&gt;&amp;&quot;"
    );
    let mut b = book(Config::default());
    let now = Instant::now();
    let target = "/sign?name=%3Cimg+src%3Dx%3E&message=%22%3E%3Cscript%3E%0D%0Ax%27";
    assert_eq!(get(&mut b, target, "10.0.0.1", now).0, 303);
    let body = get(&mut b, "/", "10.0.0.1", now).1;
    assert!(body.contains("<B>&lt;img src=x&gt;</B><BR>&quot;&gt;&lt;script&gt;  x&#39;\n"));
    assert!(!body.contains("<img") && !body.contains("<script"));
}

#[test]
fn length_limits_and_empty_fields() {
    let mut b = book(Config {
        rate: 100,
        ..Config::default()
    });
    let now = Instant::now();
    let sign = |b: &mut Book, name: usize, message: usize| {
        let target = format!(
            "/sign?name={}&message={}",
            "n".repeat(name),
            "%C3%A9".repeat(message)
        );
        get(b, &target, "10.0.0.1", now).0
    };
    assert_eq!(sign(&mut b, NAME_LIMIT, MESSAGE_LIMIT), 303);
    assert_eq!(sign(&mut b, NAME_LIMIT + 1, 1), 400);
    assert_eq!(sign(&mut b, 1, MESSAGE_LIMIT + 1), 400);
    assert_eq!(sign(&mut b, 0, 1), 400);
    assert_eq!(sign(&mut b, 1, 0), 400);
    // Broken escapes are text, not a crash.
    assert_eq!(
        get(&mut b, "/sign?name=%&message=%zz%4", "10.0.0.1", now).0,
        303
    );
}

#[test]
fn rate_limit_is_per_address_and_expires() {
    let mut b = book(Config {
        rate: 2,
        window: Duration::from_secs(60),
        ..Config::default()
    });
    let start = Instant::now();
    let target = "/sign?name=a&message=b";
    let at = |b: &mut Book, from: &str, seconds| {
        get(b, target, from, start + Duration::from_secs(seconds)).0
    };
    assert_eq!(at(&mut b, "10.0.0.1", 0), 303);
    assert_eq!(at(&mut b, "10.0.0.1", 1), 303);
    assert_eq!(at(&mut b, "10.0.0.1", 2), 429);
    assert_eq!(at(&mut b, "10.0.0.2", 2), 303);
    assert_eq!(at(&mut b, "10.0.0.1", 61), 303);
    // One IPv6 /64 is one visitor.
    assert_eq!(at(&mut b, "2001:db8::1", 0), 303);
    assert_eq!(at(&mut b, "2001:db8::2", 0), 303);
    assert_eq!(at(&mut b, "2001:db8::3", 0), 429);
    assert_eq!(at(&mut b, "2001:db8:0:1::3", 0), 303);
}

#[test]
fn forwarded_addresses_count_only_behind_a_trusted_proxy() {
    for (trust, second) in [(false, 429), (true, 303)] {
        let mut b = book(Config {
            rate: 1,
            trust_proxy: trust,
            ..Config::default()
        });
        let now = Instant::now();
        let mut post = |client: &str| {
            let head = format!(
                "GET /sign?name=a&message=b HTTP/1.1\r\nX-Forwarded-For: 9.9.9.9, {client}\r\n\r\n"
            );
            b.respond(&head, ip("127.0.0.1"), now).status
        };
        assert_eq!(post("10.0.0.1"), 303);
        assert_eq!(post("10.0.0.2"), second);
    }
}

#[test]
fn pictures_and_other_methods_cannot_sign() {
    let mut b = book(Config::default());
    let now = Instant::now();
    let head = "GET /sign?name=a&message=b HTTP/1.1\r\nAccept: image/gif\r\n\r\n";
    assert_eq!(b.respond(head, ip("10.0.0.1"), now).status, 400);
    let head = "POST /sign HTTP/1.1\r\n\r\n";
    assert_eq!(b.respond(head, ip("10.0.0.1"), now).status, 405);
    assert_eq!(get(&mut b, "/nothing", "10.0.0.1", now).0, 404);
    assert!(
        get(&mut b, "/", "10.0.0.1", now)
            .1
            .contains("No one has signed")
    );
}

#[test]
fn entries_survive_a_restart_and_old_ones_drop() {
    let path = std::env::temp_dir().join(format!("guestbook-{}.tsv", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let config = || Config {
        data: Some(path.clone()),
        keep: 2,
        rate: 10,
        ..Config::default()
    };
    let now = Instant::now();
    let mut b = book(config());
    for name in ["one", "two", "three"] {
        get(
            &mut b,
            &format!("/sign?name={name}&message=hi%09there"),
            "10.0.0.1",
            now,
        );
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "two\thi there\nthree\thi there\n"
    );
    let body = get(&mut book(config()), "/", "10.0.0.1", now).1;
    assert!(body.find("three").unwrap() < body.find("two").unwrap());
    std::fs::remove_file(path).unwrap();
}

#[test]
fn serves_over_localhost() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let b = book(Config::default());
    std::thread::spawn(move || serve(listener, b));
    let ask = |target: &str| {
        let mut stream = TcpStream::connect(address).unwrap();
        write!(stream, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut reply = String::new();
        stream.read_to_string(&mut reply).unwrap();
        reply
    };
    let signed = ask("/sign?name=Ada&message=hello");
    assert!(signed.starts_with("HTTP/1.1 303 See Other\r\n") && signed.contains("Location: ./"));
    assert!(ask("/").contains("<B>Ada</B><BR>hello"));
}
