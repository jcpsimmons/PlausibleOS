//! Cold Aisle Run: a small turn-based ANSI door game played inside PDL Net.
//! Runs entirely in the board process with no external programs.
use crate::{
    Shared,
    conn::{Conn, End, Key},
    store::{User, now},
};
use std::fmt::Write;

const GAME_ID: &str = "cold-aisle";
const MAX_TURNS: u8 = 8;

const MINT: &str = "\x1b[1;36m";
const TEAL: &str = "\x1b[0;36m";
const DIM: &str = "\x1b[1;30m";
const LIGHT: &str = "\x1b[1;37m";
const GOLD: &str = "\x1b[1;33m";
const RED: &str = "\x1b[1;31m";
const GREEN: &str = "\x1b[1;32m";
const OFF: &str = "\x1b[0m";

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x.max(1);
        self.0
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + (self.next() % (hi - lo + 1) as u64) as i64
    }
}

fn bar(heat: i32) -> String {
    let filled = (heat.clamp(0, 100) / 10) as usize;
    format!("{}{}", "#".repeat(filled), "-".repeat(10 - filled))
}

pub fn high_scores(shared: &Shared, c: &mut Conn, user: &User) -> Result<(), End> {
    let scores = shared
        .store
        .top_scores(GAME_ID, 10)
        .map_err(|_| End::Dismissed("The board has a problem. Try again later."))?;
    let mut page = format!(
        "\x1b[2J\x1b[H {MINT}PDL NET {DIM}· {LIGHT}Cold Aisle Run high scores{OFF}\r\n {DIM}{}{OFF}\r\n\r\n",
        "─".repeat(77)
    );
    if scores.is_empty() {
        page += &format!("   {DIM}No runs recorded yet. You could be first.{OFF}\r\n");
    } else {
        let _ = write!(
            page,
            "   {DIM}{:>3}  {:<16} {:>8}  {:>6}{OFF}\r\n",
            "#", "Caller", "Score", "Turns"
        );
        for (i, s) in scores.iter().enumerate() {
            let color = if s.handle.eq_ignore_ascii_case(&user.handle) {
                GOLD
            } else {
                LIGHT
            };
            let _ = write!(
                page,
                "   {TEAL}{:>3}  {color}{:<16} {MINT}{:>8}  {DIM}{:>6}{OFF}\r\n",
                i + 1,
                s.handle,
                s.score,
                s.turns
            );
        }
    }
    page += "\r\n";
    c.put(&page);
    c.ask_key(&format!("{DIM} Press Enter to go on.{OFF} "))?;
    Ok(())
}

pub fn play(shared: &Shared, c: &mut Conn, user: &User) -> Result<(), End> {
    let mut rng = Rng::new((user.id as u64).wrapping_mul(0x9e37) ^ now() as u64);
    let mut turn = 1u8;
    let mut score = 0i64;
    let mut heat = 20i32;
    let mut note = String::from("Shift started. Keep rack heat under 100.");
    let mut meltdown = false;

    loop {
        let heat_color = if heat >= 75 {
            RED
        } else if heat >= 50 {
            GOLD
        } else {
            GREEN
        };
        let mut page = format!(
            "\x1b[2J\x1b[H {MINT}PDL NET {DIM}· {LIGHT}Cold Aisle Run{OFF}\r\n {DIM}{}{OFF}\r\n\r\n",
            "─".repeat(77)
        );
        let _ = write!(
            page,
            "   {LIGHT}Turn {GOLD}{turn}/{MAX_TURNS}{OFF}    {LIGHT}Score {MINT}{score}{OFF}    {LIGHT}Heat {heat_color}[{}] {heat}%{OFF}\r\n\r\n",
            bar(heat)
        );
        let _ = write!(page, "   {TEAL}{note}{OFF}\r\n\r\n");
        let _ = write!(
            page,
            "   {DIM}[{GOLD}R{DIM}] {LIGHT}Route jobs     {TEAL}+150..250 score, +15..25 heat{OFF}\r\n"
        );
        let _ = write!(
            page,
            "   {DIM}[{GOLD}O{DIM}] {LIGHT}Overclock      {TEAL}+350..550 score, +30..45 heat{OFF}\r\n"
        );
        let _ = write!(
            page,
            "   {DIM}[{GOLD}C{DIM}] {LIGHT}Cool aisle     {TEAL}+40 score, -35 heat{OFF}\r\n"
        );
        let _ = write!(
            page,
            "   {DIM}[{GOLD}E{DIM}] {LIGHT}Extract now    {TEAL}Bank score + 100 bonus{OFF}\r\n"
        );
        let _ = write!(
            page,
            "   {DIM}[{GOLD}Q{DIM}] {LIGHT}Quit run       {TEAL}Leave without posting{OFF}\r\n\r\n"
        );
        c.put(&page);
        let key = c.ask_key(&format!("{MINT} Move:{OFF} "))?;
        c.put("\r\n");
        let Key::Char(ch) = key else { continue };
        let turns_used = i64::from(turn);
        match ch.to_ascii_lowercase() {
            'r' => {
                let pts = rng.range(150, 250);
                let delta = rng.range(15, 25) as i32;
                score += pts;
                heat += delta;
                note = format!("Routed a batch: +{pts} score, +{delta}% heat.");
            }
            'o' => {
                let pts = rng.range(350, 550);
                let delta = rng.range(30, 45) as i32;
                score += pts;
                heat += delta;
                note = format!("Pushed the racks hard: +{pts} score, +{delta}% heat.");
            }
            'c' => {
                score += 40;
                heat = (heat - 35).max(0);
                note = "Opened the cold aisle baffles: +40 score, -35% heat.".into();
            }
            'e' => {
                score += 100;
                return finish(
                    shared,
                    c,
                    user,
                    score,
                    turns_used,
                    "Extracted cleanly (+100).",
                );
            }
            'q' => return Ok(()),
            _ => continue,
        }
        if heat >= 100 {
            meltdown = true;
            score /= 2;
            break;
        }
        if turn >= MAX_TURNS {
            break;
        }
        turn += 1;
    }
    let summary = if meltdown {
        "Thermal trip! Half points banked."
    } else {
        "Shift complete! Full score banked."
    };
    finish(shared, c, user, score, i64::from(turn), summary)
}

fn finish(
    shared: &Shared,
    c: &mut Conn,
    user: &User,
    score: i64,
    turns: i64,
    summary: &str,
) -> Result<(), End> {
    if let Err(e) = shared.store.record_score(GAME_ID, user.id, score, turns) {
        c.put(&format!("{RED} {e}{OFF}\r\n"));
        c.ask_key(&format!("{DIM} Press Enter to go on.{OFF} "))?;
        return Ok(());
    }
    c.put(&format!(
        "\r\n {GOLD}{summary} Final score: {MINT}{score}{OFF}\r\n"
    ));
    c.ask_key(&format!("{DIM} Press Enter for high scores.{OFF} "))?;
    high_scores(shared, c, user)
}
