# Architecture

LeanRows is a native Windows x64 application for bounded, read-only inspection
of row-oriented local files. The source file remains the primary backing store;
the application does not import the document into a database or construct a
whole-file in-memory model.

This document describes the 0.12.0 Windows application. Future candidates are kept
in the [roadmap](../ROADMAP.md) rather than presented as current behavior.

## System boundary

```mermaid
flowchart LR
    Path["Selected local path"]
    Handle["Read-only snapshot handle"]
    Reader["Positioned 64 KiB reads"]
    Scanner["CSV or line boundary scanner"]
    Index["Fixed-capacity adaptive checkpoints"]
    View["Bounded viewport reconstruction"]
    Worker["One background worker per open file"]
    UI["Native owner-data list view"]

    Path --> Handle --> Reader --> Scanner --> Index
    Index --> View --> Worker --> UI
    Handle --> View
```

The release has three implementation layers:

- `leanrows-core` contains safe, platform-independent scanners, checkpoint
  indexes, cancellation, memory plans, viewport reconstruction, source
  fingerprints, and literal-query primitives.
- `leanrows-win32` owns Windows file validation, stronger file-identity checks,
  the bounded document cache, the worker, and the native interface.
- `leanrows-app` provides the executable entry point and embeds the DPI-aware
  manifest and application icon.

The production interface uses Win32 common controls. It does not embed a
browser engine, start a helper process, or use a GUI framework with a second
runtime.

The 0.12.0 shell uses warm, opaque light surfaces, coordinated dark surfaces, a
single blue action accent, and restrained rules. Its top bar arranges file
identity, inline search, and document commands in wide, default, or narrow
layouts based on the DPI-scaled client width. Commands that do not fit remain
available through the overflow control. This responsive shell changes
placement and presentation; it does not change how document rows are owned or
loaded.

## Open and snapshot semantics

The document engine accepts regular files on local Windows volumes. UNC and
remote paths, device-path syntax, reparse points, symbolic links, directories,
and other non-regular inputs are rejected before document work begins.

The application opens one retained handle with read access. On Windows, the
handle of a text file shares reads, writes and deletion, so another program can
go on writing to it. The handle of a workbook does not share writes. The delete
share allows the common atomic-save pattern in which an editor replaces the
path with a new file.

LeanRows records evidence for both the retained handle and the selected path.
It rechecks size and revision information during bounded read steps and also
uses Windows volume, file-index, and change-time evidence. If the handle or path
no longer represents the opened snapshot, the operation stops. Old offsets are
not used against replacement bytes.

A completely read text file is looked at again every 0.5 to 2 seconds. When it
only grew, the scan goes on from where it ended, with its index. Otherwise the
worker opens it again under the same document. A workbook must be reloaded by
the reader. [ADR 0009](adr/0009-following-a-growing-file.md) gives the rules.

## Record boundaries

Format selection is based on the extension:

| Extensions | Scanner | Display interpretation |
| --- | --- | --- |
| `.csv` | CSV state machine with a detected or chosen separator: comma, semicolon, tab or pipe | Bounded projected fields |
| `.tsv` | CSV state machine with tab, or a chosen separator | Bounded projected fields |
| `.jsonl`, `.ndjson` | Physical-line scanner | Inert line preview |
| `.log`, `.txt` | Physical-line scanner | Inert line preview |
| `.xlsx` | ZIP entry inflater and XML row reader | Stored cell values under column letters |

The delimited scanner recognizes a quote only at field start, treats `""` as
an escaped quote, and permits CR, LF, or CRLF inside a quoted field. Scanner
state crosses read-block boundaries, so an embedded newline does not become a
new row merely because it occurs in another block.

For a `.csv` file the worker that opens it reads at most the first 64 KiB and
chooses the separator before the scan starts ([ADR 0006](adr/0006-csv-separator-detection.md)):
a first line `sep=` and a separator decides; otherwise each separator splits
the sample's complete records with the same state machine, and another
separator replaces the comma only when its field counts are clearly more
consistent. The More menu's Separator submenu reopens the tab with a chosen
separator. The result is one `CsvDialect`, which the scan, each viewport,
the field projection behind cells, hidden columns and copy, Find and the
sort keys all use. When it is not the extension's separator, the status bar
names it and says how it was decided.

Both boundary scanners skip a UTF-8 byte order mark at byte 0, before the
first record, so it reaches no cell, sort key or Find match, and a quote
after it opens a field. The index keeps its origin at byte 0; a scan from
there skips the mark again.

Record boundaries are found in bytes, which is the same for UTF-8 and
Windows-1252 because both keep ASCII separators, quotes and line breaks as
they are. The worker that opens a text file decides its `TextEncoding` from
the same first 64 KiB it reads for the separator, one read for both
([ADR 0003](adr/0003-malformed-input-policy.md)), and the More menu's
Encoding submenu reopens the tab with a chosen one. `TextEncoding::decode` in
`leanrows-core` is the one step that turns file bytes into text: cells, copy
and screen reader names all use what it returns. Find writes the query in the
file's encoding and searches bytes, and the sort keys of a Windows-1252 file
are compared as the UTF-8 of their characters, so text order is code point
order in both encodings.

An `.xlsx` workbook is read through its ZIP central directory. The shown
worksheet is decompressed through a fixed 32 KiB window and tokenized as it
streams; the worksheet XML is never held in memory. The scan keeps at most 32
resume checkpoints, and a viewport resumes from the nearest one. The
shared-string table is kept in memory within a 256 MiB text limit. Formulas
are not evaluated and external relationships are not followed. The cell-text
rules and limits are in [XLSX cell text](XLSX.md), and the decision is
[ADR 0004](adr/0004-read-only-xlsx-workbooks.md). Find is not available for
workbooks. A sort cannot re-read scattered rows from the checkpoints in time,
so it reads the sheet once, in order, into three files in its sort folder:
each row's key as a one-column CSV, each row's shown cells, and each row's
offset. The CSV sort below sorts the keys, and a sorted page reads its rows
from the row file.

JSONL and NDJSON are deliberately line-oriented in 0.7. The viewer does not
validate every line as JSON, infer a schema, or build a JSON tree. Log and text
records use the same physical-line boundary rules.

## Bounded indexing and viewport reconstruction

Sequential scans use positioned 64 KiB reads and make cancellation checks at
bounded intervals. A fixed-capacity index stores sparse `(row, byte offset)`
checkpoints. It begins with a row stride and doubles that stride when capacity
is reached, thinning older entries in place. This keeps index storage bounded
while increasing the amount of rescanning required for distant seeks as a file
grows.

A viewport starts at the closest trustworthy checkpoint, scans forward to the
requested absolute row, and materializes at most 128 records. Each raw record
preview is capped at 4 KiB. Delimited projection retains at most 64 fields,
with a 1 KiB decoded-byte bound per field and a 4 KiB decoded-row bound. Display
cells are capped at 1,024 UTF-16 code units plus a terminator.

The caps are part of the 0.10 correctness and availability contract. They do not
imply that the source value is shorter. Cache metadata records source and
display truncation, and bytes that are not text in the file's encoding are
rendered as `\xNN` escapes.

## Worker and UI model

Each open file has one background worker that owns its document engine. Open,
viewport, query, signal, and event channels have capacity one and replace
obsolete pending work. A new open increments the cancellation generation, and
UI state ignores events whose path or serial no longer matches the tab's
document.

The first viewport is requested before the sequential index scan proceeds to
completion. Progress events are coalesced rather than posted for every read.
The UI receives immutable, reference-counted row caches and invalidates only the
affected native list view.

The owner-data `SysListView32` asks for cell text through `LVN_GETDISPINFO`.
That callback performs cache lookup only: it does not allocate, decode, lock,
read a file, or wait for the worker. A sliding absolute-row model keeps document
positions as 64-bit values while respecting the native control's finite item
range.

The top bar, progress rule, owner-data grid, empty state, and status strip are
laid out as one DPI-aware client area. The progress indicator retains its
native `PROGRESS_CLASS` identity but uses application painting: a flat,
two-DIP rule at y=55 below the 56-DIP top bar, with an accent prefix and no
marquee. Resizing selects a layout band rather than creating another copy of
the controls. The grid remains the only document row surface in every band.
When two or more files are open, a 36-DIP tab strip sits between the top bar
and the grid, and the progress rule moves to the strip's lower edge.

## Tabs and one window

All open files share one window and one process. The first ordinary launch
owns a per-session named mutex derived from its executable path. A later launch
from the same executable sends its absolute file paths to the running window
with `WM_COPYDATA` and exits, and the running window opens each path in a tab.
An installed copy and a portable copy have different paths, so each keeps its
own window. The smoke-test modes never join a running window. If no window
answers within five seconds, the new launch opens its own window rather than
lose the file.

Each tab has its own worker, retained file handle, index, and row cache. The
shell has one grid, one set of columns, and one status strip, and only the
active tab's document is bound to them. Switching tabs saves the outgoing tab's
top row, first column in view, selected row, column widths, and chrome text, then restores the
incoming tab's. A tab that is not showing keeps scanning, and its worker events
update the saved status. The row cache a background tab keeps is the same
reference-counted allocation its worker holds, so switching copies no rows. At
most 32 files can be open at once.

The tab strip is a native tab control with application painting, so it keeps
its accessibility role and arrow-key selection. A window with no open file
starts no worker thread; the worker starts with the first file. Minimizing the
window asks Windows to trim the process working set.

## Memory accounting

Core operations use explicit plans that account for read buffers, checkpoints,
viewport payload, operation scratch space, field projections, previews, and
query result pages before allocation. Fallible reservations return an error
instead of silently falling through to a proportional allocation.

This managed allocation model is narrower than total process RAM. Windows
controls, executable pages, thread stacks, allocator metadata, and file-cache
pages are not part of the same ledger. The release QA therefore samples the
complete process tree and reports private bytes and working set separately.
No fixed total-RAM number is claimed solely from the internal bounds.

## Query primitives

`leanrows-core` includes a cancellable literal byte-query engine with exact and
ASCII case-insensitive matching. Matches cannot cross logical record
boundaries. Result pages and application-owned scratch storage have explicit
capacity and quota contracts.

The inline search workflow submits demand-driven query commands to the same
worker. `Ctrl+F` focuses the field, `Enter` or `F3` advances until the next
result is available, and `Shift+Enter` or `Shift+F3` returns to a stored
result. Search uses a fixed 64 KiB read-through cache, 256-hit pages, and a
64 MiB scratch quota. Scratch files live below
`%LOCALAPPDATA%\LeanRows\query-cache`, not beside the source, and concurrent
processes coordinate stale-file recovery. Case-insensitive matching folds ASCII
letters only. The 0.10 query path does not implement regular expressions.

## External column sorting

Sorting extracts one selected full field into a bounded descriptor (raw spans,
32-byte decoded prefix and exact decimal metadata). Full long keys are streamed
only when the prefix cannot decide comparison. Fixed-size batches use resumable
bottom-up merge sorting; sorted runs share one aggregate file per pass. The
external merge takes up to 64 runs at a time through a winner tree, with one
64 KiB read page per run, so it needs one handle and at most 4 MiB of pages
however many runs there are. Runs hold 8,192 rows, so any file up to the
33.5-million-row sort limit is merged in at most 2 passes.

The final disk maps contain 24 bytes per row for source row/start/end and 8 bytes
per row for inverse source-row-to-display-rank lookup, plus versioned headers.
The inverse map is built in sequence rather than one row at a time: each
(row, rank) pair goes to the bucket for its block of 524,288 rows in a
temporary 16-byte-per-row file, and each bucket is then placed in memory
(4 MiB) and written to the map in 64 KiB pieces.
The worker reads only the bounded current viewport by exact source spans, or,
for a sorted worksheet, by row offsets in the sort's row file. Cache and
accessibility lookup use display ranks; Row cells keep source numbers.
Find remains in source order and uses the inverse map to reveal its result.

A process-wide coordinator admits one active sort; each tab cancels only its
own older sort requests, and a sort from another tab waits for the permit.
Before a sort starts, the worker estimates its peak scratch at 256 bytes per row
(two 128-byte run records per row during a merge pass) and refuses it when that
exceeds the 8 GiB ledger, the ledger space other sorted views leave, or the
drive's free space less a 64 MiB margin. The ledger then
charges run arrays,
comparison/merge buffers, source cache, result-map ownership and disk growth
before allocation/write. Managed sorting memory is capped at 16 MiB and total
live sort disk data at 8 GiB. Completed tab maps share this ledger; source order
has no run or order-map allocations. Work steps yield after a fixed byte budget and validate
the retained snapshot/path. Only a complete, validated order replaces the old
view. Failures and cancellation discard pending data. Source replacement
requires reload. Versioned owner directories below
`%LOCALAPPDATA%\LeanRows\sort-cache` use exclusive live-owner locks; startup
recovery skips active owners and rejects reparse directories.
If another Windows handle blocks deletion, its disk charge remains live.
A fixed 64-entry cleanup queue retries before the next session; queue paths
are charged to managed memory. A full queue keeps the disk charge conservative
until process exit and startup recovery, rather than permitting quota bypass.

## Hidden columns

Each tab keeps a 64-bit set of hidden data columns, one bit per column. A
viewport holds at most 64 data columns, so the set never grows with the file.
The native list holds the Row column and the shown data columns only, and the
set maps each list column to its column in the file for cell text, header
clicks, the sort arrow, the header menu and copy. Hiding or showing a column
rebuilds the list's data columns and keeps the width of each column that stays.
The last shown column cannot be hidden, which also leaves the one-column
Preview of text, log and JSONL files as it is.

The worker reads the set from an atomic before it builds a viewport. A hidden
field is still split from its record, so the columns after it keep their
places, but its text is not decoded or encoded; an empty cell keeps its place.
The row cache records which columns it skipped. A column shown again reads as
loading until the worker sends the rows again, and copy waits for those rows.
Accessible row names leave hidden columns out and keep the file's column
numbers.

Find stays a byte search over whole records, so hidden columns are searched and
the status bar says so. Deciding which field holds a match would mean splitting
every matching record, and a match past the 4 KiB record preview could not be
placed at all. Sorting keys on the file column, so a sorted column that is then
hidden keeps its order, and the status bar marks it. The set is not saved;
reloading, or showing another file or sheet in the tab, shows every column.

## Accessibility and rendering

The window, top-bar controls, virtual grid, progress control, and row items
retain native accessibility semantics, with bounded Microsoft Active
Accessibility names where the application supplies them. The appearance
button cycles System, Light, Dark, Dim, Dusk, and back to System, with
LeanMark 0.6.0's colour values. System resolves the active Windows app theme,
while an explicit choice remains stable across restarts. Dark, Dim, and Dusk
use the dark title bar. Documented Windows theme and custom-draw APIs apply the
effective appearance to child controls without changing their native roles.
When Windows high contrast is active, application colors yield to the
applicable system colors. A settings panel on the right edge, below the chrome,
holds the theme choices, the zoom and the shortcut list; it is a child window
of ordinary buttons, radio buttons, labels and a read-only list, so each keeps
its native role. Keyboard focus remains visible, and per-monitor DPI
changes rebuild the layout metrics and fonts. Cached UTF-16 cells are
NUL-terminated before they reach the native control.

Displayed file content is inert text. It is not interpreted as HTML, ANSI
commands, a spreadsheet formula, a file path, a URL, or executable input.

## Network and persistence

The application contains no network retrieval, telemetry, updater, cloud
synchronization, authentication, or account flow. Its only network request is
the optional update check ([update-check.md](update-check.md), ADR 0005): off
by default, at most one HTTPS GET a day to GitHub's releases API through a
delay-loaded WinHTTP, and none in the Microsoft Store edition. Viewing a
document creates no database or sidecar beside the source. Find may create a quota-limited,
application-owned scratch file below the user's local application-data
directory; normal shutdown removes it, and startup recovery is path-confined.

The document worker saves where the reader stopped in each file
([ADR 0008](adr/0008-remembered-places.md)): one text file of at most 1,000
lines and 256 KiB in the application-data folder, written whole and then moved
into place. It holds hashes and numbers, no name, path or text. The worker
reads it when a file opens and writes it when the view has rested for 400 ms,
when another file replaces this one, and when the worker stops. A window only
tells its worker what it shows and moves once when an event carries the place.

The optional installer writes only the documented per-user application files
and registry registrations.

## 0.10 exclusions

Editing and saving, export, automatic type coercion, global in-memory sort, filtering, regular
expressions, SQL, joins, charts, statistics, arbitrary JSON documents, remote
sources, archives, compression, multiple-file merge, plug-ins,
scripts, and AI features are outside the 0.12 boundary. The Linux and macOS
previews in 0.10 are separate window programs (`leanrows-gtk` and
`leanrows-macos`) on the same portable crates; this document covers the
Windows application.
The `.xlsx` reader opens one kind of ZIP package with stated limits; it does
not make LeanRows a general archive viewer.

See [Acceptance and assurance](ACCEPTANCE.md) for release qualification and
[architecture decisions](adr/README.md) for the rationale behind the main
constraints.
