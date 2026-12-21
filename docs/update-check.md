# Update check

LeanRows can check once a day whether a newer release exists. The check is
off unless the reader turns it on, and a Microsoft Store install has no check
at all. This page describes what the check does, what it sends, when, and how
it is tested. The design is LeanDoc's; the differences are listed at the end.

## What the reader sees

- Settings show the version as "LeanRows X.Y.Z" at the foot of the panel,
  from the build's version: `CARGO_PKG_VERSION`, the workspace version in
  `Cargo.toml`, which `crates/leanrows-app/build_support.rs` also writes into
  the executable's version resource. There is no second hand-kept version.
  The line is there in every install, the Store one included.
- Settings have an Updates group with one tick box, "Check for a new version
  once a day", unticked by default, and a note: "LeanRows asks GitHub
  (api.github.com) for the number of its latest release. GitHub sees your IP
  address. Off unless you turn it on." The group is not there in a Store
  install.
- When the check finds a newer release, a quiet line under the toolbar says
  "Version X is available." with a button, "Open the release page", and a
  "Dismiss" button. The line takes no focus and is announced once as a
  polite live region. Nothing is downloaded or installed.
- A copy installed by winget, Scoop or Chocolatey shows the command that
  updates it instead of the button, when the source is certain (see below),
  as "To update, run:" and the command, which can be selected and copied,
  with the note "The package manager may not have the new version yet." under
  it: the line follows GitHub, and a package manager can get a release later
  (Chocolatey only once its moderators approve it). Otherwise it shows the
  button.
- Dismissing hides that version for good; a later version shows again.
- Turning the check off hides the line. A check still in flight when the
  reader turns it off shows nothing and keeps nothing, even if the reader
  turns it on again before the answer arrives.
- Being offline, rate limited, or given an answer that is not a newer
  release shows nothing and never blocks the window.

All strings exist in English, Simplified Chinese, Japanese and Russian, in
LeanDoc's wording (`crates/leanrows-win32/src/localization/`).

## When the request is made

- Only when the setting is on: `UpdateCheck` = 1 (a DWORD) under
  `HKCU\Software\LeanRows`, beside the theme, the zoom and the language.
- After the first table or screen is shown: the first rows of the first
  file, an empty file or a file that failed to open, or the welcome screen
  of a launch without a file. The window posts itself a message and paints
  before it decides. Ticking the box later checks at once if a check is due.
- At most once a day: the window saves the time a check starts
  (`UpdateCheckLast`, a QWORD, seconds since 1970) before it sends the
  request, and starts another only 24 hours later. When the time cannot be
  saved, there is no request, since otherwise every launch would make one. A
  clock set back by more than a day makes a check due again, so a wrong date
  cannot stop the check for good.
- Each process checks at most once: a LeanRows left open for days does not
  check again until it is started again. That stays within "at most once a
  day".
- Just before a check, the window reads the setting and the time again from
  the registry, so a check another LeanRows process made, or a setting it
  turned off, counts. A missing value reads as off.
- Never in a smoke test, and never in a Store install.
- Never in test mode (below) unless `--update-check-url` points the launch
  at a test server on 127.0.0.1.

The rules are `Session`, `check_is_due` and `rules_for_launch` in
`crates/leanrows-win32/src/update.rs`.

## Where the values are saved

Each value is written alone when it changes: the setting when the reader
ticks or unticks the box, the time when a check starts, the version when
the reader dismisses it (`UpdateDismissed`, a string). The theme, zoom and
language are written alone too, so no save writes an older copy of a value
another LeanRows process changed. When the setting cannot be saved, the
window reads the stored setting back and the box shows it, so the box shows
what the next launch will do.

## Test mode

A launch is in test mode when it is a smoke test (`--smoke-test`,
`--document-smoke-test`, `--sort-smoke`) or has any `--update-check-*`
argument. An `--update-check-*` argument LeanRows cannot read is a usage
error: the launch stops before any window, so a mistyped hook never reaches
the reader's values or GitHub. In test mode:

- the update values are never read from or written to the reader's own
  settings. They come from and go to the test store named by
  `--update-check-store`, or stay in memory, starting with the check off,
  when no store is given;
- a check runs only when `--update-check-url` names
  `http://127.0.0.1:PORT/PATH`; a smoke test never checks.

Every test launch that is not a smoke test passes a test store: the shell
smoke's single-window check, the language check, the idle-memory
measurement, the network observation, the benchmark (for builds that have
the check) and `tests/qa/Test-LeanRowsUpdateCheck.ps1`. So a test never
reaches GitHub and never changes a reader's saved check time or dismissed
version, even on the machine of a reader who turned the check on.

## What is sent

One HTTPS request:

```text
GET https://api.github.com/repos/abooodbah/leanrows/releases/latest
User-Agent: LeanRows-update-check
Accept: application/vnd.github+json
```

GitHub requires a User-Agent; this one is fixed and names no version, user,
machine or document. WinHTTP adds `Host` and `Connection`. No cookie is sent
or kept (`WINHTTP_DISABLE_COOKIES`), a redirect is not followed
(`WINHTTP_DISABLE_REDIRECTS`), so a check is one request and never a second,
and the reader's Windows credentials are never offered
(`WINHTTP_OPTION_AUTOLOGON_POLICY` set to
`WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH`). Nothing about the reader or the
files is sent; GitHub sees the IP address the request comes from, as any
server does.

WinHTTP uses the system's proxy settings; where a PAC or WPAD proxy setup is
in use, Windows may fetch the proxy script for that request.

## How the request is made

- WinHTTP, from the `windows` crate the project already uses, on a thread of
  its own. `winhttp.dll` is delay-loaded (`/DELAYLOAD:winhttp.dll` in
  `crates/leanrows-app/build_support.rs`): a launch that does not check
  never loads it, which `tests/qa/Test-LeanRowsUpdateCheck.ps1` checks in
  the executable's import tables and in the running process. No HTTP, TLS or
  async crate was added.
- Before its first WinHTTP call the request loads `winhttp.dll` from System32
  (`LOAD_LIBRARY_SEARCH_SYSTEM32`) and looks up every function it calls, so a
  copy beside the executable is never loaded, and a missing module or
  function means no answer rather than an exception on the request's thread.
- No answer that comes more than 30 seconds after the request started is used
  (`update::TIMEOUT_SECONDS`): WinHTTP's time-outs are set to what is left of
  the 30 seconds before each blocking step. Inside `WinHttpSendRequest`,
  resolving, connecting and sending each get the time left at that point, so
  the request's thread can run past 30 seconds, but no answer is read or used
  after the deadline.
- Only a 200 answer is read, and reading stops once it passes 1 MiB
  (`update::MAXIMUM_RESPONSE_BYTES`); the answer is then dropped.
- The answer passes from the request's thread to the window through a
  mutex-guarded mailbox; the window message (`WM_APP + 6`) carries nothing
  and only says that the mailbox may be full.

## Reading the answer

`update::newer_release` reads the JSON with a small strict reader and
returns a version only when:

- the answer is one JSON object with `"draft": false` and
  `"prerelease": false`;
- `tag_name` is a version of exactly three whole numbers, with or without a
  leading `v` (`v0.10.2`); a pre-release tag such as `v0.10.0-rc.1` is not
  one;
- that version is newer than the running one, compared as numbers part by
  part: 0.10.0 is newer than 0.9.0.

Any other answer, an error status, or no answer shows nothing.

The release page is built from the parsed numbers:
`https://github.com/abooodbah/leanrows/releases/tag/v<major>.<minor>.<patch>`.
No URL from the answer is ever opened, and the button opens the page only
for the version this launch found.

## Install sources

At start-up LeanRows asks only for the package identity. The folders below
are looked at only when a notice is about to show, so a launch never probes
a package manager's folder otherwise.

| Source | How it is told | Shown |
| --- | --- | --- |
| Microsoft Store (MSIX) | The process has a package identity (`GetCurrentPackageFullName` answers 0 or `ERROR_INSUFFICIENT_BUFFER`) | No check at all: no setting, no request, and no update values read or saved; the version line stays |
| winget | The executable, with links resolved, is under `%LOCALAPPDATA%\Microsoft\WinGet\Packages\abooodbah.LeanRows_<source>\` or `%ProgramFiles%\WinGet\Packages\abooodbah.LeanRows_<source>\`, and nowhere else | `winget upgrade abooodbah.LeanRows` |
| Scoop | The executable is under `<root>\apps\leanrows\` for `%SCOOP%` (or `%USERPROFILE%\scoop`), and Scoop's `install.json` sits beside it | `scoop update leanrows` |
| Scoop, global | The same under `%SCOOP_GLOBAL%` (or `%ProgramData%\scoop`) | `scoop update leanrows --global` (Scoop's `-g, --global`, from an administrator prompt) |
| Chocolatey | The executable is under `%ChocolateyInstall%\lib\leanrows\` and `leanrows.nupkg` is there | `choco upgrade leanrows -y` |
| Anything else (the ZIP, `install.ps1`) | | The release page button |

## Test hooks

Three arguments, inert unless given; each puts the launch in test mode:

- `--update-check-url=http://127.0.0.1:PORT/PATH` asks a local address
  instead of GitHub. Any other address is a usage error.
- `--update-check-now=SECONDS` reads the clock as this time.
- `--update-check-store=NAME` keeps the values under
  `HKCU\Software\LeanRows-tests\NAME`, where NAME is 1 to 64 characters from
  `A-Z a-z 0-9 . _ -`, with the same value names as the reader's own.

## How it is tested

No test contacts GitHub.

- `crates/leanrows-win32/tests/update_check.rs` (every system): version
  parsing and comparison, drafts, pre-releases, bad JSON, deep nesting and
  the size limit, the release page, one request a day over three days of
  hourly launches with the clock injected, the notice, late answers, install
  sources (winget only under its two roots, global Scoop apart, Scoop's own
  file) and their commands, the package identity result, the test hooks and
  which arguments are test hooks, test mode, and one process's session
  against an injected store: no check before the first table even when the
  box is ticked earlier, the time saved before the request, one check a
  process, the store read again before deciding, a missing store read as
  off, no check when the time cannot be saved, a choice that cannot be saved
  showing the stored one, a check turned off in flight keeping nothing even
  when turned on again, unticking forgetting the version found, dismissing,
  a Store install reading and writing nothing, and a smoke test never
  checking.
- `crates/leanrows-win32/tests/localization.rs`: the strings, word for word,
  in the three languages.
- `crates/leanrows-app/src/main.rs`: the hooks are parsed, and one LeanRows
  cannot read is a usage error on stderr.
- The native shell smoke (`--smoke-test`): the version line names the build's
  version, and the tick box shows the stored choice and follows clicks.
- `tests/qa/Test-LeanRowsUpdateCheck.ps1` (Windows CI), against a fake
  server on 127.0.0.1 with the clock injected and a test store: `winhttp.dll`
  in the delay-load import table and not in the import table; off, no
  request, no saved time and no `winhttp.dll` in the process; on, one request
  after the first table with exactly `Host`, `User-Agent`, `Accept` and
  `Connection`, the time saved, `winhttp.dll` loaded, the notice with the
  release page button, dismissing saved; an hour later no request and no
  `winhttp.dll`; a day later one more request and the dismissed version not
  shown again; test hooks without an address, a smoke test and a mistyped
  hook make none; the reader's own values under `HKCU\Software\LeanRows`
  unchanged.
- `tests/qa/Observe-LeanRowsNetwork.ps1`: with the check off, the test
  address, a listener on 127.0.0.1, receives nothing, beside the existing
  check that LeanRows has no TCP connection or UDP endpoint.

A real Store-packaged run, and real winget, Scoop and Chocolatey installs,
need a Windows machine; CI covers the rules for them but not a real install.

## Linux (GTK)

The GTK window uses the same `Session` and rules
(`crates/leanrows-shell/src/update.rs`); what differs is listed here.

- The tick box and its note sit in the settings panel's Updates group, after
  the shortcuts and before the version, as on Windows. The notice is a bar
  under the toolbar with the release page and dismiss buttons.
- The values are in the `[Updates]` group of `settings.ini`
  (`$XDG_CONFIG_HOME/leanrows/settings.ini`), with LeanDoc's key names:
  `Check` (`true` or `false`), `LastCheck` (seconds since 1970) and
  `Dismissed` (a version). Each is written alone, keeping every other line
  of the file. A file that is not a key file reads as off and is never
  written over. Nothing is read at launch: the values are read when the
  window's first frame is drawn (the welcome screen, or a file opening), or
  when the settings panel is first opened. So the check is decided at the
  first frame, which for a launch with a file can come before its first
  table; Windows waits for the first table, an empty or failed file, or the
  welcome screen.
- `--update-check-store=NAME` keeps the values in
  `$XDG_CONFIG_HOME/leanrows-tests/NAME.ini`, never in the reader's own
  folder. The name follows the Windows rule. LeanDoc's Linux hook takes a
  path instead; LeanRows takes a name so a hook cannot point at the
  reader's own file.
- Every test mode (`--document-smoke-test`, `--measure-test`,
  `--handover-test`, `--accessibility-test`, `--tabs-test`) is test mode for
  the check; the first two are smoke tests and never check. A launch with a
  hook runs as its own instance.
- The request is one HTTP/1.1 GET over GIO's `GSocketClient`, written and
  read in `crates/leanrows-gtk/src/update_check.rs`; no HTTP crate was
  added. GitHub is asked over TLS with the certificate checked, connecting
  to `https://api.github.com:443` so GIO's proxy lookup sees an HTTPS
  address; the test server on 127.0.0.1 over plain HTTP and never through a
  proxy. TLS and the proxy lookup need `glib-networking` at run time.
- The whole request has one deadline, `update::TIMEOUT_SECONDS` from its
  start; at the deadline it is cancelled. Only a whole `200` answer is used,
  sent with a `Content-Length`, in chunks or until the connection closes; a
  redirect is not followed; headers over 16 KiB or a body over 1 MiB drop
  the answer.
- The release page opens with `GtkUriLauncher`. In a test mode the window
  reports the address instead of starting a browser.
- Linux has no install source to tell apart, so the check is always offered.

`crates/leanrows-gtk/tests/gtk_update.rs` is the port of
`tests/qa/Test-LeanRowsUpdateCheck.ps1`, run under `xvfb-run` in
`portable.yml` against a fake server on 127.0.0.1 with the clock injected:
off makes no request and maps no TLS or proxy module; on makes one request
with exactly `Host`, `User-Agent`, `Accept` and `Connection`, ignores the
proxy variables for the test address, saves the time and shows the notice;
the release page button gives the page built from the version; dismissing
is saved; an hour later none, a day later one more with the dismissed
version hidden; hooks without an address, a smoke test and a mistyped hook
make none; the tick box checks at once and unticking hides the notice; a
check turned off and on again while its answer is on the way keeps nothing
and is given up at the deadline; and a chunked answer shows the notice while
the same version, a draft, bad JSON, 403, 429, a redirect, an answer over
1 MiB and a short answer show nothing. The unit tests in `update_check.rs`
cover the hooks, the plan, the request bytes, the answer's reading at its
limits and the stored values.

The GitHub request itself never runs in CI. The screen reader is not told
when the notice appears: GTK 4.12 has no announcement call
(`gtk_accessible_announce` is 4.14).

## Differences from LeanDoc

- LeanRows is a native Win32 window with no web page, so there are no
  messages between a page and a host: the window shows the tick box, the
  notice and the version line itself, and the decisions sit in a Rust
  `Session` that the window feeds (`crates/leanrows-win32/src/update.rs`).
  The rules have the same names in Rust's style (`rules_for_launch`,
  `check_is_due`, `newer_release`, `shows_notice`, `keeps_answer`).
- The first view is the first table, an empty or failed file, or the
  welcome screen, not a rendered page.
- WinHTTP is delay-loaded through a linker argument in the app's build
  script rather than a project setting.
- The 30-second deadline shrinks WinHTTP's time-outs before each step
  rather than using `WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT`.
- A test hook LeanRows cannot read is a usage error, as any unknown option
  already is, instead of being ignored: the launch stops before any window.
- Scoop is told by its `install.json`, because the LeanRows release ZIP
  carries a `manifest.json` of its own; the executable's links are resolved
  before the winget folders are compared, because winget starts a portable
  app through a link.
- The group label is "UPDATES" in English, in capitals like the panel's other
  group labels.
- The notice's dismiss button shows the word "Dismiss" rather than an icon.

## Copying this design

- Keep the decision logic free of platform calls, and test it on every
  system.
- Save the time before the request, not after, and make no request when it
  could not be saved.
- Write each update value alone when it changes, never with the other
  settings, and read them again before a check.
- Treat a smoke test and every test hook as test mode: keep the update
  values out of the reader's settings (a test store or memory), and check
  only against a local test server.
- Drop an answer that arrives after the reader turned the check off, even if
  it is on again.
- Give the whole request one deadline, not only each pause.
- Build the page you open from validated numbers, never from the answer.
- Treat a store install as having no check at all.
