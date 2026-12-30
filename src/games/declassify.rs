//! Declassify: uncover every open cell of a censored page without exposing a
//! sealed one. A mine-clearing puzzle with its own look.
pub mod logic;

use crate::{api::*, games, games::art::*, games::panel::Panel, gdi::*, sound::Cue};
use logic::{Board, Size, State};
use std::path::PathBuf;

const HEADER: i32 = 36;
const LEVELS: [(&str, Size); 3] = [
    ("Brief", Size::BRIEF),
    ("Dossier", Size::DOSSIER),
    ("Archive", Size::ARCHIVE),
];
const CUSTOM: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ask {
    Custom,
    Case,
    Times,
}

pub struct Declassify {
    path: Option<PathBuf>,
    /// An index into LEVELS, or CUSTOM.
    level: usize,
    custom: Size,
    board: Board,
    /// Seconds and case number for each standard size.
    best: [Option<(u32, u32)>; 3],
    cursor: usize,
    keyboard: bool,
    pressed: Option<usize>,
    panel: Option<(Ask, Panel)>,
    last_tick: Option<u64>,
    elapsed: u64,
}

fn cell_size(size: Size) -> i32 {
    (616 / size.w as i32).min(376 / size.h as i32).min(24)
}

// The client area that fits a board.
fn client_size(size: Size) -> (i32, i32) {
    let cell = cell_size(size);
    (
        (size.w as i32 * cell + 16).max(340),
        size.h as i32 * cell + HEADER + 10,
    )
}

fn origin(size: Size, w: i32) -> (i32, i32) {
    ((w - size.w as i32 * cell_size(size)) / 2, HEADER + 4)
}

fn new_button(w: i32) -> Rect {
    Rect::new(w - 80, 7, 72, 22)
}

impl Declassify {
    pub fn new(path: Option<PathBuf>) -> Self {
        let values = path.as_deref().map(games::load_values).unwrap_or_default();
        let get = |key: &str| {
            values
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        };
        let numbers = |key: &str| -> Vec<u32> {
            get(key)
                .unwrap_or_default()
                .split_whitespace()
                .filter_map(|v| v.parse().ok())
                .collect()
        };
        let custom = match numbers("Custom")[..] {
            [w, h, seals] => Size::custom(w as usize, h as usize, seals as usize),
            _ => Size::DOSSIER,
        };
        let level = match get("Level") {
            Some("Custom") => CUSTOM,
            name => LEVELS
                .iter()
                .position(|(n, _)| Some(*n) == name)
                .unwrap_or(0),
        };
        let best = LEVELS.map(|(name, _)| match numbers(name)[..] {
            [seconds, case] => Some((seconds, case)),
            _ => None,
        });
        let size = LEVELS.get(level).map_or(custom, |l| l.1);
        let number = games::first_number(path.is_some());
        Self {
            path,
            level,
            custom,
            board: Board::new(size, number),
            best,
            cursor: 0,
            keyboard: false,
            pressed: None,
            panel: None,
            last_tick: None,
            elapsed: 0,
        }
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    /// Whole seconds since the first reveal.
    pub fn seconds(&self) -> u32 {
        (self.elapsed / 1000).min(9999) as u32
    }

    fn size(&self) -> Size {
        LEVELS.get(self.level).map_or(self.custom, |l| l.1)
    }

    fn store(&self) {
        let Some(path) = &self.path else { return };
        let level = LEVELS.get(self.level).map_or("Custom", |l| l.0);
        let c = self.custom;
        let mut values = vec![
            ("Level".into(), level.into()),
            ("Custom".into(), format!("{} {} {}", c.w, c.h, c.seals)),
        ];
        for ((name, _), best) in LEVELS.iter().zip(self.best) {
            if let Some((seconds, case)) = best {
                values.push(((*name).into(), format!("{seconds} {case}")));
            }
        }
        if let Err(error) = games::save_values(path, &values) {
            eprintln!("Could not save Declassify options. {error}");
        }
    }

    fn start(&mut self, number: u32) -> Action {
        let size = self.size();
        let resize = size != self.board.size;
        self.board = Board::new(size, number);
        self.cursor = self.cursor.min(size.w * size.h - 1);
        self.pressed = None;
        self.elapsed = 0;
        if resize {
            self.cursor = 0;
            let (w, h) = client_size(size);
            Action::ResizeClient(w, h)
        } else {
            Action::None
        }
    }

    fn next(&mut self) -> Action {
        self.start(self.board.number % 999_999 + 1)
    }

    fn choose_level(&mut self, level: usize) -> Action {
        self.level = level;
        self.store();
        self.next()
    }

    // Record a new best time once, as the page is finished.
    fn finish(&mut self) {
        let seconds = self.seconds().max(1);
        let Some(best) = self.best.get_mut(self.level) else {
            return;
        };
        if best.is_none_or(|(old, _)| seconds < old) {
            *best = Some((seconds, self.board.number));
            self.store();
            self.show_times(Some(format!("New best for {}.", LEVELS[self.level].0)));
        }
    }

    fn show_times(&mut self, headline: Option<String>) {
        let mut lines: Vec<String> = headline.into_iter().collect();
        for ((name, _), best) in LEVELS.iter().zip(self.best) {
            lines.push(match best {
                Some((seconds, case)) => format!("{name}: {seconds} s, case {case}"),
                None => format!("{name}: not yet cleared"),
            });
        }
        self.panel = Some((
            Ask::Times,
            Panel::new("Best times", lines, vec![], &["OK", "Clear"]).escape(0),
        ));
    }

    fn command(&mut self, command: &str) -> Action {
        match command {
            "new" => return self.next(),
            "brief" => return self.choose_level(0),
            "dossier" => return self.choose_level(1),
            "archive" => return self.choose_level(2),
            "custom" => {
                let c = self.custom;
                let fields = vec![
                    ("Width 8-36", c.w.to_string()),
                    ("Height 6-22", c.h.to_string()),
                    ("Seals", c.seals.to_string()),
                ];
                let panel = Panel::new("Custom page", vec![], fields, &["OK", "Cancel"]);
                self.panel = Some((Ask::Custom, panel));
            }
            "case" => {
                let panel = Panel::new(
                    "Open a case",
                    vec!["Case and first cell set the page.".into()],
                    vec![("Case number", self.board.number.to_string())],
                    &["Open", "Cancel"],
                );
                self.panel = Some((Ask::Case, panel));
            }
            "times" => self.show_times(None),
            "exit" => return Action::Close,
            "about" => return Action::About,
            _ => {}
        }
        Action::None
    }

    fn answer(&mut self, ask: Ask, panel: Panel, button: usize) -> Action {
        match (ask, button) {
            (Ask::Custom, 0) => {
                self.custom = Size::custom(
                    panel.value(0) as usize,
                    panel.value(1) as usize,
                    panel.value(2) as usize,
                );
                return self.choose_level(CUSTOM);
            }
            (Ask::Case, 0) => return self.start(panel.value(0).max(1)),
            (Ask::Times, 1) => {
                self.best = [None; 3];
                self.store();
            }
            _ => {}
        }
        Action::None
    }

    fn cell_at(&self, x: i32, y: i32, w: i32) -> Option<usize> {
        let size = self.board.size;
        let cell = cell_size(size);
        let (left, top) = origin(size, w);
        if x < left || y < top {
            return None;
        }
        let (i, j) = (((x - left) / cell) as usize, ((y - top) / cell) as usize);
        (i < size.w && j < size.h).then(|| self.board.index(i, j))
    }

    fn act(&mut self, action: impl FnOnce(&mut Board)) {
        let before = self.board.state;
        action(&mut self.board);
        if before != State::Won && self.board.state == State::Won {
            self.finish();
        }
    }

    fn press_cell(&mut self, i: usize) {
        if self.board.open(i) {
            self.act(|b| b.chord(i));
        } else {
            self.act(|b| b.reveal(i));
        }
    }

    fn key(&mut self, key: Key) -> Action {
        let (w, h) = (self.board.size.w, self.board.size.h);
        let (x, y) = (self.cursor % w, self.cursor / w);
        let at = |x: usize, y: usize| y * w + x;
        self.cursor = match key {
            Key::F(2) => return self.next(),
            Key::Left => at((x + w - 1) % w, y),
            Key::Right => at((x + 1) % w, y),
            Key::Up => at(x, (y + h - 1) % h),
            Key::Down => at(x, (y + 1) % h),
            Key::Home => at(0, y),
            Key::End => at(w - 1, y),
            Key::PageUp => at(x, 0),
            Key::PageDown => at(x, h - 1),
            Key::Space | Key::Enter => {
                self.press_cell(self.cursor);
                self.cursor
            }
            Key::Char('f') => {
                let i = self.cursor;
                self.act(|b| b.toggle_flag(i));
                i
            }
            _ => return Action::None,
        };
        self.keyboard = true;
        Action::None
    }

    fn draw_seal(c: &mut Canvas, x: i32, y: i32, cell: i32) {
        // A round wax seal, sized to the cell.
        let d = cell - 5;
        let (cx, cy) = (x + 2 + d / 2, y + 2 + d / 2);
        for j in -d / 2..=d / 2 {
            for i in -d / 2..=d / 2 {
                if 4 * (i * i + j * j) <= d * d + d {
                    c.pixel(cx + i, cy + j, RED);
                }
            }
        }
        for n in -d / 5..=d / 5 {
            c.pixel(cx + n, cy + n, YELLOW);
            c.pixel(cx + n, cy - n, YELLOW);
        }
    }

    // An exposed secret looks back.
    fn draw_eye(c: &mut Canvas, x: i32, y: i32, cell: i32) {
        const EYE: [&str; 7] = [
            "    ###    ",
            "  ##...##  ",
            " #..###..# ",
            "#...###...#",
            " #..###..# ",
            "  ##...##  ",
            "    ###    ",
        ];
        stamp(c, x + (cell - 11) / 2, y + (cell - 7) / 2, &EYE, 1, INK);
    }

    fn draw_cell(&self, c: &mut Canvas, i: usize, r: Rect) {
        let b = &self.board;
        let lost = b.state == State::Lost;
        let exposed = lost && b.sealed(i) && !b.flagged(i);
        if b.open(i) || exposed {
            c.fill(r, SILVER);
            let paper = if b.leak == Some(i) { RED } else { PAPER };
            c.fill(Rect::new(r.x, r.y, r.w - 1, r.h - 1), paper);
            if exposed {
                Self::draw_eye(c, r.x, r.y, r.w);
                return;
            }
            let n = b.adjacent(i);
            if n == 0 {
                // A blank line of typescript.
                let width = r.w / 2 + (noise(i as i32, 3) % 5) as i32 - 3;
                c.fill(Rect::new(r.x + 3, r.y + r.h / 2, width, 1), SILVER);
            } else {
                const COLORS: [Color; 8] = [BLUE, MOSS, WINE, NIGHT, PLUM, TEAL, INK, SLATE];
                let font = if r.w >= 19 {
                    Font::Arial16Bold
                } else {
                    Font::NormalBold
                };
                c.center(r, &n.to_string(), font, COLORS[n - 1]);
            }
            return;
        }
        // Censored: a mosaic with a lit upper edge, so cells stay countable.
        c.fill(r, INK);
        let inner = Rect::new(r.x, r.y, r.w - 1, r.h - 1);
        if self.pressed == Some(i) {
            c.fill(inner, SILVER);
        } else {
            let block = (r.w + 2) / 3;
            mosaic(c, inner, block, i as i32, &[SLATE, SLATE, SILVER, TEAL]);
            c.fill(Rect::new(inner.x, inner.y, inner.w, 1), PAPER);
            c.fill(Rect::new(inner.x, inner.y, 1, inner.h), PAPER);
        }
        if b.flagged(i) {
            Self::draw_seal(c, r.x, r.y, r.w);
            if lost && !b.sealed(i) {
                // A seal on an open cell was a mistake.
                for n in 2..r.w - 3 {
                    c.fill(Rect::new(r.x + n, r.y + n, 2, 2), PAPER);
                }
            }
        }
    }

    fn draw_header(&self, c: &mut Canvas, r: Rect) {
        let b = &self.board;
        let head = Rect::new(r.x, r.y, r.w, HEADER);
        c.fill(head, PAPER);
        c.fill(Rect::new(r.x, head.bottom() - 2, r.w, 2), INK);
        if b.over() {
            let (word, color) = if b.state == State::Won {
                ("DECLASSIFIED", MOSS)
            } else {
                ("LEAKED", WINE)
            };
            let stamp = Rect::new(r.x + 8, r.y + 5, 144, 26);
            c.frame(stamp, color);
            c.frame(stamp.inset(2), color);
            c.center(stamp, word, Font::Arial16Bold, color);
            let time = format!("{} s", self.seconds());
            c.text(r.x + 164, r.y + 10, &time, Font::System, INK);
        } else {
            let case = format!("CASE {}", b.number);
            c.text(r.x + 8, r.y + 3, &case, Font::NormalBold, INK);
            c.text(r.x + 8, r.y + 18, "EYES ONLY", Font::Normal, WINE);
            let seals = format!("SEALS {}", b.unmarked());
            c.text(r.x + 96, r.y + 10, &seals, Font::System, INK);
            let time = format!("TIME {}", self.seconds());
            c.text(r.x + 184, r.y + 10, &time, Font::System, INK);
        }
        c.button(new_button(r.w).offset(r.x, r.y), "New file", false, false);
    }
}

impl App for Declassify {
    fn title(&self) -> String {
        "Declassify".into()
    }

    fn menus(&self) -> Vec<Menu> {
        vec![
            (
                "&Game",
                vec![
                    Item::new("&New file\tF2", "new"),
                    Item::new("&Open a case...", "case"),
                    Item::sep(),
                    Item::new("&Brief", "brief").checked(self.level == 0),
                    Item::new("&Dossier", "dossier").checked(self.level == 1),
                    Item::new("&Archive", "archive").checked(self.level == 2),
                    Item::new("&Custom...", "custom").checked(self.level == CUSTOM),
                    Item::sep(),
                    Item::new("Best &times...", "times"),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Help",
                vec![
                    Item::new("&Contents", "contents"),
                    Item::new("&Search for Help On...", "search"),
                    Item::new("&How to Use Help", "using_help"),
                    Item::sep(),
                    Item::new("&About Declassify...", "about"),
                ],
            ),
        ]
    }

    fn placement(&self) -> Option<(Rect, bool)> {
        let (w, h) = client_size(self.board.size);
        // Frame, caption and menu around the client, centered on VGA.
        let (w, h) = (w + 8, h + 46);
        Some((Rect::new((640 - w) / 2, (480 - h) / 2, w, h), false))
    }

    fn draw(&self, c: &mut Canvas, r: Rect, _active: bool, _now: u64) {
        c.fill(r, INK);
        self.draw_header(c, r);
        let size = self.board.size;
        let cell = cell_size(size);
        let (left, top) = origin(size, r.w);
        for i in 0..size.w * size.h {
            let (x, y) = ((i % size.w) as i32, (i / size.w) as i32);
            let area = Rect::new(r.x + left + x * cell, r.y + top + y * cell, cell, cell);
            self.draw_cell(c, i, area);
            if self.keyboard && i == self.cursor {
                let area = Rect::new(area.x, area.y, cell - 1, cell - 1);
                c.frame(area, INK);
                c.frame(area.inset(1), YELLOW);
                c.frame(area.inset(2), INK);
            }
        }
        if let Some((_, panel)) = &self.panel {
            panel.draw(c, r);
        }
        c.preserve_rgb(r);
    }

    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Event::Tick(ms) = e {
            // Time only passes while ticks arrive, so a minimized window
            // pauses. The cap swallows the gap when it comes back.
            if let Some(last) = self.last_tick
                && self.board.state == State::Playing
            {
                self.elapsed += ms.saturating_sub(last).min(1000);
            }
            self.last_tick = Some(ms);
            return Action::None;
        }
        let before = self.sights();
        let action = self.input(e, w, h);
        if let Some(cue) = self.sights().since(before) {
            crate::sound::play(cue);
        }
        action
    }
}

/// What is on the page, to tell what a click sounded like.
struct Sights {
    number: u32,
    state: State,
    open: usize,
    unmarked: i32,
}

impl Sights {
    fn since(self, old: Self) -> Option<Cue> {
        Some(if self.number != old.number {
            Cue::Deal
        } else if self.state == State::Won && old.state != State::Won {
            Cue::Escaped
        } else if self.state == State::Lost && old.state != State::Lost {
            Cue::Crash
        } else if self.open > old.open + 1 {
            Cue::Sweep
        } else if self.open > old.open {
            Cue::Reveal
        } else if self.unmarked != old.unmarked {
            Cue::Flag
        } else {
            return None;
        })
    }
}

impl Declassify {
    fn sights(&self) -> Sights {
        let cells = self.board.size.w * self.board.size.h;
        Sights {
            number: self.board.number,
            state: self.board.state,
            open: (0..cells).filter(|&i| self.board.open(i)).count(),
            unmarked: self.board.unmarked(),
        }
    }

    fn input(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Event::Command(command) = e {
            self.panel = None;
            self.pressed = None;
            return self.command(command);
        }
        if let Some((ask, panel)) = &mut self.panel {
            let ask = *ask;
            if let Some(button) = panel.event(&e, w, h) {
                let (_, panel) = self.panel.take().expect("open panel");
                return self.answer(ask, panel, button);
            }
            return Action::None;
        }
        match e {
            Event::Down(x, y, button, ..) => {
                self.keyboard = false;
                if button == Mouse::Left && new_button(w).contains(x, y) {
                    return self.next();
                }
                if let Some(i) = self.cell_at(x, y, w) {
                    self.cursor = i;
                    match button {
                        Mouse::Left => self.pressed = Some(i),
                        Mouse::Right => self.act(|b| b.toggle_flag(i)),
                        Mouse::Middle => self.act(|b| b.chord(i)),
                    }
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                // Dragging off the cell before release cancels.
                if let Some(i) = self.pressed.take()
                    && self.cell_at(x, y, w) == Some(i)
                {
                    self.press_cell(i);
                }
            }
            Event::Blur => self.pressed = None,
            Event::Key(key, m) if !m.shortcut() => return self.key(key),
            _ => {}
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_best_times_persist() {
        let dir = std::env::temp_dir().join(format!("plausible-declassify-{}", std::process::id()));
        let path = dir.join("DECLASS.INI");
        {
            let mut game = Declassify::new(Some(path.clone()));
            let tick = |g: &mut Declassify, ms| g.event(Event::Tick(ms), 400, 300);
            tick(&mut game, 0);
            game.press_cell(0);
            for ms in 1..=5 {
                tick(&mut game, ms * 1000);
            }
            // A minimized window stops ticking. The gap counts for one second.
            tick(&mut game, 900_000);
            assert_eq!(game.seconds(), 6);
            for i in 0..80 {
                if !game.board.sealed(i) {
                    game.press_cell(i);
                }
            }
            assert_eq!(game.board.state, State::Won);
            assert_eq!(game.best[0].unwrap().0, 6);
            game.command("custom");
            game.command("dossier");
        }
        let game = Declassify::new(Some(path.clone()));
        assert_eq!((game.level, game.best[0].unwrap().0), (1, 6));
        assert_eq!(game.board.size, Size::DOSSIER);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
