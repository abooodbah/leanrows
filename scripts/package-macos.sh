#!/usr/bin/env bash
# Builds the macOS preview package from a universal binary:
#
#   LeanRows-v<version>-macos-universal-preview.zip
#       LeanRows.app, signed ad hoc
#   LeanRows-v<version>-macos-universal-preview.sha256
#       "<sha256>  <zip name>"
#   LeanRows-v<version>-macos-universal-preview.metadata.json
#       what the ZIP holds
#
# The app is signed ad hoc, not with a Developer ID, and is not notarized,
# so Gatekeeper asks before the first launch (docs: "Open Anyway").
#
# Usage: scripts/package-macos.sh UNIVERSAL_BINARY VERSION OUTPUT_DIRECTORY
set -euo pipefail

if [ "$#" -ne 3 ]; then
  echo "usage: $0 UNIVERSAL_BINARY VERSION OUTPUT_DIRECTORY" >&2
  exit 2
fi
binary=$1
version=$2
output=$3
root=$(cd "$(dirname "$0")/.." && pwd)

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

archs=$(lipo -archs "$binary")
for arch in arm64 x86_64; do
  case " $archs " in
    *" $arch "*) ;;
    *) echo "$binary has no $arch slice (it has: $archs)" >&2; exit 1 ;;
  esac
done

base="LeanRows-v$version-macos-universal-preview"
bundle_identifier="io.github.abooodbah.LeanRows"
minimum_macos="11.0"
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
app="$staging/LeanRows.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$output"

cp "$binary" "$app/Contents/MacOS/LeanRows"
chmod 755 "$app/Contents/MacOS/LeanRows"
cp "$root/LICENSE" "$app/Contents/Resources/LICENSE.txt"
cp "$root/THIRD_PARTY_NOTICES.md" "$app/Contents/Resources/THIRD_PARTY_NOTICES.md"

# The icon, from the 512-pixel PNG the Windows icon is made from. A
# 1024-pixel 512@2x image would only be an upscale, so it is left out.
iconset="$staging/LeanRows.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" "$root/branding/leanrows-icon.png" \
    --out "$iconset/icon_${size}x${size}.png" >/dev/null
  double=$((size * 2))
  if [ "$double" -le 512 ]; then
    sips -z "$double" "$double" "$root/branding/leanrows-icon.png" \
      --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
  fi
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/LeanRows.icns"

# The document types are the Windows package's file associations. The
# rank is Alternate: LeanRows is offered in Open With without taking
# over the files' default app.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleLocalizations</key>
  <array>
    <string>en</string>
    <string>zh-Hans</string>
    <string>ja</string>
  </array>
  <key>CFBundleDisplayName</key>
  <string>LeanRows</string>
  <key>CFBundleName</key>
  <string>LeanRows</string>
  <key>CFBundleExecutable</key>
  <string>LeanRows</string>
  <key>CFBundleIconFile</key>
  <string>LeanRows</string>
  <key>CFBundleIdentifier</key>
  <string>$bundle_identifier</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>$version</string>
  <key>CFBundleVersion</key>
  <string>$version</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key>
  <string>$minimum_macos</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSHumanReadableCopyright</key>
  <string>Copyright (c) 2026 Abdulfatah Bahbouh. MIT License.</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>Delimited or line-based text</string>
      <key>CFBundleTypeRole</key>
      <string>Viewer</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>csv</string>
        <string>tsv</string>
        <string>jsonl</string>
        <string>ndjson</string>
        <string>log</string>
      </array>
      <key>LSItemContentTypes</key>
      <array>
        <string>public.comma-separated-values-text</string>
        <string>public.tab-separated-values-text</string>
        <string>public.log</string>
      </array>
    </dict>
  </array>
</dict>
</plist>
PLIST
plutil -lint "$app/Contents/Info.plist" >/dev/null

# Ad hoc: a signature with no identity. It seals the bundle, which Apple
# silicon requires to run it, but it names no developer.
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict --verbose=2 "$app"

zip="$output/$base.zip"
rm -f "$zip"
ditto -c -k --norsrc --keepParent "$app" "$zip"

zip_sha=$(shasum -a 256 "$zip" | awk '{print $1}')
printf '%s  %s\n' "$zip_sha" "$base.zip" > "$output/$base.sha256"

executable_sha=$(shasum -a 256 "$app/Contents/MacOS/LeanRows" | awk '{print $1}')
executable_size=$(stat -f %z "$app/Contents/MacOS/LeanRows")
zip_size=$(stat -f %z "$zip")
python3 - "$output/$base.metadata.json" <<PYTHON
import json, sys
metadata = {
    "schema_version": 1,
    "product": "LeanRows",
    "version": "$version",
    "platform": "macos-universal",
    "architectures": ["arm64", "x86_64"],
    "bundle_identifier": "$bundle_identifier",
    "minimum_macos": "$minimum_macos",
    "signing_status": "ad-hoc",
    "notarized": False,
    "archive": {"name": "$base.zip", "size_bytes": $zip_size, "sha256": "$zip_sha"},
    "files": [
        {
            "name": "LeanRows.app/Contents/MacOS/LeanRows",
            "size_bytes": $executable_size,
            "sha256": "$executable_sha",
        }
    ],
    "file_associations": [".csv", ".tsv", ".jsonl", ".ndjson", ".log"],
}
with open(sys.argv[1], "w", encoding="utf-8", newline="\n") as out:
    json.dump(metadata, out, indent=2)
    out.write("\n")
PYTHON

ls -l "$output"
echo "LeanRows executable: $executable_size bytes ($archs)"
