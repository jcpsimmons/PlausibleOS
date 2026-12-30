//! WINAPP/WINHELP.RC SEARCHDLG, DEFINEBOOKMARKDLG and HISTORY.C.
//! Use the bundled project directory as the only HLP file source. Bookmarks
//! and annotations are scoped to this viewer and never write to the host.
use super::*;
use crate::{
    chrome::Frame,
    notepad::dialogs::{Field, LABEL, Position, button, frame, label},
};
use std::collections::BTreeMap;
use std::ops::Range;
pub(super) enum Result {
    Action(Action),
    Go(Place),
    Define(String),
    Delete(usize),
    Annotate(String),
    Copy(String),
    Cancel,
}
fn pending() -> Result {
    Result::Action(Action::None)
}
pub(super) fn text(topic: &Topic) -> String {
    let mut s = String::new();
    for p in &topic.paragraphs {
        if !s.is_empty() {
            s.push('\n');
            if p.before >= 8 || p.runs.first().is_some_and(|r| r.bold) {
                s.push('\n');
            }
        }
        for run in &p.runs {
            s.push_str(&run.text);
        }
        if p.after >= 8 {
            s.push('\n');
        }
    }
    s
}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Mode {
    Search,
    History,
    Define,
    Bookmarks,
    Open,
    Copy,
    Annotate,
    Popup,
    About,
}
use Mode::*;
#[derive(PartialEq, Eq, Clone, Copy)]
enum Focus {
    Edit,
    Words,
    Topics,
    Ok,
    Cancel,
    Go,
    Delete,
    CopyButton,
    Paste,
}
use Focus::*;
struct List {
    rect: Rect,
    labels: Vec<String>,
    top: usize,
    index: Option<usize>,
}
impl List {
    fn new(rect: Rect, labels: Vec<String>) -> Self {
        Self {
            rect,
            labels,
            top: 0,
            index: None,
        }
    }
    fn rows(&self) -> usize {
        ((self.rect.h - 2) / 13).max(1) as usize
    }
    fn bar(&self) -> Option<Bar> {
        let max = self.labels.len().saturating_sub(self.rows());
        (max > 0).then_some(Bar {
            rect: Rect::new(self.rect.right() - 17, self.rect.y, 17, self.rect.h),
            vertical: true,
            position: self.top,
            max,
        })
    }
    fn pick(&mut self, index: usize) {
        if self.labels.is_empty() {
            self.index = None;
            return;
        }
        let i = index.min(self.labels.len() - 1);
        self.index = Some(i);
        self.top = self.top.clamp(i.saturating_sub(self.rows() - 1), i);
    }
    fn shift(&mut self, n: i32) {
        self.pick(self.index.unwrap_or(0).saturating_add_signed(n as isize));
    }
    fn scroll(&mut self, n: i32) {
        self.top = self
            .top
            .saturating_add_signed(n as isize)
            .min(self.labels.len().saturating_sub(self.rows()));
    }
    fn draw(&self, c: &mut Canvas, r: Rect, focus: bool, history: bool, virtual_list: bool) {
        let outer = self.rect.offset(r.x, r.y);
        if !history {
            c.frame(outer, BLACK);
        }
        let mut inside = if history { outer } else { outer.inset(1) };
        if let Some(mut b) = self.bar() {
            b.rect = b.rect.offset(r.x, r.y);
            b.draw(c, None);
            inside.w -= 16;
        }
        c.push_clip(inside);
        for (i, s) in self
            .labels
            .iter()
            .enumerate()
            .skip(self.top)
            .take(self.rows())
        {
            let row = Rect::new(
                inside.x,
                inside.y + (i - self.top) as i32 * 13,
                inside.w,
                13,
            );
            let chosen = self.index == Some(i);
            let selected = chosen && (!history || self.labels.len() > 1);
            if selected {
                c.fill(row, NAVY);
            }
            c.text(
                row.x + 2,
                row.y,
                s,
                LABEL,
                if selected { WHITE } else { BLACK },
            );
            if chosen && focus && !virtual_list {
                c.focus_rect_from(row, inside.x, inside.y);
            }
        }
        c.pop_clip();
    }
}

pub(super) struct Dialog {
    mode: Mode,
    pos: Position,
    focus: Focus,
    field: Field,
    input: Rect,
    words: List,
    results: List,
    targets: Vec<Place>,
    index: Vec<Vec<Place>>,
    source: Option<&'static Book>,
    page: Option<Page>,
    drag: Option<(Focus, i32)>,
    memo: Memo,
}
impl Dialog {
    fn new(mode: Mode, r: Rect, focus: Focus) -> Self {
        let mut pos = Position::default();
        pos.open(r);
        Self {
            mode,
            pos,
            focus,
            field: Field::default(),
            input: Rect::default(),
            words: List::new(Rect::default(), vec![]),
            results: List::new(Rect::default(), vec![]),
            targets: vec![],
            index: vec![],
            source: None,
            page: None,
            drag: None,
            memo: Memo::default(),
        }
    }
    pub fn search(book: &'static Book, client: Rect) -> Self {
        let mut d = Self::new(
            Search,
            Rect::new(240 - client.x, 48 - client.y, 399, 331),
            Edit,
        );
        d.source = Some(book);
        d.input = Rect::new(12, 70, 259, 23);
        let mut map = BTreeMap::<String, (String, Vec<Place>)>::new();
        for (topic, t) in book.topics.iter().enumerate() {
            for kw in &t.keywords {
                let places = &mut map
                    .entry(kw.to_lowercase())
                    .or_insert_with(|| (kw.clone(), Vec::new()))
                    .1;
                if !places.iter().any(|p| p.topic == topic) {
                    places.push(Place {
                        book,
                        topic,
                        scroll: 0,
                    });
                }
            }
        }
        if map.is_empty() {
            for (topic, t) in book.topics.iter().enumerate() {
                map.entry(t.title.to_lowercase())
                    .or_insert_with(|| (t.title.clone(), Vec::new()))
                    .1
                    .push(Place {
                        book,
                        topic,
                        scroll: 0,
                    });
            }
        }
        let (labels, entries) = map.into_values().unzip();
        d.words = List::new(Rect::new(30, 92, 357, 81), labels);
        d.words.pick(0);
        d.index = entries;
        d.results.rect = Rect::new(11, 225, 377, 93);
        d
    }
    pub fn startup_search(&mut self, client: Rect) {
        self.pos
            .open(Rect::new(32 - client.x, 4 - client.y, 399, 331));
    }

    pub fn history(entries: &VecDeque<Place>, client: Rect) -> Self {
        let mut d = Self::new(
            History,
            Rect::new(213 - client.x, 160 - client.y, 213, 160),
            Topics,
        );
        d.targets = entries.iter().copied().collect();
        d.results = List::new(
            Rect::new(4, 23, 205, 133),
            entries.iter().map(|p| p.current().title.clone()).collect(),
        );
        d.results.pick(1);
        d
    }
    pub fn popup(place: Place, anchor: Rect, client: Rect) -> Self {
        let width = client.w.clamp(190, 380);
        let page = Page::build(place.current(), width - 6);
        let h = page.height.clamp(28, 350) + 12;
        let mut d = Self::new(
            Popup,
            Rect::new(anchor.x - 8, anchor.bottom() + 4, width, h),
            Topics,
        );
        d.page = Some(page);
        d
    }
    pub fn define(place: Place, marks: &[(String, Place)]) -> Self {
        let mut d = Self::new(Define, Rect::new(31, 4, 369, 185), Edit);
        d.input = Rect::new(12, 52, 263, 23);
        d.field.set_text(&place.current().title);
        d.results = List::new(
            Rect::new(11, 78, 265, 93),
            marks.iter().map(|(s, _)| s.clone()).collect(),
        );
        d
    }
    pub fn bookmarks(marks: &[(String, Place)]) -> Self {
        let mut d = Self::new(Bookmarks, Rect::new(31, 4, 329, 201), Topics);
        d.results = List::new(
            Rect::new(12, 47, 220, 145),
            marks.iter().map(|(s, _)| s.clone()).collect(),
        );
        d.targets = marks.iter().map(|(_, p)| *p).collect();
        d.results.pick(0);
        d
    }
    pub fn open(_place: Place) -> Self {
        let mut d = Self::new(Open, Rect::new(-49, 15, 472, 247), Edit);
        d.input = Rect::new(15, 50, 160, 20);
        d.field.set_text("*.hlp");
        let mut books = topics::books().iter().collect::<Vec<_>>();
        books.sort_by_key(|b| &b.id);
        d.targets = books.iter().map(|b| Place::contents(b)).collect();
        d.results = List::new(
            Rect::new(15, 75, 160, 106),
            books.iter().map(|b| format!("{}.hlp", b.id)).collect(),
        );
        d
    }
    pub fn copy(text: String) -> Self {
        let mut d = Self::new(Copy, Rect::new(-49, 23, 470, 225), Edit);
        d.input = Rect::new(15, 52, 375, 163);
        d.memo.content = text;
        d
    }
    pub fn annotate(note: &str) -> Self {
        let mut d = Self::new(Annotate, Rect::new(39, 5, 307, 237), Edit);
        d.input = Rect::new(11, 46, 215, 180);
        d.memo.content = note.to_owned();
        d
    }
    pub fn about() -> Self {
        Self::new(About, Rect::new(23, 9, 395, 286), Ok)
    }
    pub fn cursor(&self, x: i32, y: i32) -> Cursor {
        let r = self.pos.rect();
        if self.input.contains(x - r.x, y - r.y) {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }
    fn buttons(&self) -> Vec<(Focus, Rect, &'static str, bool)> {
        let has = !self.field.text().is_empty();
        match self.mode {
            Search => vec![
                (
                    Cancel,
                    Rect::new(292, 35, 95, 23),
                    if self.targets.is_empty() {
                        "Cancel"
                    } else {
                        "Close"
                    },
                    true,
                ),
                (Ok, Rect::new(292, 63, 95, 23), "&Show Topics", has),
                (
                    Go,
                    Rect::new(292, 191, 95, 23),
                    "&Go To",
                    !self.targets.is_empty(),
                ),
            ],
            Define => vec![
                (Ok, Rect::new(285, 52, 70, 23), "OK", has),
                (Cancel, Rect::new(285, 81, 70, 23), "Cancel", true),
                (
                    Delete,
                    Rect::new(285, 110, 70, 23),
                    "&Delete",
                    self.results.index.is_some(),
                ),
            ],
            Bookmarks => vec![
                (Ok, Rect::new(242, 47, 70, 23), "OK", true),
                (Cancel, Rect::new(242, 75, 70, 23), "Cancel", true),
            ],
            Open => vec![
                (Ok, Rect::new(369, 34, 88, 23), "OK", true),
                (Cancel, Rect::new(369, 63, 88, 23), "Cancel", true),
            ],
            Copy => vec![
                (Ok, Rect::new(396, 52, 60, 23), "&Copy", true),
                (Cancel, Rect::new(396, 82, 60, 23), "Cancel", true),
            ],
            Annotate => vec![
                (
                    Ok,
                    Rect::new(237, 46, 60, 23),
                    "&Save",
                    !self.memo.content.is_empty(),
                ),
                (Cancel, Rect::new(237, 75, 60, 23), "Cancel", true),
                (
                    Delete,
                    Rect::new(237, 104, 60, 23),
                    "&Delete",
                    !self.memo.content.is_empty(),
                ),
                (
                    CopyButton,
                    Rect::new(237, 147, 60, 23),
                    "&Copy",
                    !self.memo.range().is_empty(),
                ),
                (Paste, Rect::new(237, 176, 60, 23), "&Paste", true),
            ],
            About => vec![(Ok, Rect::new(315, 32, 70, 22), "OK", true)],
            _ => vec![],
        }
    }
    fn default_button(&self) -> Focus {
        match self.focus {
            Edit | Words => Ok,
            Topics if self.mode == Search => Go,
            Topics => Ok,
            x => x,
        }
    }
    fn show_topics(&mut self) -> Result {
        let query = self.field.text().trim().to_lowercase();
        if query.is_empty() {
            return pending();
        }
        self.targets.clear();
        if let Some(i) = self
            .words
            .index
            .filter(|&i| self.words.labels[i].to_lowercase().starts_with(&query))
        {
            self.field.set_text(&self.words.labels[i]);
            self.targets.clone_from(&self.index[i]);
        } else if let Some(book) = self.source {
            // Extension for words not present in the author's keyword index.
            for (topic, t) in book.topics.iter().enumerate() {
                if t.title.to_lowercase().contains(&query)
                    || text(t).to_lowercase().contains(&query)
                {
                    self.targets.push(Place {
                        book,
                        topic,
                        scroll: 0,
                    });
                }
            }
        }
        self.targets
            .sort_by_cached_key(|p| p.current().title.to_lowercase());
        self.results = List::new(
            self.results.rect,
            self.targets
                .iter()
                .map(|p| p.current().title.clone())
                .collect(),
        );
        self.results.pick(0);
        if self.targets.is_empty() {
            self.focus = Edit;
            return Result::Action(Action::Message(
                "Windows Help".into(),
                "No topics were found.".into(),
            ));
        }
        self.focus = Topics;
        pending()
    }
    fn choose(&mut self, which: Focus) -> Result {
        if which == Cancel {
            return Result::Cancel;
        }
        match self.mode {
            Search if which != Go => self.show_topics(),
            Search | Bookmarks | History => self
                .results
                .index
                .and_then(|i| self.targets.get(i))
                .copied()
                .map_or_else(pending, Result::Go),
            Define if which == Delete => self.results.index.map_or_else(pending, Result::Delete),
            Define if !self.field.text().trim().is_empty() => {
                Result::Define(self.field.text().trim().into())
            }
            Open => {
                let file = self.field.text().trim().to_ascii_lowercase();
                if let Some(b) = topics::book(file.strip_suffix(".hlp").unwrap_or(&file)) {
                    return Result::Go(Place::contents(b));
                }
                if file == "*.hlp" {
                    return pending();
                }
                Result::Action(Action::Message(
                    "Windows Help".into(),
                    "Choose one of the bundled Help files.".into(),
                ))
            }
            Copy => Result::Copy(self.memo.copy()),
            Annotate => match which {
                Delete => Result::Annotate(String::new()),
                CopyButton => Result::Action(Action::Copy(self.memo.copy())),
                Paste => {
                    self.focus = Edit;
                    Result::Action(Action::Paste)
                }
                _ => Result::Annotate(self.memo.content.clone()),
            },
            Popup | About => Result::Cancel,
            _ => pending(),
        }
    }
    fn selection(&mut self, which: Focus) {
        if which == Words {
            if let Some(i) = self.words.index {
                self.field.set_text(&self.words.labels[i]);
            }
            self.targets.clear();
            self.results.labels.clear();
            self.results.index = None;
        } else if matches!(self.mode, Define | Open)
            && let Some(i) = self.results.index
        {
            self.field.set_text(&self.results.labels[i]);
        }
        self.focus = which;
    }
    fn field_event(&mut self, e: &Event, now: u64) -> Result {
        let r = self.pos.rect();
        let old = self.field.text().to_owned();
        let action = self.field.event(e, self.input.offset(r.x, r.y), 200, now);
        if old != self.field.text() {
            if self.mode == Search {
                let query = self.field.text().to_lowercase();
                let i = self
                    .words
                    .labels
                    .partition_point(|s| s.to_lowercase() < query);
                self.words.pick(i);
                self.targets.clear();
                self.results.labels.clear();
                self.results.index = None;
            } else {
                self.results.index = None;
            }
        }
        Result::Action(action)
    }
    fn list(&mut self, f: Focus) -> &mut List {
        if f == Words {
            &mut self.words
        } else {
            &mut self.results
        }
    }
    fn tab(&mut self, reverse: bool) {
        let mut order = vec![];
        if !self.input.is_empty() {
            order.push(Edit);
        }
        if !self.words.labels.is_empty() {
            order.push(Words);
        }
        if !self.results.labels.is_empty() {
            order.push(Topics);
        }
        order.extend(
            self.buttons()
                .into_iter()
                .filter_map(|(f, _, _, yes)| yes.then_some(f)),
        );
        if order.is_empty() {
            return;
        }
        let n = order.len();
        let current = order
            .iter()
            .position(|&f| f == self.focus)
            .unwrap_or_default();
        self.focus = order[(current + if reverse { n - 1 } else { 1 }) % n];
        if self.focus == Edit {
            self.field.select_all();
        } else if matches!(self.focus, Words | Topics) {
            let list = self.list(self.focus);
            if list.index.is_none() {
                list.pick(0);
            }
            self.selection(self.focus);
        }
    }
    pub fn event(&mut self, e: &Event, now: u64) -> Result {
        if self.mode == Popup {
            return if matches!(e, Event::Down(..) | Event::Key(..) | Event::Blur) {
                Result::Cancel
            } else {
                pending()
            };
        }
        if self.pos.drag(e) {
            return pending();
        }
        let r = self.pos.rect();
        match *e {
            Event::Key(Key::Escape, _)
            | Event::Key(Key::F(4), Mods { alt: true, .. })
            | Event::Key(Key::Char('w'), Mods { cmd: true, .. }) => return Result::Cancel,
            Event::Key(Key::Tab, m) => self.tab(m.shift),
            Event::Key(Key::Enter, _) if self.mode != Annotate || self.focus != Edit => {
                return self.choose(self.default_button());
            }
            Event::Key(Key::Space, _) if self.buttons().iter().any(|b| b.0 == self.focus) => {
                return self.choose(self.focus);
            }
            Event::Key(Key::Char('s'), m) if m.alt => return self.choose(Ok),
            Event::Key(Key::Char('g'), m) if m.alt && self.mode == Search => {
                return self.choose(Go);
            }
            Event::Key(Key::Char('w'), m) if m.alt && self.mode == Search => {
                self.focus = Edit;
                self.field.select_all();
            }
            Event::Key(Key::Char('t'), m)
                if m.alt && self.mode == Search && !self.targets.is_empty() =>
            {
                self.focus = Topics
            }
            Event::Key(key, _)
                if matches!(self.focus, Words | Topics)
                    && matches!(
                        key,
                        Key::Up | Key::Down | Key::Home | Key::End | Key::PageUp | Key::PageDown
                    )
                    || self.focus == Edit
                        && matches!(self.mode, Search | Open | Define)
                        && matches!(key, Key::Up | Key::Down) =>
            {
                let which = if self.focus == Words || self.focus == Edit && self.mode == Search {
                    Words
                } else {
                    Topics
                };
                let list = self.list(which);
                let n = match key {
                    Key::Up => -1,
                    Key::Down => 1,
                    Key::PageUp => -(list.rows() as i32),
                    Key::PageDown => list.rows() as i32,
                    Key::End => i32::MAX,
                    _ => i32::MIN,
                };
                list.shift(n);
                self.selection(which);
            }
            Event::Down(x, y, Mouse::Left, _, clicks) => {
                let (x, y) = (x - r.x, y - r.y);
                if clicks > 1 && Rect::new(3, 3, 22, 21).contains(x, y) {
                    return Result::Cancel;
                }
                if self.mode == History && !r.contains(x + r.x, y + r.y) {
                    return Result::Cancel;
                }
                if self.input.contains(x, y) {
                    self.focus = Edit;
                    if matches!(self.mode, Copy | Annotate) {
                        return Result::Action(self.memo.event(
                            e,
                            self.input.offset(r.x, r.y),
                            self.mode == Copy,
                        ));
                    }
                    return self.field_event(e, now);
                }
                for (which, rect, _, enabled) in self.buttons() {
                    if rect.contains(x, y) && enabled {
                        return self.choose(which);
                    }
                }
                for which in [Words, Topics] {
                    let list = self.list(which);
                    if !list.rect.contains(x, y) {
                        continue;
                    }
                    if let Some(bar) = list.bar().filter(|bar| bar.rect.contains(x, y)) {
                        match bar.hit(bar.along(x, y)) {
                            Part::Thumb(grab) => self.drag = Some((which, grab)),
                            Part::Next => list.scroll(1),
                            Part::Previous => list.scroll(-1),
                            Part::PageForward => list.scroll(list.rows() as i32),
                            Part::PageBack => list.scroll(-(list.rows() as i32)),
                        }
                        return pending();
                    }
                    let i = list.top + ((y - list.rect.y - 1).max(0) / 13) as usize;
                    if i < list.labels.len() {
                        list.pick(i);
                        self.selection(which);
                        if clicks >= 2 {
                            return self.choose(self.default_button());
                        }
                    }
                    return pending();
                }
            }
            Event::Move(_, y, _) if self.drag.is_some() => {
                let (which, grab) = self.drag.unwrap();
                let list = self.list(which);
                if let Some(b) = list.bar() {
                    list.top = b.drag(y - r.y - b.rect.y, grab);
                }
            }
            Event::Up(..) | Event::Blur if self.drag.is_some() => self.drag = None,
            Event::Scroll(x, y, _, dy, _) => {
                if matches!(self.mode, Copy | Annotate) {
                    return Result::Action(self.memo.event(
                        e,
                        self.input.offset(r.x, r.y),
                        self.mode == Copy,
                    ));
                }
                let list = if self.words.rect.contains(x - r.x, y - r.y) {
                    &mut self.words
                } else {
                    &mut self.results
                };
                list.scroll(dy.saturating_neg());
            }
            _ if self.focus == Edit => {
                if matches!(self.mode, Copy | Annotate) {
                    return Result::Action(self.memo.event(
                        e,
                        self.input.offset(r.x, r.y),
                        self.mode == Copy,
                    ));
                }
                return self.field_event(e, now);
            }
            _ => {}
        }
        pending()
    }
    pub fn draw(&self, c: &mut Canvas, client: Rect, now: u64) {
        let r = self.pos.place(c, client);
        let (x, y) = (r.x, r.y);
        let title = match self.mode {
            History => "Windows Help History",
            Search => "Search",
            Open => "Open",
            Copy => "Copy",
            Annotate => "Annotate",
            Define => "Bookmark Define",
            Bookmarks => "Bookmark",
            About => "About Help",
            Popup => "",
        };
        match self.mode {
            Popup => {
                c.fill(r.offset(3, 3), BLACK);
                c.fill(r, WHITE);
                c.frame(r, BLACK);
                if let Some(page) = &self.page {
                    page.paint(c, r.inset(3), 0, None);
                }
                return;
            }
            History | Copy | Annotate => {
                let f = Frame {
                    menu: false,
                    show_min: false,
                    show_max: false,
                    ..Frame::standard(r)
                };
                f.draw(c, title, true, None);
                c.fill(f.client(), WHITE);
            }
            _ => frame(c, r, title, true),
        }
        match self.mode {
            Search => {
                label(
                    c,
                    x + 12,
                    y + 34,
                    "Type a &word, or select one from the list.",
                );
                label(c, x + 12, y + 48, "Then choose Show Topics.");
                label(c, x + 12, y + 195, "Select a &topic, then choose Go To.");
                c.fill(Rect::new(x + 12, y + 182, 375, 2), BLACK);
                self.words.draw(c, r, self.focus == Words, false, true);
            }
            Define => label(c, x + 12, y + 32, "&Bookmark Name:"),
            Bookmarks => label(c, x + 12, y + 28, "&Go To Bookmark:"),
            Open => {
                label(c, x + 16, y + 34, "File &Name:");
                label(c, x + 198, y + 34, "&Directories:");
                label(c, x + 198, y + 53, "Help Library");
                label(c, x + 16, y + 193, "List Files of &Type:");
                label(c, x + 198, y + 193, "Dri&ves:");
                for (rect, title) in [
                    (Rect::new(197, 75, 163, 114), "Windows Help"),
                    (Rect::new(16, 209, 158, 20), "Help Files (*.HLP)"),
                    (Rect::new(198, 209, 161, 22), "Embedded"),
                ] {
                    let b = rect.offset(x, y);
                    c.frame(b, BLACK);
                    label(c, b.x + 4, b.y + 3, title);
                }
            }
            Copy => label(c, x + 15, y + 30, "&Select text to copy to the Clipboard."),
            Annotate => label(c, x + 11, y + 28, "&Annotation:"),
            About => {
                let icon =
                    crate::icons::decode(crate::assets::current().bytes("icons/winhelp.ico"));
                c.blit(x + 23, y + 29, 32, 32, &icon);
                let library = |p: &crate::assets::Pack| p.bytes("help/topics.bin").as_ptr();
                let original =
                    library(crate::assets::current()) != library(crate::assets::Pack::builtin());
                let credits: &[(i32, &str)] = if original {
                    &[
                        (32, "Microsoft Windows Help"),
                        (48, "Version 3.1"),
                        (64, "Copyright © 1985-1992 Microsoft Corp."),
                        (81, "Help Version 3.10.481"),
                        (113, "This product is licensed to:"),
                        (130, "Unknown User"),
                        (146, "Unknown Organization"),
                        (176, "Your serial number is on the inside back"),
                        (189, "cover of Getting Started with Windows."),
                    ]
                } else {
                    &[
                        (32, "PlausibleOS Help"),
                        (48, "Version 3.1"),
                        (64, "Plausible Deniability Labs"),
                        (113, "Press Tab for the next link and Enter to follow it."),
                        (130, "Press Backspace to go back."),
                        (176, "There is no serial number."),
                    ]
                };
                let machine = [
                    (219, "386 Enhanced Mode"),
                    (235, "Memory:                       96,216 KB Free"),
                    (252, "System Resources:         85% Free"),
                ];
                for &(dy, s) in credits.iter().chain(&machine) {
                    c.text(x + 84, y + dy, s, LABEL, BLACK);
                }
                for dy in [162, 211] {
                    c.fill(Rect::new(x + 84, y + dy, 301, 2), BLACK);
                }
            }
            _ => {}
        }
        if !self.input.is_empty() {
            let rect = self.input.offset(x, y);
            if matches!(self.mode, Copy | Annotate) {
                self.memo.draw(c, rect, self.mode == Copy, now);
            } else {
                self.field.draw(c, rect, self.focus == Edit, now);
            }
        }
        if !self.results.rect.is_empty() {
            self.results
                .draw(c, r, self.focus == Topics, self.mode == History, false);
        }
        for (f, rect, s, enabled) in self.buttons() {
            button(
                c,
                rect.offset(x, y),
                s,
                self.default_button() == f,
                enabled,
                self.focus == f,
            );
        }
    }
}

// The Copy dialog permits selecting any range, but never mutates a topic.
// Both dialogs use the same Helv 8 multiline edit control geometry.
#[derive(Default)]
struct Memo {
    content: String,
    anchor: usize,
    cursor: usize,
    selecting: bool,
    top: usize,
    left: usize,
    drag: Option<(bool, i32)>,
}
impl Memo {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }
    fn copy(&self) -> String {
        if self.range().is_empty() {
            self.content.clone()
        } else {
            self.content[self.range()].to_owned()
        }
    }
    fn replace(&mut self, s: &str) {
        let selection = self.range();
        let n = selection.start + s.len();
        self.content.replace_range(selection, s);
        self.cursor = n;
        self.anchor = n;
    }
    fn point(&self, r: Rect, x: i32, y: i32) -> usize {
        let n = ((y - r.y - 4) / 13).max(0) as usize + self.top;
        let mut off = 0;
        for (i, line) in self.content.split('\n').enumerate() {
            if i == n {
                let mut px = r.x + 4 - self.left as i32;
                for (at, ch) in line.char_indices() {
                    let adv = LABEL.advance(ch);
                    if x < px + adv / 2 {
                        return off + at;
                    }
                    px += adv;
                }
                return off + line.len();
            }
            off += line.len() + 1;
        }
        self.content.len()
    }
    fn bars(&self, r: Rect, readonly: bool) -> [Bar; 2] {
        let height = r.h - if readonly { 16 } else { 0 };
        let lines = self.content.split('\n');
        [
            Bar {
                rect: Rect::new(r.right() - 17, r.y, 17, height),
                vertical: true,
                position: self.top,
                max: lines.clone().count() - 1,
            },
            Bar {
                rect: Rect::new(
                    r.x,
                    r.bottom() - 17,
                    if readonly { r.w - 16 } else { 0 },
                    17,
                ),
                vertical: false,
                position: self.left,
                max: lines.map(|s| LABEL.width(s)).max().unwrap_or(0) as usize,
            },
        ]
    }
    fn draw(&self, c: &mut Canvas, r: Rect, readonly: bool, now: u64) {
        c.frame(r, BLACK);
        let bars = self.bars(r, readonly);
        bars[0].draw(c, None);
        if readonly {
            bars[1].draw(c, None);
            c.fill(Rect::new(r.right() - 16, r.bottom() - 16, 15, 15), GRAY);
        }
        let body = Rect::new(
            r.x + 3,
            r.y + 4,
            r.w - 24,
            r.h - if readonly { 23 } else { 7 },
        );
        c.push_clip(body);
        let mut offset = 0;
        for (i, line) in self.content.split('\n').enumerate() {
            let y = body.y + (i as i32 - self.top as i32) * 13;
            if y + 13 > body.bottom() {
                break;
            }
            if i >= self.top {
                let x = body.x + 1 - self.left as i32;
                let end = offset + line.len();
                let active = self.range();
                let a = active.start.clamp(offset, end) - offset;
                let b = active.end.clamp(offset, end) - offset;
                let dx = |i: usize| x + LABEL.width(&line[..i]).saturating_sub(i32::from(i > 0));
                c.text(x, y, &line[..a], LABEL, BLACK);
                c.text(dx(b), y, &line[b..], LABEL, BLACK);
                if b > a {
                    c.fill(Rect::new(dx(a), y, dx(b) - dx(a), 13), NAVY);
                    c.text(dx(a), y, &line[a..b], LABEL, WHITE);
                }
                if !readonly
                    && (offset..=end).contains(&self.cursor)
                    && crate::control::caret_visible(now)
                {
                    c.invert(Rect::new(dx(self.cursor - offset), y, 2, 13));
                }
            }
            offset += line.len() + 1;
        }
        c.pop_clip();
    }
    fn event(&mut self, e: &Event, r: Rect, readonly: bool) -> Action {
        let bars = self.bars(r, readonly);
        match e {
            Event::Down(x, y, Mouse::Left, m, count) => {
                for bar in bars {
                    if !bar.rect.contains(*x, *y) {
                        continue;
                    }
                    let along = bar.along(*x, *y);
                    let part = bar.hit(along);
                    let page = if bar.vertical { r.h / 13 - 1 } else { r.w - 32 };
                    let amount = match part {
                        Part::Previous => -1,
                        Part::Next => 1,
                        Part::PageBack => -page,
                        Part::PageForward => page,
                        Part::Thumb(grab) => {
                            self.drag = Some((bar.vertical, grab));
                            0
                        }
                    };
                    let pos = bar
                        .position
                        .saturating_add_signed(amount as isize)
                        .min(bar.max);
                    if bar.vertical {
                        self.top = pos;
                    } else {
                        self.left = pos;
                    }
                    return Action::None;
                }
                if *count >= 2 {
                    self.cursor = self.content.len();
                    self.anchor = 0;
                } else {
                    self.cursor = self.point(r, *x, *y);
                    if !m.shift {
                        self.anchor = self.cursor;
                    }
                    self.selecting = true;
                }
            }
            Event::Move(x, y, _) if self.drag.is_some() => {
                let (vert, grab) = self.drag.unwrap();
                let b = bars[usize::from(!vert)];
                let pos = b.drag(b.along(*x, *y), grab);
                if vert {
                    self.top = pos;
                } else {
                    self.left = pos;
                }
            }
            Event::Move(x, y, _) if self.selecting => self.cursor = self.point(r, *x, *y),
            Event::Up(..) | Event::Blur => {
                self.drag = None;
                self.selecting = false;
            }
            Event::Scroll(_, _, _, dy, _) => {
                self.top = self
                    .top
                    .saturating_add_signed(dy.saturating_neg() as isize)
                    .min(bars[0].max)
            }
            Event::Key(Key::Char('a'), m) if m.shortcut() => {
                self.anchor = 0;
                self.cursor = self.content.len();
            }
            Event::Key(Key::Char('c') | Key::Insert, m) if m.shortcut() => {
                return Action::Copy(self.copy());
            }
            Event::Key(Key::Char('v'), m) if m.shortcut() && !readonly => return Action::Paste,
            Event::Key(Key::Enter, _) if !readonly => self.replace("\n"),
            Event::Key(k @ (Key::Delete | Key::Backspace), _) if !readonly => {
                if self.range().is_empty() {
                    self.anchor = self.step(*k == Key::Backspace);
                }
                self.replace("");
            }
            Event::Key(k @ (Key::Left | Key::Right | Key::Home | Key::End), m) => {
                self.cursor = match k {
                    Key::Home => 0,
                    Key::End => self.content.len(),
                    _ => self.step(*k == Key::Left),
                };
                if !m.shift {
                    self.anchor = self.cursor;
                }
            }
            Event::Key(Key::Down | Key::PageDown, _) => self.top = (self.top + 1).min(bars[0].max),
            Event::Key(Key::Up | Key::PageUp, _) => self.top = self.top.saturating_sub(1),
            Event::Text(s) | Event::Paste(s) if !readonly => {
                let s = s.replace("\r\n", "\n").replace('\r', "\n");
                let s = s
                    .chars()
                    .filter(|ch| !ch.is_control() || *ch == '\n')
                    .take(
                        4096usize.saturating_sub(self.content.chars().count())
                            + self.content[self.range()].chars().count(),
                    )
                    .collect::<String>();
                if !s.is_empty() {
                    self.replace(&s);
                }
            }
            _ => {}
        }
        Action::None
    }
    fn step(&self, left: bool) -> usize {
        if left {
            self.content[..self.cursor]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        } else {
            self.cursor
                + self.content[self.cursor..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8)
        }
    }
}
