#!/usr/bin/env bash
# Captures the screen while the macOS app shows a file, for the macOS job.
#
# The app is started with --hold-test, which prints one line when the first
# rows are drawn and quits a few seconds later. The capture is taken once
# that line appears. GitHub's artifact downloads go through a storage host
# some environments cannot reach, so the capture is also printed, scaled
# down, as base64 between BEGIN and END lines in the job log.
#
# Usage: capture_macos.sh BINARY FILE OUT.png
set -euo pipefail

binary=${1:?usage: capture_macos.sh BINARY FILE OUT.png}
file=${2:?usage: capture_macos.sh BINARY FILE OUT.png}
out=${3:?usage: capture_macos.sh BINARY FILE OUT.png}
log=$(mktemp)
trap 'rm -f "$log"' EXIT

"$binary" --hold-test 8 "$file" > "$log" 2>&1 &
pid=$!
for _ in $(seq 1 600); do
  grep -q '^leanrows.macos-hold ' "$log" && break
  kill -0 "$pid" 2>/dev/null || break
  sleep 0.1
done
if ! grep -q '^leanrows.macos-hold ' "$log"; then
  echo "the app never drew its first rows:" >&2
  cat "$log" >&2
  exit 1
fi
grep '^leanrows.macos-hold ' "$log"
sleep 1
screencapture -x -o "$out"
wait "$pid"

small="${out%.png}.small.png"
sips -Z 1280 "$out" --out "$small" > /dev/null
echo "BEGIN CAPTURE $(basename "$out")"
base64 < "$small" | fold -w 76
echo "END CAPTURE $(basename "$out")"
rm -f "$small"
