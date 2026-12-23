#!/usr/bin/env bash
# Checks the Debian package that scripts/package-linux.sh wrote, before it
# is installed anywhere: the file name and its checksum, the control fields,
# the files and their owners and modes, the binary, the desktop entry, the
# AppStream metadata and the JSON Lines file type.
#
# Usage: scripts/test-deb-package.sh PACKAGE VERSION [BINARY]
#   PACKAGE  LeanRows-v<VERSION>-linux-x86_64-preview.deb
#   BINARY   the build the package must hold, byte for byte (optional)
#
# Needs dpkg-deb, python3, desktop-file-validate (desktop-file-utils),
# appstreamcli (appstream), update-mime-database (shared-mime-info) and
# readelf (binutils).
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
  echo "usage: $0 PACKAGE VERSION [BINARY]" >&2
  exit 2
fi
package=$1
version=$2
binary=${3:-}
root=$(cd "$(dirname "$0")/.." && pwd)
fail() { echo "deb test: $*" >&2; exit 1; }

for command in dpkg-deb python3 desktop-file-validate appstreamcli update-mime-database sha256sum readelf; do
  command -v "$command" >/dev/null || fail "$command is not installed"
done
[ -f "$package" ] || fail "no package at $package"

# The application id is the code's: the desktop entry, the metadata and the
# icons are named after the GApplication id, so a desktop can match the
# running window to its entry.
app_id=$(sed -n 's/^pub const APPLICATION_ID: &str = "\(.*\)";$/\1/p' \
  "$root/crates/leanrows-gtk/src/app.rs")
[ "$app_id" = io.github.abooodbah.leanrows ] || fail "unexpected application id '$app_id'"

# The release date is the one CHANGELOG.md gives this version.
release_date=$(sed -n "s/^## \[$(printf '%s' "$version" | sed 's/\./\\./g')\] - \([0-9-]*\)\$/\1/p" \
  "$root/CHANGELOG.md")
[ -n "$release_date" ] || fail "CHANGELOG.md has no heading for $version"

# The name, and the checksum file next to it: one line, "<sha256>  <name>".
name="LeanRows-v$version-linux-x86_64-preview.deb"
[ "$(basename -- "$package")" = "$name" ] || fail "the package is named $(basename -- "$package"), not $name"
sidecar="$package.sha256"
[ -f "$sidecar" ] || fail "missing $name.sha256"
[ "$(wc -l < "$sidecar" | tr -d ' ')" = 1 ] || fail "the checksum file is not one line"
grep -Eq "^[0-9a-f]{64}  $name\$" "$sidecar" || fail "the checksum file does not name $name"
(cd "$(dirname -- "$package")" && sha256sum --quiet -c "$name.sha256") || fail "the checksum does not match"

# Control fields.
field() { dpkg-deb -f "$package" "$1"; }
[ "$(field Package)" = leanrows ] || fail "Package is '$(field Package)'"
[ "$(field Version)" = "$version" ] || fail "Version is '$(field Version)', not $version"
[ "$(field Architecture)" = amd64 ] || fail "Architecture is '$(field Architecture)'"
depends=$(field Depends)
echo "Depends: $depends"
# Each name must be a whole dependency, not part of another name.
has_dependency() {
  printf '%s\n' "$depends" | tr ',' '\n' | sed 's/^ *//; s/ *(.*$//; s/ *$//' | grep -Fxq "$1"
}
for dependency in libc6 libglib2.0-0t64 libgtk-4-1 libpango-1.0-0 glib-networking; do
  has_dependency "$dependency" || fail "Depends lacks $dependency"
done
[ -n "$(field Maintainer)" ] || fail "no Maintainer"
[ -n "$(field Installed-Size)" ] || fail "no Installed-Size"

# Exactly these files, every entry under /usr, owned by root, with the
# modes a package installs.
contents=$(dpkg-deb -c "$package")
outside=$(printf '%s\n' "$contents" | awk '{print $6}' | grep -Ev '^\./(usr(/.*)?)?$' || true)
[ -z "$outside" ] || fail "the package installs outside /usr: $outside"
owners=$(printf '%s\n' "$contents" | awk '$2 != "root/root" {print $2, $6}')
[ -z "$owners" ] || fail "entries not owned by root: $owners"
expected=$(printf '%s\n' \
  ./usr/bin/leanrows \
  "./usr/share/applications/$app_id.desktop" \
  ./usr/share/doc/leanrows/copyright \
  ./usr/share/doc/leanrows/THIRD_PARTY_NOTICES.md \
  "./usr/share/icons/hicolor/512x512/apps/$app_id.png" \
  "./usr/share/icons/hicolor/scalable/apps/$app_id.svg" \
  "./usr/share/metainfo/$app_id.metainfo.xml" \
  "./usr/share/mime/packages/$app_id.xml" | sort)
found=$(printf '%s\n' "$contents" | awk '$1 !~ /^d/ {print $6}' | sort)
[ "$found" = "$expected" ] || fail "unexpected files:
$found"
modes=$(printf '%s\n' "$contents" | awk '
  $6 == "./usr/bin/leanrows" { if ($1 != "-rwxr-xr-x") print $1, $6; next }
  $1 ~ /^d/ { if ($1 != "drwxr-xr-x") print $1, $6; next }
  { if ($1 != "-rw-r--r--") print $1, $6 }')
[ -z "$modes" ] || fail "unexpected modes: $modes"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
dpkg-deb -x "$package" "$work/root"
files="$work/root/usr/share"

# The release profile strips the symbol table: nothing reads it at run time,
# and it was about a third of the executable.
if readelf -S --wide "$work/root/usr/bin/leanrows" | grep -Fq ' .symtab '; then
  fail "the packaged binary keeps its symbol table"
fi
# The executable is most of the download. The limit leaves about 7% over the
# size it was set at, 1,672,512 bytes; a change that needs more raises it.
max_binary_bytes=1800000
binary_bytes=$(stat -c %s "$work/root/usr/bin/leanrows")
[ "$binary_bytes" -le "$max_binary_bytes" ] ||
  fail "the packaged binary is over $max_binary_bytes bytes: $binary_bytes"
if [ -n "$binary" ]; then
  cmp -s "$binary" "$work/root/usr/bin/leanrows" || fail "the packaged binary is not $binary"
fi
cmp -s "$root/LICENSE" "$files/doc/leanrows/copyright" || fail "the copyright file is not LICENSE"
cmp -s "$root/THIRD_PARTY_NOTICES.md" "$files/doc/leanrows/THIRD_PARTY_NOTICES.md" ||
  fail "the notices file is not THIRD_PARTY_NOTICES.md"
cmp -s "$root/branding/leanrows-icon.svg" "$files/icons/hicolor/scalable/apps/$app_id.svg" ||
  fail "the scalable icon is not branding/leanrows-icon.svg"
cmp -s "$root/branding/leanrows-icon.png" "$files/icons/hicolor/512x512/apps/$app_id.png" ||
  fail "the 512 px icon is not branding/leanrows-icon.png"

desktop="$files/applications/$app_id.desktop"
metainfo="$files/metainfo/$app_id.metainfo.xml"
desktop-file-validate "$desktop" || fail "desktop-file-validate rejects the desktop entry"
appstreamcli validate --no-net --pedantic "$metainfo" || fail "appstreamcli rejects the metadata"

# The desktop entry, the metadata and the file type agree with each other
# and with this version.
python3 - "$desktop" "$metainfo" "$files/mime/packages/$app_id.xml" "$app_id" "$version" "$release_date" <<'PYTHON' || fail "the metadata does not match"
import struct, sys
import xml.etree.ElementTree as ET

desktop, metainfo, mime, app_id, version, release_date = sys.argv[1:]
# CSV, TSV and JSONL only: LeanRows opens .xlsx workbooks from its own
# Open dialog but does not claim them from the desktop's spreadsheet apps.
types = {
    "text/csv",
    "text/tab-separated-values",
    "application/jsonl",
}
problems = []

entry = {}
group = None
for line in open(desktop, encoding="utf-8"):
    line = line.rstrip("\n")
    if line.startswith("["):
        group = line
    elif group == "[Desktop Entry]" and "=" in line and not line.startswith("#"):
        key, value = line.split("=", 1)
        entry[key] = value
def want(key, value):
    if entry.get(key) != value:
        problems.append(f"desktop {key} is {entry.get(key)!r}, not {value!r}")
want("Type", "Application")
want("Name", "LeanRows")
want("Exec", "leanrows %F")
want("Icon", app_id)
want("Terminal", "false")
desktop_types = {t for t in entry.get("MimeType", "").split(";") if t}
if desktop_types != types:
    problems.append(f"desktop MimeType is {sorted(desktop_types)}")

component = ET.parse(metainfo).getroot()
def text(path):
    node = component.find(path)
    return None if node is None else (node.text or "").strip()
if text("id") != app_id:
    problems.append(f"metainfo id is {text('id')!r}")
if text("launchable[@type='desktop-id']") != f"{app_id}.desktop":
    problems.append("metainfo launchable is not the desktop entry")
if text("provides/binary") != "leanrows":
    problems.append("metainfo does not provide the leanrows binary")
media = {(node.text or "").strip() for node in component.findall("provides/mediatype")}
if media != types:
    problems.append(f"metainfo media types are {sorted(media)}")
releases = component.findall("releases/release")
if not releases or releases[0].get("version") != version:
    problems.append(f"the newest metainfo release is not {version}")
elif releases[0].get("date") != release_date:
    problems.append(f"release {version} is dated {releases[0].get('date')}, CHANGELOG.md says {release_date}")

ns = {"m": "http://www.freedesktop.org/standards/shared-mime-info"}
defined = ET.parse(mime).getroot().findall("m:mime-type", ns)
if [node.get("type") for node in defined] != ["application/jsonl"]:
    problems.append("the file type package must define application/jsonl and nothing else")
else:
    globs = {node.get("pattern") for node in defined[0].findall("m:glob", ns)}
    if globs != {"*.jsonl", "*.ndjson"}:
        problems.append(f"application/jsonl globs are {sorted(globs)}")
    parents = [node.get("type") for node in defined[0].findall("m:sub-class-of", ns)]
    if parents != ["text/plain"]:
        problems.append(f"application/jsonl is a sub-class of {parents}")

for problem in problems:
    print(problem, file=sys.stderr)
sys.exit(1 if problems else 0)
PYTHON

# The 512 px icon is 512 by 512.
size=$(python3 -c 'import struct,sys; d=open(sys.argv[1],"rb").read(24); print("%dx%d" % struct.unpack(">II", d[16:24]))' \
  "$files/icons/hicolor/512x512/apps/$app_id.png")
[ "$size" = 512x512 ] || fail "the 512 px icon is $size"

# The file type compiles the way a desktop's database would compile it.
mkdir -p "$work/mime/packages"
cp "$files/mime/packages/$app_id.xml" "$work/mime/packages/"
update-mime-database "$work/mime" || fail "update-mime-database rejects the file type"
grep -q '^50:application/jsonl:\*\.jsonl$' "$work/mime/globs2" || fail "*.jsonl does not map to application/jsonl"
grep -q '^50:application/jsonl:\*\.ndjson$' "$work/mime/globs2" || fail "*.ndjson does not map to application/jsonl"

echo "Debian package checks passed: $name"
