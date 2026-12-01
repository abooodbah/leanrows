# ADR 0005: Opt-in update check

- **Status:** Proposed

## Context

LeanRows had no network access of any kind, and CONTRIBUTING.md asks for an
explicit architecture decision before network access is introduced. Readers
who install from the ZIP have no way to learn that a newer release exists.
LeanDoc and LeanMark add the same opt-in check, and LeanDoc's design is the
reference.

## Decision

LeanRows may ask GitHub's releases API for the number of its latest release,
only when the reader has turned the check on in Settings.

- Off by default; nothing is sent while it is off.
- At most one HTTPS GET a day, after the first table or screen is shown, on a
  thread of its own, with WinHTTP from the `windows` crate. `winhttp.dll` is
  delay-loaded. No HTTP, TLS or async crate is added.
- A fixed User-Agent, no cookie, no redirect followed, no automatic logon, at
  most 1 MiB read, and no answer used more than 30 seconds after the request
  started.
- The time is saved before the request; no request when it cannot be saved.
- Only a version of three numbers is read from the answer; the release page
  is built from those numbers. Nothing is downloaded or installed.
- No check, no setting and no request in a Microsoft Store install.
- A smoke test or any test hook never uses the reader's update values and
  checks only against a local test server.

[docs/update-check.md](../update-check.md) gives the details.

## Consequences

- The privacy policy, the README, SECURITY.md, the site and the Store listing
  say that LeanRows makes no network request unless the reader turns the
  check on, and none in the Store edition.
- The executable grows by the update code; the size is measured in CI.

## Validation

`crates/leanrows-win32/tests/update_check.rs` on every system, and
`tests/qa/Test-LeanRowsUpdateCheck.ps1` on Windows CI against a fake server
on 127.0.0.1. No test contacts GitHub.
