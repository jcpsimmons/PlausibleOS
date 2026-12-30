//! The originals, launched from Program Manager and played to the end with
//! the same input a Mac session sends. Key frames are compared pixel for
//! pixel with tests/games. After an intended change to the art, run
//! `BLESS_GAMES=1 cargo test --test games` and look at the new images.
use plausibleos::{
    api::*,
    control,
    desktop::Desktop,
    games::{
        Game,
        declassify::logic::{Board, Size, State},
        patience::logic::{Deal, Pile, Scoring},
        skifree::logic::{Keys, Run, State as SkiState, YETI_AT},
    },
    gdi::{Canvas, Rect},
};

// A deal that can be cleared drawing one, and a winning line for it. Each
// move is a source pile, a card count and a destination. S turns the stock.
// Columns are 1 to 7, foundations A to D and the waste W.
const DEAL: u32 = 26;
const LINE: &str = include_str!("games/deal-26.txt");

fn key(d: &mut Desktop, k: Key) {
    d.event(Input::Key(k, Mods::default()));
}
fn alt(d: &mut Desktop, c: char) {
    let mods = Mods {
        alt: true,
        ..Mods::default()
    };
    d.event(Input::Key(Key::Char(c), mods));
}
fn menu(d: &mut Desktop, heading: char, item: char) {
    alt(d, heading);
    key(d, Key::Char(item));
}
fn typed(d: &mut Desktop, text: &str) {
    for c in text.chars() {
        key(d, Key::Char(c));
        d.event(Input::Text(c.to_string()));
    }
}
fn mouse(d: &mut Desktop, x: i32, y: i32, button: Mouse) {
    d.event(Input::Down(x, y, button, Mods::default()));
    d.event(Input::Up(x, y, button, Mods::default()));
}

/// Program Manager, its Games group, then the shortcut `right` places along.
fn launch(right: usize) -> Desktop {
    control::use_brand();
    let mut d = Desktop::new(640, 480);
    menu(&mut d, 'w', '2');
    for _ in 0..right {
        key(&mut d, Key::Right);
    }
    key(&mut d, Key::Enter);
    d
}

fn crop(c: &Canvas, r: Rect) -> image::RgbImage {
    image::RgbImage::from_fn(r.w as u32, r.h as u32, |x, y| {
        let p = c.pixels[((r.y + y as i32) * c.w + r.x + x as i32) as usize];
        let [_, red, green, blue] = p.to_be_bytes();
        image::Rgb([red, green, blue])
    })
}

/// The game's client area only, so work on the rest of the desktop cannot
/// change these frames. SAVE_SCREENS=1 also writes whole frames.
fn frame(d: &mut Desktop, name: &str) {
    let client = d.active_client().expect("a game window");
    let canvas = d.render().clone();
    if std::env::var_os("SAVE_SCREENS").is_some() {
        std::fs::create_dir_all("target/screens").unwrap();
        crop(&canvas, Rect::new(0, 0, 640, 480))
            .save(format!("target/screens/{name}.png"))
            .unwrap();
    }
    let actual = crop(&canvas, client);
    let path = format!("tests/games/{name}.png");
    if std::env::var_os("BLESS_GAMES").is_some() {
        actual.save(&path).unwrap();
    }
    let expected = image::open(&path).expect("reference frame").to_rgb8();
    assert_eq!(expected.dimensions(), actual.dimensions(), "{name}");
    let differing = expected
        .pixels()
        .zip(actual.pixels())
        .filter(|(a, b)| a != b)
        .count();
    if differing != 0 {
        std::fs::create_dir_all("target/screens").unwrap();
        actual
            .save(format!("target/screens/{name}.actual.png"))
            .unwrap();
    }
    assert_eq!(differing, 0, "{name}: see target/screens");
}

fn pile(code: char) -> Pile {
    match code {
        'W' => Pile::Waste,
        'A'..='D' => Pile::Foundation(code as u8 - b'A'),
        _ => Pile::Tableau(code as u8 - b'1'),
    }
}

fn parse(token: &str) -> Option<(Pile, usize, Pile)> {
    let mut chars = token.chars();
    let from = chars.next()?;
    let to = chars.next_back()?;
    Some((pile(from), chars.as_str().parse().ok()?, pile(to)))
}

#[test]
fn the_recorded_line_is_legal_and_clears_the_deal() {
    let mut deal = Deal::new(DEAL, 1, Scoring::Standard, 0);
    for (n, token) in LINE.split_whitespace().enumerate() {
        let legal = match parse(token) {
            Some((from, count, to)) => deal.move_cards(from, count, to),
            None => token == "S" && deal.turn(),
        };
        assert!(legal, "move {n}: {token}");
    }
    assert!(deal.won());
}

// Move the keyboard frame to a pile, reaching `count` cards down a column.
fn go(d: &mut Desktop, pile: char, count: usize) {
    match pile {
        '1'..='7' => {
            key(d, Key::Char(pile));
            for _ in 1..count {
                key(d, Key::Up);
            }
        }
        _ => {
            key(d, Key::Home);
            let right = if pile == 'W' {
                1
            } else {
                2 + pile as usize - 'A' as usize
            };
            for _ in 0..right {
                key(d, Key::Right);
            }
        }
    }
}

fn play(d: &mut Desktop, token: &str) {
    if token == "S" {
        key(d, Key::Char('d'));
        return;
    }
    let mut chars = token.chars();
    let from = chars.next().unwrap();
    let to = chars.next_back().unwrap();
    go(d, from, chars.as_str().parse().unwrap());
    key(d, Key::Space);
    go(d, to, 1);
    key(d, Key::Space);
}

#[test]
fn patience_from_program_manager_to_a_win() {
    let mut d = launch(0);
    assert_eq!(d.active_kind(), Some(Kind::Game(Game::Patience)));
    d.event(Input::Tick(1000));
    menu(&mut d, 'g', 's');
    typed(&mut d, &DEAL.to_string());
    key(&mut d, Key::Enter);
    frame(&mut d, "patience-deal");

    let moves: Vec<&str> = LINE.split_whitespace().collect();
    let (opening, rest) = moves.split_at(moves.len() / 2);
    for token in opening {
        play(&mut d, token);
    }
    frame(&mut d, "patience-midgame");
    for token in rest {
        play(&mut d, token);
    }

    // The show runs, asks for quick repaints, then holds still.
    d.event(Input::Tick(1040));
    let redraw = d.event(Input::Tick(3600));
    assert!(redraw.iter().any(|a| matches!(a, HostAction::Redraw)));
    if std::env::var_os("SAVE_SCREENS").is_some() {
        std::fs::create_dir_all("target/screens").unwrap();
        crop(d.render(), Rect::new(0, 0, 640, 480))
            .save("target/screens/patience-show.png")
            .unwrap();
    }
    d.event(Input::Tick(12_000));
    frame(&mut d, "patience-won");
    let still = d.render().pixels.clone();
    d.event(Input::Tick(20_000));
    assert_eq!(d.render().pixels, still);

    // F2 deals the next number.
    key(&mut d, Key::F(2));
    assert_ne!(d.render().pixels, still);
}

// Client-relative card positions, for the pointer.
struct Columns {
    client: Rect,
}
impl Columns {
    fn point(&self, column: i32, y: i32) -> (i32, i32) {
        let gap = (self.client.w - 7 * 68) / 8;
        let left = (self.client.w - 7 * 68 - 6 * gap) / 2 + column * (68 + gap);
        (self.client.x + left + 34, self.client.y + y)
    }
}

#[test]
fn patience_pointer_drag_double_click_and_undo() {
    let mut d = launch(0);
    let table = Columns {
        client: d.active_client().unwrap(),
    };
    menu(&mut d, 'g', 's');
    typed(&mut d, &DEAL.to_string());
    key(&mut d, Key::Enter);
    let dealt = d.render().pixels.clone();
    // Everything above the status line, which counts moves and undos.
    let above = ((table.client.bottom() - 18) * 640) as usize;
    let drag = |d: &mut Desktop, from: (i32, i32), to: (i32, i32)| {
        d.event(Input::Down(from.0, from.1, Mouse::Left, Mods::default()));
        d.event(Input::Move(to.0, to.1, Mods::default()));
        d.event(Input::Up(to.0, to.1, Mouse::Left, Mods::default()));
    };

    // The line begins: column six to two, the stock, the waste to seven.
    assert!(LINE.starts_with("612 S W17 "));
    let six = table.point(5, 160);
    let two = table.point(1, 140);
    drag(&mut d, six, two);
    let first = d.render().pixels.clone();
    assert_ne!(first[..above], dealt[..above]);
    let (sx, sy) = table.point(0, 40);
    mouse(&mut d, sx, sy, Mouse::Left);
    let turned = d.render().pixels.clone();
    assert_ne!(turned[..above], first[..above]);
    drag(&mut d, table.point(1, 40), table.point(6, 180));
    let dragged = d.render().pixels.clone();
    assert_ne!(dragged[..above], turned[..above]);

    // A drag to nowhere puts the card back.
    drag(&mut d, table.point(0, 130), (sx + 100, sy + 60));
    assert_eq!(d.render().pixels, dragged);

    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    for _ in 0..3 {
        d.event(Input::Key(Key::Char('z'), ctrl));
    }
    assert_eq!(d.render().pixels[..above], dealt[..above]);

    // Double-click finds the same move without the drag.
    d.event(Input::Tick(5000));
    mouse(&mut d, six.0, six.1, Mouse::Left);
    mouse(&mut d, six.0, six.1, Mouse::Left);
    assert_eq!(d.render().pixels[..above], first[..above]);
}

#[test]
fn patience_cards_can_change_under_a_drag() {
    // Turn the whole stock, pick up the waste card, then gather or move it
    // away by keyboard and by the right button before letting go.
    for interrupt in ["key", "button"] {
        let mut d = launch(0);
        let table = Columns {
            client: d.active_client().unwrap(),
        };
        for _ in 0..24 {
            key(&mut d, Key::Char('d'));
        }
        let waste = table.point(1, 40);
        d.event(Input::Down(waste.0, waste.1, Mouse::Left, Mods::default()));
        d.event(Input::Move(waste.0, waste.1 + 90, Mods::default()));
        if interrupt == "key" {
            key(&mut d, Key::Char('d'));
        } else {
            d.event(Input::Down(waste.0, waste.1, Mouse::Right, Mods::default()));
        }
        d.render();
        d.event(Input::Up(
            waste.0,
            waste.1 + 90,
            Mouse::Left,
            Mods::default(),
        ));
        d.render();
    }
}

// Arrow keys from wherever the frame is to a cell.
fn walk(d: &mut Desktop, w: usize, cell: usize) {
    key(d, Key::PageUp);
    key(d, Key::Home);
    for _ in 0..cell % w {
        key(d, Key::Right);
    }
    for _ in 0..cell / w {
        key(d, Key::Down);
    }
}

#[test]
fn declassify_from_program_manager_to_a_win() {
    let mut d = launch(1);
    assert_eq!(d.active_kind(), Some(Kind::Game(Game::Declassify)));
    menu(&mut d, 'g', 'o');
    typed(&mut d, "1963");
    key(&mut d, Key::Enter);
    d.event(Input::Tick(1000));

    // The same public rules give the layout the app will deal.
    let size = Size::BRIEF;
    let first = 4 * size.w + 4;
    let mut board = Board::new(size, 1963);
    board.reveal(first);
    walk(&mut d, size.w, first);
    key(&mut d, Key::Space);
    frame(&mut d, "declassify-opening");

    let sealed = (0..80).find(|&i| board.sealed(i)).unwrap();
    walk(&mut d, size.w, sealed);
    key(&mut d, Key::Char('f'));
    for ms in (2000..=9000).step_by(1000) {
        d.event(Input::Tick(ms));
    }
    frame(&mut d, "declassify-marked");

    for i in 0..80 {
        if !board.sealed(i) && !board.open(i) {
            walk(&mut d, size.w, i);
            key(&mut d, Key::Space);
            board.reveal(i);
        }
    }
    assert_eq!(board.state, State::Won);
    // The first clear is a best time. Close its panel.
    frame(&mut d, "declassify-best");
    key(&mut d, Key::Enter);
    frame(&mut d, "declassify-won");
}

#[test]
fn declassify_pointer_leak_and_sizes() {
    let mut d = launch(1);
    menu(&mut d, 'g', 'o');
    typed(&mut d, "7");
    key(&mut d, Key::Enter);
    let brief = d.active_client().unwrap();
    let size = Size::BRIEF;
    let cell = 24;
    let point = |i: usize| {
        let left = brief.x + (brief.w - size.w as i32 * cell) / 2;
        (
            left + (i % size.w) as i32 * cell + 12,
            brief.y + 40 + (i / size.w) as i32 * cell + 12,
        )
    };
    let mut board = Board::new(size, 7);
    board.reveal(0);
    let (x, y) = point(0);
    mouse(&mut d, x, y, Mouse::Left);
    let sealed: Vec<usize> = (0..80).filter(|&i| board.sealed(i)).collect();
    let (x, y) = point(sealed[0]);
    mouse(&mut d, x, y, Mouse::Right);
    let (x, y) = point(sealed[1]);
    mouse(&mut d, x, y, Mouse::Left);
    frame(&mut d, "declassify-leaked");

    // Each size resizes the window around its page.
    menu(&mut d, 'g', 'd');
    let dossier = d.active_client().unwrap();
    menu(&mut d, 'g', 'a');
    let archive = d.active_client().unwrap();
    assert!(brief.w < dossier.w && dossier.w < archive.w);
    frame(&mut d, "declassify-archive");
    menu(&mut d, 'g', 'c');
    typed(&mut d, "36");
    key(&mut d, Key::Tab);
    typed(&mut d, "22");
    key(&mut d, Key::Tab);
    typed(&mut d, "150");
    key(&mut d, Key::Enter);
    let custom = d.active_client().unwrap();
    assert!(custom.x >= 0 && custom.right() <= 640 && custom.bottom() <= 480);
    assert_eq!((custom.w, custom.h), (36 * 17 + 16, 22 * 17 + 46));
    frame(&mut d, "declassify-custom");
}

#[test]
fn f1_opens_each_game_help_book_and_about_names_it() {
    for (right, game) in [(0, Game::Patience), (1, Game::Declassify), (2, Game::Ski)] {
        let mut d = launch(right);
        menu(&mut d, 'h', 'a');
        assert!(d.render().pixels.len() == 640 * 480);
        key(&mut d, Key::Enter);
        assert_eq!(d.active_kind(), Some(Kind::Game(game)));
        key(&mut d, Key::F(1));
        assert_eq!(d.active_kind(), Some(Kind::Help));
        let title = d.active_title().unwrap();
        assert!(title.contains(game.info().name), "{title}");
        // The first link on the contents page leads to the rules.
        let contents = d.render().pixels.clone();
        key(&mut d, Key::Tab);
        key(&mut d, Key::Enter);
        assert_ne!(d.render().pixels, contents);
    }
}

// Hold and release keys on the desktop to match the keys the shadow run sees.
fn sync_keys(d: &mut Desktop, was: Keys, now: Keys) {
    let pairs = [
        (Key::Left, was.left, now.left),
        (Key::Right, was.right, now.right),
        (Key::Down, was.tuck, now.tuck),
        (Key::Up, was.brake, now.brake),
    ];
    for (key, old, down) in pairs {
        if !old && down {
            d.event(Input::Key(key, Mods::default()));
        } else if old && !down {
            d.event(Input::KeyUp(key, Mods::default()));
        }
    }
}

// The corridor of the nearest row still ahead of the skier.
fn target_lane(run: &Run) -> f32 {
    run.ents
        .iter()
        .filter(|e| e.y + e.h() > run.y - 6.0 && !e.taken)
        .min_by(|a, b| a.y.partial_cmp(&b.y).unwrap())
        .map_or(run.x, |e| e.lane)
}

// Tuck in bursts: off the throttle at 85 on the gauge, back on below 30.
fn autopilot(run: &Run, tucking: &mut bool) -> Keys {
    if run.heat < 30.0 {
        *tucking = true;
    }
    if run.heat > 85.0 || run.throttled() {
        *tucking = false;
    }
    let lane = target_lane(run);
    Keys {
        left: lane < run.x - 3.0,
        right: lane > run.x + 3.0,
        tuck: *tucking,
        brake: false,
    }
}

#[test]
fn skifree_from_program_manager_to_the_exit() {
    let mut d = launch(2);
    assert_eq!(d.active_kind(), Some(Kind::Game(Game::Ski)));
    d.event(Input::Tick(1000));
    frame(&mut d, "skifree-start");

    // The headless game rides seed 1. The same rules pick the keys a player
    // would: hold the corridor, tuck while the gauge has room, coast to cool.
    let mut run = Run::new(1);
    let mut held = Keys::default();
    let mut tucking = false;
    let mut ms = 1000u64;
    let mut yeti_frame = false;
    while run.state == SkiState::Playing {
        let now = autopilot(&run, &mut tucking);
        sync_keys(&mut d, held, now);
        held = now;
        run.step(now, 0.04);
        ms += 40;
        d.event(Input::Tick(ms));
        if !yeti_frame && run.metres() >= YETI_AT as u32 && run.yeti.is_some() {
            d.event(Input::Tick(ms));
            frame(&mut d, "skifree-yeti");
            yeti_frame = true;
        }
    }
    assert_eq!(run.state, SkiState::Escaped);
    for _ in 0..3 {
        ms += 40;
        d.event(Input::Tick(ms));
    }
    frame(&mut d, "skifree-exit");

    // Enter starts another run on the same seeded aisle.
    key(&mut d, Key::Enter);
    d.event(Input::Tick(ms + 40));
    frame(&mut d, "skifree-again");
}

#[test]
fn skifree_waits_while_help_is_open() {
    let mut d = launch(2);
    let mut ms = 1000u64;
    d.event(Input::Tick(ms));
    key(&mut d, Key::Right);
    key(&mut d, Key::F(1));
    assert_eq!(d.active_kind(), Some(Kind::Help));
    // Help gets the release. Long enough for the yeti to wake and catch him.
    d.event(Input::KeyUp(Key::Right, Mods::default()));
    for _ in 0..1000 {
        ms += 40;
        d.event(Input::Tick(ms));
    }
    let mods = Mods {
        alt: true,
        ..Mods::default()
    };
    d.event(Input::Key(Key::F(4), mods));
    assert_eq!(d.active_kind(), Some(Kind::Game(Game::Ski)));
    let paused = d.render().pixels.clone();
    d.event(Input::Tick(ms + 40));
    assert!(d.render().pixels == paused, "the run went on");
    key(&mut d, Key::Char('p'));
    d.event(Input::Tick(ms + 80));
    assert!(d.render().pixels != paused, "the run is over");
}

#[test]
fn skifree_a_standing_skier_is_caught_by_the_yeti() {
    let mut d = launch(2);
    let mut run = Run::new(1);
    let mut ms = 1000u64;
    d.event(Input::Tick(ms));
    while run.state == SkiState::Playing {
        run.step(Keys::default(), 0.04);
        ms += 40;
        d.event(Input::Tick(ms));
    }
    assert_eq!(run.state, SkiState::Caught);
    frame(&mut d, "skifree-caught");
    // The menu's best run is now a record, and Clear forgets it.
    menu(&mut d, 'g', 'r');
    frame(&mut d, "skifree-best");
    key(&mut d, Key::Enter);
    key(&mut d, Key::Tab);
    key(&mut d, Key::Enter);
    menu(&mut d, 'g', 'r');
    frame(&mut d, "skifree-best-cleared");
}
