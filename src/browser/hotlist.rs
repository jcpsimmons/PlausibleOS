//! Saved addresses, one `url<TAB>title` line each, shown as a local page.
use crate::kernel::{read_file, write_file};
use std::path::PathBuf;
use url::Url;

pub(super) const PAGE: &str = "https://win.pdl.wtf/HOTLIST.HTM";
const ENTRIES: usize = 100;
const LIMIT: usize = 512 * 1024;

#[derive(Default)]
pub(super) struct Hotlist {
    pub entries: Vec<(String, String)>,
    path: Option<PathBuf>,
}
impl Hotlist {
    /// A list that cannot be read is kept on disk and never overwritten.
    pub fn open(path: PathBuf) -> Self {
        let text = match path.try_exists() {
            Ok(false) => String::new(),
            _ => match read_file(&path, LIMIT)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
            {
                Some(text) => text,
                None => return Self::default(),
            },
        };
        let entries = text
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter(|(url, _)| super::external_url(url).is_some())
            .take(ENTRIES)
            .map(|(url, title)| (url.into(), title.into()))
            .collect();
        Self {
            entries,
            path: Some(path),
        }
    }
    fn store(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text: String = self
            .entries
            .iter()
            .map(|(url, title)| format!("{url}\t{title}\n"))
            .collect();
        if let Some(parent) = path.parent() {
            crate::platform::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        write_file(path, text.as_bytes())
    }
    /// Add an address once. Returns the status line.
    pub fn add(&mut self, url: &Url, title: &str) -> String {
        if super::external_url(url.as_str()).is_none() {
            return "This page cannot be saved.".into();
        }
        if self.entries.iter().any(|(u, _)| u == url.as_str()) {
            return "Already on the Hotlist.".into();
        }
        if self.entries.len() >= ENTRIES {
            return "The Hotlist is full.".into();
        }
        let title: String = title.chars().filter(|c| !c.is_control()).take(80).collect();
        let title = if title.trim().is_empty() {
            url.to_string()
        } else {
            title
        };
        self.entries.push((url.to_string(), title));
        match self.store() {
            Ok(()) => "Added to the Hotlist.".into(),
            Err(_) => "Could not save the Hotlist.".into(),
        }
    }
    pub fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.entries.remove(index);
            if let Err(err) = self.store() {
                eprintln!("Could not save the Hotlist. {err}");
            }
        }
    }
    pub fn html(&self) -> String {
        let escape = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        };
        let mut s = String::from("<title>Hotlist</title><h2>Hotlist</h2>");
        if self.entries.is_empty() {
            s += "<p>Nothing here yet. Use Hotlist, Add This Page.";
        }
        for (i, (url, title)) in self.entries.iter().enumerate() {
            s += &format!(
                "<p><a href=\"{}\">{}</a><br><font size=2>{} <a href=\"HOTLIST.HTM?remove={i}\">[remove]</a></font>",
                escape(url),
                escape(title),
                escape(url)
            );
        }
        s
    }
}
