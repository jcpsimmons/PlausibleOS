//! F1 Help for the originals, shown by the same viewer as the other books.
use crate::help::topics::{Book, Paragraph, Run, Target, Topic};
use std::sync::LazyLock;

struct Page {
    title: &'static str,
    keywords: &'static [&'static str],
    body: &'static [&'static str],
}

fn paragraph(run: Run) -> Paragraph {
    Paragraph {
        runs: vec![run],
        left: 8,
        right: 8,
        after: 8,
        ..Paragraph::default()
    }
}

fn text(text: &str) -> Run {
    Run {
        text: text.into(),
        ..Run::default()
    }
}

/// The first page is the contents and links to the rest.
fn book(id: &str, title: &str, pages: &[Page]) -> Book {
    let topics = pages
        .iter()
        .enumerate()
        .map(|(n, page)| {
            let mut paragraphs = vec![paragraph(Run {
                bold: true,
                large: true,
                ..text(page.title)
            })];
            paragraphs.extend(page.body.iter().map(|line| paragraph(text(line))));
            if n == 0 {
                paragraphs.extend(pages.iter().enumerate().skip(1).map(|(topic, next)| {
                    paragraph(Run {
                        link: Some(Target {
                            book: id.into(),
                            topic,
                            popup: false,
                        }),
                        ..text(next.title)
                    })
                }));
            }
            Topic {
                id: format!("{id}_{n}"),
                title: page.title.into(),
                keywords: page.keywords.iter().map(|&k| k.into()).collect(),
                paragraphs,
            }
        })
        .collect();
    Book {
        id: id.into(),
        title: title.into(),
        contents: 0,
        topics,
    }
}

static PATIENCE: LazyLock<Book> = LazyLock::new(|| {
    book(
        "patience",
        "Janus Patience Help",
        &[
            Page {
                title: "Janus Patience",
                keywords: &["patience", "cards", "Klondike"],
                body: &[
                    "Janus Patience is a game of Klondike. Build all four foundations from ace to king, one suit on each, and the deck is yours.",
                ],
            },
            Page {
                title: "How to play",
                keywords: &["rules", "stock", "draw"],
                body: &[
                    "In the seven columns, place a card on one of the other color and one rank higher. A run of face up cards moves together. Only a king goes into an empty column.",
                    "Click the stock to turn one card or three, as set on the Options menu. When the stock runs out, click its empty space to gather the waste.",
                    "Deal numbers are fixed. Choose Game, Select deal to play a number again.",
                ],
            },
            Page {
                title: "Mouse and keyboard",
                keywords: &["keyboard", "drag", "undo"],
                body: &[
                    "Drag cards to move them. Double-click a card to send it to a foundation, or else to a column that takes it. Right-click sends it to a foundation only.",
                    "Arrow keys move the yellow frame. In a column, Up and Down select more or fewer cards. Press Space or Enter to pick up, move and press it again to set down. Escape puts the cards back.",
                    "D turns the stock. F sends the framed card to a foundation. A sends every card that can go. Home jumps to the stock and 1 to 7 to a column. F2 deals. Ctrl+Z, Backspace or U takes a move back.",
                ],
            },
            Page {
                title: "Scoring",
                keywords: &["score", "standard", "cumulative"],
                body: &[
                    "Standard scoring starts each deal at zero. A card to a foundation earns 10, from the waste to a column 5, and turning up a card 5. Taking a card back from a foundation costs 15. Gathering the waste costs 100 when drawing one and 20 when drawing three. The score stops at zero.",
                    "Cumulative scoring carries a total from deal to deal. A deal costs 52 on your first move, and each card on a foundation pays 5. You get one pass through the stock when drawing one and three passes when drawing three. Options, Zero the total starts over.",
                    "Changing the draw or the scoring restarts the deal.",
                ],
            },
        ],
    )
});

static DECLASSIFY: LazyLock<Book> = LazyLock::new(|| {
    book(
        "declassify",
        "Declassify Help",
        &[
            Page {
                title: "Declassify",
                keywords: &["declassify", "seals", "puzzle"],
                body: &[
                    "The page is censored and some cells are sealed. Uncover every other cell without exposing a single seal.",
                ],
            },
            Page {
                title: "How to play",
                keywords: &["rules", "flags", "chord"],
                body: &[
                    "A number tells you how many of the eight cells around it are sealed. A blank line means none, and its neighbors open by themselves. Your first cell is always safe.",
                    "Mark a cell you know is sealed. Once a number has that many marks around it, choose the number again to open the rest. If a mark is wrong, the secret gets out.",
                    "Game, Best times keeps the fastest page for the Brief, Dossier and Archive sizes. Custom pages have no best time.",
                ],
            },
            Page {
                title: "Mouse and keyboard",
                keywords: &["keyboard", "mouse"],
                body: &[
                    "Click to uncover a cell. Right-click to seal or unseal it. Click or middle-click a number to open around it.",
                    "Arrow keys move the yellow frame. Home, End, Page Up and Page Down jump to the edges. Space or Enter uncovers, or opens around a number. F seals a cell. F2 starts a new file.",
                ],
            },
        ],
    )
});

static SKI: LazyLock<Book> = LazyLock::new(|| {
    book(
        "skifree",
        "Plausible Ski Help",
        &[
            Page {
                title: "Plausible Ski",
                keywords: &["ski", "skifree", "downhill", "cold aisle"],
                body: &[
                    "Dario skis down the cold aisle of a data center. Server racks and GPU dies stand in for the trees and rocks of the old downhill games. Reach 3000 m and the cold aisle is behind you.",
                ],
            },
            Page {
                title: "How to play",
                keywords: &["rules", "yetis", "tokens", "gates"],
                body: &[
                    "The skis run downhill on their own. Left and Right steer, Down tucks for speed, and Up brakes. Hitting a rack, a die or a sign's post is a crash: a second on the floor, then you are off again.",
                    "Tokens pay 100. A pair of COLD AISLE, HOT AISLE or company flags is a gate: ski through the gap and it pays 150. The status bar keeps metres, temperature, speed, tokens and gates.",
                    "At 2000 m the Thermal Yeti wakes and chases you. He is faster than an easy run and slower than a tuck. Tucking heats the chip: the gauge on the status bar climbs, and a full gauge throttles you to a crawl for a moment. Bursts of tucking, with a cool spell between them, keep you ahead.",
                    "The run ends when the yeti catches you, or in your favour at 3000 m. The best score and distance stay in SKI.INI.",
                ],
            },
            Page {
                title: "Mouse and keyboard",
                keywords: &["keyboard", "keys", "pause"],
                body: &[
                    "Left and Right arrows or A and D steer. Down or S tucks. Up or W brakes. P or Escape pauses, and so does switching to another window. M turns the sound off and on.",
                    "F2 starts a new run, and Enter starts one after a run has ended. F1 opens this book.",
                ],
            },
        ],
    )
});

pub fn patience() -> &'static Book {
    &PATIENCE
}

pub fn declassify() -> &'static Book {
    &DECLASSIFY
}

pub fn ski() -> &'static Book {
    &SKI
}
