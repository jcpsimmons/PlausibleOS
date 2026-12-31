//! Plausible Ski: a downhill run through the cold aisle of a data center.
//! Dario Amodei skis; server racks and GPU dies stand in for trees and rocks;
//! tokens and gates pay out; at 2000 m Sam Altman wakes as the Thermal Yeti
//! and gives chase. 3000 m is the way out.
pub mod art;
pub mod logic;
mod sound;

use crate::{api::*, games, games::panel::Panel, gdi::*, sound::Cue};
use art::*;
use logic::{BAR_H, Keys, Kind, Run, SCENE_H, SKIER_Y, State, VIEW_W};
use sound::Before;
use std::path::PathBuf;

const CLIENT_W: i32 = VIEW_W;
const CLIENT_H: i32 = SCENE_H + BAR_H;

const FLOOR: Color = 0xf2f5fa;
const BAR_BG: Color = 0x14161f;
const BAR_TEXT: Color = 0xeef3fb;
const GOLD: Color = 0xffd23f;
const RED: Color = 0xff4b3e;
const GREEN: Color = 0x3ce08a;
const COPPER: Color = 0xd98a52;
const DIM: Color = 0x8a96aa;
const PANEL_BG: Color = 0x14161f;

pub struct Ski {
    run: Run,
    path: Option<PathBuf>,
    /// A headless session keeps the seed fixed so every run is the same run.
    fixed_seed: bool,
    held: Keys,
    facing: i8,
    paused: bool,
    recorded: bool,
    /// Best distance and best score.
    best: Option<(u32, u32)>,
    panel: Option<Panel>,
    last_tick: Option<u64>,
    muted: bool,
    /// Seconds until the yeti's next footstep.
    footstep: f32,
}

impl Ski {
    pub fn new(path: Option<PathBuf>) -> Self {
        let values = path.as_deref().map(games::load_values).unwrap_or_default();
        let get = |key: &str| -> Option<u32> {
            values
                .iter()
                .find(|(k, _)| k == key)
                .and_then(|(_, v)| v.parse().ok())
        };
        let best = match (get("BestDistance"), get("BestScore")) {
            (Some(distance), Some(score)) => Some((distance, score)),
            _ => None,
        };
        let fixed_seed = path.is_none();
        let seed = if fixed_seed {
            1
        } else {
            games::first_number(true)
        };
        Self {
            run: Run::new(seed),
            muted: get("Muted") == Some(1),
            footstep: 0.0,
            path,
            fixed_seed,
            held: Keys::default(),
            facing: 0,
            paused: false,
            recorded: false,
            best,
            panel: None,
            last_tick: None,
        }
    }

    /// The current run, for tests that drive the same rules as the keys.
    pub fn run(&self) -> &Run {
        &self.run
    }

    fn fresh_seed(&self) -> u32 {
        if self.fixed_seed {
            1
        } else {
            games::first_number(true)
        }
    }

    fn new_run(&mut self) {
        self.run = Run::new(self.fresh_seed());
        self.held = Keys::default();
        self.facing = 0;
        self.paused = false;
        self.recorded = false;
        self.footstep = 0.0;
        self.play(Cue::Start);
    }

    fn play(&self, cue: Cue) {
        if !self.muted {
            crate::sound::play(cue);
        }
    }

    fn toggle_sound(&mut self) {
        self.muted = !self.muted;
        self.store();
        self.play(Cue::Token);
    }

    // The yeti's footsteps, once he has finished roaring.
    fn stalk(&mut self, woke: bool, dt: f32) {
        if woke {
            self.footstep = 1.0;
            return;
        }
        let Some(stride) = sound::stride(&self.run).filter(|_| !self.run.over()) else {
            return;
        };
        self.footstep -= dt;
        if self.footstep <= 0.0 {
            self.footstep = stride;
            self.play(Cue::Step);
        }
    }

    fn store(&self) {
        let Some(path) = &self.path else { return };
        let mut values = Vec::new();
        if let Some((distance, score)) = self.best {
            values.push(("BestDistance".into(), distance.to_string()));
            values.push(("BestScore".into(), score.to_string()));
        }
        if self.muted {
            values.push(("Muted".into(), "1".into()));
        }
        if let Err(error) = games::save_values(path, &values) {
            eprintln!("Could not save Plausible Ski settings. {error}");
        }
    }

    // A finished run counts once, at the end.
    fn record(&mut self) {
        if self.recorded || !self.run.over() {
            return;
        }
        self.recorded = true;
        // The farthest run and the best score may be different runs.
        let run = (self.run.metres(), self.run.score());
        let best = self.best.map_or(run, |(d, s)| (d.max(run.0), s.max(run.1)));
        if self.best != Some(best) {
            self.best = Some(best);
            self.store();
        }
    }

    fn toggle_pause(&mut self) {
        if !self.run.over() {
            self.paused = !self.paused;
        }
    }

    // Another window or a message box has the keyboard. The desktop sends it
    // the key releases too, and ticks keep coming here.
    fn step_away(&mut self) {
        self.held = Keys::default();
        self.paused |= !self.run.over();
    }

    fn show_best(&mut self) {
        let lines = match self.best {
            Some((distance, score)) => vec![
                format!("Best distance: {distance} m"),
                format!("Best score: {score}"),
                "Score is metres + 100 a token + 150 a gate.".into(),
            ],
            None => vec![
                "No run finished yet.".into(),
                "Score is metres + 100 a token + 150 a gate.".into(),
            ],
        };
        self.panel = Some(Panel::new("Best run", lines, vec![], &["OK", "Clear"]).escape(0));
    }

    fn command(&mut self, command: &str) -> Action {
        match command {
            "new" => self.new_run(),
            "pause" => self.toggle_pause(),
            "sound" => self.toggle_sound(),
            "best" => self.show_best(),
            "exit" => return Action::Close,
            "about" => {
                self.step_away();
                return Action::About;
            }
            _ => {}
        }
        Action::None
    }

    fn press(&mut self, key: Key) -> Action {
        match key {
            Key::F(2) => {
                self.new_run();
                return Action::None;
            }
            Key::Enter | Key::Space if self.run.over() => {
                self.new_run();
                return Action::None;
            }
            Key::Escape => {
                if self.panel.is_some() {
                    self.panel = None;
                } else {
                    self.toggle_pause();
                }
                return Action::None;
            }
            Key::Char('m' | 'M') => {
                self.toggle_sound();
                return Action::None;
            }
            Key::Char('p' | 'P') => {
                self.toggle_pause();
                return Action::None;
            }
            _ => {}
        }
        let (field, on) = match key {
            Key::Left | Key::Char('a' | 'A') => (&mut self.held.left, true),
            Key::Right | Key::Char('d' | 'D') => (&mut self.held.right, true),
            Key::Down | Key::Char('s' | 'S') => (&mut self.held.tuck, true),
            Key::Up | Key::Char('w' | 'W') => (&mut self.held.brake, true),
            _ => return Action::None,
        };
        *field = on;
        Action::None
    }

    fn label(c: &mut Canvas, x: i32, y: i32, text: &str, fg: Color, font: Font) {
        let w = font.width(text) + 6;
        let h = if matches!(font, Font::System | Font::Normal | Font::NormalBold) {
            12
        } else {
            16
        };
        c.fill(Rect::new(x, y, w, h + 2), PANEL_BG);
        c.text(x + 3, y + 1, text, font, fg);
    }

    fn draw_scene(&self, c: &mut Canvas, r: Rect) {
        let cam = self.run.y - SKIER_Y;
        let sx = r.x + self.run.x.round() as i32;
        let sy = r.y + SKIER_Y as i32;

        // Raised-floor tiles, scrolling with the aisle.
        let off = -((cam.rem_euclid(16.0)) as i32);
        let mut ty = off;
        while ty < SCENE_H {
            let mut tx = 0;
            while tx < r.w {
                FLOOR_TILE.draw(c, r.x + tx, r.y + ty);
                tx += 16;
            }
            ty += 16;
        }

        // Set pieces and pickups still on the slope.
        for e in &self.run.ents {
            if e.taken {
                continue;
            }
            let top = (e.y - cam).round() as i32;
            let h = e.h() as i32;
            if top + h < 0 || top > SCENE_H {
                continue;
            }
            let left = r.x + e.x.round() as i32;
            let y = r.y + top;
            match e.kind {
                Kind::Rack => RACK.draw(c, left, y),
                Kind::Gpu => GPU.draw(c, left, y),
                Kind::Cold => COLD_SIGN.draw(c, left, y),
                Kind::Hot => HOT_SIGN.draw(c, left, y),
                Kind::FlagOpenAi => FLAG_OPENAI.draw(c, left, y),
                Kind::FlagAnthropic => FLAG_ANTHROPIC.draw(c, left, y),
                Kind::TokenOpenAi => TOKEN_OPENAI.draw(c, left, y),
                Kind::TokenClaude => TOKEN_CLAUDE.draw(c, left, y),
            }
        }

        // Copper traces behind the skis while there is speed to leave them.
        if !self.run.over() && self.run.speed > 30.0 && self.run.crash <= 0.0 {
            for i in 0..7 {
                let y = sy - 26 - i * 5;
                if y > r.y + 2 {
                    c.fill(Rect::new(sx - 8, y, 2, 3), COPPER);
                    c.fill(Rect::new(sx + 6, y, 2, 3), COPPER);
                }
            }
        }

        // Dario.
        if self.run.crash > 0.0 {
            DARIO_CRASH.draw(c, sx - 22, sy - 26);
            Self::label(c, sx - 40, sy - 44, "CRASH!", GOLD, Font::NormalBold);
        } else if self.facing < 0 {
            DARIO_LEFT.draw(c, sx - 13, sy - 32);
        } else if self.facing > 0 {
            DARIO_RIGHT.draw(c, sx - 14, sy - 32);
        } else {
            DARIO_DOWN.draw(c, sx - 12, sy - 32);
        }
        let mark_w = MARK_CLAUDE.w + 4;
        let name = "DARIO AMODEI";
        let name_w = Font::System.width(name) + 6;
        let tagx = sx - (mark_w + name_w) / 2;
        MARK_CLAUDE.draw(c, tagx, sy + 8);
        Self::label(c, tagx + mark_w, sy + 14, name, BAR_TEXT, Font::System);

        // The Thermal Yeti.
        if let Some(yeti) = &self.run.yeti {
            let yx = r.x + yeti.x.round() as i32;
            let yy = r.y + (yeti.y - cam).round() as i32;
            if yy + YETI.h > r.y && yy < r.y + SCENE_H {
                if self.run.x < yeti.x {
                    YETI.draw_flipped(c, yx - 28, yy - 24);
                } else {
                    YETI.draw(c, yx - 28, yy - 24);
                }
                let top = (yy + 50).min(r.y + SCENE_H - 44);
                let w = Font::NormalBold
                    .width("SAM ALTMAN")
                    .max(Font::NormalBold.width("THERMAL YETI"))
                    + 6;
                Self::label(c, yx - w / 2, top, "SAM ALTMAN", BAR_TEXT, Font::NormalBold);
                Self::label(
                    c,
                    yx - w / 2,
                    top + 16,
                    "THERMAL YETI",
                    GOLD,
                    Font::NormalBold,
                );
            }
        }

        // Throttle banner.
        if self.run.throttled() && !self.run.over() {
            let w = 210;
            let box_ = Rect::new(r.x + (r.w - w) / 2, r.y + 12, w, 24);
            c.fill(box_, PANEL_BG);
            c.frame(box_, GOLD);
            c.center(box_, "THERMAL THROTTLE", Font::Arial16Bold, GOLD);
        }
    }

    fn draw_over(&self, c: &mut Canvas, r: Rect) {
        let (title, color, line1) = match self.run.state {
            State::Caught => (
                "RATE LIMIT!",
                RED,
                format!(
                    "The Thermal Yeti caught you at {} m.",
                    self.thousands(self.run.metres())
                ),
            ),
            State::Escaped => (
                "YOU MADE IT OUT",
                GREEN,
                "3,000 m. The cold aisle is behind you.".to_string(),
            ),
            State::Playing => return,
        };
        let box_ = Rect::new(r.x + (r.w - 380) / 2, r.y + 104, 380, 148);
        c.fill(Rect::new(box_.x + 5, box_.y + 5, box_.w, box_.h), 0x0a0c12);
        c.fill(box_, PANEL_BG);
        c.frame(box_, color);
        c.frame(box_.inset(1), color);
        c.center(
            Rect::new(box_.x, box_.y + 10, box_.w, 30),
            title,
            Font::Arial27,
            color,
        );
        c.text(box_.x + 18, box_.y + 50, &line1, Font::NormalBold, BAR_TEXT);
        let score = format!(
            "Score {}   Tokens {}   Gates {}",
            self.thousands(self.run.score()),
            self.run.tokens,
            self.run.gates
        );
        c.text(box_.x + 18, box_.y + 70, &score, Font::System, BAR_TEXT);
        let best = match self.best {
            Some((_, score)) => format!("Best {}", self.thousands(score)),
            None => "Best --".into(),
        };
        c.text(box_.x + 18, box_.y + 86, &best, Font::System, GOLD);
        c.text(
            box_.x + 18,
            box_.y + 116,
            "Enter or F2: another run",
            Font::System,
            DIM,
        );
    }

    fn thousands(&self, n: u32) -> String {
        let s = n.to_string();
        let mut out = String::new();
        for (i, ch) in s.chars().enumerate() {
            if i > 0 && (s.len() - i).is_multiple_of(3) {
                out.push(',');
            }
            out.push(ch);
        }
        out
    }

    fn draw_bar(&self, c: &mut Canvas, r: Rect) {
        let bar = Rect::new(r.x, r.y + SCENE_H, r.w, BAR_H);
        c.fill(bar, BAR_BG);
        c.fill(Rect::new(bar.x, bar.y, bar.w, 1), DIM);
        let speed = (self.run.speed * 0.5).round() as u32;
        let text = format!(
            "DIST {} m   TEMP {} C   SPEED {} km/h   TOKENS {}   GATES {}",
            self.thousands(self.run.metres()),
            logic::temp_c(self.run.heat),
            speed,
            self.run.tokens,
            self.run.gates
        );
        c.text(r.x + 8, bar.y + 5, &text, Font::System, BAR_TEXT);
        let best = match self.best {
            Some((distance, _)) => format!("BEST {} m", self.thousands(distance)),
            None => "BEST --".into(),
        };
        let w = Font::System.width(&best);
        c.text(r.x + r.w - w - 8, bar.y + 5, &best, Font::System, GOLD);
    }
}

impl App for Ski {
    fn title(&self) -> String {
        "Plausible Ski".into()
    }

    fn menus(&self) -> Vec<Menu> {
        vec![
            (
                "&Game",
                vec![
                    Item::new("&New run\tF2", "new"),
                    Item::new("&Pause\tP", "pause").checked(self.paused),
                    Item::new("&Sound\tM", "sound").checked(!self.muted),
                    Item::sep(),
                    Item::new("Best &run...", "best"),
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
                    Item::new("&About Plausible Ski...", "about"),
                ],
            ),
        ]
    }

    fn placement(&self) -> Option<(Rect, bool)> {
        // Frame, caption and menu around the client, centered on VGA.
        let (w, h) = (CLIENT_W + 8, CLIENT_H + 46);
        Some((Rect::new((640 - w) / 2, (480 - h) / 2, w, h), false))
    }

    fn draw(&self, c: &mut Canvas, r: Rect, _active: bool, _now: u64) {
        c.fill(r, FLOOR);
        let scene = Rect::new(r.x, r.y, r.w, SCENE_H);
        c.push_clip(scene);
        self.draw_scene(c, r);
        self.draw_over(c, r);
        if self.paused && !self.run.over() {
            let box_ = Rect::new(r.x + (r.w - 150) / 2, r.y + 40, 150, 42);
            c.fill(box_, PANEL_BG);
            c.frame(box_, DIM);
            c.center(
                Rect::new(box_.x, box_.y + 4, box_.w, 16),
                "PAUSED",
                Font::Arial16Bold,
                GOLD,
            );
            c.center(
                Rect::new(box_.x, box_.y + 22, box_.w, 14),
                "Press P to keep going",
                Font::System,
                BAR_TEXT,
            );
        }
        c.pop_clip();
        self.draw_bar(c, r);
        if let Some(panel) = &self.panel {
            panel.draw(c, r);
        }
        c.preserve_rgb(r);
    }

    fn animating(&self) -> bool {
        self.run.state == State::Playing && !self.paused && self.panel.is_none()
    }

    fn event(&mut self, e: Event, w: i32, h: i32) -> Action {
        if let Event::Tick(ms) = e {
            let dt = self
                .last_tick
                .map_or(0.0, |last| ms.saturating_sub(last).min(100) as f32 / 1000.0);
            self.last_tick = Some(ms);
            if self.run.state == State::Playing && !self.paused && self.panel.is_none() {
                // Facing follows the skis, not the key releases.
                if self.held.left && !self.held.right {
                    self.facing = -1;
                } else if self.held.right && !self.held.left {
                    self.facing = 1;
                } else {
                    self.facing = 0;
                }
                let before = Before::new(&self.run);
                self.run.step(self.held, dt);
                let cues = before.cues(&self.run);
                for &cue in &cues {
                    self.play(cue);
                }
                self.stalk(cues.contains(&Cue::Yeti), dt);
                self.record();
            }
            return Action::None;
        }
        if let Event::Blur = e {
            self.step_away();
            return Action::None;
        }
        if let Event::Command(command) = e {
            self.panel = None;
            return self.command(command);
        }
        if let Some(panel) = &mut self.panel {
            let mut button = None;
            if let Some(b) = panel.event(&e, w, h) {
                button = Some(b);
            }
            if let Some(b) = button {
                self.panel = None;
                if b == 1 {
                    self.best = None;
                    self.store();
                }
            }
            return Action::None;
        }
        match e {
            Event::Key(key, m) if !m.shortcut() => self.press(key),
            _ => Action::None,
        }
    }

    fn key_up(&mut self, key: Key, _m: Mods, _w: i32, _h: i32) -> Action {
        match key {
            Key::Left | Key::Char('a' | 'A') => self.held.left = false,
            Key::Right | Key::Char('d' | 'D') => self.held.right = false,
            Key::Down | Key::Char('s' | 'S') => self.held.tuck = false,
            Key::Up | Key::Char('w' | 'W') => self.held.brake = false,
            _ => {}
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hold(game: &mut Ski, keys: &[Key], ms: u64) {
        for &k in keys {
            game.event(Event::Key(k, Mods::default()), CLIENT_W, CLIENT_H);
        }
        for step in 1..=ms / 40 {
            game.event(Event::Tick(step * 40), CLIENT_W, CLIENT_H);
        }
        for &k in keys {
            game.key_up(k, Mods::default(), CLIENT_W, CLIENT_H);
        }
    }

    #[test]
    fn the_best_run_persists_between_sessions() {
        let dir = std::env::temp_dir().join(format!("plausible-ski-{}", std::process::id()));
        let path = dir.join("SKI.INI");
        {
            let mut game = Ski::new(Some(path.clone()));
            // A headless run rides a seeded aisle; drive it to the end by hand.
            game.run.state = State::Caught;
            game.record();
            assert!(game.best.is_some());
        }
        let game = Ski::new(Some(path.clone()));
        assert_eq!(game.best, Some((0, 0)));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_run_starts_in_the_playing_state_and_f2_restarts() {
        let mut game = Ski::new(None);
        assert_eq!(game.run().state, State::Playing);
        hold(&mut game, &[Key::Char('d')], 400);
        assert!(game.run().x > VIEW_W as f32 / 2.0);
        game.run.state = State::Caught;
        game.event(Event::Tick(2000), CLIENT_W, CLIENT_H);
        game.event(Event::Key(Key::F(2), Mods::default()), CLIENT_W, CLIENT_H);
        assert_eq!(game.run().state, State::Playing);
        assert_eq!(game.run().x, VIEW_W as f32 / 2.0);
    }

    #[test]
    fn distance_and_score_are_separate_records() {
        let mut game = Ski::new(None);
        game.best = Some((2300, 5000));
        game.run.y = 3000.0;
        game.run.state = State::Escaped;
        assert!(game.run.score() < 5000);
        game.record();
        assert_eq!(game.best, Some((game.run.metres(), 5000)));
        assert!(game.run.metres() > 2300);
    }

    #[test]
    fn escape_closes_the_best_run_and_keeps_it() {
        let mut game = Ski::new(None);
        game.best = Some((2300, 5000));
        game.event(Event::Command("best"), CLIENT_W, CLIENT_H);
        game.event(Event::Key(Key::Escape, Mods::default()), CLIENT_W, CLIENT_H);
        assert!(game.panel.is_none());
        assert_eq!(game.best, Some((2300, 5000)));
    }

    #[test]
    fn leaving_the_window_pauses_and_lets_go_of_the_keys() {
        for leave in [Event::Blur, Event::Command("about")] {
            let mut game = Ski::new(None);
            game.event(Event::Tick(40), CLIENT_W, CLIENT_H);
            game.event(Event::Key(Key::Right, Mods::default()), CLIENT_W, CLIENT_H);
            game.event(leave, CLIENT_W, CLIENT_H);
            let (x, y) = (game.run().x, game.run().y);
            game.event(Event::Tick(1040), CLIENT_W, CLIENT_H);
            assert_eq!((game.run().x, game.run().y), (x, y));
            // Back again: the run goes on and nothing is still held.
            game.event(
                Event::Key(Key::Char('p'), Mods::default()),
                CLIENT_W,
                CLIENT_H,
            );
            game.event(Event::Tick(1140), CLIENT_W, CLIENT_H);
            assert_eq!(game.run().x, x);
            assert!(game.run().y > y);
        }
    }

    #[test]
    fn mute_is_remembered_and_keeps_the_records() {
        let dir = std::env::temp_dir().join(format!("plausible-ski-mute-{}", std::process::id()));
        let path = dir.join("SKI.INI");
        let mut game = Ski::new(Some(path.clone()));
        assert!(!game.muted);
        game.best = Some((2300, 5000));
        game.event(
            Event::Key(Key::Char('m'), Mods::default()),
            CLIENT_W,
            CLIENT_H,
        );
        let mut game = Ski::new(Some(path.clone()));
        assert!(game.muted);
        assert_eq!(game.best, Some((2300, 5000)));
        game.event(Event::Command("sound"), CLIENT_W, CLIENT_H);
        assert!(!Ski::new(Some(path)).muted);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn pausing_stops_the_aisle() {
        let mut game = Ski::new(None);
        game.event(Event::Tick(40), CLIENT_W, CLIENT_H);
        game.event(
            Event::Key(Key::Char('p'), Mods::default()),
            CLIENT_W,
            CLIENT_H,
        );
        let y = game.run().y;
        game.event(Event::Tick(1040), CLIENT_W, CLIENT_H);
        assert_eq!(game.run().y, y);
        game.event(
            Event::Key(Key::Char('p'), Mods::default()),
            CLIENT_W,
            CLIENT_H,
        );
        game.event(Event::Tick(1240), CLIENT_W, CLIENT_H);
        assert!(game.run().y > y);
    }
}
