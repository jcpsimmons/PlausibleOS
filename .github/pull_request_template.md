<!--
Title: one sentence that says what is now true. Start with a verb.
It becomes the commit on master.
-->

## What this adds and why

<!-- Name the bounty or issue, for example "Closes #12 (B01)". -->

## How it works

<!-- The design, and the files that matter. -->

## How to try it

<!-- Steps from launch. -->

## How it was verified

<!-- Paste the commands you ran and what they printed. Put screenshots here. -->

- [ ] `cargo fmt --all -- --check`
- [ ] `rustfmt --edition 2024 --check src/help/topics/pack.rs`
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings`
- [ ] `cargo build --workspace --release --locked`
- [ ] `cargo test --workspace --all-targets --locked`
- [ ] New behavior has a test that fails without this change
- [ ] New drawing has a reference capture, or I say below why it doesn't
- [ ] Translated procedures have rows in `docs/SOURCE-MAP.tsv`
- [ ] I ran `python3 scripts/bounties.py` if this closes a bounty, moves a file or changes a menu or the source map
- [ ] No original source code is pasted here or in the diff

Behavior comes from: <!-- original source, bundled Help, or my own copy of Windows 3.1 -->

## Limits and known gaps

## Follow-ups
