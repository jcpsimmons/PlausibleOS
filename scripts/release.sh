#!/bin/bash
# Build the downloadable release in dist/release: DMG, updater archive, signed
# update manifest, checksums and a pinned Homebrew cask.
#
# Every credential is optional. Without them the build is signed ad-hoc and the
# script says what is missing. docs/RELEASE.md lists the settings.
#   SIGN_IDENTITY     codesign identity; default: first Developer ID Application.
#                     Use - to force an ad-hoc signature.
#   NOTARY_PROFILE    notarytool keychain profile name
#   NOTARY_KEYCHAIN   keychain holding that profile, if not the default
#   UPDATE_SIGNING_KEY or UPDATE_SIGNING_KEY_FILE
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
export MACOSX_DEPLOYMENT_TARGET=12.0

version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
missing=()
./scripts/build-app.sh
mkdir -p dist target
stage=$(mktemp -d "$PWD/target/release.XXXXXX")
trap 'rm -rf "$stage"' EXIT
out="$stage/release"
app="$stage/image/PlausibleOS.app"
zip="$out/PlausibleOS-arm64.zip"
dmg="$out/PlausibleOS-arm64.dmg"
mkdir -p "$out" "$stage/image"
ditto dist/PlausibleOS.app "$app"

identity=${SIGN_IDENTITY:-$(security find-identity -v -p codesigning |
  awk -F'"' '/"Developer ID Application:/ {print $2; exit}')}
if [[ -z $identity || $identity == - ]]; then
  identity=-
  timestamp=--timestamp=none
  missing+=("Developer ID Application identity: the app and DMG are signed ad-hoc and Gatekeeper will block them")
else
  timestamp=--timestamp
  echo "Signing as $identity"
fi

codesign --force --options runtime $timestamp \
  --entitlements resources/PlausibleOS.entitlements --sign "$identity" "$app"
codesign --verify --deep --strict --verbose=2 "$app"

notarize=
if [[ $identity != - && -n ${NOTARY_PROFILE:-} ]]; then
  notarize=1
elif [[ -z ${NOTARY_PROFILE:-} ]]; then
  missing+=("NOTARY_PROFILE: nothing is notarized or stapled")
else
  missing+=("notarization needs a Developer ID signature: NOTARY_PROFILE was ignored")
fi

# notarytool can exit 0 for a rejected upload, so read the status.
submit() {
  local result="$stage/notary.json"
  xcrun notarytool submit "$1" --keychain-profile "$NOTARY_PROFILE" \
    ${NOTARY_KEYCHAIN:+--keychain "$NOTARY_KEYCHAIN"} \
    --wait --timeout 30m --output-format json >"$result"
  cat "$result"
  if [[ $(plutil -extract status raw -o - "$result") != Accepted ]]; then
    echo "Notarization was rejected. Read the log with: xcrun notarytool log <id>" >&2
    exit 1
  fi
}

if [[ $notarize ]]; then
  ditto -c -k --keepParent --norsrc "$app" "$stage/notarize.zip"
  submit "$stage/notarize.zip"
  xcrun stapler staple "$app"
fi

ditto -c -k --keepParent --norsrc "$app" "$zip"
ln -s /Applications "$stage/image/Applications"
hdiutil create -quiet -volname PlausibleOS -srcfolder "$stage/image" -fs HFS+ -format UDZO "$dmg"
if [[ $identity != - ]]; then
  codesign --force --timestamp --sign "$identity" "$dmg"
fi
if [[ $notarize ]]; then
  submit "$dmg"
  xcrun stapler staple "$dmg"
fi

default_key="$HOME/.config/plausibleos/update_ed25519.key"
if [[ -z ${UPDATE_SIGNING_KEY:-} && -z ${UPDATE_SIGNING_KEY_FILE:-} && -f $default_key ]]; then
  export UPDATE_SIGNING_KEY_FILE="$default_key"
fi
if [[ -n ${UPDATE_SIGNING_KEY:-}${UPDATE_SIGNING_KEY_FILE:-} ]]; then
  cargo run --quiet --locked --example sign_update -- sign "$zip" "$version" "$out"
else
  missing+=("UPDATE_SIGNING_KEY: no update manifest, so installed copies will not see this release")
fi

sha=$(shasum -a 256 "$dmg" | awk '{print $1}')
sed -e "s|^  version .*|  version \"$version\"|" \
    -e "s|^  sha256 .*|  sha256 \"$sha\"|" \
    -e "s|releases/latest/download/|releases/download/v#{version}/|" \
    packaging/homebrew/plausibleos.rb >"$out/plausibleos.rb"
(cd "$out" && shasum -a 256 PlausibleOS* >SHA256SUMS)

rm -rf dist/release
mv "$out" dist/release
echo
echo "PlausibleOS $version is in $PWD/dist/release"
if ((${#missing[@]})); then
  echo "Not a distributable release. Missing:"
  printf '  - %s\n' "${missing[@]}"
fi
