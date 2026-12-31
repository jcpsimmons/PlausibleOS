//! CARDFILE/{READ,WRITE,FILE,CARD,INDEX,PICTURE}.C and CARDFILE/README.
//! Keep cards in memory instead of merging edited cards from a temporary DOS file.
use super::*;
use std::ops::Range;
const WIDTH: i32 = 323;
const HEIGHT: i32 = 185;
const LIMIT: usize = 32 * 1024 * 1024;
#[derive(Clone, Default, PartialEq, Debug)]
struct Card {
    reserved: [u8; 6],
    flags: u8,
    title: Vec<u8>,
    // Bitmap dimensions, position in eighths of character cells and the bits.
    bitmap: Vec<u8>,
    body: Vec<u8>,
}
impl Card {
    fn size(&self) -> usize {
        52 + 4 + self.bitmap.len() + encoded_len(&self.body)
    }
    // PICTURE.C PicRead, PicDraw. DDB rows are WORD-aligned, black bits
    // combine with the text using SRCAND. No OLE server is ever invoked.
    fn picture(&self, c: &mut Canvas, r: Rect) {
        if self.bitmap.is_empty() {
            return;
        }
        let mut b = Reader(&self.bitmap);
        let w = i32::from(b.word().unwrap());
        let h = i32::from(b.word().unwrap());
        let x = i32::from(b.word().unwrap() as i16);
        let y = i32::from(b.word().unwrap() as i16) * 15 / 8;
        let stride = ((w + 15) / 16 * 2) as usize;
        for j in 0.max(-y)..h.min(r.h - y) {
            for i in 0.max(-x)..w.min(r.w - x) {
                if b.0[j as usize * stride + i as usize / 8] & (128 >> (i % 8)) == 0 {
                    c.pixel(r.x + x + i, r.y + y + j, BLACK);
                }
            }
        }
    }
}
#[derive(PartialEq, Debug)]
struct Deck {
    max_id: Option<u32>,
    cards: Vec<Card>,
}
impl Default for Deck {
    fn default() -> Self {
        Self {
            // WRITE.C FileHasTextOnly defaults new documents to Win 3.0.
            max_id: None,
            cards: vec![Card::default()],
        }
    }
}
impl Deck {
    fn size(&self) -> usize {
        (if self.max_id.is_some() { 9 } else { 5 })
            + self.cards.iter().map(Card::size).sum::<usize>()
    }
    // READ.C + FILE.C TextRead. Bound each record before dereferencing it,
    // including out-of-order offsets. Refuse opaque OLE instead of losing it.
    fn read(data: &[u8]) -> Result<Self, String> {
        let mut f = Reader(data);
        let max_id = match f.take(3)? {
            b"RRG" => Some(f.dword()?),
            b"MGC" => None,
            _ => return Err("Invalid card file.".into()),
        };
        let count = usize::from(f.word()?);
        if !(1..=32767).contains(&count) {
            return Err("Invalid card count.".into());
        }
        let start = data.len() - f.0.len() + 52 * count;
        let index = f.take(count * 52)?;
        let mut cards = Vec::with_capacity(count);
        let mut offsets = Vec::with_capacity(count + 1);
        for (n, head) in index.chunks_exact(52).enumerate() {
            let mut hd = Reader(head);
            let reserved = hd.take(6)?.try_into().unwrap();
            offsets.push((hd.dword()? as usize, n));
            let flags = hd.take(1)?[0] & !4;
            let title = hd.string(41)?.to_vec();
            cards.push(Card {
                reserved,
                flags,
                title,
                ..Default::default()
            });
        }
        offsets.sort_unstable();
        offsets.push((data.len(), count));
        for pair in offsets.windows(2) {
            let (pos, n) = pair[0];
            if pos < start {
                return Err("Invalid card offset.".into());
            }
            let card = &mut cards[n];
            let mut record = Reader(data.get(pos..pair[1].0).ok_or("Invalid card offset.")?);
            let size = usize::from(record.word()?);
            if size > 0 {
                if max_id.is_some() {
                    return Err("This card contains an OLE object. Only text and Windows 3.0 bitmap cards are supported.".into());
                }
                let bmp = record.take(8 + size)?;
                let mut dims = Reader(bmp);
                let stride = usize::from(dims.word()?).div_ceil(16) * 2;
                if stride * usize::from(dims.word()?) != size {
                    return Err("Invalid card bitmap.".into());
                }
                card.bitmap = bmp.to_vec();
            }
            let n = usize::from(record.word()?);
            if n > 450 {
                return Err("Card text is too long.".into());
            }
            let text = record.take(n)?;
            if text.contains(&0) {
                return Err("Invalid card text.".into());
            }
            card.body = normalized(text);
        }
        Ok(Self { max_id, cards })
    }
    // WRITE.C WriteCardFile: each CARDHEADER is 52 bytes and lfData is
    // absolute. Fill offsets after appending all variable-length bodies.
    fn write(&self) -> Result<Vec<u8>, String> {
        if self.cards.len() > 32767 {
            return Err("Too many cards.".into());
        }
        let mut dst = Vec::new();
        if let Some(max) = self.max_id {
            dst.extend_from_slice(b"RRG");
            dword(&mut dst, max)
        } else {
            dst.extend_from_slice(b"MGC")
        }
        word(&mut dst, self.cards.len() as u16);
        let base = dst.len();
        dst.resize(base + self.cards.len() * 52, 0);
        for (i, card) in self.cards.iter().enumerate() {
            let pos = dst.len() as u32;
            let at = base + i * 52;
            dst[at..at + 6].copy_from_slice(&card.reserved);
            dst[at + 6..at + 10].copy_from_slice(&pos.to_le_bytes());
            dst[at + 10] = card.flags & !4;
            dst[at + 11..at + 11 + card.title.len()].copy_from_slice(&card.title);
            word(&mut dst, card.bitmap.len().saturating_sub(8) as u16);
            dst.extend_from_slice(&card.bitmap);
            let len = encoded_len(&card.body);
            if len > 450 {
                return Err("Card text is too long.".into());
            }
            word(&mut dst, len as u16);
            for &byte in &card.body {
                if byte == b'\n' {
                    dst.push(b'\r')
                }
                dst.push(byte)
            }
            if dst.len() > LIMIT {
                return Err("Card file is too large.".into());
            }
        }
        Ok(dst)
    }
}
fn normalized(text: &[u8]) -> Vec<u8> {
    let mut s = Vec::new();
    for (i, &byte) in text.iter().enumerate() {
        if byte == b'\r' {
            if text.get(i + 1) == Some(&b'\n') {
                continue;
            }
            s.push(b'\n');
        } else {
            s.push(byte)
        }
    }
    s
}
fn encoded_len(body: &[u8]) -> usize {
    body.len() + body.iter().filter(|&&b| b == b'\n').count()
}
// Soft wraps do not modify the serialized text.
fn rows(s: &[u8]) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut i = 0;
    for line in s.split(|&b| b == b'\n') {
        let end = i + line.len();
        while end - i > 40 {
            let n = s[i..i + 40]
                .iter()
                .rposition(|&b| b == b' ')
                .map_or(40, |n| n + 1);
            lines.push(i..i + n);
            i += n;
        }
        lines.push(i..end);
        i = end + 1;
    }
    lines
}

#[derive(Default)]
pub struct Cardfile {
    deck: Deck,
    path: Option<PathBuf>,
    dirty: bool,
    list: bool,
    cur: usize,
    caret: usize,
    anchor: usize,
    drag: bool,
    undo: Option<(Vec<u8>, usize)>,
    restore: Option<Card>,
    prompt: Option<Prompt>,
    query: String,
}
impl Cardfile {
    fn card(&self) -> &Card {
        &self.deck.cards[self.cur]
    }
    fn select(&mut self, index: usize) {
        self.cur = index;
        self.caret = 0;
        self.anchor = 0;
        self.drag = false;
        self.undo = None;
        self.restore = None;
    }
    fn step(&mut self, d: i32) {
        self.select((self.cur as i32 + d).rem_euclid(self.deck.cards.len() as i32) as usize)
    }
    // CARD.C AddCurCard: insert before the first equal or greater index line.
    fn insert(&mut self, card: Card) {
        let index = self
            .deck
            .cards
            .iter()
            .position(|old| card.title <= old.title)
            .unwrap_or(self.deck.cards.len());
        self.deck.cards.insert(index, card);
        self.select(index);
        self.dirty = true
    }
    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
    fn replace(&mut self, data: &[u8]) -> Result<(), String> {
        if data.len() > 450 {
            return Err("Card text is too long.".into());
        }
        let mut body = self.card().body.clone();
        let range = self.selection();
        let next = range.start + data.len();
        body.splice(range, data.iter().copied());
        if encoded_len(&body) > 450 || rows(&body).len() > 11 {
            return Err("The card is full.".into());
        }
        if self.restore.is_none() {
            self.restore = Some(self.card().clone());
        }
        self.undo = Some((
            std::mem::replace(&mut self.deck.cards[self.cur].body, body),
            self.caret,
        ));
        self.caret = next;
        self.anchor = next;
        self.dirty = true;
        Ok(())
    }
    fn search(&mut self, header: bool) -> Result<(), String> {
        let needle = ansi(&self.query)?;
        if needle.is_empty() {
            return Ok(());
        }
        let count = self.deck.cards.len();
        for i in 0..=count {
            let n = (self.cur + i) % count;
            let card = &self.deck.cards[n];
            let hay = if header { &card.title } else { &card.body };
            let start = if i == 0 && !header {
                self.selection().end
            } else {
                0
            };
            if let Some(pos) = hay[start..]
                .windows(needle.len())
                .position(|p| p.eq_ignore_ascii_case(&needle))
            {
                self.select(n);
                if !header {
                    self.list = false;
                    self.anchor = start + pos;
                    self.caret = self.anchor + needle.len()
                }
                return Ok(());
            }
        }
        Err("Cannot find the specified text.".into())
    }
    fn accept(&mut self, p: Prompt) -> Result<(), String> {
        match p.id {
            "add" | "index" => {
                let title = ansi(&p.text)?;
                let mut card = if p.id == "index" {
                    self.deck.cards.remove(self.cur)
                } else {
                    Card::default()
                };
                card.title = title;
                self.insert(card);
            }
            "find" | "goto" => {
                self.query = p.text;
                self.search(p.id == "goto")?
            }
            "delete" => {
                self.deck.cards.remove(self.cur);
                if self.deck.cards.is_empty() {
                    self.deck.cards.push(Card::default())
                }
                self.select(self.cur.min(self.deck.cards.len() - 1));
                self.dirty = true;
            }
            _ => (),
        }
        Ok(())
    }
    fn act(&mut self, id: &'static str) -> Result<Action, String> {
        match id {
            "add" | "duplicate" if self.deck.cards.len() >= 32767 => {
                return Err("Too many cards.".into());
            }
            "add" => self.prompt = Some(Prompt::new(id, "Add", String::new(), 40)),
            "index" => {
                self.prompt = Some(Prompt::new(
                    id,
                    "Index Line",
                    decode(&self.card().title),
                    40,
                ))
            }
            "delete" => {
                self.prompt = Some(Prompt::new(
                    id,
                    "Delete this card?",
                    decode(&self.card().title),
                    0,
                ))
            }
            "merge" => return Ok(Action::Import("merge")),
            "duplicate" => {
                if self.deck.size() + self.card().size() > LIMIT {
                    return Err("Card file is too large.".into());
                }
                self.insert(self.card().clone())
            }
            "find" | "goto" => {
                self.prompt = Some(Prompt::new(
                    id,
                    if id == "goto" { "Go To" } else { "Find" },
                    self.query.clone(),
                    40,
                ))
            }
            "next" if self.query.is_empty() => return self.act("find"),
            "next" => self.search(false)?,
            "list" => self.list = true,
            "card" => self.list = false,
            "all" => {
                self.anchor = 0;
                self.caret = self.card().body.len()
            }
            "undo" => {
                if let Some((body, caret)) = self.undo.take() {
                    let cur = std::mem::replace(&mut self.deck.cards[self.cur].body, body);
                    self.undo = Some((cur, self.caret));
                    self.caret = caret;
                    self.anchor = caret;
                    self.dirty = true;
                }
            }
            "restore" => {
                if let Some(original) = self.restore.take() {
                    self.deck.cards[self.cur] = original;
                    self.undo = None;
                    let end = self.card().body.len();
                    self.caret = self.caret.min(end);
                    self.anchor = self.caret;
                    self.dirty = true;
                }
            }
            "cut" | "copy" => {
                let bytes = if self.list {
                    &self.card().title[..]
                } else {
                    &self.card().body[self.selection()]
                };
                if !bytes.is_empty() {
                    let text = decode(bytes);
                    if id == "cut" && !self.list {
                        self.replace(&[])?
                    }
                    return Ok(Action::Copy(text));
                }
            }
            _ => return Ok(command(id)),
        }
        Ok(Action::None)
    }
    fn top(&self, h: i32) -> usize {
        let visible = ((h - 18) / 15).max(1) as usize;
        self.cur
            .saturating_sub(visible / 2)
            .min(self.deck.cards.len().saturating_sub(visible))
    }
    fn origin(h: i32) -> i32 {
        18 + (h - 17 - 8 - HEIGHT).max(8)
    }
    fn hit(&self, x: i32, y: i32, h: i32) -> usize {
        let lines = rows(&self.card().body);
        let row = ((y - Self::origin(h) - 19) / 15).clamp(0, lines.len() as i32 - 1) as usize;
        let l = &lines[row];
        l.start + (((x - 9 + 4) / 8).max(0) as usize).min(l.len())
    }
    fn handle(&mut self, e: Event, w: i32, h: i32) -> Result<Action, String> {
        if let Some(p) = self.prompt.as_mut() {
            if matches!(e,Event::Key(Key::Char('v'),m) if m.shortcut()) {
                return Ok(Action::Paste);
            }
            match p.event(e, w, h) {
                Reply::Accept => {
                    let p = self.prompt.take().unwrap();
                    self.accept(p)?
                }
                Reply::Cancel => self.prompt = None,
                Reply::Wait => (),
            }
            return Ok(Action::None);
        }
        match e {
            Event::Command(id) => return self.act(id),
            Event::Key(Key::Home, m) if m.shortcut() => self.select(0),
            Event::Key(Key::End, m) if m.shortcut() => self.select(self.deck.cards.len() - 1),
            Event::Key(k, m) if m.shortcut() => return self.act(shortcut(k)),
            Event::Key(Key::F(k), _) => {
                return self.act(match k {
                    3 => "next",
                    4 => "goto",
                    6 => "index",
                    7 => "add",
                    _ => "",
                });
            }
            Event::Key(Key::PageUp, _) => self.step(-1),
            Event::Key(Key::PageDown, _) => self.step(1),
            Event::Scroll(_, _, _, dy, _) => self.step(-dy.signum()),
            Event::Down(x, y, Mouse::Left, m, clicks) => {
                if y < 18 {
                    if (x - w / 2).abs() <= 18 {
                        self.step(if x < w / 2 { -1 } else { 1 })
                    }
                } else if self.list {
                    let n = self.top(h) + ((y - 18) / 15) as usize;
                    if n < self.deck.cards.len() {
                        self.select(n);
                        if clicks > 1 {
                            self.list = false
                        }
                    }
                } else {
                    let dy = y - Self::origin(h);
                    if (8..8 + WIDTH).contains(&x) && (0..19).contains(&dy) {
                        if clicks > 1 {
                            return self.act("index");
                        }
                    } else if (8..8 + WIDTH).contains(&x) && (19..HEIGHT).contains(&dy) {
                        self.caret = self.hit(x, y, h);
                        if !m.shift {
                            self.anchor = self.caret
                        }
                        self.drag = true;
                    } else {
                        for n in 1..self.deck.cards.len().min(1 + w.max(0) as usize / 16) {
                            if Rect::new(8 + 16 * n as i32, -16 * n as i32, WIDTH, HEIGHT)
                                .contains(x, dy)
                            {
                                self.step(n as i32);
                                break;
                            }
                        }
                    }
                }
            }
            Event::Move(x, y, _) if self.drag => self.caret = self.hit(x, y, h),
            Event::Up(..) | Event::Blur => self.drag = false,
            Event::Key(k, _) if self.list => match k {
                Key::Up => self.step(-1),
                Key::Down => self.step(1),
                Key::Home => self.select(0),
                Key::End => self.select(self.deck.cards.len() - 1),
                Key::Enter => self.list = false,
                _ => (),
            },
            Event::Text(t) | Event::Paste(t) if !self.list => {
                self.replace(&normalized(&ansi(&t)?))?
            }
            Event::Key(Key::Enter, _) => self.replace(b"\n")?,
            Event::Key(k @ (Key::Backspace | Key::Delete), _) => {
                if self.caret == self.anchor {
                    self.anchor = if k == Key::Delete {
                        (self.caret + 1).min(self.card().body.len())
                    } else {
                        self.caret.saturating_sub(1)
                    };
                }
                if self.anchor != self.caret {
                    self.replace(&[])?
                }
            }
            Event::Key(k, m) => {
                let lines = rows(&self.card().body);
                let line = lines
                    .iter()
                    .rposition(|l| l.start <= self.caret)
                    .unwrap_or(0);
                let col = self.caret - lines[line].start;
                let n = match k {
                    Key::Left => self.caret.saturating_sub(1),
                    Key::Right => (self.caret + 1).min(self.card().body.len()),
                    Key::Home => lines[line].start,
                    Key::End => lines[line].end,
                    Key::Up | Key::Down => {
                        let i = if k == Key::Up {
                            line.saturating_sub(1)
                        } else {
                            (line + 1).min(lines.len() - 1)
                        };
                        lines[i].start + col.min(lines[i].len())
                    }
                    _ => return Ok(Action::None),
                };
                self.caret = n;
                if !m.shift {
                    self.anchor = n
                }
            }
            _ => (),
        }
        Ok(Action::None)
    }
}
impl App for Cardfile {
    fn title(&self) -> String {
        caption("Cardfile", self.path())
    }
    fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
    fn extensions(&self) -> Vec<&'static str> {
        vec!["crd"]
    }
    fn dirty(&self) -> bool {
        self.dirty
    }
    fn load(&mut self, p: &Path) -> Result<(), String> {
        let deck = Deck::read(&read_file(p, LIMIT)?)?;
        *self = Self {
            deck,
            path: Some(p.into()),
            ..Default::default()
        };
        Ok(())
    }
    // READ.C merger. Stable sorting incoming cards in reverse before the
    // existing ones preserves AddCurCard's duplicate order in O(n log n).
    fn import(&mut self, _: &str, p: &Path) -> Result<(), String> {
        let incoming = Deck::read(&read_file(p, LIMIT)?)?;
        if incoming.cards.len() + self.deck.cards.len() > 32767
            || incoming.size() + self.deck.size() > LIMIT
        {
            return Err("The merged card file would be too large.".into());
        }
        let mut cards: Vec<_> = incoming.cards.into_iter().rev().collect();
        let last = cards[0].title.clone();
        cards.append(&mut self.deck.cards);
        cards.sort_by(|a, b| a.title.cmp(&b.title));
        self.deck.cards = cards;
        self.deck.max_id = None; // only MGC supports the imported bitmap subset
        self.select(self.deck.cards.partition_point(|c| c.title < last));
        self.dirty = true;
        Ok(())
    }
    fn save(&mut self, p: &Path) -> Result<(), String> {
        write_file(p, &self.deck.write()?)?;
        self.path = Some(p.into());
        self.dirty = false;
        self.restore = None;
        Ok(())
    }
    fn new_document(&mut self) {
        *self = Self::default()
    }
    fn menus(&self) -> Vec<Menu> {
        let selected = self.list || self.anchor != self.caret;
        vec![
            {
                let mut menu = file_menu();
                menu.1.insert(4, Item::new("&Merge...", "merge"));
                menu
            },
            (
                "&Edit",
                vec![
                    Item::new("&Undo\tCtrl+Z", "undo").enabled(self.undo.is_some()),
                    Item::new("&Restore", "restore").enabled(self.restore.is_some()),
                    Item::sep(),
                    Item::new("Cu&t\tCtrl+X", "cut").enabled(selected && !self.list),
                    Item::new("&Copy\tCtrl+C", "copy").enabled(selected),
                    Item::new("&Paste\tCtrl+V", "paste").enabled(!self.list),
                    Item::new("&Index...\tF6", "index"),
                ],
            ),
            (
                "&View",
                vec![
                    Item::new("&Card", "card").checked(!self.list),
                    Item::new("&List", "list").checked(self.list),
                ],
            ),
            (
                "&Card",
                vec![
                    Item::new("&Add...\tF7", "add"),
                    Item::new("&Delete", "delete"),
                    Item::new("Du&plicate", "duplicate"),
                ],
            ),
            (
                "&Search",
                vec![
                    Item::new("&Go To...\tF4", "goto"),
                    Item::new("&Find...", "find"),
                    Item::new("Find &Next\tF3", "next"),
                ],
            ),
            help("&About Cardfile..."),
        ]
    }
    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        self.handle(e, w, h)
            .unwrap_or_else(|err| Action::Message("Cardfile".into(), err))
    }
    // INIT.C IndexInit, INDEX.C IndexPaint and MAIN.C SetNumOfCards.
    fn draw(&self, c: &mut Canvas, r: Rect, active: bool, now: u64) {
        c.fill(r, WHITE);
        let count = self.deck.cards.len();
        let half = r.w / 2 - 18;
        c.center(
            Rect::new(r.x, r.y, half, 17),
            if self.list { "List View" } else { "Card View" },
            Font::System,
            BLACK,
        );
        c.center(
            Rect::new(r.right() - half, r.y, half + 1, 17),
            &if count == 1 {
                " 1 Card".into()
            } else {
                format!("{count}  Cards")
            },
            Font::System,
            BLACK,
        );
        crate::notepad::scrollbar(c, Rect::new(r.x + half, r.y, 36, 17), false, 0, 1);
        c.line(r.x, r.y + 17, r.right() - 1, r.y + 17, BLACK);
        c.push_clip(Rect::new(r.x, r.y + 18, r.w, r.h - 18));
        if self.list {
            for (i, card) in self.deck.cards.iter().enumerate().skip(self.top(r.h)) {
                let y = r.y + 18 + 15 * (i - self.top(r.h)) as i32;
                if y >= r.bottom() {
                    break;
                }
                if self.cur == i {
                    c.fill(Rect::new(r.x, y, r.w, 15), NAVY)
                }
                c.ansi(
                    r.x + 1,
                    y,
                    &card.title,
                    Font::Fixed,
                    if self.cur == i { WHITE } else { BLACK },
                )
            }
        } else {
            let x = r.x + 8;
            let y = r.y + Self::origin(r.h);
            for i in (0..count.min(1 + r.w.max(0) as usize / 16)).rev() {
                let b = Rect::new(x + i as i32 * 16, y - i as i32 * 16, WIDTH, HEIGHT);
                c.fill(b, WHITE);
                c.frame(b, BLACK);
                c.ansi(
                    b.x + 1,
                    b.y + 1,
                    &self.deck.cards[(self.cur + i) % count].title,
                    Font::Fixed,
                    BLACK,
                );
            }
            c.frame(Rect::new(x, y + 16, WIDTH, 3), BLACK);
            let body = Rect::new(x + 1, y + 19, WIDTH - 2, HEIGHT - 20);
            c.push_clip(body);
            self.card().picture(c, body);
            let sel = self.selection();
            let lines = rows(&self.card().body);
            for (i, l) in lines.iter().enumerate() {
                let y = body.y + i as i32 * 15;
                let a = l.start.max(sel.start);
                let z = l.end.min(sel.end);
                c.ansi(body.x, y, &self.card().body[l.clone()], Font::Fixed, BLACK);
                if a < z {
                    let x = body.x + 8 * (a - l.start) as i32;
                    c.fill(Rect::new(x, y, 8 * (z - a) as i32, 15), NAVY);
                    c.ansi(x, y, &self.card().body[a..z], Font::Fixed, WHITE);
                }
                if active
                    && self.prompt.is_none()
                    && sel.is_empty()
                    && now % 1000 < 500
                    && self.caret >= l.start
                    && lines.get(i + 1).is_none_or(|n| n.start > self.caret)
                {
                    c.fill(
                        Rect::new(body.x + 8 * (self.caret - l.start) as i32, y, 2, 15),
                        BLACK,
                    );
                }
            }
            c.pop_clip()
        }
        c.pop_clip();
        if let Some(p) = &self.prompt {
            p.draw(c, r)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_crd_versions() {
        for max_id in [None, Some(71)] {
            let deck = Deck {
                max_id,
                cards: vec![
                    Card {
                        title: b"Test".to_vec(),
                        body: b"one\ntwo".to_vec(),
                        ..Default::default()
                    },
                    Card::default(),
                ],
            };
            let bytes = deck.write().unwrap();
            let base = if max_id.is_some() { 9 } else { 5 };
            assert_eq!(bytes[base + 6] as usize, base + 104);
            assert_eq!(&bytes[base + 104..base + 116], b"\0\0\x08\0one\r\ntwo");
            assert_eq!(Deck::read(&bytes).unwrap(), deck);
            for end in 0..bytes.len() {
                assert!(Deck::read(&bytes[..end]).is_err())
            }
        }
    }
    #[test]
    fn bitmap_and_ole() {
        let deck = Deck {
            max_id: None,
            cards: vec![Card {
                bitmap: vec![1, 0, 1, 0, 0, 0, 0, 0, 0, 0],
                ..Default::default()
            }],
        };
        assert_eq!(Deck::read(&deck.write().unwrap()).unwrap(), deck);
        let mut bytes = Deck {
            max_id: Some(0),
            ..Default::default()
        }
        .write()
        .unwrap();
        bytes[61] = 1;
        assert!(Deck::read(&bytes).unwrap_err().contains("OLE"));
    }
    #[test]
    fn sorted_index_and_edit_limit() {
        let mut a = Cardfile::default();
        for t in ["Zulu", "Alpha"] {
            a.event(Event::Command("add"), 422, 277);
            a.event(Event::Text(t.into()), 422, 277);
            a.event(Event::Key(Key::Enter, Mods::default()), 422, 277);
        }
        assert_eq!(a.cur, 1);
        assert_eq!(a.card().title, b"Alpha");
        a.replace(&[b'a'; 440]).unwrap();
        assert!(a.replace(b"x").is_err());
        a.act("undo").unwrap();
        assert!(a.card().body.is_empty());
        a.step(-2);
        assert_eq!(a.card().title, b"Zulu")
    }
    #[test]
    fn restore_reverts_front_card_only_until_left_or_saved() {
        let mut a = Cardfile::default();
        for t in ["Zulu", "Alpha"] {
            a.event(Event::Command("add"), 422, 277);
            a.event(Event::Text(t.into()), 422, 277);
            a.event(Event::Key(Key::Enter, Mods::default()), 422, 277);
        }
        assert_eq!(a.card().title, b"Alpha");
        a.replace(b"initial").unwrap();
        // Switch away and back: "initial" becomes the baseline.
        a.step(1);
        assert_eq!(a.card().title, b"Zulu");
        a.step(-1);
        assert_eq!(a.card().title, b"Alpha");
        assert!(a.restore.is_none());
        a.caret = a.card().body.len();
        a.anchor = a.caret;
        a.replace(b" one").unwrap();
        a.replace(b" two").unwrap();
        assert_eq!(a.card().body, b"initial one two");
        a.act("restore").unwrap();
        assert_eq!(a.card().body, b"initial");
        assert!(a.restore.is_none());
        // Leaving a card keeps changes made to it.
        a.caret = a.card().body.len();
        a.anchor = a.caret;
        a.replace(b" kept").unwrap();
        a.step(1);
        a.step(-1);
        assert!(a.restore.is_none());
        a.act("restore").unwrap();
        assert_eq!(a.card().body, b"initial kept");
        // Saving forgets the restore snapshot.
        let path =
            std::env::temp_dir().join(format!("plausible-cardfile-{}.crd", std::process::id()));
        a.replace(b" saved").unwrap();
        assert!(a.restore.is_some());
        a.save(&path).unwrap();
        assert!(a.restore.is_none());
        let _ = std::fs::remove_file(path);
    }
}
