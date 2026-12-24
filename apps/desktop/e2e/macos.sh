#!/bin/sh
# Installs the app from a .dmg on a clean Mac and plays a whole game on it.
# Usage: apps/desktop/e2e/macos.sh <file.dmg>
set -eu
e2e=$(dirname "$0")

hdiutil attach "$1" -mountpoint /tmp/svoyak -nobrowse
cp -R /tmp/svoyak/Svoyak.app /Applications/
data="$HOME/Library/Application Support/io.github.vlone310.svoyak"
mkdir -p "$data/packs"
cp -R "$e2e/pack" "$data/packs/e2e"
printf e2e > "$data/last-pack"

npm install --prefix "$e2e" --no-save playwright@1
npx --prefix "$e2e" playwright install webkit

/Applications/Svoyak.app/Contents/MacOS/svoyak-desktop > app.log 2>&1 &
sleep 5
SCREENSHOT='screencapture -x "$FILE"' node "$e2e/play.mjs" app.log screenshots
pgrep -x svoyak-desktop
