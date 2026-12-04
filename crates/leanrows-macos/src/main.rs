use std::process::ExitCode;

#[cfg(target_os = "macos")]
fn main() -> ExitCode {
    let started = std::time::Instant::now();
    let arguments = match leanrows_macos::args::parse(std::env::args_os().skip(1)) {
        Ok(arguments) => arguments,
        Err(usage) => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    };
    match leanrows_macos::run(&arguments, started) {
        0 => ExitCode::SUCCESS,
        _ => ExitCode::FAILURE,
    }
}

#[cfg(not(target_os = "macos"))]
fn main() -> ExitCode {
    eprintln!("leanrows-macos runs only on macOS");
    ExitCode::FAILURE
}
