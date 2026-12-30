use crate::{CancellationGeneration, CancellationToken, RecordSpan};
use core::fmt;
use std::num::NonZeroUsize;

/// Delimiter and quote bytes for a CSV-like record stream.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CsvDialect {
    delimiter: u8,
    quote: u8,
}

impl CsvDialect {
    /// Creates a dialect whose delimiter and quote are distinct non-newline bytes.
    ///
    /// # Errors
    ///
    /// Returns [`CsvDialectError`] for ambiguous or newline-valued syntax bytes.
    pub const fn new(delimiter: u8, quote: u8) -> Result<Self, CsvDialectError> {
        if delimiter == quote {
            return Err(CsvDialectError::SameDelimiterAndQuote);
        }
        if delimiter == b'\r' || delimiter == b'\n' {
            return Err(CsvDialectError::NewlineDelimiter);
        }
        if quote == b'\r' || quote == b'\n' {
            return Err(CsvDialectError::NewlineQuote);
        }
        Ok(Self { delimiter, quote })
    }

    /// Standard comma-separated values.
    #[must_use]
    pub const fn csv() -> Self {
        Self {
            delimiter: b',',
            quote: b'"',
        }
    }

    /// Tab-separated values with CSV-style quoting.
    #[must_use]
    pub const fn tsv() -> Self {
        Self {
            delimiter: b'\t',
            quote: b'"',
        }
    }

    /// A double-quoted dialect with one of the separators detection knows,
    /// none of which is a quote or a line end.
    pub(crate) const fn with_delimiter(delimiter: u8) -> Self {
        Self {
            delimiter,
            quote: b'"',
        }
    }

    /// Returns the field delimiter byte.
    #[must_use]
    pub const fn delimiter(self) -> u8 {
        self.delimiter
    }

    /// Returns the quote byte.
    #[must_use]
    pub const fn quote(self) -> u8 {
        self.quote
    }
}

impl Default for CsvDialect {
    fn default() -> Self {
        Self::csv()
    }
}

/// Why a CSV dialect could not be constructed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CsvDialectError {
    /// The same byte cannot identify both a delimiter and a quote.
    SameDelimiterAndQuote,
    /// Record separators cannot also delimit fields.
    NewlineDelimiter,
    /// Newline bytes cannot quote fields.
    NewlineQuote,
}

impl fmt::Display for CsvDialectError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SameDelimiterAndQuote => formatter.write_str("delimiter and quote must differ"),
            Self::NewlineDelimiter => formatter.write_str("delimiter cannot be CR or LF"),
            Self::NewlineQuote => formatter.write_str("quote cannot be CR or LF"),
        }
    }
}

impl std::error::Error for CsvDialectError {}

/// Controls whether a scanner should continue after emitting a record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EmitControl {
    /// Continue scanning.
    Continue,
    /// Stop at the current record boundary.
    Stop,
}

/// Why a scanner returned to its caller.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScanStatus {
    /// Every supplied byte was consumed.
    Complete,
    /// The record callback requested a stop.
    Stopped,
    /// The operation's cancellation generation became stale.
    Cancelled,
}

/// Progress made by one incremental scanner call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScanProgress {
    consumed: usize,
    status: ScanStatus,
}

impl ScanProgress {
    /// Returns how many bytes from the supplied chunk became scanner state.
    #[must_use]
    pub const fn consumed(self) -> usize {
        self.consumed
    }

    /// Returns why control came back to the caller.
    #[must_use]
    pub const fn status(self) -> ScanStatus {
        self.status
    }
}

/// A scanner failure independent of file contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScanError {
    /// The absolute byte position exceeded `u64::MAX`.
    OffsetOverflow,
}

impl fmt::Display for ScanError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("scanner byte offset overflowed u64")
    }
}

impl std::error::Error for ScanError {}

/// A content diagnostic found when a CSV stream ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CsvDiagnostic {
    kind: CsvDiagnosticKind,
    offset: u64,
    record_start: u64,
}

impl CsvDiagnostic {
    /// Returns the diagnostic category.
    #[must_use]
    pub const fn kind(self) -> CsvDiagnosticKind {
        self.kind
    }

    /// Returns the end-of-input offset at which the issue was confirmed.
    #[must_use]
    pub const fn offset(self) -> u64 {
        self.offset
    }

    /// Returns the byte offset at which the malformed record starts.
    #[must_use]
    pub const fn record_start(self) -> u64 {
        self.record_start
    }
}

/// Kinds of end-of-input CSV diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CsvDiagnosticKind {
    /// Input ended while a quoted field was still open.
    UnterminatedQuotedField,
}

/// Final state returned after consuming a CSV scanner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CsvFinish {
    emitted: usize,
    stopped: bool,
    diagnostic: Option<CsvDiagnostic>,
}

impl CsvFinish {
    /// Returns the number of records emitted during finalization.
    #[must_use]
    pub const fn emitted(self) -> usize {
        self.emitted
    }

    /// Reports whether the callback stopped finalization.
    #[must_use]
    pub const fn stopped(self) -> bool {
        self.stopped
    }

    /// Returns an unterminated-quote diagnostic, when present.
    #[must_use]
    pub const fn diagnostic(self) -> Option<CsvDiagnostic> {
        self.diagnostic
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CsvState {
    FieldStart,
    Unquoted,
    Quoted,
    QuoteClosed,
}

/// The CSV state after one byte, by a dialect's quote rules: a quote opens
/// a field only at its start, and a doubled quote inside one escapes a
/// quote. Line ends outside quotes are left to the scanner. A macro, so the
/// scanner's hot loop keeps this match inline, as it was measured; a call,
/// even an inlined one, made the loop slower.
macro_rules! csv_state_after {
    ($state:expr, $byte:expr, $dialect:expr) => {
        match ($state, $byte) {
            (CsvState::FieldStart, value) if value == $dialect.quote => CsvState::Quoted,
            (CsvState::FieldStart, value) if value == $dialect.delimiter => CsvState::FieldStart,
            (CsvState::Unquoted, value) if value == $dialect.delimiter => CsvState::FieldStart,
            (CsvState::Quoted, value) if value == $dialect.quote => CsvState::QuoteClosed,
            (CsvState::Quoted, _) => CsvState::Quoted,
            (CsvState::QuoteClosed, value) if value == $dialect.quote => CsvState::Quoted,
            (CsvState::QuoteClosed, value) if value == $dialect.delimiter => CsvState::FieldStart,
            (CsvState::FieldStart | CsvState::Unquoted | CsvState::QuoteClosed, _) => {
                CsvState::Unquoted
            }
        }
    };
}

impl CsvState {
    /// The state after `byte`; see `csv_state_after`.
    #[allow(
        clippy::match_same_arms,
        reason = "the arms and their order are the scanner's hot loop as it was measured"
    )]
    const fn after(self, byte: u8, dialect: CsvDialect) -> Self {
        csv_state_after!(self, byte, dialect)
    }
}

/// Counts the fields of one record's bytes by `dialect`'s quote rules, the
/// rules the scanner follows, and calls `on_delimiter` with the index of
/// each delimiter outside quotes.
pub(crate) fn count_fields(
    record: &[u8],
    dialect: CsvDialect,
    mut on_delimiter: impl FnMut(usize),
) -> usize {
    let mut state = CsvState::FieldStart;
    let mut fields = 1_usize;
    for (index, byte) in record.iter().enumerate() {
        state = state.after(*byte, dialect);
        if state == CsvState::FieldStart {
            fields = fields.saturating_add(1);
            on_delimiter(index);
        }
    }
    fields
}

/// The UTF-8 byte order mark. At byte 0 of a file it is not data: both
/// scanners consume it before the first record, so no record, and so no
/// field, sort key or Find match, includes it.
const UTF8_BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];

/// Where the first record starts after a byte order mark.
pub(crate) const UTF8_BOM_BYTES: u64 = 3;
const _: () = assert!(UTF8_BOM.len() as u64 == UTF8_BOM_BYTES);

/// A scanner's progress through a byte order mark at byte 0.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MarkCheck {
    /// The scanner started after byte 0, or the check has ended.
    Done,
    /// This many bytes of the mark have matched so far.
    Matched(usize),
}

/// What the bytes at the start of a chunk said about a byte order mark.
enum MarkStep {
    /// They all matched; the mark may go on in the next chunk.
    Pending(usize),
    /// The mark ended after this many bytes of the chunk.
    Mark(usize),
    /// This is not a mark. The chunk's first bytes up to the count matched,
    /// and they and the earlier matched bytes are data.
    Data(usize, &'static [u8]),
}

impl MarkCheck {
    const fn at(offset: u64) -> Self {
        if offset == 0 {
            Self::Matched(0)
        } else {
            Self::Done
        }
    }

    fn advance(&mut self, chunk: &[u8]) -> MarkStep {
        let Self::Matched(mut matched) = *self else {
            return MarkStep::Pending(0);
        };
        let mut taken = 0;
        while let (Some(byte), Some(expected)) = (chunk.get(taken), UTF8_BOM.get(matched)) {
            if byte != expected {
                *self = Self::Done;
                return MarkStep::Data(taken, UTF8_BOM.get(..matched).unwrap_or_default());
            }
            matched += 1;
            taken += 1;
            if matched == UTF8_BOM.len() {
                *self = Self::Done;
                return MarkStep::Mark(taken);
            }
        }
        *self = Self::Matched(matched);
        MarkStep::Pending(taken)
    }

    /// At the end of the input, an unfinished mark's bytes are data.
    fn finish(&mut self) -> &'static [u8] {
        let matched = match *self {
            Self::Matched(matched) => matched,
            Self::Done => 0,
        };
        *self = Self::Done;
        UTF8_BOM.get(..matched).unwrap_or_default()
    }
}

/// Incrementally discovers CSV/TSV record boundaries without retaining fields.
#[derive(Clone, Debug)]
pub struct CsvBoundaryScanner {
    dialect: CsvDialect,
    state: CsvState,
    offset: u64,
    record_start: u64,
    pending_cr_end: Option<u64>,
    mark: MarkCheck,
}

impl CsvBoundaryScanner {
    /// Creates a scanner positioned at byte zero and a record boundary.
    #[must_use]
    pub const fn new(dialect: CsvDialect) -> Self {
        Self::at_offset(dialect, 0)
    }

    /// Creates a scanner at a known record-start checkpoint. At byte 0 it
    /// skips a UTF-8 byte order mark before the first record.
    #[must_use]
    pub const fn at_offset(dialect: CsvDialect, offset: u64) -> Self {
        Self {
            dialect,
            state: CsvState::FieldStart,
            offset,
            record_start: offset,
            pending_cr_end: None,
            mark: MarkCheck::at(offset),
        }
    }

    /// Returns the absolute position immediately after all consumed bytes.
    #[must_use]
    pub const fn offset(&self) -> u64 {
        self.offset
    }

    /// Scans a chunk and calls `emit` once per complete logical record.
    ///
    /// # Errors
    ///
    /// Returns [`ScanError::OffsetOverflow`] if the absolute position cannot be
    /// represented by `u64`.
    pub fn feed<F>(&mut self, chunk: &[u8], emit: F) -> Result<ScanProgress, ScanError>
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        self.feed_inner(chunk, None, emit)
    }

    /// Scans a chunk while periodically observing a cancellation generation.
    ///
    /// `check_every` bounds cancellation latency in processed bytes. A cancelled
    /// call leaves the first unconsumed byte untouched so callers may restart
    /// from the returned count.
    ///
    /// # Errors
    ///
    /// Returns [`ScanError::OffsetOverflow`] if the absolute position cannot be
    /// represented by `u64`.
    pub fn feed_cancellable<F>(
        &mut self,
        chunk: &[u8],
        token: &CancellationToken,
        generation: CancellationGeneration,
        check_every: NonZeroUsize,
        emit: F,
    ) -> Result<ScanProgress, ScanError>
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        self.feed_inner(
            chunk,
            Some(CancelCheck {
                token,
                generation,
                every: check_every.get(),
            }),
            emit,
        )
    }

    fn feed_inner<F>(
        &mut self,
        chunk: &[u8],
        cancel: Option<CancelCheck<'_>>,
        emit: F,
    ) -> Result<ScanProgress, ScanError>
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        if self.mark == MarkCheck::Done {
            return self.scan(chunk, cancel, emit);
        }
        if cancel.is_some_and(|check| check.token.is_cancelled(check.generation)) {
            return Ok(ScanProgress {
                consumed: 0,
                status: ScanStatus::Cancelled,
            });
        }
        let taken = self.skip_mark(chunk)?;
        let rest = self.scan(chunk.get(taken..).unwrap_or_default(), cancel, emit)?;
        Ok(ScanProgress {
            consumed: taken + rest.consumed,
            status: rest.status,
        })
    }

    /// Scans a chunk, after any byte order mark, and emits its records.
    fn scan<F>(
        &mut self,
        chunk: &[u8],
        cancel: Option<CancelCheck<'_>>,
        mut emit: F,
    ) -> Result<ScanProgress, ScanError>
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        let mut position = ScanPosition::default();
        loop {
            let status = match self.next_record(chunk, cancel, &mut position)? {
                ScanStep::Record(span) if emit(span) == EmitControl::Continue => continue,
                ScanStep::Record(_) => ScanStatus::Stopped,
                ScanStep::End(status) => status,
            };
            return Ok(ScanProgress {
                consumed: position.consumed,
                status,
            });
        }
    }

    /// The scanner's loop: consumes bytes until one record completes or the
    /// chunk ends. It is not generic, so every caller of `feed` shares it.
    fn next_record(
        &mut self,
        chunk: &[u8],
        cancel: Option<CancelCheck<'_>>,
        position: &mut ScanPosition,
    ) -> Result<ScanStep, ScanError> {
        while position.consumed < chunk.len() {
            #[cfg(test)]
            tests::count_pass();
            if position.is_cancelled(cancel) {
                return Ok(ScanStep::End(ScanStatus::Cancelled));
            }

            let byte = chunk[position.consumed];
            if let Some(record_end) = self.pending_cr_end.take() {
                if byte == b'\n' {
                    self.consume(1, position)?;
                }
                return Ok(self.complete_record(record_end));
            }

            let mut run = 1;
            match self.state {
                // Only a quote can change anything inside a quoted field.
                CsvState::Quoted if byte != self.dialect.quote => {
                    let quote = self.dialect.quote;
                    run = plain_run(position.rest(chunk), quote, quote, quote);
                }
                CsvState::Quoted => self.state = CsvState::QuoteClosed,
                _ if byte == b'\r' => self.pending_cr_end = Some(self.offset),
                _ if byte == b'\n' => {
                    let record_end = self.offset;
                    self.consume(1, position)?;
                    return Ok(self.complete_record(record_end));
                }
                // Outside quotes the bytes before the next quote or line end
                // are fields and their delimiters. Step over them at once, up
                // to the next check: only the last of them says whether the
                // next byte starts a field.
                _ if byte != self.dialect.quote => {
                    let rest = position.rest(chunk);
                    run = plain_run(rest, self.dialect.quote, b'\r', b'\n');
                    let last = rest.get(run.wrapping_sub(1)).copied().unwrap_or(byte);
                    self.state = if last == self.dialect.delimiter {
                        CsvState::FieldStart
                    } else {
                        CsvState::Unquoted
                    };
                }
                state => self.state = csv_state_after!(state, byte, self.dialect),
            }
            self.consume(run, position)?;
        }
        Ok(ScanStep::End(ScanStatus::Complete))
    }

    /// Consumes a byte order mark, or the part of one, at the start of
    /// `chunk`. Bytes that turn out not to be a mark are data, and the
    /// fields they start take them in.
    fn skip_mark(&mut self, chunk: &[u8]) -> Result<usize, ScanError> {
        let step = self.mark.advance(chunk);
        let (MarkStep::Pending(taken) | MarkStep::Mark(taken) | MarkStep::Data(taken, _)) = step;
        advance_offset(&mut self.offset, taken)?;
        match step {
            MarkStep::Mark(_) => self.record_start = self.offset,
            MarkStep::Data(_, data) => {
                for byte in data {
                    self.state = self.state.after(*byte, self.dialect);
                }
            }
            MarkStep::Pending(_) => {}
        }
        Ok(taken)
    }

    /// Consumes the scanner, emits a final unterminated record, and diagnoses an
    /// open quoted field without attempting content repair.
    pub fn finish<F>(mut self, mut emit: F) -> CsvFinish
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        for byte in self.mark.finish() {
            self.state = self.state.after(*byte, self.dialect);
        }
        let diagnostic = (self.state == CsvState::Quoted).then_some(CsvDiagnostic {
            kind: CsvDiagnosticKind::UnterminatedQuotedField,
            offset: self.offset,
            record_start: self.record_start,
        });
        let mut emitted = 0;

        if let Some(record_end) = self.pending_cr_end.take() {
            emitted += 1;
            let stopped = matches!(
                self.complete_record(record_end),
                ScanStep::Record(span) if emit(span) == EmitControl::Stop
            );
            return CsvFinish {
                emitted,
                stopped,
                diagnostic,
            };
        }

        if self.record_start < self.offset {
            emitted += 1;
            let span = RecordSpan::new(self.record_start, self.offset)
                .unwrap_or_else(|_| unreachable!("scanner offsets are monotonic"));
            let stopped = emit(span) == EmitControl::Stop;
            return CsvFinish {
                emitted,
                stopped,
                diagnostic,
            };
        }

        CsvFinish {
            emitted,
            stopped: false,
            diagnostic,
        }
    }

    /// Moves past `bytes` of the chunk.
    fn consume(&mut self, bytes: usize, position: &mut ScanPosition) -> Result<(), ScanError> {
        advance_offset(&mut self.offset, bytes)?;
        position.consumed += bytes;
        Ok(())
    }

    /// Ends the record at `end`; the next one starts at the offset.
    fn complete_record(&mut self, end: u64) -> ScanStep {
        let span = RecordSpan::new(self.record_start, end)
            .unwrap_or_else(|_| unreachable!("scanner offsets are monotonic"));
        self.record_start = self.offset;
        self.state = CsvState::FieldStart;
        ScanStep::Record(span)
    }
}

#[derive(Clone, Copy)]
struct CancelCheck<'a> {
    token: &'a CancellationToken,
    generation: CancellationGeneration,
    every: usize,
}

/// Where a scanner is in its chunk, and where it next looks at the token.
#[derive(Default)]
struct ScanPosition {
    consumed: usize,
    next_check: usize,
}

impl ScanPosition {
    /// Looks at the token when a check is due at this byte.
    fn is_cancelled(&mut self, cancel: Option<CancelCheck<'_>>) -> bool {
        if self.consumed != self.next_check {
            return false;
        }
        let Some(check) = cancel else {
            self.next_check = usize::MAX;
            return false;
        };
        if check.token.is_cancelled(check.generation) {
            return true;
        }
        self.next_check = self.next_check.saturating_add(check.every);
        false
    }

    /// The unconsumed bytes before the next check.
    fn rest<'a>(&self, chunk: &'a [u8]) -> &'a [u8] {
        chunk
            .get(self.consumed..self.next_check.min(chunk.len()))
            .unwrap_or_default()
    }
}

/// What a scanner's loop came to.
enum ScanStep {
    Record(RecordSpan),
    End(ScanStatus),
}

/// How many bytes at the start of `rest` are none of the three. It tests
/// eight bytes at a time.
fn plain_run(rest: &[u8], first: u8, second: u8, third: u8) -> usize {
    let (words, tail) = rest.as_chunks::<8>();
    let [one, two, three] = [first, second, third].map(|byte| u64::from_ne_bytes([byte; 8]));
    let mut run = 0;
    for word in words {
        let word = u64::from_le_bytes(*word);
        let found = zero_bytes(word ^ one) | zero_bytes(word ^ two) | zero_bytes(word ^ three);
        if found != 0 {
            // The lowest mark is exact, and the lowest byte comes first.
            return run + (found.trailing_zeros() / 8) as usize;
        }
        run += 8;
    }
    run + tail
        .iter()
        .position(|byte| *byte == first || *byte == second || *byte == third)
        .unwrap_or(tail.len())
}

/// A word whose top bit is set in each zero byte of `word`. A byte above a
/// zero byte can be marked too; the lowest mark is always a zero byte.
const fn zero_bytes(word: u64) -> u64 {
    const LOW: u64 = u64::from_ne_bytes([0x01; 8]);
    const HIGH: u64 = u64::from_ne_bytes([0x80; 8]);
    word.wrapping_sub(LOW) & !word & HIGH
}

/// Moves a scanner's offset past `bytes`, or to the last offset when they
/// go beyond it.
fn advance_offset(offset: &mut u64, bytes: usize) -> Result<(), ScanError> {
    let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
    let room = u64::MAX - *offset;
    *offset += bytes.min(room);
    if bytes > room {
        return Err(ScanError::OffsetOverflow);
    }
    Ok(())
}

/// Final state returned after consuming a line scanner.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LineFinish {
    emitted: usize,
    stopped: bool,
}

impl LineFinish {
    /// Returns the number of records emitted during finalization.
    #[must_use]
    pub const fn emitted(self) -> usize {
        self.emitted
    }

    /// Reports whether the callback stopped finalization.
    #[must_use]
    pub const fn stopped(self) -> bool {
        self.stopped
    }
}

/// Incrementally discovers CR, LF, and CRLF-delimited line boundaries.
#[derive(Clone, Debug)]
pub struct LineBoundaryScanner {
    offset: u64,
    record_start: u64,
    pending_cr_end: Option<u64>,
    mark: MarkCheck,
}

impl LineBoundaryScanner {
    /// Creates a scanner at byte zero.
    #[must_use]
    pub const fn new() -> Self {
        Self::at_offset(0)
    }

    /// Creates a scanner at a known line boundary. At byte 0 it skips a
    /// UTF-8 byte order mark before the first line.
    #[must_use]
    pub const fn at_offset(offset: u64) -> Self {
        Self {
            offset,
            record_start: offset,
            pending_cr_end: None,
            mark: MarkCheck::at(offset),
        }
    }

    #[must_use]
    pub const fn offset(&self) -> u64 {
        self.offset
    }

    /// Scans a line-oriented chunk.
    ///
    /// # Errors
    ///
    /// Returns [`ScanError::OffsetOverflow`] if the absolute position cannot be
    /// represented by `u64`.
    pub fn feed<F>(&mut self, chunk: &[u8], emit: F) -> Result<ScanProgress, ScanError>
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        self.feed_inner(chunk, None, emit)
    }

    /// Scans a line-oriented chunk with cooperative cancellation.
    ///
    /// # Errors
    ///
    /// Returns [`ScanError::OffsetOverflow`] if the absolute position cannot be
    /// represented by `u64`.
    pub fn feed_cancellable<F>(
        &mut self,
        chunk: &[u8],
        token: &CancellationToken,
        generation: CancellationGeneration,
        check_every: NonZeroUsize,
        emit: F,
    ) -> Result<ScanProgress, ScanError>
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        self.feed_inner(
            chunk,
            Some(CancelCheck {
                token,
                generation,
                every: check_every.get(),
            }),
            emit,
        )
    }

    fn feed_inner<F>(
        &mut self,
        chunk: &[u8],
        cancel: Option<CancelCheck<'_>>,
        emit: F,
    ) -> Result<ScanProgress, ScanError>
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        if self.mark == MarkCheck::Done {
            return self.scan(chunk, cancel, emit);
        }
        if cancel.is_some_and(|check| check.token.is_cancelled(check.generation)) {
            return Ok(ScanProgress {
                consumed: 0,
                status: ScanStatus::Cancelled,
            });
        }
        // Bytes that turn out not to be a mark are already in the line.
        let step = self.mark.advance(chunk);
        let (MarkStep::Pending(taken) | MarkStep::Mark(taken) | MarkStep::Data(taken, _)) = step;
        advance_offset(&mut self.offset, taken)?;
        if matches!(step, MarkStep::Mark(_)) {
            self.record_start = self.offset;
        }
        let rest = self.scan(chunk.get(taken..).unwrap_or_default(), cancel, emit)?;
        Ok(ScanProgress {
            consumed: taken + rest.consumed,
            status: rest.status,
        })
    }

    /// Scans a chunk, after any byte order mark, and emits its records.
    fn scan<F>(
        &mut self,
        chunk: &[u8],
        cancel: Option<CancelCheck<'_>>,
        mut emit: F,
    ) -> Result<ScanProgress, ScanError>
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        let mut position = ScanPosition::default();
        loop {
            let status = match self.next_record(chunk, cancel, &mut position)? {
                ScanStep::Record(span) if emit(span) == EmitControl::Continue => continue,
                ScanStep::Record(_) => ScanStatus::Stopped,
                ScanStep::End(status) => status,
            };
            return Ok(ScanProgress {
                consumed: position.consumed,
                status,
            });
        }
    }

    /// The scanner's loop: consumes bytes until one line completes or the
    /// chunk ends. It is not generic, so every caller of `feed` shares it.
    fn next_record(
        &mut self,
        chunk: &[u8],
        cancel: Option<CancelCheck<'_>>,
        position: &mut ScanPosition,
    ) -> Result<ScanStep, ScanError> {
        while position.consumed < chunk.len() {
            #[cfg(test)]
            tests::count_pass();
            if position.is_cancelled(cancel) {
                return Ok(ScanStep::End(ScanStatus::Cancelled));
            }

            let byte = chunk[position.consumed];
            if let Some(record_end) = self.pending_cr_end.take() {
                if byte == b'\n' {
                    self.consume(1, position)?;
                }
                return Ok(self.complete_record(record_end));
            }

            let mut run = 1;
            match byte {
                b'\r' => self.pending_cr_end = Some(self.offset),
                b'\n' => {
                    let record_end = self.offset;
                    self.consume(1, position)?;
                    return Ok(self.complete_record(record_end));
                }
                // Step over the bytes before the next line end at once, up
                // to the next check.
                _ => run = plain_run(position.rest(chunk), b'\r', b'\n', b'\n'),
            }
            self.consume(run, position)?;
        }
        Ok(ScanStep::End(ScanStatus::Complete))
    }

    /// Consumes the scanner and emits a final unterminated line.
    pub fn finish<F>(mut self, mut emit: F) -> LineFinish
    where
        F: FnMut(RecordSpan) -> EmitControl,
    {
        // An unfinished mark's bytes are already in the line.
        self.mark.finish();
        if let Some(record_end) = self.pending_cr_end.take() {
            let stopped = matches!(
                self.complete_record(record_end),
                ScanStep::Record(span) if emit(span) == EmitControl::Stop
            );
            return LineFinish {
                emitted: 1,
                stopped,
            };
        }
        if self.record_start < self.offset {
            let span = RecordSpan::new(self.record_start, self.offset)
                .unwrap_or_else(|_| unreachable!("scanner offsets are monotonic"));
            return LineFinish {
                emitted: 1,
                stopped: emit(span) == EmitControl::Stop,
            };
        }
        LineFinish {
            emitted: 0,
            stopped: false,
        }
    }

    /// Moves past `bytes` of the chunk.
    fn consume(&mut self, bytes: usize, position: &mut ScanPosition) -> Result<(), ScanError> {
        advance_offset(&mut self.offset, bytes)?;
        position.consumed += bytes;
        Ok(())
    }

    /// Ends the record at `end`; the next one starts at the offset.
    fn complete_record(&mut self, end: u64) -> ScanStep {
        let span = RecordSpan::new(self.record_start, end)
            .unwrap_or_else(|_| unreachable!("scanner offsets are monotonic"));
        self.record_start = self.offset;
        ScanStep::Record(span)
    }
}

impl Default for LineBoundaryScanner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CsvBoundaryScanner, CsvDiagnosticKind, CsvDialect, EmitControl, LineBoundaryScanner,
        ScanError, ScanStatus,
    };
    use crate::{CancellationToken, RecordSpan};
    use std::num::NonZeroUsize;

    std::thread_local! {
        /// Passes of a scanner's loop on this thread.
        static PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    pub(super) fn count_pass() {
        PASSES.with(|passes| passes.set(passes.get() + 1));
    }

    #[test]
    fn a_run_of_plain_bytes_takes_one_pass_per_cancellation_check() -> Result<(), ScanError> {
        let token = CancellationToken::new();
        let every = NonZeroUsize::new(16 * 1_024).unwrap_or(NonZeroUsize::MIN);
        let mut unquoted = vec![b'u'; 64 * 1_024];
        unquoted.push(b'\n');
        let mut quoted = vec![b'q'; 64 * 1_024];
        quoted[0] = b'"';
        quoted.extend_from_slice(b"\"\n");
        for input in [unquoted, quoted] {
            PASSES.set(0);
            let mut records = 0;
            CsvBoundaryScanner::new(CsvDialect::csv()).feed_cancellable(
                &input,
                &token,
                token.snapshot(),
                every,
                |_| {
                    records += 1;
                    EmitControl::Continue
                },
            )?;
            assert_eq!(records, 1);
            assert!(PASSES.get() <= 9, "{} CSV passes", PASSES.get());

            PASSES.set(0);
            LineBoundaryScanner::new().feed_cancellable(
                &input,
                &token,
                token.snapshot(),
                every,
                |_| {
                    records += 1;
                    EmitControl::Continue
                },
            )?;
            assert_eq!(records, 2);
            assert!(PASSES.get() <= 7, "{} line passes", PASSES.get());
        }
        Ok(())
    }

    #[test]
    fn delimiters_outside_quotes_do_not_end_a_run() -> Result<(), ScanError> {
        let mut input = b"ab,".repeat(1_000);
        input.extend_from_slice(b"\"q,\nq\",z\n");
        PASSES.set(0);
        let mut spans = Vec::new();
        CsvBoundaryScanner::new(CsvDialect::csv()).feed(&input, |span| {
            spans.push(span);
            EmitControl::Continue
        })?;
        assert_eq!(spans.len(), 1);
        assert!(PASSES.get() <= 8, "{} passes", PASSES.get());
        Ok(())
    }

    #[test]
    fn a_plain_run_ends_at_the_first_of_the_three_wherever_it_is() {
        for length in 0..40 {
            let plain = vec![b'a'; length];
            assert_eq!(super::plain_run(&plain, b'"', b'\r', b'\n'), length);
            for at in 0..length {
                for found in *b"\"\r\n" {
                    // The bytes one above a match are the ones a word test
                    // can mark by mistake.
                    let mut bytes = vec![found + 1; length];
                    bytes[at] = found;
                    if at + 1 < length {
                        bytes[at + 1] = b'\n';
                    }
                    assert_eq!(super::plain_run(&bytes, b'"', b'\r', b'\n'), at);
                }
            }
        }
    }

    #[test]
    fn a_run_that_passes_the_last_offset_stops_there() {
        for input in [b"abcdef".as_slice(), b"\"bcdef"] {
            let start = u64::MAX - 4;
            let mut csv = CsvBoundaryScanner::at_offset(CsvDialect::csv(), start);
            assert_eq!(
                csv.feed(input, |_| EmitControl::Continue),
                Err(ScanError::OffsetOverflow)
            );
            assert_eq!(csv.offset(), u64::MAX);
            let mut lines = LineBoundaryScanner::at_offset(start);
            assert_eq!(
                lines.feed(input, |_| EmitControl::Continue),
                Err(ScanError::OffsetOverflow)
            );
            assert_eq!(lines.offset(), u64::MAX);
        }
    }

    fn csv_spans(
        input: &[u8],
        chunk_size: usize,
    ) -> Result<(Vec<RecordSpan>, Option<CsvDiagnosticKind>), ScanError> {
        let mut scanner = CsvBoundaryScanner::new(CsvDialect::csv());
        let mut spans = Vec::new();
        for chunk in input.chunks(chunk_size) {
            let progress = scanner.feed(chunk, |span| {
                spans.push(span);
                EmitControl::Continue
            })?;
            assert_eq!(progress.status(), ScanStatus::Complete);
            assert_eq!(progress.consumed(), chunk.len());
        }
        let finish = scanner.finish(|span| {
            spans.push(span);
            EmitControl::Continue
        });
        Ok((spans, finish.diagnostic().map(super::CsvDiagnostic::kind)))
    }

    fn line_spans(input: &[u8], chunk_size: usize) -> Result<Vec<RecordSpan>, ScanError> {
        let mut scanner = LineBoundaryScanner::new();
        let mut spans = Vec::new();
        for chunk in input.chunks(chunk_size) {
            scanner.feed(chunk, |span| {
                spans.push(span);
                EmitControl::Continue
            })?;
        }
        scanner.finish(|span| {
            spans.push(span);
            EmitControl::Continue
        });
        Ok(spans)
    }

    #[test]
    fn csv_boundaries_are_identical_for_every_chunk_size() -> Result<(), Box<dyn std::error::Error>>
    {
        let input = b"a,b\r\n\"multi\r\nline\",\"escaped \"\"quote\"\"\"\n\rbare,cr\rlast,";
        let baseline = csv_spans(input, input.len())?;
        for chunk_size in 1..=input.len() {
            assert_eq!(csv_spans(input, chunk_size)?, baseline);
        }
        let mut rows = Vec::new();
        for span in &baseline.0 {
            let start = usize::try_from(span.start())?;
            let end = usize::try_from(span.end())?;
            rows.push(&input[start..end]);
        }
        assert_eq!(
            rows,
            vec![
                &b"a,b"[..],
                &b"\"multi\r\nline\",\"escaped \"\"quote\"\"\""[..],
                &b""[..],
                &b"bare,cr"[..],
                &b"last,"[..]
            ]
        );
        Ok(())
    }

    #[test]
    fn unterminated_quote_is_reported_at_eof_for_every_chunk_size() -> Result<(), ScanError> {
        let input = b"ok\n\"never\nclosed";
        for chunk_size in 1..=input.len() {
            let (spans, diagnostic) = csv_spans(input, chunk_size)?;
            assert_eq!(spans.len(), 2);
            assert_eq!(diagnostic, Some(CsvDiagnosticKind::UnterminatedQuotedField));
        }
        Ok(())
    }

    #[test]
    fn line_boundaries_are_identical_for_every_chunk_size() -> Result<(), ScanError> {
        let input = b"one\r\ntwo\n\rthree\rfour";
        let baseline = line_spans(input, input.len())?;
        for chunk_size in 1..=input.len() {
            assert_eq!(line_spans(input, chunk_size)?, baseline);
        }
        Ok(())
    }

    fn records<'a>(input: &'a [u8], spans: &[RecordSpan]) -> Vec<&'a [u8]> {
        spans
            .iter()
            .map(|span| {
                let start = usize::try_from(span.start()).unwrap_or(usize::MAX);
                let end = usize::try_from(span.end()).unwrap_or(usize::MAX);
                input.get(start..end).unwrap_or_default()
            })
            .collect()
    }

    /// A UTF-8 byte order mark at byte 0 belongs to no record, however the
    /// input is split into chunks, so a quote right after it opens a field.
    #[test]
    fn a_byte_order_mark_is_not_part_of_the_first_csv_record() -> Result<(), ScanError> {
        let input = b"\xEF\xBB\xBF\"a,b\",c\n\"line1\nline2\",x\nlast";
        for chunk_size in 1..=input.len() {
            let (spans, diagnostic) = csv_spans(input, chunk_size)?;
            assert_eq!(diagnostic, None, "chunk size {chunk_size}");
            assert_eq!(
                records(input, &spans),
                vec![&b"\"a,b\",c"[..], &b"\"line1\nline2\",x"[..], &b"last"[..]],
                "chunk size {chunk_size}"
            );
            assert_eq!(spans[0].start(), 3, "chunk size {chunk_size}");
        }
        Ok(())
    }

    #[test]
    fn a_byte_order_mark_is_not_part_of_the_first_line() -> Result<(), ScanError> {
        let input = b"\xEF\xBB\xBFfirst\r\nsecond";
        for chunk_size in 1..=input.len() {
            let spans = line_spans(input, chunk_size)?;
            assert_eq!(
                records(input, &spans),
                vec![&b"first"[..], &b"second"[..]],
                "chunk size {chunk_size}"
            );
        }
        Ok(())
    }

    /// Only the whole mark at byte 0 is skipped. Part of one, or one later
    /// in the file, is data like any other byte, so a quote after part of
    /// one does not open a field.
    #[test]
    fn other_byte_order_mark_bytes_stay_data() -> Result<(), ScanError> {
        let cases: [(&[u8], &[&[u8]]); 6] = [
            (b"\xEF\xBBx,y\n", &[b"\xEF\xBBx,y"]),
            (b"\xEF\"q\nr\"\n", &[b"\xEF\"q", b"r\""]),
            (b"\xEF", &[b"\xEF"]),
            (b"\xEF\xBB", &[b"\xEF\xBB"]),
            (b"x\n\xEF\xBB\xBFy\n", &[b"x", b"\xEF\xBB\xBFy"]),
            (b"\xEF\xBB\xBF\xEF\xBB\xBF\n", &[b"\xEF\xBB\xBF"]),
        ];
        for (input, expected) in cases {
            for chunk_size in 1..=input.len() {
                let (spans, _) = csv_spans(input, chunk_size)?;
                assert_eq!(
                    records(input, &spans),
                    expected,
                    "{input:?} by {chunk_size}"
                );
                let lines = line_spans(input, chunk_size)?;
                assert_eq!(lines.len(), expected.len(), "{input:?} by {chunk_size}");
            }
        }
        // A scanner resumed at a checkpoint after byte 0 never skips bytes.
        let mut resumed = CsvBoundaryScanner::at_offset(CsvDialect::csv(), 10);
        let mut spans = Vec::new();
        resumed.feed(b"\xEF\xBB\xBFa\n", |span| {
            spans.push(span);
            EmitControl::Continue
        })?;
        assert_eq!(spans.len(), 1);
        assert_eq!((spans[0].start(), spans[0].end()), (10, 14));
        Ok(())
    }

    #[test]
    fn a_file_holding_only_a_byte_order_mark_has_no_records() -> Result<(), ScanError> {
        for chunk_size in 1..=3 {
            assert_eq!(csv_spans(b"\xEF\xBB\xBF", chunk_size)?.0, Vec::new());
            assert_eq!(line_spans(b"\xEF\xBB\xBF", chunk_size)?, Vec::new());
            let (spans, _) = csv_spans(b"\xEF\xBB\xBF\n", chunk_size)?;
            assert_eq!(spans.len(), 1);
            assert_eq!(spans[0].start(), 3);
            assert_eq!(spans[0].len(), 0);
        }
        Ok(())
    }

    #[test]
    fn a_stale_generation_consumes_nothing_before_a_byte_order_mark() -> Result<(), ScanError> {
        let token = crate::CancellationToken::new();
        let stale = token.snapshot();
        token.cancel();
        let check = std::num::NonZeroUsize::MIN;
        let mut scanner = CsvBoundaryScanner::new(CsvDialect::csv());
        let progress =
            scanner.feed_cancellable(b"\xEF\xBB\xBFa\n", &token, stale, check, |_| {
                EmitControl::Continue
            })?;
        assert_eq!(progress.status(), ScanStatus::Cancelled);
        assert_eq!(progress.consumed(), 0);
        assert_eq!(scanner.offset(), 0);
        let mut lines = LineBoundaryScanner::new();
        let progress = lines.feed_cancellable(b"\xEF\xBB\xBFa\n", &token, stale, check, |_| {
            EmitControl::Continue
        })?;
        assert_eq!(progress.consumed(), 0);
        Ok(())
    }
}
