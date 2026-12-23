#!/usr/bin/env bash
# The failing cases of scripts/test-deb-package.sh. Each case unpacks the
# good package, breaks one thing, packs it again under the same name and
# expects the check to fail with that thing's message. The good package
# must pass first.
#
# Usage: scripts/test-deb-package-cases.sh PACKAGE VERSION BINARY
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 PACKAGE VERSION BINARY" >&2
  exit 2
fi
package=$1
version=$2
binary=$3
here=$(cd "$(dirname "$0")" && pwd)
check="$here/test-deb-package.sh"
name=$(basename -- "$package")
app_id=io.github.abooodbah.leanrows

bash "$check" "$package" "$version" "$binary" >/dev/null || {
  echo "deb cases: the good package fails its check" >&2
  exit 1
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
failed=0
count=0

# case LABEL EXPECTED_MESSAGE BREAK_FUNCTION [pack-as-user]
case_() {
  local label=$1 expected=$2 break_it=$3 owner=${4:-root}
  local dir="$work/$label"
  count=$((count + 1))
  mkdir -p "$dir/out"
  dpkg-deb -R "$package" "$dir/tree"
  "$break_it" "$dir/tree"
  if [ "$owner" = root ]; then
    dpkg-deb --root-owner-group -Zxz -b "$dir/tree" "$dir/out/$name" >/dev/null
  else
    dpkg-deb -Zxz -b "$dir/tree" "$dir/out/$name" >/dev/null
  fi
  (cd "$dir/out" && sha256sum "$name" > "$name.sha256")
  if [ "$label" = checksum ]; then
    printf '%064d  %s\n' 0 "$name" > "$dir/out/$name.sha256"
  fi
  local output
  if output=$(bash "$check" "$dir/out/$name" "$version" "$binary" 2>&1); then
    echo "FAIL $label: the check passed"
    failed=$((failed + 1))
  elif printf '%s\n' "$output" | grep -Fq -- "$expected"; then
    echo "ok   $label: $expected"
  else
    echo "FAIL $label: expected '$expected', got:"
    printf '%s\n' "$output" | tail -5 | sed 's/^/       /'
    failed=$((failed + 1))
  fi
}

control() { sed -i "$2" "$1/DEBIAN/control"; }
no_networking() { control "$1" 's/, glib-networking\b//; s/glib-networking, //'; }
partial_name() { control "$1" 's/glib-networking/glib-networking-common/'; }
wrong_version() { control "$1" 's/^Version: .*/Version: 0.0.1/'; }
outside_usr() { mkdir -p "$1/opt/leanrows"; echo x > "$1/opt/leanrows/extra"; chmod 644 "$1/opt/leanrows/extra"; }
extra_file() { mkdir -p "$1/usr/share/leanrows"; echo x > "$1/usr/share/leanrows/extra"; chmod 644 "$1/usr/share/leanrows/extra"; }
group_writable() { chmod 775 "$1/usr/bin/leanrows"; }
other_binary() { printf '\0' >> "$1/usr/bin/leanrows"; }
with_symbols() { objcopy --add-symbol kept=.text:0,function,global "$1/usr/bin/leanrows"; }
oversize() { head -c 1000000 /dev/zero >> "$1/usr/bin/leanrows"; }
same_tree() { :; }
other_notices() { echo x >> "$1/usr/share/doc/leanrows/THIRD_PARTY_NOTICES.md"; }
desktop_file() { sed -i "$2" "$1/usr/share/applications/$app_id.desktop"; }
xlsx_type() { desktop_file "$1" 's#^MimeType=.*#&application/vnd.openxmlformats-officedocument.spreadsheetml.sheet;#'; }
other_exec() { desktop_file "$1" 's#^Exec=.*#Exec=leanrows-gtk %F#'; }
bad_key() { desktop_file "$1" 's#^Terminal=false#Terminal=maybe#'; }
metainfo() { sed -i "$2" "$1/usr/share/metainfo/$app_id.metainfo.xml"; }
no_jsonl_media() { metainfo "$1" '\#<mediatype>application/jsonl</mediatype>#d'; }
xlsx_media() { metainfo "$1" 's#<mediatype>application/jsonl</mediatype>#&<mediatype>application/vnd.openxmlformats-officedocument.spreadsheetml.sheet</mediatype>#'; }
old_release() { metainfo "$1" "s#<release version=\"$version\"#<release version=\"0.0.1\"#"; }
other_date() { metainfo "$1" "s#\(<release version=\"$version\" date=\"\)[0-9-]*#\11999-01-01#"; }
no_ndjson() { sed -i '\#<glob pattern="\*\.ndjson"/>#d' "$1/usr/share/mime/packages/$app_id.xml"; }

case_ no-glib-networking "Depends lacks glib-networking" no_networking
case_ partial-name "Depends lacks glib-networking" partial_name
case_ version-field "Version is '0.0.1'" wrong_version
case_ outside-usr "the package installs outside /usr" outside_usr
case_ extra-file "unexpected files" extra_file
case_ not-root "entries not owned by root" same_tree user
case_ group-writable "unexpected modes" group_writable
case_ other-binary "the packaged binary is not" other_binary
case_ symbols "the packaged binary keeps its symbol table" with_symbols
case_ oversize "the packaged binary is over" oversize
case_ other-notices "the notices file is not THIRD_PARTY_NOTICES.md" other_notices
case_ checksum "the checksum does not match" same_tree
case_ xlsx-type "desktop MimeType is" xlsx_type
case_ other-exec "desktop Exec is 'leanrows-gtk %F'" other_exec
case_ invalid-desktop "desktop-file-validate rejects the desktop entry" bad_key
case_ no-jsonl-media "metainfo media types are" no_jsonl_media
case_ xlsx-media "metainfo media types are" xlsx_media
case_ old-release "the newest metainfo release is not $version" old_release
case_ other-date "is dated 1999-01-01" other_date
case_ no-ndjson "application/jsonl globs are" no_ndjson

if [ "$failed" -ne 0 ]; then
  echo "deb cases: $failed of $count cases did not fail as expected" >&2
  exit 1
fi
echo "deb cases: all $count failing cases fail with their message"
