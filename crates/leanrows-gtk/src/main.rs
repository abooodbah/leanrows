use std::process::ExitCode;

#[cfg(target_os = "linux")]
fn main() -> ExitCode {
    leanrows_gtk::run()
}

#[cfg(not(target_os = "linux"))]
fn main() -> ExitCode {
    eprintln!("leanrows-gtk runs only on Linux");
    ExitCode::FAILURE
}
