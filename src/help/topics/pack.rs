//! Build from the supplied WIN31/HELP projects, at the repository root:
//!
//! rustc --edition=2024 src/help/topics/pack.rs -o /tmp/pack-help
//! /tmp/pack-help /path/to/WIN31/HELP assets/classic/help/topics.bin
//!
//! Only the allowlisted HPJ projects, their single RTF, and referenced BMP
//! resources are read. The result contains text, style attributes, original
//! inline bitmaps and resolved internal links. It has no executable commands.
mod model;
mod rtf;
use model::*;
use std::{collections::BTreeSet, env, fs, path::Path};

const PROJECTS: &[&str] = &[
    "CALC", "CALENDAR", "CARDFILE", "CHARMAP", "CLIPBRD", "CONTROL", "GLOSSARY", "MPLAYER",
    "NOTEPAD", "PACKAGER", "PBRUSH", "PIFEDIT", "PRINTMAN", "PROGMAN", "RECORDER", "SETUP",
    "SOUNDREC", "TERMINAL", "WINFILE", "WINHELP", "WRITE",
];

struct Project {
    id: String,
    title: String,
    contents: Option<String>,
    rtf: String,
}

fn project(root: &Path, name: &str) -> Project {
    let dir = root.join(name);
    let hpj = fs::read_to_string(dir.join(format!("{name}.HPJ"))).unwrap();
    let mut section = "";
    let mut title = None;
    let mut contents = None;
    let mut files = vec![];
    for line in hpj.lines().map(str::trim) {
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') {
            section = line;
        } else if section.eq_ignore_ascii_case("[options]") {
            if let Some((key, value)) = line.split_once('=') {
                match key.trim().to_ascii_uppercase().as_str() {
                    "TITLE" => title = Some(value.trim().to_owned()),
                    "CONTENTS" => contents = Some(value.trim().to_ascii_lowercase()),
                    _ => {}
                }
            }
        } else if section.eq_ignore_ascii_case("[files]") {
            files.push(line.to_ascii_uppercase());
        }
        // Ignore [config], [windows], [map], [alias], etc. The native viewer
        // links by context name and has no macro or Win16 message interpreter.
    }
    assert_eq!(files, [format!("{name}.RTF")]);
    Project {
        id: name.to_ascii_lowercase(),
        title: title.unwrap(),
        contents,
        rtf: fs::read_to_string(dir.join(&files[0])).unwrap(),
    }
}

fn compile(projects: &[Project]) -> Vec<Book> {
    // Collect context names before resolving any forward and glossary links.
    let mut ids = rtf::Contexts::new();
    let pages: Vec<_> = projects
        .iter()
        .map(|p| {
            let pages = rtf::pages(&p.rtf);
            for (index, (topic, _)) in pages.iter().enumerate() {
                let key = (p.id.clone(), topic.id.to_ascii_lowercase());
                assert!(
                    ids.insert(key, index).is_none(),
                    "duplicate context in {}",
                    p.id
                );
            }
            pages
        })
        .collect();
    projects
        .iter()
        .zip(pages)
        .map(|(p, pages)| {
            let topics: Vec<_> = pages
                .into_iter()
                .map(|(mut topic, src)| {
                    topic.paragraphs = rtf::paragraphs(src, &p.id, &ids);
                    // Popup definitions often have only a bold heading, no $ note.
                    if topic.title.is_empty() {
                        topic.title = topic.paragraphs[0]
                            .runs
                            .iter()
                            .map(|r| r.text.as_str())
                            .collect::<String>()
                            .trim()
                            .to_owned();
                    }
                    assert!(!topic.title.is_empty(), "empty title in {}", topic.id);
                    topic
                })
                .collect();
            let contents = p
                .contents
                .as_ref()
                .map_or(0, |id| ids[&(p.id.clone(), id.clone())]);
            Book {
                id: p.id.clone(),
                title: p.title.clone(),
                contents,
                topics,
            }
        })
        .collect()
}

/// Little-endian words for counts, byte lengths, link indices and signed
/// measurements. Bitmap references share one embedded copy per resource.
#[derive(Default)]
struct Writer(Vec<u8>);
impl Writer {
    fn count(&mut self, n: usize) {
        self.0.extend(u16::try_from(n).unwrap().to_le_bytes());
    }
    fn px(&mut self, n: i32) {
        self.0.extend(i16::try_from(n).unwrap().to_le_bytes());
    }
    fn bytes(&mut self, bytes: &[u8]) {
        self.count(bytes.len());
        self.0.extend(bytes);
    }
    fn string(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn run(&mut self, r: &Run) {
        let mut flags = 0;
        if r.bold {
            flags |= BOLD;
        }
        if r.italic {
            flags |= ITALIC;
        }
        if r.large {
            flags |= LARGE;
        }
        if r.small {
            flags |= SMALL;
        }
        if r.bitmap.is_some() {
            flags |= BMP;
        }
        if let Some(link) = &r.link {
            flags |= LINK;
            if link.popup {
                flags |= POPUP;
            }
        }
        self.0.push(flags);
        self.string(&r.text);
        if let Some(b) = &r.bitmap {
            self.string(b);
        }
        if let Some(link) = &r.link {
            self.string(&link.book);
            self.count(link.topic);
        }
    }
    fn book(&mut self, b: &Book) {
        self.string(&b.id);
        self.string(&b.title);
        self.count(b.contents);
        self.count(b.topics.len());
        for t in &b.topics {
            self.string(&t.id);
            self.string(&t.title);
            self.count(t.keywords.len());
            for k in &t.keywords {
                self.string(k);
            }
            self.count(t.paragraphs.len());
            for p in &t.paragraphs {
                for n in [p.left, p.right, p.first, p.before, p.after] {
                    self.px(n);
                }
                self.0.push(u8::from(p.rule));
                self.count(p.tabs.len());
                for n in &p.tabs {
                    self.px(*n);
                }
                self.count(p.runs.len());
                for r in &p.runs {
                    self.run(r);
                }
            }
        }
    }
}

fn main() {
    let args: Vec<_> = env::args_os().collect();
    assert_eq!(args.len(), 3, "usage: pack-help PATH_TO_WIN31_HELP OUTPUT");
    let root = Path::new(&args[1]);
    let projects: Vec<_> = PROJECTS.iter().map(|name| project(root, name)).collect();
    let books = compile(&projects);
    let mut out = Writer::default();
    out.0.extend(MAGIC);
    out.count(books.len());
    for b in &books {
        out.book(b);
    }
    let topics = books.iter().flat_map(|b| &b.topics);
    let runs = topics
        .clone()
        .flat_map(|t| &t.paragraphs)
        .flat_map(|p| &p.runs);
    let images: BTreeSet<_> = runs.clone().filter_map(|r| r.bitmap.as_deref()).collect();
    out.count(images.len());
    for stem in &images {
        let path = root
            .join("BMP")
            .join(format!("{}.BMP", stem.to_ascii_uppercase()));
        let data = fs::read(path).unwrap();
        assert!(data.starts_with(b"BM"));
        out.string(stem);
        out.bytes(&data);
    }
    fs::write(&args[2], &out.0).unwrap();
    println!(
        "{} books, {} topics, {} keywords, {} linked runs, {} bitmaps, {} bytes",
        books.len(),
        topics.clone().count(),
        topics.flat_map(|t| &t.keywords).count(),
        runs.filter(|r| r.link.is_some()).count(),
        images.len(),
        out.0.len()
    );
}
