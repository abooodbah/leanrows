#!/usr/bin/env bash
# The Debian package in a clean Ubuntu 24.04 container, as root:
#   1. apt installs it, so every dependency must come from the Ubuntu archive;
#   2. the installed binary links, and GIO's TLS module is there for the
#      update check;
#   3. with the tools a desktop has (shared-mime-info, desktop-file-utils,
#      GIO's command line), .jsonl files have the package's type and
#      LeanRows is offered for its three file types, CSV, TSV and JSONL,
#      and not for .xlsx workbooks. GIO reads the offers from the
#      mimeinfo.cache that desktop-file-utils writes, so without it none
#      is offered;
#   4. the installed binary passes the document smoke on a CSV and an Excel
#      fixture under Xvfb and a D-Bus session;
#   5. apt purges it: dpkg forgets it, none of its files is left, and the
#      file type and the offers are gone.
#
# CI runs it in a fresh container:
#   docker run --rm -v "$PWD:/w" -w /w ubuntu:24.04 \
#     bash scripts/test-deb-lifecycle.sh PACKAGE
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 PACKAGE" >&2
  exit 2
fi
package=$(realpath -- "$1")
root=$(cd "$(dirname "$0")/.." && pwd)
app_id=io.github.abooodbah.leanrows
desktop_id="$app_id.desktop"
types="text/csv text/tab-separated-values application/jsonl"
workbook=application/vnd.openxmlformats-officedocument.spreadsheetml.sheet
fail() { echo "deb lifecycle: $*" >&2; exit 1; }
export DEBIAN_FRONTEND=noninteractive

[ "$(id -u)" = 0 ] || fail "run it as root in a clean container"
. /etc/os-release
[ "$ID:$VERSION_ID" = ubuntu:24.04 ] || fail "this is $ID $VERSION_ID, not Ubuntu 24.04"
if dpkg -s leanrows >/dev/null 2>&1; then fail "leanrows is already installed"; fi

apt-get update -qq

echo "== install"
apt-get install -y --no-install-recommends "$package" > /tmp/install.log 2>&1 || {
  tail -40 /tmp/install.log
  fail "the package did not install with its dependencies"
}
grep -E '^[0-9]+ (upgraded|newly installed)' /tmp/install.log || true
dpkg -s leanrows | grep -E '^(Package|Version|Status|Installed-Size|Depends):'
dpkg -s leanrows | grep -q '^Status: install ok installed$' || fail "dpkg does not show it installed"
dpkg -L leanrows | sort > /tmp/leanrows-files.txt
echo "$(wc -l < /tmp/leanrows-files.txt) paths installed"
[ -x /usr/bin/leanrows ] || fail "/usr/bin/leanrows is not executable"

missing=$(ldd /usr/bin/leanrows | grep 'not found' || true)
[ -z "$missing" ] || fail "libraries not found: $missing"
modules=$(dpkg -L glib-networking | grep -E '/gio/modules/libgiognutls\.so$' || true)
{ [ -n "$modules" ] && [ -f "$modules" ]; } || fail "GIO's TLS module (glib-networking) is not installed"
echo "TLS module: $modules"

echo "== a desktop's tools (for the test only)"
apt-get install -y --no-install-recommends shared-mime-info desktop-file-utils libglib2.0-bin \
  xvfb xauth dbus-x11 > /tmp/tools.log 2>&1 || { tail -20 /tmp/tools.log; fail "the test tools did not install"; }
sample=$(mktemp -d)
printf '{"a":1}\n' > "$sample/sample.jsonl"
printf '{"a":1}\n' > "$sample/sample.ndjson"
content_type() { gio info -a standard::content-type "$1" | sed -n 's/^ *standard::content-type: //p'; }
offered() { gio mime "$1" 2>/dev/null | sed -n '/^Registered applications:/,/^Recommended/p' | grep -Fxq $'\t'"$desktop_id"; }
for file in sample.jsonl sample.ndjson; do
  [ "$(content_type "$sample/$file")" = application/jsonl ] ||
    fail "$file is $(content_type "$sample/$file") after install, not application/jsonl"
done
for type in $types; do
  offered "$type" || { gio mime "$type" >&2 || true; fail "LeanRows is not offered for $type"; }
done
if offered "$workbook"; then fail "LeanRows is offered for $workbook"; fi
echo "file types: .jsonl and .ndjson are application/jsonl; LeanRows is offered for $types, not for $workbook"

echo "== document smoke of the installed binary"
smoke() {
  local fixture=$1 output line
  output=$(dbus-run-session -- xvfb-run -a -s "-screen 0 1280x800x24" \
    /usr/bin/leanrows --document-smoke-test "$fixture" 2>&1) || {
    printf '%s\n' "$output" | tail -20
    fail "the installed LeanRows failed its smoke on $fixture"
  }
  line=$(printf '%s\n' "$output" | grep -m1 '"schema":"leanrows.document-smoke"' || true)
  [ -n "$line" ] || { printf '%s\n' "$output" | tail -20; fail "no smoke line for $fixture"; }
  for check in controls accessibility keyboard_focus system_colors; do
    printf '%s\n' "$line" | grep -q "\"$check\":true" || fail "shell check $check is not true for $fixture: $line"
  done
  printf '%s\n' "$line" | grep -q "\"source_bytes\":$(stat -c %s "$fixture")[,}]" ||
    fail "source_bytes is not the size of $fixture: $line"
  echo "smoke passed: $(basename -- "$fixture")"
}
smoke "$root/tests/fixtures/document-smoke.csv"
smoke "$root/tests/fixtures/xlsx/libreoffice-document-smoke.xlsx"

echo "== purge"
apt-get purge -y leanrows > /tmp/purge.log 2>&1 || { tail -20 /tmp/purge.log; fail "the purge failed"; }
if dpkg -s leanrows >/dev/null 2>&1; then fail "dpkg still knows the package after the purge"; fi
left=()
while IFS= read -r path; do
  [ -z "$path" ] || [ "$path" = /. ] && continue
  if [ -f "$path" ] || [ -L "$path" ]; then
    left+=("$path")
  elif [ -d "$path" ] && [[ $path == *leanrows* ]]; then
    left+=("$path/")
  fi
done < /tmp/leanrows-files.txt
[ "${#left[@]}" -eq 0 ] || fail "left after the purge: ${left[*]}"
[ "$(content_type "$sample/sample.jsonl")" != application/jsonl ] ||
  fail ".jsonl is still application/jsonl after the purge"
for type in $types; do
  if offered "$type"; then fail "LeanRows is still offered for $type after the purge"; fi
done
echo "Debian package lifecycle passed: installed from the archive, smoke passed, nothing left after the purge."
