#!/bin/bash
# Stage only public files, outside the Git checkout when deploying.
set -eu
cd "$(dirname "$0")/.."
out=${1:-target/pos-site}
mkdir -p "$out"
cp site/index.html site/style.css site/site.js "$out/"
cp assets/pdl/icons/{setup,progman,pi,janus,notepad,winhelp}.ico "$out/"
cp docs/screenshots/{PlausibleOS,Pi,Providers,Wallpaper,RetailBox,Navigator}.png "$out/"
cp docs/bounties.json "$out/"
