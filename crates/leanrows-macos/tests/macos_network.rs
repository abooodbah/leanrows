//! The macOS app makes no network connection.
//!
//! Two checks:
//!
//! 1. While the app opens a file and draws it, `lsof -i` is read again and
//!    again over its process, and must never list an internet socket. The
//!    largest gap between two reads is printed: a socket opened and closed
//!    inside one gap would not be seen, which is why the second check exists.
//! 2. The built binary links only the system libraries and frameworks it
//!    draws with, and references none of the calls that open a connection:
//!    no URL loading classes, no `CFNetwork`, no `socket`, `connect` or name
//!    lookup.
//!
//! The first check needs a macOS session, so it is ignored by default; the
//! macOS CI job runs it. The committed fixture is always opened; the large
//! fixture too when `LEANROWS_MACOS_FIXTURES` names its folder.
#![cfg(target_os = "macos")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BINARY: &str = env!("CARGO_BIN_EXE_leanrows-macos");

/// Libraries and frameworks the binary may link.
const ALLOWED_LINKS: [&str; 9] = [
    "/usr/lib/libSystem.B.dylib",
    "/usr/lib/libobjc.A.dylib",
    "/usr/lib/libiconv.2.dylib",
    "/usr/lib/libc++.1.dylib",
    "/System/Library/Frameworks/AppKit.framework/",
    "/System/Library/Frameworks/Foundation.framework/",
    "/System/Library/Frameworks/CoreFoundation.framework/",
    "/System/Library/Frameworks/CoreGraphics.framework/",
    "/System/Library/Frameworks/CoreText.framework/",
];

/// Undefined symbols that would open or prepare a connection.
const FORBIDDEN_SYMBOLS: [&str; 12] = [
    "_OBJC_CLASS_$_NSURLSession",
    "_OBJC_CLASS_$_NSURLConnection",
    "_OBJC_CLASS_$_NSURLRequest",
    "_OBJC_CLASS_$_NWConnection",
    "_CFNetwork",
    "_CFReadStreamCreateForHTTPRequest",
    "_CFSocketCreate",
    "_socket",
    "_connect",
    "_getaddrinfo",
    "_gethostbyname",
    "_nw_connection_create",
];

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

/// Runs the app on `path` with `arguments` and reads `lsof` over it until it
/// exits. Returns the sockets seen, the reads made and the largest gap.
fn watch(arguments: &[&str], path: &Path) -> Result<(Vec<String>, u32, Duration), String> {
    let mut child = Command::new(BINARY)
        .args(arguments)
        .arg(path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not start the app: {error}"))?;
    let pid = child.id().to_string();
    let mut seen = Vec::new();
    let mut reads = 0_u32;
    let mut largest_gap = Duration::ZERO;
    let mut last = Instant::now();
    let deadline = Instant::now() + Duration::from_mins(5);
    loop {
        if child
            .try_wait()
            .map_err(|error| error.to_string())?
            .is_some()
        {
            break;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            return Err("the app did not quit in time".to_owned());
        }
        let output = Command::new("lsof")
            .args(["-nP", "-a", "-i", "-p", &pid])
            .output()
            .map_err(|error| format!("could not run lsof: {error}"))?;
        for line in String::from_utf8_lossy(&output.stdout).lines().skip(1) {
            if !seen.iter().any(|known| known == line) {
                seen.push(line.to_owned());
            }
        }
        reads += 1;
        let now = Instant::now();
        largest_gap = largest_gap.max(now - last);
        last = now;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "the app failed: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok((seen, reads, largest_gap))
}

#[test]
#[ignore = "needs a macOS session; the macOS CI job runs it"]
fn opening_and_drawing_a_file_opens_no_socket() -> Result<(), String> {
    let mut cases = vec![(
        vec!["--hold-test", "5"],
        repository()
            .join("tests")
            .join("fixtures")
            .join("document-smoke.csv"),
    )];
    if let Some(directory) = std::env::var_os("LEANROWS_MACOS_FIXTURES") {
        // The measure run scans the whole file, jumps to the end and back.
        cases.push((
            vec!["--measure-test"],
            PathBuf::from(directory).join("shuffled-10000000.csv"),
        ));
    }
    for (arguments, path) in cases {
        let (sockets, reads, gap) = watch(&arguments, &path)?;
        println!(
            "{}: {} socket(s), {reads} lsof reads, largest gap {} ms",
            path.display(),
            sockets.len(),
            gap.as_millis()
        );
        for line in &sockets {
            println!("  {line}");
        }
        if reads == 0 {
            return Err(format!(
                "{}: lsof never ran while the app was open",
                path.display()
            ));
        }
        if !sockets.is_empty() {
            return Err(format!(
                "{}: the app held an internet socket",
                path.display()
            ));
        }
    }
    Ok(())
}

#[test]
fn the_binary_links_no_network_framework() -> Result<(), String> {
    let output = Command::new("otool")
        .args(["-L", BINARY])
        .output()
        .map_err(|error| format!("could not run otool: {error}"))?;
    let listing = String::from_utf8_lossy(&output.stdout);
    let mut unexpected = Vec::new();
    for line in listing.lines().skip(1) {
        let library = line.trim().split(" (").next().unwrap_or_default();
        if !ALLOWED_LINKS
            .iter()
            .any(|allowed| library.starts_with(allowed))
        {
            unexpected.push(library.to_owned());
        }
    }
    println!("{listing}");
    if unexpected.is_empty() {
        Ok(())
    } else {
        Err(format!("unexpected libraries: {}", unexpected.join(", ")))
    }
}

#[test]
fn the_binary_references_no_connection_call() -> Result<(), String> {
    let output = Command::new("nm")
        .args(["-u", BINARY])
        .output()
        .map_err(|error| format!("could not run nm: {error}"))?;
    let symbols = String::from_utf8_lossy(&output.stdout);
    let found: Vec<&str> = symbols
        .lines()
        .map(str::trim)
        .filter(|symbol| FORBIDDEN_SYMBOLS.contains(symbol) || symbol.starts_with("_CFNetwork"))
        .collect();
    if found.is_empty() {
        Ok(())
    } else {
        Err(format!("the binary references: {}", found.join(", ")))
    }
}
