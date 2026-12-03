#!/usr/bin/env bash
# Runs a command under a headless Wayland compositor and exits with the
# command's status.
#
# Usage: run_under_wayland.sh gnome|kde COMMAND [ARGUMENT...]
#
#   gnome  mutter --headless with one 1280x800 virtual monitor
#   kde    kwin_wayland --virtual at 1280x800
#
# Run it inside dbus-run-session. GTK is pointed at the compositor's socket,
# and LEANROWS_GTK_COMPOSITOR names the compositor and its version for the
# test output.
set -euo pipefail

compositor="$1"
shift
socket=leanrows-wayland-0
# A fresh runtime directory per launch, so a socket left by an earlier
# compositor cannot be taken for this one's.
XDG_RUNTIME_DIR="$(mktemp -d)"
export XDG_RUNTIME_DIR
chmod 700 "$XDG_RUNTIME_DIR"
log="$(mktemp)"

case "$compositor" in
  gnome)
    LEANROWS_GTK_COMPOSITOR="$(mutter --version | head -n 1)"
    mutter --headless --wayland --no-x11 --virtual-monitor 1280x800 \
      --wayland-display "$socket" >"$log" 2>&1 &
    ;;
  kde)
    LEANROWS_GTK_COMPOSITOR="$(kwin_wayland --version | head -n 1)"
    kwin_wayland --virtual --width 1280 --height 800 --no-lockscreen \
      --socket "$socket" >"$log" 2>&1 &
    ;;
  *)
    echo "unknown compositor: $compositor" >&2
    exit 2
    ;;
esac
compositor_pid=$!
trap 'kill "$compositor_pid" 2>/dev/null || true' EXIT

for _ in $(seq 1 100); do
  [ -S "$XDG_RUNTIME_DIR/$socket" ] && break
  if ! kill -0 "$compositor_pid" 2>/dev/null; then
    break
  fi
  sleep 0.1
done
if [ ! -S "$XDG_RUNTIME_DIR/$socket" ]; then
  echo "$LEANROWS_GTK_COMPOSITOR did not open $socket; its output:" >&2
  cat "$log" >&2
  exit 1
fi
echo "compositor: $LEANROWS_GTK_COMPOSITOR on $socket"

export WAYLAND_DISPLAY="$socket"
export LEANROWS_GTK_COMPOSITOR
set +e
"$@"
status=$?
set -e
exit "$status"
