//! The command line of the macOS app.
//!
//! An ordinary launch takes files to open. The test modes take exactly one
//! file and are what CI runs: `--measure-test` prints one JSON line of
//! timings and memory and quits; `--hold-test` prints one line when the first
//! rows are drawn and quits after the given number of seconds, so a script
//! can capture the window.

use std::ffi::OsString;
use std::path::PathBuf;

pub const USAGE: &str = "usage: leanrows-macos [--measure-test | --hold-test SECONDS | \
     --feature-test] [--] [FILE...]";

/// The longest `--hold-test` accepted, in seconds.
pub const MAX_HOLD_SECONDS: u32 = 120;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Mode {
    /// Open each file; an empty list shows an empty window.
    Normal,
    /// Open one file, measure, print one JSON line and quit.
    Measure,
    /// Open one file, print one line when its first rows are drawn, and quit
    /// after this many seconds.
    Hold(u32),
    /// Open the first of two files, drive find, sort, go-to and tabs with
    /// real key and mouse events, open the second as a tab, print one JSON
    /// line and quit.
    Feature,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Arguments {
    pub mode: Mode,
    pub paths: Vec<PathBuf>,
}

/// Parses the arguments after the program name. `AppKit`'s own `-Key value`
/// pairs (for example `-NSDocumentRevisionsDebugMode YES`) are skipped, as
/// `NSUserDefaults` reads them itself.
///
/// # Errors
///
/// Returns the usage text for an unknown `--` flag, a test mode without
/// exactly one file, or a bad `--hold-test` value.
pub fn parse<I>(arguments: I) -> Result<Arguments, &'static str>
where
    I: IntoIterator<Item = OsString>,
{
    let mut mode = Mode::Normal;
    let mut paths = Vec::new();
    let mut only_paths = false;
    let mut iter = arguments.into_iter();
    while let Some(argument) = iter.next() {
        if only_paths {
            paths.push(PathBuf::from(argument));
            continue;
        }
        match argument.to_str() {
            Some("--") => only_paths = true,
            Some("--measure-test") if mode == Mode::Normal => mode = Mode::Measure,
            Some("--feature-test") if mode == Mode::Normal => mode = Mode::Feature,
            Some("--hold-test") if mode == Mode::Normal => {
                let seconds = iter
                    .next()
                    .and_then(|value| value.to_str().and_then(|text| text.parse::<u32>().ok()))
                    .filter(|seconds| (1..=MAX_HOLD_SECONDS).contains(seconds))
                    .ok_or(USAGE)?;
                mode = Mode::Hold(seconds);
            }
            Some(flag) if flag.starts_with("--") => return Err(USAGE),
            Some(flag) if flag.starts_with('-') && flag.len() > 1 => {
                // An AppKit default and its value.
                let _ = iter.next();
            }
            _ => paths.push(PathBuf::from(argument)),
        }
    }
    let wanted = match mode {
        Mode::Normal => None,
        Mode::Measure | Mode::Hold(_) => Some(1),
        Mode::Feature => Some(3),
    };
    if wanted.is_some_and(|count| paths.len() != count) {
        return Err(USAGE);
    }
    Ok(Arguments { mode, paths })
}

#[cfg(test)]
mod tests {
    use super::{Arguments, MAX_HOLD_SECONDS, Mode, USAGE, parse};
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn args(list: &[&str]) -> Result<Arguments, &'static str> {
        parse(list.iter().map(OsString::from))
    }

    #[test]
    fn files_open_in_an_ordinary_launch() {
        assert_eq!(
            args(&["a.csv", "b.tsv"]),
            Ok(Arguments {
                mode: Mode::Normal,
                paths: vec![PathBuf::from("a.csv"), PathBuf::from("b.tsv")],
            })
        );
        assert_eq!(args(&[]).map(|a| a.paths.len()), Ok(0));
    }

    #[test]
    fn test_modes_take_exactly_one_file() {
        assert_eq!(
            args(&["--measure-test", "a.csv"]).map(|a| a.mode),
            Ok(Mode::Measure)
        );
        assert_eq!(args(&["--measure-test"]), Err(USAGE));
        assert_eq!(args(&["--measure-test", "a.csv", "b.csv"]), Err(USAGE));
        assert_eq!(
            args(&["--hold-test", "5", "a.csv"]).map(|a| a.mode),
            Ok(Mode::Hold(5))
        );
    }

    #[test]
    fn the_feature_test_takes_three_files() {
        assert_eq!(
            args(&["--feature-test", "a.csv", "b.csv", "c.xlsx"]).map(|a| a.mode),
            Ok(Mode::Feature)
        );
        assert_eq!(args(&["--feature-test", "a.csv", "b.csv"]), Err(USAGE));
    }

    #[test]
    fn hold_seconds_are_bounded() {
        assert_eq!(args(&["--hold-test", "0", "a.csv"]), Err(USAGE));
        let too_long = (MAX_HOLD_SECONDS + 1).to_string();
        assert_eq!(args(&["--hold-test", &too_long, "a.csv"]), Err(USAGE));
        assert_eq!(args(&["--hold-test", "x", "a.csv"]), Err(USAGE));
        assert_eq!(args(&["--hold-test"]), Err(USAGE));
    }

    #[test]
    fn unknown_flags_fail_and_appkit_defaults_are_skipped() {
        assert_eq!(args(&["--update-check", "a.csv"]), Err(USAGE));
        assert_eq!(
            args(&["--measure-test", "--measure-test", "a.csv"]),
            Err(USAGE)
        );
        assert_eq!(
            args(&["-NSDocumentRevisionsDebugMode", "YES", "a.csv"]).map(|a| a.paths),
            Ok(vec![PathBuf::from("a.csv")])
        );
    }

    #[test]
    fn a_double_dash_ends_the_flags() {
        assert_eq!(
            args(&["--", "--measure-test"]).map(|a| a.paths),
            Ok(vec![PathBuf::from("--measure-test")])
        );
    }
}
