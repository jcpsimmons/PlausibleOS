# Contributing to PlausibleOS

You can get a first pull request open in an evening. The build takes a few minutes, the tests run without a window, and you don't need a copy of Windows 3.1.

Pick something from [Good first ports](docs/BOUNTIES.md#good-first-ports). B01 is the smallest. Calendar is missing two Help commands, and the window manager already knows what to do with them. It comes to two lines in a menu and one test.

## Set up

You need an Apple Silicon Mac, Apple's command line tools and Rust. CI uses Rust 1.93.1, so match that if a lint surprises you.

```sh
xcode-select --install
git clone https://github.com/YOUR-NAME/PlausibleOS.git
cd PlausibleOS
git checkout -b calendar-help
cargo test --locked
```

Fork the repo first and put your own GitHub name in that URL. The default branch is `master`.

To run the app, build the bundle and double-click **dist/PlausibleOS.app**.

```sh
./scripts/build-app.sh
```

## Find your way around

[docs/PORT.md](docs/PORT.md) follows one keypress from the Mac through the window manager to the screen. Read that, then these three files.

* [src/api.rs](src/api.rs) has the `App` trait. Every program implements it.
* [src/manager.rs](src/manager.rs) has the table of programs and the names you can type into Run.
* The source of the app you want to change. Most are one file plus a folder with the same name.

[docs/BOUNTIES.md](docs/BOUNTIES.md) lists what is missing, by app, with the files to start in. [docs/SOURCE-MAP.tsv](docs/SOURCE-MAP.tsv) ties each translated function to the original procedure it came from.

## The standard for a port

This is a port, so "looks about right" doesn't count. Each of these has its own source of truth.

| What | Where the answer comes from | How you prove it |
|---|---|---|
| Behavior | The original source | A test that drives the app and checks the state it ends in |
| Graphics | The original resources | The original in `assets/classic`, new art for it in `assets/pdl`, and both in [the manifest](assets/manifest.tsv). Only the new art goes in the app |
| Pixels | A capture of the original running at 640 × 480 | A frame in `tests/vga` that matches with zero different pixels |

When the Mac can't do what the original did, pick something sensible and say so in a comment and in the pull request. Print Manager is an example. It reads the Mac's queues because there is no Win16 spooler.

### If you don't have the original source

The archive isn't in this repo. Please don't paste original source into an issue or a pull request.

A lot of work doesn't need it. Every bounty says whether it does. The bundled Help books describe what each command is supposed to do, and you can watch the behavior in your own copy of Windows 3.1. Say which one you used.

### Tests

Unit tests sit next to the code. The ones in [tests/workflows.rs](tests/workflows.rs) drive the whole desktop with keys and clicks, and they are the best examples to copy.

```sh
cargo test --locked --lib calendar      # one app
cargo test --locked --test workflows    # whole-desktop tests
cargo test --locked --test vga          # full frames against the captures
```

Tests run on a clean machine with no display. They can't use the network, a printer, a microphone, the Keychain or the original archive. If yours has to, mark it `#[ignore]` and say how to run it.

When a frame doesn't match, the VGA test writes what it drew to `target/screens`. Open it next to the PNG in `tests/vga`. Never edit a capture to make a test pass.

### Adding a capture

1. Run the original at 640 × 480 in 16 colors. We use DOSBox-X.
2. Save a lossless PNG as `tests/vga/NAME_clean.png`.
3. Add a row to [tests/vga/captures.tsv](tests/vga/captures.tsv) with the file name, its SHA-256, the launch command, the keys you sent and the name of your raw capture.
4. Add the matching steps to [tests/vga.rs](tests/vga.rs).

[docs/VERIFICATION.md](docs/VERIFICATION.md) explains how the existing captures were made.

### Updating the source map

If you translated an original procedure, add a row to `docs/SOURCE-MAP.tsv`. The columns are area, Rust file, Rust function, original file, original procedure, line number, what you covered and the SHA-256 of the original file. If you have the archive, check your row.

```sh
python3 scripts/verify-source.py /path/to/WIN31.7z
```

Then rebuild the bounty board. Your bounty should drop off it without you touching the list. CI fails when the board is out of date, so do this after any menu change too.

```sh
python3 scripts/bounties.py
```

## Before you push

CI runs these commands on an Apple Silicon Mac, in this order. Run them yourself first.

```sh
cargo fmt --all -- --check
rustfmt --edition 2024 --check src/help/topics/pack.rs
python3 scripts/test_bounties.py
python3 scripts/bounties.py --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --release --locked
cargo test --workspace --all-targets --locked
```

CI also lints, builds and tests on Linux, and runs the [browser build](docs/HOSTS.md) in headless Chrome. If you touch files, clocks, threads or the network, go through `src/platform.rs`, because a browser tab has none of those in Rust's standard library.

If you changed the packaging, the PDF output or a screenshot in the README, run `./scripts/verify.sh` too. It does the same checks, then builds the app, unpacks the ZIP and tests what's inside.

## Commits and pull requests

A commit message is one sentence that says what is now true. Start with a verb and skip the prefix.

```text
Translate printing for Notepad, Paintbrush, Write and Help with a native macOS PDF printer
Copy opaque SRCCOPY scans directly and preserve masked pixels
```

The pull request title follows the same rule, because it becomes the commit on `master`. The template gives you the sections. Fill in all of them. Somebody will read that text in two years to find out why the code is like this, and it might be you.

* **What this adds and why.** Name the bounty or issue.
* **How it works.** The design, and the files that matter.
* **How to try it.** Steps from launch.
* **How it was verified.** The commands you ran and what they printed. If you skipped one, say that.
* **Limits and known gaps.** What it still gets wrong.
* **Follow-ups.** What the next person could pick up.

Keep it to one bounty. Two small pull requests are easier to review than one big one, and a half-finished port is welcome if it works and says where it stops.

You can use a coding agent. This repo ships one. You still have to understand the change, run the checks yourself and answer questions about it.

## Review and merge

`CODEOWNERS` asks Dr. Josh C. Simmons for a review on every pull request. CI has to pass and your branch has to be up to date with `master`. Then it gets squashed into one commit.

Review looks at three things: whether the behavior matches the original, whether a test would catch it breaking, and whether the change can hurt somebody's files. That last one matters because saves are real. Paint code never writes a file, saves go through the shared document code, and a file name never goes to a shell.

## Report a bug or suggest something

Use the [issue forms](https://github.com/jcpsimmons/PlausibleOS/issues/new/choose). For a bug, a screenshot of the PlausibleOS window helps more than anything else you can send. If it looks wrong next to real Windows 3.1, send both.
