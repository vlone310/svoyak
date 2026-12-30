#!/bin/sh
# Installs the app from a .dmg on a clean Mac, makes a pack and plays a whole game.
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

# Wake the display; from here on the app itself must keep it on.
caffeinate -u -t 2
/Applications/Svoyak.app/Contents/MacOS/svoyak-desktop > app.log 2>&1 &
sleep 5
pmset -g assertions | grep "caffeinate.*PreventUserIdleDisplaySleep"

# Make a pack in the editor and check what it has saved.
picture="$(cd "$e2e" && pwd)/pack/media/sunset.jpg"
mkdir -p screenshots
osascript -l JavaScript "$e2e/editor-macos.js" "$picture" || {
  screencapture -x screenshots/editor-failed.png
  pmset -g assertions
  tail -20 app.log
  exit 1
}
grep "Пак с Mac" "$data/packs/Пак с Mac/pack.yaml"
grep "Что на картинке?" "$data/packs/Пак с Mac/pack.yaml"
cmp "$picture" "$data/packs/Пак с Mac/sunset.jpg"

SCREENSHOT='screencapture -x "$FILE"' node "$e2e/play.mjs" app.log screenshots
pgrep -x svoyak-desktop

# Sound and video of the pack must really start.
grep -E "^(playing|error): " app.log || true
grep "^playing: media/звук 1.mp3$" app.log
grep "^playing: media/clip.mp4$" app.log
if grep "^error: " app.log; then exit 1; fi
