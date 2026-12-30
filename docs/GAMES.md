# Games

The Games group holds three PlausibleOS originals. Janus Patience plays Klondike. Declassify is a mine-clearing puzzle on a censored page. Plausible Ski is a downhill run through the cold aisle of a data center: Dario Amodei skis, server racks and GPU dies stand in for the trees and rocks, and at 2000 m Sam Altman wakes as the Thermal Yeti and gives chase. All follow the public rules of their genre, and their code and art were written for this project.

| Janus Patience | Declassify | Plausible Ski |
|:---:|:---:|:---:|
| ![Janus Patience in the middle of a deal](screenshots/games/patience-midgame.png) | ![Declassify with one cell sealed](screenshots/games/declassify-marked.png) | ![The Thermal Yeti chasing Dario down the cold aisle](screenshots/games/skifree-descent.png) |

Each has its own F1 Help with the rules, scoring and keys. Plausible Ski's rules are in [logic.rs](../src/games/skifree/logic.rs): a seeded aisle, tucking that heats the chip until it throttles, gates and tokens, the yeti at 2000 m and the exit at 3000 m.

The company marks on the gate flags and tokens are pixel drawings of the OpenAI and Anthropic logos, used here for the parody.

## Add a game

A game is one Rust app and one row in the registry in [src/games.rs](../src/games.rs). Program Manager, File, Run, the window factory, the icon and Help all read that row.

1. Write the rules in `src/games/<name>/logic.rs` with no drawing and no clock. Take a seed, use [Rng](../src/games/rng.rs) and unit test the moves, the score and the win.
2. Write the app in `src/games/<name>.rs` by implementing [App](../src/api.rs).
3. Add a variant to `Game`, list it in `Game::ALL` and give it an `Info` row: name, command, window size, smallest size, icon, factory and Help book.
4. Draw a 32 by 32 icon in [art.rs](../src/games/art.rs) and add a Help book in [help.rs](../src/games/help.rs).
5. Add the variant to the distinct icon test in [icons.rs](../src/icons.rs).
6. Play it from Program Manager to a win in [tests/games.rs](../tests/games.rs).

A few things the existing two rely on:

* `draw` gets the client rectangle in desktop pixels. `event` gets client-local pixels and the client size. Work out the layout from the size in both places.
* End `draw` with `c.preserve_rgb(r)` so the dark scheme leaves your colors alone.
* `App::key_up` reports every key release while the window is active. Let go of held keys on `Event::Blur`, since the next window gets the release, and pause there if the game runs in real time.
* Time comes from `Event::Tick`. Return true from `animating` only while something moves, since it repaints 25 times a second.
* `create` gets the profile folder, or `None` in a headless session. With `None`, read and write nothing and start from number 1.
* Set `fixed` when the app sizes its own window with `Action::ResizeClient`.
* `sound::play` plays a cue from [sound.rs](../src/sound.rs), where a new sound is a row of notes. Headless sessions stay silent, and so does everything when Control Panel's Sound switch is off.
* [Panel](../src/games/panel.rs) is a small dialog for numbers and messages inside the window.

A new game appears in the Games group of a fresh profile. To add it to layouts saved by earlier builds, give the layout a new version in [settings.rs](../src/manager/settings.rs) and install the game for older versions only, as Plausible Ski does. A shortcut the user deletes later then stays deleted.

## Tests and reference frames

```sh
cargo test --locked games
cargo test --locked --test games
```

The second command compares each game's client area with the PNG files in [tests/games](../tests/games). After an intended art change, rewrite them with `BLESS_GAMES=1` and look at the images before you commit. `SAVE_SCREENS=1` also writes whole 640 by 480 frames to `target/screens`.

## The stock Games group

The reference desktop used by the pixel comparisons still loads the stock GAMES.GRP, Solitaire and Minesweeper shortcuts included, because four captured frames show them. The app you run replaces those two with the originals, including in a layout saved by an earlier build.
