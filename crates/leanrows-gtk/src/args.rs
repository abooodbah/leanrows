//! The command line of the GTK shell.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::update_check::{HookError, LaunchPlan, UpdateHooks, launch_plan};

/// What a launch does.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Mode {
    /// Open the window, or hand the files to the window that is already open.
    #[default]
    Window,
    /// Open one file, print the `leanrows.document-smoke` JSON line and exit.
    DocumentSmoke,
    /// Open one file, print first-row times, memory and scroll times as one
    /// `leanrows.gtk-measure` JSON line and exit.
    Measure,
    /// Wait for one file handed over by a later launch, print a
    /// `leanrows.gtk-handover` JSON line and exit.
    HandoverTest,
    /// Open one file and print a `leanrows.gtk-accessibility` ready line
    /// once the rows are drawn and the scan is complete. When standard input
    /// ends or gives a line, print the grid's accessible state and PSS after
    /// a heap trim, and exit. A screen reader client runs in between.
    AccessibilityTest,
    /// Open the window with no file and take commands on standard input:
    /// open, drop, close and switch tabs, use the Open dialog, and print the
    /// chrome's state as a `leanrows.gtk-tabs` JSON line. Exits when
    /// standard input ends.
    TabsTest,
}

/// A parsed command line.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Arguments {
    pub mode: Mode,
    pub paths: Vec<PathBuf>,
    /// `--gpu`: let GTK choose its renderer.
    pub gpu: bool,
    /// The update check's test hooks (`--update-check-*`).
    pub update: UpdateHooks,
}

impl Arguments {
    /// Whether the launch runs as its own instance rather than handing its
    /// files to a window already open: every test mode but the handover
    /// test, and any launch with an update check hook, so a hook never
    /// reaches the reader's window.
    #[must_use]
    pub fn runs_alone(&self) -> bool {
        matches!(
            self.mode,
            Mode::DocumentSmoke | Mode::Measure | Mode::AccessibilityTest | Mode::TabsTest
        ) || self.update.given
    }

    /// What the update check may do in this launch. The smoke and measure
    /// launches are smoke tests and never check; every other test mode is
    /// test mode, which checks only against a test address and keeps its
    /// values out of the reader's settings.
    #[must_use]
    pub fn update_plan(&self) -> LaunchPlan {
        let smoke_test = matches!(self.mode, Mode::DocumentSmoke | Mode::Measure);
        let test_mode = !smoke_test && self.mode != Mode::Window;
        launch_plan(smoke_test, test_mode, &self.update)
    }
}

/// A command line the shell cannot read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsageError;

/// The usage text printed for a command line the shell cannot read.
pub const USAGE: &str = "usage: leanrows-gtk [--gpu] [--document-smoke-test | --measure-test | --handover-test | --accessibility-test | --tabs-test] [--update-check-url=http://127.0.0.1:PORT/PATH] [--update-check-now=SECONDS] [--update-check-store=NAME] [--] [FILE...]";

/// Reads the arguments after the program name. Files may follow `--` when
/// their names start with `--`. The smoke and measure modes take exactly one
/// file; the handover and tabs tests take none.
///
/// # Errors
/// Returns [`UsageError`] for an unknown option, an update check hook it
/// cannot read, two modes, or the wrong number of files for the mode.
pub fn parse_arguments(
    arguments: impl IntoIterator<Item = OsString>,
) -> Result<Arguments, UsageError> {
    let mut parsed = Arguments::default();
    let mut modes = 0_u8;
    let mut options_ended = false;
    for argument in arguments {
        if options_ended {
            parsed.paths.push(PathBuf::from(argument));
            continue;
        }
        let mode = match argument.to_str() {
            Some("--") => {
                options_ended = true;
                continue;
            }
            Some("--gpu") => {
                parsed.gpu = true;
                continue;
            }
            Some("--document-smoke-test") => Mode::DocumentSmoke,
            Some("--measure-test") => Mode::Measure,
            Some("--handover-test") => Mode::HandoverTest,
            Some("--accessibility-test") => Mode::AccessibilityTest,
            Some("--tabs-test") => Mode::TabsTest,
            Some(text) if text.starts_with("--update-check-") => {
                parsed.update.read(text).map_err(|HookError| UsageError)?;
                continue;
            }
            Some(text) if text.starts_with("--") => return Err(UsageError),
            _ => {
                parsed.paths.push(PathBuf::from(argument));
                continue;
            }
        };
        parsed.mode = mode;
        modes += 1;
    }
    let files_fit = match parsed.mode {
        Mode::Window => true,
        Mode::DocumentSmoke | Mode::Measure | Mode::AccessibilityTest => parsed.paths.len() == 1,
        Mode::HandoverTest | Mode::TabsTest => parsed.paths.is_empty(),
    };
    if modes > 1 || !files_fit {
        return Err(UsageError);
    }
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::{Arguments, Mode, UsageError, parse_arguments};

    fn parse(arguments: &[&str]) -> Result<Arguments, UsageError> {
        parse_arguments(arguments.iter().map(OsString::from))
    }

    #[test]
    fn a_window_launch_takes_any_number_of_files() {
        assert_eq!(parse(&[]), Ok(Arguments::default()));
        assert_eq!(
            parse(&["a.csv", "b.log"]).map(|parsed| parsed.paths),
            Ok(vec![PathBuf::from("a.csv"), PathBuf::from("b.log")])
        );
        assert_eq!(
            parse(&["--", "--gpu", "--measure-test"]),
            Ok(Arguments {
                paths: vec![PathBuf::from("--gpu"), PathBuf::from("--measure-test")],
                ..Arguments::default()
            })
        );
    }

    #[test]
    fn gpu_is_a_flag_beside_any_mode() {
        assert_eq!(
            parse(&["--gpu", "rows.csv"]),
            Ok(Arguments {
                paths: vec![PathBuf::from("rows.csv")],
                gpu: true,
                ..Arguments::default()
            })
        );
        assert!(parse(&["--measure-test", "--gpu", "rows.csv"]).is_ok_and(|parsed| parsed.gpu));
    }

    #[test]
    fn the_test_modes_take_their_file_count() {
        assert_eq!(
            parse(&["--document-smoke-test", "rows.csv"]).map(|parsed| parsed.mode),
            Ok(Mode::DocumentSmoke)
        );
        assert_eq!(
            parse(&["--measure-test", "rows.csv"]).map(|parsed| parsed.mode),
            Ok(Mode::Measure)
        );
        assert_eq!(
            parse(&["--handover-test"]).map(|parsed| parsed.mode),
            Ok(Mode::HandoverTest)
        );
        assert_eq!(parse(&["--document-smoke-test"]), Err(UsageError));
        assert_eq!(
            parse(&["--measure-test", "a.csv", "b.csv"]),
            Err(UsageError)
        );
        assert_eq!(parse(&["--handover-test", "a.csv"]), Err(UsageError));
        assert_eq!(
            parse(&["--accessibility-test", "rows.csv"]).map(|parsed| parsed.mode),
            Ok(Mode::AccessibilityTest)
        );
        assert_eq!(parse(&["--accessibility-test"]), Err(UsageError));
        assert_eq!(
            parse(&["--tabs-test"]).map(|parsed| parsed.mode),
            Ok(Mode::TabsTest)
        );
        assert_eq!(parse(&["--tabs-test", "a.csv"]), Err(UsageError));
        assert_eq!(
            parse(&["--accessibility-test", "a.csv", "b.csv"]),
            Err(UsageError)
        );
    }

    #[test]
    fn unknown_options_and_two_modes_are_refused() {
        assert_eq!(parse(&["--bogus"]), Err(UsageError));
        assert_eq!(parse(&["--update-check-soon"]), Err(UsageError));
        assert_eq!(parse(&["--update-check-now=later"]), Err(UsageError));
        assert_eq!(
            parse(&["--document-smoke-test", "--measure-test", "rows.csv"]),
            Err(UsageError)
        );
    }

    #[test]
    fn update_check_hooks_are_read_with_any_mode_and_files_after_them() {
        let parsed = parse(&[
            "--tabs-test",
            "--update-check-url=http://127.0.0.1:8080/latest",
            "--update-check-now=1764547200",
            "--update-check-store=qa-1",
        ]);
        assert!(parsed.as_ref().is_ok_and(|parsed| {
            parsed.mode == Mode::TabsTest
                && parsed.update.given
                && parsed.update.now == Some(1_764_547_200)
                && parsed.update.store.as_deref() == Some("qa-1")
                && parsed
                    .update
                    .url
                    .as_ref()
                    .is_some_and(|url| url.port == 8080)
        }));
        let file = parse(&["--update-check-now=5", "rows.csv"]);
        assert!(
            file.is_ok_and(
                |parsed| parsed.paths == [PathBuf::from("rows.csv")] && parsed.update.given
            )
        );
        // After `--` a hook's text is a file name.
        let named = parse(&["--", "--update-check-now=5"]);
        assert!(named.is_ok_and(|parsed| !parsed.update.given
            && parsed.paths == [PathBuf::from("--update-check-now=5")]));
        assert!(parse(&["rows.csv"]).is_ok_and(|parsed| !parsed.update.given));
    }

    #[test]
    fn only_a_window_launch_without_hooks_may_ask_github_or_read_the_settings() {
        use leanrows_shell::update::UpdateValues;

        use crate::update_check::Endpoint;

        let plan = |arguments: &[&str]| parse(arguments).map(|parsed| parsed.update_plan());
        let window = plan(&["rows.csv"]);
        assert!(
            window
                .as_ref()
                .is_ok_and(|plan| plan.endpoint == Some(Endpoint::GitHub)
                    && plan.rules.values == UpdateValues::UserSettings)
        );
        for arguments in [
            &["--document-smoke-test", "rows.csv"][..],
            &["--measure-test", "rows.csv"][..],
            &["--handover-test"][..],
            &["--accessibility-test", "rows.csv"][..],
            &["--tabs-test"][..],
        ] {
            let test = plan(arguments);
            assert!(
                test.as_ref().is_ok_and(
                    |plan| plan.endpoint.is_none() && plan.rules.values == UpdateValues::Memory
                ),
                "{arguments:?}: {test:?}"
            );
        }
        // A test address: checked in a test launch, never in a smoke test.
        let url = "--update-check-url=http://127.0.0.1:9/latest";
        assert!(plan(&["--tabs-test", url]).is_ok_and(|plan| plan.rules.may_check));
        assert!(plan(&["--handover-test", url]).is_ok_and(|plan| plan.rules.may_check));
        for smoke in ["--document-smoke-test", "--measure-test"] {
            assert!(
                plan(&[smoke, url, "rows.csv"]).is_ok_and(|plan| !plan.rules.may_check),
                "{smoke}"
            );
        }
    }

    #[test]
    fn test_modes_and_hooked_launches_run_alone_and_the_handover_test_does_not() {
        let alone = |arguments: &[&str]| parse(arguments).is_ok_and(|parsed| parsed.runs_alone());
        assert!(!alone(&[]));
        assert!(!alone(&["rows.csv"]));
        assert!(!alone(&["--handover-test"]));
        assert!(alone(&["--document-smoke-test", "rows.csv"]));
        assert!(alone(&["--measure-test", "rows.csv"]));
        assert!(alone(&["--accessibility-test", "rows.csv"]));
        assert!(alone(&["--tabs-test"]));
        assert!(alone(&["--update-check-store=qa"]));
        assert!(alone(&["--update-check-now=5", "rows.csv"]));
    }
}
