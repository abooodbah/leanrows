# ADR 0006: CSV separator detection and the byte order mark

- **Status:** Accepted
- **Date:** 2026-12-01

## Context

Until now a `.csv` file was always split on commas. Many `.csv` files use
another separator: spreadsheet programs in locales with a decimal comma write
semicolons, and exports from other tools use tabs or pipes. Such a file showed
each whole line in one column. The roadmap planned explicit overrides
"without silent detection".

Many `.csv` files also start with a UTF-8 byte order mark. LeanRows read it as
data: it stayed at the start of the first cell as U+FEFF, and a quote right
after it did not open the first field, so a comma or a line break inside that
field split the field or the record.

A separator chosen wrongly is worse than one not chosen: it splits values that
belong together. Detection must therefore keep the comma unless another
separator is clearly right, and its choice must be visible and easy to undo.

## Decision

For a `.csv` file without a choice from the reader, the document worker reads
at most the first 64 KiB once, when the file opens, and picks one of comma,
semicolon, tab and pipe:

1. A first record that is exactly `sep=` followed by one of the four (`SEP=`
   too) decides. The record stays in the file's rows, as row 1.
2. Otherwise each separator splits the sample's records into fields with
   the same scanner and quote rules the viewer uses: a quote opens a field
   only at its start, `""` escapes a quote, and a line break inside quotes
   does not end the record. A record the sample cuts off at its end is not
   counted unless the sample is the whole file, empty records are not
   counted, and at most the first 256 records count.
3. A separator fits when its most common field count is 2 or more and at
   least 90% of the counted records have that count.
4. Among the separators that fit, the larger share of records at the most
   common count wins. On equal shares, a comma whose every use sits between
   two ASCII digits loses (decimal commas), then the separator giving more
   fields wins, then the comma.
5. If nothing fits, a separator that splits at least 90% of the counted
   records into two or more fields wins when it is the only one that does.
   This covers rows of different lengths, such as a header shorter than
   the data rows. It never replaces a comma that also splits 90% of them.
6. Otherwise, or when two separators other than the comma tie on every
   step, the comma stays.

A `.tsv` file keeps the tab. In the More menu, Separator offers comma,
semicolon, tab and pipe for an open `.csv` or `.tsv` file. Choosing one opens
the same file again in the same tab with it, as Next sheet does for a
workbook; Reload keeps a chosen separator and detects a detected one again.
The file is never written.

The choice is never silent. When the separator is not the extension's own,
the status bar starts with `Separator: semicolon (detected)`,
`(from the sep= line)` or `(chosen)`.

The chosen dialect is one `CsvDialect`. The scan, every viewport, the field
projection behind the cells, hidden columns, copy and screen reader names,
Find and the sort keys all read the file through it. There is no second
parser.

A UTF-8 byte order mark at byte 0 of any text file is handled once, in the
two boundary scanners: a scanner that starts at byte 0 consumes the mark
before the first record, also when it arrives split across reads. The first
record then starts at byte 3, so no cell, sort key, Find match or detection
sample sees the mark, and a quote right after it opens the first field.
Part of a mark, or a mark later in the file, is data. The index keeps its
origin at byte 0, where a scan skips the mark again.

## Consequences

- A semicolon, tab or pipe file opens in columns without any setting.
- Opening a `.csv` reads up to 64 KiB more, and detection took 0.23 ms on
  a 64 KiB comma sample in a Linux container (Xeon, 2.1 GHz). The sample is
  freed before the scan allocates its own buffer.
- Some files are ambiguous: a file whose every line splits the same way on
  commas and on semicolons, with no decimal commas, keeps the comma; so does
  a file whose rows vary in length and that more than one separator, or
  none, splits nearly everywhere. The status bar and the menu make both
  visible and correctable.
- A comma file whose lines also hold the same number of tabs, semicolons or
  pipes outside quotes, more than its commas, and no header to tell them
  apart, is read with that separator. The status bar names it.
- Separators other than the four (space, colon) are not detected or offered.
- The choice is not saved; reopening the file detects again.

## Validation

`crates/leanrows-core/tests/separator_detection.rs` covers the rule's cases;
the scanner, index and session tests cover the byte order mark at every chunk
size; the document engine and worker tests check that display, hidden
columns, Find and sort use the detected or chosen dialect. The pull request
that introduced this decision measured wrong guesses on generated files and
on the public Pollock benchmark files.
