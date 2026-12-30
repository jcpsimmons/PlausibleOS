//! One bounded HTTPS download, on a worker thread. The system HTTP client
//! verifies TLS, as it does for Janus Navigator. Redirects are not followed.
use std::{
    io::{Read, Write},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use super::TOO_BIG;

/// `(url, byte limit, cancel)`. Tests supply their own.
pub type Fetch = Arc<dyn Fn(&str, usize, &AtomicBool) -> Result<Vec<u8>, String> + Send + Sync>;

pub fn https() -> Fetch {
    Arc::new(download)
}

fn download(url: &str, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    super::https_only(url)?;
    // No .curlrc, proxies, cookies or globbing, and no URL in the arguments.
    let mut child = crate::platform::curl()
        .args([
            "-q",
            "--silent",
            "--fail",
            "--globoff",
            "--proto",
            "=https",
            "--connect-timeout",
            "5",
            "--max-time",
            "30",
            "--max-filesize",
            &limit.to_string(),
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Could not start the system HTTP client.")?;
    let write = writeln!(
        child.stdin.take().expect("piped"),
        "url = {}",
        serde_json::json!(url)
    );
    let pipe = child.stdout.take().expect("piped");
    // One byte past the limit proves a server sent too much.
    let reader = thread::spawn(move || {
        let mut data = Vec::new();
        pipe.take(limit as u64 + 1)
            .read_to_end(&mut data)
            .map(|_| data)
    });
    let status = loop {
        // Kill before joining: a stalled server would hold the reader open.
        if write.is_err() || cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break child.wait().ok();
        }
        if reader.is_finished() {
            break None;
        }
        match child.try_wait() {
            Ok(None) => thread::sleep(Duration::from_millis(25)),
            Ok(status) => break status,
            Err(_) => break None,
        }
    };
    let data = reader
        .join()
        .map_err(|_| "The download stopped.")?
        .map_err(|_| "Could not read the download.")?;
    if data.len() > limit || cancel.load(Ordering::Relaxed) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(if data.len() > limit {
            TOO_BIG
        } else {
            "Stopped."
        }
        .into());
    }
    // The pipe can close a moment before the process exits.
    let status = match status {
        Some(s) => Some(s),
        None => child.wait().ok(),
    };
    match status.and_then(|s| s.code()) {
        Some(0) => Ok(data),
        Some(22) => Err("The server does not have that file.".into()),
        Some(28) => Err("The server timed out.".into()),
        Some(35 | 60) => Err("Could not verify the server certificate.".into()),
        Some(63) => Err(TOO_BIG.into()),
        _ => Err("Could not connect to the server.".into()),
    }
}

/// Fetch with the limit enforced for any fetcher, not only the built-in one.
fn bounded(fetch: &Fetch, url: &str, limit: usize, cancel: &AtomicBool) -> Result<Vec<u8>, String> {
    let data = fetch(url, limit, cancel)?;
    if data.len() > limit {
        return Err(TOO_BIG.into());
    }
    Ok(data)
}

/// Work on its own thread. Dropping it asks the worker to stop.
pub(super) struct Job<T> {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Result<T, String>>,
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl<T: Send + 'static> Job<T> {
    /// Fetch at most `limit` bytes, then do the rest of the work on them.
    pub fn download(
        fetch: &Fetch,
        url: &str,
        limit: usize,
        then: impl FnOnce(Vec<u8>) -> Result<T, String> + Send + 'static,
    ) -> Self {
        let (fetch, url) = (fetch.clone(), url.to_owned());
        Self::start(move |cancel| then(bounded(&fetch, &url, limit, cancel)?))
    }

    pub fn start(work: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(work(&flag));
        });
        Self { cancel, rx }
    }

    /// None while the worker is still busy. Never waits.
    pub fn poll(&self) -> Option<Result<T, String>> {
        match self.rx.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err("The download stopped.".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_leaves_the_machine() {
        let stop = AtomicBool::new(false);
        for url in [
            "http://example.org/index.json",
            "file:///etc/hosts",
            "ftp://example.org/a.pos",
            "https://example.org/\nurl = http://example.org",
        ] {
            assert!(download(url, 10, &stop).is_err(), "{url}");
        }
    }

    #[test]
    #[ignore = "reads a public file from GitHub"]
    fn the_system_client_downloads_caps_and_reports() {
        let stop = AtomicBool::new(false);
        let readme = "https://raw.githubusercontent.com/jcpsimmons/PlausibleOS/master/README.md";
        let all = download(readme, 1 << 20, &stop).unwrap();
        assert!(all.starts_with(b"# PlausibleOS"));
        assert_eq!(download(readme, 100, &stop).unwrap_err(), TOO_BIG);
        let missing = format!("{readme}.missing");
        assert_eq!(
            download(&missing, 1 << 20, &stop).unwrap_err(),
            "The server does not have that file."
        );
    }
}
