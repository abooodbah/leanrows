#!/usr/bin/env bash
# Checks the AppImage that scripts/package-appimage.sh wrote, before it runs
# anywhere: the file name and its checksum, the runtime, and the files
# inside. The files must be the Debian package's, the binary byte for byte,
# plus AppRun with this build's floors and the top-level desktop entry and
# icon. Exactly one ELF file and no shared library: GTK 4 and the libraries
# under it come from the system.
#
# Usage: scripts/test-appimage.sh APPIMAGE VERSION PACKAGE
#   APPIMAGE  LeanRows-v<VERSION>-linux-x86_64-preview.AppImage
#   PACKAGE   the .deb it was built from
#
# Needs dpkg-deb, objdump and readelf (binutils).
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 APPIMAGE VERSION PACKAGE" >&2
  exit 2
fi
appimage=$(realpath -- "$1")
version=$2
package=$(realpath -- "$3")
root=$(cd "$(dirname "$0")/.." && pwd)
app_id=io.github.abooodbah.leanrows
fail() { echo "AppImage test: $*" >&2; exit 1; }

for command in dpkg-deb objdump readelf sha256sum; do
  command -v "$command" >/dev/null || fail "$command is not installed"
done
[ -f "$appimage" ] || fail "no AppImage at $1"

# The name, and the checksum file next to it: one line, "<sha256>  <name>".
name="LeanRows-v$version-linux-x86_64-preview.AppImage"
[ "$(basename -- "$appimage")" = "$name" ] || fail "the AppImage is named $(basename -- "$appimage"), not $name"
sidecar="$appimage.sha256"
[ -f "$sidecar" ] || fail "missing $name.sha256"
[ "$(wc -l < "$sidecar" | tr -d ' ')" = 1 ] || fail "the checksum file is not one line"
grep -Eq "^[0-9a-f]{64}  $name\$" "$sidecar" || fail "the checksum file does not name $name"
(cd "$(dirname -- "$appimage")" && sha256sum --quiet -c "$name.sha256") || fail "the checksum does not match"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -- "$appimage" "$work/LeanRows.AppImage"
chmod 755 "$work/LeanRows.AppImage"

# The runtime in front of the file system is the pinned one. appimagetool
# writes the AppImage's MD5 digest into the runtime's .digest_md5 section,
# which is 16 zero bytes in the download, so those are zeroed again first.
runtime_sha256=$(sed -n 's/^runtime_sha256="\([0-9a-f]*\)"$/\1/p' "$root/scripts/package-appimage.sh")
offset=$("$work/LeanRows.AppImage" --appimage-offset) || fail "the runtime does not answer --appimage-offset"
head -c "$offset" "$work/LeanRows.AppImage" > "$work/runtime"
digest=$(readelf -S -W "$work/runtime" | sed -n 's/^ *\[ *[0-9]*\] \.digest_md5 *[A-Z]* *[0-9a-f]* \([0-9a-f]*\) .*/\1/p')
[ -n "$digest" ] || fail "the runtime has no .digest_md5 section"
dd if=/dev/zero of="$work/runtime" bs=1 seek=$((16#$digest)) count=16 conv=notrunc status=none
[ "$(sha256sum < "$work/runtime" | cut -d' ' -f1)" = "$runtime_sha256" ] ||
  fail "the runtime is not the pinned type2-runtime"

(cd "$work" && ./LeanRows.AppImage --appimage-extract > /dev/null) || fail "the AppImage does not extract"
appdir="$work/squashfs-root"
dpkg-deb -x "$package" "$work/deb"

# One ELF file, the binary, and no shared library.
libraries=$(cd "$appdir" && find . -name '*.so' -o -name '*.so.*')
[ -z "$libraries" ] || fail "the AppImage bundles a library: $libraries"
elves=$(cd "$appdir" && find . -type f -exec sh -c 'head -c 4 "$1" | grep -q "^.ELF" && echo "$1"' _ {} \; | sort)
[ "$elves" = ./usr/bin/leanrows ] || fail "the ELF files are not just usr/bin/leanrows:
$elves"

# Then exactly the package's files, the metadata under its AppImage name,
# the runtime's notices, and the four files an AppImage has at the top.
expected=$( (cd "$work/deb" && find . ! -type d) |
  sed "s#^\./usr/share/metainfo/$app_id\.metainfo\.xml\$#./usr/share/metainfo/$app_id.appdata.xml#"
  printf '%s\n' ./usr/share/doc/leanrows/RUNTIME_NOTICES.md \
    ./AppRun "./$app_id.desktop" "./$app_id.png" ./.DirIcon)
expected=$(printf '%s\n' "$expected" | sort)
found=$(cd "$appdir" && find . ! -type d | sort)
[ "$found" = "$expected" ] || fail "unexpected files:
$(diff <(printf '%s\n' "$expected") <(printf '%s\n' "$found") || true)"

cmp -s "$work/deb/usr/bin/leanrows" "$appdir/usr/bin/leanrows" || fail "the binary is not the package's"
cmp -s "$root/THIRD_PARTY_NOTICES.md" "$appdir/usr/share/doc/leanrows/THIRD_PARTY_NOTICES.md" ||
  fail "the notices file is not THIRD_PARTY_NOTICES.md"
cmp -s "$root/packaging/appimage/RUNTIME_NOTICES.md" "$appdir/usr/share/doc/leanrows/RUNTIME_NOTICES.md" ||
  fail "the runtime notices are not packaging/appimage/RUNTIME_NOTICES.md"
[ -x "$appdir/usr/bin/leanrows" ] || fail "usr/bin/leanrows is not executable"

# AppRun is packaging/appimage/AppRun with the C library floor the binary
# asks for and the GTK floor the gtk4 crate's feature names.
glibc_floor=$(objdump -T "$appdir/usr/bin/leanrows" | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sed 's/^GLIBC_//' | sort -uV | tail -n 1)
gtk_floor=$(sed -n 's/^gtk4 = .*features = \[.*"v4_\([0-9]*\)".*$/4.\1/p' "$root/crates/leanrows-gtk/Cargo.toml")
sed -e "s/@GLIBC_FLOOR@/$glibc_floor/" -e "s/@GTK_FLOOR@/$gtk_floor/" "$root/packaging/appimage/AppRun" > "$work/AppRun"
cmp -s "$work/AppRun" "$appdir/AppRun" || fail "AppRun is not packaging/appimage/AppRun with glibc $glibc_floor and GTK $gtk_floor:
$(diff "$work/AppRun" "$appdir/AppRun" || true)"
[ "$(stat -c %a "$appdir/AppRun")" = 755 ] || fail "AppRun's mode is $(stat -c %a "$appdir/AppRun"), not 755"

# The top-level entry and icon are the package's, .DirIcon points at the
# icon, and the metadata under its AppImage name is the package's: the
# Debian package check validated all three.
cmp -s "$appdir/usr/share/applications/$app_id.desktop" "$appdir/$app_id.desktop" ||
  fail "the top-level desktop entry is not the package's"
cmp -s "$root/branding/leanrows-icon.png" "$appdir/$app_id.png" || fail "the top-level icon is not branding/leanrows-icon.png"
[ "$(readlink "$appdir/.DirIcon")" = "$app_id.png" ] || fail ".DirIcon does not point at $app_id.png"
cmp -s "$work/deb/usr/share/metainfo/$app_id.metainfo.xml" "$appdir/usr/share/metainfo/$app_id.appdata.xml" ||
  fail "the metadata is not the package's"

echo "AppImage checks passed: $name ($(stat -c %s "$appimage") bytes, glibc $glibc_floor, GTK $gtk_floor, no bundled library)"
