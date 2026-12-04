#!/usr/bin/env bash
# The failing cases of scripts/test-appimage.sh. Each case extracts the good
# AppImage, breaks one thing, packs it again under the same name with the
# pinned appimagetool and runtime, and expects the check to fail with that
# thing's message. The good AppImage must pass first.
#
# Usage: scripts/test-appimage-cases.sh APPIMAGE VERSION PACKAGE TOOLS_DIRECTORY
#   TOOLS_DIRECTORY  where scripts/package-appimage.sh put appimagetool and
#                    the runtime
set -euo pipefail

if [ "$#" -ne 4 ]; then
  echo "usage: $0 APPIMAGE VERSION PACKAGE TOOLS_DIRECTORY" >&2
  exit 2
fi
appimage=$(realpath -- "$1")
version=$2
package=$(realpath -- "$3")
tools=$(realpath -- "$4")
here=$(cd "$(dirname "$0")" && pwd)
check="$here/test-appimage.sh"
name=$(basename -- "$appimage")
app_id=io.github.abooodbah.leanrows

bash "$check" "$appimage" "$version" "$package" >/dev/null || {
  echo "AppImage cases: the good AppImage fails its check" >&2
  exit 1
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -- "$appimage" "$work/good.AppImage"
chmod 755 "$work/good.AppImage"
failed=0
count=0

# case LABEL EXPECTED_MESSAGE BREAK_FUNCTION [BREAK_THE_PACKED_FILE]
case_() {
  local label=$1 expected=$2 break_it=$3 break_packed=${4:-}
  local dir="$work/$label"
  count=$((count + 1))
  mkdir -p "$dir/out"
  (cd "$dir" && "$work/good.AppImage" --appimage-extract > /dev/null)
  "$break_it" "$dir/squashfs-root"
  ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "$tools/appimagetool-x86_64.AppImage" \
    --runtime-file "$tools/runtime-x86_64" --no-appstream "$dir/squashfs-root" "$dir/out/$name" > "$dir/tool.log" 2>&1 || {
    tail -5 "$dir/tool.log"
    echo "FAIL $label: appimagetool could not pack the broken tree"
    failed=$((failed + 1))
    return
  }
  [ -z "$break_packed" ] || "$break_packed" "$dir/out/$name"
  (cd "$dir/out" && sha256sum "$name" > "$name.sha256")
  # The cases that break the name or the checksum file, not the tree.
  local checked="$dir/out/$name" line
  case $label in
    checksum) printf '%064d  %s\n' 0 "$name" > "$dir/out/$name.sha256" ;;
    no-checksum-file) rm "$dir/out/$name.sha256" ;;
    two-line-checksum) line=$(cat "$dir/out/$name.sha256"); printf '%s\n%s\n' "$line" "$line" > "$dir/out/$name.sha256" ;;
    checksum-names-another) sed -i "s/  $name\$/  leanrows.AppImage/" "$dir/out/$name.sha256" ;;
    other-name)
      checked="$dir/out/LeanRows-v0.0.1-linux-x86_64-preview.AppImage"
      mv "$dir/out/$name" "$checked"
      ;;
  esac
  local output
  if output=$(bash "$check" "$checked" "$version" "$package" 2>&1); then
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

same_tree() { :; }
bundled_library() { mkdir -p "$1/usr/lib"; echo x > "$1/usr/lib/libgtk-4.so.1"; }
second_elf() { cp "$1/usr/bin/leanrows" "$1/usr/bin/leanrows-helper"; }
other_binary() { printf '\0' >> "$1/usr/bin/leanrows"; }
unfilled_floor() { sed -i 's/^gtk_floor=.*/gtk_floor=@GTK_FLOOR@/' "$1/AppRun"; }
lower_gtk_floor() { sed -i 's/^gtk_floor=.*/gtk_floor=4.10/' "$1/AppRun"; }
lower_glibc_floor() { sed -i 's/^glibc_floor=.*/glibc_floor=2.17/' "$1/AppRun"; }
other_exec() { sed -i 's#usr/bin/leanrows" "\$@"#usr/bin/leanrows"#' "$1/AppRun"; }
group_writable_apprun() { chmod 775 "$1/AppRun"; }
no_appdata() { rm "$1/usr/share/metainfo/$app_id.appdata.xml"; }
other_desktop() { sed -i 's#^Exec=leanrows %F#Exec=leanrows-gtk %F#' "$1/$app_id.desktop"; }
other_icon() { cp "$1/usr/share/icons/hicolor/scalable/apps/$app_id.svg" "$1/$app_id.png"; }
not_executable() { chmod 644 "$1/usr/bin/leanrows"; }
other_notices() { echo x >> "$1/usr/share/doc/leanrows/THIRD_PARTY_NOTICES.md"; }
no_runtime_notices() { rm "$1/usr/share/doc/leanrows/RUNTIME_NOTICES.md"; }
other_runtime_notices() { echo x >> "$1/usr/share/doc/leanrows/RUNTIME_NOTICES.md"; }
other_dir_icon() { ln -sf "usr/share/icons/hicolor/scalable/apps/$app_id.svg" "$1/.DirIcon"; }
# One byte of the runtime's update-information section, which is zeros
# when no update information is given, so the runtime still starts.
other_runtime() {
  local offset
  offset=$(readelf -S -W "$1" | sed -n 's/^ *\[ *[0-9]*\] \.upd_info *[A-Z]* *[0-9a-f]* \([0-9a-f]*\) .*/\1/p')
  [ -n "$offset" ] || { echo "the runtime has no .upd_info section" >&2; return 1; }
  printf 'X' | dd of="$1" bs=1 seek=$((16#$offset)) conv=notrunc status=none
}
old_release() { sed -i "s#<release version=\"$version\"#<release version=\"0.0.1\"#" "$1/usr/share/metainfo/$app_id.appdata.xml"; }

case_ checksum "the checksum does not match" same_tree
case_ no-checksum-file "missing $name.sha256" same_tree
case_ two-line-checksum "the checksum file is not one line" same_tree
case_ checksum-names-another "the checksum file does not name $name" same_tree
case_ other-name "the AppImage is named LeanRows-v0.0.1-linux-x86_64-preview.AppImage, not $name" same_tree
case_ other-runtime "the runtime is not the pinned type2-runtime" same_tree other_runtime
case_ bundled-library "the AppImage bundles a library" bundled_library
case_ second-elf "the ELF files are not just usr/bin/leanrows" second_elf
case_ other-binary "the binary is not the package's" other_binary
case_ other-notices "the notices file is not THIRD_PARTY_NOTICES.md" other_notices
case_ no-runtime-notices "unexpected files" no_runtime_notices
case_ other-runtime-notices "the runtime notices are not packaging/appimage/RUNTIME_NOTICES.md" other_runtime_notices
case_ not-executable "usr/bin/leanrows is not executable" not_executable
case_ unfilled-floor "AppRun is not packaging/appimage/AppRun" unfilled_floor
case_ lower-gtk-floor "AppRun is not packaging/appimage/AppRun" lower_gtk_floor
case_ lower-glibc-floor "AppRun is not packaging/appimage/AppRun" lower_glibc_floor
case_ other-exec "AppRun is not packaging/appimage/AppRun" other_exec
case_ group-writable-apprun "AppRun's mode is 775" group_writable_apprun
case_ no-appdata "unexpected files" no_appdata
case_ other-desktop "the top-level desktop entry is not the package's" other_desktop
case_ other-icon "the top-level icon is not branding/leanrows-icon.png" other_icon
case_ other-dir-icon ".DirIcon does not point at $app_id.png" other_dir_icon
case_ old-release "the metadata is not the package's" old_release

if [ "$failed" -ne 0 ]; then
  echo "AppImage cases: $failed of $count cases did not fail as expected" >&2
  exit 1
fi
echo "AppImage cases: all $count failing cases fail with their message"
