//! JPAGE.C: flow text into lines, arrange cells in rows and retain placed
//! items for painting and link hit-testing. HTML5 tokenization replaces the
//! original segment scanner. The rasterizer never executes page scripts.
use super::{parse::Document, *};
use scraper::ElementRef;
use std::collections::HashMap;

/// What Navigator does with a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Support {
    /// The tag changes how the page looks or behaves.
    Shown,
    /// The words appear. The tag itself does nothing.
    Plain,
    /// The tag and everything inside it is skipped.
    Hidden,
}

/// The parser skips tags from this table, and docs/WEBRING.md is generated
/// from it. A tag missing here is treated as Plain.
pub(super) const TAGS: &[(&str, Support, &str)] = &[
    ("title", Support::Shown, "Window title"),
    ("a", Support::Shown, "`href` links, http and https"),
    ("p br", Support::Shown, "Paragraphs and line breaks"),
    ("hr", Support::Shown, "Horizontal rule"),
    ("h1 h2 h3 h4 h5 h6", Support::Shown, "Times headings"),
    ("b strong", Support::Shown, "Bold"),
    (
        "font",
        Support::Shown,
        "`size` 1 to 7. `color` and `face` are ignored",
    ),
    (
        "code pre",
        Support::Shown,
        "Fixed font. `pre` keeps spaces and lines",
    ),
    ("center", Support::Shown, "Centered content"),
    (
        "ul ol li",
        Support::Shown,
        "Bulleted `ul` and numbered `ol` lists",
    ),
    (
        "dl dt dd blockquote address div",
        Support::Shown,
        "Block breaks, no indent",
    ),
    (
        "table caption tr td th",
        Support::Shown,
        "`width`, `cellpadding`, `align`, `valign`. No borders or spans",
    ),
    (
        "img",
        Support::Shown,
        "GIF, BMP and PNG at natural size, `alt` text otherwise",
    ),
    (
        "form input textarea",
        Support::Shown,
        "GET forms: text, hidden and submit. `textarea` is one line",
    ),
    (
        "html head body meta i em u tt small big span",
        Support::Plain,
        "Words only. Body colors are ignored",
    ),
    (
        "head style script noscript template svg iframe object",
        Support::Hidden,
        "Skipped with their contents",
    ),
    (
        "select button canvas video audio",
        Support::Hidden,
        "Skipped with their contents",
    ),
];

pub(super) fn support(tag: &str) -> Option<Support> {
    // `head` appears twice so that a title is found while its text stays hidden.
    TAGS.iter()
        .rev()
        .find(|row| row.0.split(' ').any(|t| t == tag))
        .map(|row| row.1)
}

pub(super) type Images = HashMap<String, Arc<Canvas>>;

#[derive(Default)]
pub(super) struct Page {
    pub title: String,
    pub height: i32,
    /// The page hit a nesting, size or item limit and lost content.
    pub truncated: bool,
    pub inputs: Vec<Control>,
    forms: Vec<Url>,
    items: Vec<ItemBox>,
    links: Vec<Url>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entry {
    Text,
    Hidden,
    Submit,
}
pub(super) struct Control {
    form: usize,
    pub kind: Entry,
    pub name: String,
    pub value: String,
    pub max: usize,
}
enum Ink {
    Text(String, Font),
    Image(Arc<Canvas>),
    Rule,
    Field(usize),
    Button(usize),
}
struct ItemBox {
    rect: Rect,
    ink: Ink,
    link: Option<usize>,
}
#[derive(Clone, Copy)]
struct Style {
    font: Font,
    link: Option<usize>,
    center: bool,
    pre: bool,
    form: Option<usize>,
}
struct Flow {
    x: i32,
    y: i32,
    width: i32,
    used: i32,
    high: i32,
    first: usize,
}
impl Flow {
    fn new(x: i32, y: i32, width: i32) -> Self {
        Self {
            x,
            y,
            width,
            used: 0,
            high: 0,
            first: 0,
        }
    }
    fn flush(&mut self, page: &mut Page, center: bool) {
        if self.high == 0 {
            return;
        }
        for item in &mut page.items[self.first..] {
            if center {
                item.rect.x += (self.width - self.used).max(0) / 2;
            }
            item.rect.y += (self.high - item.rect.h) / 2;
        }
        self.y += self.high + 1;
        self.high = 0;
        self.used = 0;
    }
    fn add(&mut self, p: &mut Page, s: Style, w: i32, h: i32, ink: Ink) {
        let gap = if self.used == 0 || s.pre {
            0
        } else {
            s.font.advance(' ')
        };
        if self.used + w + gap > self.width {
            self.flush(p, s.center);
        }
        if self.used == 0 {
            self.first = p.items.len();
        } else {
            self.used += gap;
        }
        p.items.push(ItemBox {
            ink,
            link: s.link,
            rect: Rect::new(self.x + self.used, self.y, w, h),
        });
        self.used += w;
        self.high = self.high.max(h);
    }
    /// Preformatted text keeps its spaces and line endings.
    fn verbatim(&mut self, p: &mut Page, s: Style, text: &str) {
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                if self.high == 0 {
                    self.y += s.font.height();
                }
                self.flush(p, s.center);
            }
            let line = line.trim_end_matches('\r').replace('\t', "    ");
            let (mut start, mut w) = (0, 0);
            for (at, ch) in line.char_indices() {
                let advance = s.font.advance(ch);
                if w > 0 && self.used + w + advance > self.width {
                    if p.items.len() >= 8192 {
                        return;
                    }
                    let part = Ink::Text(line[start..at].into(), s.font);
                    self.add(p, s, w, s.font.height(), part);
                    self.flush(p, s.center);
                    (start, w) = (at, 0);
                }
                w += advance;
            }
            if w > 0 && p.items.len() < 8192 {
                let part = Ink::Text(line[start..].into(), s.font);
                self.add(p, s, w, s.font.height(), part);
            }
        }
    }
    fn words(&mut self, p: &mut Page, s: Style, text: &str) {
        for word in text.split_whitespace() {
            if p.items.len() >= 8192 {
                break;
            }
            let mut start = 0;
            let mut w = 0;
            for (i, ch) in word.char_indices() {
                let advance = s.font.advance(ch);
                if w > 0 && w + advance > self.width {
                    self.add(
                        p,
                        s,
                        w,
                        s.font.height(),
                        Ink::Text(word[start..i].into(), s.font),
                    );
                    start = i;
                    w = 0;
                }
                w += advance;
            }
            self.add(
                p,
                s,
                w,
                s.font.height(),
                Ink::Text(word[start..].into(), s.font),
            );
        }
    }
}
struct Reader<'a> {
    base: &'a Url,
    images: &'a Images,
    page: Page,
    budget: usize,
    lists: Vec<Option<usize>>,
}
impl Reader<'_> {
    fn children(&mut self, el: ElementRef<'_>, f: &mut Flow, s: Style, depth: usize) {
        if depth >= 48 {
            self.page.truncated |= el.has_children();
            return;
        }
        for child in el.children() {
            if self.budget == 0 || self.page.items.len() >= 8192 {
                self.page.truncated = true;
                return;
            }
            self.budget -= 1;
            if let Some(text) = child.value().as_text() {
                if s.pre {
                    f.verbatim(&mut self.page, s, text);
                } else {
                    f.words(&mut self.page, s, text);
                }
                continue;
            }
            let Some(e) = ElementRef::wrap(child) else {
                continue;
            };
            let tag = e.value().name();
            let mut style = s;
            let block = matches!(
                tag,
                "br" | "p"
                    | "li"
                    | "pre"
                    | "div"
                    | "section"
                    | "article"
                    | "main"
                    | "hr"
                    | "center"
                    | "table"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "ul"
                    | "ol"
                    | "dl"
                    | "dt"
                    | "dd"
                    | "blockquote"
                    | "address"
                    | "form"
            );
            if block {
                f.flush(&mut self.page, s.center);
            }
            if support(tag) == Some(Support::Hidden) {
                continue;
            }
            match tag {
                "p" => f.y += 8,
                "form" => {
                    let get = e
                        .attr("method")
                        .is_none_or(|m| m.eq_ignore_ascii_case("get"));
                    let action = match e.attr("action") {
                        Some(a) if !a.is_empty() => self.base.join(a).ok(),
                        _ => Some(self.base.clone()),
                    };
                    style.form = None;
                    if let Some(action) = action.filter(|_| get && self.page.forms.len() < 16) {
                        style.form = Some(self.page.forms.len());
                        self.page.forms.push(action);
                    }
                }
                "input" | "textarea" => {
                    self.control(e, f, s);
                    continue;
                }
                "br" => continue,
                "hr" => {
                    f.y += 6;
                    f.add(&mut self.page, s, f.width, 2, Ink::Rule);
                }
                "ul" | "ol" => {
                    let start = (tag == "ol").then(|| {
                        e.attr("start")
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(1)
                            .clamp(1, 9999)
                    });
                    self.lists.push(start);
                    self.children(e, f, style, depth + 1);
                    self.lists.pop();
                    f.flush(&mut self.page, style.center);
                    continue;
                }
                "li" => match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let marker = format!("{n}.");
                        *n = n.saturating_add(1);
                        f.words(&mut self.page, s, &marker);
                    }
                    _ => f.words(&mut self.page, s, "•"),
                },
                "center" => style.center = true,
                "a" => {
                    if let Some(u) = e
                        .attr("href")
                        .filter(|raw| raw.len() <= 2048)
                        .and_then(|raw| self.base.join(raw).ok())
                        .filter(|u| u.as_str().len() <= 2048)
                    {
                        style.link = Some(self.page.links.len());
                        self.page.links.push(u);
                    }
                }
                "code" => style.font = Font::Fixed,
                "pre" => (style.font, style.pre) = (Font::Fixed, true),
                "h1" => style.font = Font::Times29,
                "h2" | "h3" | "h4" | "h5" | "h6" => style.font = Font::Times21,
                "b" | "strong" if style.font == Font::Times15 => style.font = Font::Arial15Bold,
                "font" => {
                    style.font = match e.attr("size") {
                        Some("1" | "2") => Font::Times13,
                        Some("4" | "5") => Font::Times21,
                        Some("6" | "7") => Font::Times29,
                        _ => s.font,
                    }
                }
                "img" => {
                    if let Some(image) = e
                        .attr("src")
                        .and_then(|src| self.base.join(src).ok())
                        .and_then(|u| {
                            super::assets::picture(&u)
                                .or_else(|| self.images.get(u.as_str()).cloned())
                        })
                    {
                        f.add(&mut self.page, s, image.w, image.h, Ink::Image(image));
                    } else if let Some(alt) = e.attr("alt") {
                        f.words(&mut self.page, s, alt);
                    }
                    continue;
                }
                "table" if depth < 24 => {
                    self.table(e, f, s, depth);
                    continue;
                }
                _ => {}
            }
            self.children(e, f, style, depth + 1);
            if block {
                f.flush(&mut self.page, style.center);
            }
        }
    }
    fn control(&mut self, e: ElementRef<'_>, f: &mut Flow, s: Style) {
        let Some(form) = s.form else {
            return;
        };
        if self.page.inputs.len() >= 64 {
            self.page.truncated = true;
            return;
        }
        let area = e.value().name() == "textarea";
        let kind = e.attr("type").unwrap_or("text").to_ascii_lowercase();
        let kind = match kind.as_str() {
            _ if area => Entry::Text,
            "text" => Entry::Text,
            "hidden" => Entry::Hidden,
            "submit" => Entry::Submit,
            _ => return,
        };
        let max = e
            .attr("maxlength")
            .and_then(|n| n.parse().ok())
            .unwrap_or(256)
            .clamp(1, 1024);
        let value = if area {
            e.text().collect::<String>().trim().to_owned()
        } else {
            e.attr("value").unwrap_or_default().to_owned()
        };
        let index = self.page.inputs.len();
        self.page.inputs.push(Control {
            form,
            kind,
            name: e.attr("name").unwrap_or_default().to_owned(),
            value: value.chars().take(max).collect(),
            max,
        });
        match kind {
            Entry::Hidden => {}
            Entry::Text => {
                let chars = e
                    .attr(if area { "cols" } else { "size" })
                    .and_then(|n| n.parse::<i32>().ok())
                    .unwrap_or(20)
                    .clamp(2, 80);
                let w = (chars * 7 + 8).min(f.width);
                f.add(&mut self.page, s, w, 22, Ink::Field(index));
            }
            Entry::Submit => {
                let label = button_label(&self.page.inputs[index]);
                let w = (Font::Normal.width(label) + 24).clamp(60, f.width.max(60));
                f.add(&mut self.page, s, w, 24, Ink::Button(index));
            }
        }
    }
    fn table(&mut self, e: ElementRef<'_>, f: &mut Flow, s: Style, depth: usize) {
        let pad = e
            .attr("cellpadding")
            .and_then(|n| n.parse::<i32>().ok())
            .unwrap_or(2)
            .clamp(0, 10);
        let width = e
            .attr("width")
            .and_then(|w| w.parse::<i32>().ok())
            .unwrap_or(f.width)
            .clamp(1, f.width);
        let left = f.x + if s.center { (f.width - width) / 2 } else { 0 };
        for body in e.child_elements() {
            if body.value().name() == "caption" {
                let mut caption = Flow::new(left, f.y, width);
                self.children(body, &mut caption, Style { center: true, ..s }, depth + 1);
                caption.flush(&mut self.page, true);
                f.y = caption.y;
                continue;
            }
            for tr in body.child_elements().filter(|n| n.value().name() == "tr") {
                if self.budget == 0 {
                    self.page.truncated = true;
                    return;
                }
                self.budget -= 1;
                let cells: Vec<_> = tr.child_elements().take(12).collect();
                if cells.is_empty() {
                    continue;
                }
                let count = cells.len() as i32;
                let mut lengths: Vec<_> = cells
                    .iter()
                    .map(|td| {
                        td.attr("width")
                            .and_then(|v| v.parse::<i32>().ok())
                            .or_else(|| {
                                td.child_elements()
                                    .find(|n| n.value().name() == "img")
                                    .and_then(|n| n.attr("width")?.parse().ok())
                            })
                            .filter(|v| *v > 0 && *v <= 170)
                            .map_or(0, |v| v + 2 * pad)
                    })
                    .collect();
                let fixed = lengths.iter().sum::<i32>();
                let variable = lengths.iter().filter(|w| **w == 0).count() as i32;
                if fixed + variable * 48 > width {
                    lengths.fill(width / count);
                } else {
                    for w in &mut lengths {
                        if *w == 0 {
                            *w = (width - fixed) / variable;
                        }
                    }
                }
                let mut x = left;
                let mut bottom = f.y;
                let mut ranges = vec![];
                for (td, w) in cells.iter().zip(lengths) {
                    let mut cell = Flow::new(x + pad, f.y + pad, (w - 2 * pad).max(1));
                    let start = self.page.items.len();
                    let center = td
                        .attr("align")
                        .is_some_and(|v| v.eq_ignore_ascii_case("center"));
                    self.children(*td, &mut cell, Style { center, ..s }, depth + 1);
                    cell.flush(&mut self.page, center);
                    let end = cell.y + pad;
                    bottom = bottom.max(end);
                    if !td
                        .attr("valign")
                        .is_some_and(|v| v.eq_ignore_ascii_case("top"))
                    {
                        ranges.push((start..self.page.items.len(), end));
                    }
                    x += w;
                }
                for (range, end) in ranges {
                    for item in &mut self.page.items[range] {
                        item.rect.y += (bottom - end) / 2;
                    }
                }
                f.y = bottom;
            }
        }
    }
}
impl Page {
    #[cfg(test)]
    pub fn parse(base: &Url, html: &str, width: i32) -> Self {
        Self::parse_with(base, html, width, &Images::new())
    }
    #[cfg(test)]
    pub fn parse_with(base: &Url, html: &str, width: i32, images: &Images) -> Self {
        Self::layout(base, &parse::document(html, None), width, images)
    }
    /// Lay out a parsed tree. Downloaded pages are parsed once, off the UI.
    pub fn layout(base: &Url, document: &Document, width: i32, images: &Images) -> Self {
        let doc = &document.html;
        let title = doc
            .root_element()
            .descendent_elements()
            .find(|e| e.value().name() == "title")
            .map(|el| {
                el.text()
                    .collect::<String>()
                    .trim()
                    .chars()
                    .take(80)
                    .collect()
            })
            .unwrap_or_default();
        let mut reader = Reader {
            base,
            images,
            page: Page {
                title,
                truncated: document.truncated,
                ..Default::default()
            },
            budget: 16384,
            lists: Vec::new(),
        };
        let mut flow = Flow::new(6, 5, (width - 12).max(1));
        reader.children(
            doc.root_element(),
            &mut flow,
            Style {
                font: Font::Times15,
                link: None,
                center: false,
                pre: false,
                form: None,
            },
            0,
        );
        flow.flush(&mut reader.page, false);
        reader.page.height = flow.y + 6;
        reader.page
    }
    pub fn link(&self, x: i32, y: i32) -> Option<&Url> {
        self.items
            .iter()
            .find(|item| item.link.is_some() && item.rect.contains(x, y))
            .and_then(|it| self.links.get(it.link?))
    }
    /// True when nothing would be painted.
    pub fn is_blank(&self) -> bool {
        self.items.is_empty()
    }
    /// The field or button under a point, with its rectangle.
    pub fn control_at(&self, x: i32, y: i32) -> Option<(usize, Rect)> {
        self.items.iter().find_map(|item| match item.ink {
            Ink::Field(i) | Ink::Button(i) if item.rect.contains(x, y) => Some((i, item.rect)),
            _ => None,
        })
    }
    pub fn control_rect(&self, index: usize) -> Option<Rect> {
        self.items.iter().find_map(|item| match item.ink {
            Ink::Field(i) if i == index => Some(item.rect),
            _ => None,
        })
    }
    /// The first button of the form holding `input`, else the input itself.
    pub fn default_button(&self, input: usize) -> usize {
        let form = self.inputs.get(input).map(|c| c.form);
        self.inputs
            .iter()
            .position(|c| c.kind == Entry::Submit && Some(c.form) == form)
            .unwrap_or(input)
    }
    /// The GET address for the form holding `by`, using the typed values.
    pub fn submission(&self, by: usize, values: &[Field]) -> Option<Url> {
        let form = self.inputs.get(by)?.form;
        let mut url = self.forms.get(form)?.clone();
        url.set_fragment(None);
        url.set_query(None);
        {
            let mut query = url.query_pairs_mut();
            for (i, input) in self.inputs.iter().enumerate() {
                if input.form != form
                    || input.name.is_empty()
                    || (input.kind == Entry::Submit && i != by)
                {
                    continue;
                }
                let value = match input.kind {
                    Entry::Text => values.get(i).map_or(input.value.as_str(), Field::text),
                    _ => &input.value,
                };
                query.append_pair(&input.name, value);
            }
        }
        Some(url)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        c: &mut Canvas,
        r: Rect,
        scroll: i32,
        values: &[Field],
        focus: Option<usize>,
        now: u64,
    ) {
        c.push_clip(r);
        c.fill(r, WHITE);
        for item in &self.items {
            let a = item.rect.offset(r.x, r.y - scroll);
            if a.bottom() <= r.y || a.y >= r.bottom() {
                continue;
            }
            match &item.ink {
                Ink::Text(text, font) => {
                    let color = if item.link.is_some() { 0x0000ff } else { BLACK };
                    c.text(a.x, a.y, text, *font, color);
                    if item.link.is_some() {
                        c.line(a.x, a.bottom() - 1, a.right() - 1, a.bottom() - 1, color);
                    }
                }
                Ink::Image(i) => c.blit(a.x, a.y, i.w, i.h, &i.pixels),
                Ink::Rule => c.fill(a, DARK),
                Ink::Field(i) => {
                    if let Some(field) = values.get(*i) {
                        field.draw(c, a, focus == Some(*i), now);
                    }
                }
                Ink::Button(i) => {
                    c.frame(a, BLACK);
                    c.bevel(a.inset(1), false);
                    let label = button_label(&self.inputs[*i]);
                    let x = a.x + (a.w - Font::Normal.width(label)) / 2;
                    c.text(x, a.y + 5, label, Font::Normal, BLACK);
                }
            }
        }
        if self.items.is_empty() {
            c.text(
                r.x + 10,
                r.y + 10,
                &crate::platform::words::adapt(
                    "No readable HTML. Use File > Open in Mac Browser.".into(),
                ),
                Font::Normal,
                BLACK,
            );
        }
        c.preserve_rgb(r);
        c.pop_clip();
    }
}

fn button_label(input: &Control) -> &str {
    if input.value.is_empty() {
        "Submit"
    } else {
        &input.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_lists_number_items_and_keep_nested_counters_separate() {
        let base = Url::parse("https://example.org/").unwrap();
        let html = "<ol><li>One<ul><li>Sub A</li><li>Sub B</li></ul></li><li>Two</li></ol>";
        let page = Page::parse(&base, html, 400);
        let texts: Vec<&str> = page
            .items
            .iter()
            .filter_map(|item| match &item.ink {
                Ink::Text(t, _) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            ["1.", "One", "•", "Sub", "A", "•", "Sub", "B", "2.", "Two"]
        );
        let row = TAGS.iter().find(|r| r.0 == "ul ol li").unwrap();
        assert!(row.2.contains("numbered"));
    }
}
