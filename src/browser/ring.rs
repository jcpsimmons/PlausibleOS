//! The PlausibleOS webring: the member registry in webring/sites.json, the
//! directory page built from it, ring order, and the rules a member page has
//! to pass. Validation uses the same parser that paints the page.
use super::{assets, net, page, page::Support, parse};
use scraper::{Html, Selector};
use serde::Deserialize;
use std::collections::BTreeSet;
#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::AtomicBool;
use url::Url;

/// The directory page. Its `go` query is how a page asks for a neighbour.
pub const DIRECTORY: &str = "https://win.pdl.wtf/RING.HTM";
pub const HTML_LIMIT: usize = 32 * 1024;
pub const IMAGE_LIMIT: usize = 64 * 1024;
pub const TOTAL_LIMIT: usize = 128 * 1024;
pub const IMAGE_COUNT: usize = 32;
const BUTTON: (u32, u32) = (88, 31);
/// The narrowest content area Navigator lays a page out in.
const NARROW: i32 = 450;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub id: String,
    pub title: String,
    pub url: String,
    pub owner: String,
    pub description: String,
    /// An 88 by 31 GIF: a bundled file name or an HTTPS address.
    #[serde(default)]
    pub button: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Previous,
    Next,
    Random,
}

fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// One address per page: no query or fragment, and `/` is INDEX.HTM.
fn canonical(url: &Url) -> Url {
    let mut url = url.clone();
    url.set_query(None);
    url.set_fragment(None);
    if url.path() == "/" && url.host_str() == Some("win.pdl.wtf") {
        url.set_path("/INDEX.HTM");
    }
    url
}

/// Read and check the registry.
pub fn parse_registry(json: &str) -> Result<Vec<Site>, String> {
    let sites: Vec<Site> = serde_json::from_str(json).map_err(|e| format!("sites.json: {e}"))?;
    if sites.is_empty() {
        return Err("The registry has no sites.".into());
    }
    let (mut ids, mut urls) = (BTreeSet::new(), BTreeSet::new());
    for s in &sites {
        let fail = |what: &str| Err(format!("{}: {what}", s.id));
        if !valid_id(&s.id) {
            return fail("the id uses a to z, 0 to 9 and hyphens, at most 32");
        }
        for (name, value, max) in [
            ("title", &s.title, 48),
            ("owner", &s.owner, 64),
            ("description", &s.description, 100),
        ] {
            if value.trim().is_empty()
                || value.chars().count() > max
                || value.chars().any(char::is_control)
            {
                return fail(&format!("{name} is one line of 1 to {max} characters"));
            }
        }
        let url = match Url::parse(&s.url) {
            Ok(url)
                if url.scheme() == "https"
                    && url.query().is_none()
                    && url.fragment().is_none()
                    && net::address(&s.url).is_ok() =>
            {
                url
            }
            _ => return fail("url is a plain https address"),
        };
        if !ids.insert(s.id.clone()) {
            return fail("this id is already listed");
        }
        if !urls.insert(canonical(&url).to_string()) {
            return fail("this url is already listed");
        }
    }
    Ok(sites)
}

/// The registry compiled into the app.
pub fn bundled() -> Vec<Site> {
    parse_registry(include_str!("../../webring/sites.json")).expect("checked by tests")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Build RING.HTM. Each member link carries `name="ring-<id>"`, which is how
/// Navigator reads a newer list from the network.
pub fn render(sites: &[Site]) -> String {
    let mut rows = String::new();
    for s in sites {
        let button = s.button.as_ref().map_or(String::new(), |src| {
            format!(
                "<IMG SRC=\"{}\" WIDTH=88 HEIGHT=31 ALT=\"[{}]\">",
                escape(src),
                escape(&s.title)
            )
        });
        rows += &format!(
            "<TR><TD WIDTH=100>{button}</TD>\n<TD><B><A NAME=\"ring-{}\" HREF=\"{}\">{}</A></B><BR>{}<BR><FONT SIZE=2>{}</FONT></TD></TR>\n",
            s.id,
            escape(&s.url),
            escape(&s.title),
            escape(&s.description),
            escape(&s.owner),
        );
    }
    format!(
        "<HTML>\n<HEAD><TITLE>PlausibleOS webring</TITLE></HEAD>\n<BODY>\n\
         <CENTER><FONT SIZE=6><B>PlausibleOS webring</B></FONT></CENTER>\n\
         <P>Hand-made pages that load in Janus Navigator. Sites listed: {}.\n\
         <P><A HREF=\"RING.HTM?go=prev\">Previous</A> | <A HREF=\"RING.HTM?go=next\">Next</A> | <A HREF=\"RING.HTM?go=random\">Random</A>\n\
         <HR>\n<TABLE CELLPADDING=4>\n{rows}</TABLE>\n<HR>\n\
         <P>To join, send a pull request. The rules are in <A HREF=\"https://github.com/jcpsimmons/PlausibleOS/blob/master/docs/WEBRING.md\">docs/WEBRING.md</A>.\n\
         <P><A HREF=\"INDEX.HTM\">Back to the card</A>\n</BODY>\n</HTML>\n",
        sites.len()
    )
}

/// Members named by a downloaded directory page. Only https links count.
pub(super) fn members(doc: &Html) -> Vec<Site> {
    let anchors = Selector::parse("a[name][href]").expect("selector");
    let mut found: Vec<Site> = vec![];
    for a in doc.select(&anchors).take(1024) {
        let (Some(id), Some(href)) = (
            a.value().attr("name").and_then(|n| n.strip_prefix("ring-")),
            a.value().attr("href"),
        ) else {
            continue;
        };
        let https = Url::parse(href).is_ok_and(|u| u.scheme() == "https");
        if !valid_id(id) || !https || net::address(href).is_err() {
            continue;
        }
        if found.iter().any(|s| s.id == id) {
            continue;
        }
        found.push(Site {
            id: id.into(),
            title: a.text().collect(),
            url: href.into(),
            owner: String::new(),
            description: String::new(),
            button: None,
        });
    }
    found
}

pub(super) fn contains(sites: &[Site], url: &Url) -> bool {
    position(sites, url).is_some()
}

fn position(sites: &[Site], url: &Url) -> Option<usize> {
    let want = canonical(url);
    sites
        .iter()
        .position(|s| Url::parse(&s.url).is_ok_and(|u| canonical(&u) == want))
}

/// The member one step from `from` (a member id) or from the current page.
/// Off the ring, Next starts at the first site and Previous at the last.
pub(super) fn step(
    sites: &[Site],
    current: &Url,
    from: Option<&str>,
    step: Step,
    seed: u64,
) -> Option<Url> {
    let n = sites.len();
    if n == 0 {
        return None;
    }
    let at = from
        .and_then(|id| sites.iter().position(|s| s.id == id))
        .or_else(|| position(sites, current));
    let index = match (step, at) {
        (Step::Next, Some(i)) => (i + 1) % n,
        (Step::Next, None) => 0,
        (Step::Previous, Some(i)) => (i + n - 1) % n,
        (Step::Previous, None) => n - 1,
        // Skip over the current site so Random always moves.
        (Step::Random, Some(i)) if n > 1 => (i + 1 + (seed % (n as u64 - 1)) as usize) % n,
        (Step::Random, _) => (seed % n as u64) as usize,
    };
    Url::parse(&sites[index].url).ok()
}

#[derive(Debug, Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}
impl Report {
    pub fn passed(&self) -> bool {
        self.errors.is_empty()
    }
    fn error(&mut self, text: impl Into<String>) {
        self.errors.push(text.into())
    }
    fn warn(&mut self, text: impl Into<String>) {
        self.warnings.push(text.into())
    }
}

const BROKEN: &[&str] = &[
    "script", "noscript", "iframe", "frame", "frameset", "object", "embed", "applet", "svg",
    "canvas", "video", "audio", "template", "select", "button",
];

/// Check one page against the ring rules. `picture` returns the bytes of an
/// image the page names, or None when they are not available.
pub fn validate(url: &Url, html: &str, picture: &dyn Fn(&Url) -> Option<Vec<u8>>) -> Report {
    let mut report = Report::default();
    if html.len() > HTML_LIMIT {
        report.error(format!(
            "The HTML is {} bytes. The limit is {HTML_LIMIT}.",
            html.len()
        ));
        return report;
    }
    let parsed = parse::document(html, None);
    let doc = &parsed.html;
    let (mut images, mut ring_link) = (BTreeSet::new(), false);
    let (mut broken, mut unknown) = (BTreeSet::new(), BTreeSet::new());
    for el in doc.root_element().descendent_elements() {
        let e = el.value();
        let tag = e.name();
        if BROKEN.contains(&tag) {
            broken.insert(tag.to_owned());
        } else if page::support(tag).is_none() && !matches!(tag, "tbody" | "thead" | "tfoot") {
            unknown.insert(tag.to_owned());
        }
        for (name, value) in e.attrs() {
            if name.starts_with("on") {
                report.error(format!("<{tag} {name}> needs JavaScript."));
            }
            if value
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("javascript:")
            {
                report.error(format!("<{tag}> has a javascript: address."));
            }
        }
        match tag {
            "a" => {
                ring_link |= e
                    .attr("href")
                    .and_then(|h| url.join(h).ok())
                    .is_some_and(|u| canonical(&u).as_str() == DIRECTORY);
            }
            "img" => {
                if e.attr("alt").is_none() {
                    report.error("Every <img> needs alt text.");
                }
                if let Some(u) = e.attr("src").and_then(|s| url.join(s).ok()) {
                    images.insert(u.to_string());
                }
            }
            "form"
                if e.attr("method")
                    .is_some_and(|m| !m.eq_ignore_ascii_case("get")) =>
            {
                report.error("Forms must use method=get.");
            }
            "input"
                if !matches!(
                    e.attr("type")
                        .unwrap_or("text")
                        .to_ascii_lowercase()
                        .as_str(),
                    "text" | "hidden" | "submit"
                ) =>
            {
                report.warn("Navigator skips this input type. Use text, hidden or submit.");
            }
            "style" => report.warn("Navigator ignores style sheets."),
            _ => {}
        }
    }
    for tag in broken {
        report.error(format!("<{tag}> does not work in Navigator."));
    }
    for tag in unknown {
        report.warn(format!("<{tag}> is ignored. Its words still show."));
    }

    if images.len() > IMAGE_COUNT {
        report.error(format!("The page has more than {IMAGE_COUNT} pictures."));
    }
    let mut total = html.len();
    for src in images.iter().take(IMAGE_COUNT) {
        let u = Url::parse(src).expect("joined above");
        let Some(bytes) = picture(&u) else {
            report.warn(format!("Picture not checked: {src}"));
            continue;
        };
        total += bytes.len();
        if bytes.len() > IMAGE_LIMIT {
            report.error(format!("Picture over {IMAGE_LIMIT} bytes: {src}"));
        } else if assets::decode(&bytes).is_none() {
            report.error(format!("Not a readable GIF, BMP or PNG: {src}"));
        }
    }
    if total > TOTAL_LIMIT {
        report.error(format!(
            "The page and pictures are {total} bytes. The limit is {TOTAL_LIMIT}."
        ));
    }

    let laid = page::Page::layout(url, &parsed, NARROW, &page::Images::new());
    if laid.title.is_empty() {
        report.error("The page needs a <title>.");
    }
    if laid.is_blank() {
        report.error("Nothing shows without JavaScript.");
    }
    if laid.truncated {
        report.error("The page is nested or long enough that Navigator cuts it off.");
    }
    if canonical(url).as_str() != DIRECTORY && !ring_link {
        report.error(format!("Link to the ring directory: {DIRECTORY}"));
    }
    report
}

/// A button has to be an 88 by 31 GIF.
pub fn check_button(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > IMAGE_LIMIT {
        return Err(format!("The button is over {IMAGE_LIMIT} bytes."));
    }
    let gif = matches!(image::guess_format(bytes), Ok(image::ImageFormat::Gif));
    match assets::decode(bytes) {
        Some(c) if gif && (c.w as u32, c.h as u32) == BUTTON => Ok(()),
        _ => Err("The button must be an 88 by 31 GIF.".into()),
    }
}

/// A bundled page and its bundled pictures, for offline checks.
pub fn saved_page(url: &Url) -> Option<&'static str> {
    assets::local(url)
}
pub fn saved_picture(url: &Url) -> Option<&'static [u8]> {
    assets::picture_bytes(url)
}

/// Download a page or picture with the same client Navigator uses. The
/// webring checker calls these. A browser tab cannot wait for an answer.
#[cfg(not(target_family = "wasm"))]
pub fn download_page(url: &Url) -> Result<(Url, String), String> {
    net::fetch(url, &AtomicBool::new(false), false).map(|page| (page.url, page.html))
}
#[cfg(not(target_family = "wasm"))]
pub fn download_picture(url: &Url) -> Result<Vec<u8>, String> {
    net::fetch_image(url, &AtomicBool::new(false), IMAGE_LIMIT + 1, true)
}

/// The supported-tags table in docs/WEBRING.md.
pub fn tag_table() -> String {
    let mut out = String::from("| Tags | In Navigator | Notes |\n|---|---|---|\n");
    for (tags, support, note) in page::TAGS {
        let tags: Vec<_> = tags.split(' ').map(|t| format!("`{t}`")).collect();
        let support = match support {
            Support::Shown => "Works",
            Support::Plain => "Words only",
            Support::Hidden => "Hidden",
        };
        out += &format!("| {} | {support} | {note} |\n", tags.join(" "));
    }
    out
}
