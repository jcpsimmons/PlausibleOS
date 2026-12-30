//! Janus Patience: Klondike on the PlausibleOS desktop. Drag, double-click or
//! play it all from the keyboard.
mod art;
pub mod logic;

use crate::{api::*, games, games::art::*, games::panel::Panel, gdi::*, sound::Cue};
use logic::{Card, Deal, Pile, Scoring};
use std::{path::PathBuf, sync::LazyLock};

const TOP: i32 = 8;
const ROW: i32 = TOP + art::H + 10;
const STATUS: i32 = 18;
const FAN: i32 = 17;
/// The win show: cards leave, orbit and settle.
const SHOW: u64 = 6000;

#[derive(Clone, Copy)]
struct Held {
    from: Pile,
    count: usize,
    /// Where on the leading card the pointer grabbed, and where it is now.
    grip: (i32, i32),
    at: (i32, i32),
    moved: bool,
}

#[derive(Clone, Copy)]
struct Cursor {
    pile: Pile,
    /// Cards selected from the top of a column.
    count: usize,
}

pub struct Patience {
    path: Option<PathBuf>,
    deal: Deal,
    /// The cumulative total between cumulative deals.
    bank: i32,
    held: Option<Held>,
    cursor: Cursor,
    carrying: Option<(Pile, usize)>,
    keyboard: bool,
    panel: Option<Panel>,
    now: u64,
    won_at: Option<u64>,
}

// Pile positions depend only on the client width.
fn origin(pile: Pile, w: i32) -> (i32, i32) {
    let gap = ((w - 7 * art::W) / 8).max(2);
    let x = |column: i32| (w - 7 * art::W - 6 * gap) / 2 + column * (art::W + gap);
    match pile {
        Pile::Stock => (x(0), TOP),
        Pile::Waste => (x(1), TOP),
        Pile::Foundation(i) => (x(3 + i32::from(i)), TOP),
        Pile::Tableau(i) => (x(i32::from(i)), ROW),
    }
}

impl Patience {
    pub fn new(path: Option<PathBuf>) -> Self {
        let values = path.as_deref().map(games::load_values).unwrap_or_default();
        let get = |key: &str| {
            values
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.as_str())
        };
        let draw = if get("Draw") == Some("3") { 3 } else { 1 };
        let scoring = if get("Scoring") == Some("Cumulative") {
            Scoring::Cumulative
        } else {
            Scoring::Standard
        };
        let bank = get("Total").and_then(|v| v.parse().ok()).unwrap_or(0);
        let number = games::first_number(path.is_some());
        let deal = Deal::new(number, draw, scoring, bank);
        Self {
            path,
            deal,
            bank,
            held: None,
            cursor: Cursor {
                pile: Pile::Stock,
                count: 1,
            },
            carrying: None,
            keyboard: false,
            panel: None,
            now: 0,
            won_at: None,
        }
    }

    /// The game being played.
    pub fn deal(&self) -> &Deal {
        &self.deal
    }

    fn store(&mut self) {
        if self.deal.scoring == Scoring::Cumulative {
            self.bank = self.deal.table.score;
        }
        let Some(path) = &self.path else { return };
        let scoring = match self.deal.scoring {
            Scoring::Standard => "Standard",
            Scoring::Cumulative => "Cumulative",
        };
        let values = [
            ("Draw".into(), self.deal.draw.to_string()),
            ("Scoring".into(), scoring.into()),
            ("Total".into(), self.bank.to_string()),
        ];
        if let Err(error) = games::save_values(path, &values) {
            eprintln!("Could not save Janus Patience options. {error}");
        }
    }

    fn start(&mut self, number: u32, draw: usize, scoring: Scoring) {
        if self.deal.scoring == Scoring::Cumulative {
            self.bank = self.deal.table.score;
        }
        self.deal = Deal::new(number, draw, scoring, self.bank);
        self.held = None;
        self.carrying = None;
        self.won_at = None;
        self.cursor = Cursor {
            pile: Pile::Stock,
            count: 1,
        };
        self.store();
    }

    // Column offsets shrink so the longest column stays on screen.
    fn offsets(&self, column: usize, h: i32) -> (i32, i32) {
        let col = &self.deal.table.tableau[column];
        let up = (col.cards.len() - col.hidden).saturating_sub(1) as i32;
        let space = h - STATUS - ROW - art::H - 2;
        let mut down = 5;
        let mut fan = FAN;
        if up > 0 && col.hidden as i32 * down + up * fan > space {
            down = 3;
            fan = ((space - col.hidden as i32 * down) / up).clamp(9, FAN);
        }
        (down, fan)
    }

    fn card_y(&self, column: usize, index: usize, h: i32) -> i32 {
        let (down, fan) = self.offsets(column, h);
        let hidden = self.deal.table.tableau[column].hidden;
        ROW + index.min(hidden) as i32 * down + index.saturating_sub(hidden) as i32 * fan
    }

    // The pile under a point, and how many cards from its top that point is.
    fn hit(&self, x: i32, y: i32, w: i32, h: i32) -> Option<(Pile, usize)> {
        let inside = |(px, py): (i32, i32), extra: i32| {
            Rect::new(px, py, art::W + extra, art::H).contains(x, y)
        };
        if inside(origin(Pile::Stock, w), 0) {
            return Some((Pile::Stock, 1));
        }
        let shown = self.deal.draw.min(self.deal.table.waste.len()).max(1) as i32;
        if inside(origin(Pile::Waste, w), (shown - 1) * 14) {
            return Some((Pile::Waste, 1));
        }
        for i in 0..4 {
            if inside(origin(Pile::Foundation(i), w), 0) {
                return Some((Pile::Foundation(i), 1));
            }
        }
        for i in 0..7 {
            let left = origin(Pile::Tableau(i), w).0;
            if x < left || x >= left + art::W || y < ROW {
                continue;
            }
            let col = &self.deal.table.tableau[i as usize];
            let len = col.cards.len();
            if len == 0 {
                return (y < ROW + art::H).then_some((Pile::Tableau(i), 0));
            }
            if y >= self.card_y(i as usize, len - 1, h) + art::H {
                return None;
            }
            let index = (0..len)
                .rev()
                .find(|&n| y >= self.card_y(i as usize, n, h))?;
            return Some((Pile::Tableau(i), len - index));
        }
        None
    }

    fn after_move(&mut self) {
        self.carrying = None;
        self.cursor.count = 1;
        if self.deal.won() && self.won_at.is_none() {
            self.won_at = Some(self.now);
            self.store();
        }
    }

    fn drop_at(&mut self, held: Held, w: i32, h: i32) {
        // The pile under the middle of the leading card takes the run.
        let x = held.at.0 - held.grip.0 + art::W / 2;
        let y = held.at.1 - held.grip.1 + art::H / 4;
        let target = (0..7)
            .map(Pile::Tableau)
            .chain((0..4).map(Pile::Foundation))
            .find(|&pile| {
                let (px, py) = origin(pile, w);
                let tall = matches!(pile, Pile::Tableau(_));
                let height = if tall { h - py } else { art::H };
                Rect::new(px, py, art::W, height).contains(x, y)
            });
        if let Some(to) = target
            && self.deal.move_cards(held.from, held.count, to)
        {
            self.after_move();
        }
    }

    fn down(&mut self, x: i32, y: i32, clicks: u8, w: i32, h: i32) {
        self.keyboard = false;
        self.carrying = None;
        let Some((pile, count)) = self.hit(x, y, w, h) else {
            return;
        };
        if pile == Pile::Stock {
            self.deal.turn();
            return;
        }
        if self.deal.movable(pile, count).is_none() {
            return;
        }
        if clicks == 2 {
            if let Some(to) = self.deal.best_target(pile, count) {
                self.deal.move_cards(pile, count, to);
                self.after_move();
            }
            return;
        }
        let (mut px, mut py) = origin(pile, w);
        match pile {
            Pile::Tableau(i) => {
                let len = self.deal.table.tableau[i as usize].cards.len();
                py = self.card_y(i as usize, len - count, h);
            }
            Pile::Waste => {
                px += (self.deal.draw.min(self.deal.table.waste.len()) as i32 - 1) * 14;
            }
            _ => {}
        }
        self.held = Some(Held {
            from: pile,
            count,
            grip: ((x - px).clamp(0, art::W - 1), (y - py).clamp(0, art::H - 1)),
            at: (x, y),
            moved: false,
        });
    }

    // The keyboard cursor walks two rows laid out as seven columns.
    fn step(&mut self, dx: i32) {
        let pile = self.cursor.pile;
        self.cursor.count = 1;
        self.cursor.pile = match pile {
            Pile::Tableau(i) => Pile::Tableau((i32::from(i) + dx).rem_euclid(7) as u8),
            _ => {
                const TOP_ROW: [Pile; 6] = [
                    Pile::Stock,
                    Pile::Waste,
                    Pile::Foundation(0),
                    Pile::Foundation(1),
                    Pile::Foundation(2),
                    Pile::Foundation(3),
                ];
                let i = TOP_ROW.iter().position(|&p| p == pile).unwrap_or(0) as i32;
                TOP_ROW[(i + dx).rem_euclid(6) as usize]
            }
        };
    }

    fn up_key(&mut self) {
        let Pile::Tableau(i) = self.cursor.pile else {
            return;
        };
        // Reach one card deeper, and leave the column past the last face.
        if self.carrying.is_none()
            && self
                .deal
                .movable(self.cursor.pile, self.cursor.count + 1)
                .is_some()
        {
            self.cursor.count += 1;
        } else {
            self.cursor.count = 1;
            self.cursor.pile = match i {
                0 => Pile::Stock,
                1 | 2 => Pile::Waste,
                n => Pile::Foundation(n - 3),
            };
        }
    }

    fn down_key(&mut self) {
        match self.cursor.pile {
            Pile::Tableau(_) => self.cursor.count = self.cursor.count.max(2) - 1,
            Pile::Stock => self.cursor.pile = Pile::Tableau(0),
            Pile::Waste => self.cursor.pile = Pile::Tableau(1),
            Pile::Foundation(i) => self.cursor.pile = Pile::Tableau(i + 3),
        }
    }

    fn choose(&mut self) {
        let pile = self.cursor.pile;
        if let Some((from, count)) = self.carrying {
            if from == pile {
                self.carrying = None;
            } else if self.deal.move_cards(from, count, pile) {
                self.after_move();
            }
        } else if pile == Pile::Stock {
            self.deal.turn();
        } else if self.deal.movable(pile, self.cursor.count).is_some() {
            self.carrying = Some((pile, self.cursor.count));
        }
    }

    fn key(&mut self, key: Key, m: Mods) -> Action {
        // A key can move the cards under a drag, so it ends the drag.
        self.held = None;
        if m.shortcut() {
            return match key {
                Key::Char('z') => self.command("undo"),
                Key::Char('n') => self.command("new"),
                _ => Action::None,
            };
        }
        match key {
            Key::F(2) => return self.command("new"),
            Key::Backspace | Key::Char('u') => return self.command("undo"),
            _ => {}
        }
        if self.deal.won() {
            // Any other key ends the show early.
            self.won_at = self.won_at.map(|_| 0);
            self.now = self.now.max(SHOW);
            return Action::None;
        }
        match key {
            Key::Home => {
                self.cursor = Cursor {
                    pile: Pile::Stock,
                    count: 1,
                }
            }
            Key::Left => self.step(-1),
            Key::Right => self.step(1),
            Key::Up => self.up_key(),
            Key::Down => self.down_key(),
            Key::Char(c @ '1'..='7') => {
                self.cursor = Cursor {
                    pile: Pile::Tableau(c as u8 - b'1'),
                    count: 1,
                }
            }
            Key::Space | Key::Enter => self.choose(),
            Key::Escape => self.carrying = None,
            Key::Char('d') => {
                self.carrying = None;
                self.deal.turn();
            }
            Key::Char('f') => {
                if self.deal.send_home(self.cursor.pile) {
                    self.after_move();
                }
            }
            Key::Char('a') => return self.command("collect"),
            _ => return Action::None,
        }
        self.keyboard = true;
        Action::None
    }

    fn command(&mut self, command: &str) -> Action {
        let (number, draw, scoring) = (self.deal.number, self.deal.draw, self.deal.scoring);
        match command {
            "new" => self.start(number % 999_999 + 1, draw, scoring),
            "restart" => self.start(number, draw, scoring),
            "select" => {
                self.panel = Some(Panel::new(
                    "Select deal",
                    vec!["Every number is one fixed deal.".into()],
                    vec![("Deal number", number.to_string())],
                    &["Deal", "Cancel"],
                ));
            }
            "undo" => {
                self.carrying = None;
                self.cursor.count = 1;
                self.deal.undo();
            }
            "collect" => {
                self.carrying = None;
                if self.deal.collect() > 0 {
                    self.after_move();
                }
            }
            "draw1" if draw != 1 => self.start(number, 1, scoring),
            "draw3" if draw != 3 => self.start(number, 3, scoring),
            "standard" if scoring != Scoring::Standard => {
                self.start(number, draw, Scoring::Standard)
            }
            "cumulative" if scoring != Scoring::Cumulative => {
                self.start(number, draw, Scoring::Cumulative)
            }
            "zero" => {
                self.bank = 0;
                self.deal = Deal::new(number, draw, scoring, 0);
                self.won_at = None;
                self.carrying = None;
                self.store();
            }
            "exit" => return Action::Close,
            "about" => return Action::About,
            _ => {}
        }
        Action::None
    }

    fn outline(c: &mut Canvas, r: Rect, color: Color) {
        c.frame(r, color);
        c.frame(r.inset(1), color);
    }

    fn empty_slot(c: &mut Canvas, x: i32, y: i32, mark: &str) {
        let r = Rect::new(x, y, art::W, art::H);
        c.dotted(r, TEAL);
        c.dotted(r.inset(3), NIGHT);
        c.center(r, mark, Font::Arial16Bold, TEAL);
    }

    // Cards lifted by the pointer, which are not drawn in their pile.
    fn lifted(&self, pile: Pile) -> usize {
        self.held
            .filter(|held| held.from == pile && held.moved)
            .map_or(0, |held| held.count)
    }

    fn draw_table(&self, c: &mut Canvas, r: Rect) {
        let table = &self.deal.table;
        let at = |pile| {
            let (x, y) = origin(pile, r.w);
            (r.x + x, r.y + y)
        };

        let (x, y) = at(Pile::Stock);
        if table.stock.is_empty() {
            let mark = if table.waste.is_empty() || !self.deal.can_recycle() {
                "END"
            } else {
                "AGAIN"
            };
            Self::empty_slot(c, x, y, mark);
        } else {
            art::draw(c, x, y, None);
        }

        let (x, y) = at(Pile::Waste);
        let visible = table.waste.len() - self.lifted(Pile::Waste);
        Self::empty_slot(c, x, y, "");
        let first = visible.saturating_sub(self.deal.draw);
        for (i, &card) in table.waste[first..visible].iter().enumerate() {
            art::draw(c, x + i as i32 * 14, y, Some(card));
        }

        for i in 0..4 {
            let pile = Pile::Foundation(i);
            let (x, y) = at(pile);
            let cards = &table.foundations[i as usize];
            let visible = cards.len() - self.lifted(pile);
            match cards[..visible].last() {
                Some(&card) => art::draw(c, x, y, Some(card)),
                None => Self::empty_slot(c, x, y, "A"),
            }
        }

        for i in 0..7 {
            let pile = Pile::Tableau(i);
            let (x, _) = at(pile);
            let col = &table.tableau[i as usize];
            if col.cards.len() == self.lifted(pile) {
                Self::empty_slot(c, x, r.y + ROW, "K");
            }
            for (n, &card) in col.cards[..col.cards.len() - self.lifted(pile)]
                .iter()
                .enumerate()
            {
                let face = (n >= col.hidden).then_some(card);
                art::draw(c, x, r.y + self.card_y(i as usize, n, r.h), face);
            }
        }
    }

    // The outline around the top `count` cards of a pile.
    fn span(&self, pile: Pile, count: usize, r: Rect) -> Rect {
        let (mut x, mut y) = origin(pile, r.w);
        let mut height = art::H;
        match pile {
            Pile::Tableau(i) => {
                let len = self.deal.table.tableau[i as usize].cards.len();
                if len > 0 {
                    y = self.card_y(i as usize, len - count, r.h);
                    height = self.card_y(i as usize, len - 1, r.h) - y + art::H;
                }
            }
            Pile::Waste => {
                let shown = self.deal.draw.min(self.deal.table.waste.len()).max(1);
                x += (shown as i32 - 1) * 14;
            }
            _ => {}
        }
        Rect::new(r.x + x - 2, r.y + y - 2, art::W + 4, height + 4)
    }

    fn draw_held(&self, c: &mut Canvas, r: Rect) {
        let Some(held) = self.held.filter(|h| h.moved) else {
            return;
        };
        let Some(run) = self.deal.movable(held.from, held.count) else {
            return;
        };
        let fan = match held.from {
            Pile::Tableau(i) => self.offsets(i as usize, r.h).1,
            _ => FAN,
        };
        for (n, &card) in run.iter().enumerate() {
            art::draw(
                c,
                r.x + held.at.0 - held.grip.0,
                r.y + held.at.1 - held.grip.1 + n as i32 * fan,
                Some(card),
            );
        }
    }

    fn draw_status(&self, c: &mut Canvas, r: Rect) {
        let bar = Rect::new(r.x, r.bottom() - STATUS, r.w, STATUS);
        c.fill(bar, SILVER);
        c.fill(Rect::new(bar.x, bar.y, bar.w, 1), INK);
        let score = match self.deal.scoring {
            Scoring::Standard => format!("Score {}", self.deal.table.score),
            Scoring::Cumulative => format!("Total {}", self.deal.table.score),
        };
        let left = format!(
            "Deal {}   Draw {}   Moves {}",
            self.deal.number, self.deal.draw, self.deal.moves
        );
        c.text(bar.x + 8, bar.y + 2, &left, Font::System, INK);
        let x = bar.right() - 8 - Font::System.width(&score);
        c.text(x, bar.y + 2, &score, Font::System, INK);
    }

    // An original finish. Both faces of Janus get a ring: the deck leaves the
    // foundations, turns in two orbits running opposite ways, then settles
    // into a fan on each side of the bust while the bar over the text lifts.
    fn draw_show(&self, c: &mut Canvas, r: Rect, t: u64) {
        static BUST: LazyLock<Canvas> =
            LazyLock::new(|| janus(156, 208, &[NIGHT, TEAL, SLATE, SILVER, PAPER]));
        let (cx, cy) = (r.x + r.w / 2, r.y + (r.h - STATUS) / 2 - 24);
        c.blit(
            cx - BUST.w / 2,
            cy - BUST.h / 2,
            BUST.w,
            BUST.h,
            &BUST.pixels,
        );
        let seconds = t.min(SHOW) as f32 / 1000.0;
        let settle = ((t as f32 - 4200.0) / 1600.0).clamp(0.0, 1.0);
        let mut cards = Vec::with_capacity(52);
        for n in 0..52u8 {
            let card = Card(n);
            let ring = f32::from(n % 2);
            let slot = f32::from(n / 2);
            let launch = ((seconds - slot * 0.05) / 0.9).clamp(0.0, 1.0);
            let turn = if n % 2 == 0 { 1.0 } else { -1.0 };
            let angle = slot / 26.0 * std::f32::consts::TAU + turn * seconds * 1.3;
            let orbit = (
                cx as f32 + angle.cos() * (232.0 - ring * 70.0),
                cy as f32 + angle.sin() * (132.0 - ring * 40.0),
            );
            // Red suits settle left of the bust, black suits right.
            let side = if card.red() { -1.0 } else { 1.0 };
            let rest = (
                cx as f32 + side * (112.0 + f32::from(card.rank() - 1) * 13.0),
                cy as f32
                    + if matches!(card.suit(), 0 | 3) {
                        -46.0
                    } else {
                        46.0
                    }
                    - if card.suit() < 2 { 8.0 } else { -8.0 },
            );
            let (ex, ey) = (
                orbit.0 + (rest.0 - orbit.0) * settle,
                orbit.1 + (rest.1 - orbit.1) * settle,
            );
            let (fx, fy) = origin(Pile::Foundation(card.suit()), r.w);
            let (sx, sy) = (
                (r.x + fx + art::W / 2) as f32,
                (r.y + fy + art::H / 2) as f32,
            );
            let x = sx + (ex - sx) * launch;
            let y = sy + (ey - sy) * launch;
            let flip = (seconds * 4.0 + slot * 0.5).cos() * (1.0 - settle) + settle;
            // Rounded, so the settled cards land on whole pixels everywhere.
            cards.push((card, x.round() as i32, y.round() as i32, flip));
        }
        // The far side of each ring is painted first. Higher ranks go on top.
        if settle < 1.0 {
            cards.sort_by_key(|&(_, _, y, _)| y);
        }
        for (card, x, y, flip) in cards {
            let width = (flip.abs() * art::W as f32) as i32;
            let face = (flip >= 0.0).then_some(card);
            art::draw_turned(c, x - art::W / 2, y - art::H / 2, width, face);
        }
        let banner = Rect::new(cx - 168, r.bottom() - STATUS - 62, 336, 50);
        c.fill(banner, INK);
        c.frame(banner, CYAN);
        c.center(
            Rect::new(banner.x, banner.y + 6, banner.w, 18),
            "DECK DECLASSIFIED",
            Font::Arial16Bold,
            PAPER,
        );
        let line = format!(
            "Deal {} solved. {} {}. F2 deals again.",
            self.deal.number,
            if self.deal.scoring == Scoring::Cumulative {
                "Total"
            } else {
                "Score"
            },
            self.deal.table.score
        );
        let text = Rect::new(banner.x + 4, banner.y + 28, banner.w - 8, 16);
        c.center(text, &line, Font::System, CYAN);
        let lift = ((t.min(SHOW) as i32 - 4600) * 336 / 1200).clamp(0, 336);
        if lift < 336 {
            let cover = Rect::new(banner.x + lift, banner.y, banner.w - lift, banner.h);
            mosaic(c, cover, 10, 11, &[INK, SLATE, NIGHT, TEAL]);
        }
    }
}

impl App for Patience {
    fn title(&self) -> String {
        "Janus Patience".into()
    }

    fn menus(&self) -> Vec<Menu> {
        let cumulative = self.deal.scoring == Scoring::Cumulative;
        vec![
            (
                "&Game",
                vec![
                    Item::new("&Deal\tF2", "new"),
                    Item::new("&Restart this deal", "restart"),
                    Item::new("&Select deal...", "select"),
                    Item::sep(),
                    Item::new("&Undo\tCtrl+Z", "undo").enabled(self.deal.can_undo()),
                    Item::new("&Finish to foundations\tA", "collect").enabled(!self.deal.won()),
                    Item::sep(),
                    Item::new("E&xit", "exit"),
                ],
            ),
            (
                "&Options",
                vec![
                    Item::new("Draw &one", "draw1").checked(self.deal.draw == 1),
                    Item::new("Draw &three", "draw3").checked(self.deal.draw == 3),
                    Item::sep(),
                    Item::new("&Standard scoring", "standard").checked(!cumulative),
                    Item::new("&Cumulative scoring", "cumulative").checked(cumulative),
                    Item::new("&Zero the total", "zero").enabled(cumulative),
                ],
            ),
            (
                "&Help",
                vec![
                    Item::new("&Contents", "contents"),
                    Item::new("&Search for Help On...", "search"),
                    Item::new("&How to Use Help", "using_help"),
                    Item::sep(),
                    Item::new("&About Janus Patience...", "about"),
                ],
            ),
        ]
    }

    fn draw(&self, c: &mut Canvas, r: Rect, _active: bool, _now: u64) {
        // A dark table with a dot grid, as on the PlausibleOS desktop.
        c.fill(r, INK);
        for y in (r.y + 6..r.bottom()).step_by(12) {
            for x in (r.x + 6..r.right()).step_by(12) {
                c.pixel(x, y, NIGHT);
            }
        }
        if let Some(start) = self.won_at {
            self.draw_show(c, r, self.now.saturating_sub(start));
        } else {
            self.draw_table(c, r);
            if let Some((pile, count)) = self.carrying {
                Self::outline(c, self.span(pile, count, r), CYAN);
            }
            if self.keyboard {
                let count = self.cursor.count;
                let area = self.span(self.cursor.pile, count, r);
                let area = if self.carrying.is_some() {
                    area.inset(-2)
                } else {
                    area
                };
                Self::outline(c, area, YELLOW);
            }
            self.draw_held(c, r);
        }
        self.draw_status(c, r);
        if let Some(panel) = &self.panel {
            panel.draw(c, r);
        }
        c.preserve_rgb(r);
    }

    fn animating(&self) -> bool {
        self.won_at
            .is_some_and(|start| self.now.saturating_sub(start) < SHOW)
    }

    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Event::Tick(ms) = e {
            self.now = ms;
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

/// What is on the table, to tell what a move sounded like.
struct Sights {
    number: u32,
    won: bool,
    home: usize,
    stock: usize,
    columns: [usize; 7],
    held: bool,
}

impl Sights {
    fn since(self, old: Self) -> Option<Cue> {
        Some(if self.won && !old.won {
            Cue::Escaped
        } else if self.number != old.number || self.home + 1 < old.home {
            Cue::Deal
        } else if self.home > old.home {
            Cue::Home
        } else if self.stock != old.stock {
            Cue::Flip
        } else if self.columns != old.columns || self.home < old.home {
            Cue::Card
        } else if self.held && !old.held {
            Cue::Lift
        } else {
            return None;
        })
    }
}

impl Patience {
    fn sights(&self) -> Sights {
        let table = &self.deal.table;
        Sights {
            number: self.deal.number,
            won: self.deal.won(),
            home: table.foundations.iter().map(Vec::len).sum(),
            stock: table.stock.len(),
            columns: std::array::from_fn(|i| table.tableau[i].cards.len()),
            held: self.held.is_some() || self.carrying.is_some(),
        }
    }

    fn input(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Event::Command(command) = e {
            self.panel = None;
            self.held = None;
            return self.command(command);
        }
        if let Some(panel) = &mut self.panel {
            if let Some(button) = panel.event(&e, w, h) {
                let number = panel.value(0).max(1);
                self.panel = None;
                if button == 0 {
                    self.start(number, self.deal.draw, self.deal.scoring);
                }
            }
            return Action::None;
        }
        match e {
            Event::Down(x, y, Mouse::Left, _, clicks) if !self.deal.won() => {
                self.down(x, y, clicks, w, h)
            }
            Event::Down(x, y, Mouse::Right, ..) => {
                self.held = None;
                if let Some((pile, 1)) = self.hit(x, y, w, h)
                    && self.deal.send_home(pile)
                {
                    self.after_move();
                }
            }
            Event::Move(x, y, _) => {
                if let Some(held) = &mut self.held {
                    held.moved |= (x - held.at.0).abs() + (y - held.at.1).abs() > 2;
                    held.at = (x, y);
                }
            }
            Event::Up(x, y, Mouse::Left, _) => {
                if let Some(mut held) = self.held.take()
                    && held.moved
                {
                    held.at = (x, y);
                    self.drop_at(held, w, h);
                }
            }
            Event::Blur => self.held = None,
            Event::Key(key, m) => return self.key(key, m),
            _ => {}
        }
        Action::None
    }
}

impl Drop for Patience {
    fn drop(&mut self) {
        self.store();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_are_heard() {
        let mut game = Patience::new(None);
        crate::sound::heard();
        game.event(Event::Key(Key::F(2), Mods::default()), 600, 400);
        assert_eq!(crate::sound::heard(), [Cue::Deal]);
        let (x, y) = origin(Pile::Stock, 600);
        let down = Event::Down(x + 5, y + 5, Mouse::Left, Mods::default(), 1);
        game.event(down, 600, 400);
        assert_eq!(crate::sound::heard(), [Cue::Flip]);
        game.event(Event::Tick(40), 600, 400);
        assert!(crate::sound::heard().is_empty());
    }

    #[test]
    fn options_and_the_cumulative_total_persist() {
        let dir = std::env::temp_dir().join(format!("plausible-patience-{}", std::process::id()));
        let path = dir.join("PATIENCE.INI");
        {
            let mut game = Patience::new(Some(path.clone()));
            game.command("draw3");
            game.command("cumulative");
            game.event(Event::Key(Key::Char('d'), Mods::default()), 600, 400);
            assert_eq!(game.deal().table.score, -52);
        }
        let mut game = Patience::new(Some(path.clone()));
        assert_eq!(
            (
                game.deal().draw,
                game.deal().scoring,
                game.deal().table.score
            ),
            (3, Scoring::Cumulative, -52)
        );
        // Standard play leaves the total alone, and Zero clears it.
        game.command("standard");
        assert_eq!(game.deal().table.score, 0);
        game.command("cumulative");
        assert_eq!(game.deal().table.score, -52);
        game.command("zero");
        assert_eq!(game.deal().table.score, 0);
        drop(game);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
