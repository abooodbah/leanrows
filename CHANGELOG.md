# Changelog

All notable changes to LeanRows are recorded in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases use
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.13.0] - 2026-12-31

LeanRows shows the rows other programs add to a file while it is open.

### Added

- Rows that another program adds to an open CSV, TSV, JSON Lines, log or text
  file appear on their own. At the last row, the view stays with the newest
  one; anywhere else it does not move. A file that is rewritten, cut short or
  replaced is read again and shown at the same row.
- Find next goes on into rows that were added after the last match.

### Changed

- On Windows, an open text file no longer keeps other programs from writing to
  it.

## [0.12.0] - 2026-12-30

LeanRows opens a file where you stopped, and reads large CSV files to the end
in less time.

### Added

- A file opens where you left it: the same top row, the same first column and
  the same sheet of a workbook, on Windows, Linux and macOS. LeanRows
  remembers the newest 1,000 files, on this computer only, as numbers and
  hashes: no file name, no path and no text from the file. A file that grew
  opens at the old place, and a shorter one at its last row. The view never
  moves after you have started to scroll, sort or search.
- "Forget all remembered places" in the settings panel.
- The settings panel on Windows scrolls when the window is too short for it.

### Changed

- The CSV scanner no longer stops at every separator when it looks for the
  ends of rows, and it tests eight bytes at a time. On GitHub's Linux runner
  a CSV file of 10,000,000 rows was indexed in 170 ms (331 ms in 0.11.0), and
  one of 1,000,000 rows and 64 columns in 214 ms (873 ms). On its Windows
  runner the first file took 381 ms (576 ms).
- While a file is indexed, the window hears of the progress at most 30 times a
  second.
- On Windows, a tab keeps the first column in view when you switch to another
  tab and back.

## [0.11.0] - 2026-12-24

On Linux you can now make columns wider or narrower.

### Added

- On Linux, drag the line between two column headers to make a column wider or
  narrower, as on Windows. Each tab keeps its widths, and they follow the zoom.

## [0.10.1] - 2026-12-23

Find is faster in large files, and large text files finish loading sooner.

### Changed

- Find reads many rows at a time instead of one by one, and skips bytes that
  cannot start a match. In a 127 MB file with 3 million rows, looking for text that is not in the
  file went from 8.2 to 0.5 seconds, and reading the whole file to find its rows
  went from 0.89 to 0.46 seconds. Both were measured on Linux; Windows and macOS
  were not timed.
- LeanRows steps over runs of ordinary characters when it looks for the ends of
  rows in CSV, TSV, JSON Lines, log and text files, and when it reads Excel
  workbooks.
- Release builds are optimized as one unit and carry no symbol table, so the
  Linux package is smaller.

## [0.10.0] - 2026-12-21

LeanRows is now available in Russian on Windows, Linux and macOS.

### Added

- The interface in Russian: the toolbar, menus, dialogs, the settings panel
  and its shortcut list, the welcome and empty screens, tooltips, screen
  reader names and the status bar. A Russian display language picks it;
  Ukrainian, Belarusian and other languages keep English as before. The
  Language group in the settings panel has a fifth choice, Русский, saved as
  `ru` like the others. Russian writes counts as "строк: 7" instead of using
  its three plural forms, so no text changes for English, Simplified Chinese
  or Japanese.

### Changed

- The `windows` crate that the Windows app calls Win32 through is updated from
  0.62.2 to 0.101.0, and `dispatch2` in the macOS app from 0.3.0 to 0.3.1.

## [0.9.0] - 2026-12-05

LeanRows comes to Linux and macOS as previews, attached to the same release as
the Windows ZIP. On Windows, Alt+Page Down and Alt+Page Up open the next and
previous sheet of a workbook.

### Added

- Linux preview, for x86-64 with GTK 4.12 or newer and the GNU C library 2.34
  or newer:
  - `LeanRows-v0.9.0-linux-x86_64-preview.deb` for Ubuntu 24.04 or newer on
    x86-64. It installs `leanrows` and asks for GTK 4 and glib-networking (the
    update check uses it for HTTPS). Other distributions use the AppImage.
  - `LeanRows-v0.9.0-linux-x86_64-preview.AppImage` for other distributions.
    It uses the system's GTK 4; when GTK 4 or the C library is missing or too
    old, it says which packages to install for Ubuntu and Debian, Fedora, Arch
    Linux and openSUSE.
  - The window has tabs, Open and drag and drop, find, go to row, copy, zoom,
    column sorting, hidden columns, the separator, encoding and sheet menus,
    the five themes, English, Simplified Chinese and Japanese, keyboard
    access, and names for screen readers. It runs on X11 and Wayland.
  - The same optional update check as on Windows, off by default.
  - Settings are kept in `~/.config/leanrows/settings.ini` and search and sort
    scratch data in `~/.cache/leanrows` (or under `$XDG_CONFIG_HOME` and
    `$XDG_CACHE_HOME`).
  - File managers offer LeanRows for CSV, TSV and JSON Lines files. `.xlsx`
    workbooks open from the Open dialog or the command line.
- macOS preview: `LeanRows-v0.9.0-macos-universal-preview.zip` holds
  `LeanRows.app` for macOS 11 or later, on Apple silicon and Intel Macs.
  - It is signed ad hoc, not with an Apple Developer ID, and is not
    notarized, so macOS asks before the first launch. The README gives the
    steps.
  - Tabs, header sort, find with Match case, go to row, hidden columns, the
    separator, encoding and sheet choices, zoom, the five themes, the three
    languages and VoiceOver. Option-Right and Option-Left open the next and
    previous sheet.
  - The macOS app makes no network request: it has no update check. It keeps
    its settings in the user defaults `io.github.abooodbah.LeanRows` and its
    scratch data in `~/Library/Caches/LeanRows`.
- Alt+Page Down and Alt+Page Up open the next and previous sheet of a workbook
  with more than one sheet, on Windows and Linux. Ctrl+Page Down and Ctrl+Page
  Up stay the tab keys. The settings list and the More menu show them.
- Each package carries `THIRD_PARTY_NOTICES.md`, the licences of the Rust
  crates LeanRows is built from. The AppImage also carries the notices of the
  AppImage runtime, and the release attaches that runtime's source.

### Fixed

- On Windows, a search that started at the moment another LeanRows search was
  removing its scratch marker could fail to start. It now starts.

### Measured

On GitHub Actions runners, from the runs of the 0.9.0 release pull request.

- Windows, 0.8.0 against this version on one runner, five starts each: the
  executable is 1,351,680 bytes (0.8.0: 1,319,424 bytes). With a 250 MB CSV of
  10 million rows, LeanRows was ready for input after 68 ms (0.8.0: 67 ms), at
  a peak working set of 16.5 MiB (0.8.0: 16.5 MiB).
- Linux: the AppImage is 1,858,040 bytes and the `.deb` about 750 KB (its
  exact size varies by a few hundred bytes between builds). With 10
  million shuffled rows the first rows showed 36 ms after the program started, and the window used
  21.1 MiB (proportional set size) after the first paint; with 1 million rows
  by 64 columns, 59 ms and 22.7 MiB.
- macOS, on an Apple silicon runner: the ZIP is 1,345,032 bytes. With 10
  million shuffled rows the first rows showed 183 ms after the program started, at a memory
  footprint of 14.7 MiB, and 19.9 MiB once the whole file was indexed; with 1
  million rows by 63 fields, 253 ms, 15.2 MiB and 20.4 MiB.

## [0.8.0] - 2026-12-01

LeanRows opens files with other separators and Windows-1252 text, sorts Excel
sheets, and can tell you when a newer version exists.

### Added

- Settings show which version of LeanRows is running.
- An optional update check, off by default: Settings > Updates > "Check for
  a new version once a day". When it is on, LeanRows asks GitHub at most once
  a day, after the first table is shown, for the number of its latest
  release, and if a newer one exists shows a line under the toolbar with a
  button that opens its release page, or, for a winget, Scoop or Chocolatey
  install, the command that updates it. Nothing is downloaded, and nothing
  about you or your files is sent. The Microsoft Store edition has no update
  check. See [docs/update-check.md](docs/update-check.md).
- `.csv` files separated by semicolons, tabs or pipes open in columns. The
  separator is chosen from the first 64 KiB of the file: a first line such as
  `sep=;` decides it, and otherwise the comma stays unless another separator
  splits the rows clearly more consistently; decimal commas count for the
  semicolon. When the separator is not the comma, the status bar names it and
  says whether it was detected, read from the `sep=` line or chosen.
- More > Separator chooses comma, semicolon, tab or pipe for an open `.csv` or
  `.tsv` file. The file opens again in the same tab with that separator, and
  Reload keeps it. The file is not changed.
- Text files in Windows-1252 (Western European) show their accented letters,
  euro signs and curly quotes. A file is read as Windows-1252 only when its
  first 64 KiB are not valid UTF-8 and hold no UTF-8 character of two or more
  bytes; UTF-8 stays the default, and a mostly UTF-8 file with a bad byte stays
  UTF-8. The status bar then names the encoding. Copy, sorting and screen
  reader names use the decoded text. Find looks for the query's Windows-1252
  bytes and says so when a character of the query does not exist in
  Windows-1252.
- More > Encoding chooses UTF-8 or Windows-1252 for an open text file. The file
  opens again in the same tab, and Reload keeps the choice. The file is not
  changed. UTF-16 and other encodings are not read yet.
- `.xlsx` sheets can be sorted like CSV files: by a column, in text or numeric
  order, ascending or descending, with Restore source order and Cancel sort.
  Text order uses the text LeanRows shows. Numeric order uses the stored number
  of numeric cells, so dates, times and date-times sort in time order; booleans,
  errors and other text follow the numbers, and empty cells come last. The sort
  reads the sheet once and keeps each row's shown text in its temporary files,
  so a sorted sheet scrolls without decompressing the workbook again. The files
  count against the 8 GiB sort quota and are deleted when the sort is cancelled
  or restored, or the sheet is switched, reloaded or closed.

### Fixed

- A UTF-8 byte order mark at the start of a text file no longer shows at the
  start of the first cell, and a quote right after it opens the first field
  again, so a comma or a line break inside that field stays in it. Sorting and
  Find no longer see the mark either.

### Measured

On GitHub Actions Windows runners, main before these changes against this
version. The executable is 1,319,424 bytes (0.7.0: 1,164,800 bytes). A 250 MB
CSV is ready for input after 92 ms (main: 92 ms), with a peak working set of
16.5 MiB (main: 16.5 MiB). Three further runs against main gave 80 ms against
104 ms, 68 against 68 and 67 against 67, in the order main, this version, and
16.4 against 16.5 MiB in one run. Sorting a CSV in the app took 15.7 s (main:
15.3 s), inside the spread of five alternating runs.

## [0.7.0] - 2026-11-25

The interface is available in Simplified Chinese and Japanese.

### Added

- The interface in Simplified Chinese and Japanese: the toolbar, menus,
  dialogs, the settings panel and its shortcut list, the welcome and empty
  screens, tooltips, screen reader names and the status bar. By default
  LeanRows follows the Windows display language, as LeanMark does: Japanese
  picks Japanese, Simplified Chinese picks Simplified Chinese, and other
  languages, Traditional Chinese included, keep English. The new Language group in the
  settings panel chooses System, English, 简体中文 or 日本語, applies at once,
  and is saved with the theme.

### Measured

On a GitHub Actions Windows runner with a 250 MB file open, the peak working
set is 16.5 MiB against 16.4 MiB for 0.6.1; start time is unchanged. The
executable is 1,164,800 bytes in a local build (0.6.1: 1,062,400 bytes).

## [0.6.1] - 2026-11-15

The Microsoft Store lists the app under a new name.

### Changed

- The Microsoft Store now lists the app as LeanRows CSV Viewer. Nothing else
  changed.

## [0.6.0] - 2026-11-14

Columns can be hidden from the view.

### Added

- Hide columns from the view: right-click a column header and choose Hide
  column, or use More > Hide column. Show all columns brings them back. The
  file is not changed, each tab keeps its own hidden columns, and nothing is
  saved. Hidden columns are not copied by `Ctrl+C`, the rows on screen skip
  decoding them, and a sorted column that is hidden keeps its order. Find still
  searches hidden columns, and the status bar says so. Requested by @Dobatymo
  in #39.

### Measured

On the maintainer's laptop, 0.5.1 and 0.6.0 built the same way, with a
generated 20,000,001-row, seven-column CSV of 1,494,444,479 bytes, three runs
each:

| Measure | 0.5.1 | 0.6.0 |
| --- | --- | --- |
| Peak working set when indexing finished | 18.42 to 18.45 MiB | 18.40 to 18.45 MiB |
| The same, four of seven columns hidden | | 18.45 to 18.53 MiB |
| Executable size, local build | 1,024,512 bytes | 1,062,400 bytes |

## [0.5.1] - 2026-11-06

Zooming is fast, and the lists have thin scroll bars.

### Changed

- A zoom step sets the column widths with the list's redraw off, gives the new
  fonts to the rows and their titles only, and paints once. It no longer
  rebuilds and repaints the whole window.
- Ctrl+wheel notches already queued are taken as one zoom change.
- Each column keeps the width it was designed at, so zooming in and out no
  longer makes widths drift. A width set by hand becomes the new basis.
- Columns of a file opened while zoomed are sized for that zoom.
- The rows and the settings shortcut list have thin scroll bars in the theme's
  colours, without arrow buttons, as in LeanMark. High contrast keeps the
  system scroll bars.
- The settings shortcut list fits its width: long actions wrap onto a second
  line and the list has no horizontal scroll bar.

### Measured

On the maintainer's laptop, 0.5.0 and 0.5.1 built and measured the same way:

| Measure | 0.5.0 | 0.5.1 |
| --- | --- | --- |
| Zoom step, six-column 2 MB file (median) | 285 ms | 31 ms |
| Zoom step, 10M-row file (median) | 115 ms | 21 ms |
| 8 Ctrl+wheel notches at once, 2 MB file | 1,234 ms | 22.5 ms |
| Page Down, 10M-row file | 20.4 ms | 21.0 ms |
| One wheel notch, 10M-row file | 2.45 ms | 2.07 ms |
| Start to input idle, the 10M-row file | 428 ms | 425 ms |
| Peak working set, the 10M-row file open | 18.0 MiB | 18.0 MiB |
| Executable size, local build | 986,112 bytes | 1,024,512 bytes |

## [0.5.0] - 2026-11-05

LeanRows takes on LeanMark's look, and sorting a large file is several times
faster.

### Added

- LeanMark's Dim and Dusk themes, so the theme button cycles System, Light,
  Dark, Dim and Dusk with LeanMark 0.6.0's colours. Windows high contrast still
  replaces every theme with system colours.
- The theme button shows the current theme as LeanMark's coloured dot, and its
  tooltip names the theme, such as "System (Dark)". `Ctrl+Shift+T` changes the
  theme.
- A settings button and panel, opened with `Ctrl+/` or `F1` and closed with
  `Escape`: the five themes, the zoom, and the list of every keyboard shortcut
  and mouse action, sorting included.
- Zoom for the rows with LeanMark's steps from 50% to 300%: `Ctrl+Plus`,
  `Ctrl+Minus`, `Ctrl+0`, or `Ctrl` with the mouse wheel. Only the rows and
  their column titles zoom. The level is remembered.

### Changed

- The toolbar and tabs follow LeanMark: ghost buttons that show a hover, a
  bordered Open, a rounded search field with a focus ring, the "LR" wordmark,
  a border below the bar, and tabs without separators whose close mark shows
  on the selected or hovered tab.
- Sorting merges up to 64 sorted runs at a time instead of two.
- Sorting builds its row-to-rank map with sequential writes instead of a seek
  and a small write for every row.
- Sorting decides most comparisons from the stored key prefix without setting
  up readers for the full keys.
- Dark's focus ring uses LeanMark's colour.

### Measured

On one `windows-2022` GitHub Actions runner, 0.4.0 and 0.5.0 built and measured
the same way ([run 42051703441](https://github.com/abooodbah/leanrows/actions/runs/42051703441)),
with a 10,000,000-row, 250,000,000-byte CSV sorted by its first column in text
order:

| Measure | 0.4.0 | 0.5.0 |
| --- | --- | --- |
| Sort, core engine | 102.1 s | 16.1 s |
| Sort, the app's worker | not measured | 14.1 s |
| Sort, memory charged to its 16 MiB limit | 2.6 MiB | 6.6 MiB |
| Sort, temporary disk at its peak | 2,441 MiB | 2,441 MiB |
| Start to input idle, no file | 59 ms | 62 ms |
| Start to input idle, the CSV open | 91 ms | 104 ms |
| Peak working set, the CSV open | 16.2 MiB | 16.3 MiB |
| Executable size | 918,528 bytes | 986,624 bytes |

The sort uses 4 MiB more memory while it merges, for the 64 read pages. The
earlier maintainer's-laptop figure of about 6 minutes for 10 million rows was
measured in the app; this runner is faster, so compare the two columns, not
the laptop.

## [0.4.0] - 2026-11-02

Column sorting, contributed by @w3bgr3p in #9.

### Added

- Whole-document column sorting through native header clicks and text/numeric
  menu commands, with exact decimal comparison and original-row tie ordering.
- Cancellable external merge sorting with process-wide 16 MiB managed-memory
  and 8 GiB scratch quotas; original Row, Find and Go to row semantics retained.
- Native sort-workflow QA and nonsparse resource benchmarks through the existing
  Rust engine.
- A sort that would not fit on the drive, or in the 8 GiB sort limit, is refused
  before it starts with a message that says how much space it needs.

### Fixed

- Sorting, or restoring source order, in one tab no longer cancels a sort
  running or waiting in another tab; the second sort waits its turn.

### Known gaps

- Sorting does not work on `.xlsx` workbooks yet. It reports that instead of
  sorting, as Find does.

## [0.3.0] - 2026-10-29

### Added

- Read-only `.xlsx` workbooks. LeanRows shows the stored cell values of one
  worksheet at a time, with columns titled A, B, C. The first visible sheet
  opens; Next sheet and Previous sheet in the overflow menu switch between
  visible sheets. Formulas are shown as their cached values and are never
  evaluated. The rules and limits are in `docs/XLSX.md`.
- Workbooks that look like ZIP bombs, are truncated, contain a DOCTYPE, or
  point to external sheets are refused with a message.

### Known gaps

- Find does not work on `.xlsx` files yet.
- The installer and the Store package do not register `.xlsx`.

## [0.2.0] - 2026-09-24

### Added

- Open files now share one window, each in its own tab. Opening a file from
  Explorer or the command line while LeanRows is running adds a tab to the
  running window instead of starting another process. Opening a file that is
  already open selects its tab.
- A tab strip appears when two or more files are open. Click a tab to show it,
  and click its close mark or middle-click it to close it. `Ctrl+Tab` and
  `Ctrl+Shift+Tab` (or `Ctrl+PgDn` and `Ctrl+PgUp`) move between tabs,
  `Ctrl+1` to `Ctrl+8` pick a tab by position, `Ctrl+9` picks the last tab,
  and `Ctrl+W` or `Ctrl+F4` closes the current tab. The overflow menu has
  Close tab and Next tab.
- Each tab keeps its own scroll position, selected row, column widths, and Find
  state.
- The Open dialog accepts several files, and several supported files can be
  dropped at once.

### Changed

- Five open files now run in one process instead of five. Measured with the
  QA fixtures, five files use 3.8 MiB private memory and an 18.5 MiB working
  set, compared with 14.7 MiB and 88.1 MiB for five 0.1.3 windows. With one
  file open, the two versions measure within 0.1 MiB of each other.
- Minimizing the window returns its working set to Windows. In the same
  measurement it drops from 18.5 MiB to 0.8 MiB, and pages come back as the
  window is used.
- Starting LeanRows again while it is running brings the running window
  forward instead of opening a second, empty window.
- A window with no open file no longer starts a document worker thread. The
  worker starts with the first file.
- At most 32 files can be open at once, so memory stays bounded.
- The command line accepts several files. An unknown option that starts with
  `--` is now a usage error, and `--` ends option parsing for file names that
  start with `--`.

### Fixed

- Fixed the file name, file details, and Match case controls showing as white
  blocks in the top bar, most visibly in the Dark appearance. Their background
  brush was returned through a conversion that failed for some Windows brush
  handles, so the controls were left unpainted. The problem dated from the
  0.1.2 redesign and appeared in about half of launches.

## [0.1.3] - 2026-08-09

### Fixed

- Fixed System appearance so it follows the active Windows app theme instead
  of always resolving to Light.
- Restored the complete System, Light, and Dark appearance cycle, including
  persistence of an explicit Dark selection.
- Applied the selected appearance consistently to native child controls while
  retaining their native roles, keyboard behavior, and accessibility
  semantics.

### Changed

- Replaced the platform progress animation with a flat, two-DIP rule below the
  top bar. Its accent prefix tracks indexing progress without a marquee.
- Strengthened the native shell smoke to exercise the full appearance cycle,
  persistence and runtime repainting, and the progress control's class, value,
  style, and rendered pixels.

## [0.1.2] - 2026-08-09

### Added

- Added a responsive native top bar that keeps file identity, inline literal
  search, and primary document actions available across narrow, default, and
  wide window layouts.
- Added System and Light appearance choices, with a system-color fallback when
  Windows high contrast is active.

### Changed

- Reworked the Windows shell around warm, opaque surfaces, restrained rules,
  deliberate spacing, and one blue action accent to align with the LeanMark
  visual family.
- Replaced the modal Find entry point with an inline search field, Match case
  toggle, and previous/next controls while retaining `F3` and `Shift+F3`
  navigation.
- Preserved the owner-data grid and bounded worker/cache model beneath the new
  shell, so the visual redesign does not introduce a whole-file UI model.

## [0.1.1] - 2026-08-09

### Fixed

- Fixed the per-user installer failure that occurred when PowerShell bound the
  empty name required for a registry default value.
- Fixed registry-key creation so repeated writes preserve earlier sibling
  values, and opened direct-default keys writable for exact uninstall
  restoration or removal.

### Changed

- The installer now records and sets a direct per-user default for supported
  extensions that have no protected Explorer `UserChoice`, while continuing to
  register all supported extensions in **Open with**.
- Reinstallation preserves the original recorded handler, and uninstallation
  restores or removes only direct defaults that still point to LeanRows.
- Protected `UserChoice` selections, later user changes, and `.txt`
  associations remain untouched.

## [0.1.0] - 2026-08-09

### Added

- Native Windows x64 viewer for CSV, TSV, JSONL, NDJSON, log, and text files.
- Progressive first-viewport loading with background indexing.
- Quote-aware CSV and TSV record scanning across fixed-size read blocks.
- Independent native columns for bounded CSV and TSV fields.
- Fixed-capacity adaptive row checkpoints and bounded viewport previews.
- Demand-driven literal Find with next/previous navigation, exact or ASCII-only
  case-insensitive byte matching, bounded result pages, and a 64 MiB scratch
  quota.
- Checked absolute-row navigation, bounded tab-delimited clipboard copy, and
  supported-file drag-and-drop.
- Read-only snapshot handles with source identity and revision checks.
- Visible escaping of invalid UTF-8 bytes and explicit preview truncation.
- Keyboard navigation, native accessibility names, system colors, and
  per-monitor DPI support.
- Deterministic unsigned portable ZIP, package manifest, SHA-256 checksum, and
  optional per-user installer with Start menu and Installed Apps registration.
- Automated core, adversarial-input, native-shell, document, packaging, and QA
  harnesses.

### Security

- Remote and UNC paths, device paths, reparse points, symbolic links, and
  non-regular files are rejected.
- In-place source writes are not shared while a snapshot is open; atomic
  replacement is detected before stale work can continue.
- File content is displayed as inert native text and no network or telemetry
  path is included.

[0.13.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.13.0
[0.12.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.12.0
[0.11.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.11.0
[0.10.1]: https://github.com/abooodbah/leanrows/releases/tag/v0.10.1
[0.10.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.10.0
[0.9.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.9.0
[0.8.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.8.0
[0.7.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.7.0
[0.6.1]: https://github.com/abooodbah/leanrows/releases/tag/v0.6.1
[0.6.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.6.0
[0.5.1]: https://github.com/abooodbah/leanrows/releases/tag/v0.5.1
[0.5.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.5.0
[0.4.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.4.0
[0.3.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.3.0
[0.2.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.2.0
[0.1.3]: https://github.com/abooodbah/leanrows/releases/tag/v0.1.3
[0.1.2]: https://github.com/abooodbah/leanrows/releases/tag/v0.1.2
[0.1.1]: https://github.com/abooodbah/leanrows/releases/tag/v0.1.1
[0.1.0]: https://github.com/abooodbah/leanrows/releases/tag/v0.1.0
