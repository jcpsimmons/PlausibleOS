//! One user-initiated document at a time. The system HTTP client performs
//! TLS verification. We follow redirects ourselves to recheck each address.
#[cfg(not(target_family = "wasm"))]
use std::{
    io::{Read, Write},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};
use url::{Host, Url};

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

fn local(url: &Url) -> bool {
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
pub(super) fn fetch(url: &Url, cancel: &AtomicBool) -> Result<(Url, String), String> {
    let mut current = address(url.as_str())?;
    for _ in 0..=5 {
        if cancel.load(Ordering::Relaxed) {
            return Err(STOPPED.into());
        }
        let data = request(&current, cancel)?;
        // Metadata is a single JSON line appended by curl, never supplied
        // by the document. A bounded reader also covers chunked responses.
        let end = data
            .iter()
            .rposition(|&b| b == b'\n')
            .ok_or("Missing response status.")?;
        let (page, metadata) = data.split_at(end);
        if page.len() > LIMIT {
            return Err(TOO_BIG.into());
        }
        let meta: serde_json::Value =
            serde_json::from_slice(metadata).map_err(|_| "Invalid response status.")?;
        match meta["http_code"].as_u64().ok_or("Missing HTTP status.")? {
            200..=299 => {
                let html = document(meta["content_type"].as_str().unwrap_or_default(), page)?;
                return Ok((current, html));
            }
            301 | 302 | 303 | 307 | 308 => {
                let next = address(
                    meta["redirect_url"]
                        .as_str()
                        .ok_or("Missing redirect address.")?,
                )?;
                if (!local(&current) && local(&next))
                    || (current.scheme() == "https" && next.scheme() != "https")
                {
                    return Err("Unsafe redirect blocked.".into());
                }
                current = next;
            }
            code => return Err(format!("HTTP {code}. Could not load the page.")),
        }
    }
    Err("Too many redirects.".into())
}

/// Decode a complete HTML or text response.
fn document(content_type: &str, page: &[u8]) -> Result<String, String> {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if !matches!(
        mime.as_str(),
        "" | "text/html" | "application/xhtml+xml" | "text/plain"
    ) || page.contains(&0)
    {
        return Err("This browser displays HTML and text only.".into());
    }
    let text = match std::str::from_utf8(page) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252.decode(page).0.into_owned(),
    };
    Ok(if mime == "text/plain" {
        format!(
            "<pre>{}</pre>",
            text.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        )
    } else {
        text
    })
}

/// The web page fetches with CORS rules and no cookies. The outer browser
/// follows redirects, so only the final address can be checked here.
#[cfg(target_family = "wasm")]
pub(super) fn start(
    url: &Url,
    done: impl FnOnce(Result<(Url, String), String>) + 'static,
) -> Result<crate::web::Fetch, String> {
    use crate::web::{Call, Failure, Fetch};
    let current = address(url.as_str())?;
    let call = Call {
        url: current.to_string(),
        headers: serde_json::json!({}),
        body: None,
        seconds: 12,
        limit: LIMIT,
        redirect: true,
    };
    Ok(Fetch::start(call, move |result| {
        done(match result {
            Ok(page) if !(200..=299).contains(&page.status) => {
                Err(format!("HTTP {}. Could not load the page.", page.status))
            }
            Ok(page) => address(&page.url).and_then(|last| {
                if !local(&current) && local(&last) {
                    return Err("Unsafe redirect blocked.".into());
                }
                Ok((last, document(&page.content_type, &page.data)?))
            }),
            Err(Failure::TimedOut) => Err("The server timed out.".into()),
            Err(Failure::TooLarge) => Err(TOO_BIG.into()),
            Err(Failure::Blocked) => {
                Err("This site does not answer web pages. Try New Tab.".into())
            }
        })
    }))
}

#[cfg(not(target_family = "wasm"))]
fn request(url: &Url, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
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
            &LIMIT.to_string(),
            "--header",
            "Accept: text/html, application/xhtml+xml, text/plain",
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
    let write = writeln!(
        child.stdin.take().unwrap(),
        "url = {}",
        serde_json::json!(url.as_str())
    );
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
        assert_eq!(fetch(&url, &AtomicBool::new(true)).unwrap_err(), STOPPED);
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
        let (final_url, html) = fetch(&url, &cancel).unwrap();
        assert_eq!(final_url, url.join("/index.htm").unwrap());
        assert_eq!(html, "<b>Hello</b>");
        assert_eq!(fetch(&url, &cancel).unwrap_err(), INVALID);
        assert_eq!(
            fetch(&url, &cancel).unwrap().1,
            "<pre>&lt;b&gt;Plain&lt;/b&gt;</pre>"
        );
        assert!(fetch(&url, &cancel).is_err());
        assert_eq!(fetch(&url, &cancel).unwrap_err(), TOO_BIG);
        worker.join().unwrap();
    }
}
