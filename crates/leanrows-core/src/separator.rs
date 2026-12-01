//! Choosing the field separator of a `.csv` file from a bounded sample of
//! its first bytes.

use crate::CsvDialect;

/// The most bytes from the start of a file that separator detection reads.
pub const SEPARATOR_SAMPLE_BYTES: usize = 64 * 1_024;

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

/// Chooses the separator for a `.csv` file from `sample`, its first bytes.
/// `whole_file` says whether the sample holds the entire file.
///
/// Stub until the detection change: it answers comma, as `main` does.
#[must_use]
pub fn detect_separator(sample: &[u8], whole_file: bool) -> SeparatorGuess {
    let _ = (sample, whole_file);
    SeparatorGuess {
        separator: Separator::Comma,
        evidence: SeparatorEvidence::Default,
    }
}
