#!/usr/bin/env bash
# The AppImage in a clean Ubuntu, Fedora or Arch Linux container that never
# had LeanRows, as root:
#   1. before GTK 4 is installed, AppRun exits 127 with a message that names
#      libgtk-4.so.1 and this distribution's packages, on standard error and
#      through a desktop dialog tool;
#   2. with a stand-in getconf, a C library one minor version below the
#      floor gets the C library message, and one at the floor gets past it;
#   3. the distribution's GTK 4 and glib-networking install; the test prints
#      the GTK library's file name and fails if AppRun could not read the
#      version from it, and prints GIO's TLS module;
#   4. a GTK named one minor version below the floor gets the GTK message;
#      one at the floor, and one whose name AppRun cannot read, start; the
#      same two versions again where only the loader cache knows the GTK;
#   5. the document smoke passes on a CSV and an Excel fixture given by
#      relative paths, through a FUSE mount and with
#      APPIMAGE_EXTRACT_AND_RUN=1, and leaves no mount or process behind;
#   6. with a failing /usr/bin/leanrows, a different /usr/share/leanrows and
#      another icon under the package's name, the smoke still passes: the
#      AppImage runs its own binary.
#
# CI runs it in a fresh container started with --privileged, for /dev/fuse:
#   docker run --rm --privileged -v "$PWD:/w" -w /w fedora:45 \
#     bash scripts/test-appimage-lifecycle.sh APPIMAGE
set -euo pipefail

if [ "$#" -ne 1 ]; then
  echo "usage: $0 APPIMAGE" >&2
  exit 2
fi
source_appimage=$(realpath -- "$1")
root=$(cd "$(dirname "$0")/.." && pwd)
app_id=io.github.abooodbah.leanrows
fail() { echo "AppImage lifecycle: $*" >&2; exit 1; }

[ "$(id -u)" = 0 ] || fail "run it as root in a clean container"
# shellcheck disable=SC1091
. /etc/os-release
case "$ID" in
  ubuntu)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    install() { apt-get install -y --no-install-recommends "$@"; }
    tools=(xvfb xauth dbus-x11 fuse3 procps)
    libraries=(libgtk-4-1 glib-networking)
    install_hint="sudo apt install libgtk-4-1 glib-networking"
    ;;
  fedora)
    install() { dnf -y install --setopt=install_weak_deps=False "$@"; }
    tools=(xorg-x11-server-Xvfb xorg-x11-xauth dbus-daemon dbus-tools fuse3 procps-ng which)
    libraries=(gtk4 glib-networking)
    install_hint="sudo dnf install gtk4 glib-networking"
    ;;
  arch)
    # A full upgrade, so the packages installed below match the synced
    # repositories even after they move past the pinned image.
    pacman -Syu --noconfirm > /dev/null
    install() { pacman -S --noconfirm --needed "$@"; }
    tools=(xorg-server-xvfb xorg-xauth dbus fuse3 procps-ng which)
    libraries=(gtk4 glib-networking)
    install_hint="sudo pacman -S gtk4 glib-networking"
    ;;
  *)
    fail "no package names for $ID"
    ;;
esac

echo "== $PRETTY_NAME, $(ldd --version | head -n 1)"
if command -v leanrows > /dev/null 2>&1 || [ -e /usr/share/leanrows ]; then
  fail "this container already has LeanRows"
fi
install "${tools[@]}" > /tmp/tools.log 2>&1 || { tail -20 /tmp/tools.log; fail "the test tools did not install"; }

# A copy outside the bind mount, executable, as a download would be.
appimage=/opt/LeanRows.AppImage
cp -- "$source_appimage" "$appimage"
chmod 755 "$appimage"
echo "$(stat -c %s "$appimage") bytes: $(basename -- "$source_appimage")"
floors=$(mktemp -d)
(cd "$floors" && "$appimage" --appimage-extract AppRun > /dev/null)
glibc_floor=$(sed -n 's/^glibc_floor=//p' "$floors/squashfs-root/AppRun")
gtk_floor=$(sed -n 's/^gtk_floor=//p' "$floors/squashfs-root/AppRun")
rm -rf "$floors"
echo "AppRun floors: glibc $glibc_floor, GTK $gtk_floor"
# One minor version below a MAJOR.MINOR floor.
below() { printf '%s.%s\n' "${1%%.*}" $((${1#*.} - 1)); }

documents=$(mktemp -d)
cp -- "$root/tests/fixtures/document-smoke.csv" "$root/tests/fixtures/xlsx/libreoffice-document-smoke.xlsx" "$documents/"
cd "$documents"

# run LABEL EXPECTED_STATUS [ENVIRONMENT...]: runs the AppImage with no
# display and checks its exit status; standard error is in /tmp/run.err.
run() {
  local label=$1 expected=$2 status=0
  shift 2
  env "$@" "$appimage" --document-smoke-test document-smoke.csv > /dev/null 2> /tmp/run.err || status=$?
  [ "$status" -eq "$expected" ] || { cat /tmp/run.err >&2; fail "$label: exit $status, not $expected"; }
}
# A directory with a stand-in getconf that reports glibc $1.
fake_getconf() {
  local dir
  dir=$(mktemp -d)
  printf '#!/bin/sh\necho "glibc %s"\n' "$1" > "$dir/getconf"
  chmod 755 "$dir/getconf"
  printf '%s\n' "$dir"
}

echo "== 1. without GTK 4"
if ls /usr/lib*/libgtk-4.so.1 /usr/lib/*/libgtk-4.so.1 > /dev/null 2>&1; then
  fail "GTK 4 is already installed, so the missing-library case cannot run"
fi
# A stand-in zenity records what a launch from a desktop would have shown.
dialog=$(mktemp -d)
printf '#!/bin/sh\nprintf "%%s\\n" "$@" > %s/zenity.args\n' "$dialog" > "$dialog/zenity"
chmod 755 "$dialog/zenity"
run "missing GTK" 127 DISPLAY=:404 PATH="$dialog:$PATH"
cat /tmp/run.err
grep -Fq 'LeanRows uses GTK 4 from your system, and libgtk-4.so.1 was not found.' /tmp/run.err ||
  fail "the message does not name libgtk-4.so.1"
grep -Fq "$install_hint" /tmp/run.err || fail "the message does not give: $install_hint"
[ -f "$dialog/zenity.args" ] || fail "no dialog was shown for a launch with a display"
grep -Fq 'libgtk-4.so.1 was not found' "$dialog/zenity.args" || fail "the dialog does not name the missing library"
rm -rf "$dialog"

echo "== 2. the C library floor"
fake=$(fake_getconf "$(below "$glibc_floor")")
run "glibc $(below "$glibc_floor")" 127 PATH="$fake:$PATH"
cat /tmp/run.err
grep -Fxq "LeanRows needs the GNU C library $glibc_floor or newer; this system has $(below "$glibc_floor")." /tmp/run.err ||
  fail "the message does not name the C library floor and this system's version"
fake=$(fake_getconf "$glibc_floor")
# At the floor the check passes, and the GTK check, still without GTK, stops it.
run "glibc $glibc_floor" 127 PATH="$fake:$PATH"
grep -q 'needs the GNU C library' /tmp/run.err && fail "glibc $glibc_floor, the floor, was refused"
grep -Fq 'libgtk-4.so.1 was not found' /tmp/run.err || fail "glibc $glibc_floor did not reach the GTK check"
echo "glibc $glibc_floor passes the C library check"

echo "== 3. install the distribution's GTK 4 and glib-networking"
install "${libraries[@]}" > /tmp/libraries.log 2>&1 || { tail -20 /tmp/libraries.log; fail "the libraries did not install"; }
gtk_link=""
for candidate in /usr/lib/x86_64-linux-gnu/libgtk-4.so.1 /usr/lib64/libgtk-4.so.1 /usr/lib/libgtk-4.so.1; do
  if [ -e "$candidate" ]; then gtk_link=$candidate; break; fi
done
[ -n "$gtk_link" ] || fail "libgtk-4.so.1 is not in a standard directory after the install"
gtk_file=$(readlink -f -- "$gtk_link")
echo "GTK library: $gtk_link -> ${gtk_file##*/}"
[[ ${gtk_file##*/} =~ ^libgtk-4\.so\.1\.[0-9]+\.[0-9]+$ ]] ||
  fail "AppRun cannot read the GTK version from ${gtk_file##*/}"
tls=$(find /usr/lib* -path '*/gio/modules/libgiognutls.so' 2> /dev/null | head -n 1)
[ -n "$tls" ] || fail "GIO's TLS module is not installed"
echo "TLS module: $tls"

echo "== 4. the GTK floor"
# A directory on LD_LIBRARY_PATH whose libgtk-4.so.1 links to a file named
# $1; $2 copies the real library there, so the app can start.
fake_gtk() {
  local dir
  dir=$(mktemp -d)
  if [ "$2" = real ]; then cp -- "$gtk_file" "$dir/$1"; else : > "$dir/$1"; fi
  ln -s "$1" "$dir/libgtk-4.so.1"
  printf '%s\n' "$dir"
}
encode() { printf 'libgtk-4.so.1.%d.0\n' $((${1#*.} * 100)); }
fake=$(fake_gtk "$(encode "$(below "$gtk_floor")")" empty)
run "GTK $(below "$gtk_floor")" 127 LD_LIBRARY_PATH="$fake"
cat /tmp/run.err
grep -Fxq "LeanRows needs GTK $gtk_floor or newer; this system has GTK $(below "$gtk_floor")." /tmp/run.err ||
  fail "the message does not name the GTK floor and this system's version"
grep -Fq "$install_hint" /tmp/run.err || fail "the GTK message does not give: $install_hint"

smoke() { # LABEL [ENVIRONMENT...]
  local label=$1 output line fixture status wait
  shift
  for fixture in document-smoke.csv libreoffice-document-smoke.xlsx; do
    status=0
    output=$(env "$@" timeout 90 dbus-run-session -- xvfb-run -a -s "-screen 0 1280x800x24" \
      "$appimage" --document-smoke-test "$fixture" 2>&1) || status=$?
    line=$(printf '%s\n' "$output" | grep -m1 '"schema":"leanrows.document-smoke"' || true)
    if [ "$status" -ne 0 ] || [ -z "$line" ]; then
      printf '%s\n' "$output" | tail -20
      fail "the smoke failed on $fixture ($label, exit $status)"
    fi
    for check in controls accessibility keyboard_focus system_colors; do
      printf '%s\n' "$line" | grep -q "\"$check\":true" || fail "shell check $check is not true for $fixture ($label): $line"
    done
    printf '%s\n' "$line" | grep -q "\"source_bytes\":$(stat -c %s "$fixture")[,}]" ||
      fail "source_bytes is not the size of $fixture ($label): $line"
  done
  # The runtime unmounts just after LeanRows exits: within 8 ms in each of 216
  # timed runs on these three images. One run in CI still had the mount after
  # 3 seconds, so allow 30 and print how long it took.
  start=$(date +%s%N)
  for ((wait = 0; wait < 300; wait++)); do
    grep -qs ' /tmp/.mount_' /proc/mounts || pgrep -f 'usr/bin/leanrows' > /dev/null || break
    sleep 0.1
  done
  waited=$(( ($(date +%s%N) - start) / 1000000 ))
  if grep -qs ' /tmp/.mount_' /proc/mounts; then
    grep ' /tmp/.mount_' /proc/mounts >&2
    pgrep -af 'AppImage|usr/bin/leanrows' >&2 || true
    fail "the AppImage left its mount behind after $waited ms ($label)"
  fi
  if pgrep -f 'usr/bin/leanrows' > /dev/null; then
    pgrep -af 'usr/bin/leanrows' >&2
    fail "LeanRows is still running after $waited ms ($label)"
  fi
  echo "smoke passed: $label (unmounted after $waited ms)"
}

fake=$(fake_gtk "$(encode "$gtk_floor")" real)
smoke "GTK named as $gtk_floor" LD_LIBRARY_PATH="$fake"
fake=$(fake_gtk libgtk-4.so.1.custom real)
smoke "GTK under a name AppRun cannot read" LD_LIBRARY_PATH="$fake"

# GTK known only to the loader cache, in a directory that a file under
# /etc/ld.so.conf.d lists, as a GTK built into /usr/local would be. The
# distribution's copy is set aside for these runs.
aside=$(mktemp -d)
mv -- "$gtk_link" "$gtk_file" "$aside/"
cached=/opt/leanrows-test-gtk
mkdir -p "$cached"
echo "$cached" > /etc/ld.so.conf.d/zz-leanrows-test.conf
cp -- "$aside/${gtk_file##*/}" "$cached/$(encode "$(below "$gtk_floor")")"
ldconfig
run "GTK $(below "$gtk_floor") in the loader cache" 127
grep -Fxq "LeanRows needs GTK $gtk_floor or newer; this system has GTK $(below "$gtk_floor")." /tmp/run.err ||
  { cat /tmp/run.err >&2; fail "AppRun did not read the GTK version from the loader cache"; }
rm -f "$cached"/*
cp -- "$aside/${gtk_file##*/}" "$cached/$(encode "$gtk_floor")"
ldconfig
smoke "GTK $gtk_floor in the loader cache"
rm -rf "$cached" /etc/ld.so.conf.d/zz-leanrows-test.conf
mv -- "$aside/${gtk_link##*/}" "$aside/${gtk_file##*/}" "${gtk_link%/*}/"
ldconfig
[ "$(readlink -f -- "$gtk_link")" = "$gtk_file" ] || fail "the distribution's GTK was not put back"

echo "== 5. the document smoke"
smoke "FUSE mount"
smoke "extract and run" APPIMAGE_EXTRACT_AND_RUN=1

echo "== 6. beside another LeanRows"
printf '#!/bin/sh\necho "not this one" >&2\nexit 3\n' > /usr/bin/leanrows
chmod 755 /usr/bin/leanrows
mkdir -p /usr/share/leanrows /usr/share/icons/hicolor/512x512/apps
printf 'not this one\n' > /usr/share/leanrows/README
printf 'not an icon\n' > "/usr/share/icons/hicolor/512x512/apps/$app_id.png"
smoke "beside a failing /usr/bin/leanrows"
rm -rf /usr/bin/leanrows /usr/share/leanrows "/usr/share/icons/hicolor/512x512/apps/$app_id.png"

echo "AppImage lifecycle passed on $PRETTY_NAME."
