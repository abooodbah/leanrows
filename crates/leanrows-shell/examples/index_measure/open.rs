//! How a window of this build opens a file: where the reader stopped, from
//! the store a test names. For a base from before remembered places the
//! benchmark workflows write a version of this file that only opens.

use std::path::PathBuf;

use leanrows_shell::places;
use leanrows_shell::worker::Worker;

pub fn open(worker: &Worker, path: PathBuf) {
    if let Some(store) = places::test_file() {
        worker.keep_places_in(store);
    }
    worker.submit_path_resuming(path);
}
