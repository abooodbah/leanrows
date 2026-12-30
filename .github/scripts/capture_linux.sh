#!/usr/bin/env bash
# Captures the GTK window in light and dark: the settings panel, and a file
# opened a second time after it was left near its end. It runs inside
# xvfb-run and dbus-run-session.
#
# Usage: capture_linux.sh BINARY FILE OUT_FOLDER
set -euo pipefail
binary=$1
file=$(realpath "$2")
out=$3
mkdir -p "$out"
export GSK_RENDERER=cairo GTK_A11Y=none
for theme in Light Dark; do
  home=$(mktemp -d)
  export XDG_CONFIG_HOME=$home/config XDG_STATE_HOME=$home/state XDG_CACHE_HOME=$home/cache
  mkdir -p "$XDG_CONFIG_HOME/leanrows"
  printf '[Reader]\nTheme=%s\n' "$theme" > "$XDG_CONFIG_HOME/leanrows/settings.ini"
  name=$(tr '[:upper:]' '[:lower:]' <<<"$theme")
  start() {
    "$binary" "$file" &
    pid=$!
    window=$(xdotool search --sync --onlyvisible --pid "$pid" | tail -1)
    sleep 3
    xdotool windowfocus "$window"
  }
  stop() {
    kill "$pid"
    wait "$pid" || true
  }
  start
  xdotool key F1
  sleep 2
  import -window "$window" "$out/linux-settings-$name.png"
  # The panel's last groups are below the shortcuts.
  xdotool mousemove --window "$window" 850 400 click --repeat 80 --delay 20 5
  sleep 2
  import -window "$window" "$out/linux-settings-end-$name.png"
  xdotool key Escape
  sleep 1
  xdotool key ctrl+End
  sleep 2
  stop
  start
  import -window "$window" "$out/linux-reopened-$name.png"
  stop
done
