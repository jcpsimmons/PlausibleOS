//! Klondike rules and scoring, with no drawing and no clock.
use crate::games::rng::Rng;

/// 0 to 51: clubs, diamonds, hearts, spades, each ace to king.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Card(pub u8);

impl Card {
    pub fn new(suit: u8, rank: u8) -> Self {
        Self(suit * 13 + rank - 1)
    }
    pub fn suit(self) -> u8 {
        self.0 / 13
    }
    /// 1 is the ace and 13 the king.
    pub fn rank(self) -> u8 {
        self.0 % 13 + 1
    }
    pub fn red(self) -> bool {
        matches!(self.suit(), 1 | 2)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pile {
    Stock,
    Waste,
    Foundation(u8),
    Tableau(u8),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Column {
    pub cards: Vec<Card>,
    /// How many cards at the bottom of the column are face down.
    pub hidden: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scoring {
    /// Points for progress. Each deal starts at zero.
    #[default]
    Standard,
    /// A running total across deals: each deal costs 52, each card on a
    /// foundation pays 5, and the stock allows one pass per card drawn.
    Cumulative,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub stock: Vec<Card>,
    pub waste: Vec<Card>,
    pub foundations: [Vec<Card>; 4],
    pub tableau: [Column; 7],
    pub score: i32,
    pub passes: u32,
}

#[derive(Clone, Debug)]
pub struct Deal {
    pub table: Table,
    pub number: u32,
    pub draw: usize,
    pub scoring: Scoring,
    pub moves: u32,
    started: bool,
    history: Vec<Table>,
}

pub const DEAL_COST: i32 = 52;

impl Deal {
    /// `carried` is the cumulative total brought from earlier deals.
    pub fn new(number: u32, draw: usize, scoring: Scoring, carried: i32) -> Self {
        let mut deck: Vec<Card> = (0..52).map(Card).collect();
        Rng::new(number.into()).shuffle(&mut deck);
        let tableau = std::array::from_fn(|i| Column {
            cards: deck.split_off(deck.len() - i - 1),
            hidden: i,
        });
        Self {
            table: Table {
                stock: deck,
                waste: Vec::new(),
                foundations: Default::default(),
                tableau,
                score: if scoring == Scoring::Cumulative {
                    carried
                } else {
                    0
                },
                passes: 0,
            },
            number,
            draw: draw.clamp(1, 3),
            scoring,
            moves: 0,
            started: false,
            history: Vec::new(),
        }
    }

    pub fn won(&self) -> bool {
        self.table.foundations.iter().all(|f| f.len() == 13)
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty() && !self.won()
    }

    fn pile(&self, pile: Pile) -> &[Card] {
        match pile {
            Pile::Stock => &self.table.stock,
            Pile::Waste => &self.table.waste,
            Pile::Foundation(i) => &self.table.foundations[i as usize],
            Pile::Tableau(i) => &self.table.tableau[i as usize].cards,
        }
    }

    /// The top `count` cards of a pile, if the rules let them be picked up.
    pub fn movable(&self, from: Pile, count: usize) -> Option<&[Card]> {
        let cards = self.pile(from);
        let allowed = match from {
            Pile::Stock => 0,
            Pile::Waste | Pile::Foundation(_) => cards.len().min(1),
            Pile::Tableau(i) => cards.len() - self.table.tableau[i as usize].hidden,
        };
        (count >= 1 && count <= allowed).then(|| &cards[cards.len() - count..])
    }

    pub fn can_move(&self, from: Pile, count: usize, to: Pile) -> bool {
        if from == to || self.won() {
            return false;
        }
        let Some(run) = self.movable(from, count) else {
            return false;
        };
        let lead = run[0];
        match to {
            Pile::Foundation(i) => {
                count == 1
                    && !matches!(from, Pile::Foundation(_))
                    && match self.table.foundations[i as usize].last() {
                        Some(top) => top.suit() == lead.suit() && top.rank() + 1 == lead.rank(),
                        None => lead.rank() == 1,
                    }
            }
            Pile::Tableau(i) => match self.table.tableau[i as usize].cards.last() {
                Some(top) => top.red() != lead.red() && top.rank() == lead.rank() + 1,
                None => lead.rank() == 13,
            },
            Pile::Stock | Pile::Waste => false,
        }
    }

    // The cumulative buy-in is charged once, on the first action, so it is
    // part of every undo snapshot and an undo cannot refund it.
    fn remember(&mut self) {
        if !self.started && self.scoring == Scoring::Cumulative {
            self.table.score -= DEAL_COST;
        }
        self.started = true;
        self.history.push(self.table.clone());
        self.moves += 1;
    }

    fn award(&mut self, points: i32) {
        self.table.score += points;
        if self.scoring == Scoring::Standard {
            self.table.score = self.table.score.max(0);
        }
    }

    pub fn move_cards(&mut self, from: Pile, count: usize, to: Pile) -> bool {
        if !self.can_move(from, count, to) {
            return false;
        }
        self.remember();
        let source = match from {
            Pile::Waste => &mut self.table.waste,
            Pile::Foundation(i) => &mut self.table.foundations[i as usize],
            Pile::Tableau(i) => &mut self.table.tableau[i as usize].cards,
            Pile::Stock => unreachable!("the stock is never movable"),
        };
        let run = source.split_off(source.len() - count);
        match to {
            Pile::Foundation(i) => self.table.foundations[i as usize].extend(run),
            Pile::Tableau(i) => self.table.tableau[i as usize].cards.extend(run),
            Pile::Stock | Pile::Waste => unreachable!("never a destination"),
        }
        let standard = self.scoring == Scoring::Standard;
        match (from, to) {
            (Pile::Waste | Pile::Tableau(_), Pile::Foundation(_)) => {
                self.award(if standard { 10 } else { 5 })
            }
            (Pile::Foundation(_), _) => self.award(if standard { -15 } else { -5 }),
            (Pile::Waste, Pile::Tableau(_)) if standard => self.award(5),
            _ => {}
        }
        if let Pile::Tableau(i) = from {
            let column = &mut self.table.tableau[i as usize];
            if column.hidden > 0 && column.hidden == column.cards.len() {
                column.hidden -= 1;
                if standard {
                    self.award(5);
                }
            }
        }
        true
    }

    pub fn can_recycle(&self) -> bool {
        self.scoring == Scoring::Standard || self.table.passes as usize + 1 < self.draw
    }

    /// Turn cards onto the waste, or gather the waste when the stock is empty.
    pub fn turn(&mut self) -> bool {
        if self.won() {
            return false;
        }
        if self.table.stock.is_empty() {
            if self.table.waste.is_empty() || !self.can_recycle() {
                return false;
            }
            self.remember();
            self.table.stock = std::mem::take(&mut self.table.waste);
            self.table.stock.reverse();
            self.table.passes += 1;
            if self.scoring == Scoring::Standard {
                self.award(if self.draw == 1 { -100 } else { -20 });
            }
        } else {
            self.remember();
            for _ in 0..self.draw {
                let Some(card) = self.table.stock.pop() else {
                    break;
                };
                self.table.waste.push(card);
            }
        }
        true
    }

    /// Send the top card of a pile to whichever foundation takes it.
    pub fn send_home(&mut self, from: Pile) -> bool {
        (0..4).any(|i| self.move_cards(from, 1, Pile::Foundation(i)))
    }

    /// Where a double-click puts the picked cards: a foundation first, then
    /// the leftmost column that helps.
    pub fn best_target(&self, from: Pile, count: usize) -> Option<Pile> {
        let home = (0..4).map(Pile::Foundation);
        let columns = (0..7).map(Pile::Tableau);
        home.chain(columns).find(|&to| {
            // Moving a whole king column to another empty column gains nothing.
            let idle = matches!((from, to), (Pile::Tableau(a), Pile::Tableau(b))
                if self.table.tableau[a as usize].cards.len() == count
                    && self.table.tableau[b as usize].cards.is_empty());
            !idle && self.can_move(from, count, to)
        })
    }

    /// Move every card that can go to a foundation, repeatedly.
    pub fn collect(&mut self) -> usize {
        let mut sent = 0;
        loop {
            let from = std::iter::once(Pile::Waste).chain((0..7).map(Pile::Tableau));
            let before = sent;
            for pile in from {
                sent += usize::from(self.send_home(pile));
            }
            if sent == before {
                return sent;
            }
        }
    }

    pub fn undo(&mut self) -> bool {
        if !self.can_undo() {
            return false;
        }
        self.table = self.history.pop().expect("checked");
        self.moves += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty(scoring: Scoring) -> Deal {
        let mut d = Deal::new(1, 1, scoring, 0);
        d.table.stock.clear();
        d.table.tableau = Default::default();
        d
    }
    const CLUBS: u8 = 0;
    const HEARTS: u8 = 2;
    const SPADES: u8 = 3;

    #[test]
    fn deal_is_seeded_and_complete() {
        let d = Deal::new(42, 3, Scoring::Standard, 9);
        assert_eq!(d.table, Deal::new(42, 3, Scoring::Standard, 0).table);
        assert_ne!(d.table, Deal::new(43, 3, Scoring::Standard, 0).table);
        assert_eq!(d.table.stock.len(), 24);
        let mut all = d.table.stock.clone();
        for (i, col) in d.table.tableau.iter().enumerate() {
            assert_eq!((col.cards.len(), col.hidden), (i + 1, i));
            all.extend(&col.cards);
        }
        all.sort_by_key(|c| c.0);
        assert_eq!(all, (0..52).map(Card).collect::<Vec<_>>());
    }

    #[test]
    fn legal_moves() {
        let mut d = empty(Scoring::Standard);
        d.table.tableau[0].cards = vec![Card::new(CLUBS, 9)];
        d.table.tableau[1].cards = vec![Card::new(HEARTS, 8)];
        d.table.tableau[2].cards = vec![Card::new(SPADES, 8)];
        d.table.waste = vec![Card::new(HEARTS, 1)];
        assert!(d.can_move(Pile::Tableau(1), 1, Pile::Tableau(0)));
        assert!(!d.can_move(Pile::Tableau(2), 1, Pile::Tableau(0)));
        assert!(
            !d.can_move(Pile::Tableau(1), 1, Pile::Tableau(3)),
            "king only"
        );
        assert!(!d.can_move(Pile::Tableau(1), 1, Pile::Foundation(0)));
        assert!(d.can_move(Pile::Waste, 1, Pile::Foundation(3)));
        assert!(d.move_cards(Pile::Tableau(1), 1, Pile::Tableau(0)));
        // The pair now moves as a run, but not onto a foundation.
        assert!(d.movable(Pile::Tableau(0), 2).is_some());
        assert!(d.movable(Pile::Tableau(0), 3).is_none());
        assert!(!d.can_move(Pile::Tableau(0), 2, Pile::Foundation(0)));
        assert!(d.movable(Pile::Stock, 1).is_none());
    }

    #[test]
    fn standard_scoring_turns_cards_and_undoes() {
        let mut d = empty(Scoring::Standard);
        d.table.tableau[0] = Column {
            cards: vec![Card::new(CLUBS, 5), Card::new(HEARTS, 1)],
            hidden: 1,
        };
        d.table.waste = vec![Card::new(SPADES, 13)];
        let before = d.table.clone();
        assert!(d.send_home(Pile::Tableau(0)));
        assert_eq!((d.table.score, d.table.tableau[0].hidden), (15, 0));
        assert!(d.move_cards(Pile::Waste, 1, Pile::Tableau(1)));
        assert_eq!(d.table.score, 20);
        assert!(!d.move_cards(Pile::Foundation(0), 1, Pile::Tableau(1)));
        assert!(d.undo() && d.undo());
        assert_eq!(d.table, before);
        assert!(!d.undo());
    }

    #[test]
    fn standard_recycle_penalty_never_goes_below_zero() {
        let mut d = Deal::new(3, 1, Scoring::Standard, 0);
        for _ in 0..25 {
            assert!(d.turn());
        }
        assert_eq!((d.table.passes, d.table.score), (1, 0));
        assert_eq!(d.table.stock.len(), 24);
    }

    #[test]
    fn cumulative_carries_charges_once_and_limits_passes() {
        let mut d = Deal::new(3, 1, Scoring::Cumulative, 100);
        assert_eq!(d.table.score, 100);
        for _ in 0..24 {
            assert!(d.turn());
        }
        assert_eq!(d.table.score, 48);
        assert!(!d.turn(), "one card a turn allows one pass");
        while d.undo() {}
        assert_eq!(d.table.score, 48, "undo does not refund the deal");
        let mut three = Deal::new(3, 3, Scoring::Cumulative, 0);
        let mut recycles = 0;
        loop {
            let empty = three.table.stock.is_empty();
            if !three.turn() {
                break;
            }
            recycles += usize::from(empty);
        }
        assert_eq!(recycles, 2);
    }

    #[test]
    fn draw_three_turns_three_and_keeps_order() {
        let mut d = Deal::new(5, 3, Scoring::Standard, 0);
        let top: Vec<Card> = d.table.stock.iter().rev().take(3).copied().collect();
        assert!(d.turn());
        assert_eq!(d.table.waste, top);
        for _ in 0..7 {
            assert!(d.turn());
        }
        assert!(d.table.stock.is_empty());
        let stock = Deal::new(5, 3, Scoring::Standard, 0).table.stock;
        assert!(d.turn());
        assert_eq!(d.table.stock, stock);
    }

    #[test]
    fn collect_wins() {
        let mut d = empty(Scoring::Standard);
        for suit in 0..4 {
            d.table.tableau[suit as usize].cards =
                (1..=13).rev().map(|r| Card::new(suit, r)).collect();
        }
        assert!(!d.won());
        assert_eq!(d.collect(), 52);
        assert!(d.won() && !d.can_undo() && !d.turn());
        assert_eq!(d.table.score, 520);
    }
}
