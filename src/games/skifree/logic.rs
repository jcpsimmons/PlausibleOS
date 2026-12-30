//! The rules of Plausible Ski. Dario descends the cold aisle of a data
//! center: server racks and GPU dies are the trees and rocks, tokens and
//! gates pay out, and at 2000 m the Thermal Yeti wakes and gives chase.
//! Reach 3000 m and the run is yours. No drawing and no clock live here: a
//! seed and the keys held on each step decide everything.
use crate::games::rng::Rng;

/// Width of the aisle in pixels, the client width.
pub const VIEW_W: i32 = 616;
/// Height of the scene above the status bar.
pub const SCENE_H: i32 = 394;
/// Height of the status bar along the bottom of the client.
pub const BAR_H: i32 = 22;
/// The skier's row on screen, in scene pixels.
pub const SKIER_Y: f32 = 236.0;
/// The distance at which the Thermal Yeti wakes.
pub const YETI_AT: f32 = 2000.0;
/// The exit gate, the end of the run.
pub const EXIT_AT: f32 = 3000.0;

pub const BASE_SPEED: f32 = 120.0;
pub const TUCK_SPEED: f32 = 190.0;
pub const BRAKE_SPEED: f32 = 60.0;
pub const THROTTLE_SPEED: f32 = 42.0;
pub const STEER_SPEED: f32 = 126.0;
pub const ACCEL: f32 = 170.0;
pub const DECEL: f32 = 300.0;
/// Heat gained per second while tucking, and lost while not.
pub const HEAT_UP: f32 = 26.0;
pub const HEAT_DOWN: f32 = 16.0;
/// Seconds the chip stays throttled once the gauge is full.
pub const THROTTLE_TIME: f32 = 1.5;
/// The yeti's closing speed and how fast he can follow sideways.
pub const YETI_SPEED: f32 = 150.0;
pub const YETI_STEER: f32 = 104.0;
/// How far up the aisle the yeti wakes when the run passes 2000 m.
pub const YETI_SPAWN_GAP: f32 = 208.0;
/// Seconds a crash costs, and the grace that follows it.
pub const CRASH_TIME: f32 = 1.2;
pub const GRACE_TIME: f32 = 1.0;

pub const GATE_BONUS: u32 = 150;
pub const TOKEN_BONUS: u32 = 100;

/// How far below the skier a row is placed before it scrolls into view.
const LOOKAHEAD: f32 = (SCENE_H as f32 - SKIER_Y) + 120.0;
/// Half the clear corridor left through every row.
const LANE_CLEAR: f32 = 46.0;
/// Half the width of a gate's opening.
pub const GATE_GAP: f32 = 46.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Rack,
    Gpu,
    Cold,
    Hot,
    FlagOpenAi,
    FlagAnthropic,
    TokenOpenAi,
    TokenClaude,
}

impl Kind {
    /// Width and height of the sprite, in pixels.
    pub fn size(self) -> (i32, i32) {
        match self {
            Self::Rack => (26, 40),
            Self::Gpu => (28, 20),
            Self::Cold => (69, 29),
            Self::Hot => (63, 29),
            Self::FlagOpenAi => (67, 41),
            Self::FlagAnthropic => (85, 41),
            Self::TokenOpenAi | Self::TokenClaude => (32, 32),
        }
    }

    pub fn is_gate(self) -> bool {
        matches!(
            self,
            Self::Cold | Self::Hot | Self::FlagOpenAi | Self::FlagAnthropic
        )
    }

    pub fn is_token(self) -> bool {
        matches!(self, Self::TokenOpenAi | Self::TokenClaude)
    }
}

/// A thing standing in the aisle. (x, y) is its top left corner in world
/// pixels; y is also the distance down the slope, one pixel to the metre.
#[derive(Clone, Debug)]
pub struct Ent {
    pub kind: Kind,
    pub x: f32,
    pub y: f32,
    /// The corridor the row was laid around.
    pub lane: f32,
    pub taken: bool,
}

impl Ent {
    pub fn w(&self) -> f32 {
        self.kind.size().0 as f32
    }
    pub fn h(&self) -> f32 {
        self.kind.size().1 as f32
    }
    /// The box that stops a skier: the body of a rack or die, or a sign's post.
    pub fn solid(&self) -> Option<(f32, f32, f32, f32)> {
        match self.kind {
            Kind::Rack => Some((self.x + 3.0, self.y + 6.0, self.w() - 6.0, self.h() - 10.0)),
            Kind::Gpu => Some((self.x + 2.0, self.y + 2.0, self.w() - 4.0, self.h() - 5.0)),
            Kind::Cold | Kind::Hot | Kind::FlagOpenAi | Kind::FlagAnthropic => Some((
                self.x + self.w() / 2.0 - 3.0,
                self.y + self.h() - 13.0,
                6.0,
                13.0,
            )),
            _ => None,
        }
    }
}

/// A pair of signs to ski between, worth a bonus when crossed in the gap.
#[derive(Clone, Debug)]
pub struct Gate {
    pub lo: f32,
    pub hi: f32,
    pub cross_y: f32,
    pub done: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Yeti {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Playing,
    Escaped,
    Caught,
}

/// The keys held over a step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys {
    pub left: bool,
    pub right: bool,
    pub tuck: bool,
    pub brake: bool,
}

pub struct Run {
    pub seed: u32,
    pub state: State,
    rng: Rng,
    /// The skier's position: x across the aisle, y the distance in metres.
    pub x: f32,
    pub y: f32,
    pub speed: f32,
    /// The thermal gauge, 0 to 100.
    pub heat: f32,
    /// Seconds left throttled, and seconds left of a crash and its grace.
    pub throttle: f32,
    pub crash: f32,
    pub grace: f32,
    pub tokens: u32,
    pub gates: u32,
    pub falls: u32,
    pub ents: Vec<Ent>,
    pub gate_list: Vec<Gate>,
    pub yeti: Option<Yeti>,
    lane: f32,
    next_row: f32,
}

/// The temperature the gauge reads, for the status bar.
pub fn temp_c(heat: f32) -> u32 {
    40 + (heat.clamp(0.0, 100.0) * 0.9) as u32
}

impl Run {
    pub fn new(seed: u32) -> Self {
        let mut run = Self {
            seed,
            state: State::Playing,
            rng: Rng::new(u64::from(seed) ^ 0x5c1f_4ee5_0bad_f00d),
            x: VIEW_W as f32 / 2.0,
            y: 0.0,
            speed: BASE_SPEED,
            heat: 0.0,
            throttle: 0.0,
            crash: 0.0,
            grace: 0.0,
            tokens: 0,
            gates: 0,
            falls: 0,
            ents: Vec::new(),
            gate_list: Vec::new(),
            yeti: None,
            lane: VIEW_W as f32 / 2.0,
            next_row: 240.0,
        };
        run.rows();
        run
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = (self.rng.next() % 10_000) as f32 / 10_000.0;
        lo + unit * (hi - lo)
    }

    /// Whole metres skied.
    pub fn metres(&self) -> u32 {
        self.y.max(0.0) as u32
    }

    /// Metres, tokens and gates together.
    pub fn score(&self) -> u32 {
        self.metres() + self.tokens * TOKEN_BONUS + self.gates * GATE_BONUS
    }

    pub fn over(&self) -> bool {
        self.state != State::Playing
    }

    pub fn throttled(&self) -> bool {
        self.throttle > 0.0
    }

    /// The skier's box: the skis and body, around the anchor at their feet.
    pub fn skier_box(&self) -> (f32, f32, f32, f32) {
        (self.x - 8.0, self.y - 12.0, 16.0, 16.0)
    }

    fn overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
        a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
    }

    /// Fill the aisle ahead, keeping a corridor open at `lane`.
    fn rows(&mut self) {
        let until = self.y + LOOKAHEAD;
        while self.next_row < until {
            let row = self.next_row;
            self.lane = (self.lane + self.range(-34.0, 34.0)).clamp(92.0, VIEW_W as f32 - 92.0);
            let roll = self.rng.next() % 100;
            if roll < 22 {
                self.add_gate(row);
            } else if roll < 45 {
                self.add_tokens(row);
            } else {
                self.add_obstacles(row);
            }
            self.next_row += self.range(66.0, 108.0);
        }
    }

    fn add_gate(&mut self, row: f32) {
        let (left, right) = if self.rng.next().is_multiple_of(2) {
            (Kind::Cold, Kind::Hot)
        } else {
            (Kind::FlagOpenAi, Kind::FlagAnthropic)
        };
        let (lw, lh) = left.size();
        let (rw, rh) = right.size();
        let gap = GATE_GAP;
        let lx = (self.lane - gap - lw as f32).max(4.0);
        let rx = (self.lane + gap).min(VIEW_W as f32 - rw as f32 - 4.0);
        let top = row - 8.0;
        let lane = self.lane;
        self.ents.push(Ent {
            kind: left,
            x: lx,
            y: top,
            lane,
            taken: false,
        });
        self.ents.push(Ent {
            kind: right,
            x: rx,
            y: row - (rh - lh) as f32 * 0.5 - 8.0,
            lane,
            taken: false,
        });
        self.gate_list.push(Gate {
            lo: lx + lw as f32,
            hi: rx,
            cross_y: top + lh as f32 * 0.6,
            done: false,
        });
    }

    fn add_tokens(&mut self, row: f32) {
        let count = 1 + (self.rng.next() % 2) as usize;
        for n in 0..count {
            let kind = if self.rng.next().is_multiple_of(2) {
                Kind::TokenClaude
            } else {
                Kind::TokenOpenAi
            };
            let (w, _) = kind.size();
            let x = if n == 0 {
                (self.lane - w as f32 / 2.0 + self.range(-14.0, 14.0))
                    .clamp(6.0, VIEW_W as f32 - w as f32 - 6.0)
            } else {
                self.range(8.0, VIEW_W as f32 - w as f32 - 8.0)
            };
            self.ents.push(Ent {
                kind,
                x,
                y: row - 12.0,
                lane: self.lane,
                taken: false,
            });
        }
    }

    fn add_obstacles(&mut self, row: f32) {
        let count = 2 + (self.rng.next() % 3) as usize;
        let lane = self.lane;
        let mut placed: Vec<(f32, f32)> = Vec::new();
        for _ in 0..count {
            let kind = if self.rng.next().is_multiple_of(3) {
                Kind::Gpu
            } else {
                Kind::Rack
            };
            let (w, _) = kind.size();
            let w = w as f32;
            let mut found = None;
            for _ in 0..12 {
                let try_x = self.range(24.0, VIEW_W as f32 - w - 24.0);
                let centre = try_x + w / 2.0;
                // The corridor at the lane always stays open, and two things
                // in the same row never stand on each other.
                let near_lane = (centre - lane).abs() < LANE_CLEAR + w / 2.0;
                let clash = placed
                    .iter()
                    .any(|&(px, pw)| try_x < px + pw + 12.0 && px < try_x + w + 12.0);
                if !near_lane && !clash {
                    found = Some(try_x);
                    break;
                }
            }
            if let Some(x) = found {
                placed.push((x, w));
                let y = row - 6.0 - self.range(0.0, 14.0);
                self.ents.push(Ent {
                    kind,
                    x,
                    y,
                    lane,
                    taken: false,
                });
            }
        }
        // A token on the lane gives the skier something to aim for.
        if self.rng.next().is_multiple_of(3) {
            let kind = if self.rng.next().is_multiple_of(2) {
                Kind::TokenClaude
            } else {
                Kind::TokenOpenAi
            };
            self.ents.push(Ent {
                kind,
                x: (lane - 16.0).clamp(6.0, VIEW_W as f32 - 38.0),
                y: row - 18.0,
                lane,
                taken: false,
            });
        }
    }

    /// Advance the run by `dt` seconds with the keys held.
    pub fn step(&mut self, keys: Keys, dt: f32) {
        if self.state != State::Playing || dt <= 0.0 {
            return;
        }
        let dt = dt.min(0.1);
        self.grace = (self.grace - dt).max(0.0);

        if self.crash > 0.0 {
            self.crash -= dt;
            self.speed = 0.0;
            self.heat = (self.heat - HEAT_DOWN * dt).max(0.0);
            self.throttle = (self.throttle - dt).max(0.0);
            if self.crash <= 0.0 {
                self.crash = 0.0;
                self.grace = GRACE_TIME;
                self.speed = BASE_SPEED * 0.5;
            }
            self.move_yeti(dt);
            return;
        }

        // The chip: tucking heats it, a full gauge throttles the skier.
        let target = if self.throttle > 0.0 {
            self.throttle -= dt;
            self.heat = (self.heat - 70.0 * dt).max(0.0);
            if self.throttle <= 0.0 {
                self.throttle = 0.0;
                self.heat = 0.0;
            }
            THROTTLE_SPEED
        } else if keys.tuck {
            self.heat += HEAT_UP * dt;
            if self.heat >= 100.0 {
                self.heat = 100.0;
                self.throttle = THROTTLE_TIME;
                THROTTLE_SPEED
            } else {
                TUCK_SPEED
            }
        } else if keys.brake {
            self.heat = (self.heat - HEAT_DOWN * dt).max(0.0);
            BRAKE_SPEED
        } else {
            self.heat = (self.heat - HEAT_DOWN * dt).max(0.0);
            BASE_SPEED
        };

        let diff = target - self.speed;
        let rate = if diff > 0.0 { ACCEL } else { DECEL };
        self.speed += diff.clamp(-rate * dt, rate * dt);

        let dir = (keys.right as i32 - keys.left as i32) as f32;
        let lat = STEER_SPEED * (0.55 + 0.45 * (self.speed / BASE_SPEED).min(1.4));
        self.x = (self.x + dir * lat * dt).clamp(14.0, VIEW_W as f32 - 14.0);

        let before = self.y;
        self.y += self.speed * dt;

        self.rows();
        self.collide(before);
        // Over the line is out, even with the yeti at the skier's back.
        if self.y >= EXIT_AT {
            self.state = State::Escaped;
        }
        self.move_yeti(dt);

        // Rows behind the camera are of no further use.
        let behind = self.y - SKIER_Y - 60.0;
        self.ents.retain(|e| !e.taken && e.y + e.h() > behind);
        self.gate_list
            .retain(|g| !g.done && g.cross_y + 40.0 > behind);
    }

    fn collide(&mut self, before: f32) {
        let skier = self.skier_box();
        let mut crash = false;
        for e in &mut self.ents {
            if e.taken {
                continue;
            }
            if e.kind.is_token() {
                let box_ = (e.x + 4.0, e.y + 4.0, e.w() - 8.0, e.h() - 8.0);
                if Self::overlap(skier, box_) {
                    e.taken = true;
                    self.tokens += 1;
                }
                continue;
            }
            if self.grace > 0.0 {
                continue;
            }
            if let Some(solid) = e.solid()
                && Self::overlap(skier, solid)
            {
                crash = true;
            }
        }
        for g in &mut self.gate_list {
            if !g.done && before < g.cross_y && self.y >= g.cross_y {
                g.done = true;
                if self.x >= g.lo && self.x <= g.hi {
                    self.gates += 1;
                }
            }
        }
        if crash {
            self.crash = CRASH_TIME;
            self.falls += 1;
            self.speed = 0.0;
            if self.y >= EXIT_AT {
                self.state = State::Escaped;
            }
        }
    }

    fn move_yeti(&mut self, dt: f32) {
        if self.yeti.is_none() && self.y >= YETI_AT {
            self.yeti = Some(Yeti {
                x: self.x,
                y: self.y - YETI_SPAWN_GAP,
            });
        }
        let Some(yeti) = &mut self.yeti else {
            return;
        };
        yeti.y += YETI_SPEED * dt;
        let step = (self.x - yeti.x).clamp(-YETI_STEER * dt, YETI_STEER * dt);
        yeti.x = (yeti.x + step).clamp(18.0, VIEW_W as f32 - 18.0);
        let box_ = (yeti.x - 20.0, yeti.y - 26.0, 40.0, 34.0);
        if self.state == State::Playing && Self::overlap(self.skier_box(), box_) {
            self.state = State::Caught;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ride(run: &mut Run, keys: Keys, seconds: f32) {
        let step = 0.04;
        let n = (seconds / step) as usize;
        for _ in 0..n {
            run.step(keys, step);
        }
    }

    #[test]
    fn the_same_seed_lays_out_the_same_aisle() {
        let a = Run::new(1);
        let b = Run::new(1);
        let c = Run::new(2);
        let shape = |r: &Run| -> Vec<(Kind, i32, i32)> {
            r.ents
                .iter()
                .map(|e| (e.kind, (e.x * 10.0) as i32, (e.y * 10.0) as i32))
                .collect()
        };
        assert_eq!(shape(&a), shape(&b));
        assert_ne!(shape(&a), shape(&c));
    }

    #[test]
    fn a_clean_run_keeps_a_lane_and_every_row_is_open() {
        let mut run = Run::new(1);
        ride(
            &mut run,
            Keys {
                tuck: true,
                ..Keys::default()
            },
            1.0,
        );
        assert!(run.ents.len() > 4);
        // Every obstacle stays clear of the corridor of its own row.
        for e in &run.ents {
            if e.kind == Kind::Rack || e.kind == Kind::Gpu {
                let centre = e.x + e.w() / 2.0;
                assert!((centre - e.lane).abs() > LANE_CLEAR, "{e:?}");
            }
        }
    }

    #[test]
    fn steering_moves_the_skier_and_the_edges_hold() {
        let mut run = Run::new(3);
        ride(
            &mut run,
            Keys {
                left: true,
                ..Keys::default()
            },
            0.5,
        );
        assert!(run.x < VIEW_W as f32 / 2.0 - 30.0);
        ride(
            &mut run,
            Keys {
                right: true,
                ..Keys::default()
            },
            4.0,
        );
        assert!(run.x <= VIEW_W as f32 - 14.0 + 0.01);
    }

    #[test]
    fn tucking_is_faster_and_heats_the_chip_until_it_throttles() {
        let mut run = Run::new(4);
        run.ents.clear();
        run.gate_list.clear();
        run.next_row = 1e9;
        ride(
            &mut run,
            Keys {
                tuck: true,
                ..Keys::default()
            },
            1.0,
        );
        assert!(run.speed > 180.0 && run.heat > 20.0);
        // Keep tucking: the gauge fills, the chip throttles, then cools.
        let mut throttled = false;
        let mut slowest = f32::MAX;
        for _ in 0..250 {
            run.step(
                Keys {
                    tuck: true,
                    ..Keys::default()
                },
                0.04,
            );
            if run.throttle > 0.0 {
                throttled = true;
            }
            if throttled {
                slowest = slowest.min(run.speed);
            }
        }
        assert!(throttled);
        assert!(slowest < 60.0, "{slowest}");
        // A coast lets the chip cool, and tucking heats it again.
        ride(&mut run, Keys::default(), 2.5);
        assert_eq!((run.heat, run.throttle, run.speed), (0.0, 0.0, BASE_SPEED));
        ride(
            &mut run,
            Keys {
                tuck: true,
                ..Keys::default()
            },
            1.0,
        );
        assert!(run.heat > 20.0 && run.speed > 180.0);
        assert!(temp_c(run.heat) <= 130);
    }

    #[test]
    fn braking_slows_the_skier() {
        let mut run = Run::new(5);
        run.ents.clear();
        ride(
            &mut run,
            Keys {
                brake: true,
                ..Keys::default()
            },
            2.0,
        );
        assert!(run.speed < 70.0);
    }

    #[test]
    fn a_rack_in_the_way_costs_a_crash_and_its_time() {
        let mut run = Run::new(6);
        run.ents.clear();
        run.gate_list.clear();
        run.next_row = 1e9;
        run.ents.push(Ent {
            kind: Kind::Rack,
            x: run.x - 13.0,
            y: run.y + 40.0,
            lane: run.lane,
            taken: false,
        });
        ride(&mut run, Keys::default(), 0.8);
        assert!(run.crash > 0.0);
        assert_eq!(run.falls, 1);
        let during = run.speed;
        assert_eq!(during, 0.0);
        let y = run.y;
        // Frozen while crashed, then moving again with grace.
        ride(&mut run, Keys::default(), 0.6);
        assert_eq!(run.y, y);
        ride(&mut run, Keys::default(), 1.0);
        assert_eq!(run.crash, 0.0);
        assert!(run.y > y);
    }

    #[test]
    fn a_token_between_the_signs_pays_and_a_post_does_not() {
        let mut run = Run::new(7);
        run.ents.clear();
        run.gate_list.clear();
        run.next_row = 1e9;
        let y = run.y + 60.0;
        run.ents.push(Ent {
            kind: Kind::Cold,
            x: run.x - GATE_GAP - 69.0,
            y,
            lane: run.lane,
            taken: false,
        });
        run.ents.push(Ent {
            kind: Kind::Hot,
            x: run.x + GATE_GAP,
            y,
            lane: run.lane,
            taken: false,
        });
        run.gate_list.push(Gate {
            lo: run.x - GATE_GAP,
            hi: run.x + GATE_GAP,
            cross_y: y + 29.0 * 0.6,
            done: false,
        });
        run.ents.push(Ent {
            kind: Kind::TokenClaude,
            x: run.x - 16.0,
            y: y - 6.0,
            lane: run.lane,
            taken: false,
        });
        ride(&mut run, Keys::default(), 1.5);
        assert_eq!((run.gates, run.tokens, run.falls), (1, 1, 0));
        assert_eq!(run.score(), run.metres() + GATE_BONUS + TOKEN_BONUS);
    }

    #[test]
    fn the_yeti_wakes_at_2000_metres_and_catches_a_standing_skier() {
        let mut run = Run::new(8);
        run.ents.clear();
        run.gate_list.clear();
        run.next_row = 1e9;
        run.y = YETI_AT - 5.0;
        run.step(Keys::default(), 0.1);
        assert!(run.yeti.is_some());
        // Ski straight at base speed and he runs the skier down.
        ride(&mut run, Keys::default(), 12.0);
        assert_eq!(run.state, State::Caught);
        assert!(run.metres() >= YETI_AT as u32 && run.metres() < EXIT_AT as u32);
    }

    #[test]
    fn crossing_3000_metres_beats_a_yeti_within_reach() {
        for (y, expected) in [
            (EXIT_AT - 1.0, State::Escaped),
            (EXIT_AT - 50.0, State::Caught),
        ] {
            let mut run = Run::new(10);
            run.ents.clear();
            run.gate_list.clear();
            run.next_row = 1e9;
            run.y = y;
            run.speed = BASE_SPEED;
            run.yeti = Some(Yeti { x: run.x, y });
            run.step(Keys::default(), 0.04);
            assert_eq!(run.state, expected);
        }
    }

    #[test]
    fn tucking_outruns_the_yeti_and_3000_metres_ends_the_run() {
        let mut run = Run::new(9);
        run.ents.clear();
        run.gate_list.clear();
        run.next_row = 1e9;
        run.y = YETI_AT - 2.0;
        // Tuck in bursts while the gauge has room, then coast to cool.
        for _ in 0..400 {
            if run.over() {
                break;
            }
            let tuck = run.heat < 55.0 && !run.throttled();
            run.step(
                Keys {
                    tuck,
                    ..Keys::default()
                },
                0.04,
            );
        }
        assert_eq!(run.state, State::Escaped);
        assert!(run.metres() >= EXIT_AT as u32);
    }
}
