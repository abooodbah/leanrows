#!/usr/bin/env bash
# Captures the screen while the macOS app shows its settings window, and a
# file opened a second time after it was left at its end, in light and dark.
#
# Usage: capture_macos_settings.sh BINARY FILE OUT_FOLDER
set -euo pipefail
binary=$1
file=$2
out=$3
mkdir -p "$out"
press() {
  osascript -e "tell application \"System Events\" to $1"
}
for theme in light dark; do
  defaults delete io.github.abooodbah.LeanRows 2>/dev/null || true
  dark=false
  [ "$theme" = dark ] && dark=true
  osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $dark"
  rm -rf "$HOME/Library/Application Support/LeanRows"
  "$binary" "$file" &
  pid=$!
  sleep 4
  press 'keystroke "," using command down'
  sleep 2
  screencapture -x -o "$out/macos-settings-$theme.png"
  # The window's last groups are below the shortcuts.
  osascript -l JavaScript -e "ObjC.import('CoreGraphics');
    \$.CGWarpMouseCursorPosition({x: \$.CGDisplayBounds(\$.CGMainDisplayID()).size.width / 2, y: \$.CGDisplayBounds(\$.CGMainDisplayID()).size.height / 2});
    for (let i = 0; i < 60; i++) { \$.CGEventPost(0, \$.CGEventCreateScrollWheelEvent2(null, 1, 1, -10, 0, 0)); delay(0.02); }"
  sleep 2
  screencapture -x -o "$out/macos-settings-end-$theme.png"
  press 'key code 53'
  sleep 1
  press 'key code 119 using command down'
  press 'key code 119'
  sleep 2
  kill "$pid"
  wait "$pid" || true
  "$binary" "$file" &
  pid=$!
  sleep 4
  screencapture -x -o "$out/macos-reopened-$theme.png"
  kill "$pid"
  wait "$pid" || true
  for png in "$out"/macos-*-"$theme".png; do
    sips -Z 1280 "$png" > /dev/null
  done
done
