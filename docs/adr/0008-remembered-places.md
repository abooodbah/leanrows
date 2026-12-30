# ADR 0008: Remembered places

- **Status:** Proposed

## Context

A person who closes a file at row 3,000,000 had to find the row again. LeanRows
is a viewer of files that are too large to browse from the top each time. It
stores no document data outside its scratch folders, and the first rows appear
before the file is indexed. Both must stay true.

## Decision

LeanRows remembers the place where the reader stopped in each file and opens
the file there.

### What a place is

- The top row and the first data column in view, both in the file's own order,
  and the sheet of a workbook.
- Not the sort order, the hidden columns, the selection, the zoom or the
  search. A sorted view is never saved, and LeanRows never starts a sort to
  restore one. Columns are numbered as in the file, so a place does not depend
  on hidden ones.
- The start of a text file is saved only over an older place, so a file that
  was only looked at leaves nothing.

### How a file is recognised

- A text file by the hash of its first bytes, at most 16 KiB, and the number of
  bytes hashed. A workbook by the hash of the names, sizes and checksums in its
  ZIP directory. No more of the file is read than opening it reads anyway.
- By the hash of its full path.
- The same content at the same path wins, then the same content anywhere, then
  the same path. A copied or moved file keeps its place, and so does an edited
  one. A line saved when the file was shorter still matches, because the first
  bytes are hashed for the saved length.
- The hash is FNV-1a with 64 bits. It hides names from someone who reads the
  store; it does not protect a name that can be guessed. The privacy policy
  says so.

### Files that changed

- A file that grew opens at the old row.
- A file that is shorter now opens at its last row.
- A file edited above the place opens at the same row number, not at the same
  text. LeanRows does not search for the old row.

### Reaching a row deep in a file

- With the row, the store keeps an anchor: a row at or above it, the byte where
  that row starts, and a hash of 128 bytes on each side. When the bytes still
  match, the rows are read from there at once, and the first rows shown are
  those at the place.
- Without a match, opening looks for the row for at most 15 ms. Then the top is
  shown, as in a file without a place, and the view moves once the scan reaches
  the row.
- The scan always runs from the start of the file and checks the anchor when it
  passes it. If the row number was wrong, the rows are put right.
- The view moves once, and not after the reader scrolled, chose a row, sorted
  or searched.

### What wins over a place

Reload, and a chosen separator, encoding or sheet, open at the top. That is the
new place.

### The store

- One text file, `places.txt`, one line for each file, the newest last:
  `v1 <content> <length> <path> <sheet> <row> <column> <anchor row> <anchor
  offset> <evidence>`. It is `%LOCALAPPDATA%\LeanRows\places.txt` on Windows,
  `~/Library/Application Support/LeanRows/places.txt` on macOS and
  `$XDG_STATE_HOME/leanrows/places.txt` on Linux.
- At most 1,000 lines; the oldest go first. At most 256 KiB are read.
- It is read again before each write, written whole to a new file, and moved
  into place. A missing or damaged store has no places; a line that breaks the
  format is dropped; a failed write is not reported. None of this stops a file
  from opening.
- Saved 400 ms after the view comes to rest, when another file replaces this
  one, and when the tab or the app closes.
- "Forget all remembered places" deletes the file. A place noted before that is
  not saved after it.
- Smoke, measurement and test launches use no store unless
  `LEANROWS_TEST_PLACES_DIR` names a folder.

## Consequences

- LeanRows now keeps something about each file it opened. The README, the
  privacy policy, the site and the settings panel say what.
- The Android app writes the same format without the path: a document's address
  there is not stable.
- The rules, the anchor and the store are in `leanrows-shell`. The three
  windows only report their view, move once and offer the button.

## Validation

- `crates/leanrows-shell/src/places.rs` and
  `crates/leanrows-shell/tests/reopening.rs` on every system.
- `crates/leanrows-app/tests/places.rs`, `crates/leanrows-gtk/tests/gtk_places.rs`
  and `crates/leanrows-macos/tests/macos_places.rs` open a file in two launches
  of the real window.
- The benchmark workflows run with a full store, so reading it is part of every
  measured start.
