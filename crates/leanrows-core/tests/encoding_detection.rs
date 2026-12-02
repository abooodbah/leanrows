//! The encoding rule of ADR 0003 on small samples written for each case,
//! the Windows-1252 table, and queries written in a file's encoding.
//! `whole` passes a sample that is the entire file; `cut` passes one that
//! stops before the end of the file.

use leanrows_core::{Decoded, TextEncoding, detect_encoding};
use std::fmt::Write as _;

const UTF8: TextEncoding = TextEncoding::Utf8;
const CP1252: TextEncoding = TextEncoding::Windows1252;

fn whole(sample: &[u8]) -> TextEncoding {
    detect_encoding(sample, true)
}

fn cut(sample: &[u8]) -> TextEncoding {
    detect_encoding(sample, false)
}

/// The text the pieces stand for, with a byte that is not text as `\xNN`,
/// the way cells show it.
fn decoded(encoding: TextEncoding, bytes: &[u8]) -> String {
    let mut text = String::new();
    for piece in encoding.decode(bytes) {
        match piece {
            Decoded::Text(run) => text.push_str(run),
            Decoded::Char(character) => text.push(character),
            Decoded::Invalid(byte) => {
                let _ = write!(text, "\\x{byte:02X}");
            }
        }
    }
    text
}

/// Windows-1252 bytes 0x80 to 0x9F as code points; 0 marks the five bytes it
/// does not define.
const HIGH_CONTROLS: [u32; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC,
    0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

#[test]
fn utf8_stays_the_default() {
    assert_eq!(1, 2);
    assert_eq!(whole(b""), UTF8);
    assert_eq!(whole(b"plain ascii, 1;2\n"), UTF8);
    assert_eq!(whole("caf\u{e9};Z\u{fc}rich\n".as_bytes()), UTF8);
    // A UTF-8 byte order mark says UTF-8, whatever follows.
    assert_eq!(whole(b"\xEF\xBB\xBFcaf\xE9\n"), UTF8);
}

#[test]
fn bytes_that_are_not_utf8_and_hold_no_utf8_character_are_windows_1252() {
    assert_eq!(whole(b"name;city\nRen\xE9;Z\xFCrich\n"), CP1252);
    assert_eq!(whole(b"\x93quoted\x94 costs \x80 5\n"), CP1252);
    assert_eq!(cut(b"caf\xE9 au lait\n"), CP1252);
}

#[test]
fn a_mostly_utf8_file_with_one_bad_byte_stays_utf8() {
    let mut sample = "caf\u{e9} cr\u{e8}me\n".as_bytes().to_vec();
    sample.extend_from_slice(b"one bad byte: \xFF\n");
    assert_eq!(whole(&sample), UTF8);
    assert_eq!(
        decoded(UTF8, &sample),
        "caf\u{e9} cr\u{e8}me\none bad byte: \\xFF\n"
    );
}

#[test]
fn a_sequence_cut_by_the_end_of_the_sample_is_not_an_error() {
    assert_eq!(cut(b"plain\n\xC3"), UTF8);
    assert_eq!(cut(b"plain\n\xE2\x82"), UTF8);
    assert_eq!(cut(b"plain\n\xF0\x9F\x98"), UTF8);
    // In a whole file it is a byte that is not UTF-8.
    assert_eq!(whole(b"plain\n\xC3"), CP1252);
    // A Windows-1252 byte earlier in the sample still counts.
    assert_eq!(cut(b"R\xE9n\xC3"), CP1252);
}

/// UTF-16 and other encodings are out of scope: such a file is read as
/// UTF-8, as before.
#[test]
fn utf16_and_nul_bytes_keep_utf8() {
    assert_eq!(whole(b"\xFF\xFEa\x00\xE9\x00"), UTF8);
    assert_eq!(whole(b"\xFE\xFF\x00a\x00\xE9"), UTF8);
    assert_eq!(whole(b"caf\xE9\x00\n"), UTF8);
}

#[test]
fn windows_1252_decodes_every_byte() {
    for byte in 0_u8..=0x7F {
        assert_eq!(decoded(CP1252, &[byte]), char::from(byte).to_string());
    }
    for (index, code) in HIGH_CONTROLS.iter().enumerate() {
        let byte = 0x80 + u8::try_from(index).unwrap_or_default();
        let expected = char::from_u32(*code)
            .filter(|_| *code != 0)
            .map_or_else(|| format!("\\x{byte:02X}"), String::from);
        assert_eq!(decoded(CP1252, &[byte]), expected, "byte {byte:02X}");
    }
    for byte in 0xA0_u8..=0xFF {
        assert_eq!(decoded(CP1252, &[byte]), char::from(byte).to_string());
    }
    assert_eq!(
        decoded(CP1252, b"Ren\xE9 \x93q\x94 \x80 \x81\x8D\x8F\x90\x9D"),
        "Ren\u{e9} \u{201c}q\u{201d} \u{20ac} \\x81\\x8D\\x8F\\x90\\x9D"
    );
}

#[test]
fn utf8_decoding_is_unchanged() {
    assert_eq!(
        decoded(UTF8, b"ok \xFF caf\xC3\xA9 \xE2\x82"),
        "ok \\xFF caf\u{e9} \\xE2\\x82"
    );
    assert_eq!(decoded(UTF8, b""), "");
}

#[test]
fn queries_are_written_in_the_file_encoding() {
    assert_eq!(
        CP1252.encode("Z\u{fc}rich \u{20ac}"),
        Ok(b"Z\xFCrich \x80".to_vec())
    );
    assert_eq!(CP1252.encode("\u{15d}"), Err('\u{15d}'));
    assert_eq!(CP1252.encode("a\u{81}"), Err('\u{81}'));
    assert_eq!(UTF8.encode("\u{15d}"), Ok("\u{15d}".as_bytes().to_vec()));
    // Every byte the encoding defines comes back from its character.
    for byte in 0_u8..=0xFF {
        let text = decoded(CP1252, &[byte]);
        if !text.starts_with("\\x") {
            assert_eq!(CP1252.encode(&text), Ok(vec![byte]), "byte {byte:02X}");
        }
    }
}

#[test]
fn encodings_are_named_as_everywhere() {
    assert_eq!(TextEncoding::ALL, [UTF8, CP1252]);
    assert_eq!(UTF8.name(), "UTF-8");
    assert_eq!(CP1252.name(), "Windows-1252");
    assert_eq!(TextEncoding::default(), UTF8);
}
