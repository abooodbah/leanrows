#!/usr/bin/env bash
# Runs scripts/fetch-runtime-sources.sh against a small made-up source list
# with a stand-in curl, so no case needs the network:
#
#   1. the upstream servers answer: the files come from them alone
#   2. an upstream server cannot be reached: the mirror's copy is used
#   3. an upstream server answers with another file: the mirror's copy is used
#   4. the mirror's copy is wrong too: the script fails and writes no such file
#   5. neither can be reached: the script fails
#
# Usage: scripts/test-fetch-runtime-sources-cases.sh
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "fetch-runtime-sources cases: $*" >&2; exit 1; }
sha() { sha256sum < "$1" | cut -d' ' -f1; }

repo="$work/repo"
mkdir -p "$repo/scripts" "$repo/packaging/appimage" "$work/bin" "$work/good" "$work/tree/alpine-3.21/main/one"
cp "$root/scripts/fetch-runtime-sources.sh" "$repo/scripts/"
runtime_sha256=$(printf 'runtime' | sha256sum | cut -d' ' -f1)
printf 'runtime_url="https://runtime.test/runtime"\nruntime_sha256="%s"\n' "$runtime_sha256" \
  > "$repo/scripts/package-appimage.sh"

echo 'the first archive' > "$work/good/runtime-source-one-1.tar.gz"
echo 'the second archive' > "$work/good/runtime-source-two-2.tar.gz"
echo 'pkgname=one' > "$work/tree/alpine-3.21/main/one/APKBUILD"
(cd "$work/tree" && tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
  --mode='a+rX,u+w,go-w' --format=ustar -cf "$work/bundle.tar" alpine-3.21)
cat > "$repo/packaging/appimage/runtime-sources.txt" <<LIST
runtime https://runtime.test/runtime $runtime_sha256
mirror https://mirror.test/v1
archive runtime-source-one-1.tar.gz $(sha "$work/good/runtime-source-one-1.tar.gz") https://one.test/one-1.tar.gz
archive runtime-source-two-2.tar.gz $(sha "$work/good/runtime-source-two-2.tar.gz") https://two.test/two-2.tar.gz
alpine alpine-3.21/main/one/APKBUILD $(sha "$work/tree/alpine-3.21/main/one/APKBUILD") https://aports.test/one/APKBUILD
bundle runtime-source-alpine.tar $(sha "$work/bundle.tar")
LIST

# The stand-in curl. TWO and MIRROR say how those servers behave: good, down
# or other (an answer that is not the file). It logs every URL it is asked for.
cat > "$work/bin/curl" <<'CURL'
#!/usr/bin/env bash
while [ "$#" -gt 0 ]; do
  case $1 in
    --output) output=$2; shift ;;
    https://*) url=$1 ;;
  esac
  shift
done
echo "$url" >> "$WORK/asked"
answer() {
  case $1 in
    good) cp "$2" "$output" ;;
    down) echo "curl: (28) Failed to connect" >&2; exit 28 ;;
    other) echo '<html>not the file</html>' > "$output" ;;
  esac
}
case $url in
  https://one.test/*) answer good "$WORK/good/runtime-source-one-1.tar.gz" ;;
  https://two.test/*) answer "$TWO" "$WORK/good/runtime-source-two-2.tar.gz" ;;
  https://aports.test/*) answer good "$WORK/tree/alpine-3.21/main/one/APKBUILD" ;;
  https://mirror.test/v1/*) answer "$MIRROR" "$WORK/good/${url##*/}" ;;
  *) exit 6 ;;
esac
CURL
chmod +x "$work/bin/curl"

run() {
  rm -rf "$work/out" "$work/asked"
  status=0
  WORK="$work" TWO=$1 MIRROR=$2 PATH="$work/bin:$PATH" \
    bash "$repo/scripts/fetch-runtime-sources.sh" "$work/out" > "$work/log" 2>&1 || status=$?
}
expect_files() {
  [ "$status" -eq 0 ] || { cat "$work/log" >&2; fail "$1: exit $status, expected 0"; }
  for name in runtime-source-one-1.tar.gz runtime-source-two-2.tar.gz; do
    cmp -s "$work/good/$name" "$work/out/$name" || fail "$1: $name is not the pinned file"
  done
  cmp -s "$work/bundle.tar" "$work/out/runtime-source-alpine.tar" || fail "$1: the bundle is not the pinned one"
}
expect_failure() {
  [ "$status" -ne 0 ] || fail "$1: exit 0, expected a failure"
  [ ! -e "$work/out/runtime-source-two-2.tar.gz" ] || fail "$1: an unchecked file was written"
  grep -q 'https://two.test/two-2.tar.gz' "$work/log" || fail "$1: the message does not name the source"
}
mirror_copy=https://mirror.test/v1/runtime-source-two-2.tar.gz

run good good
expect_files 'upstream answers'
! grep -q mirror.test "$work/asked" || fail 'upstream answers: the mirror was asked too'

run down good
expect_files 'upstream down'
[ "$(grep -c mirror.test "$work/asked")" -eq 1 ] || fail 'upstream down: the mirror was not asked exactly once'
grep -qx "$mirror_copy" "$work/asked" || fail "upstream down: $mirror_copy was not asked"

run other good
expect_files 'upstream answers with another file'

run down other
expect_failure 'the mirror has another file'

run down down
expect_failure 'both down'

echo 'fetch-runtime-sources cases: 5 passed'
