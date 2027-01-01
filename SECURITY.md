# Security policy

## Supported versions

| Version | Security updates |
| --- | --- |
| 0.10.x | Supported |
| Earlier versions | Not supported |

Security fixes are applied to the latest 0.10 patch release and the `main`
branch as appropriate.

## Report a vulnerability

Use [GitHub private vulnerability reporting](https://github.com/abooodbah/leanrows/security/advisories/new)
for vulnerabilities that could affect LeanRows users. Reports should include
the affected version, reproduction steps or a proof of concept, impact, and any
known mitigations.

Do not disclose a suspected vulnerability in a public issue, discussion, or
pull request before coordinated disclosure. The project aims to acknowledge a
complete report within seven days and provide a status update within fourteen
days. These are response targets rather than a service-level agreement.

## Security boundary

LeanRows displays explicitly selected, regular files from a local Windows
volume. File bytes, paths, metadata, record lengths, delimiters, encodings, and
row counts are untrusted.

The 0.10 implementation applies the following controls:

- source handles are opened without write access;
- remote and UNC paths, device paths, reparse points, symbolic links, and
  non-regular files are rejected;
- the retained Windows handle of a workbook does not share in-place write
  access; a text file may be written while it is open, and no row or match is
  shown before the file's identity, size, time and edge bytes were checked;
- file identity, size, and revision evidence are revalidated while work is in
  progress and stale operations fail closed;
- checked 64-bit offsets and bounded scanners, indexes, caches, fields, and
  previews limit data-dependent allocation;
- literal Find uses bounded input, read, and result pages plus a 64 MiB scratch
  quota; scratch ownership and stale-file recovery are confined to the
  application query-cache directory and coordinated across live processes;
- invalid UTF-8 bytes are escaped as inert text instead of being silently
  replaced;
- content is rendered by native text controls and is never executed as HTML,
  ANSI commands, spreadsheet formulas, scripts, shell input, or URLs;
- the remembered places are read as data, at most 256 KiB of them: a line that
  breaks the format is dropped, and a place is checked against the open file;
  and
- the application has no telemetry, updater, network retrieval, account, or
  cloud synchronization path; its only network request is the optional
  update check described below.

On Windows, the open handle shares deletion so applications that save through
atomic replacement can continue. LeanRows detects that replacement: it opens a
text file again and requires a controlled reload of a workbook. Applications
that write into an open workbook in place may receive a sharing violation until
it is closed.

## Network use

The only request LeanRows makes is the update check, and only when the user
has turned it on in Settings: at most one HTTPS GET a day to `api.github.com`
for the latest release, made with WinHTTP on its own thread, with a fixed
User-Agent, no cookie, no redirect followed, no automatic logon with the
user's credentials, at most 1 MiB read, and no answer used more than 30
seconds after the request started. `winhttp.dll` is delay-loaded, so a launch
that does not check never loads it, and the request loads it from System32
only. The answer is read as data: only a version of three numbers is used, and
the release page that opens is built from those numbers. Nothing is
downloaded or installed. The Microsoft Store edition has no update check.
[docs/update-check.md](docs/update-check.md) gives the details.

## Hostile-file considerations

LeanRows is designed to remain bounded when a file contains extremely long
records or fields, malformed CSV quoting, invalid bytes, or very large row
counts. Bounded previews may omit part of a value, but truncation remains
visible. CSV row boundaries are quote-aware. JSONL and NDJSON are line-oriented
in 0.10 and are not schema-validated or expanded into JSON trees.

Availability still depends on the operating system, storage device, and
available process memory. A managed allocation bound is not a whole-process
memory guarantee because executable pages, thread stacks, controls, allocator
overhead, and the operating-system file cache are outside that ledger.

## Release and supply-chain notes

The Windows x64 0.10 package is not Authenticode-signed. A release includes a
separate SHA-256 file and a manifest containing the digest and size of every
payload. Verify the ZIP against the checksum from the same GitHub release.

The optional installer operates per user without elevation. It registers
LeanRows as an available file handler but does not write the protected Windows
`UserChoice` key or silently replace an existing default application.

## Out of scope for 0.10

LeanRows does not accept remote URLs, UNC paths, archives, plug-ins, macros,
scripts, SQL, active content, or file edits. The one exception to archives is
the `.xlsx` workbook package, which is read with the size, ratio, DOCTYPE and
external-link limits in [XLSX cell text](docs/XLSX.md#limits). Formulas in a
workbook are shown as their cached values and never evaluated. Security reports for future or
third-party features remain useful, but they may be handled as feature-design
feedback rather than as vulnerabilities in the supported release.

The reproducible security and assurance checks are defined in
[docs/ACCEPTANCE.md](docs/ACCEPTANCE.md).
