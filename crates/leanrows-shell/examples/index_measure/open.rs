//! How a window of this build opens a file.

use std::path::PathBuf;

use leanrows_shell::worker::Worker;

pub fn open(worker: &Worker, path: PathBuf) {
    worker.submit_path(path);
}
