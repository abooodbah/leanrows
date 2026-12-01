//! Reading the bytes of a text file as Unicode text: UTF-8, or Windows-1252
//! when the file's first bytes say so.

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
    ///
    /// Stub until the encoding change: UTF-8 in both encodings.
    pub fn decode(self, bytes: &[u8]) -> impl Iterator<Item = Decoded<'_>> {
        Utf8Pieces { rest: bytes }
    }

    /// Writes `text` in this encoding, or returns the first character the
    /// encoding has no byte for.
    ///
    /// # Errors
    /// Returns the character that cannot be written.
    ///
    /// Stub until the encoding change: UTF-8 in both encodings.
    pub fn encode(self, text: &str) -> Result<Vec<u8>, char> {
        Ok(text.as_bytes().to_vec())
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
/// Stub until the encoding change: UTF-8, as `main` reads every file.
#[must_use]
pub fn detect_encoding(sample: &[u8], whole_file: bool) -> TextEncoding {
    let _ = (sample, whole_file);
    TextEncoding::Utf8
}
