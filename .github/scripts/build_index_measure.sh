#!/usr/bin/env bash
# Builds examples/index_measure in two checkouts, so both are timed by the
# same code. A base without remembered places gets an `open` without them.
#
# Usage: build_index_measure.sh BASE_CHECKOUT HEAD_CHECKOUT
set -euo pipefail
base=$1
head=$2
example=crates/leanrows-shell/examples/index_measure
rm -rf "$base/$example"
mkdir -p "$base/$example"
cp "$head/$example/"*.rs "$base/$example/"
if ! grep -q 'fn submit_path_resuming' "$base/crates/leanrows-shell/src/worker.rs"; then
  cat > "$base/$example/open.rs" <<'RUST'
pub fn open(worker: &leanrows_shell::worker::Worker, path: std::path::PathBuf) {
    worker.submit_path(path);
}
RUST
fi
for checkout in "$base" "$head"; do
  (cd "$checkout" && cargo +1.97.1 build --release --locked -p leanrows-shell --example index_measure)
done
