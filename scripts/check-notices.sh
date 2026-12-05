#!/usr/bin/env bash
# Checks the two notices files the packages carry against what they cover.
#
#   THIRD_PARTY_NOTICES.md
#       must be exactly what the pinned cargo-about writes from Cargo.lock,
#       about.toml and about.hbs. cargo-about itself refuses a crate whose
#       licence is not in about.toml's accepted list.
#   packaging/appimage/RUNTIME_NOTICES.md
#       must name the AppImage runtime URL and SHA-256 that
#       scripts/package-appimage.sh pins, so a new runtime is not pinned
#       without its notices being redone, and every source asset
#       packaging/appimage/runtime-sources.txt lists.
#   packaging/appimage/runtime-sources.txt
#       must be for that same runtime, so a new runtime is not pinned without
#       its source being redone.
#
# cargo-about is downloaded from its pinned release URL and checked against
# the pinned SHA-256 before it runs. After a dependency change, regenerate
# the file with the same version from the repository root:
#
#   cargo about generate --workspace --frozen --fail -o THIRD_PARTY_NOTICES.md about.hbs
#
# Usage: scripts/check-notices.sh [TOOLS_DIRECTORY]
# Needs curl, sha256sum and tar on x86-64 Linux, and the crates of
# Cargo.lock already fetched (cargo fetch --locked).
set -euo pipefail

cargo_about_version=0.9.3
cargo_about_url="https://github.com/EmbarkStudios/cargo-about/releases/download/$cargo_about_version/cargo-about-$cargo_about_version-x86_64-unknown-linux-musl.tar.gz"
cargo_about_sha256="3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4"

if [ "$#" -gt 1 ]; then
  echo "usage: $0 [TOOLS_DIRECTORY]" >&2
  exit 2
fi
root=$(cd "$(dirname "$0")/.." && pwd)
fail() { echo "notices check: $*" >&2; exit 1; }

# The runtime's notices name the pinned runtime.
pin() { sed -n "s/^$1=\"\(.*\)\"\$/\1/p" "$root/scripts/package-appimage.sh"; }
runtime_url=$(pin runtime_url)
runtime_sha256=$(pin runtime_sha256)
[ -n "$runtime_url" ] && [ -n "$runtime_sha256" ] ||
  fail "could not read the runtime pin from scripts/package-appimage.sh"
runtime_notices="$root/packaging/appimage/RUNTIME_NOTICES.md"
[ -f "$runtime_notices" ] || fail "no packaging/appimage/RUNTIME_NOTICES.md"
grep -Fxq -- "- runtime: $runtime_url" "$runtime_notices" ||
  fail "packaging/appimage/RUNTIME_NOTICES.md does not name the pinned runtime $runtime_url"
grep -Fxq -- "- SHA-256: $runtime_sha256" "$runtime_notices" ||
  fail "packaging/appimage/RUNTIME_NOTICES.md does not name the pinned runtime's SHA-256 $runtime_sha256"

# The runtime's source list is for the pinned runtime, and the notices name
# every source asset the release attaches.
runtime_sources="$root/packaging/appimage/runtime-sources.txt"
[ -f "$runtime_sources" ] || fail "no packaging/appimage/runtime-sources.txt"
[ "$(sed -n 's/^runtime \([^ ]*\) \([0-9a-f]\{64\}\)$/\1 \2/p' "$runtime_sources")" = "$runtime_url $runtime_sha256" ] ||
  fail "packaging/appimage/runtime-sources.txt is not for the pinned runtime $runtime_url $runtime_sha256"
assets=$(sed -n 's/^\(archive\|bundle\) \([^ ]*\) .*$/\2/p' "$runtime_sources")
[ -n "$assets" ] || fail "packaging/appimage/runtime-sources.txt names no source asset"
for asset in $assets; do
  grep -Fq -- "\`$asset\`" "$runtime_notices" ||
    fail "packaging/appimage/RUNTIME_NOTICES.md does not name the source asset $asset"
done

for command in curl sha256sum tar; do
  command -v "$command" >/dev/null || fail "$command is not installed"
done
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tools=${1:-"$work/tools"}
mkdir -p "$tools"

archive="$tools/cargo-about-$cargo_about_version.tar.gz"
if [ ! -f "$archive" ] || ! echo "$cargo_about_sha256  $archive" | sha256sum -c --quiet - >/dev/null 2>&1; then
  rm -f "$archive"
  curl --fail --silent --show-error --location --retry 3 --output "$archive.part" "$cargo_about_url"
  mv "$archive.part" "$archive"
fi
echo "$cargo_about_sha256  $archive" | sha256sum -c --quiet - || {
  rm -f "$archive"
  fail "SHA-256 of $cargo_about_url does not match the pinned digest; refusing to use it"
}
mkdir "$work/cargo-about"
tar -xzf "$archive" -C "$work/cargo-about"
about=$(find "$work/cargo-about" -type f -name cargo-about | head -n 1)
[ -n "$about" ] || fail "the cargo-about archive holds no cargo-about"
[ "$("$about" --version)" = "cargo-about $cargo_about_version" ] ||
  fail "the archive's cargo-about is not version $cargo_about_version"

# cargo-about reads the dependency graph through cargo; the pinned
# toolchain's cargo reads it here, as in the other workflows.
(cd "$root" && RUSTUP_TOOLCHAIN=${RUSTUP_TOOLCHAIN:-1.97.1} "$about" generate --workspace --frozen --fail \
  -o "$work/THIRD_PARTY_NOTICES.md" about.hbs) ||
  fail "cargo-about could not write the notices; a crate's licence may be outside about.toml's accepted list"
diff -u "$root/THIRD_PARTY_NOTICES.md" "$work/THIRD_PARTY_NOTICES.md" ||
  fail "THIRD_PARTY_NOTICES.md is not what cargo-about $cargo_about_version writes; regenerate it (see the top of scripts/check-notices.sh)"

echo "notices check passed: THIRD_PARTY_NOTICES.md is current, and the runtime notices name $runtime_url"
