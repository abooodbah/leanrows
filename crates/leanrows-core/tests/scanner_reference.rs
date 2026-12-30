//! The record scanners against a scanner that looks at one byte at a time.
//!
//! The scanners step over whole runs and test eight bytes at once. These
//! inputs are full of the bytes that end a run and of bytes that look like
//! them, with lengths, chunk edges and starts around every multiple of eight.

use leanrows_core::{
    CancellationToken, CsvBoundaryScanner, CsvDialect, EmitControl, LineBoundaryScanner,
};
use std::num::NonZeroUsize;

/// What a scan says about its input.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct Found {
    /// Each record's first byte and the byte after its last.
    records: Vec<(u64, u64)>,
    /// Where the input ended and its last record began, in an open quote.
    open_quote: Option<(u64, u64)>,
}

/// One input and how it reaches the scanner.
#[derive(Debug)]
struct Case {
    /// `None` for a line file.
    delimiter: Option<u8>,
    bytes: Vec<u8>,
    /// Where the bytes start in the file.
    offset: u64,
    /// The size of each read, and where in its buffer it lies.
    reads: Vec<(usize, usize)>,
    /// After how many records the callback stops, again and again.
    stop_after: usize,
    check_every: NonZeroUsize,
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// A number below `end`.
    fn below(&mut self, end: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(end).unwrap_or(1)).unwrap_or(0)
    }

    fn byte(&mut self, delimiter: u8) -> u8 {
        let any = self.next().to_le_bytes()[0];
        match self.below(16) {
            0..=2 => b'"',
            3 => b'\r',
            4 => b'\n',
            5..=7 => delimiter,
            8 => 0,
            9..=10 => any | 0x80,
            // Next to the bytes that end a run, with and without the top bit.
            11 => [b'!', b'#', 0x0b, 0x0c, 0x0e, 0x09, 0x8a, 0x8d, 0xa2][self.below(9)],
            12 => any,
            _ => b'a',
        }
    }

    fn case(&mut self) -> Case {
        let delimiter = [Some(b','), Some(b'\t'), Some(b';'), Some(b'|'), None][self.below(5)];
        let near = |random: &mut Self, eights: usize| {
            (random.below(eights) * 8 + random.below(3)).saturating_sub(1)
        };
        let length = near(self, 13);
        let mut bytes = Vec::with_capacity(length + 40);
        if self.below(8) == 0 {
            bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF][..=self.below(3)]);
        }
        while bytes.len() < length {
            match self.below(12) {
                0 => {
                    let run = near(self, 5);
                    bytes.resize(bytes.len() + run, b'x');
                }
                1 => bytes.extend_from_slice(b"\r\n"),
                2 => bytes.extend_from_slice(b"\"\""),
                _ => bytes.push(self.byte(delimiter.unwrap_or(b','))),
            }
        }
        if self.below(6) == 0 {
            bytes.extend_from_slice(b"\n\"open");
        }
        let mut reads = Vec::new();
        let mut read = 0;
        while read < bytes.len() {
            let size = if self.below(3) == 0 {
                1 + self.below(3)
            } else {
                near(self, 9).max(1)
            }
            .min(bytes.len() - read);
            reads.push((size, self.below(8)));
            read += size;
        }
        Case {
            delimiter,
            bytes,
            offset: if self.below(2) == 0 {
                0
            } else {
                self.next() >> 20
            },
            reads,
            stop_after: 1 + self.below(6),
            check_every: NonZeroUsize::MIN.saturating_add(self.below(40)),
        }
    }
}

/// The rules, one byte at a time.
fn by_the_rules(case: &Case) -> Found {
    let bytes = &case.bytes;
    let at = |index: usize| case.offset + u64::try_from(index).unwrap_or(0);
    let mut found = Found::default();
    let mark = case.offset == 0 && bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let mut index = if mark { 3 } else { 0 };
    let mut start = index;
    // Whether a quote here opens a field, and whether one is open.
    let (mut may_open, mut open) = (true, false);
    while index < bytes.len() {
        let byte = bytes[index];
        if !open && (byte == b'\r' || byte == b'\n') {
            found.records.push((at(start), at(index)));
            if byte == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                index += 1;
            }
            start = index + 1;
            may_open = true;
        } else if case.delimiter.is_some() && byte == b'"' {
            // A quote right after a closing one goes on with the field.
            let opens = !open && may_open;
            may_open = open;
            open = opens;
        } else if !open {
            may_open = Some(byte) == case.delimiter;
        }
        index += 1;
    }
    if start < bytes.len() {
        found.records.push((at(start), at(bytes.len())));
    }
    found.open_quote = open.then(|| (at(bytes.len()), at(start)));
    found
}

/// Feeds the case's reads to a scanner's `feed_cancellable`, stopping and
/// going on as the case says, and collects its records. A macro, because the
/// scanners of the two kinds share no trait.
macro_rules! feed_case {
    ($case:expr, $scanner:expr, $token:expr, $control:ident) => {{
        let generation = $token.snapshot();
        let mut records = Vec::new();
        let mut read = 0;
        for (size, place) in &$case.reads {
            // The bytes around the read must not be looked at.
            let mut buffer = vec![b'"'; size + place + 16];
            buffer[*place..place + size].copy_from_slice(&$case.bytes[read..read + size]);
            let mut done = 0;
            while done < *size {
                let progress = $scanner
                    .feed_cancellable(
                        &buffer[place + done..place + size],
                        &$token,
                        generation,
                        $case.check_every,
                        |span| {
                            records.push((span.start(), span.end()));
                            if records.len() % $case.stop_after == 0 {
                                $control::Stop
                            } else {
                                $control::Continue
                            }
                        },
                    )
                    .map_err(|error| error.to_string())?;
                done += progress.consumed();
            }
            read += size;
        }
        records
    }};
}

fn scanned(case: &Case) -> Result<Found, String> {
    let token = CancellationToken::new();
    let Some(delimiter) = case.delimiter else {
        let mut scanner = LineBoundaryScanner::at_offset(case.offset);
        let mut records = feed_case!(case, scanner, token, EmitControl);
        scanner.finish(|span| {
            records.push((span.start(), span.end()));
            EmitControl::Continue
        });
        return Ok(Found {
            records,
            open_quote: None,
        });
    };
    let dialect = CsvDialect::new(delimiter, b'"').map_err(|error| error.to_string())?;
    let mut scanner = CsvBoundaryScanner::at_offset(dialect, case.offset);
    let mut records = feed_case!(case, scanner, token, EmitControl);
    let finish = scanner.finish(|span| {
        records.push((span.start(), span.end()));
        EmitControl::Continue
    });
    Ok(Found {
        records,
        open_quote: finish
            .diagnostic()
            .map(|open| (open.offset(), open.record_start())),
    })
}

#[test]
fn the_scanners_find_the_records_a_scan_of_every_byte_finds() -> Result<(), String> {
    let mut random = Random(0x5eed_2026_1230_0001);
    let (mut records, mut open_quotes) = (0, 0);
    for number in 0..60_000 {
        let case = random.case();
        let expected = by_the_rules(&case);
        assert_eq!(scanned(&case)?, expected, "case {number}: {case:?}");
        records += expected.records.len();
        open_quotes += usize::from(expected.open_quote.is_some());
    }
    // The inputs are worth something: many rows, and many open quotes.
    assert!(records > 200_000, "{records} records");
    assert!(open_quotes > 6_000, "{open_quotes} open quotes");
    Ok(())
}
