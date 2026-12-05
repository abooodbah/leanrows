// The "one row too many" sample: a CSV file of exactly 1,048,577 lines, one
// more than the 1,048,576 rows of an Excel worksheet. It has no header line,
// so every line is a data row and Excel leaves out exactly one: the last.
//
// The same code runs in the browser (one-row-too-many/index.html), in
// scripts/make-one-row-too-many.mjs and in site/validate.mjs, so the bytes
// and their SHA-256 are the same everywhere. Each line is ASCII, computed from
// its row number with integer arithmetic only, and ends with "\n" (LF),
// the last line included.

export const EXCEL_ROW_LIMIT = 1048576;
export const ROW_COUNT = EXCEL_ROW_LIMIT + 1;
export const FILE_NAME = "one-row-too-many.csv";

export function rowText(row) {
  if (row === ROW_COUNT) {
    return `${row},Row ${row} of ${ROW_COUNT}. This is the row past the Excel limit.\n`;
  }
  return `${row},Row ${row} of ${ROW_COUNT}\n`;
}

// Yields the file as strings of at most `rowsPerChunk` lines, in order.
export function* chunks(rowsPerChunk = 65536) {
  for (let first = 1; first <= ROW_COUNT; first += rowsPerChunk) {
    const last = Math.min(ROW_COUNT, first + rowsPerChunk - 1);
    let text = "";
    for (let row = first; row <= last; row += 1) text += rowText(row);
    yield text;
  }
}
