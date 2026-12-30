//! Card faces and backs. Each is drawn once into its own small canvas.
//! Courts carry a two-faced head after Janus, with the hat of the rank and a
//! censor bar over one face. Every back is the halftone bust over mosaic.
use super::logic::Card;
use crate::{games::art::*, gdi::*};
use std::sync::LazyLock;

pub const W: i32 = 68;
pub const H: i32 = 94;

/// 11 by 11 suit pips in card order: clubs, diamonds, hearts, spades.
pub const SUITS: [[&str; 11]; 4] = [
    [
        "    ###    ",
        "   #####   ",
        "   #####   ",
        "    ###    ",
        " ### # ### ",
        "###########",
        "###########",
        " ### # ### ",
        "     #     ",
        "    ###    ",
        "   #####   ",
    ],
    [
        "     #     ",
        "    ###    ",
        "   #####   ",
        "  #######  ",
        " ######### ",
        "###########",
        " ######### ",
        "  #######  ",
        "   #####   ",
        "    ###    ",
        "     #     ",
    ],
    [
        " ###   ### ",
        "##### #####",
        "###########",
        "###########",
        "###########",
        " ######### ",
        "  #######  ",
        "   #####   ",
        "    ###    ",
        "     #     ",
        "           ",
    ],
    [
        "     #     ",
        "    ###    ",
        "   #####   ",
        "  #######  ",
        " ######### ",
        "###########",
        "###########",
        " ### # ### ",
        "     #     ",
        "    ###    ",
        "   #####   ",
    ],
];

pub fn suit_color(suit: u8) -> Color {
    if matches!(suit, 1 | 2) { WINE } else { INK }
}

pub fn rank_text(rank: u8) -> &'static str {
    [
        "A", "2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K",
    ][rank as usize - 1]
}

// Corners are cut, so a card reads as a clipped slip.
fn blank(face: Color, edge: Color) -> Canvas {
    let mut c = Canvas::new(W, H);
    c.clear(TRANSPARENT);
    c.fill(Rect::new(2, 0, W - 4, H), edge);
    c.fill(Rect::new(0, 2, W, H - 4), edge);
    c.fill(Rect::new(1, 1, W - 2, H - 2), edge);
    c.fill(Rect::new(2, 1, W - 4, H - 2), face);
    c.fill(Rect::new(1, 2, W - 2, H - 4), face);
    c
}

// The index sits in the top strip, which stays visible in a column.
fn index(c: &mut Canvas, card: Card) {
    let color = suit_color(card.suit());
    c.text(4, 1, rank_text(card.rank()), Font::Arial16Bold, color);
    stamp(c, W - 15, 3, &SUITS[card.suit() as usize], 1, color);
}

// Columns and rows of the pips, as offsets into the field below the index.
fn pips(rank: u8) -> &'static [(i32, i32)] {
    const L: i32 = 13;
    const M: i32 = 29;
    const R: i32 = 45;
    match rank {
        2 => &[(M, 24), (M, 72)],
        3 => &[(M, 24), (M, 48), (M, 72)],
        4 => &[(L, 24), (R, 24), (L, 72), (R, 72)],
        5 => &[(L, 24), (R, 24), (M, 48), (L, 72), (R, 72)],
        6 => &[(L, 24), (R, 24), (L, 48), (R, 48), (L, 72), (R, 72)],
        7 => &[
            (L, 24),
            (R, 24),
            (M, 36),
            (L, 48),
            (R, 48),
            (L, 72),
            (R, 72),
        ],
        8 => &[
            (L, 24),
            (R, 24),
            (M, 36),
            (L, 48),
            (R, 48),
            (M, 60),
            (L, 72),
            (R, 72),
        ],
        9 => &[
            (L, 22),
            (R, 22),
            (L, 39),
            (R, 39),
            (M, 48),
            (L, 57),
            (R, 57),
            (L, 74),
            (R, 74),
        ],
        10 => &[
            (L, 22),
            (R, 22),
            (M, 31),
            (L, 39),
            (R, 39),
            (L, 57),
            (R, 57),
            (M, 65),
            (L, 74),
            (R, 74),
        ],
        _ => &[],
    }
}

// The hat of the rank, set two pixels to a dot.
fn hat(c: &mut Canvas, x: i32, y: i32, rank: u8) {
    let rows: &[&str] = match rank {
        // Knave: a flat cap with a feather.
        11 => &[
            "                   ##",
            "                 ###",
            "                ##",
            "     ##############",
            "   ##################",
        ],
        // Queen: a diadem of three points.
        12 => &[
            "           #",
            "     #    ###    #",
            "    ###  #####  ###",
            "    ###############",
            "    ###############",
        ],
        // King: a tall crown.
        _ => &[
            "   ##      ##      ##",
            "   ###    ####    ###",
            "   ##### ###### #####",
            "   ##################",
            "   ##################",
        ],
    };
    stamp(c, x, y, rows, 2, YELLOW);
}

// The bust itself holds court, inked in the suit's shades, with a censor bar
// across the eyes of one face.
fn court(c: &mut Canvas, card: Card) {
    let (field, shades) = if card.red() {
        (WINE, [PLUM, RED, SILVER, PAPER])
    } else {
        (NIGHT, [SLATE, TEAL, SILVER, PAPER])
    };
    let panel = Rect::new(9, 19, 50, 72);
    c.fill(panel, INK);
    let bust = janus(48, 60, &shades);
    c.blit(panel.x + 1, panel.y + 9, bust.w, bust.h, &bust.pixels);
    mosaic(
        c,
        Rect::new(33, 45, 20, 6),
        3,
        card.0.into(),
        &[INK, SLATE, SILVER],
    );
    hat(c, 12, 21, card.rank());
    let plinth = Rect::new(panel.x, panel.bottom() - 13, panel.w, 13);
    c.fill(plinth, field);
    stamp(c, 29, plinth.y + 1, &SUITS[card.suit() as usize], 1, PAPER);
    c.frame(panel, field);
}

fn face(card: Card) -> Canvas {
    let mut c = blank(PAPER, INK);
    let color = suit_color(card.suit());
    let suit = &SUITS[card.suit() as usize];
    index(&mut c, card);
    match card.rank() {
        1 => {
            stamp(&mut c, 17, 30, suit, 3, color);
            mosaic(
                &mut c,
                Rect::new(13, 70, 42, 8),
                4,
                card.0.into(),
                &[INK, SLATE, SILVER, color],
            );
        }
        11..=13 => court(&mut c, card),
        rank => {
            for &(x, y) in pips(rank) {
                stamp(&mut c, x - 1, y - 5, suit, 1, color);
            }
        }
    }
    c
}

fn back() -> Canvas {
    let mut c = blank(NIGHT, PAPER);
    let frame = Rect::new(4, 4, W - 8, H - 8);
    c.fill(frame, INK);
    for y in (frame.y + 2..frame.bottom() - 1).step_by(4) {
        for x in (frame.x + 2..frame.right() - 1).step_by(4) {
            c.pixel(x + (y / 4 % 2) * 2, y, NIGHT);
        }
    }
    let bust = janus(54, 72, &[NIGHT, TEAL, SLATE, SILVER, PAPER]);
    c.blit(7, 7, bust.w, bust.h, &bust.pixels);
    mosaic(
        &mut c,
        Rect::new(frame.x, 74, frame.w, 16),
        4,
        5,
        &[NIGHT, TEAL, INK, SLATE, CYAN],
    );
    c.frame(frame, TEAL);
    c
}

static FACES: LazyLock<Vec<Canvas>> = LazyLock::new(|| (0..52).map(|i| face(Card(i))).collect());
static BACK: LazyLock<Canvas> = LazyLock::new(back);

fn image(card: Option<Card>) -> &'static Canvas {
    match card {
        Some(card) => &FACES[card.0 as usize],
        None => &BACK,
    }
}

/// None draws the back.
pub fn draw(c: &mut Canvas, x: i32, y: i32, card: Option<Card>) {
    let art = image(card);
    c.blit(x, y, W, H, &art.pixels);
}

/// A card turned partly edge-on: `width` of its columns, centered in place.
pub fn draw_turned(c: &mut Canvas, x: i32, y: i32, width: i32, card: Option<Card>) {
    let width = width.clamp(1, W);
    let art = image(card);
    let left = x + (W - width) / 2;
    let mut column = [TRANSPARENT; H as usize];
    for i in 0..width {
        for (j, p) in column.iter_mut().enumerate() {
            *p = art.pixels[j * W as usize + (i * W / width) as usize];
        }
        c.blit(left + i, y, 1, H, &column);
    }
}
