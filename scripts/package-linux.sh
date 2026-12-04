#!/usr/bin/env bash
# Builds the Linux preview's Debian package from a release build of
# leanrows-gtk:
#
#   LeanRows-v<version>-linux-x86_64-preview.deb
#       /usr/bin/leanrows, the desktop entry, the AppStream metadata, the
#       JSON Lines file type, the icons and the licence
#   LeanRows-v<version>-linux-x86_64-preview.deb.sha256
#       "<sha256>  <deb name>"
#
# Depends is what dpkg-shlibdeps finds for the binary, plus glib-networking:
# GIO loads its TLS module at run time, so no linker can find it, and the
# update check needs it for HTTPS.
#
# Usage: scripts/package-linux.sh BINARY VERSION OUTPUT_DIRECTORY
# Needs dpkg-deb and dpkg-shlibdeps (dpkg-dev), on the Ubuntu or Debian
# release the package is for.
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 BINARY VERSION OUTPUT_DIRECTORY" >&2
  exit 2
fi
binary=$1
version=$2
output=$3
root=$(cd "$(dirname "$0")/.." && pwd)
app_id=io.github.abooodbah.leanrows
umask 022

# The workspace version, as scripts/Get-WorkspaceVersion.ps1 reads it.
workspace_version=$(awk '
  /^\[workspace\.package\]/ { inside = 1; next }
  /^\[/ { inside = 0 }
  inside && /^version *= *"/ { gsub(/^version *= *"|".*$/, ""); print; exit }
' "$root/Cargo.toml")
if [ "$version" != "$workspace_version" ]; then
  echo "package version '$version' does not match workspace version '$workspace_version'" >&2
  exit 1
fi

# The release date AppStream shows is the one CHANGELOG.md gives the version.
escaped=$(printf '%s' "$version" | sed 's/\./\\./g')
date=$(sed -n "s/^## \[$escaped\] - \([0-9]\{4\}-[0-9]\{2\}-[0-9]\{2\}\)\$/\1/p" "$root/CHANGELOG.md")
if [ -z "$date" ]; then
  echo "CHANGELOG.md has no '## [$version] - YYYY-MM-DD' heading" >&2
  exit 1
fi

[ "$(uname -m)" = x86_64 ] || { echo "the package is for x86_64, not $(uname -m)" >&2; exit 1; }
[ -f "$binary" ] || { echo "no binary at $binary" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tree="$work/tree"
share="$tree/usr/share"
mkdir -p "$tree/DEBIAN" "$tree/usr/bin" "$share/applications" "$share/metainfo" \
  "$share/mime/packages" "$share/icons/hicolor/scalable/apps" \
  "$share/icons/hicolor/512x512/apps" "$share/doc/leanrows" "$output"

install -m 755 "$binary" "$tree/usr/bin/leanrows"
install -m 644 "$root/packaging/linux/$app_id.desktop" "$share/applications/$app_id.desktop"
sed -e "s/@VERSION@/$version/g" -e "s/@DATE@/$date/g" \
  "$root/packaging/linux/$app_id.metainfo.xml.in" > "$share/metainfo/$app_id.metainfo.xml"
install -m 644 "$root/packaging/linux/$app_id.mime.xml" "$share/mime/packages/$app_id.xml"
install -m 644 "$root/branding/leanrows-icon.svg" "$share/icons/hicolor/scalable/apps/$app_id.svg"
install -m 644 "$root/branding/leanrows-icon.png" "$share/icons/hicolor/512x512/apps/$app_id.png"
install -m 644 "$root/LICENSE" "$share/doc/leanrows/copyright"
install -m 644 "$root/THIRD_PARTY_NOTICES.md" "$share/doc/leanrows/THIRD_PARTY_NOTICES.md"

# dpkg-shlibdeps reads the package's name from a debian/control; it gets a
# minimal one in the scratch directory.
mkdir -p "$work/debian"
printf 'Source: leanrows\n\nPackage: leanrows\nArchitecture: amd64\n' > "$work/debian/control"
shlibs=$(cd "$work" && dpkg-shlibdeps -O -e tree/usr/bin/leanrows | sed -n 's/^shlibs:Depends=//p')
[ -n "$shlibs" ] || { echo "dpkg-shlibdeps found no libraries" >&2; exit 1; }
depends="$shlibs, glib-networking"

installed_size=$(du -sk --exclude=DEBIAN "$tree" | cut -f1)
cat > "$tree/DEBIAN/control" <<CONTROL
Package: leanrows
Version: $version
Architecture: amd64
Maintainer: Abdulfatah Bahbouh <60443686+abooodbah@users.noreply.github.com>
Installed-Size: $installed_size
Depends: $depends
Section: utils
Priority: optional
Homepage: https://abooodbah.github.io/leanrows/
Description: viewer for CSV files too big for Excel
 LeanRows is a read-only viewer for large tables. It opens CSV, TSV and
 JSON Lines files and Excel .xlsx workbooks, shows the first rows while it
 reads the rest, and scrolls, finds and sorts without loading the whole
 file into memory.
CONTROL

# The same input gives the same package: dpkg-deb dates the archive and
# caps every file's time at SOURCE_DATE_EPOCH, here the commit's time.
if [ -z "${SOURCE_DATE_EPOCH:-}" ]; then
  SOURCE_DATE_EPOCH=$(git -C "$root" log -1 --format=%ct)
fi
export SOURCE_DATE_EPOCH

name="LeanRows-v$version-linux-x86_64-preview.deb"
dpkg-deb --root-owner-group -Zxz --build "$tree" "$output/$name" >/dev/null
(cd "$output" && sha256sum "$name" > "$name.sha256")

ls -l "$output"
echo "Depends: $depends"
echo "LeanRows executable: $(stat -c %s "$tree/usr/bin/leanrows") bytes"
