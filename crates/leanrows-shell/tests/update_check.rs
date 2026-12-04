//! The optional update check's rules, on every system and without a
//! window or a network: versions, the answer, once a day with the clock
//! injected, test mode, install sources, and one process's session against
//! an injected store. `tests/qa/Test-LeanRowsUpdateCheck.ps1` runs the real
//! executable against a fake server on Windows.

use leanrows_shell::update::{
    self, InstallSource, LaunchRules, Session, Store, StoredValues, UpdateValues, Version,
    WindowsInstall,
};

fn version(text: &str) -> Option<Version> {
    update::parse_version(text)
}

const fn v(major: u32, minor: u32, patch: u32) -> Version {
    Version {
        major,
        minor,
        patch,
    }
}

const CURRENT: Version = v(0, 9, 0);
const DAY: i64 = update::INTERVAL_SECONDS;
const START: i64 = 1_764_547_200; // 2025-12-01 00:00 UTC

#[test]
fn versions_are_three_whole_numbers_compared_as_numbers() {
    assert_eq!(version("0.9.0"), Some(v(0, 9, 0)));
    assert_eq!(version("v0.10.2"), Some(v(0, 10, 2)));
    assert_eq!(version("V0.10.2"), Some(v(0, 10, 2)));
    assert_eq!(version("12345.0.99999"), Some(v(12345, 0, 99999)));
    for bad in [
        "",
        "v",
        "0.9",
        "0.9.0.1",
        "0.9.0-beta.1",
        "0.09.0",
        "123456.0.0",
        " 0.9.0",
        "0.9.0 ",
        "0..9",
        "0.9.x",
        "vv0.9.0",
        "+0.9.0",
        "0.9.0\n",
        "0.9.+1",
    ] {
        assert_eq!(version(bad), None, "{bad:?} is not a version");
    }
    assert!(
        v(0, 10, 0) > CURRENT,
        "0.10.0 is newer than 0.9.0 (numbers, not text)"
    );
    assert!(v(1, 0, 0) > v(0, 99, 99), "a major version wins");
    assert!(v(0, 9, 1) > CURRENT, "a patch is newer");
    assert!(v(0, 9, 0) <= CURRENT && v(0, 8, 12) <= CURRENT);
    assert_eq!(v(0, 10, 2).to_string(), "0.10.2");
    assert_eq!(
        update::release_url(v(0, 10, 2)),
        "https://github.com/abooodbah/leanrows/releases/tag/v0.10.2",
        "the release page is built from the numbers"
    );
    assert_eq!(
        format!("https://{}{}", update::HOST, update::PATH),
        "https://api.github.com/repos/abooodbah/leanrows/releases/latest"
    );
    assert_eq!(update::USER_AGENT, "LeanRows-update-check");
    assert_eq!(update::ACCEPT, "application/vnd.github+json");
}

#[test]
fn the_version_line_comes_from_the_build() {
    assert_eq!(
        update::current_version().map(|version| version.to_string()),
        Some(env!("CARGO_PKG_VERSION").to_owned()),
        "the workspace version is a release version the check can compare"
    );
}

fn release(tag: &str, draft: &str, prerelease: &str) -> String {
    format!(
        "{{\"url\":\"https://evil.invalid/\",\"html_url\":\"https://evil.invalid/x\",\
         \"id\":123456789,\"tag_name\":\"{tag}\",\"draft\":{draft},\"prerelease\":{prerelease},\
         \"author\":{{\"login\":\"a\",\"id\":1.5e3}},\
         \"assets\":[{{\"name\":\"a.zip\",\"size\":3,\"uploader\":{{\"id\":-2}}}}],\
         \"body\":\"Notes \\u00e9\\ud83d\\ude00 \u{e9}\"}}"
    )
}

fn newer(body: &str) -> Option<Version> {
    update::newer_release(body.as_bytes(), CURRENT)
}

#[test]
fn only_a_newer_full_release_is_found() {
    assert_eq!(
        newer(&release("v0.10.0", "false", "false")),
        Some(v(0, 10, 0))
    );
    assert_eq!(
        newer(&release("0.10.0", "false", "false")),
        Some(v(0, 10, 0))
    );
    assert_eq!(
        newer(&release("v0.9.0", "false", "false")),
        None,
        "the same release"
    );
    assert_eq!(
        newer(&release("v0.8.0", "false", "false")),
        None,
        "an older release"
    );
    assert_eq!(newer(&release("v0.10.0", "true", "false")), None, "a draft");
    assert_eq!(
        newer(&release("v0.10.0", "false", "true")),
        None,
        "a pre-release"
    );
    assert_eq!(
        newer(&release("v0.10.0-rc.1", "false", "false")),
        None,
        "a pre-release tag"
    );
    assert_eq!(
        newer(&release("https://evil.invalid/v9.0.0", "false", "false")),
        None,
        "a tag that is not a version"
    );
    assert_eq!(
        newer("{\"tag_name\":\"v2.3.0\"}"),
        None,
        "an answer without draft and prerelease"
    );
    for bad in [
        "",
        "null",
        "[]",
        "{",
        "<html>rate limited</html>",
        "{\"message\":\"API rate limit exceeded\"}",
        "{\"tag_name\":1,\"draft\":false,\"prerelease\":false}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false",
        "{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false} x",
        "{\"tag_name\":\"v0.10.0\",\"draft\":\"false\",\"prerelease\":false}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":null,\"prerelease\":false}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false,\"n\":01}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false,\"n\":1.}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false,\"s\":\"\\x\"}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false,\"s\":\"\\ud83d\"}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false,\"s\":\"a\nb\"}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false,}",
        "{\"tag_name\":\"v0.10.0\" \"draft\":false,\"prerelease\":false}",
        "{\"tag_name\":\"v0.10.0\",\"draft\":falsey,\"prerelease\":false}",
    ] {
        assert_eq!(newer(bad), None, "bad JSON or an error answer: {bad:?}");
    }
    let deep = format!(
        "{{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false,\"x\":{}{}}}",
        "[".repeat(40),
        "]".repeat(40)
    );
    assert_eq!(
        newer(&deep),
        None,
        "nesting deeper than 16 levels is refused"
    );
    let shallow = format!(
        "{{\"tag_name\":\"v0.10.0\",\"draft\":false,\"prerelease\":false,\"x\":{}{}}}",
        "[".repeat(8),
        "]".repeat(8)
    );
    assert_eq!(
        newer(&shallow),
        Some(v(0, 10, 0)),
        "ordinary nesting is read"
    );
    assert_eq!(
        update::newer_release(&[0xff, 0xfe], CURRENT),
        None,
        "an answer that is not UTF-8"
    );
    let mut padded = release("v0.10.0", "false", "false");
    padded.push_str(&" ".repeat(update::MAXIMUM_RESPONSE_BYTES - padded.len()));
    assert_eq!(
        newer(&padded),
        Some(v(0, 10, 0)),
        "a newer release at the size limit"
    );
    padded.push(' ');
    assert_eq!(
        newer(&padded),
        None,
        "an answer over the size limit is dropped"
    );
}

#[test]
fn one_check_a_day_with_the_clock_injected() {
    assert!(update::check_is_due(START, 0), "never checked");
    assert!(!update::check_is_due(START + 1, START), "a second later");
    assert!(
        !update::check_is_due(START + DAY - 1, START),
        "a second short of a day"
    );
    assert!(update::check_is_due(START + DAY, START), "a day later");
    assert!(
        !update::check_is_due(START - 60, START),
        "a clock set back a minute"
    );
    assert!(
        update::check_is_due(START - DAY, START),
        "a clock set back a day"
    );
    let mut requests = 0;
    let mut last = 0;
    for hour in 0..72 {
        let now = START + hour * 3600;
        if update::check_is_due(now, last) {
            requests += 1;
            last = now;
        }
    }
    assert_eq!(
        requests, 3,
        "hourly launches over three days make three requests"
    );
}

#[test]
fn the_notice_and_late_answers() {
    let found = Some(v(0, 10, 0));
    assert!(update::shows_notice(true, found, None));
    assert!(
        !update::shows_notice(false, found, None),
        "nothing once the check is off"
    );
    assert!(
        !update::shows_notice(true, None, None),
        "nothing found, nothing shown"
    );
    assert!(
        !update::shows_notice(true, found, found),
        "a dismissed version is not shown"
    );
    assert!(
        update::shows_notice(true, Some(v(0, 10, 1)), found),
        "a later version than the dismissed one shows"
    );
    assert!(update::keeps_answer(true, 3, 3));
    assert!(
        !update::keeps_answer(false, 3, 3),
        "the check was turned off"
    );
    assert!(
        !update::keeps_answer(true, 3, 4),
        "turned off and on again meanwhile"
    );
}

#[test]
fn the_store_and_winget_are_told_only_when_certain() {
    let mut install = WindowsInstall {
        executable: "C:\\Users\\Ana\\AppData\\Local\\Programs\\LeanRows\\leanrows.exe".into(),
        ..WindowsInstall::default()
    };
    let classify = |install: &WindowsInstall| update::classify_windows_install(install);
    assert_eq!(classify(&install), InstallSource::Unknown, "install.ps1");
    install.packaged = true;
    assert_eq!(
        classify(&install),
        InstallSource::Store,
        "a package identity"
    );
    assert!(
        !update::check_available(InstallSource::Store),
        "no check in the Store"
    );
    for source in [
        InstallSource::Unknown,
        InstallSource::Winget,
        InstallSource::Scoop,
        InstallSource::ScoopGlobal,
        InstallSource::Chocolatey,
    ] {
        assert!(update::check_available(source), "{source:?}");
    }
    assert!(update::is_packaged_result(0) && update::is_packaged_result(122));
    assert!(!update::is_packaged_result(15700) && !update::is_packaged_result(87));

    install.packaged = false;
    install.executable = "C:\\Users\\Ana\\AppData\\Local\\Microsoft\\WinGet\\Packages\\\
        abooodbah.LeanRows_Microsoft.Winget.Source_8wekyb3d8bbwe\\leanrows.exe"
        .into();
    assert_eq!(
        classify(&install),
        InstallSource::Unknown,
        "winget's folder is told only from %LOCALAPPDATA% or %ProgramFiles%"
    );
    install.local_app_data = "C:\\Users\\Ana\\AppData\\Local".into();
    assert_eq!(
        classify(&install),
        InstallSource::Winget,
        "winget, per user"
    );
    install.executable = "c:/users/ana/appdata/local/microsoft/winget/packages/\
        abooodbah.leanrows_x/leanrows.exe"
        .into();
    assert_eq!(
        classify(&install),
        InstallSource::Winget,
        "compared as Windows compares"
    );
    install.executable = "C:\\Program Files\\WinGet\\Packages\\\
        abooodbah.LeanRows_Microsoft.Winget.Source_8wekyb3d8bbwe\\leanrows.exe"
        .into();
    assert_eq!(
        classify(&install),
        InstallSource::Unknown,
        "needs %ProgramFiles%"
    );
    install.program_files = "C:\\Program Files\\".into();
    assert_eq!(
        classify(&install),
        InstallSource::Winget,
        "winget, machine wide"
    );
    install.executable =
        "D:\\stuff\\WinGet\\Packages\\abooodbah.LeanRows_mine\\leanrows.exe".into();
    assert_eq!(
        classify(&install),
        InstallSource::Unknown,
        "a look-alike folder"
    );
    install.executable = "C:\\Users\\Ana\\AppData\\Local\\Microsoft\\WinGet\\Packages\\\
        abooodbah.LeanRowsExtra_x\\leanrows.exe"
        .into();
    assert_eq!(
        classify(&install),
        InstallSource::Unknown,
        "another package"
    );
    assert_eq!(
        update::upgrade_command(InstallSource::Winget),
        Some("winget upgrade abooodbah.LeanRows")
    );
}

#[test]
fn chocolatey_and_scoop_are_told_by_their_folders_and_files() {
    let classify = |install: &WindowsInstall| update::classify_windows_install(install);
    let mut install = WindowsInstall {
        executable: "C:/ProgramData/chocolatey/lib/leanrows/tools/leanrows.exe".into(),
        chocolatey_root: "C:\\ProgramData\\chocolatey".into(),
        ..WindowsInstall::default()
    };
    assert_eq!(classify(&install), InstallSource::Unknown, "no .nupkg");
    install.chocolatey_package_file = true;
    assert_eq!(classify(&install), InstallSource::Chocolatey);
    install.executable = "C:\\ProgramData\\chocolatey\\lib\\leandoc\\leanrows.exe".into();
    assert_eq!(
        classify(&install),
        InstallSource::Unknown,
        "another package"
    );
    assert_eq!(
        update::upgrade_command(InstallSource::Chocolatey),
        Some("choco upgrade leanrows -y")
    );

    let mut install = WindowsInstall {
        executable: "C:\\Users\\Ana\\scoop\\apps\\leanrows\\current\\leanrows.exe".into(),
        scoop_root: "C:\\Users\\Ana\\scoop\\".into(),
        ..WindowsInstall::default()
    };
    assert_eq!(
        classify(&install),
        InstallSource::Unknown,
        "no install.json"
    );
    install.scoop_install_file = true;
    assert_eq!(classify(&install), InstallSource::Scoop);
    install.executable = "D:\\Tools\\scoop\\apps\\leanrows\\0.9.0\\leanrows.exe".into();
    assert_eq!(
        classify(&install),
        InstallSource::Unknown,
        "another Scoop root"
    );
    install.scoop_global_root = "D:\\Tools\\scoop".into();
    assert_eq!(classify(&install), InstallSource::ScoopGlobal);
    install.executable = "D:\\Tools\\scoop\\apps\\leanmark\\0.9.0\\leanrows.exe".into();
    assert_eq!(classify(&install), InstallSource::Unknown, "another app");
    assert_eq!(
        update::upgrade_command(InstallSource::Scoop),
        Some("scoop update leanrows")
    );
    assert_eq!(
        update::upgrade_command(InstallSource::ScoopGlobal),
        Some("scoop update leanrows --global")
    );
    assert_eq!(update::upgrade_command(InstallSource::Unknown), None);
    assert_eq!(update::upgrade_command(InstallSource::Store), None);
}

#[test]
fn test_hooks_point_only_at_a_local_server_and_a_store_of_their_own() {
    let endpoint = update::parse_test_url_flag("--update-check-url=http://127.0.0.1:8123/latest");
    assert_eq!(
        endpoint.map(|endpoint| (endpoint.port, endpoint.path)),
        Some((8123, "/latest".to_owned()))
    );
    for bad in [
        "--update-check-url=https://api.github.com/x",
        "--update-check-url=http://127.0.0.1/x",
        "--update-check-url=http://127.0.0.1:0/x",
        "--update-check-url=http://127.0.0.1:70000/x",
        "--update-check-url=http://127.0.0.1:80",
        "--update-check-url=http://localhost:80/x",
        "--update-check-url=http://127.0.0.1:80/a b",
        "--update-check-url=http://127.0.0.10:80/x",
        "--update-check-url=http://127.0.0.1:+80/x",
    ] {
        assert_eq!(update::parse_test_url_flag(bad), None, "{bad}");
    }
    assert_eq!(
        update::parse_test_now_flag("--update-check-now=1764547200"),
        Some(1_764_547_200)
    );
    for bad in [
        "--update-check-now=",
        "--update-check-now=-1",
        "--update-check-now=1e9",
        "--update-check-now=+5",
        "--update-check-now=1234567890123",
    ] {
        assert_eq!(update::parse_test_now_flag(bad), None, "{bad}");
    }
    assert_eq!(
        update::parse_test_store_flag("--update-check-store=s02.run_1-A"),
        Some("s02.run_1-A".to_owned())
    );
    let long = format!("--update-check-store={}", "a".repeat(65));
    for bad in [
        "--update-check-store=",
        "--update-check-store=..",
        "--update-check-store=a b",
        "--update-check-store=..\\LeanRows",
        "--update-check-store=a/b",
        long.as_str(),
    ] {
        assert_eq!(update::parse_test_store_flag(bad), None, "{bad}");
    }
    for hook in [
        "--smoke-test",
        "--smoke-test=1",
        "--document-smoke-test",
        "--sort-smoke",
        "--sheet-smoke",
        "--update-check-url=x",
        "--update-check-store=a b",
        "--update-check-whatever",
    ] {
        assert!(update::is_test_hook_argument(hook), "{hook}");
    }
    for other in ["--", "report.csv", "--smoke", "--other", "--smoke-tests"] {
        assert!(!update::is_test_hook_argument(other), "{other}");
    }
}

#[test]
fn test_mode_keeps_the_readers_values_out_and_checks_only_locally() {
    let rules = update::rules_for_launch;
    assert_eq!(
        rules(false, false, false, false),
        LaunchRules {
            may_check: true,
            values: UpdateValues::UserSettings
        }
    );
    assert!(
        !rules(true, false, false, false).may_check,
        "a smoke test never checks"
    );
    assert!(
        !rules(true, true, true, true).may_check,
        "not even with a test address"
    );
    assert_eq!(
        rules(true, false, false, false).values,
        UpdateValues::Memory
    );
    assert!(
        !rules(false, true, false, false).may_check,
        "a hook without an address"
    );
    assert_eq!(
        rules(false, true, false, false).values,
        UpdateValues::Memory
    );
    assert!(
        rules(false, true, true, false).may_check,
        "a local test address"
    );
    assert_eq!(
        rules(false, true, true, true).values,
        UpdateValues::TestStore
    );
    assert_eq!(
        rules(false, false, false, true).values,
        UpdateValues::TestStore
    );
    assert!(!rules(false, false, false, true).may_check);
}

/// A store in memory that records what was written, and can refuse.
#[derive(Default)]
struct FakeStore {
    values: Option<StoredValues>,
    refuse_writes: bool,
    reads: usize,
    writes: Vec<&'static str>,
}

impl Store for FakeStore {
    fn read(&mut self) -> Option<StoredValues> {
        self.reads += 1;
        self.values
    }

    fn write_enabled(&mut self, enabled: bool) -> bool {
        self.writes.push("enabled");
        if self.refuse_writes {
            return false;
        }
        self.values.get_or_insert_default().enabled = enabled;
        true
    }

    fn write_last_check(&mut self, seconds: i64) -> bool {
        self.writes.push("last_check");
        if self.refuse_writes {
            return false;
        }
        self.values.get_or_insert_default().last_check = seconds;
        true
    }

    fn write_dismissed(&mut self, version: Version) -> bool {
        self.writes.push("dismissed");
        if self.refuse_writes {
            return false;
        }
        self.values.get_or_insert_default().dismissed = Some(version);
        true
    }
}

fn on(last_check: i64) -> FakeStore {
    FakeStore {
        values: Some(StoredValues {
            enabled: true,
            last_check,
            dismissed: None,
        }),
        ..FakeStore::default()
    }
}

const USER: LaunchRules = LaunchRules {
    may_check: true,
    values: UpdateValues::UserSettings,
};

fn answer(tag: &str) -> String {
    release(tag, "false", "false")
}

#[test]
fn a_session_checks_after_the_first_table_once_and_saves_the_time_first() {
    let mut store = FakeStore::default();
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    assert!(!session.enabled(), "off by default");
    assert_eq!(
        session.page_shown(START, &mut store),
        None,
        "nothing while off"
    );
    assert!(store.writes.is_empty(), "nothing is written while off");

    let mut store = on(0);
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    assert!(session.enabled());
    assert_eq!(
        session.set_enabled(true, START, &mut store),
        None,
        "no check before the first table is shown, even when the box is ticked"
    );
    let generation = session.page_shown(START, &mut store);
    assert!(generation.is_some(), "a check after the first table");
    assert_eq!(store.values.map(|values| values.last_check), Some(START));
    assert_eq!(
        store.writes.last(),
        Some(&"last_check"),
        "the time is saved first"
    );
    assert_eq!(
        session.page_shown(START + 2 * DAY, &mut store),
        None,
        "once a process"
    );
    let body = answer("v0.10.0");
    let generation = generation.unwrap_or_default();
    assert_eq!(
        session.finished(Some(body.as_bytes()), generation),
        Some(v(0, 10, 0))
    );
    assert_eq!(session.notice(), Some(v(0, 10, 0)));
    assert_eq!(
        session.release_page(v(0, 10, 0)).as_deref(),
        Some("https://github.com/abooodbah/leanrows/releases/tag/v0.10.0")
    );
    assert_eq!(
        session.release_page(v(9, 9, 9)),
        None,
        "only the version found"
    );
    session.dismiss(&mut store);
    assert_eq!(session.notice(), None);
    assert_eq!(
        store.values.and_then(|values| values.dismissed),
        Some(v(0, 10, 0))
    );

    // The next launch, the same day: no check. A day later the dismissed
    // version stays hidden.
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    assert_eq!(session.page_shown(START + DAY - 60, &mut store), None);
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    let generation = session.page_shown(START + DAY, &mut store).unwrap_or(99);
    assert_eq!(session.finished(Some(body.as_bytes()), generation), None);
    let later = answer("v0.10.1");
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    let generation = session
        .page_shown(START + 2 * DAY, &mut store)
        .unwrap_or(99);
    assert_eq!(
        session.finished(Some(later.as_bytes()), generation),
        Some(v(0, 10, 1)),
        "a later version shows again"
    );
}

#[test]
fn a_session_reads_the_store_again_and_never_checks_without_saving_the_time() {
    // Another process checked today: read again before deciding.
    let mut store = on(0);
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    store.values = Some(StoredValues {
        enabled: true,
        last_check: START - 60,
        dismissed: None,
    });
    assert_eq!(session.page_shown(START, &mut store), None);
    // Another process turned the check off.
    let mut store = on(0);
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    store.values = Some(StoredValues::default());
    assert_eq!(session.page_shown(START, &mut store), None);
    assert!(!session.enabled(), "the box follows");
    // The store is gone, or cannot be read: off.
    let mut store = on(0);
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    store.values = None;
    assert_eq!(session.page_shown(START, &mut store), None);
    assert!(!session.enabled(), "a missing store reads as off");
    assert!(store.writes.is_empty(), "and nothing is written");
    // The time cannot be saved: no check.
    let mut store = on(0);
    store.refuse_writes = true;
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    assert_eq!(session.page_shown(START, &mut store), None);
    assert_eq!(store.writes, ["last_check"]);
}

#[test]
fn a_choice_that_cannot_be_saved_shows_the_stored_one() {
    let mut store = FakeStore {
        values: Some(StoredValues::default()),
        refuse_writes: true,
        ..FakeStore::default()
    };
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    assert_eq!(session.set_enabled(true, START, &mut store), None);
    assert!(
        !session.enabled(),
        "turning on is not saved: the box shows off"
    );
    let mut store = on(START - 60);
    store.refuse_writes = true;
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    session.set_enabled(false, START, &mut store);
    assert!(
        session.enabled(),
        "turning off is not saved: the box shows on"
    );
}

#[test]
fn a_late_answer_after_turning_the_check_off_keeps_nothing() {
    let mut store = on(0);
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    let generation = session.page_shown(START, &mut store).unwrap_or(99);
    session.set_enabled(false, START, &mut store);
    let body = answer("v0.10.0");
    assert_eq!(session.finished(Some(body.as_bytes()), generation), None);
    session.set_enabled(true, START, &mut store);
    assert_eq!(
        session.notice(),
        None,
        "turning it on again brings nothing back"
    );
    assert_eq!(session.release_page(v(0, 10, 0)), None);
    assert_eq!(
        session.finished(Some(body.as_bytes()), generation),
        None,
        "off and on again while the answer was on its way"
    );
    // A notice shown, then the check turned off: the version is forgotten.
    let mut store = on(0);
    let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
    let generation = session.page_shown(START, &mut store).unwrap_or(99);
    session.finished(Some(body.as_bytes()), generation);
    assert_eq!(session.notice(), Some(v(0, 10, 0)));
    session.set_enabled(false, START, &mut store);
    session.set_enabled(true, START, &mut store);
    assert_eq!(
        session.notice(),
        None,
        "unticking forgets the version found"
    );
    assert_eq!(session.release_page(v(0, 10, 0)), None);
}

#[test]
fn bad_answers_show_nothing() {
    for body in [
        None,
        Some(&b"{\"message\":\"rate limited\"}"[..]),
        Some(&b"x"[..]),
    ] {
        let mut store = on(0);
        let mut session = Session::new(USER, true, Some(CURRENT), &mut store);
        let generation = session.page_shown(START, &mut store).unwrap_or(99);
        assert_eq!(session.finished(body, generation), None);
        assert_eq!(session.notice(), None);
    }
}

#[test]
fn the_store_install_and_test_mode() {
    // A Store install: no setting, no request, nothing read or written.
    let mut store = on(0);
    let mut session = Session::new(USER, false, Some(CURRENT), &mut store);
    assert!(!session.available() && !session.enabled());
    assert_eq!(session.set_enabled(true, START, &mut store), None);
    assert_eq!(session.page_shown(START, &mut store), None);
    assert_eq!((store.reads, store.writes.len()), (0, 0));
    // A smoke test: values in memory, never checks.
    let mut store = on(0);
    let smoke = update::rules_for_launch(true, false, false, false);
    let mut session = Session::new(smoke, true, Some(CURRENT), &mut store);
    assert!(!session.enabled(), "the reader's choice is not read");
    session.set_enabled(true, START, &mut store);
    assert!(session.enabled(), "the box can be ticked");
    assert_eq!(
        session.page_shown(START, &mut store),
        None,
        "but nothing is checked"
    );
    assert_eq!((store.reads, store.writes.len()), (0, 0));
    // A test hook with a local address and no store: memory, and checks.
    let mut store = on(0);
    let local = update::rules_for_launch(false, true, true, false);
    let mut session = Session::new(local, true, Some(CURRENT), &mut store);
    session.set_enabled(true, START, &mut store);
    assert!(session.page_shown(START, &mut store).is_some());
    assert_eq!((store.reads, store.writes.len()), (0, 0));
    // No version to compare: no check.
    let mut store = on(0);
    let mut session = Session::new(USER, true, None, &mut store);
    assert_eq!(session.page_shown(START, &mut store), None);
}

/// `winhttp.dll` is delay-loaded by name. Before the first `WinHTTP` call the
/// request loads it from System32 and checks that every function it calls
/// is there, so a copy beside the executable is never loaded and a missing
/// module or export means no answer instead of an exception on the worker
/// thread. A source check, since the request runs only on Windows.
#[test]
fn the_request_loads_winhttp_from_system32_before_its_first_call() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../leanrows-win32/src/native/update_check.rs");
    let source = std::fs::read_to_string(path).unwrap_or_default();
    let request = source
        .find("fn request(")
        .map_or("", |start| &source[start..]);
    let guard = request.find("winhttp_loaded()");
    let first_call = request.find("WinHttpOpen(");
    assert!(
        guard.is_some() && first_call.is_some() && guard < first_call,
        "the request checks winhttp_loaded() before WinHttpOpen"
    );
    let loader = source
        .find("fn winhttp_loaded(")
        .map_or("", |start| &source[start..]);
    let loader = &loader[..loader.find("\n}\n").unwrap_or(loader.len())];
    assert!(
        loader.contains("LoadLibraryExW(w!(\"winhttp.dll\")")
            && loader.contains("LOAD_LIBRARY_SEARCH_SYSTEM32")
            && loader.contains("GetProcAddress("),
        "winhttp.dll comes from System32 only, and its functions are looked up"
    );
    let mut called: Vec<&str> = source
        .match_indices("WinHttp")
        .filter_map(|(index, _)| {
            let rest = &source[index..];
            let end = rest.find(|c: char| !c.is_ascii_alphanumeric())?;
            rest[end..].starts_with('(').then_some(&rest[..end])
        })
        .collect();
    called.sort_unstable();
    called.dedup();
    assert!(
        called.len() >= 10,
        "the WinHTTP calls are found: {called:?}"
    );
    for name in called {
        assert!(
            source.contains(&format!("b\"{name}\\0\"")),
            "{name} is checked with GetProcAddress before the first call"
        );
    }
}
