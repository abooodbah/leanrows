#!/usr/bin/env bash
# Prints every PNG in a folder to the log as base64, for environments that
# cannot download artifacts.
#
# Usage: print_pngs.sh FOLDER
set -euo pipefail
for png in "$1"/*.png; do
  echo "BEGIN-PNG $(basename "$png")"
  base64 < "$png" | tr -d '\r\n' | fold -w 3000 | sed 's/^/PNG-B64 /'
  echo
  echo "END-PNG $(basename "$png")"
done
