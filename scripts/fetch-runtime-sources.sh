#!/usr/bin/env bash
# Writes the AppImage runtime's corresponding source, the release assets
# packaging/appimage/runtime-sources.txt lists, into OUTPUT_DIRECTORY:
#
#   runtime-source-*.tar.gz, .tar.xz
#       the upstream archives, byte for byte, each checked against its
#       pinned SHA-256
#   runtime-source-alpine-3.21-packaging.tar
#       the Alpine packaging files (APKBUILDs and patches), each checked
#       against its pinned SHA-256, in one tar with fixed names, order, owners,
#       modes and times, checked against its own pinned SHA-256
#
# When an archive's own server cannot be reached, or answers with a file that
# does not match, the copy an earlier LeanRows release carries is used instead
# (the mirror line of the list). It has to match the same SHA-256.
#
# It refuses to write anything when the list is not for the runtime
# scripts/package-appimage.sh pins.
#
# Usage: scripts/fetch-runtime-sources.sh OUTPUT_DIRECTORY [CACHE_DIRECTORY]
# Needs curl, sha256sum and GNU tar.
set -euo pipefail

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  echo "usage: $0 OUTPUT_DIRECTORY [CACHE_DIRECTORY]" >&2
  exit 2
fi
output=$1
root=$(cd "$(dirname "$0")/.." && pwd)
list="$root/packaging/appimage/runtime-sources.txt"
fail() { echo "runtime sources: $*" >&2; exit 1; }

for command in curl sha256sum tar; do
  command -v "$command" >/dev/null || fail "$command is not installed"
done
[ -f "$list" ] || fail "no packaging/appimage/runtime-sources.txt"

pin() { sed -n "s/^$1=\"\(.*\)\"\$/\1/p" "$root/scripts/package-appimage.sh"; }
pinned="$(pin runtime_url) $(pin runtime_sha256)"
listed=$(sed -n 's/^runtime \([^ ]*\) \([0-9a-f]\{64\}\)$/\1 \2/p' "$list")
[ "$listed" = "$pinned" ] ||
  fail "runtime-sources.txt is for '$listed', not the pinned runtime '$pinned'"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cache=${2:-"$work/cache"}
mkdir -p "$cache" "$output"

mirror=$(sed -n 's/^mirror \([^ ]*\)$/\1/p' "$list")

matches() { [ -f "$1" ] && [ "$(sha256sum < "$1" | cut -d' ' -f1)" = "$2" ]; }

# Downloads the file with digest $3 into the cache under $2, unless it is there
# already, from the first of the URLs $1 and $4 (which may be missing) that has
# it. Prints the cached path.
fetch() {
  local name=$2 digest=$3 target="$cache/$2" url
  if ! matches "$target" "$digest"; then
    rm -f "$target"
    for url in "$1" ${4:+"$4"}; do
      rm -f "$target.part"
      if ! curl --fail --silent --show-error --location --connect-timeout 20 --retry 3 \
        --output "$target.part" "$url"; then
        echo "runtime sources: could not download $url" >&2
      elif ! matches "$target.part" "$digest"; then
        echo "runtime sources: SHA-256 of $url does not match the pinned digest" >&2
      else
        mv "$target.part" "$target"
        break
      fi
    done
    [ -f "$target" ] || fail "no source had $name with the pinned digest"
  fi
  printf '%s\n' "$target"
}

tree="$work/tree"
bundle=""
count=0
while read -r kind first digest url; do
  case $kind in
    archive)
      path=$(fetch "$url" "$first" "$digest" "${mirror:+$mirror/$first}")
      cp "$path" "$output/$first"
      count=$((count + 1))
      ;;
    alpine)
      path=$(fetch "$url" "$(printf '%s' "$first" | tr '/' '_')" "$digest")
      mkdir -p "$tree/$(dirname "$first")"
      cp "$path" "$tree/$first"
      ;;
    bundle)
      bundle=$first
      bundle_digest=$digest
      ;;
  esac
done < <(grep -E '^(archive|alpine|bundle) ' "$list")

[ -n "$bundle" ] || fail "runtime-sources.txt names no bundle"
[ -d "$tree/alpine-3.21" ] || fail "runtime-sources.txt names no Alpine packaging file"
(cd "$tree" && tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
  --mode='a+rX,u+w,go-w' --format=ustar -cf "$work/$bundle" alpine-3.21)
[ "$(sha256sum < "$work/$bundle" | cut -d' ' -f1)" = "$bundle_digest" ] ||
  fail "$bundle is not the pinned bundle; its files or the way tar packs them changed"
cp "$work/$bundle" "$output/$bundle"

echo "runtime sources: $count archives and $bundle in $output, for $(pin runtime_url)"
