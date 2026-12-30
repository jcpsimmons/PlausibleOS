//! Reader for the immutable data emitted by pack.rs. A pack folder can supply
//! this file, so a short or inconsistent library is an error and not a panic.
//! Bitmap contents remain in the static slice.
use super::model::*;

pub(crate) struct Library {
    pub books: Vec<Book>,
    pub images: Vec<(String, &'static [u8])>,
}

static ZERO: [u8; 65536] = [0; 65536];

impl Library {
    pub(crate) fn parse(bytes: &'static [u8]) -> Result<Self, String> {
        let mut r = Reader {
            rest: bytes.strip_prefix(MAGIC).ok_or("not a Help library")?,
            damaged: false,
        };
        let books = r.list(Reader::book);
        let images = r.list(|r| (r.string(), r.bytes()));
        if r.damaged || !r.rest.is_empty() {
            return Err("damaged Help library".into());
        }
        Ok(Self { books, images })
    }
}

struct Reader {
    rest: &'static [u8],
    damaged: bool,
}
impl Reader {
    // After damage every count reads as zero, so parsing ends promptly.
    fn take(&mut self, len: usize) -> &'static [u8] {
        if self.damaged || len > self.rest.len() {
            self.damaged = true;
            return &ZERO[..len];
        }
        let (part, rest) = self.rest.split_at(len);
        self.rest = rest;
        part
    }
    fn count(&mut self) -> usize {
        u16::from_le_bytes(self.take(2).try_into().unwrap()) as usize
    }
    fn px(&mut self) -> i32 {
        i16::from_le_bytes(self.take(2).try_into().unwrap()) as i32
    }
    fn bytes(&mut self) -> &'static [u8] {
        let n = self.count();
        self.take(n)
    }
    fn string(&mut self) -> String {
        std::str::from_utf8(self.bytes())
            .inspect_err(|_| self.damaged = true)
            .unwrap_or_default()
            .to_owned()
    }
    fn list<T>(&mut self, read: impl Fn(&mut Self) -> T) -> Vec<T> {
        (0..self.count()).map(|_| read(self)).collect()
    }
    fn book(&mut self) -> Book {
        Book {
            id: self.string(),
            title: self.string(),
            contents: self.count(),
            topics: self.list(Self::topic),
        }
    }
    fn topic(&mut self) -> Topic {
        Topic {
            id: self.string(),
            title: self.string(),
            keywords: self.list(Self::string),
            paragraphs: self.list(Self::paragraph),
        }
    }
    fn paragraph(&mut self) -> Paragraph {
        Paragraph {
            left: self.px(),
            right: self.px(),
            first: self.px(),
            before: self.px(),
            after: self.px(),
            rule: self.take(1)[0] != 0,
            tabs: self.list(Self::px),
            runs: self.list(Self::run),
        }
    }
    fn run(&mut self) -> Run {
        let flags = self.take(1)[0];
        Run {
            text: self.string(),
            bold: flags & BOLD != 0,
            italic: flags & ITALIC != 0,
            large: flags & LARGE != 0,
            small: flags & SMALL != 0,
            bitmap: (flags & BMP != 0).then(|| self.string()),
            link: (flags & LINK != 0).then(|| Target {
                book: self.string(),
                topic: self.count(),
                popup: flags & POPUP != 0,
            }),
        }
    }
}
