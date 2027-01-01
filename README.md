# LeanRows: open CSV files too big for Excel, on Windows, Linux and macOS

**LeanRows is a free, read-only large CSV viewer. It reads the file without
loading it into memory. The Linux and macOS builds are previews.**

[简体中文](#简体中文) · [日本語](#日本語) · [Русский](#русский) · [Website](https://abooodbah.github.io/leanrows/) · [Microsoft Store](https://apps.microsoft.com/detail/9NMV8GKJXSN0) · [Releases](https://github.com/abooodbah/leanrows/releases) ([feed](https://github.com/abooodbah/leanrows/releases.atom)) · [All Lean apps](https://abooodbah.github.io/)

[![Android: join the test](https://img.shields.io/badge/Android-join%20the%20test-1a7f37?logo=android&logoColor=white)](#android-closed-test) [![winget](https://img.shields.io/winget/v/abooodbah.LeanRows)](https://github.com/microsoft/winget-pkgs/tree/master/manifests/a/abooodbah/LeanRows) [![GitHub release](https://img.shields.io/github/v/release/abooodbah/leanrows)](https://github.com/abooodbah/leanrows/releases/latest) [![License: MIT](https://img.shields.io/github/license/abooodbah/leanrows)](LICENSE) [![Downloads](https://img.shields.io/github/downloads/abooodbah/leanrows/total)](https://github.com/abooodbah/leanrows/releases)

<a href="https://apps.microsoft.com/detail/9NMV8GKJXSN0"><img src="site/assets/microsoft-store-badge.svg" width="201" height="55" alt="Download LeanRows from the Microsoft Store"></a> <a href="https://alternativeto.net/software/leanrows/about/?utm_source=badge&utm_medium=referral"><img src="site/assets/alternativeto-badge.svg" width="171" height="55" alt="LeanRows is listed on AlternativeTo"></a>

Featured in [10 GitHub Repositories That Are Actually Worth Your Time](https://python.plainenglish.io/10-github-repositories-that-are-actually-worth-your-time-1725109336dd) (Python in Plain English) · Listed in [awesome-mac](https://github.com/jaywcjlove/awesome-mac) and [awesome-linux-apps](https://github.com/cuongtk8/awesome-linux-apps)

![LeanRows in the Dark theme with a generated 20 million row CSV open and fully indexed](docs/images/leanrows-20m-rows.png)

<a href="https://www.youtube.com/watch?v=k9_Ybn_UFdM"><img src="site/assets/leanrows-video.jpg" width="480" alt="Watch the video: open a CSV file too big for Excel"></a>

[Watch the video: open a CSV file too big for Excel](https://www.youtube.com/watch?v=k9_Ybn_UFdM)

**Excel stops at 1,048,576 rows. LeanRows 0.8.0 fully indexed a 20,000,001-row,
1.5 GB CSV (1,511,717,002 bytes) in about 8 seconds, at a peak working set of
22.0 to 23.0 MiB, on a GitHub Actions Windows runner.**

```powershell
winget install abooodbah.LeanRows
```

It also opens TSV, JSONL, logs and Excel `.xlsx` workbooks (read-only, one sheet
at a time). The portable ZIP needs no installer, runtime, or admin rights. Most
tools that go past Excel's limit are paid, need an installer, or live in a
terminal. LeanRows is a single executable (1,395,200 bytes in v0.12.0) you can
copy onto a locked-down work machine and run. For the other options, see
[how to open a CSV file that is too large for Excel](https://abooodbah.github.io/leanrows/open-csv-too-large-for-excel/).

It is strictly read-only, so it cannot alter the file it is inspecting. There is
no telemetry, and LeanRows makes no network request unless you turn on the
update check in Settings. The Microsoft Store edition has no update check.

Since 0.9.0, LeanRows also comes as previews for Linux (a `.deb` and an AppImage) and
for macOS (a universal ZIP), attached to the same release. See
[Linux (preview)](#linux-preview) and [macOS (preview)](#macos-preview).

## Install

Download the portable ZIP from the
[latest release](https://github.com/abooodbah/leanrows/releases/latest), extract
it, and run `leanrows.exe`. Outside that folder, LeanRows writes only its
theme, zoom, language and update check settings, under `HKCU\Software\LeanRows`, and a folder,
`%LOCALAPPDATA%\LeanRows`. The folder has scratch data for search and sorting,
and [where you stopped in each file](#reopening-a-file-where-you-stopped).

### winget

LeanRows is in the winget community repository. winget installs the portable
ZIP from the GitHub Release after checking its SHA-256 and adds a `leanrows`
command:

```powershell
winget install abooodbah.LeanRows
```

### Microsoft Store

<a href="https://apps.microsoft.com/detail/9NMV8GKJXSN0"><img src="https://get.microsoft.com/images/en-us%20dark.svg" width="200" alt="Download from the Microsoft Store"></a>

LeanRows is also in the [Microsoft Store](https://apps.microsoft.com/detail/9NMV8GKJXSN0). The Store build is
signed by Microsoft, so Windows installs it without the SmartScreen warning
that the unsigned GitHub ZIP can show. It can also be installed from the Store
with winget:

```powershell
winget install --id 9NMV8GKJXSN0 --source msstore
```

### Scoop

```powershell
scoop bucket add lean https://github.com/abooodbah/scoop-bucket
scoop install lean/leanrows
```

### Chocolatey

From an administrator PowerShell:

```powershell
choco install leanrows -y
```

The [LeanRows package](https://community.chocolatey.org/packages/leanrows) installs
the portable Windows ZIP from the GitHub release, checks its SHA-256, and adds a
Start menu shortcut and a command-line shim. To move an existing Chocolatey
installation to the newest release:

```powershell
choco upgrade leanrows -y
```

A new version reaches Chocolatey once its moderators have approved the package,
which can take a few days after the GitHub release.

### Linux (preview)

A preview for Linux on x86-64 is attached to the
[latest release](https://github.com/abooodbah/leanrows/releases/latest) in two
forms. Both use GTK 4 from your system and need GTK 4.12 or newer and the GNU
C library 2.34 or newer.

- `LeanRows-v<version>-linux-x86_64-preview.deb`, for Ubuntu 24.04 or newer
  on x86-64. It asks for GTK 4 and glib-networking (the update check uses it
  for HTTPS). On other distributions, use the AppImage.

  ```sh
  sha256sum -c LeanRows-v<version>-linux-x86_64-preview.deb.sha256
  sudo apt install ./LeanRows-v<version>-linux-x86_64-preview.deb
  ```

  Remove it with `sudo apt purge leanrows`.
- `LeanRows-v<version>-linux-x86_64-preview.AppImage`, for other
  distributions:

  ```sh
  sha256sum -c LeanRows-v<version>-linux-x86_64-preview.AppImage.sha256
  chmod +x LeanRows-v<version>-linux-x86_64-preview.AppImage
  ./LeanRows-v<version>-linux-x86_64-preview.AppImage
  ```

  When GTK 4 or the C library is missing or too old, it says which packages
  to install for Ubuntu and Debian, Fedora, Arch Linux and openSUSE. Where
  FUSE is not available, run it with `APPIMAGE_EXTRACT_AND_RUN=1`.

The window has tabs, find, go to row, copy, zoom, column widths you can drag,
column sorting, hidden columns, the separator, encoding and sheet menus, the five themes, English,
Simplified Chinese, Japanese and Russian, keyboard access, names for screen readers,
and the optional update check, off by default. It runs on X11 and Wayland. File
managers offer it for CSV, TSV and JSON Lines files; `.xlsx` workbooks open
from its Open dialog.

It is a preview: its tests run in CI under X11 and headless Wayland
compositors, and the packages are installed and run in clean Ubuntu 24.04,
Fedora 45 and Arch Linux containers, but it has not been checked on a real
GNOME or KDE desktop or with the Orca screen reader. It keeps its settings in
`~/.config/leanrows/settings.ini`,
[where you stopped in each file](#reopening-a-file-where-you-stopped) in
`~/.local/state/leanrows/places.txt`, and search and sort scratch data in
`~/.cache/leanrows` (or under `$XDG_CONFIG_HOME`, `$XDG_STATE_HOME` and
`$XDG_CACHE_HOME`). To remove them:

```sh
rm -rf ~/.config/leanrows ~/.local/state/leanrows ~/.cache/leanrows
```

### macOS (preview)

A preview of LeanRows for macOS is attached to the
[latest release](https://github.com/abooodbah/leanrows/releases/latest) as
`LeanRows-v<version>-macos-universal-preview.zip`. It is built for macOS 11 or
later, on Apple silicon and Intel Macs. Its tests run on macOS 15 on Apple
silicon, with the Intel build under Rosetta. It opens the same files as the
Windows app, with tabs, sorting, find with Match case, go to row, hidden
columns, the separator, encoding and sheet choices, zoom, five themes,
English, Simplified Chinese, Japanese and Russian, and VoiceOver.

![The LeanRows preview for macOS with a generated CSV of 10 million rows open, on a GitHub Actions macOS 15 runner](site/assets/leanrows-macos.png)

The capture above is the macOS job of the v0.9.0 tag run
([run 47486534916](https://github.com/abooodbah/leanrows/actions/runs/47486534916)):
the whole runner screen, with the program run outside its app bundle, so the
menu bar names it `leanrows-macos`.

It is a preview: the app is signed ad hoc, not with an Apple Developer ID, and
it is not notarized, and it has not yet been checked on a real Mac. If you try
it, please tell us how it went in an
[issue](https://github.com/abooodbah/leanrows/issues/new/choose).

With Homebrew:

```sh
brew install --cask abooodbah/tap/leanrows
```

The app is not notarized by Apple, so macOS blocks the first launch. Open
LeanRows once, then choose **Open Anyway** under System Settings > Privacy &
Security. Later launches open normally.

To install it from the ZIP instead:

1. Download the ZIP and its `.sha256` file from the release, and check the ZIP:

   ```sh
   shasum -a 256 -c LeanRows-v<version>-macos-universal-preview.sha256
   ```

2. Open the ZIP and move `LeanRows.app` to your Applications folder.
3. Open LeanRows. macOS says it cannot check the app for malicious software,
   because the app is not notarized. Click **Done**.
4. Open **System Settings**, then **Privacy & Security**. Below Security, next
   to the message about LeanRows, click **Open Anyway**, then confirm with your
   password or Touch ID.
5. Open LeanRows again and click **Open**. macOS remembers the choice.

On macOS 11 and 12, the same button is in **System Preferences**, **Security &
Privacy**, **General**. On macOS 14 and earlier, Control-clicking the app and
choosing **Open** also works. You do not need to turn off Gatekeeper for the
whole system.

The release attests the ZIP's build. With the GitHub CLI you can check that
your download was built from this repository by its release workflow:

```sh
gh attestation verify LeanRows-v<version>-macos-universal-preview.zip --repo abooodbah/leanrows
```

The macOS app never connects to the network: it has no update check. It saves
its settings with macOS's user defaults (`io.github.abooodbah.LeanRows`) and
keeps search and sort scratch data in `~/Library/Caches/LeanRows` and
[where you stopped in each file](#reopening-a-file-where-you-stopped) in
`~/Library/Application Support/LeanRows/places.txt`. To remove
everything, delete `LeanRows.app`, then run:

```sh
defaults delete io.github.abooodbah.LeanRows
rm -rf ~/Library/Caches/LeanRows ~/Library/Application\ Support/LeanRows
```

### Android (closed test)

LeanRows for Android is in a closed test on Google Play before its public release.
Google requires at least 12 testers for 14 days in a row before the app can be
released, so every tester helps. To join:

1. Join the [Lean Apps testers group](https://groups.google.com/g/lean-apps-testers) with the Google account you use
   on your phone.
2. On your phone, open the [LeanRows tester page](https://play.google.com/apps/testing/io.github.abooodbah.leanrows), tap
   **Become a tester**, then install LeanRows from Google Play.

If the tester page says the app is not available yet, Google is still reviewing
the test; try again a day later. Google asks testers to keep the app installed
for 14 days. The APK is also attached to each
[Android release](https://github.com/abooodbah/leanrows-android/releases).

## Supported formats

CSV, TSV, JSONL, NDJSON, log, plain text, and `.xlsx` workbooks (stored cell
values, read-only), on Windows x64. CSV and TSV record
boundaries are quote-aware across read blocks, including quoted fields containing
newlines. JSONL, NDJSON, log, and text files are treated as line-oriented records.

## How it stays small

The file is indexed progressively as you move through it, and only the rows
currently in the viewport are materialized. Peak memory is governed by window
size rather than file size, which is why the figure above stays flat whether the
source is 15 MB or 1.5 GB.

LeanRows is for viewing large row-based data files without loading everything
into memory. [LeanMark](https://github.com/abooodbah/leanmark), a Markdown
viewer, is for reading Markdown documents and Mermaid diagrams in a clean,
focused interface, and [LeanDoc](https://github.com/abooodbah/leandoc), a Word
document viewer, is for reading `.docx` files without opening an office suite. All three are read-only tools designed to make
local files easier to inspect without changing them.

## Why LeanRows

- **Progressive viewing:** the first bounded viewport is prepared before the
  background index reaches the end of a large file.
- **Bounded data structures:** fixed-capacity checkpoints, viewport caches,
  previews, and coalescing worker queues prevent memory use from scaling with
  the source file by design.
- **Read-only snapshots:** LeanRows never edits, imports, or rewrites the source.
- **Focused inspection tools:** inline literal search, absolute-row navigation,
  and bounded clipboard copy operate without constructing a whole-file model.
- **Native Windows interface:** a responsive command bar and virtual owner-data
  grid use Win32 controls rather than a browser engine or bundled web runtime.
- **Local operation:** the application contains no telemetry, account system,
  or network retrieval path. Its only network request is an optional update
  check, off unless you turn it on, which asks GitHub once a day at most for
  the number of the latest release; the Microsoft Store edition has none.
- **Visible malformed data:** invalid bytes are escaped and oversized values are
  marked as truncated instead of being silently normalized.

## Download

The official Windows package is attached to the
[GitHub release](https://github.com/abooodbah/leanrows/releases/latest) as:

```text
LeanRows-v0.13.0-windows-x64-unsigned.zip
LeanRows-v0.13.0-windows-x64-unsigned.sha256
```

The same release carries the previews for Linux and macOS, each with its
`.sha256` file (see [Linux (preview)](#linux-preview) and
[macOS (preview)](#macos-preview)):

```text
LeanRows-v0.13.0-linux-x86_64-preview.deb
LeanRows-v0.13.0-linux-x86_64-preview.AppImage
LeanRows-v0.13.0-macos-universal-preview.zip
```

The `runtime-source-*` files in the release are the source of the runtime the
AppImage is built with.

LeanRows 0.10 is not Authenticode-signed. Windows may therefore show a security
warning. Verify the downloaded ZIP before running it:

```powershell
Get-FileHash .\LeanRows-v0.13.0-windows-x64-unsigned.zip -Algorithm SHA256
```

The result must match the value in the accompanying `.sha256` file from the
same release.

Releases after 0.6.1 also carry a build provenance attestation: a record,
signed through GitHub, that the ZIP was built by this repository's release
workflow from the tagged source. To check one with the GitHub CLI:

```powershell
gh attestation verify <downloaded ZIP> --repo abooodbah/leanrows
```

This shows where the file was built. It is not code signing and does not change
the Windows security warning.

## Run or install

The extracted ZIP is portable. Launch `leanrows.exe` directly, pass one or more
supported file paths on the command line, use **Open file** or `Ctrl+O`, or drop
supported files onto the window. Each file opens in its own tab.

While LeanRows is running, a file opened from Explorer or the command line joins
the running window as a new tab, so every open file shares one process. A copy
started from a different folder, such as a portable copy next to an installed
one, keeps its own window.

An optional per-user installation is also included:

```powershell
.\install.ps1 -ValidateOnly
.\install.ps1
```

`-ValidateOnly` checks the package manifest and file hashes without changing
files or the registry. Installation places LeanRows under
`%LOCALAPPDATA%\Programs\LeanRows` and registers it as an available handler for
`.csv`, `.tsv`, `.jsonl`, `.ndjson`, and `.log`. Where an extension has no
protected Explorer `UserChoice`, the installer records its prior direct
per-user default and makes LeanRows the direct per-user default. Protected
choices and `.txt` remain untouched. The installer also adds LeanRows to the
current user's Start menu and Installed Apps list.

Run the installed uninstaller with:

```powershell
& "$env:LOCALAPPDATA\Programs\LeanRows\uninstall.ps1"
```

See the [installer contract](installer/README.md) for the exact package and
registry behavior.

## Supported input

| Format | Extensions | Behavior |
| --- | --- | --- |
| Comma-, semicolon-, tab- or pipe-separated data | `.csv` | Quote-aware logical records in independently bounded native columns; the separator is detected (below) |
| Tab-separated data | `.tsv` | Quote-aware logical records in independently bounded native columns |
| JSON Lines | `.jsonl`, `.ndjson` | One physical line per displayed record; no schema or JSON-tree view |
| Logs and text | `.log`, `.txt` | One physical line per displayed record |
| Excel workbooks | `.xlsx` | One worksheet at a time, stored values as text; see [XLSX cell text](docs/XLSX.md). Opened from LeanRows or the command line; the installer does not register `.xlsx`. |

Format selection is extension-based. For a `.csv` file LeanRows then picks
the separator from the file's first 64 KiB: a first line such as `sep=;`
decides it and stays visible as row 1; otherwise the comma stays unless
semicolons, tabs or pipes split the records clearly more consistently, with
decimal commas counting for the semicolon. When the separator is not the
extension's own, the status bar names it, for example `Separator: semicolon
(detected)`. More > Separator chooses comma, semicolon, tab or pipe for the
open `.csv` or `.tsv` file: the same file opens again in the same tab, and
Reload keeps the choice. The file is never changed. The rule is
[ADR 0006](docs/adr/0006-csv-separator-detection.md).

Input is treated as bytes and decoded for display as UTF-8; invalid bytes are
shown as `\xNN`. A text file whose first 64 KiB are not valid UTF-8 and hold
no UTF-8 character of two or more bytes is read as Windows-1252 (Western
European) instead, and the status bar then says `Encoding: Windows-1252
(detected)`. A file that is mostly UTF-8 with a few bad bytes stays UTF-8 and
shows those bytes as `\xNN`, and so do the five bytes Windows-1252 does not
define (0x81, 0x8D, 0x8F, 0x90 and 0x9D). More > Encoding chooses UTF-8 or
Windows-1252 for the open text file: it opens again in the same tab, and
Reload keeps the choice. UTF-16 and other encodings are not read yet; such a
file shows as UTF-8, as before. The rule is in
[ADR 0003](docs/adr/0003-malformed-input-policy.md). A UTF-8 byte order mark
at the start of a text file is skipped: it is not shown in the first cell,
and a quote right after it opens the first field. Long records, fields, and
display strings use bounded previews and are marked when truncated.

LeanRows 0.10 deliberately excludes editing, saving, export, filtering,
regular expressions, SQL, charts, archives, remote or UNC paths, reparse points,
plug-ins, scripts, and arbitrary JSON documents.

## Column sorting

Click a data-column header to sort the entire document ascending; click it again
to reverse direction. Right-click the header for text or numeric ordering.
The More menu exposes the same commands for the last selected sort column
(initially the first column). Click Row or choose Restore source order to reset.
More > Cancel sort stops pending work while keeping the last completed view.

Sorting runs in the document worker, with a process-wide 16 MiB managed-memory
limit and 8 GiB temporary-disk quota. Only one sort runs at a time; a sort in
another tab waits for it rather than cancelling it. A sort needs about 256 bytes
of temporary disk space per row at its peak (about 2.4 GB for 10 million rows),
so files above roughly 33 million rows cannot be sorted. LeanRows checks the
free space before it starts and says so if the drive is too full. A `.xlsx` sheet
also keeps the shown text of every row in the sort data, at most 4 KiB of text
per row, counted in the same 8 GiB. No database is created and the source is
never rewritten. Closing/reloading releases the sort data.

Text order compares complete keys by Unicode code point, case sensitively and
without locale collation: a UTF-8 key by its bytes, a Windows-1252 key by the
characters its bytes stand for. Displayed truncation does not truncate the sort
key. Numeric mode compares decimal integers, fractions and scientific notation
exactly, without floating-point rounding. Numbers precede text and empty/missing
values in both directions. Equal keys retain original row order. CSV/TSV's first
record remains data. Row numbers, Find results and Go to row identify the
original source rows.

A `.xlsx` sheet sorts the same way, by the text LeanRows shows. Numeric order uses
the stored number of a numeric cell, so dates, times and date-times sort in time
order; booleans, errors and other text follow the numbers. The sort reads the
sheet once and keeps each row's shown text in its temporary files, so a sorted
sheet scrolls without decompressing the workbook again. The order of each kind
of cell is in [XLSX cell text](docs/XLSX.md#sorting).

## Hiding columns

Right-click a column header and choose Hide column to take that column out of
the view. Show all columns, on the same menu, brings every hidden column back.
The More menu has both commands, with a Hide column submenu that lists the
shown columns, so they also work from the keyboard. The last shown column
cannot be hidden, so a text, log or JSONL file, which shows one Preview column,
has nothing to hide.

Hiding a column changes the view only. The file is not changed and nothing is
saved: each tab keeps its own hidden columns until the file is reloaded or
another file or sheet is shown in it. Hidden columns are left out of `Ctrl+C`
copies and of horizontal scrolling.

LeanRows never loads whole columns into memory, so hiding one saves screen
space rather than memory. For the rows on screen, LeanRows skips decoding the
hidden fields. Sorting by a column and then hiding it keeps the order, and the
status bar marks the sorted column as hidden. Find still searches whole rows,
hidden columns included, and the status bar says so while a search result is
shown.

## Watching a file that is still being written

LeanRows shows what other programs do to an open CSV, TSV, JSON Lines, log or
text file, and does not stop them from writing to it. There is nothing to turn
on.

- New rows appear within about half a second while the file is changing, and
  within about two seconds after it was quiet. Only the new bytes are read.
- Scroll to the last row to stay with the newest one. Anywhere else, the view
  does not move.
- A last row that was only half written is completed when the rest arrives.
- A file that is cut short, rewritten or replaced is read again and shown at
  the same row, or at its last row when it is shorter now. A file that was
  deleted is shown again when it comes back.
- A sorted view keeps its rows. Clear the sort to see the new ones.
- **Find next** goes on into rows that were added after the last match.

An `.xlsx` workbook stays a fixed snapshot, because its parts are read at
offsets its directory gave. On Windows, other programs cannot write into it
while it is open, but can replace it, as most programs do when they save;
LeanRows then asks for a reload.

Rows are never shown from a mix of old and new bytes: LeanRows compares the
file's identity, size and time, and the first and last bytes it has read,
before it uses an index again. [ADR 0009](docs/adr/0009-following-a-growing-file.md)
gives the rules.

## Memory model

LeanRows does not load the complete document, store an offset for every row, or
create a full in-memory object model. It reads positioned blocks, maintains a
fixed-capacity adaptive index, and decodes only bounded record previews for the
active viewport. A single large record is scanned incrementally rather than
allocated as one buffer.

Literal Find uses fixed read and result-page buffers. Its result positions are
stored in an application-owned scratch file capped at 64 MiB under
`%LOCALAPPDATA%\LeanRows\query-cache`, never beside the source. Find is
demand-driven: it advances only far enough to answer the current next or
previous request. Owned scratch files are removed after use, and stale-file
recovery is coordinated across concurrent LeanRows processes.

Every open file shares one process. Each tab has its own background worker,
file handle, index, and cached row window; a tab that is not showing keeps its
rows in the same allocation its worker already holds, so switching tabs copies
nothing. At most 32 files can be open at once. A window with no open file runs
no worker thread, and minimizing the window asks Windows to page out the
process until it is used again.

These bounds apply to data-dependent application structures, not to a fixed
whole-process RAM guarantee. Executable pages, Windows controls, thread stacks,
allocator overhead, and the operating-system file cache are separate. Release
qualification records full process-tree memory independently; see
[Acceptance and assurance](docs/ACCEPTANCE.md).

## Reopening a file where you stopped

LeanRows opens a file where you left it: the same row at the top, the same
column at the left, and the same sheet of a workbook. This works after closing
the tab or the app, and after the app was ended by force up to the last half
second or so. It is on for every file and needs no setting.

- A place is a row and a column of the file itself. LeanRows does not sort a
  file again or hide its columns again, and it does not save a sorted view.
  When the column was hidden, it is shown again and the view starts there.
- A large file shows its first rows at once, as before. When the place is
  found within a frame, the first rows are the ones at the place. Otherwise
  the view moves there once, when the indexing reaches it, and not at all if
  you have scrolled, chosen a row, sorted or searched.
- A file that grew opens at the old place. A shorter file opens at its last
  row. A file edited above the place opens at the same row number.
- Reload, and choosing a separator, an encoding or a sheet, open at the top,
  as before. That is the place from then on.
- The places are in one small text file on this computer. It has numbers and
  hashes: a hash of the start of the file and of its path, the row, the
  column, the sheet, and a byte position. It has no file name, no path and no
  text. It keeps the newest 1,000 files. LeanRows never writes to the files
  you open.
- **Forget all remembered places** in the settings panel deletes that file.

[ADR 0008](docs/adr/0008-remembered-places.md) gives the rules.

## Keyboard and accessibility

- `Ctrl+O` opens the native file picker.
- `Ctrl+F` focuses the inline literal-search field. `Enter` or `F3` moves to the
  next match; `Shift+Enter` or `Shift+F3` moves to the previous stored match.
- `Ctrl+G` jumps to a checked, one-based absolute row number.
- `Ctrl+C` copies selected cached rows as tab-delimited Unicode text. One
  operation is limited to 4,096 rows and 1 MiB, including the terminator.
  Hidden columns are not copied.
- More > Hide column hides a column from the view, and More > Show all columns
  shows them again, the same commands as a right-click on a column header.
- `F5` reloads the active path as a new snapshot.
- `Ctrl+Plus`, `Ctrl+Minus` and `Ctrl+0` zoom the rows in, out and back to
  actual size, as does `Ctrl` with the mouse wheel over the rows. The steps
  are LeanMark's, from 50% to 300%. Only the rows and their column titles
  zoom; the toolbar and tabs keep their size. The zoom is remembered.
- `Ctrl+/` or `F1` opens the settings panel, and `Escape` closes it. The
  panel, as in LeanMark, has the theme, the zoom, the language, a button that
  forgets the remembered places, the update check, the list of every keyboard shortcut and mouse action, sorting
  included, and the version of LeanRows that is running. The settings button
  next to Open does the same.
- Updates in the settings panel has one tick box, "Check for a new version
  once a day", off by default. When it is on, LeanRows asks GitHub at most
  once a day, after the first table is shown, for the number of its latest
  release, with a fixed User-Agent and no cookie; nothing about you or your
  files is sent, and nothing is downloaded. If a newer version exists, a line
  under the toolbar says so and offers its release page, or, for a winget,
  Scoop or Chocolatey install, shows the command that updates it.
  [docs/update-check.md](docs/update-check.md) gives the details. The
  Microsoft Store edition has no update check: the Store updates it.
- `Ctrl+Shift+T` changes the theme, as the theme button does. The button shows
  a coloured dot for the current theme, and its tooltip names the theme.
- `Ctrl+Tab` and `Ctrl+Shift+Tab` (or `Ctrl+PgDn` and `Ctrl+PgUp`) move between
  tabs. `Ctrl+1` to `Ctrl+8` pick a tab by position and `Ctrl+9` picks the last
  one. `Ctrl+W` or `Ctrl+F4` closes the current tab; a middle click closes any
  tab.
- Standard list navigation keys move through the virtual row control.

Find compares raw bytes: the query is written in the file's encoding, UTF-8
or Windows-1252, and matched against the file's bytes. When a Windows-1252
file has no byte for a character of the query, Find says so and does not
search. Its optional case-insensitive mode folds ASCII letters only; non-ASCII
bytes remain exact. Regular expressions are not supported in 0.10.

The interface provides five themes, the same as LeanMark: System, Light, Dark,
Dim, and Dusk. Dim and Dusk are softer dark themes. System follows the active
Windows app theme. The application also provides per-monitor DPI
handling, visible keyboard focus, and Microsoft Active Accessibility names for
the window, grid, and row items. When Windows high contrast is active,
application colors yield to the corresponding system colors.

## Languages

The interface is in English, Simplified Chinese, Japanese or Russian. By
default it follows the Windows display language, as LeanMark does: Japanese
picks Japanese, Russian picks Russian, Simplified Chinese picks Simplified
Chinese, and every other language, Traditional Chinese, Ukrainian and
Belarusian included, keeps English. The Language group in the settings panel
(`Ctrl+/`) can choose System, English, 简体中文, 日本語 or Русский instead. The
choice applies at once and is saved as `Language` under
`HKCU\Software\LeanRows`, next to the theme. Key names, file names and numbers
stay as they are, and text Windows writes, such as a file system error, comes
in the language Windows uses.

The Russian text counts without plural forms: it writes "строк: 7", not "7
строк", so the same text is right for 1, 2, 5 and 21.

### 简体中文

LeanRows 是一款免费的大型 CSV 查看器，适用于 Windows，另有 Linux 和 macOS 预览版。无需把文件全部载入内存即可打开超出 Excel 行数上限的 CSV、TSV、JSONL、日志和 .xlsx 文件，并且只读，不会修改文件。界面支持简体中文：系统显示语言为简体中文时自动使用简体中文，也可以在“设置”的“语言”中选择“跟随系统”、English、简体中文或日本語。安装：`winget install abooodbah.LeanRows`。其余说明见上方的英文文档。

### 日本語

LeanRows は Windows 向けの無料の大きな CSV ビューアーです。Linux と macOS 向けのプレビュー版もあります。ファイル全体をメモリに読み込まずに、Excel の行数の上限を超える CSV、TSV、JSONL、ログ、.xlsx ファイルを開けます。読み取り専用で、ファイルを変更することはありません。画面は日本語に対応しています。Windows の表示言語が日本語のときは自動で日本語になります。「設定」の「言語」で、「システム」、English、简体中文、日本語から選ぶこともできます。インストール：`winget install abooodbah.LeanRows`。そのほかの説明は上の英語のドキュメントを参照してください。

### Русский

LeanRows: бесплатный просмотрщик больших файлов CSV для Windows, есть также предварительные версии для Linux и macOS. Он открывает CSV, TSV, JSONL, журналы и файлы .xlsx, которые не помещаются в Excel, не загружая их целиком в память, только для чтения и никогда не изменяя файл. Интерфейс есть на русском: он включается сам, если язык отображения Windows русский, а в настройках, в группе «Язык», можно выбрать «Как в системе», English, 简体中文, 日本語 или «Русский». Установка: `winget install abooodbah.LeanRows`. Остальное описано выше, по-английски.

## Build from source

The workspace pins Rust 1.97.1:

```powershell
rustup toolchain install 1.97.1 --profile minimal --component rustfmt,clippy
cargo +1.97.1 build --release --locked -p leanrows-app
```

The release executable is written to `target/release/leanrows.exe`. Building
the Windows application requires the Windows SDK resource compiler (`rc.exe`)
because the manifest and application icon are embedded at build time.

Run the repository checks with:

```powershell
cargo +1.97.1 fmt --all -- --check
cargo +1.97.1 test --workspace --all-targets --locked
cargo +1.97.1 clippy --workspace --all-targets --locked -- -D warnings
.\scripts\Test-ReleaseEngineering.ps1
```

## Project documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Acceptance and assurance](docs/ACCEPTANCE.md)
- [Validation status](docs/VALIDATION_STATUS.md)
- [LeanRows 0.13.0 release notes](docs/releases/v0.13.0.md)
- [LeanRows 0.8.0 release notes](docs/releases/v0.8.0.md)
- [LeanRows 0.7.0 release notes](docs/releases/v0.7.0.md)
- [LeanRows 0.6.1 release notes](docs/releases/v0.6.1.md)
- [LeanRows 0.6.0 release notes](docs/releases/v0.6.0.md)
- [LeanRows 0.5.1 release notes](docs/releases/v0.5.1.md)
- [LeanRows 0.5.0 release notes](docs/releases/v0.5.0.md)
- [LeanRows 0.4.0 release notes](docs/releases/v0.4.0.md)
- [LeanRows 0.3.0 release notes](docs/releases/v0.3.0.md)
- [LeanRows 0.2.0 release notes](docs/releases/v0.2.0.md)
- [LeanRows 0.1.3 release notes](docs/releases/v0.1.3.md)
- [LeanRows 0.1.2 release notes](docs/releases/v0.1.2.md)
- [LeanRows 0.1.1 release notes](docs/releases/v0.1.1.md)
- [Security policy](SECURITY.md)
- [Roadmap](ROADMAP.md)
- [Contributing](CONTRIBUTING.md)
- [Changelog](CHANGELOG.md)
- [Citation metadata](CITATION.cff)

## License

LeanRows is available under the [MIT License](LICENSE).

## Privacy policy

This program will not transfer any information to other networked systems
unless specifically requested by the user or the person installing or operating
it.

In practice LeanRows makes no network connections at all, except the update
check if you turn it on in Settings. It has no telemetry, account system, or
network retrieval path, and it refuses remote and UNC file paths.

LeanRows remembers where you stopped in up to 1,000 files, on this computer
only. It keeps numbers and hashes, not file names, paths or text. A hash does
not show what was hashed, but someone who has the same file, or who guesses
its path, can check whether you opened it here. **Forget all remembered
places** in the settings panel deletes them all.

## Uninstallation

LeanRows is portable. To remove it, close it and delete the folder you
extracted it to. Outside that folder it keeps two things, which you can delete
as well:

- the theme, zoom, language and update check settings, under
  `HKCU\Software\LeanRows`
- a folder with scratch data for search and sorting and the places where you
  stopped in each file, `%LOCALAPPDATA%\LeanRows`

```powershell
Remove-Item -Path 'HKCU:\Software\LeanRows' -Recurse
Remove-Item -LiteralPath "$env:LOCALAPPDATA\LeanRows" -Recurse
```

If you installed LeanRows with Chocolatey, remove it with
`choco uninstall leanrows` from an administrator shell instead of deleting the
folder. The two items above stay until you delete them.

If you ran the optional `install.ps1`, uninstall it first, either from
Installed apps in Windows Settings or with
`& "$env:LOCALAPPDATA\Programs\LeanRows\uninstall.ps1"`. That removes the
installed files, the Start menu shortcut, the file associations, and the
Installed apps entry. It leaves the theme, zoom, language and update check settings and the folder
with the scratch data and the remembered places,
which you can then delete with the two commands above.
