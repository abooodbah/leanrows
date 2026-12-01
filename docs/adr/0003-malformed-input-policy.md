# ADR 0003: Malformed-input policy

- **Status:** Accepted
- **Date:** 2026-08-09

## Context

Silent repair can merge rows, hide bytes, change identifiers, or make a viewer
disagree with the process that produced the file. Hostile or accidental input
can also contain huge fields, invalid UTF-8, an unterminated CSV quote, or a
single record large enough to exhaust memory if it is materialized.

## Decision

LeanRows preserves trustworthy record boundaries, uses bounded previews, and
makes loss of display information visible.

- A CSV or TSV quote opens only at field start; doubled quotes escape a quote.
- CR, LF, and CRLF delimit records only outside quoted fields.
- EOF inside a quoted field produces the available bounded final record and an
  unterminated-quote diagnostic; no closing quote is invented.
- Oversized records and fields continue scanning without being allocated as one
  value. Cache metadata records source and display truncation.
- Invalid UTF-8 bytes are shown as `\xNN` escapes, preserving their byte value
  in an inert representation rather than silently substituting a character.
  Text files can also be read as Windows-1252; see the amendment below.
- JSONL and NDJSON remain physical-line views in 0.1. LeanRows does not claim
  that each line is valid JSON or attempt recovery as a JSON document.

The UI must not execute displayed content or infer an action from a formula,
ANSI escape, HTML fragment, path, or URL.

## Consequences

- A preview can be incomplete even though the scanner continues to the true
  record boundary.
- Invalid bytes expand in the display because each escaped byte uses four ASCII
  characters.
- Some malformed CSV tails cannot support a later trustworthy structured row;
  the diagnostic boundary is preferable to invented data.
- JSON validation, schema inference, and raw whole-record export are not part of
  the 0.1 viewer.
- Copy, search, and future detail views must preserve the same byte and boundary
  rules rather than adding a second parser.

## Amendment: Windows-1252 text (2026-12-01)

Of the 3,651 CSV files of the public Pollock benchmark survey, 540 have a
first 64 KiB that is not valid UTF-8 and holds no UTF-8 character of two or
more bytes. Their annotations name ISO-8859-1, Latin-1 or Windows-1252 for 534
of them and ISO-8859-9 or IBM866 for the other 6. Shown as UTF-8, every
accented letter, pound or euro sign and curly quote in such a file was a
`\xNN` escape. LeanRows now reads a text file in one of two encodings, and
UTF-8 stays the default.

- The worker that opens a text file reads its first 64 KiB once, the same
  sample the separator rule of [ADR 0006](0006-csv-separator-detection.md)
  reads for a `.csv` file, and chooses Windows-1252 only when the sample is
  not valid UTF-8 and holds no valid UTF-8 sequence of two or more bytes. One
  valid multi-byte sequence keeps UTF-8, so a mostly UTF-8 file with one bad
  byte stays UTF-8 and shows that byte as `\xNN`.
- A UTF-8 sequence cut off by the end of the sample is not an error; it is one
  only when the sample is the whole file.
- A UTF-8 byte order mark means UTF-8. A UTF-16 byte order mark or a NUL byte
  in the sample also keeps UTF-8: UTF-16 and other encodings are out of scope
  and are shown as before.
- Windows-1252 decodes every byte to one character except the five bytes it
  does not define, 0x81, 0x8D, 0x8F, 0x90 and 0x9D, which are shown as `\xNN`
  escapes like an invalid UTF-8 byte.
- `TextEncoding::decode` in `leanrows-core` is the one decoding step. Cells,
  copy and screen reader names use its text. Record boundaries stay byte
  rules: both encodings keep ASCII separators, quotes and line breaks.
- Find writes the query in the file's encoding and compares bytes. When the
  query has a character Windows-1252 cannot write, Find names the character
  and the encoding and does not search, rather than search for something else.
- Text sorting of a Windows-1252 file compares the UTF-8 of each key's
  characters, which is code point order, the same order a UTF-8 file sorts in.
  An undefined byte sorts as the code point of the same value.
- The status bar names the encoding when it is not UTF-8 and says whether it
  was detected or chosen. More > Encoding reopens the tab with UTF-8 or
  Windows-1252, and Reload keeps a chosen encoding. The file is not changed.

The decision is made from the first 64 KiB only. A file whose first 64 KiB are
ASCII and whose later bytes are Windows-1252 opens as UTF-8 and shows those
bytes as `\xNN`; More > Encoding reads it as Windows-1252. In the same survey,
49 files look like this: their annotations name a single-byte encoding while
their first 64 KiB are ASCII. Other single-byte encodings, such as ISO-8859-9,
decode with the Windows-1252 table, which differs from them in a few letters.

## Validation

`CORE-01`, `DOC-01`, and `FORMAT-01` in
[Acceptance and assurance](../ACCEPTANCE.md) are required for the 0.1 tag. The
24 CPU-hour fuzzing campaign remains extended assurance and is not described as
completed release evidence.
