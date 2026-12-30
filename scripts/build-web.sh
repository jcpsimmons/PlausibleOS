#!/bin/bash
# Build a static folder that runs the desktop in a browser tab. It needs only
# cargo and the wasm32-unknown-unknown target. Serve the folder over HTTPS or
# from localhost. Nothing here publishes it.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
out="${1:-dist/web}"
if ! rustc --print target-libdir --target wasm32-unknown-unknown | xargs test -d; then
  echo 'Install the target first: rustup target add wasm32-unknown-unknown' >&2
  exit 1
fi
# Panic messages carry source paths. Keep this machine's folders out of them.
# web.rs supplies random bytes, so the page needs no wasm-bindgen glue.
export RUSTFLAGS="${RUSTFLAGS:-} --cfg getrandom_backend=\"custom\" --remap-path-prefix=$PWD=. --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$HOME=home"
# The library is a cdylib only here, so the Mac build is unchanged.
cargo rustc --locked --lib --crate-type cdylib --profile web --target wasm32-unknown-unknown
mkdir -p "$out"
cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/web/plausibleos.wasm" "$out/"
if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Os --enable-bulk-memory --enable-nontrapping-float-to-int \
    --enable-sign-ext --enable-mutable-globals "$out/plausibleos.wasm" -o "$out/plausibleos.wasm"
fi
cp web/index.html web/pos.css web/pos.js "$out/"
size() { wc -c | tr -d ' '; }
wasm="$out/plausibleos.wasm"
echo "Built $out"
echo "wasm raw     $(size < "$wasm") bytes"
echo "wasm gzip    $(gzip -9c "$wasm" | size) bytes"
if command -v brotli >/dev/null 2>&1; then
  echo "wasm brotli  $(brotli -q 11 -c "$wasm" | size) bytes"
else
  echo 'wasm brotli  not measured, brotli is not installed'
fi
