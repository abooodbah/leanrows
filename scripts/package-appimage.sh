#!/usr/bin/env bash
# Builds the Linux preview's AppImage from the Debian package that
# scripts/package-linux.sh wrote and scripts/test-deb-package.sh checked:
#
#   LeanRows-v<version>-linux-x86_64-preview.AppImage
#       the package's /usr tree, packaging/appimage/AppRun, the runtime's
#       notices in usr/share/doc/leanrows/RUNTIME_NOTICES.md, and the desktop
#       entry and icon at the top, where AppImage tools look for them
#   LeanRows-v<version>-linux-x86_64-preview.AppImage.sha256
#       "<sha256>  <AppImage name>"
#
# The AppImage's file system holds LeanRows only, no libraries. GTK 4 comes
# from the system, as it does for the .deb; AppRun checks for it and for the C
# library first, and names the packages to install when one is missing or
# too old. Building from the .deb keeps one list of the files a package
# installs.
#
# appimagetool and the AppImage runtime are downloaded from pinned release
# URLs and checked against pinned SHA-256 digests before they are used. The
# runtime's licences are in packaging/appimage/RUNTIME_NOTICES.md, which
# names this pin; scripts/check-notices.sh fails when the two differ.
#
# Usage: scripts/package-appimage.sh PACKAGE VERSION OUTPUT_DIRECTORY [TOOLS_DIRECTORY]
#   PACKAGE  LeanRows-v<VERSION>-linux-x86_64-preview.deb
# Needs dpkg-deb, curl, sha256sum and objdump, on x86-64 Linux.
set -euo pipefail

appimagetool_url="https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage"
appimagetool_sha256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
runtime_url="https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64"
runtime_sha256="2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d"

if [ "$#" -lt 3 ] || [ "$#" -gt 4 ]; then
  echo "usage: $0 PACKAGE VERSION OUTPUT_DIRECTORY [TOOLS_DIRECTORY]" >&2
  exit 2
fi
package=$1
version=$2
output=$3
root=$(cd "$(dirname "$0")/.." && pwd)
app_id=io.github.abooodbah.leanrows
umask 022

[ "$(uname -s)/$(uname -m)" = Linux/x86_64 ] || { echo "the AppImage is built on x86-64 Linux" >&2; exit 1; }
for command in dpkg-deb curl sha256sum objdump; do
  command -v "$command" >/dev/null || { echo "$command is not installed" >&2; exit 1; }
done
[ "$(basename -- "$package")" = "LeanRows-v$version-linux-x86_64-preview.deb" ] ||
  { echo "$package is not the version $version package" >&2; exit 1; }
[ -f "$package" ] || { echo "no package at $package" >&2; exit 1; }

# The oldest GTK the code may call is the gtk4 crate's feature: v4_12 is 4.12.
gtk_floor=$(sed -n 's/^gtk4 = .*features = \[.*"v4_\([0-9]*\)".*$/4.\1/p' "$root/crates/leanrows-gtk/Cargo.toml")
[[ "$gtk_floor" =~ ^4\.[0-9]+$ ]] || { echo "could not read the GTK floor from crates/leanrows-gtk/Cargo.toml" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tools=${4:-"$work/tools"}
mkdir -p "$tools" "$output"

# Downloads $1 to $3 unless a file with digest $2 is already there, and
# refuses a file whose digest differs.
fetch_pinned() {
  local url=$1 digest=$2 target=$3
  if [ ! -f "$target" ] || ! echo "$digest  $target" | sha256sum -c --quiet - >/dev/null 2>&1; then
    rm -f "$target"
    curl --fail --silent --show-error --location --retry 3 --output "$target.part" "$url"
    mv "$target.part" "$target"
  fi
  echo "$digest  $target" | sha256sum -c --quiet - || {
    echo "SHA-256 of $url does not match the pinned digest; refusing to use it." >&2
    rm -f "$target"
    exit 1
  }
}
fetch_pinned "$appimagetool_url" "$appimagetool_sha256" "$tools/appimagetool-x86_64.AppImage"
fetch_pinned "$runtime_url" "$runtime_sha256" "$tools/runtime-x86_64"
chmod 755 "$tools/appimagetool-x86_64.AppImage"

appdir="$work/LeanRows.AppDir"
dpkg-deb -x "$package" "$appdir"
binary="$appdir/usr/bin/leanrows"
[ -x "$binary" ] || { echo "the package has no usr/bin/leanrows" >&2; exit 1; }
# The runtime in front of the file system links libfuse and other libraries
# statically; their licences go next to the package's own notices.
install -m 644 "$root/packaging/appimage/RUNTIME_NOTICES.md" "$appdir/usr/share/doc/leanrows/RUNTIME_NOTICES.md"

# The newest C library version any symbol of the binary asks for.
glibc_floor=$(objdump -T "$binary" | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sed 's/^GLIBC_//' | sort -uV | tail -n 1)
[[ "$glibc_floor" =~ ^[0-9]+\.[0-9]+$ ]] || { echo "could not read the C library floor of the binary" >&2; exit 1; }

sed -e "s/@GLIBC_FLOOR@/$glibc_floor/" -e "s/@GTK_FLOOR@/$gtk_floor/" \
  "$root/packaging/appimage/AppRun" > "$appdir/AppRun"
chmod 755 "$appdir/AppRun"
cp "$appdir/usr/share/applications/$app_id.desktop" "$appdir/$app_id.desktop"
# appimagetool links .DirIcon to this icon.
cp "$appdir/usr/share/icons/hicolor/512x512/apps/$app_id.png" "$appdir/$app_id.png"
# AppImage tools and catalogues look for the AppStream metadata under this
# name. scripts/test-deb-package.sh validated it in the .deb, so
# appimagetool runs with --no-appstream.
mv "$appdir/usr/share/metainfo/$app_id.metainfo.xml" "$appdir/usr/share/metainfo/$app_id.appdata.xml"

# The same input gives the same AppImage when appimagetool sees
# SOURCE_DATE_EPOCH, here the commit's time; linux.yml builds it twice and
# compares the bytes.
if [ -z "${SOURCE_DATE_EPOCH:-}" ]; then
  SOURCE_DATE_EPOCH=$(git -C "$root" log -1 --format=%ct)
fi
export SOURCE_DATE_EPOCH

name="LeanRows-v$version-linux-x86_64-preview.AppImage"
rm -f "$output/$name" "$output/$name.sha256"
# appimagetool is itself an AppImage; extracting it to run needs no FUSE.
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tools/appimagetool-x86_64.AppImage" \
  --runtime-file "$tools/runtime-x86_64" --no-appstream "$appdir" "$output/$name" > "$work/appimagetool.log" 2>&1 || {
  cat "$work/appimagetool.log" >&2
  echo "appimagetool failed" >&2
  exit 1
}
[ -f "$output/$name" ] || { echo "appimagetool wrote no $name" >&2; exit 1; }
(cd "$output" && sha256sum "$name" > "$name.sha256")

ls -l "$output"
echo "LeanRows $version AppImage: $(stat -c %s "$output/$name") bytes; needs the C library $glibc_floor and GTK $gtk_floor or newer"
