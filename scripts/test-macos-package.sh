#!/usr/bin/env bash
# Checks the macOS package that scripts/package-macos.sh wrote, the way a
# download would be used: the checksum, the metadata, the bundle and its
# notices, both architectures, the ad-hoc signature, and a launch of each
# slice.
#
# Usage: scripts/test-macos-package.sh ARTIFACT_DIRECTORY VERSION FIXTURE
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 ARTIFACT_DIRECTORY VERSION FIXTURE" >&2
  exit 2
fi
artifacts=$1
version=$2
fixture=$3
base="LeanRows-v$version-macos-universal-preview"
root=$(cd "$(dirname "$0")/.." && pwd)
fail() { echo "package test: $*" >&2; exit 1; }

# Exactly the three files, named for this version.
count=$(find "$artifacts" -maxdepth 1 -type f | wc -l | tr -d ' ')
[ "$count" = 3 ] || fail "expected 3 files in $artifacts, found $count"
for suffix in zip sha256 metadata.json; do
  [ -f "$artifacts/$base.$suffix" ] || fail "missing $base.$suffix"
done

# The checksum file is one line, "<sha256>  <zip name>", and matches.
(cd "$artifacts" && shasum -a 256 -c "$base.sha256") || fail "the checksum does not match"
[ "$(wc -l < "$artifacts/$base.sha256" | tr -d ' ')" = 1 ] || fail "the checksum file is not one line"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
ditto -x -k "$artifacts/$base.zip" "$work"
app="$work/LeanRows.app"
[ -d "$app" ] || fail "the ZIP does not hold LeanRows.app at its root"
top=$(cd "$work" && ls -A)
[ "$top" = "LeanRows.app" ] || fail "the ZIP holds more than LeanRows.app: $top"

# The bundle's files, and nothing else.
expected=$(printf '%s\n' \
  Contents/Info.plist \
  Contents/MacOS/LeanRows \
  Contents/Resources/LICENSE.txt \
  Contents/Resources/LeanRows.icns \
  Contents/Resources/THIRD_PARTY_NOTICES.md \
  Contents/_CodeSignature/CodeResources | sort)
found=$(cd "$app" && find . -type f | sed 's|^\./||' | sort)
[ "$found" = "$expected" ] || fail "unexpected bundle files:
$found"

# The third-party notices are the repository's, byte for byte.
cmp -s "$app/Contents/Resources/THIRD_PARTY_NOTICES.md" "$root/THIRD_PARTY_NOTICES.md" ||
  fail "the notices file is not THIRD_PARTY_NOTICES.md"

plist="$app/Contents/Info.plist"
read_plist() { plutil -extract "$1" raw -o - "$plist"; }
[ "$(read_plist CFBundleIdentifier)" = io.github.abooodbah.LeanRows ] || fail "wrong bundle identifier"
[ "$(read_plist CFBundleExecutable)" = LeanRows ] || fail "wrong executable name"
[ "$(read_plist CFBundleShortVersionString)" = "$version" ] || fail "wrong short version"
[ "$(read_plist CFBundleVersion)" = "$version" ] || fail "wrong bundle version"
[ "$(read_plist LSMinimumSystemVersion)" = 11.0 ] || fail "wrong minimum macOS"

executable="$app/Contents/MacOS/LeanRows"
archs=$(lipo -archs "$executable")
[ "$archs" = "x86_64 arm64" ] || fail "the executable's architectures are '$archs'"
for arch in arm64 x86_64; do
  minos=$(vtool -arch "$arch" -show-build "$executable" | awk '/minos/ {print $2; exit}')
  [ "$minos" = 11.0 ] || fail "the $arch slice needs macOS $minos, not 11.0"
done

# Signed ad hoc, sealed, and the seal holds.
codesign --verify --strict --deep --verbose=2 "$app" || fail "the signature does not verify"
details=$(codesign --display --verbose=2 "$app" 2>&1)
echo "$details" | grep -q '^Signature=adhoc$' || fail "the signature is not ad hoc:
$details"
echo "$details" | grep -q '^Identifier=io.github.abooodbah.LeanRows$' || fail "the signature names another identifier"

# The metadata describes this ZIP and this executable.
python3 - "$artifacts/$base.metadata.json" "$artifacts/$base.zip" "$executable" "$version" <<'PYTHON' || fail "the metadata does not match"
import hashlib, json, os, sys
path, archive, executable, version = sys.argv[1:]
data = json.load(open(path, encoding="utf-8"))
def sha(file):
    return hashlib.sha256(open(file, "rb").read()).hexdigest()
checks = {
    "schema_version": data["schema_version"] == 1,
    "product": data["product"] == "LeanRows",
    "version": data["version"] == version,
    "platform": data["platform"] == "macos-universal",
    "architectures": data["architectures"] == ["arm64", "x86_64"],
    "bundle_identifier": data["bundle_identifier"] == "io.github.abooodbah.LeanRows",
    "signing_status": data["signing_status"] == "ad-hoc",
    "notarized": data["notarized"] is False,
    "archive name": data["archive"]["name"] == os.path.basename(archive),
    "archive size": data["archive"]["size_bytes"] == os.path.getsize(archive),
    "archive sha256": data["archive"]["sha256"] == sha(archive),
    "executable sha256": data["files"][0]["sha256"] == sha(executable),
    "executable size": data["files"][0]["size_bytes"] == os.path.getsize(executable),
}
bad = [name for name, ok in checks.items() if not ok]
if bad:
    sys.exit("metadata fields that do not match: " + ", ".join(bad))
PYTHON

# Each slice starts, opens a file and draws its rows. The test modes save
# no settings. The x86_64 slice runs under Rosetta on Apple silicon.
for arch in arm64 x86_64; do
  if [ "$arch" = x86_64 ] && [ "$(uname -m)" = arm64 ] && ! arch -x86_64 /usr/bin/true 2>/dev/null; then
    fail "Rosetta is not installed, so the x86_64 slice cannot be run here"
  fi
  output=$(arch "-$arch" "$executable" --hold-test 1 "$fixture")
  echo "$arch: $output"
  echo "$output" | grep -q '^leanrows.macos-hold first_rows_us=' || fail "the $arch slice drew no rows"
done

echo "package test: $base passed"
