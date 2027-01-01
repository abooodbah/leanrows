# ADR 0009: Following a growing file

- **Status:** Accepted
- **Date:** 2026-12-31

Replaces, for text files, the rule of ADR 0001 and ADR 0007 that a changed file
must be reloaded, and the Windows sharing mode that kept writers out.

## Context

Exports, logs and files written by scripts and agents are often opened while
they are still being written. On Windows LeanRows kept such a program from
writing. On Linux and macOS it stopped with an error once the file changed.
An index of byte offsets must still never be used on other bytes.

## Decision

### What is followed

- CSV, TSV, JSON Lines, log and text files, always. There is no setting.
- Not workbooks: a part of a ZIP archive is read at offsets its directory gave.
  Their Windows handle still shares no writes.
- Not a sorted view: its order is of the rows it was made from. It follows
  again when the sort is cleared.

### Looking at the file

- The worker looks at a completely read file every 500 ms, and every 2 s when
  it has not changed for 30 s. It compares identity, size and time and reads
  nothing else. There is no file system watcher: one would need a second
  mechanism for each system and misses writes through an open handle on
  Windows.

### A file that grew

- The same file, longer, and with the same first 4 KiB and last 4 KiB of what
  was read before, was appended to. The scan goes on from its end with its
  state and index, so only the new bytes are read, and a half-written last row
  is completed.
- While that scan runs, reads and searches see the file as long as it was.
- When the first 64 KiB were not there yet, the separator and the encoding are
  decided again. Another answer means opening the file again.
- A file rewritten in place, longer, with the same first and last 4 KiB of the
  old part, is taken for an append. Finding that out needs the whole file to be
  read again at every look.

### A file that changed in another way

- The rows on screen stay until the file has looked the same twice, so it is
  not opened in the middle of a save. Then it is opened again with the reader's
  choices, and its rows replace the old ones at the same row number.
- A file that is missing says so once and is shown again when it is back.

### The view

- At the last row, with the file read to its end before, the view goes to the
  new last row. Anywhere else it does not move, and neither in a file short
  enough to show its first row.
- Find covers the file as it was when the search began. Find next after the
  last match searches again when the file has changed.

## Consequences

- Another program is no longer kept from writing to an open text file.
- An idle open file costs one look every two seconds.

## Validation

- `crates/leanrows-shell/tests/following.rs`, through the worker, on every
  system; the scanner and engine rules in `session.rs` and
  `document_engine.rs`; the view rule in `scroll.rs`.
- `crates/leanrows-gtk/tests/gtk_places.rs` in the real window on Linux.
