//! Embedded WinHelp project library. Regenerate with topics/pack.rs.
use crate::api::Kind;
use std::sync::LazyLock;
mod model;
mod read;
#[cfg(test)]
mod rtf;
pub use model::{Book, Paragraph, Run, Target, Topic};
static HELP: LazyLock<read::Library> = LazyLock::new(read::Library::embedded);

pub fn books() -> &'static [Book] {
    &HELP.books
}
pub fn bitmap(stem: &str) -> Option<&'static [u8]> {
    HELP.images
        .iter()
        .find(|(name, _)| name == stem)
        .map(|(_, bytes)| *bytes)
}
pub fn book(id: &str) -> Option<&'static Book> {
    let games = crate::games::Game::ALL.iter().map(|g| (g.info().help)());
    books()
        .iter()
        .chain(games)
        .find(|b| b.id.eq_ignore_ascii_case(id))
}
pub fn for_kind(kind: Kind) -> &'static Book {
    if let Kind::Game(game) = kind {
        return (game.info().help)();
    }
    book(match kind {
        Kind::Manager => "progman",
        Kind::Notepad => "notepad",
        Kind::Paint => "pbrush",
        Kind::Calc => "calc",
        Kind::Files => "winfile",
        Kind::Control => "control",
        Kind::Clipboard => "clipbrd",
        Kind::Charmap => "charmap",
        Kind::Write => "write",
        Kind::Calendar => "calendar",
        Kind::Print => "printman",
        Kind::Setup => "setup",
        Kind::Pif => "pifedit",
        Kind::Terminal => "terminal",
        Kind::Recorder => "recorder",
        Kind::Cardfile => "cardfile",
        Kind::Packager => "packager",
        Kind::MediaPlayer => "mplayer",
        Kind::SoundRecorder => "soundrec",
        _ => "winhelp",
    })
    .expect("bundled help project")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_library_resolves() {
        let mut count = 0;
        let mut keywords = 0;
        let mut images = 0;
        let mut links = 0;
        for b in books() {
            assert_eq!(book(&b.id).unwrap().title, b.title);
            assert!(b.contents < b.topics.len());
            for topic in &b.topics {
                count += 1;
                assert!(!topic.title.is_empty() && !topic.paragraphs.is_empty());
                keywords += topic.keywords.len();
                for run in topic.paragraphs.iter().flat_map(|p| &p.runs) {
                    if let Some(stem) = &run.bitmap {
                        let data = bitmap(stem).expect("embedded bitmap");
                        assert!(data.starts_with(b"BM"));
                        images += 1;
                    }
                    if let Some(t) = &run.link {
                        assert!(t.topic < book(&t.book).unwrap().topics.len());
                        links += 1;
                    }
                    assert!(!run.text.contains("\\footnote"));
                }
            }
        }
        assert_eq!(
            (books().len(), count, keywords, images, links),
            (21, 1158, 1027, 948, 2142)
        );
    }

    #[test]
    fn notepad_contents_and_search() {
        let np = for_kind(Kind::Notepad);
        let contents = &np.topics[np.contents];
        assert_eq!(contents.id, "hlpidx_idx_np");
        let p = &contents.paragraphs[0];
        assert_eq!((p.left, p.right, p.before, p.after), (8, 12, 18, 8));
        assert!(p.runs[0].bold && p.runs[0].large);
        let find = |s: &str| {
            contents
                .paragraphs
                .iter()
                .flat_map(|p| &p.runs)
                .find(|r| r.text == s)
                .unwrap()
                .link
                .as_ref()
                .unwrap()
        };
        let popup = find("text files");
        assert!(popup.popup);
        assert_eq!(
            book(&popup.book).unwrap().topics[popup.topic].title,
            "text file"
        );
        let jump = find("Add the Time and Date to Documents");
        assert!(!jump.popup);
        assert_eq!(np.topics[jump.topic].id, "atdf_how_np");
        assert_eq!(np.topics[jump.topic].keywords.len(), 3);
    }

    #[test]
    fn respect_nonfirst_contents_and_fallbacks() {
        let setup = for_kind(Kind::Setup);
        assert_ne!(setup.contents, 0);
        assert_eq!(setup.topics[setup.contents].id, "maintain_index");
        assert_eq!(for_kind(Kind::Clock).id, "winhelp");
        assert_eq!(book("GLOSSARY").unwrap().contents, 0);
        assert!(book("unknown.hlp").is_none());
    }
}
