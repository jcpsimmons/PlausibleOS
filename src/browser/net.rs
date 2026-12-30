//! One user-initiated document at a time. The system HTTP client performs
//! TLS verification. We follow redirects ourselves to recheck each address.
use std::net::{IpAddr, Ipv4Addr};
#[cfg(not(target_family = "wasm"))]
use std::{
    io::{Read, Write},
    net::ToSocketAddrs,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use url::{Host, Url};

const BLOCKED: &str = "A web page cannot open an address on your network.";
const INVALID: &str = "Enter an HTTPS address without a username or password.";
#[cfg(not(target_family = "wasm"))]
const STOPPED: &str = "Stopped.";
#[cfg(target_os = "macos")]
const TOO_BIG: &str = "Page too large. Open it in your Mac browser.";
#[cfg(not(target_os = "macos"))]
const TOO_BIG: &str = "Page too large. Open it in your own browser.";
const LIMIT: usize = 512 * 1024;
#[cfg(not(target_family = "wasm"))]
const MAX_OUTPUT: usize = LIMIT + 96 * 1024;

/// Loopback, private, link-local, carrier NAT (which Tailscale uses) and
/// other ranges that are not the public internet.
fn internal(ip: IpAddr) -> bool {
    fn v4(ip: Ipv4Addr) -> bool {
        let [a, b, c, _] = ip.octets();
        ip.is_loopback()
            || ip.is_private()
            || ip.is_link_local()
            || ip.is_broadcast()
            || a == 0
            || a >= 224
            || (a == 100 && (64..128).contains(&b))
            || (a == 192 && b == 0 && c == 0)
            || (a == 198 && (b == 18 || b == 19))
    }
    match ip {
        IpAddr::V4(ip) => v4(ip),
        IpAddr::V6(ip) => {
            let s = ip.segments();
            let embedded = |hi: u16, lo: u16| {
                let ([a, b], [c, d]) = (hi.to_be_bytes(), lo.to_be_bytes());
                v4(Ipv4Addr::new(a, b, c, d))
            };
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || (s[0] & 0xffc0) == 0xfec0
                // IPv4 inside IPv6: mapped, compatible, NAT64 and 6to4.
                || (s[..5] == [0; 5] && (s[5] == 0 || s[5] == 0xffff) && embedded(s[6], s[7]))
                || (s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] && embedded(s[6], s[7]))
                || (s[0] == 0x2002 && embedded(s[1], s[2]))
        }
    }
}

/// Judged by the address as written, before anything is looked up.
fn private(url: &Url) -> bool {
    local(url)
        || match url.host() {
            Some(Host::Domain(name)) => name.ends_with(".local") || name.ends_with(".localhost"),
            Some(Host::Ipv4(ip)) => internal(ip.into()),
            Some(Host::Ipv6(ip)) => internal(ip.into()),
            None => false,
        }
}

/// A page on the public web may not point Navigator at this Mac or its network.
pub(super) fn crosses_to_local(from: &Url, to: &Url) -> bool {
    !private(from) && private(to)
}

pub(super) fn local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain("localhost")) => true,
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    }
}

pub(super) fn address(raw: &str) -> Result<Url, String> {
    let raw = raw.trim();
    if raw.is_empty() || raw.len() > 4096 || raw.contains('\\') || raw.chars().any(char::is_control)
    {
        return Err(INVALID.into());
    }
    let mut url = if raw.contains("://") {
        Url::parse(raw)
    } else {
        Url::parse(&format!("https://{raw}"))
    }
    .map_err(|_| INVALID)?;
    if url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || !(url.scheme() == "https" || (url.scheme() == "http" && local(&url)))
    {
        return Err(INVALID.into());
    }
    url.set_fragment(None);
    Ok(url)
}

#[cfg(not(target_family = "wasm"))]
type Resolve<'a> = &'a dyn Fn(&str, u16) -> std::io::Result<Vec<IpAddr>>;
#[cfg(not(target_family = "wasm"))]
type Transport<'a> = &'a dyn Fn(&Url, Option<&str>, &str, usize) -> Result<Vec<u8>, String>;

/// Name lookup and transfer, replaceable in tests.
#[cfg(not(target_family = "wasm"))]
struct Net<'a> {
    resolve: Resolve<'a>,
    send: Transport<'a>,
}

#[cfg(not(target_family = "wasm"))]
fn lookup(host: &str, port: u16) -> std::io::Result<Vec<IpAddr>> {
    Ok((host, port).to_socket_addrs()?.map(|a| a.ip()).collect())
}

/// Where one request may connect.
#[cfg(not(target_family = "wasm"))]
#[derive(Debug, PartialEq, Eq)]
struct Target {
    /// A curl `resolve` entry, so the connection uses the checked addresses.
    pin: Option<String>,
    public: bool,
}

/// Look the name up once. A guarded request is refused if any answer is
/// inside this network, and an unguarded one reports which side it landed on.
#[cfg(not(target_family = "wasm"))]
fn target(url: &Url, guarded: bool, net: &Net<'_>) -> Result<Target, String> {
    const UNREACHABLE: &str = "Could not connect to the server.";
    let (addresses, name) = match url.host() {
        Some(Host::Ipv4(ip)) => (vec![ip.into()], None),
        Some(Host::Ipv6(ip)) => (vec![ip.into()], None),
        Some(Host::Domain(name)) => {
            let port = url.port_or_known_default().ok_or(INVALID)?;
            let found = (net.resolve)(name, port).map_err(|_| UNREACHABLE)?;
            (found, Some((name, port)))
        }
        None => return Err(INVALID.into()),
    };
    if addresses.is_empty() {
        return Err(UNREACHABLE.into());
    }
    let inside = addresses.iter().any(|&ip| internal(ip));
    if guarded && (inside || private(url)) {
        return Err(BLOCKED.into());
    }
    let pin = name.map(|(name, port)| {
        let list: Vec<_> = addresses
            .iter()
            .take(8)
            .map(|ip| match ip {
                IpAddr::V4(ip) => ip.to_string(),
                IpAddr::V6(ip) => format!("[{ip}]"),
            })
            .collect();
        format!("{name}:{port}:{}", list.join(","))
    });
    Ok(Target {
        pin,
        public: !inside && !private(url),
    })
}

pub(super) struct Fetched {
    pub url: Url,
    pub html: String,
    /// The answer came from the public internet.
    pub public: bool,
}

/// Decode a complete HTML or text response.
fn page(url: Url, public: bool, mime: &str, data: &[u8]) -> Result<Fetched, String> {
    if !matches!(
        mime,
        "" | "text/html" | "application/xhtml+xml" | "text/plain"
    ) || data.contains(&0)
    {
        return Err("This browser displays HTML and text only.".into());
    }
    let text = match std::str::from_utf8(data) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(data).0.into_owned(),
    };
    let html = if mime == "text/plain" {
        format!(
            "<pre>{}</pre>",
            text.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        )
    } else {
        text
    };
    Ok(Fetched { url, html, public })
}

fn picture(mime: &str, data: Vec<u8>) -> Result<Vec<u8>, String> {
    if !mime.is_empty() && !mime.starts_with("image/") {
        return Err("Not a picture.".into());
    }
    Ok(data)
}

/// The media type without its parameters.
fn mime(content_type: &str) -> String {
    let kind = content_type.split(';').next().unwrap_or_default();
    kind.trim().to_ascii_lowercase()
}

/// `guarded` is true when a public page supplied the address.
#[cfg(not(target_family = "wasm"))]
pub(super) fn fetch(url: &Url, cancel: &AtomicBool, guarded: bool) -> Result<Fetched, String> {
    const ACCEPT: &str = "text/html, application/xhtml+xml, text/plain";
    let (current, public, mime, data) = download(url, cancel, ACCEPT, LIMIT, guarded)?;
    page(current, public, &mime, &data)
}

/// One picture for a page, no larger than `limit` bytes.
#[cfg(not(target_family = "wasm"))]
pub(super) fn fetch_image(
    url: &Url,
    cancel: &AtomicBool,
    limit: usize,
    guarded: bool,
) -> Result<Vec<u8>, String> {
    const ACCEPT: &str = "image/gif, image/png, image/bmp";
    let (_, _, mime, data) = download(url, cancel, ACCEPT, limit.min(LIMIT), guarded)?;
    picture(&mime, data)
}

/// The same two calls from a browser tab. The outer browser looks names up,
/// applies CORS, sends no cookies and follows redirects by itself. It does
/// not say which address a name had, so only the address as written can be
/// judged here, before the request and again at the end of the redirects.
#[cfg(target_family = "wasm")]
pub(super) fn fetch(
    url: &Url,
    guarded: bool,
    done: impl FnOnce(Result<Fetched, String>) + 'static,
) -> Result<crate::web::Fetch, String> {
    download(url, LIMIT, guarded, |result| {
        done(result.and_then(|(url, public, mime, data)| page(url, public, &mime, &data)))
    })
}
#[cfg(target_family = "wasm")]
pub(super) fn fetch_image(
    url: &Url,
    limit: usize,
    guarded: bool,
    done: impl FnOnce(Result<Vec<u8>, String>) + 'static,
) -> Result<crate::web::Fetch, String> {
    download(url, limit.min(LIMIT), guarded, |result| {
        done(result.and_then(|(_, _, mime, data)| picture(&mime, data)))
    })
}
#[cfg(target_family = "wasm")]
fn download(
    url: &Url,
    limit: usize,
    guarded: bool,
    done: impl FnOnce(Result<Download, String>) + 'static,
) -> Result<crate::web::Fetch, String> {
    use crate::web::{Call, Failure, Fetch};
    let current = address(url.as_str())?;
    if guarded && private(&current) {
        return Err(BLOCKED.into());
    }
    let call = Call {
        url: current.to_string(),
        headers: serde_json::json!({}),
        body: None,
        seconds: 12,
        limit,
        redirect: true,
    };
    Ok(Fetch::start(call, move |result| {
        done(match result {
            Ok(got) if !(200..=299).contains(&got.status) => {
                Err(format!("HTTP {}. Could not load the page.", got.status))
            }
            Ok(got) => address(&got.url).and_then(|last| {
                if crosses_to_local(&current, &last) || (guarded && private(&last)) {
                    return Err("Unsafe redirect blocked.".into());
                }
                let public = !private(&last);
                Ok((last, public, mime(&got.content_type), got.data))
            }),
            Err(Failure::TimedOut) => Err("The server timed out.".into()),
            Err(Failure::TooLarge) => Err(TOO_BIG.into()),
            Err(Failure::Blocked) => {
                Err("This site does not answer web pages. Try New Tab.".into())
            }
        })
    }))
}

type Download = (Url, bool, String, Vec<u8>);

#[cfg(not(target_family = "wasm"))]
fn download(
    url: &Url,
    cancel: &AtomicBool,
    accept: &str,
    limit: usize,
    guarded: bool,
) -> Result<Download, String> {
    let send = |url: &Url, pin: Option<&str>, accept: &str, limit: usize| {
        request(url, pin, cancel, accept, limit)
    };
    let net = Net {
        resolve: &lookup,
        send: &send,
    };
    follow(url, cancel, accept, limit, guarded, &net)
}

#[cfg(not(target_family = "wasm"))]
fn follow(
    url: &Url,
    cancel: &AtomicBool,
    accept: &str,
    limit: usize,
    mut guarded: bool,
    net: &Net<'_>,
) -> Result<Download, String> {
    let mut current = address(url.as_str())?;
    for _ in 0..=5 {
        if cancel.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let hop = target(&current, guarded, net)?;
        let mut data = (net.send)(&current, hop.pin.as_deref(), accept, limit)?;
        // Metadata is a single JSON line appended by curl, never supplied
        // by the document. A bounded reader also covers chunked responses.
        let end = data
            .iter()
            .rposition(|&b| b == b'\n')
            .ok_or("Missing response status.")?;
        let meta: serde_json::Value =
            serde_json::from_slice(&data[end..]).map_err(|_| "Invalid response status.")?;
        data.truncate(end);
        if data.len() > limit {
            return Err(TOO_BIG.into());
        }
        match meta["http_code"].as_u64().ok_or("Missing HTTP status.")? {
            200..=299 => {
                let mime = mime(meta["content_type"].as_str().unwrap_or_default());
                return Ok((current, hop.public, mime, data));
            }
            301 | 302 | 303 | 307 | 308 => {
                let next = address(
                    meta["redirect_url"]
                        .as_str()
                        .ok_or("Missing redirect address.")?,
                )?;
                if crosses_to_local(&current, &next)
                    || (current.scheme() == "https" && next.scheme() != "https")
                {
                    return Err("Unsafe redirect blocked.".into());
                }
                // Once the chain touches the public web, it stays there.
                guarded |= hop.public;
                current = next;
            }
            code => return Err(format!("HTTP {code}. Could not load the page.")),
        }
    }
    Err("Too many redirects.".into())
}

#[cfg(not(target_family = "wasm"))]
fn request(
    url: &Url,
    pin: Option<&str>,
    cancel: &AtomicBool,
    accept: &str,
    limit: usize,
) -> Result<Vec<u8>, String> {
    // Keep URLs out of process arguments. Disable personal curl configs,
    // proxies and URL globbing. No cookies, credentials or referrer.
    let mut child = crate::platform::curl()
        .args([
            "-q",
            "--silent",
            "--globoff",
            "--proto",
            "=https,http",
            "--connect-timeout",
            "5",
            "--max-time",
            "12",
            "--max-filesize",
            &limit.to_string(),
            "--header",
            &format!("Accept: {accept}"),
            "--write-out",
            "\n%{json}",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not launch the system HTTP client.")?;
    let mut config = format!("url = {}\n", serde_json::json!(url.as_str()));
    if let Some(pin) = pin {
        config += &format!("resolve = {}\n", serde_json::json!(pin));
    }
    let write = child.stdin.take().unwrap().write_all(config.as_bytes());
    let pipe = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        pipe.take(MAX_OUTPUT as u64 + 1).read_to_end(&mut data)?;
        Ok::<_, std::io::Error>(data)
    });
    let status = loop {
        if write.is_err() || cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break child.wait();
        }
        match child.try_wait() {
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Ok(Some(status)) => break Ok(status),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(e);
            }
        }
    };
    let data = reader
        .join()
        .map_err(|_| "Page reader stopped.")?
        .map_err(|_| "Could not read the page.")?;
    if cancel.load(Ordering::Relaxed) {
        return Err(STOPPED.into());
    }
    let code = status.ok().and_then(|s| s.code());
    if data.len() > MAX_OUTPUT || code == Some(63) {
        return Err(TOO_BIG.into());
    }
    match code {
        Some(0) => Ok(data),
        Some(28) => Err("The server timed out.".into()),
        Some(35 | 60) => Err("Could not verify the server certificate.".into()),
        _ => Err("Could not connect to the server.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
    };

    #[test]
    fn normalize_addresses_and_reject_credentials() {
        assert_eq!(
            address(" WIN.pdl.wtf/INDEX.HTM#top ").unwrap().as_str(),
            "https://win.pdl.wtf/INDEX.HTM"
        );
        for invalid in [
            "",
            "http://win.pdl.wtf/",
            "file:///etc/hosts",
            "https://user:key@example.org",
            "https://user@example.org",
            "javascript:alert(1)",
            "https://host/\nother",
            "http://localhost.example.org",
            "ftp://example.org/",
        ] {
            assert!(address(invalid).is_err(), "{invalid}");
        }
        let url = address("https://win.pdl.wtf/").unwrap();
        assert_eq!(
            fetch(&url, &AtomicBool::new(true), false).err().unwrap(),
            STOPPED
        );
    }

    #[test]
    fn local_html_redirect_and_limit() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = address(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
        let worker = thread::spawn(move || {
            for (path, headers, body) in [
                ("/", "302 Found\r\nLocation: /index.htm#top", ""),
                (
                    "/index.htm",
                    "200 OK\r\nContent-Type: text/html; charset=utf-8",
                    "<b>Hello</b>",
                ),
                ("/", "302 Found\r\nLocation: file:///not-a-web-page", ""),
                ("/", "200 OK\r\nContent-Type: text/plain", "<b>Plain</b>"),
                ("/", "200 OK\r\nContent-Type: image/png", "Not HTML"),
                ("/", "200 OK\r\nContent-Type: text/html", "oversized"),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut request = String::new();
                let mut reader = BufReader::new(&stream);
                while !request.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut request).unwrap(), 0);
                }
                assert!(request.starts_with(&format!("GET {path} HTTP/")));
                let length = if body == "oversized" {
                    LIMIT + 1
                } else {
                    body.len()
                };
                write!(stream,"HTTP/1.1 {headers}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}").unwrap();
            }
        });
        let cancel = AtomicBool::new(false);
        let get = |url: &Url| fetch(url, &cancel, false).map(|p| (p.url, p.html));
        let (final_url, html) = get(&url).unwrap();
        assert_eq!(final_url, url.join("/index.htm").unwrap());
        assert_eq!(html, "<b>Hello</b>");
        assert_eq!(get(&url).unwrap_err(), INVALID);
        assert_eq!(get(&url).unwrap().1, "<pre>&lt;b&gt;Plain&lt;/b&gt;</pre>");
        assert!(get(&url).is_err());
        assert_eq!(get(&url).unwrap_err(), TOO_BIG);
        worker.join().unwrap();
    }

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }
    fn names(host: &str, _: u16) -> std::io::Result<Vec<IpAddr>> {
        let list: &[&str] = match host {
            "public.test" => &["93.184.216.34", "2606:2800:220:1::1"],
            "router.test" => &["192.168.1.1"],
            "tailnet.test" => &["100.101.102.103"],
            "loop.test" => &["127.0.0.1"],
            "metadata.test" => &["169.254.169.254"],
            "mapped.test" => &["::ffff:10.0.0.1"],
            "nat64.test" => &["64:ff9b::a00:1"],
            "mixed.test" => &["93.184.216.34", "10.0.0.1"],
            _ => &[],
        };
        Ok(list.iter().map(|a| a.parse().unwrap()).collect())
    }
    fn unused(_: &Url, _: Option<&str>, _: &str, _: usize) -> Result<Vec<u8>, String> {
        panic!("nothing may be sent")
    }

    #[test]
    fn public_pages_cannot_reach_names_that_resolve_inside() {
        let net = Net {
            resolve: &names,
            send: &unused,
        };
        for name in [
            "router", "tailnet", "loop", "metadata", "mapped", "nat64", "mixed",
        ] {
            let at = url(&format!("https://{name}.test/a.gif"));
            assert_eq!(target(&at, true, &net).unwrap_err(), BLOCKED, "{name}");
            // Typed by hand it loads, and is remembered as not public.
            assert!(!target(&at, false, &net).unwrap().public, "{name}");
        }
        for literal in ["https://100.64.0.1/", "https://[::1]/"] {
            assert_eq!(target(&url(literal), true, &net).unwrap_err(), BLOCKED);
        }
        let open = target(&url("https://public.test/"), true, &net).unwrap();
        assert!(open.public);
        assert_eq!(
            open.pin.as_deref(),
            Some("public.test:443:93.184.216.34,[2606:2800:220:1::1]")
        );
        assert!(target(&url("https://nowhere.test/"), true, &net).is_err());
    }

    #[test]
    fn every_redirect_hop_is_looked_up_and_pinned() {
        use std::cell::RefCell;
        let sent = RefCell::new(vec![]);
        let send = |at: &Url, pin: Option<&str>, _: &str, _: usize| {
            sent.borrow_mut()
                .push((at.to_string(), pin.map(str::to_owned)));
            let reply = match at.path() {
                "/inside" => r#"{"http_code":302,"redirect_url":"https://router.test/"}"#,
                "/onward" => r#"{"http_code":302,"redirect_url":"https://public.test/inside"}"#,
                _ => r#"{"http_code":200,"content_type":"text/html"}"#,
            };
            Ok(format!("page\n{reply}").into_bytes())
        };
        let net = Net {
            resolve: &names,
            send: &send,
        };
        let go = |from: &str, guarded| {
            let cancel = AtomicBool::new(false);
            follow(&url(from), &cancel, "text/html", LIMIT, guarded, &net)
        };
        // Even a typed public address may not be bounced inside.
        for guarded in [false, true] {
            sent.borrow_mut().clear();
            let why = go("https://public.test/onward", guarded).unwrap_err();
            assert_eq!(why, BLOCKED);
            assert_eq!(sent.borrow().len(), 2);
            assert!(sent.borrow().iter().all(|(_, pin)| {
                pin.as_deref()
                    .is_some_and(|p| p.starts_with("public.test:443:93."))
            }));
        }
        assert!(go("https://public.test/", true).unwrap().1);
        assert!(!go("https://router.test/", false).unwrap().1);
    }

    #[test]
    fn curl_connects_to_the_pinned_address() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let worker = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                while line != "\r\n" {
                    line.clear();
                    assert_ne!(reader.read_line(&mut line).unwrap(), 0);
                }
                stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\npinned",
                    )
                    .unwrap();
            }
        });
        // .invalid never resolves, so only the pin can reach the server.
        for host in ["pinned.invalid", "pinned.invalid."] {
            let at = url(&format!("http://{host}:{port}/"));
            let pin = format!("{host}:{port}:127.0.0.1");
            let cancel = AtomicBool::new(false);
            let data = request(&at, Some(&pin), &cancel, "text/html", LIMIT).unwrap();
            assert!(data.starts_with(b"pinned"), "{host}");
        }
        worker.join().unwrap();
    }
}
