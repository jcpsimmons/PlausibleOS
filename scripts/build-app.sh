#!/bin/bash
# Run from any directory. Keep the last working app until the new one is signed.
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
export MACOSX_DEPLOYMENT_TARGET=12.0
triple=aarch64-apple-darwin
cargo build --release --locked --target "$triple" --bin plausibleos
cargo run --quiet --locked --example iconset
mkdir -p dist
stage=$(mktemp -d "$PWD/target/bundle.XXXXXX")
trap 'rm -rf "$stage"' EXIT
app="$stage/PlausibleOS.app"
exe="$app/Contents/MacOS/PlausibleOS"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "target/$triple/release/plausibleos" "$exe"
cp resources/Info.plist "$app/Contents/"
# The fonts in the PDL pack ask for their licenses to travel with them.
cp -R assets/pdl/LICENSES "$app/Contents/Resources/FontLicenses"
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
plutil -replace CFBundleShortVersionString -string "$version" "$app/Contents/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
iconutil -c icns target/PlausibleOS.iconset -o "$app/Contents/Resources/PlausibleOS.icns"
test "$(lipo -archs "$exe")" = arm64
if otool -L "$exe" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib/|/System/Library/)'; then
  echo "Unexpected non-system library dependency." >&2
  exit 1
fi
codesign --force --sign - --timestamp=none "$app"
codesign --verify --deep --strict --verbose=2 "$app"
ditto -c -k --keepParent --norsrc "$app" "$stage/PlausibleOS-arm64.zip"
if [[ -e dist/PlausibleOS.app ]]; then
  mv dist/PlausibleOS.app "$stage/previous.app"
fi
mv "$app" dist/
mv "$stage/PlausibleOS-arm64.zip" dist/
echo "$PWD/dist/PlausibleOS.app"
