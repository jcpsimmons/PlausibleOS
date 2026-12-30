//! PIEP.C NetRequest/NetItem and PINET.C Url/Start. The worker runs the
//! system HTTP client with a private pipe in place of the Win16 modem.
use super::Provider;
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv6Addr};
#[cfg(not(target_family = "wasm"))]
use std::{
    io::{Read, Write},
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

const BAD_URL: &str = "Enter an HTTPS base URL or a local HTTP address.";
const BAD_REPLY: &str = "Expected an OpenAI chat completion.";
#[cfg(not(target_family = "wasm"))]
const STOPPED: &str = "Stopped.";
const MAX_REPLY: usize = 8 * 1024 * 1024;
const MAX_INPUT: usize = 2 * 1024 * 1024;

// Keep the authority unambiguous for curl. Credentials belong in the API
// key field and must never be smuggled into a logged path or query.
fn base_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.len() > 2048
        || !raw.bytes().all(|b| b.is_ascii_graphic())
        || raw.contains(['@', '?', '#', '\\', '"'])
    {
        return Err(BAD_URL.into());
    }
    let (scheme, address) = match raw.split_once("://") {
        Some(("", _)) => return Err(BAD_URL.into()),
        Some(parts) => parts,
        None => ("", raw),
    };
    let (authority, path) = address.split_once('/').unwrap_or((address, ""));
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let (host, rest) = v6.split_once(']').ok_or(BAD_URL)?;
        host.parse::<Ipv6Addr>().map_err(|_| BAD_URL)?;
        (
            host,
            if rest.is_empty() {
                None
            } else {
                Some(rest.strip_prefix(':').ok_or(BAD_URL)?)
            },
        )
    } else {
        let (host, port) = authority
            .split_once(':')
            .map_or((authority, None), |(h, p)| (h, Some(p)));
        if host.split('.').any(str::is_empty)
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
        {
            return Err(BAD_URL.into());
        }
        (host, port)
    };
    if port.is_some_and(|s| {
        !s.bytes().all(|b| b.is_ascii_digit()) || s.parse::<u16>().unwrap_or_default() == 0
    }) {
        return Err(BAD_URL.into());
    }
    let local = host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
    let transport = match scheme.to_ascii_lowercase().as_str() {
        "http" | "" if local => "http",
        "https" | "" => "https",
        _ => return Err(BAD_URL.into()),
    };
    let path = path.trim_end_matches('/');
    let prefix = path
        .strip_suffix("/chat/completions")
        .or_else(|| path.strip_suffix("/models"))
        .unwrap_or(path)
        .trim_end_matches('/');
    let prefix = match prefix {
        "" | "chat/completions" | "models" => "v1",
        base => base,
    };
    Ok(format!("{transport}://{authority}/{prefix}"))
}

fn endpoint(p: &Provider) -> Result<String, String> {
    if p.key.len() > 8192 || !p.key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Check the API key for spaces or line breaks.".into());
    }
    base_url(&p.url)
}

pub(super) fn validate(p: &Provider) -> Result<(), String> {
    endpoint(p).map(|_| ())
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn models(p: &Provider, cancel: &AtomicBool) -> Result<Vec<String>, String> {
    model_ids(request(p, None, cancel)?)
}

fn model_ids(response: Value) -> Result<Vec<String>, String> {
    let items = response["data"]
        .as_array()
        .ok_or("No model list. Enter the model ID manually.")?;
    let mut ids: Vec<_> = items
        .iter()
        .filter_map(|v| v["id"].as_str())
        .filter(|id| !id.trim().is_empty() && id.len() <= 512 && !id.chars().any(char::is_control))
        .take(8192)
        .map(String::from)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn chat(
    p: &Provider,
    messages: &[Value],
    tools: bool,
    cancel: &AtomicBool,
) -> Result<Value, String> {
    let response = request(p, Some(&turn(p, messages, tools)?), cancel)?;
    assistant(&response["choices"][0]["message"], tools)
}

fn turn(p: &Provider, messages: &[Value], tools: bool) -> Result<Value, String> {
    if p.model.trim().is_empty() {
        return Err("Choose a model first.".into());
    }
    let mut body = json!({"model":p.model,"messages":messages,"stream":false});
    if tools {
        body["tools"] = super::tools::definitions();
    }
    Ok(body)
}

// Do not relay arbitrary response fields or accept a provider-supplied
// system/user role as another turn. PI.C has room for eight calls per turn.
fn assistant(message: &Value, tools: bool) -> Result<Value, String> {
    if message.get("role").is_some_and(|v| v != "assistant") {
        return Err(BAD_REPLY.into());
    }
    let content = message["content"]
        .as_str()
        .or_else(|| message["refusal"].as_str());
    let mut reply = json!({"role":"assistant","content":content});
    let calls = match &message["tool_calls"] {
        Value::Array(a) => a.as_slice(),
        Value::Null => &[],
        _ => return Err(BAD_REPLY.into()),
    };
    if !calls.is_empty() {
        if !tools || calls.len() > 8 {
            return Err("Unexpected or excessive tool calls.".into());
        }
        let mut clean = Vec::new();
        for call in calls {
            let id = call["id"].as_str().ok_or(BAD_REPLY)?;
            let name = call["function"]["name"].as_str().ok_or(BAD_REPLY)?;
            let args = call["function"]["arguments"].as_str().ok_or(BAD_REPLY)?;
            if id.is_empty()
                || name.is_empty()
                || id.len() > 512
                || name.len() > 128
                || id.chars().chain(name.chars()).any(char::is_control)
                || call.get("type").is_some_and(|kind| kind != "function")
                || !serde_json::from_str::<Value>(args).is_ok_and(|a| a.is_object())
                || clean.iter().any(|v: &Value| v["id"] == id)
            {
                return Err("Invalid tool call from provider.".into());
            }
            clean
                .push(json!({"id":id,"type":"function","function":{"name":name,"arguments":args}}));
        }
        reply["tool_calls"] = Value::Array(clean);
    } else if content.is_none_or(|s| s.trim().is_empty()) {
        return Err(BAD_REPLY.into());
    }
    Ok(reply)
}

fn address(p: &Provider, body: Option<&Value>) -> Result<(String, Option<String>), String> {
    let suffix = if body.is_some() {
        "/chat/completions"
    } else {
        "/models"
    };
    let url = format!("{}{suffix}", endpoint(p)?);
    let data = body.map(Value::to_string);
    if data.as_ref().is_some_and(|data| data.len() > MAX_INPUT) {
        return Err("Conversation too long. Start a new session.".into());
    }
    Ok((url, data))
}

/// The browser sends the same request through fetch. The page's origin must
/// be allowed by the provider's CORS policy.
#[cfg(target_family = "wasm")]
fn request(
    p: &Provider,
    body: Option<&Value>,
    done: impl FnOnce(Result<Value, String>) + 'static,
) -> Result<crate::web::Fetch, String> {
    let (url, data) = address(p, body)?;
    let mut headers = json!({"Accept":"application/json","Content-Type":"application/json"});
    if !p.key.is_empty() {
        headers["Authorization"] = json!(format!("Bearer {}", p.key));
    }
    let seconds = if body.is_some() { 180 } else { 30 };
    let call = crate::web::Call {
        url,
        headers,
        body: data,
        seconds,
        limit: MAX_REPLY,
        redirect: false,
    };
    Ok(crate::web::Fetch::start(call, move |result| {
        use crate::web::Failure;
        done(match result {
            Ok(page) => decode(page.status.to_string().as_bytes(), &page.data),
            Err(Failure::TimedOut) => Err("Provider timed out.".into()),
            Err(Failure::TooLarge) => Err("Provider reply too large.".into()),
            Err(Failure::Blocked) => Err(
                "Cannot connect. The server must allow browser requests (CORS) and not redirect."
                    .into(),
            ),
        })
    }))
}

#[cfg(target_family = "wasm")]
pub(super) fn start_models(
    p: &Provider,
    done: impl FnOnce(Result<Vec<String>, String>) + 'static,
) -> Result<crate::web::Fetch, String> {
    request(p, None, move |reply| done(reply.and_then(model_ids)))
}

#[cfg(target_family = "wasm")]
pub(super) fn start_chat(
    p: &Provider,
    messages: &[Value],
    tools: bool,
    done: impl FnOnce(Result<Value, String>) + 'static,
) -> Result<crate::web::Fetch, String> {
    request(p, Some(&turn(p, messages, tools)?), move |reply| {
        done(reply.and_then(|r| assistant(&r["choices"][0]["message"], tools)))
    })
}

#[cfg(not(target_family = "wasm"))]
fn request(p: &Provider, body: Option<&Value>, cancel: &AtomicBool) -> Result<Value, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(STOPPED.into());
    }
    let (url, data) = address(p, body)?;
    // Quoted curl config lines use backslash and double quote escaping.
    // JSON-quoting a serialized JSON document preserves its original bytes.
    let mut config = format!("url = {}\n", json!(url));
    if !p.key.is_empty() {
        config.push_str(&format!(
            "header = {}\n",
            json!(format!("Authorization: Bearer {}", p.key))
        ));
    }
    if let Some(data) = data {
        config.push_str(&format!("data-raw = {}\n", json!(data)));
    }
    // No .curlrc, implicit proxies, redirects, secrets in arguments, or
    // provider/curl error bodies in GUI messages.
    let mut child = crate::platform::curl()
        .args([
            "-q",
            "--silent",
            "--globoff",
            "--proto",
            "=https,http",
            "--connect-timeout",
            "10",
            "--max-time",
            if body.is_some() { "180" } else { "30" },
            "--max-filesize",
            &MAX_REPLY.to_string(),
            "--header",
            "Content-Type: application/json",
            "--header",
            "Accept: application/json",
            "--write-out",
            "%{http_code}",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start the system HTTP client.")?;
    // curl consumes --config before connecting. A bounded reader drains
    // stdout concurrently so even a large chunked reply cannot stall it.
    let write = child.stdin.take().unwrap().write_all(config.as_bytes());
    drop(config);
    let pipe = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        pipe.take((MAX_REPLY + 4) as u64).read_to_end(&mut data)?;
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
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(err);
            }
        }
    };
    let mut data = reader
        .join()
        .map_err(|_| "HTTP reader stopped.")?
        .map_err(|_| "Could not read reply.")?;
    if cancel.load(Ordering::Relaxed) {
        return Err(STOPPED.into());
    }
    let code = status.ok().and_then(|s| s.code());
    if data.len() > MAX_REPLY + 3 || code == Some(63) {
        return Err("Provider reply too large.".into());
    }
    match code {
        Some(0) if data.len() >= 3 => {}
        Some(28) => return Err("Provider timed out.".into()),
        Some(35 | 60) => return Err("Check the provider TLS certificate.".into()),
        _ => return Err("Cannot connect. Check the provider URL.".into()),
    }
    let status = data.split_off(data.len() - 3);
    decode(&status, &data)
}

fn decode(status: &[u8], data: &[u8]) -> Result<Value, String> {
    match status {
        b"401" | b"403" => return Err("Access denied. Check the API key.".into()),
        b"429" => return Err("Provider rate limit. Try again later.".into()),
        [b'2', _, _] => {}
        _ => {
            return Err(format!(
                "HTTP {}. Check provider settings.",
                String::from_utf8_lossy(status)
            ));
        }
    }
    let response: Value =
        serde_json::from_slice(data).map_err(|_| "Invalid JSON. Check the provider URL.")?;
    if !response["error"].is_null() {
        return Err("Provider rejected the request.".into());
    }
    Ok(response)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader},
        net::{TcpListener, TcpStream},
        sync::Arc,
        time::Instant,
    };

    #[test]
    fn endpoint_rules() {
        for (input, base) in [
            ("api.example.org", "https://api.example.org/v1"),
            (
                "https://example.org/api/v1/chat/completions/",
                "https://example.org/api/v1",
            ),
            (
                "https://example.org/openai/models",
                "https://example.org/openai",
            ),
            ("localhost:1234", "http://localhost:1234/v1"),
            ("http://127.0.0.1:11434/v1/", "http://127.0.0.1:11434/v1"),
            ("http://[::1]:1234", "http://[::1]:1234/v1"),
        ] {
            assert_eq!(base_url(input).unwrap(), base);
        }
        for input in [
            "",
            "https://",
            "://example.org",
            "https://..",
            "http://localhost.example.org",
            "http://10.0.1.2",
            "file:///etc/test",
            "http://localhost@example.org",
            "https://example.org?key=x",
            "https://bad:0",
            "https://bad:65536",
            "http://[::1]bad",
            "https://bad\nurl=abc",
            "https://bad\\path",
        ] {
            assert!(base_url(input).is_err(), "{input}");
        }
        let p = Provider {
            url: "https://example.org".to_owned(),
            key: "ok\r\nX-Foo: bar".to_owned(),
            ..Default::default()
        };
        assert!(validate(&p).is_err());
    }

    pub(in crate::pi) fn server() -> (Provider, TcpListener) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        (
            Provider {
                name: "Test".into(),
                url: format!("http://{}/openai/v1", listener.local_addr().unwrap()),
                key: "unit-test-token".into(),
                model: "unit/model".into(),
            },
            listener,
        )
    }

    fn accept(listener: &TcpListener) -> TcpStream {
        listener.set_nonblocking(true).unwrap();
        let start = Instant::now();
        loop {
            match listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    return stream;
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        && start.elapsed() < Duration::from_secs(5) =>
                {
                    thread::sleep(Duration::from_millis(10))
                }
                Err(e) => panic!("Loopback request missing: {e}"),
            }
        }
    }

    pub(in crate::pi) fn serve(
        listener: &TcpListener,
        status: &str,
        body: &str,
    ) -> (String, Vec<u8>) {
        let mut stream = accept(listener);
        let mut reader = BufReader::new(&stream);
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut headers).unwrap(), 0);
        }
        let len = headers
            .lines()
            .find_map(|s| s.strip_prefix("Content-Length: "))
            .map_or(0, |n| n.parse().unwrap());
        let mut request = vec![0; len];
        reader.read_exact(&mut request).unwrap();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        (headers, request)
    }

    #[test]
    fn loopback_models_and_chat() {
        let (mut p, listener) = server();
        let cancel = AtomicBool::new(false);
        let prompt = "hello\n\"a\"\t\\pi Ñ λ";
        let user = json!({"role":"user","content":prompt});
        let worker = thread::spawn(move || {
            let (headers, _) = serve(
                &listener,
                "200 OK",
                r#"{"data":[{"id":"z"},{"id":"a"},{"id":"a"},{}]}"#,
            );
            assert!(headers.starts_with("GET /openai/v1/models "));
            assert!(headers.contains("Authorization: Bearer unit-test-token\r\n"));
            let (headers, body) = serve(
                &listener,
                "200 OK",
                r#"{"choices":[{"message":{"role":"assistant","content":"hello"}}]}"#,
            );
            assert!(headers.starts_with("POST /openai/v1/chat/completions "));
            assert!(!headers.contains("Authorization:"));
            let request: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(request["messages"][0]["content"], prompt);
            assert_eq!(request["model"], "unit/model");
            assert!(request.get("tools").is_none());
        });
        assert_eq!(models(&p, &cancel).unwrap(), ["a", "z"]);
        p.key.clear();
        assert_eq!(
            chat(&p, &[user], false, &cancel).unwrap()["content"],
            "hello"
        );
        worker.join().unwrap();
    }

    #[test]
    fn tool_calls_require_opt_in_and_valid_arguments() {
        let mut msg = json!({"role":"assistant","content":null,"tool_calls":[
            {"id":"id","type":"function","function":{"name":"read","arguments":r#"{"path":"a"}"#}}
        ]});
        assert_eq!(assistant(&msg, true).unwrap(), msg);
        assert!(assistant(&msg, false).is_err());
        msg["tool_calls"][0]["function"]["arguments"] = json!("[]");
        assert!(assistant(&msg, true).is_err());
        assert!(assistant(&json!({"role":"system","content":"x"}), true).is_err());
    }

    #[test]
    fn http_errors_do_not_echo_credentials_or_follow_redirects() {
        let (p, listener) = server();
        let worker = thread::spawn(move || {
            serve(&listener, "401 Unauthorized", "unit-test-token");
            serve(
                &listener,
                "302 Found\r\nLocation: http://127.0.0.1:1/leak",
                "unit-test-token",
            );
        });
        let cancel = AtomicBool::new(false);
        assert_eq!(
            models(&p, &cancel).unwrap_err(),
            "Access denied. Check the API key."
        );
        assert_eq!(
            models(&p, &cancel).unwrap_err(),
            "HTTP 302. Check provider settings."
        );
        worker.join().unwrap();
    }

    #[test]
    fn stop_cancels_inflight_request() {
        let (p, listener) = server();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let worker = thread::spawn(move || models(&p, &flag));
        let mut stream = accept(&listener);
        stream.read_exact(&mut [0]).unwrap();
        let start = Instant::now();
        cancel.store(true, Ordering::Relaxed);
        assert_eq!(worker.join().unwrap().unwrap_err(), STOPPED);
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}
