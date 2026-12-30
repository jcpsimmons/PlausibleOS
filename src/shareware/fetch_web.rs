//! Catalog downloads in a browser tab, through the page's `fetch`. The browser
//! verifies TLS. As on the other hosts, a redirect is an error. A tab has one
//! thread, so the checks run when the download arrives.
use super::TOO_BIG;
use crate::web::{Call, Failure, Fetch as Request};
use std::{cell::RefCell, rc::Rc, sync::atomic::AtomicBool};

/// The page is the only fetcher here.
#[derive(Clone, Copy)]
pub struct Fetch;

pub fn https() -> Fetch {
    Fetch
}

type Slot<T> = Rc<RefCell<Option<Result<T, String>>>>;

/// Work that may still wait for the network. Dropping it aborts the request.
pub(super) struct Job<T> {
    result: Slot<T>,
    _request: Option<Request>,
}

impl<T: 'static> Job<T> {
    pub fn start(work: impl FnOnce(&AtomicBool) -> Result<T, String> + 'static) -> Self {
        Self::done(work(&AtomicBool::new(false)))
    }

    fn done(result: Result<T, String>) -> Self {
        Self {
            result: Rc::new(RefCell::new(Some(result))),
            _request: None,
        }
    }

    /// Fetch at most `limit` bytes, then do the rest of the work on them.
    pub fn download(
        _: &Fetch,
        url: &str,
        limit: usize,
        then: impl FnOnce(Vec<u8>) -> Result<T, String> + 'static,
    ) -> Self {
        if let Err(e) = super::https_only(url) {
            return Self::done(Err(e));
        }
        let call = Call {
            url: url.into(),
            headers: serde_json::json!({}),
            body: None,
            seconds: 30,
            limit,
            redirect: false,
        };
        let result = Slot::default();
        let slot = result.clone();
        let request = Request::start(call, move |reply| {
            let bytes = match reply {
                Ok(page) if page.data.len() > limit => Err(TOO_BIG.into()),
                Ok(page) if page.status == 200 => Ok(page.data),
                Ok(_) => Err("The server does not have that file.".into()),
                Err(Failure::TooLarge) => Err(TOO_BIG.into()),
                Err(Failure::TimedOut) => Err("The server timed out.".into()),
                Err(Failure::Blocked) => Err("Could not connect to the server.".into()),
            };
            slot.replace(Some(bytes.and_then(then)));
        });
        Self {
            result,
            _request: Some(request),
        }
    }

    /// None while the request is open. Never waits.
    pub fn poll(&self) -> Option<Result<T, String>> {
        self.result.take()
    }
}
