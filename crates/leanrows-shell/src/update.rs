//! The optional update check: whether a check may run and is due, what the
//! GitHub releases API answered, which release page to open, and how a
//! package manager install updates. Free of platform calls, so the tests
//! below run on every system. The native shell makes the one request
//! itself, with `WinHTTP`, only when the reader has turned the check on
//! (docs/update-check.md). The design is `LeanDoc`'s; the differences are
//! listed in docs/update-check.md.

use std::fmt;

/// The one request a check makes: GET `https://api.github.com` + [`PATH`],
/// with these headers and nothing else (no cookie, no document data, no
/// identifier).
pub const HOST: &str = "api.github.com";
/// The latest release of `LeanRows` on GitHub.
pub const PATH: &str = "/repos/abooodbah/leanrows/releases/latest";
/// A fixed User-Agent, which GitHub requires; it names no version, user,
/// machine or document.
pub const USER_AGENT: &str = "LeanRows-update-check";
/// GitHub's media type for the REST API.
pub const ACCEPT: &str = "application/vnd.github+json";
/// At most one request in this many seconds.
pub const INTERVAL_SECONDS: i64 = 24 * 60 * 60;
/// A larger answer is not read.
pub const MAXIMUM_RESPONSE_BYTES: usize = 1024 * 1024;
/// No answer that comes this long after the request started is used. The
/// request's thread may run longer while `WinHTTP` resolves, connects and
/// sends (docs/update-check.md).
pub const TIMEOUT_SECONDS: u32 = 30;

/// A release version: three whole numbers. The derived order compares them
/// as numbers, part by part, so 0.10.0 is newer than 0.9.0.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub struct Version {
    /// The first number.
    pub major: u32,
    /// The second number.
    pub minor: u32,
    /// The third number.
    pub patch: u32,
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// `1.2.3` or `v1.2.3`: three whole numbers of one to five digits, without
/// leading zeros. Anything else (a pre-release suffix, four parts, a space)
/// is not a version.
#[must_use]
pub fn parse_version(text: &str) -> Option<Version> {
    let text = text
        .strip_prefix('v')
        .or_else(|| text.strip_prefix('V'))
        .unwrap_or(text);
    let mut parts = [0_u32; 3];
    let mut count = 0;
    for part in text.split('.') {
        let valid = !part.is_empty()
            && part.len() <= 5
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'));
        if !valid || count == parts.len() {
            return None;
        }
        parts[count] = part.parse().ok()?;
        count += 1;
    }
    (count == parts.len()).then(|| Version {
        major: parts[0],
        minor: parts[1],
        patch: parts[2],
    })
}

/// The running version, from the build (the workspace's `Cargo.toml`, the
/// same version the executable's version resource carries).
#[must_use]
pub fn current_version() -> Option<Version> {
    parse_version(env!("CARGO_PKG_VERSION"))
}

/// The release page, built from the parsed numbers only. A URL from the
/// answer is never opened.
#[must_use]
pub fn release_url(version: Version) -> String {
    format!("https://github.com/abooodbah/leanrows/releases/tag/v{version}")
}

/// Whether a check is due at `now` (seconds since 1970) when the last one
/// started at `last` (0 for never). A clock set back by more than a day
/// makes a check due again, so a wrong date cannot stop the check for good.
#[must_use]
pub fn check_is_due(now: i64, last: i64) -> bool {
    last <= 0
        || now.saturating_sub(last) >= INTERVAL_SECONDS
        || last.saturating_sub(now) >= INTERVAL_SECONDS
}

/// The newer release in the answer to the request, or nothing: for an
/// answer that is not a JSON object, one without a valid `tag_name`, a
/// draft or a pre-release, and a release that is not newer than `current`.
#[must_use]
pub fn newer_release(body: &[u8], current: Version) -> Option<Version> {
    if body.len() > MAXIMUM_RESPONSE_BYTES {
        return None;
    }
    let release = json::release_fields(std::str::from_utf8(body).ok()?)?;
    if release.draft != Some(false) || release.prerelease != Some(false) {
        return None;
    }
    let version = parse_version(&release.tag_name?)?;
    (version > current).then_some(version)
}

/// Where `LeanRows` was installed from, as far as it can be told for
/// certain. Anything else (the ZIP, `install.ps1`) is `Unknown`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallSource {
    /// Not known for certain: the release page button.
    Unknown,
    /// The Microsoft Store (MSIX): no update check at all.
    Store,
    /// winget's portable install.
    Winget,
    /// Scoop, for this user.
    Scoop,
    /// Scoop, for every user (`--global`).
    ScoopGlobal,
    /// Chocolatey.
    Chocolatey,
}

/// In a Store (MSIX) install the check does not exist: no setting and no
/// request. The Store updates the app.
#[must_use]
pub fn check_available(source: InstallSource) -> bool {
    source != InstallSource::Store
}

/// The command that updates a package manager install, shown instead of
/// the release page button, or `None` when the source is not known for
/// certain. A global Scoop install needs `--global` (scoop update's own
/// help: "-g, --global  Update a globally installed app").
#[must_use]
pub fn upgrade_command(source: InstallSource) -> Option<&'static str> {
    match source {
        InstallSource::Winget => Some("winget upgrade abooodbah.LeanRows"),
        InstallSource::Scoop => Some("scoop update leanrows"),
        InstallSource::ScoopGlobal => Some("scoop update leanrows --global"),
        InstallSource::Chocolatey => Some("choco upgrade leanrows -y"),
        InstallSource::Unknown | InstallSource::Store => None,
    }
}

/// What the shell knows about where its executable came from: the
/// executable's full path, the package managers' roots from the
/// environment (empty when unset), whether their own files exist, and
/// whether the process has a package identity.
#[derive(Clone, Debug, Default)]
pub struct WindowsInstall {
    /// The process has a package identity.
    pub packaged: bool,
    /// The executable's full path, symbolic links resolved.
    pub executable: String,
    /// `%LOCALAPPDATA%`.
    pub local_app_data: String,
    /// `%ProgramFiles%`.
    pub program_files: String,
    /// `%ChocolateyInstall%`.
    pub chocolatey_root: String,
    /// `<root>\lib\leanrows\leanrows.nupkg` exists.
    pub chocolatey_package_file: bool,
    /// `%SCOOP%`, or `%USERPROFILE%\scoop`.
    pub scoop_root: String,
    /// `%SCOOP_GLOBAL%`, or `%ProgramData%\scoop`.
    pub scoop_global_root: String,
    /// Scoop's `install.json` exists beside the executable. The release
    /// ZIP has a `manifest.json` of its own, so that file proves nothing.
    pub scoop_install_file: bool,
}

/// `path` with forward slashes turned into backslashes and ASCII lower
/// case, so Windows paths compare as Windows compares them.
fn fold(path: &str) -> String {
    path.chars()
        .map(|c| {
            if c == '/' {
                '\\'
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

/// Whether `executable` lies in the folder `below` inside `root`. An empty
/// root matches nothing.
fn under_folder(executable: &str, root: &str, below: &str) -> bool {
    if root.is_empty() {
        return false;
    }
    let mut prefix = fold(root);
    if !prefix.ends_with('\\') {
        prefix.push('\\');
    }
    prefix.push_str(&fold(below));
    fold(executable).starts_with(&prefix)
}

/// The install source of a Windows copy.
#[must_use]
pub fn classify_windows_install(install: &WindowsInstall) -> InstallSource {
    let executable = install.executable.as_str();
    if install.packaged {
        InstallSource::Store
    } else if under_folder(
        executable,
        &install.local_app_data,
        "Microsoft\\WinGet\\Packages\\abooodbah.LeanRows_",
    ) || under_folder(
        executable,
        &install.program_files,
        "WinGet\\Packages\\abooodbah.LeanRows_",
    ) {
        // winget extracts a portable ZIP to <id>_<source>\ under these two
        // roots, and nowhere else.
        InstallSource::Winget
    } else if install.chocolatey_package_file
        && under_folder(executable, &install.chocolatey_root, "lib\\leanrows\\")
    {
        InstallSource::Chocolatey
    } else if install.scoop_install_file
        && under_folder(executable, &install.scoop_root, "apps\\leanrows\\")
    {
        InstallSource::Scoop
    } else if install.scoop_install_file
        && under_folder(executable, &install.scoop_global_root, "apps\\leanrows\\")
    {
        InstallSource::ScoopGlobal
    } else {
        InstallSource::Unknown
    }
}

/// A package identity query answers 0 (`ERROR_SUCCESS`) or 122
/// (`ERROR_INSUFFICIENT_BUFFER`) for a packaged process and 15700
/// (`APPMODEL_ERROR_NO_PACKAGE`) for one without a package. Anything else
/// is read as unpackaged too, which keeps the setting where it cannot be
/// told.
#[must_use]
pub fn is_packaged_result(result: u32) -> bool {
    result == 0 || result == 122
}

/// Whether the reader is shown a notice: only while the check is on, for a
/// version this launch found that the reader has not dismissed.
#[must_use]
pub fn shows_notice(enabled: bool, found: Option<Version>, dismissed: Option<Version>) -> bool {
    enabled && found.is_some() && found != dismissed
}

/// Whether a finished check may keep its answer: only while the check is on
/// and has not been turned off since the request started. Turning the check
/// off moves `generation` on, so an answer from before that, even if the
/// check was turned on again meanwhile, is dropped.
#[must_use]
pub fn keeps_answer(enabled: bool, started_generation: u32, generation: u32) -> bool {
    enabled && started_generation == generation
}

/// Asks this local address instead of GitHub: `http://127.0.0.1:PORT/PATH`.
pub const TEST_URL_FLAG: &str = "--update-check-url=";
/// Reads the clock as this time, in seconds since 1970.
pub const TEST_NOW_FLAG: &str = "--update-check-now=";
/// Keeps the update values under `HKCU\Software\LeanRows-tests\<name>`.
pub const TEST_STORE_FLAG: &str = "--update-check-store=";

/// The address a test hook may point the check at instead of GitHub: plain
/// HTTP to 127.0.0.1 only, with a port and a path.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalEndpoint {
    /// The port on 127.0.0.1.
    pub port: u16,
    /// The path, starting with `/`.
    pub path: String,
}

/// `http://127.0.0.1:PORT/PATH`, or `None` for any other address.
#[must_use]
pub fn parse_test_endpoint(url: &str) -> Option<LocalEndpoint> {
    let rest = url.strip_prefix("http://127.0.0.1:")?;
    let slash = rest.find('/')?;
    let (port, path) = rest.split_at(slash);
    let port_valid =
        !port.is_empty() && port.len() <= 5 && port.bytes().all(|byte| byte.is_ascii_digit());
    let port: u16 = if port_valid { port.parse().ok()? } else { 0 };
    let path_valid = path.len() <= 256
        && path
            .bytes()
            .all(|byte| byte > b' ' && byte < 0x7f && byte != b'"' && byte != b'\\');
    (port != 0 && path_valid).then(|| LocalEndpoint {
        port,
        path: path.to_owned(),
    })
}

/// The test address in `--update-check-url=...`.
#[must_use]
pub fn parse_test_url_flag(argument: &str) -> Option<LocalEndpoint> {
    parse_test_endpoint(argument.strip_prefix(TEST_URL_FLAG)?)
}

/// The clock in `--update-check-now=...`: 1 to 12 digits.
#[must_use]
pub fn parse_test_now_flag(argument: &str) -> Option<i64> {
    let digits = argument.strip_prefix(TEST_NOW_FLAG)?;
    let valid =
        !digits.is_empty() && digits.len() <= 12 && digits.bytes().all(|b| b.is_ascii_digit());
    if valid { digits.parse().ok() } else { None }
}

/// A test store's name: 1 to 64 characters from `A-Z a-z 0-9 . _ -`, not
/// only dots.
#[must_use]
pub fn is_test_store_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.bytes().all(|byte| byte == b'.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// The test store in `--update-check-store=...`.
#[must_use]
pub fn parse_test_store_flag(argument: &str) -> Option<String> {
    let name = argument.strip_prefix(TEST_STORE_FLAG)?;
    is_test_store_name(name).then(|| name.to_owned())
}

/// Whether an argument names a test hook, whatever its value: a smoke flag
/// alone or with `=`, and every `--update-check-*` flag. Such a launch is
/// in test mode.
#[must_use]
pub fn is_test_hook_argument(argument: &str) -> bool {
    [
        "--smoke-test",
        "--document-smoke-test",
        "--sort-smoke",
        "--sheet-smoke",
    ]
    .iter()
    .any(|name| {
        argument
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('='))
    }) || argument.starts_with("--update-check-")
}

/// Where a launch keeps the update values (the setting, the time of the
/// last check, the dismissed version).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateValues {
    /// The reader's own settings, `HKCU\Software\LeanRows`.
    UserSettings,
    /// The test store named by `--update-check-store`.
    TestStore,
    /// Nowhere: they start off and are forgotten on exit.
    Memory,
}

/// What a launch may do with the update check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LaunchRules {
    /// A check may run at all.
    pub may_check: bool,
    /// Where the values are kept.
    pub values: UpdateValues,
}

/// A launch is in test mode when it is a smoke test or has any test hook
/// (`test_hook` covers every `--update-check-*` argument, read or not). In
/// test mode the update values are never read from or written to the
/// reader's own settings: they come from and go to the test store when one
/// is given, and stay in memory otherwise. A check runs in test mode only
/// when `--update-check-url` names a test server on 127.0.0.1, and never in
/// a smoke test, so a test never reaches GitHub or moves the reader's saved
/// check time.
#[must_use]
#[allow(
    clippy::fn_params_excessive_bools,
    reason = "the same four facts, in the same order, as LeanDoc's RulesForLaunch"
)]
pub fn rules_for_launch(
    smoke_test: bool,
    test_hook: bool,
    test_address: bool,
    test_store: bool,
) -> LaunchRules {
    let test_mode = smoke_test || test_hook || test_address || test_store;
    LaunchRules {
        may_check: !smoke_test && (!test_mode || test_address),
        values: if !test_mode {
            UpdateValues::UserSettings
        } else if test_store {
            UpdateValues::TestStore
        } else {
            UpdateValues::Memory
        },
    }
}

/// The update values as a store holds them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct StoredValues {
    /// The check is on (`UpdateCheck` = 1).
    pub enabled: bool,
    /// When the last check started (`UpdateCheckLast`), or 0.
    pub last_check: i64,
    /// The version the reader dismissed (`UpdateDismissed`).
    pub dismissed: Option<Version>,
}

/// Where the values live. Each value is written alone, when it changes, so
/// a process never writes its older copy of another value over a newer
/// one saved by another `LeanRows` process.
pub trait Store {
    /// The stored values; `None` when the store is missing or cannot be
    /// read, which reads as off.
    fn read(&mut self) -> Option<StoredValues>;
    /// Saves the choice; false when it was not saved.
    fn write_enabled(&mut self, enabled: bool) -> bool;
    /// Saves the time a check started; false when it was not saved.
    fn write_last_check(&mut self, seconds: i64) -> bool;
    /// Saves the dismissed version; false when it was not saved.
    fn write_dismissed(&mut self, version: Version) -> bool;
}

/// The update check of one process: the choice, the time, the version
/// found and dismissed, and the rules of the launch. The shell feeds it
/// what happens and does what it answers.
#[derive(Debug)]
pub struct Session {
    rules: LaunchRules,
    available: bool,
    current: Option<Version>,
    values: StoredValues,
    found: Option<Version>,
    page_shown: bool,
    started: bool,
    generation: u32,
    started_generation: u32,
}

impl Session {
    /// Reads the values where this launch keeps them. A Store install
    /// (`available` false) and a launch that keeps them in memory read none.
    pub fn new(
        rules: LaunchRules,
        available: bool,
        current: Option<Version>,
        store: &mut impl Store,
    ) -> Self {
        let mut session = Self {
            rules,
            available,
            current,
            values: StoredValues::default(),
            found: None,
            page_shown: false,
            started: false,
            generation: 0,
            started_generation: 0,
        };
        session.reread(store);
        session
    }

    fn uses_store(&self) -> bool {
        self.available && self.rules.values != UpdateValues::Memory
    }

    /// The store again: missing or unreadable reads as off.
    fn reread(&mut self, store: &mut impl Store) {
        if self.uses_store() {
            let dismissed = self.values.dismissed;
            self.values = store.read().unwrap_or_default();
            self.values.dismissed = self.values.dismissed.or(dismissed);
        }
    }

    /// Whether the settings offer the check: not in a Store install.
    #[must_use]
    pub fn available(&self) -> bool {
        self.available
    }

    /// The choice the settings show.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.available && self.values.enabled
    }

    /// The first table or screen is shown: a check may start now.
    pub fn page_shown(&mut self, now: i64, store: &mut impl Store) -> Option<u32> {
        self.page_shown = true;
        self.maybe_start(now, store)
    }

    /// The reader ticked or unticked the box. When the choice cannot be
    /// saved, the stored one is read back, so the box shows what the next
    /// launch will do. Returns the generation of a check to start, if one is
    /// due now.
    pub fn set_enabled(&mut self, enabled: bool, now: i64, store: &mut impl Store) -> Option<u32> {
        if !self.available {
            return None;
        }
        self.values.enabled = enabled;
        if !enabled {
            // Nothing found earlier is kept or shown, and an answer still
            // on its way is dropped even if the check is turned on again.
            self.found = None;
            self.generation = self.generation.wrapping_add(1);
        }
        let saved = !self.uses_store() || store.write_enabled(enabled);
        if !saved {
            self.reread(store);
        }
        self.maybe_start(now, store)
    }

    /// At most one request a day, only when the check is on, after the first
    /// table or screen is shown, never in a Store install, and in test mode
    /// only against a local test address. Just before deciding, the choice
    /// and the time are read again, so another process that turned the
    /// check off or checked today is heeded. The time is saved before the
    /// request starts, and when it cannot be saved there is no request. A
    /// process checks once at most.
    fn maybe_start(&mut self, now: i64, store: &mut impl Store) -> Option<u32> {
        if !self.rules.may_check
            || !self.available
            || !self.values.enabled
            || !self.page_shown
            || self.started
            || self.current.is_none()
        {
            return None;
        }
        self.reread(store);
        if !self.values.enabled || !check_is_due(now, self.values.last_check) {
            return None;
        }
        self.values.last_check = now;
        if self.uses_store() && !store.write_last_check(now) {
            return None;
        }
        self.started = true;
        self.started_generation = self.generation;
        Some(self.generation)
    }

    /// The answer to the request started with `generation`, or `None` when
    /// there was none (offline, an error status, too large). Returns the
    /// version to show, if any.
    pub fn finished(&mut self, body: Option<&[u8]>, generation: u32) -> Option<Version> {
        let found = body
            .zip(self.current)
            .and_then(|(body, current)| newer_release(body, current));
        if found.is_some()
            && generation == self.started_generation
            && keeps_answer(self.values.enabled, generation, self.generation)
        {
            self.found = found;
        }
        self.notice()
    }

    /// The version the notice shows, if one does.
    #[must_use]
    pub fn notice(&self) -> Option<Version> {
        shows_notice(self.enabled(), self.found, self.values.dismissed)
            .then_some(self.found)
            .flatten()
    }

    /// The release page for `asked`, only when it is the version this
    /// launch found.
    #[must_use]
    pub fn release_page(&self, asked: Version) -> Option<String> {
        (self.notice() == Some(asked)).then(|| release_url(asked))
    }

    /// The reader dismissed the notice: that version is hidden for good.
    pub fn dismiss(&mut self, store: &mut impl Store) {
        if let Some(found) = self.notice() {
            self.values.dismissed = Some(found);
            self.found = None;
            if self.uses_store() {
                store.write_dismissed(found);
            }
        }
    }
}

/// A strict reader for the one JSON answer the check reads.
mod json {
    /// The three fields of a release the check needs.
    #[derive(Default)]
    pub(super) struct Release {
        pub(super) draft: Option<bool>,
        pub(super) prerelease: Option<bool>,
        pub(super) tag_name: Option<String>,
    }

    const MAXIMUM_DEPTH: usize = 16;

    /// The fields of a JSON object document, or `None` for anything that is
    /// not exactly one JSON object.
    pub(super) fn release_fields(text: &str) -> Option<Release> {
        let mut parser = Parser {
            bytes: text.as_bytes(),
            at: 0,
        };
        parser.space();
        if parser.peek() != Some(b'{') {
            return None;
        }
        let mut release = Release::default();
        parser.object(0, Some(&mut release))?;
        parser.space();
        (parser.at == parser.bytes.len()).then_some(release)
    }

    enum Value {
        Bool(bool),
        Text(String),
        Other,
    }

    struct Parser<'a> {
        bytes: &'a [u8],
        at: usize,
    }

    impl Parser<'_> {
        fn peek(&self) -> Option<u8> {
            self.bytes.get(self.at).copied()
        }

        fn space(&mut self) {
            while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.at += 1;
            }
        }

        fn eat(&mut self, byte: u8) -> Option<()> {
            self.space();
            (self.peek() == Some(byte)).then(|| self.at += 1)
        }

        fn literal(&mut self, word: &[u8]) -> Option<()> {
            let end = self.at.checked_add(word.len())?;
            (self.bytes.get(self.at..end) == Some(word)).then(|| self.at = end)
        }

        fn value(&mut self, depth: usize) -> Option<Value> {
            if depth > MAXIMUM_DEPTH {
                return None;
            }
            self.space();
            match self.peek()? {
                b'{' => self.object(depth + 1, None).map(|()| Value::Other),
                b'[' => self.array(depth + 1).map(|()| Value::Other),
                b'"' => self.string().map(Value::Text),
                b't' => self.literal(b"true").map(|()| Value::Bool(true)),
                b'f' => self.literal(b"false").map(|()| Value::Bool(false)),
                b'n' => self.literal(b"null").map(|()| Value::Other),
                _ => self.number().map(|()| Value::Other),
            }
        }

        fn object(&mut self, depth: usize, mut release: Option<&mut Release>) -> Option<()> {
            self.eat(b'{')?;
            if self.eat(b'}').is_some() {
                return Some(());
            }
            loop {
                self.space();
                let key = self.string()?;
                self.eat(b':')?;
                let value = self.value(depth)?;
                if let Some(release) = release.as_deref_mut() {
                    match (key.as_str(), value) {
                        ("draft", Value::Bool(flag)) => release.draft = Some(flag),
                        ("prerelease", Value::Bool(flag)) => release.prerelease = Some(flag),
                        ("tag_name", Value::Text(tag)) => release.tag_name = Some(tag),
                        ("draft" | "prerelease", _) => release.draft = Some(true),
                        ("tag_name", _) => release.tag_name = None,
                        _ => {}
                    }
                }
                if self.eat(b',').is_none() {
                    return self.eat(b'}');
                }
            }
        }

        fn array(&mut self, depth: usize) -> Option<()> {
            self.eat(b'[')?;
            if self.eat(b']').is_some() {
                return Some(());
            }
            loop {
                self.value(depth)?;
                if self.eat(b',').is_none() {
                    return self.eat(b']');
                }
            }
        }

        fn number(&mut self) -> Option<()> {
            let start = self.at;
            if self.peek() == Some(b'-') {
                self.at += 1;
            }
            let digits = |parser: &mut Self| {
                let from = parser.at;
                while parser.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    parser.at += 1;
                }
                parser.at - from
            };
            let whole = self.at;
            let count = digits(self);
            if count == 0 || (count > 1 && self.bytes[whole] == b'0') {
                return None;
            }
            if self.peek() == Some(b'.') {
                self.at += 1;
                if digits(self) == 0 {
                    return None;
                }
            }
            if matches!(self.peek(), Some(b'e' | b'E')) {
                self.at += 1;
                if matches!(self.peek(), Some(b'+' | b'-')) {
                    self.at += 1;
                }
                if digits(self) == 0 {
                    return None;
                }
            }
            (self.at > start).then_some(())
        }

        fn hex(&mut self) -> Option<u32> {
            let end = self.at.checked_add(4)?;
            let digits = std::str::from_utf8(self.bytes.get(self.at..end)?).ok()?;
            if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            self.at = end;
            u32::from_str_radix(digits, 16).ok()
        }

        fn string(&mut self) -> Option<String> {
            if self.peek() != Some(b'"') {
                return None;
            }
            self.at += 1;
            let mut text = String::new();
            loop {
                let byte = self.peek()?;
                self.at += 1;
                match byte {
                    b'"' => return Some(text),
                    b'\\' => {
                        let escape = self.peek()?;
                        self.at += 1;
                        let character = match escape {
                            b'"' => '"',
                            b'\\' => '\\',
                            b'/' => '/',
                            b'b' => '\u{8}',
                            b'f' => '\u{c}',
                            b'n' => '\n',
                            b'r' => '\r',
                            b't' => '\t',
                            b'u' => self.escaped_character()?,
                            _ => return None,
                        };
                        text.push(character);
                    }
                    0..=0x1f => return None,
                    _ => {
                        // The text is UTF-8 already: copy the whole character.
                        let start = self.at - 1;
                        let mut end = self.at;
                        while self.bytes.get(end).is_some_and(|byte| byte & 0xc0 == 0x80) {
                            end += 1;
                        }
                        text.push_str(std::str::from_utf8(&self.bytes[start..end]).ok()?);
                        self.at = end;
                    }
                }
            }
        }

        fn escaped_character(&mut self) -> Option<char> {
            let first = self.hex()?;
            if (0xd800..0xdc00).contains(&first) {
                self.literal(b"\\u")?;
                let second = self.hex()?;
                if !(0xdc00..0xe000).contains(&second) {
                    return None;
                }
                char::from_u32(0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00))
            } else {
                char::from_u32(first)
            }
        }
    }
}
