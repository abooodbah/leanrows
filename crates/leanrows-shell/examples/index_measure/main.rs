//! Times one open of a file through the document worker, as a window opens
//! it: until the first rows are ready, and until the whole file is indexed.
//!
//! The benchmark workflows build this file in the base checkout too, so it
//! may only use what the base's `leanrows-shell` has. What differs is in
//! `open.rs` (`.github/scripts/build_index_measure.sh`).

mod open;

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use leanrows_shell::document_engine::CellEncoding;
use leanrows_shell::platform::portable_platform;
use leanrows_shell::worker::{Worker, WorkerResult};

const LIMIT: Duration = Duration::from_mins(5);

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("usage: index_measure FILE");
        return ExitCode::from(2);
    };
    match measure(path) {
        Ok(line) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn measure(path: PathBuf) -> Result<String, String> {
    let (wake, woken) = mpsc::channel();
    let worker = Worker::start_with_platform(
        Arc::new(move || {
            let _ = wake.send(());
        }),
        CellEncoding::Utf8,
        portable_platform(),
    )
    .map_err(|error| error.to_string())?;
    let started = Instant::now();
    open::open(&worker, path);
    let mut first_rows = None;
    loop {
        woken
            .recv_timeout(LIMIT)
            .map_err(|_| "the file was not indexed in time")?;
        while let Some(event) = worker.poll() {
            if let WorkerResult::Failed { message } = event.result {
                return Err(message);
            }
            let first = *first_rows.get_or_insert_with(|| started.elapsed());
            if event.progress.complete {
                return Ok(format!(
                    "{{\"schema\":\"leanrows.index-measure\",\"first_rows_us\":{},\"indexed_us\":{},\"rows\":{},\"bytes\":{}}}",
                    first.as_micros(),
                    started.elapsed().as_micros(),
                    event.progress.indexed_rows,
                    event.progress.source_bytes,
                ));
            }
        }
    }
}
