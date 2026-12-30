#!/bin/bash
# Rebuild the sample apps and the packages the tests use. The tests read the
# checked-in packages, so only someone changing a sample needs this script
# and the wasm32 target (rustup target add wasm32-unknown-unknown).
set -euo pipefail
cd "$(dirname "$0")/.."
target="$PWD/target/sdk"
# Keep absolute source paths out of the modules.
export RUSTFLAGS="--remap-path-prefix=$PWD=. --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$(rustc --print sysroot)=rust"
# One at a time. Cargo merges the features of crates it builds together, and
# a module may import only the capabilities its own manifest requests.
for app in hello pixels; do
  cargo build --manifest-path sdk/Cargo.toml --release --locked \
    --target wasm32-unknown-unknown --target-dir "$target" -p "$app"
done
# The interpreter for the apps Pi writes. An app that never reads the clock
# gets the build that cannot.
mkdir -p assets/pi
for clock in "" clock; do
  cargo build --manifest-path sdk/Cargo.toml --release --locked \
    --target wasm32-unknown-unknown --target-dir "$target" -p script --features "$clock"
  cp "$target/wasm32-unknown-unknown/release/script.wasm" "assets/pi/script${clock:+-$clock}.wasm"
done
unset RUSTFLAGS
mkdir -p tests/apps
for app in hello pixels; do
  stage=$(mktemp -d "$PWD/target/$app.XXXXXX")
  cp "sdk/apps/$app/manifest.json" "$stage/"
  cp "$target/wasm32-unknown-unknown/release/$app.wasm" "$stage/app.wasm"
  if [[ -f "sdk/apps/$app/icon.png" ]]; then cp "sdk/apps/$app/icon.png" "$stage/"; fi
  cargo run --quiet --locked -- --app pack "$stage" "tests/apps/$app.pos"
  rm -rf "$stage"
done
ls -l tests/apps assets/pi/*.wasm
