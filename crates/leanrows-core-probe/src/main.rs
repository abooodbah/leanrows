//! Core-only baseline binary (`(a)`) linking only `leanrows-core` with no GUI toolkit.

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("probe-core memory measurement runs only on Linux");
    std::process::ExitCode::from(1)
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::run()
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::OsString;
    use std::io::Write as _;
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::time::Instant;

    use leanrows_core_probe::CoreCsvDocument;
    use leanrows_core_probe::smaps::{
        breakdown_to_json, json_escape, read_smaps_breakdown, read_smaps_rollup,
    };

    struct Args {
        path: PathBuf,
        dump_smaps: Option<PathBuf>,
        sample_rows: u64,
    }

    fn parse_args(args: impl IntoIterator<Item = OsString>) -> Result<Args, String> {
        let mut iter = args.into_iter();
        let mut path: Option<PathBuf> = None;
        let mut dump_smaps: Option<PathBuf> = None;
        let mut sample_rows: u64 = 35;

        while let Some(arg) = iter.next() {
            if arg == "--dump-smaps" {
                let next = iter
                    .next()
                    .ok_or_else(|| String::from("--dump-smaps requires a path"))?;
                dump_smaps = Some(PathBuf::from(next));
            } else if arg == "--sample-rows" {
                let next = iter
                    .next()
                    .ok_or_else(|| String::from("--sample-rows requires a number"))?;
                sample_rows = next
                    .to_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or_else(|| String::from("invalid --sample-rows integer"))?;
            } else if arg.to_str().is_some_and(|s| s.starts_with("--")) {
                return Err(format!("unknown option: {}", arg.to_string_lossy()));
            } else if path.is_some() {
                return Err(String::from("expected at most one input CSV path"));
            } else {
                path = Some(PathBuf::from(arg));
            }
        }

        let path = path.ok_or_else(|| {
            String::from("usage: probe-core <FILE> [--dump-smaps <PATH>] [--sample-rows <N>]")
        })?;
        Ok(Args {
            path,
            dump_smaps,
            sample_rows,
        })
    }

    pub fn run() -> ExitCode {
        let started = Instant::now();
        let args = match parse_args(std::env::args_os().skip(1)) {
            Ok(args) => args,
            Err(message) => {
                eprintln!("{message}");
                return ExitCode::from(2);
            }
        };

        let doc = match CoreCsvDocument::open(&args.path) {
            Ok(doc) => doc,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        };

        let rows_to_read = args.sample_rows.min(doc.row_count());
        let mut sample_bytes: usize = 0;
        let mut last_sample = String::new();
        for row in 0..rows_to_read {
            for col in 0..doc.total_columns() {
                let text = doc.cell_text(row, col);
                sample_bytes = sample_bytes.saturating_add(text.len());
                last_sample = text;
            }
        }
        std::hint::black_box(&last_sample);

        let first_rows_ms = started.elapsed().as_secs_f64() * 1_000.0;
        let mem = match read_smaps_rollup() {
            Ok(mem) => mem,
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::from(1);
            }
        };

        if let Some(dump_path) = &args.dump_smaps {
            let breakdown = match read_smaps_breakdown("probe-core") {
                Ok(b) => b,
                Err(error) => {
                    eprintln!("{error}");
                    return ExitCode::from(1);
                }
            };
            let json = breakdown_to_json(mem, &breakdown);
            if let Err(error) = std::fs::write(dump_path, json) {
                eprintln!("failed to write smaps json: {error}");
                return ExitCode::from(1);
            }
        }

        println!(
            "{{\"baseline\":\"core-only\",\"renderer_env\":\"none\",\"renderer_actual\":\"none\",\"row_count\":{},\"columns\":{},\"checkpoints\":{},\"sample_bytes\":{},\"scan_ms\":{:.3},\"first_rows_ms\":{:.3},\"pss_bytes\":{},\"rss_bytes\":{},\"private_clean_bytes\":{},\"private_dirty_bytes\":{},\"shared_bytes\":{},\"uss_bytes\":{},\"path\":\"{}\"}}",
            doc.row_count(),
            doc.total_columns(),
            doc.checkpoint_count(),
            sample_bytes,
            doc.scan_ms(),
            first_rows_ms,
            mem.pss_bytes,
            mem.rss_bytes,
            mem.private_clean_bytes,
            mem.private_dirty_bytes,
            mem.shared_bytes(),
            mem.uss_bytes(),
            json_escape(&args.path.to_string_lossy()),
        );
        let _ = std::io::stdout().flush();
        ExitCode::SUCCESS
    }
}
