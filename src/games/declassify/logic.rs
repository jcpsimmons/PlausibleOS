//! The mine-clearing genre as a classified page. Sealed cells are the mines.
//! No drawing and no clock.
use crate::games::rng::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub w: usize,
    pub h: usize,
    pub seals: usize,
}

impl Size {
    pub const BRIEF: Self = Self {
        w: 10,
        h: 8,
        seals: 10,
    };
    pub const DOSSIER: Self = Self {
        w: 16,
        h: 14,
        seals: 36,
    };
    pub const ARCHIVE: Self = Self {
        w: 28,
        h: 18,
        seals: 99,
    };
    /// Custom sizes stay inside what a 640 by 480 desktop can show. At
    /// least nine cells stay open.
    pub fn custom(w: usize, h: usize, seals: usize) -> Self {
        let w = w.clamp(8, 36);
        let h = h.clamp(6, 22);
        Self {
            w,
            h,
            seals: seals.clamp(1, w * h - 9),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Fresh,
    Playing,
    Won,
    Lost,
}

#[derive(Clone, Debug)]
pub struct Board {
    pub size: Size,
    pub number: u32,
    sealed: Vec<bool>,
    open: Vec<bool>,
    flag: Vec<bool>,
    pub state: State,
    /// The sealed cell that ended a lost game.
    pub leak: Option<usize>,
}

impl Board {
    pub fn new(size: Size, number: u32) -> Self {
        let n = size.w * size.h;
        Self {
            size,
            number,
            sealed: vec![false; n],
            open: vec![false; n],
            flag: vec![false; n],
            state: State::Fresh,
            leak: None,
        }
    }
    pub fn index(&self, x: usize, y: usize) -> usize {
        y * self.size.w + x
    }
    pub fn sealed(&self, i: usize) -> bool {
        self.sealed[i]
    }
    pub fn open(&self, i: usize) -> bool {
        self.open[i]
    }
    pub fn flagged(&self, i: usize) -> bool {
        self.flag[i]
    }
    pub fn over(&self) -> bool {
        matches!(self.state, State::Won | State::Lost)
    }
    /// Seals still unmarked. Negative when there are too many flags.
    pub fn unmarked(&self) -> i32 {
        self.size.seals as i32 - self.flag.iter().filter(|&&f| f).count() as i32
    }

    pub fn neighbors(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let (w, h) = (self.size.w as i32, self.size.h as i32);
        let (x, y) = (i as i32 % w, i as i32 / w);
        (-1..=1)
            .flat_map(move |dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
            .filter(move |&(a, b)| (a, b) != (x, y) && a >= 0 && b >= 0 && a < w && b < h)
            .map(move |(a, b)| (b * w + a) as usize)
    }
    pub fn adjacent(&self, i: usize) -> usize {
        self.neighbors(i).filter(|&n| self.sealed[n]).count()
    }

    // Seals are placed on the first reveal. The chosen cell and, when the
    // page has room, its neighbors stay clear, so the first click opens.
    fn seal(&mut self, first: usize) {
        let mut safe: Vec<usize> = self.neighbors(first).collect();
        safe.push(first);
        let n = self.sealed.len();
        if n - safe.len() < self.size.seals {
            safe = vec![first];
        }
        let mut cells: Vec<usize> = (0..n).filter(|i| !safe.contains(i)).collect();
        Rng::new((u64::from(self.number) << 16) | first as u64).shuffle(&mut cells);
        for &i in &cells[..self.size.seals] {
            self.sealed[i] = true;
        }
        self.state = State::Playing;
    }

    fn lose(&mut self, i: usize) {
        self.leak = Some(i);
        self.state = State::Lost;
    }

    // An explicit stack: a large empty page cannot overflow the call stack.
    fn flood(&mut self, start: usize) {
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            if self.open[i] || self.flag[i] {
                continue;
            }
            self.open[i] = true;
            if self.adjacent(i) == 0 {
                stack.extend(self.neighbors(i));
            }
        }
    }

    fn check_win(&mut self) {
        let open = self.open.iter().filter(|&&o| o).count();
        if self.state == State::Playing && open == self.open.len() - self.size.seals {
            self.state = State::Won;
            self.flag.clone_from(&self.sealed);
        }
    }

    pub fn reveal(&mut self, i: usize) {
        if self.over() || self.flag[i] || self.open[i] {
            return;
        }
        if self.state == State::Fresh {
            self.seal(i);
        }
        if self.sealed[i] {
            self.lose(i);
        } else {
            self.flood(i);
            self.check_win();
        }
    }

    pub fn toggle_flag(&mut self, i: usize) {
        if !self.over() && !self.open[i] {
            self.flag[i] = !self.flag[i];
        }
    }

    /// On an open number whose flags match it, open every other neighbor.
    /// A wrong flag means one of those neighbors is sealed, which loses.
    pub fn chord(&mut self, i: usize) {
        if self.over() || !self.open[i] || self.adjacent(i) == 0 {
            return;
        }
        if self.neighbors(i).filter(|&n| self.flag[n]).count() != self.adjacent(i) {
            return;
        }
        for n in self.neighbors(i) {
            if !self.flag[n] && !self.open[n] {
                if self.sealed[n] {
                    return self.lose(n);
                }
                self.flood(n);
            }
        }
        self.check_win();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_is_seeded_and_the_first_reveal_opens() {
        for number in 1..200 {
            let mut b = Board::new(Size::BRIEF, number);
            let first = (number as usize * 7) % 80;
            b.reveal(first);
            assert_eq!(b.adjacent(first), 0);
            assert!(!b.sealed(first) && b.open(first) && b.state != State::Lost);
            assert_eq!((0..80).filter(|&i| b.sealed(i)).count(), 10);
            let mut again = Board::new(Size::BRIEF, number);
            again.reveal(first);
            assert_eq!(b.sealed, again.sealed);
        }
        // Too dense to clear the neighbors: only the chosen cell is promised.
        for number in 1..50 {
            let size = Size::custom(8, 6, 999);
            assert_eq!(size.seals, 39);
            let mut b = Board::new(Size { seals: 47, ..size }, number);
            b.reveal(20);
            assert!(!b.sealed(20));
            assert_eq!(b.state, State::Won);
        }
    }

    fn fixed(sealed: &[usize]) -> Board {
        let mut b = Board::new(
            Size {
                w: 8,
                h: 6,
                seals: sealed.len(),
            },
            1,
        );
        for &i in sealed {
            b.sealed[i] = true;
        }
        b.state = State::Playing;
        b
    }

    #[test]
    fn flood_stops_at_numbers_and_flags() {
        // A wall down column 3.
        let mut b = fixed(&[3, 11, 19, 27, 35, 43]);
        b.flag[8] = true;
        b.reveal(0);
        for i in 0..48 {
            assert_eq!(b.open(i), i % 8 < 3 && i != 8, "cell {i}");
        }
        assert_eq!(b.state, State::Playing);
        b.reveal(7);
        assert_eq!(b.state, State::Playing, "the flagged cell is still closed");
        b.toggle_flag(8);
        b.reveal(8);
        assert_eq!(b.state, State::Won);
        assert_eq!(b.unmarked(), 0);
    }

    #[test]
    fn chord_needs_matching_flags_and_a_wrong_flag_leaks() {
        let mut b = fixed(&[0, 47]);
        b.reveal(1);
        assert_eq!(b.adjacent(1), 1);
        b.chord(1);
        assert!(!b.open(9), "no flags, no chord");
        b.toggle_flag(0);
        b.chord(1);
        assert!(b.open(9) && b.open(2));
        assert_ne!(b.state, State::Lost);
        let mut wrong = fixed(&[0, 47]);
        wrong.reveal(1);
        wrong.toggle_flag(2);
        wrong.chord(1);
        assert_eq!((wrong.state, wrong.leak), (State::Lost, Some(0)));
    }

    #[test]
    fn win_and_lose_freeze_the_board() {
        let mut b = fixed(&[0]);
        b.reveal(0);
        assert_eq!((b.state, b.leak), (State::Lost, Some(0)));
        b.reveal(1);
        b.toggle_flag(1);
        assert!(!b.open(1) && !b.flagged(1));
        let mut b = fixed(&[0]);
        b.reveal(47);
        assert_eq!(b.state, State::Won);
        assert!(b.flagged(0));
    }

    #[test]
    fn custom_sizes_are_clamped() {
        assert_eq!(
            Size::custom(0, 0, 0),
            Size {
                w: 8,
                h: 6,
                seals: 1
            }
        );
        assert_eq!(Size::custom(999, 999, 9999).seals, 36 * 22 - 9);
    }
}
