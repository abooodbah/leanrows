//! Reading the bytes of a text file as Unicode text: UTF-8, or Windows-1252
//! when the file's first bytes say so (ADR 0003).

/// The character encoding a text file is read with.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextEncoding {
    #[default]
    Utf8,
    Windows1252,
}

/// One piece of decoded text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decoded<'a> {
    /// A run of text that is valid as it is.
    Text(&'a str),
    /// One character decoded from one byte.
    Char(char),
    /// A byte that is not text in this encoding.
    Invalid(u8),
}

impl TextEncoding {
    /// Every encoding, in the order menus list them.
    pub const ALL: [Self; 2] = [Self::Utf8, Self::Windows1252];

    /// The encoding's name, the same in every language.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Windows1252 => "Windows-1252",
        }
    }

    /// Decodes `bytes` into pieces of text and bytes that are not text.
    /// This is the one place file bytes become text for display.
    pub fn decode(self, bytes: &[u8]) -> impl Iterator<Item = Decoded<'_>> {
        match self {
            Self::Utf8 => Pieces::Utf8(Utf8Pieces { rest: bytes }),
            Self::Windows1252 => Pieces::Windows1252(Windows1252Pieces { rest: bytes }),
        }
    }

    /// Writes `text` in this encoding, or returns the first character the
    /// encoding has no byte for.
    ///
    /// # Errors
    /// Returns the character that cannot be written.
    pub fn encode(self, text: &str) -> Result<Vec<u8>, char> {
        match self {
            Self::Utf8 => Ok(text.as_bytes().to_vec()),
            Self::Windows1252 => text.chars().map(windows_1252_byte).collect(),
        }
    }
}

/// Windows-1252 bytes 0x80 to 0x9F as code points; 0 marks the five bytes
/// the encoding does not define. Bytes below 0x80 are ASCII, and bytes from
/// 0xA0 are the code points of the same value.
const WINDOWS_1252_HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC,
    0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

/// The character a Windows-1252 byte stands for, or `None` for the five
/// bytes it does not define.
fn windows_1252_char(byte: u8) -> Option<char> {
    match byte {
        0x80..=0x9F => WINDOWS_1252_HIGH
            .get(usize::from(byte - 0x80))
            .filter(|code| **code != 0)
            .and_then(|code| char::from_u32(u32::from(*code))),
        _ => Some(char::from(byte)),
    }
}

/// The character a Windows-1252 byte sorts as: its character, or for the
/// five undefined bytes the code point of the same value.
pub(crate) fn windows_1252_sort_char(byte: u8) -> char {
    windows_1252_char(byte).unwrap_or(char::from(byte))
}

fn windows_1252_byte(character: char) -> Result<u8, char> {
    let code = u32::from(character);
    if code < 0x80 || (0xA0..=0xFF).contains(&code) {
        return u8::try_from(code).map_err(|_| character);
    }
    WINDOWS_1252_HIGH
        .iter()
        .position(|high| *high != 0 && u32::from(*high) == code)
        .and_then(|index| u8::try_from(index).ok())
        .map(|index| 0x80 + index)
        .ok_or(character)
}

enum Pieces<'a> {
    Utf8(Utf8Pieces<'a>),
    Windows1252(Windows1252Pieces<'a>),
}

impl<'a> Iterator for Pieces<'a> {
    type Item = Decoded<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Utf8(pieces) => pieces.next(),
            Self::Windows1252(pieces) => pieces.next(),
        }
    }
}

/// Windows-1252 pieces: ASCII runs as text, then one character or one
/// undefined byte at a time.
struct Windows1252Pieces<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Windows1252Pieces<'a> {
    type Item = Decoded<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (first, rest) = self.rest.split_first()?;
        if first.is_ascii() {
            let run = self
                .rest
                .iter()
                .position(|byte| !byte.is_ascii())
                .unwrap_or(self.rest.len());
            let (ascii, rest) = self.rest.split_at(run);
            self.rest = rest;
            return std::str::from_utf8(ascii).ok().map(Decoded::Text);
        }
        self.rest = rest;
        Some(windows_1252_char(*first).map_or(Decoded::Invalid(*first), Decoded::Char))
    }
}

/// UTF-8 pieces: valid runs, and each byte of an invalid or cut sequence.
struct Utf8Pieces<'a> {
    rest: &'a [u8],
}

impl<'a> Iterator for Utf8Pieces<'a> {
    type Item = Decoded<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (first, rest) = self.rest.split_first()?;
        match std::str::from_utf8(self.rest) {
            Ok(text) => {
                self.rest = &[];
                Some(Decoded::Text(text))
            }
            Err(error) if error.valid_up_to() > 0 => {
                let (valid, rest) = self.rest.split_at(error.valid_up_to());
                self.rest = rest;
                std::str::from_utf8(valid).ok().map(Decoded::Text)
            }
            Err(_) => {
                self.rest = rest;
                Some(Decoded::Invalid(*first))
            }
        }
    }
}

/// Chooses the encoding for a text file from `sample`, its first bytes from
/// byte 0. `whole_file` says whether the sample holds the entire file.
///
/// UTF-8 is the default. Windows-1252 is chosen only when the sample is not
/// valid UTF-8 and holds no valid multi-byte UTF-8 sequence. A sequence cut
/// off by the end of the sample is not an error unless the sample is the
/// whole file. A UTF-8 byte order mark means UTF-8. UTF-16 and other
/// encodings are out of scope: a UTF-16 byte order mark or a NUL byte keeps
/// UTF-8, as before.
#[must_use]
pub fn detect_encoding(sample: &[u8], whole_file: bool) -> TextEncoding {
    let utf8_mark = sample.starts_with(&[0xEF, 0xBB, 0xBF]);
    let utf16_mark = sample.starts_with(&[0xFF, 0xFE]) || sample.starts_with(&[0xFE, 0xFF]);
    if utf8_mark || utf16_mark || sample.contains(&0) {
        return TextEncoding::Utf8;
    }
    let mut rest = sample;
    let mut invalid = false;
    loop {
        match std::str::from_utf8(rest) {
            Ok(text) => {
                if !text.is_ascii() {
                    return TextEncoding::Utf8;
                }
                break;
            }
            Err(error) => {
                let (valid, after) = rest.split_at(error.valid_up_to());
                if !valid.is_ascii() {
                    return TextEncoding::Utf8;
                }
                // A sequence cut by the end of the sample is not an error
                // unless the sample is the whole file.
                let Some(length) = error.error_len() else {
                    invalid |= whole_file;
                    break;
                };
                invalid = true;
                rest = after.get(length..).unwrap_or_default();
            }
        }
    }
    if invalid {
        TextEncoding::Windows1252
    } else {
        TextEncoding::Utf8
    }
}
