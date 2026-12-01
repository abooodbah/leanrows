//! Choosing the field separator of a `.csv` file from a bounded sample of
//! its first bytes. The rule is ADR 0006:
//!
//! 1. A first line `sep=` followed by one of the four separators decides.
//! 2. Otherwise each separator splits the sample's records into fields with
//!    the same quote rules the scanner uses. A record the sample cuts off
//!    and an empty record do not count, and only the first 256 records
//!    count. A separator fits when the most common field count is at least
//!    2 and at least 90% of the records have it.
//! 3. Among the separators that fit, the one with the larger share of
//!    records at that count wins. On a tie, a comma whose every use sits
//!    between two digits loses (decimal commas), then the separator that
//!    gives more fields wins, then the comma does.
//! 4. When nothing fits, a separator that splits at least 90% of the
//!    records into two or more fields wins if it is the only one that does:
//!    rows of different lengths, such as a header shorter than the data.
//! 5. Otherwise, or when two separators other than the comma tie all the
//!    way, the comma stays.

use crate::scan::count_fields;
use crate::{CsvBoundaryScanner, CsvDialect, EmitControl, RecordSpan, ScanStatus};
use core::cmp::Ordering;

/// The most bytes from the start of a file that separator detection reads.
pub const SEPARATOR_SAMPLE_BYTES: usize = 64 * 1_024;

/// The most records of the sample that count.
const SAMPLE_RECORDS: usize = 256;

/// A field separator that detection finds, or that the reader can choose.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Separator {
    Comma,
    Semicolon,
    Tab,
    Pipe,
}

impl Separator {
    /// Every separator, in the order detection weighs them and menus list
    /// them.
    pub const ALL: [Self; 4] = [Self::Comma, Self::Semicolon, Self::Tab, Self::Pipe];

    /// The separator's byte.
    #[must_use]
    pub const fn byte(self) -> u8 {
        match self {
            Self::Comma => b',',
            Self::Semicolon => b';',
            Self::Tab => b'\t',
            Self::Pipe => b'|',
        }
    }

    /// The separator whose byte is `byte`, if it is one of the four.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            b',' => Some(Self::Comma),
            b';' => Some(Self::Semicolon),
            b'\t' => Some(Self::Tab),
            b'|' => Some(Self::Pipe),
            _ => None,
        }
    }

    /// The CSV rules with this separator and the double quote.
    #[must_use]
    pub const fn dialect(self) -> CsvDialect {
        CsvDialect::with_delimiter(self.byte())
    }
}

/// What decided a detected separator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SeparatorEvidence {
    /// The first line is `sep=` followed by the separator.
    SepLine,
    /// The sample's records split most consistently with it.
    Sample,
    /// Nothing in the sample decided, so the comma stays.
    Default,
}

/// A separator and what decided it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SeparatorGuess {
    separator: Separator,
    evidence: SeparatorEvidence,
}

impl SeparatorGuess {
    #[must_use]
    pub const fn separator(self) -> Separator {
        self.separator
    }

    #[must_use]
    pub const fn evidence(self) -> SeparatorEvidence {
        self.evidence
    }
}

/// Chooses the separator for a `.csv` file from `sample`, its first bytes
/// from byte 0. `whole_file` says whether the sample holds the entire file;
/// when it does not, its last record may be cut and does not count.
#[must_use]
pub fn detect_separator(sample: &[u8], whole_file: bool) -> SeparatorGuess {
    let comma = Profile::of(sample, whole_file, Separator::Comma);
    if let Some(separator) = comma.sep_line {
        return SeparatorGuess {
            separator,
            evidence: SeparatorEvidence::SepLine,
        };
    }
    let candidates = [
        comma,
        Profile::of(sample, whole_file, Separator::Semicolon),
        Profile::of(sample, whole_file, Separator::Tab),
        Profile::of(sample, whole_file, Separator::Pipe),
    ];
    let mut best: Option<&Profile> = None;
    let mut tied = false;
    for candidate in candidates.iter().filter(|candidate| candidate.fits()) {
        match best.map(|leader| candidate.rank(leader)) {
            None | Some(Ordering::Greater) => {
                best = Some(candidate);
                tied = false;
            }
            Some(Ordering::Equal) => tied = true,
            Some(Ordering::Less) => {}
        }
    }
    let winner = if let Some(winner) = best {
        (!tied).then_some(winner.separator)
    } else {
        let mut splitting = candidates.iter().filter(|candidate| candidate.splits());
        match (splitting.next(), splitting.next()) {
            (Some(only), None) => Some(only.separator),
            _ => None,
        }
    };
    winner.map_or(
        SeparatorGuess {
            separator: Separator::Comma,
            evidence: SeparatorEvidence::Default,
        },
        |separator| SeparatorGuess {
            separator,
            evidence: SeparatorEvidence::Sample,
        },
    )
}

/// How one separator splits the sample.
#[derive(Clone, Copy, Debug)]
struct Profile {
    separator: Separator,
    /// Records that count.
    records: usize,
    /// The most common field count, the larger one on a tie.
    fields: usize,
    /// Records with that many fields.
    matches: usize,
    /// Records with two or more fields.
    split: usize,
    /// Separators outside quotes, and those of them between two ASCII digits.
    delimiters: usize,
    between_digits: usize,
    /// The separator a first line `sep=` names.
    sep_line: Option<Separator>,
}

impl Profile {
    fn of(sample: &[u8], whole_file: bool, separator: Separator) -> Self {
        let dialect = separator.dialect();
        let mut counts = [0_usize; SAMPLE_RECORDS];
        let mut profile = Self {
            separator,
            records: 0,
            fields: 0,
            matches: 0,
            split: 0,
            delimiters: 0,
            between_digits: 0,
            sep_line: None,
        };
        let mut first = true;
        let mut accept = |span: RecordSpan| {
            let record = usize::try_from(span.start())
                .ok()
                .zip(usize::try_from(span.end()).ok())
                .and_then(|(start, end)| sample.get(start..end));
            let Some(record) = record else {
                return EmitControl::Stop;
            };
            if first {
                first = false;
                profile.sep_line = sep_line(record);
                if profile.sep_line.is_some() {
                    return EmitControl::Stop;
                }
            }
            if record.is_empty() {
                return EmitControl::Continue;
            }
            let fields = count_fields(record, dialect, |index| {
                profile.delimiters += 1;
                let digit = |at: Option<usize>| {
                    at.and_then(|at| record.get(at))
                        .is_some_and(u8::is_ascii_digit)
                };
                if digit(index.checked_sub(1)) && digit(index.checked_add(1)) {
                    profile.between_digits += 1;
                }
            });
            if let Some(slot) = counts.get_mut(profile.records) {
                *slot = fields;
                profile.records += 1;
                profile.split += usize::from(fields >= 2);
            }
            if profile.records == SAMPLE_RECORDS {
                EmitControl::Stop
            } else {
                EmitControl::Continue
            }
        };
        let mut scanner = CsvBoundaryScanner::new(dialect);
        let stopped = scanner
            .feed(sample, &mut accept)
            .map_or(true, |progress| progress.status() == ScanStatus::Stopped);
        if whole_file && !stopped {
            scanner.finish(&mut accept);
        }
        let counted = counts.get_mut(..profile.records).unwrap_or_default();
        counted.sort_unstable();
        for run in counted.chunk_by(|left, right| left == right) {
            if run.len() >= profile.matches {
                profile.matches = run.len();
                profile.fields = run.first().copied().unwrap_or_default();
            }
        }
        profile
    }

    /// Whether this separator splits the sample consistently enough.
    const fn fits(&self) -> bool {
        self.fields >= 2 && self.matches * 10 >= self.records * 9
    }

    /// Whether this separator splits nearly every record, whatever the
    /// field counts.
    const fn splits(&self) -> bool {
        self.records > 0 && self.split * 10 >= self.records * 9
    }

    /// Every comma it splits on sits between two digits.
    const fn only_decimal_commas(&self) -> bool {
        matches!(self.separator, Separator::Comma)
            && self.delimiters > 0
            && self.between_digits == self.delimiters
    }

    /// How this profile ranks against `other`: `Greater` when it wins.
    fn rank(&self, other: &Self) -> Ordering {
        let share = (self.matches * other.records).cmp(&(other.matches * self.records));
        share
            .then_with(|| other.only_decimal_commas().cmp(&self.only_decimal_commas()))
            .then_with(|| self.fields.cmp(&other.fields))
            .then_with(|| {
                let comma = |profile: &Self| matches!(profile.separator, Separator::Comma);
                comma(self).cmp(&comma(other))
            })
    }
}

/// The separator a record names when it is exactly `sep=` (any case) and
/// one of the four separators.
fn sep_line(record: &[u8]) -> Option<Separator> {
    match record {
        [s, e, p, b'=', separator] if [*s, *e, *p].eq_ignore_ascii_case(b"sep") => {
            Separator::from_byte(*separator)
        }
        _ => None,
    }
}
