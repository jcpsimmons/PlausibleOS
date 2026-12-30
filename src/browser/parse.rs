//! The one way Navigator turns HTML into a tree. html5ever reopens every
//! unclosed formatting tag in each new paragraph, so a small page can ask for
//! billions of nodes. Feed it a little at a time and stop at a fixed cost.
use crate::platform::elapsed_ms;
use html5ever::{driver, tendril::TendrilSink};
use scraper::{Html, HtmlTreeSink};
use std::sync::atomic::{AtomicBool, Ordering};

const CHUNK: usize = 32;
const NODES: usize = 32 * 1024;
/// Bounds how many tags one paragraph can be asked to reopen.
const FORMATTING: usize = 8 * 1024;
const ATTRIBUTES: usize = 64 * 1024;
/// A backstop for input that is slow without making nodes.
const TIME_MS: u64 = 2000;

pub(super) struct Document {
    pub html: Html,
    /// Parsing stopped early and the rest of the page was dropped.
    pub truncated: bool,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            html: Html::new_document(),
            truncated: false,
        }
    }
}

pub(super) fn document(source: &str, cancel: Option<&AtomicBool>) -> Document {
    let mut parser =
        driver::parse_document(HtmlTreeSink::new(Html::new_document()), Default::default());
    let started = elapsed_ms();
    let (mut rest, mut truncated) = (source, false);
    let (mut seen, mut formatting, mut attributes) = (0, 0, 0);
    while !rest.is_empty() {
        let mut end = rest.len().min(CHUNK);
        while !rest.is_char_boundary(end) {
            end += 1;
        }
        let (chunk, tail) = rest.split_at(end);
        parser.process(chunk.into());
        rest = tail;
        let html = parser.tokenizer.sink.sink.0.borrow();
        let nodes = html.tree.nodes().len();
        for node in html.tree.nodes().skip(seen) {
            if let Some(element) = node.value().as_element() {
                attributes += element.attrs.len();
                formatting += usize::from(matches!(
                    element.name(),
                    "a" | "b"
                        | "big"
                        | "code"
                        | "em"
                        | "font"
                        | "i"
                        | "nobr"
                        | "s"
                        | "small"
                        | "strike"
                        | "strong"
                        | "tt"
                        | "u"
                ));
            }
        }
        seen = nodes;
        if nodes > NODES
            || formatting > FORMATTING
            || attributes > ATTRIBUTES
            || elapsed_ms().saturating_sub(started) > TIME_MS
            || cancel.is_some_and(|c| c.load(Ordering::Relaxed))
        {
            truncated = !rest.is_empty();
            break;
        }
    }
    Document {
        html: parser.finish(),
        truncated,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// Thousands of unclosed tags with distinct attributes, then paragraphs.
    pub(crate) fn formatting_bomb() -> String {
        let mut page = String::from("<title>bomb</title>");
        for n in 0..20_000 {
            page += &format!("<b a={n}>");
        }
        while page.len() < 500 * 1024 {
            page += "<p>x";
        }
        page
    }

    #[test]
    fn hostile_pages_stop_quickly_with_a_bounded_tree() {
        let attributes: String = (0..90_000).map(|n| format!(" a{n}")).collect();
        for page in [
            formatting_bomb(),
            format!("<p{attributes}>"),
            format!("{}{}", "<div>".repeat(40_000), "</x>".repeat(70_000)),
            "<i>".repeat(100_000),
        ] {
            let started = Instant::now();
            let parsed = document(&page, None);
            // Only a backstop against a hang. The node count below is the proof,
            // and shared CI runners are several times slower than a laptop.
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "{:?}",
                started.elapsed()
            );
            assert!(parsed.truncated);
            // The overshoot is at most one chunk of reopened tags.
            let nodes = parsed.html.tree.nodes().len();
            assert!(nodes < NODES + FORMATTING * CHUNK / 3, "{nodes}");
        }
    }

    #[test]
    fn ordinary_pages_match_a_plain_parse_and_stop_is_honored() {
        let page =
            "<title>t</title><p>é<b>bold <i>both</b> one</i><table><tr><td>cell</table>".repeat(50);
        let parsed = document(&page, None);
        assert!(!parsed.truncated);
        assert_eq!(parsed.html.html(), Html::parse_document(&page).html());
        let stop = AtomicBool::new(true);
        let stopped = document(&page, Some(&stop));
        assert!(stopped.truncated && stopped.html.tree.nodes().len() < 40);
    }
}
