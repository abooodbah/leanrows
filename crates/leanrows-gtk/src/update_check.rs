//! The optional update check's Linux rules, kept free of GTK so they are
//! tested on every target: the test hooks, where a launch may send its one
//! request, the request's bytes, reading the answer, and the update values
//! in `settings.ini`. The decisions themselves are the shared
//! `leanrows_shell::update::Session`; `app_update` makes the request with
//! GIO and shows the notice.

use leanrows_shell::update::{
    self, LaunchRules, LocalEndpoint, StoredValues, UpdateValues, Version, parse_test_now_flag,
    parse_test_store_flag, parse_test_url_flag, parse_version, rules_for_launch,
};

use std::path::{Path, PathBuf};

use crate::settings_file::{SETTINGS_FILE, SETTINGS_FOLDER, group_value, is_key_file, set_keys};

/// The group of `settings.ini` that holds the update values, with
/// `LeanDoc`'s key names: `Check`, `LastCheck` and `Dismissed`.
pub const UPDATES_GROUP: &str = "Updates";

/// The folder under the user's configuration folder that holds the test
/// stores, `NAME.ini` for `--update-check-store=NAME`. It is never the
/// reader's own `leanrows` folder.
pub const TEST_STORE_FOLDER: &str = "leanrows-tests";

/// The most header bytes read before the answer is dropped.
pub const MAXIMUM_HEADER_BYTES: usize = 16 * 1024;

/// The most bytes read from the connection: the headers, the largest body
/// the check reads, and room for chunk lines. Reading stops there and the
/// answer is dropped.
pub const READ_LIMIT: usize = MAXIMUM_HEADER_BYTES + update::MAXIMUM_RESPONSE_BYTES + 64 * 1024;

/// A test hook the shell cannot read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HookError;

/// The update check's test hooks on one command line.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct UpdateHooks {
    /// `--update-check-url=http://127.0.0.1:PORT/PATH`.
    pub url: Option<LocalEndpoint>,
    /// `--update-check-now=SECONDS`.
    pub now: Option<i64>,
    /// `--update-check-store=NAME`.
    pub store: Option<String>,
    /// Any `--update-check-*` argument was given.
    pub given: bool,
}

impl UpdateHooks {
    /// Reads one `--update-check-*` argument.
    ///
    /// # Errors
    /// Returns [`HookError`] for a hook the shell cannot read: an address other
    /// than `http://127.0.0.1:PORT/PATH`, a clock that is not 1 to 12
    /// digits, a store name outside `A-Z a-z 0-9 . _ -`, or an unknown
    /// `--update-check-*` flag. The launch then stops before any window.
    pub fn read(&mut self, argument: &str) -> Result<(), HookError> {
        self.given = true;
        if argument.starts_with(update::TEST_URL_FLAG) {
            self.url = Some(parse_test_url_flag(argument).ok_or(HookError)?);
        } else if argument.starts_with(update::TEST_NOW_FLAG) {
            self.now = Some(parse_test_now_flag(argument).ok_or(HookError)?);
        } else if argument.starts_with(update::TEST_STORE_FLAG) {
            self.store = Some(parse_test_store_flag(argument).ok_or(HookError)?);
        } else {
            return Err(HookError);
        }
        Ok(())
    }
}

/// Where the one request goes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Endpoint {
    /// `https://api.github.com/repos/abooodbah/leanrows/releases/latest`.
    GitHub,
    /// A test server on 127.0.0.1, over plain HTTP.
    Local(LocalEndpoint),
}

/// What a launch may do: the shared rules, and where a check would go.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LaunchPlan {
    pub rules: LaunchRules,
    /// `None` when this launch never checks.
    pub endpoint: Option<Endpoint>,
}

/// The plan for a launch. `smoke_test` is a smoke or measure launch, which
/// never checks; `test_mode` is any other test launch (`--tabs-test` and
/// the like), which checks only against a test address. The shared rules
/// let a launch check without a test address only when it has no test mode
/// and no hook at all, so that is the only launch that asks GitHub.
#[must_use]
pub fn launch_plan(smoke_test: bool, test_mode: bool, hooks: &UpdateHooks) -> LaunchPlan {
    let rules = rules_for_launch(
        smoke_test,
        test_mode || hooks.given,
        hooks.url.is_some(),
        hooks.store.is_some(),
    );
    let endpoint = match (&hooks.url, rules.may_check) {
        (Some(url), true) => Some(Endpoint::Local(url.clone())),
        (None, true) => Some(Endpoint::GitHub),
        _ => None,
    };
    LaunchPlan { rules, endpoint }
}

/// How to reach an endpoint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Connection {
    /// The host to connect to.
    pub host: String,
    pub port: u16,
    /// TLS, with the host's certificate checked: on for GitHub, off for
    /// the plain HTTP test server.
    pub tls: bool,
    /// Whether the system's proxy settings apply: for GitHub, as `WinHTTP`
    /// uses Windows' own; never for 127.0.0.1.
    pub proxy: bool,
    /// The `Host` header.
    pub host_header: String,
    /// The path asked for.
    pub path: String,
}

impl Connection {
    /// The address GIO connects to. Its scheme is what the proxy lookup
    /// sees: `https` for GitHub, so the desktop's HTTPS proxy applies, and
    /// `http` for the test server, which never uses a proxy.
    #[must_use]
    pub fn uri(&self) -> String {
        let scheme = if self.tls { "https" } else { "http" };
        format!("{scheme}://{}:{}", self.host, self.port)
    }
}

impl Endpoint {
    #[must_use]
    pub fn connection(&self) -> Connection {
        match self {
            Self::GitHub => Connection {
                host: update::HOST.to_owned(),
                port: 443,
                tls: true,
                proxy: true,
                host_header: update::HOST.to_owned(),
                path: update::PATH.to_owned(),
            },
            Self::Local(local) => Connection {
                host: String::from("127.0.0.1"),
                port: local.port,
                tls: false,
                proxy: false,
                host_header: format!("127.0.0.1:{}", local.port),
                path: local.path.clone(),
            },
        }
    }
}

/// The request: one GET with the fixed `User-Agent` and `Accept`, and
/// `Connection: close` so the server ends the answer by closing.
#[must_use]
pub fn request_text(connection: &Connection) -> String {
    format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: {}\r\nConnection: close\r\n\r\n",
        connection.path,
        connection.host_header,
        update::USER_AGENT,
        update::ACCEPT
    )
}

/// The body of `answer`, everything read from the connection until it
/// closed, or `None` unless it is a whole `200` answer whose body is at
/// most `MAXIMUM_RESPONSE_BYTES`. A redirect is not followed: it is not a
/// `200`. The body may be sent with a `Content-Length`, in chunks, or until
/// the connection closes.
#[must_use]
pub fn answer_body(answer: &[u8]) -> Option<Vec<u8>> {
    let end = find(answer, b"\r\n\r\n").filter(|end| *end <= MAXIMUM_HEADER_BYTES)?;
    let head = std::str::from_utf8(&answer[..end]).ok()?;
    let rest = &answer[end + 4..];
    let mut lines = head.split("\r\n");
    let status = lines.next()?;
    let mut parts = status.split(' ');
    let (protocol, code) = (parts.next()?, parts.next()?);
    if !matches!(protocol, "HTTP/1.1" | "HTTP/1.0") || code != "200" {
        return None;
    }
    let mut length = None;
    let mut chunks = false;
    for line in lines {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            let parsed: usize = value.parse().ok()?;
            if length.is_some_and(|known| known != parsed) {
                return None;
            }
            length = Some(parsed);
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            if !value.eq_ignore_ascii_case("chunked") {
                return None;
            }
            chunks = true;
        }
    }
    let body = if chunks {
        dechunk(rest)?
    } else if let Some(length) = length {
        (rest.len() == length).then(|| rest.to_vec())?
    } else {
        rest.to_vec()
    };
    (body.len() <= update::MAXIMUM_RESPONSE_BYTES).then_some(body)
}

/// A chunked body, whole up to its last, empty chunk.
fn dechunk(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let line_end = find(rest, b"\r\n")?;
        let line = std::str::from_utf8(&rest[..line_end]).ok()?;
        let size = line.split(';').next()?.trim();
        if size.is_empty() || size.len() > 8 {
            return None;
        }
        let size = usize::from_str_radix(size, 16).ok()?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Some(body);
        }
        if rest.len() < size + 2 || &rest[size..size + 2] != b"\r\n" {
            return None;
        }
        body.extend_from_slice(&rest[..size]);
        if body.len() > update::MAXIMUM_RESPONSE_BYTES {
            return None;
        }
        rest = &rest[size + 2..];
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// The file that holds the update values under the user's configuration
/// folder `config`: the reader's own `settings.ini`, the test store
/// `leanrows-tests/NAME.ini`, or none for values kept in memory.
#[must_use]
pub fn store_path(values: UpdateValues, store: Option<&str>, config: &Path) -> Option<PathBuf> {
    match (values, store) {
        (UpdateValues::UserSettings, _) => Some(config.join(SETTINGS_FOLDER).join(SETTINGS_FILE)),
        (UpdateValues::TestStore, Some(name)) => {
            Some(config.join(TEST_STORE_FOLDER).join(format!("{name}.ini")))
        }
        (UpdateValues::TestStore | UpdateValues::Memory, _) => None,
    }
}

/// The update values in a settings file, or `None` when it is not a file
/// `GKeyFile` reads, which reads as off. `Check` is on only when it says
/// `true`.
#[must_use]
pub fn read_values(text: &str) -> Option<StoredValues> {
    if !is_key_file(text) {
        return None;
    }
    let value = |key| group_value(text, UPDATES_GROUP, key);
    Some(StoredValues {
        enabled: value("Check") == Some("true"),
        last_check: value("LastCheck")
            .and_then(|seconds| seconds.parse().ok())
            .unwrap_or(0),
        dismissed: value("Dismissed").and_then(parse_version),
    })
}

/// One update value to write alone.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateValue {
    Check(bool),
    LastCheck(i64),
    Dismissed(Version),
}

/// `existing` with one update value written into its `Updates` group and
/// every other line kept, or `None` when `existing` is not a key file,
/// which is never written over.
#[must_use]
pub fn write_value(existing: &str, value: UpdateValue) -> Option<String> {
    if !is_key_file(existing) {
        return None;
    }
    let (key, text) = match value {
        UpdateValue::Check(on) => ("Check", on.to_string()),
        UpdateValue::LastCheck(seconds) => ("LastCheck", seconds.to_string()),
        UpdateValue::Dismissed(version) => ("Dismissed", version.to_string()),
    };
    Some(set_keys(existing, UPDATES_GROUP, &[(key, text)]))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use leanrows_shell::update::{LocalEndpoint, StoredValues, UpdateValues, Version};

    use crate::settings_file::is_key_file;

    use super::{
        Endpoint, HookError, MAXIMUM_HEADER_BYTES, UpdateHooks, UpdateValue, answer_body,
        launch_plan, read_values, request_text, store_path, write_value,
    };

    fn hooks(arguments: &[&str]) -> Result<UpdateHooks, HookError> {
        let mut hooks = UpdateHooks::default();
        for argument in arguments {
            hooks.read(argument)?;
        }
        Ok(hooks)
    }

    fn local(port: u16) -> LocalEndpoint {
        LocalEndpoint {
            port,
            path: String::from("/latest"),
        }
    }

    #[test]
    fn the_hooks_are_read_and_a_hook_that_cannot_be_read_is_an_error() {
        assert_eq!(
            hooks(&[
                "--update-check-url=http://127.0.0.1:8080/latest",
                "--update-check-now=1764547200",
                "--update-check-store=qa-1",
            ]),
            Ok(UpdateHooks {
                url: Some(local(8080)),
                now: Some(1_764_547_200),
                store: Some(String::from("qa-1")),
                given: true,
            })
        );
        for bad in [
            "--update-check-url=https://api.github.com/repos/abooodbah/leanrows/releases/latest",
            "--update-check-url=http://localhost:80/x",
            "--update-check-now=soon",
            "--update-check-now=1234567890123",
            "--update-check-store=../settings",
            "--update-check-store=",
            "--update-check-later",
        ] {
            assert_eq!(hooks(&[bad]), Err(HookError), "{bad}");
        }
    }

    #[test]
    fn only_a_launch_without_test_mode_or_hooks_may_ask_github() {
        let none = UpdateHooks::default();
        let plan = launch_plan(false, false, &none);
        assert_eq!(plan.endpoint, Some(Endpoint::GitHub));
        assert_eq!(plan.rules.values, UpdateValues::UserSettings);
        // A smoke or measure launch never checks.
        assert_eq!(launch_plan(true, false, &none).endpoint, None);
        // Any other test launch keeps its values in memory and does not
        // check without a test address.
        let tabs = launch_plan(false, true, &none);
        assert_eq!(tabs.endpoint, None);
        assert_eq!(tabs.rules.values, UpdateValues::Memory);
        // A clock or store hook alone: test mode, no check.
        for arguments in [
            &["--update-check-now=5"][..],
            &["--update-check-store=qa"][..],
        ] {
            let plan = launch_plan(false, false, &hooks(arguments).unwrap_or_default());
            assert_eq!(plan.endpoint, None, "{arguments:?}");
            assert_ne!(
                plan.rules.values,
                UpdateValues::UserSettings,
                "{arguments:?}"
            );
        }
        // A test address: that address and nothing else, also in a test
        // launch, but never in a smoke test.
        let address = hooks(&[
            "--update-check-url=http://127.0.0.1:9/latest",
            "--update-check-store=qa",
        ])
        .unwrap_or_default();
        for test_mode in [false, true] {
            let plan = launch_plan(false, test_mode, &address);
            assert_eq!(plan.endpoint, Some(Endpoint::Local(local(9))));
            assert_eq!(plan.rules.values, UpdateValues::TestStore);
        }
        assert_eq!(launch_plan(true, false, &address).endpoint, None);
    }

    #[test]
    fn github_is_asked_over_tls_and_the_test_server_over_plain_http_without_a_proxy() {
        let github = Endpoint::GitHub.connection();
        assert_eq!(
            (github.host.as_str(), github.port, github.tls, github.proxy),
            ("api.github.com", 443, true, true)
        );
        let test = Endpoint::Local(local(8123)).connection();
        assert_eq!(
            (test.host.as_str(), test.port, test.tls, test.proxy),
            ("127.0.0.1", 8123, false, false)
        );
        assert_eq!(github.uri(), "https://api.github.com:443");
        assert_eq!(test.uri(), "http://127.0.0.1:8123");
        assert_eq!(
            request_text(&github),
            "GET /repos/abooodbah/leanrows/releases/latest HTTP/1.1\r\nHost: api.github.com\r\nUser-Agent: LeanRows-update-check\r\nAccept: application/vnd.github+json\r\nConnection: close\r\n\r\n"
        );
        assert_eq!(
            request_text(&test),
            "GET /latest HTTP/1.1\r\nHost: 127.0.0.1:8123\r\nUser-Agent: LeanRows-update-check\r\nAccept: application/vnd.github+json\r\nConnection: close\r\n\r\n"
        );
    }

    fn with_length(status: &str, body: &[u8]) -> Vec<u8> {
        let mut answer = format!(
            "{status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        answer.extend_from_slice(body);
        answer
    }

    #[test]
    fn only_a_whole_200_answer_gives_its_body() {
        let body = b"{\"tag_name\":\"v9.0.0\"}";
        assert_eq!(
            answer_body(&with_length("HTTP/1.1 200 OK", body)),
            Some(body.to_vec())
        );
        assert_eq!(
            answer_body(&with_length("HTTP/1.0 200 OK", body)),
            Some(body.to_vec())
        );
        for status in [
            "HTTP/1.1 301 Moved Permanently",
            "HTTP/1.1 304 Not Modified",
            "HTTP/1.1 403 Forbidden",
            "HTTP/1.1 429 Too Many Requests",
            "HTTP/1.1 2000 OK",
            "HTTP/2 200 OK",
            "ICY 200 OK",
        ] {
            assert_eq!(answer_body(&with_length(status, body)), None, "{status}");
        }
        // Short, or longer than its length.
        let mut short = with_length("HTTP/1.1 200 OK", body);
        short.pop();
        assert_eq!(answer_body(&short), None);
        let mut long = with_length("HTTP/1.1 200 OK", body);
        long.push(b' ');
        assert_eq!(answer_body(&long), None);
        // Two lengths that differ, an unknown transfer encoding, no blank
        // line after the headers, a header line without a colon.
        assert_eq!(
            answer_body(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\n{}"),
            None
        );
        assert_eq!(
            answer_body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: gzip\r\n\r\n{}"),
            None
        );
        assert_eq!(
            answer_body(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n{}"),
            None
        );
        assert_eq!(answer_body(b"HTTP/1.1 200 OK\r\nbroken\r\n\r\n{}"), None);
        // No length: the body is everything until the connection closed.
        assert_eq!(
            answer_body(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{}"),
            Some(b"{}".to_vec())
        );
    }

    #[test]
    fn the_body_limit_is_one_mebibyte_and_the_header_limit_sixteen_kibibytes() {
        let limit = leanrows_shell::update::MAXIMUM_RESPONSE_BYTES;
        let at = vec![b' '; limit];
        assert_eq!(
            answer_body(&with_length("HTTP/1.1 200 OK", &at)).map(|b| b.len()),
            Some(limit)
        );
        let over = vec![b' '; limit + 1];
        assert_eq!(answer_body(&with_length("HTTP/1.1 200 OK", &over)), None);
        let mut to_close = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
        to_close.extend_from_slice(&over);
        assert_eq!(answer_body(&to_close), None);

        // The blank line after the headers must end within 16 KiB.
        let padding = |extra: usize| {
            let filler = MAXIMUM_HEADER_BYTES - "HTTP/1.1 200 OK\r\nX: ".len() + extra;
            format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n{{}}", "a".repeat(filler)).into_bytes()
        };
        assert_eq!(answer_body(&padding(0)), Some(b"{}".to_vec()));
        assert_eq!(answer_body(&padding(1)), None);
    }

    fn chunked(sizes: &[usize], body: &[u8]) -> Vec<u8> {
        let mut answer = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: Chunked\r\n\r\n".to_vec();
        let mut rest = body;
        for size in sizes {
            let (chunk, after) = rest.split_at(*size);
            answer.extend_from_slice(format!("{size:x};name=value\r\n").as_bytes());
            answer.extend_from_slice(chunk);
            answer.extend_from_slice(b"\r\n");
            rest = after;
        }
        answer.extend_from_slice(b"0\r\n\r\n");
        answer
    }

    #[test]
    fn a_chunked_body_is_joined_and_a_broken_one_is_dropped() {
        let body = b"{\"tag_name\":\"v9.0.0\",\"draft\":false}";
        assert_eq!(
            answer_body(&chunked(&[7, 7, 21], body)),
            Some(body.to_vec())
        );
        assert_eq!(answer_body(&chunked(&[], b"")), Some(Vec::new()));
        // No last chunk, a chunk without its line end, a size that is not
        // hexadecimal, an empty size line.
        let mut open = chunked(&[7, 28], body);
        open.truncate(open.len() - 5);
        assert_eq!(answer_body(&open), None);
        assert_eq!(
            answer_body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\n{}X0\r\n\r\n"),
            None
        );
        assert_eq!(
            answer_body(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n{}\r\n0\r\n\r\n"
            ),
            None
        );
        assert_eq!(
            answer_body(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\r\n"),
            None
        );
        // Chunks that add up to more than the limit.
        let limit = leanrows_shell::update::MAXIMUM_RESPONSE_BYTES;
        let big = vec![b' '; limit + 1];
        assert_eq!(answer_body(&chunked(&[limit, 1], &big)), None);
        let fits = vec![b' '; limit];
        assert_eq!(
            answer_body(&chunked(&[limit - 1, 1], &fits)).map(|b| b.len()),
            Some(limit)
        );
    }

    #[test]
    fn the_values_are_read_from_the_updates_group() {
        assert_eq!(read_values(""), Some(StoredValues::default()));
        assert_eq!(
            read_values(
                "[Reader]\nCheck=true\n[Updates]\nCheck = true\nLastCheck=1764547200\nDismissed=0.10.2\n"
            ),
            Some(StoredValues {
                enabled: true,
                last_check: 1_764_547_200,
                dismissed: Some(Version {
                    major: 0,
                    minor: 10,
                    patch: 2
                }),
            })
        );
        // Anything but `true` is off; a bad time is 0; a bad version none.
        assert_eq!(
            read_values("[Updates]\nCheck=1\nLastCheck=soon\nDismissed=v1\n"),
            Some(StoredValues::default())
        );
        // A file GKeyFile does not read reads as off.
        assert_eq!(read_values("Check=true\n[Updates]\nCheck=true\n"), None);
        assert_eq!(read_values("[Updates]\nCheck=true\nnot a key\n"), None);
        assert_eq!(read_values("[Updates\nCheck=true\n"), None);
        // Only the Updates group's own key counts.
        assert_eq!(
            read_values("[Reader]\nCheck=true\nLastCheck=99\n[Updates]\nCheck=false\n"),
            Some(StoredValues::default())
        );
    }

    #[test]
    fn a_key_file_has_named_groups_and_keys_inside_them() {
        assert!(is_key_file(""));
        assert!(is_key_file(
            "# a comment\n\n[Updates]\n  # indented\nCheck=true\n"
        ));
        for broken in [
            "Check=true\n",
            "[]\nCheck=true\n",
            "[Up]dates]\nCheck=true\n",
            "[Updates]\n=true\n",
            "[Updates]\nCheck\n",
        ] {
            assert!(!is_key_file(broken), "{broken:?}");
        }
    }

    #[test]
    fn the_values_live_in_the_settings_file_a_test_store_or_nowhere() {
        let config = Path::new("/home/reader/.config");
        assert_eq!(
            store_path(UpdateValues::UserSettings, None, config),
            Some(PathBuf::from("/home/reader/.config/leanrows/settings.ini"))
        );
        assert_eq!(
            store_path(UpdateValues::TestStore, Some("qa-1"), config),
            Some(PathBuf::from(
                "/home/reader/.config/leanrows-tests/qa-1.ini"
            ))
        );
        assert_eq!(store_path(UpdateValues::Memory, Some("qa-1"), config), None);
        assert_eq!(store_path(UpdateValues::TestStore, None, config), None);
    }

    #[test]
    fn each_value_is_written_alone_and_a_file_that_is_not_a_key_file_is_not_written() {
        let existing = "# kept\n[Reader]\nTheme=dusk\n\n[Updates]\nCheck=false\nLastCheck=12\n";
        assert_eq!(
            write_value(existing, UpdateValue::Check(true)).as_deref(),
            Some("# kept\n[Reader]\nTheme=dusk\n\n[Updates]\nCheck=true\nLastCheck=12\n")
        );
        assert_eq!(
            write_value(existing, UpdateValue::LastCheck(1_764_547_200)).as_deref(),
            Some("# kept\n[Reader]\nTheme=dusk\n\n[Updates]\nCheck=false\nLastCheck=1764547200\n")
        );
        let version = Version {
            major: 0,
            minor: 9,
            patch: 1,
        };
        assert_eq!(
            write_value("[Reader]\nTheme=dusk\n", UpdateValue::Dismissed(version)).as_deref(),
            Some("[Reader]\nTheme=dusk\n\n[Updates]\nDismissed=0.9.1\n")
        );
        assert_eq!(
            write_value("", UpdateValue::Check(false)).as_deref(),
            Some("[Updates]\nCheck=false\n")
        );
        assert_eq!(
            write_value("not a key file\n", UpdateValue::Check(true)),
            None
        );
    }
}
