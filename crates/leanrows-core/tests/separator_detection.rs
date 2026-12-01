//! The separator rule of ADR 0006 on small samples written for each case.
//! `whole` passes a sample that is the entire file; `cut` passes one that
//! stops before the end of the file, as the first 64 KiB of a larger file do.

use leanrows_core::{SEPARATOR_SAMPLE_BYTES, Separator, SeparatorEvidence, detect_separator};

const COMMA: Separator = Separator::Comma;
const SEMICOLON: Separator = Separator::Semicolon;
const TAB: Separator = Separator::Tab;
const PIPE: Separator = Separator::Pipe;
const SAMPLE: SeparatorEvidence = SeparatorEvidence::Sample;
const DEFAULT: SeparatorEvidence = SeparatorEvidence::Default;
const SEP_LINE: SeparatorEvidence = SeparatorEvidence::SepLine;

fn whole(sample: &[u8]) -> (Separator, SeparatorEvidence) {
    let guess = detect_separator(sample, true);
    (guess.separator(), guess.evidence())
}

fn cut(sample: &[u8]) -> (Separator, SeparatorEvidence) {
    let guess = detect_separator(sample, false);
    (guess.separator(), guess.evidence())
}

#[test]
fn a_comma_file_keeps_the_comma() {
    assert_eq!(
        whole(b"name,city,score\nalice,paris,10\nbob,berlin,7\n"),
        (COMMA, SAMPLE)
    );
    // Quoted commas, semicolons and line breaks do not change it.
    assert_eq!(
        whole(b"a,b\n\"x;y,z\",\"line1\nline2\"\n1,2\n"),
        (COMMA, SAMPLE)
    );
    // Neither does a column that holds semicolons in every row.
    assert_eq!(whole(b"id,tags\n1,a;b\n2,c;d\n"), (COMMA, SAMPLE));
}

#[test]
fn semicolon_tab_and_pipe_files_are_detected() {
    assert_eq!(
        whole(b"name;city;score\nalice;paris;10\nbob;berlin;7\n"),
        (SEMICOLON, SAMPLE)
    );
    assert_eq!(
        whole(b"name\tcity\tscore\nalice\tparis\t10\n"),
        (TAB, SAMPLE)
    );
    assert_eq!(whole(b"name|city|score\nalice|paris|10\n"), (PIPE, SAMPLE));
    assert_eq!(whole(b"a;b\r\nc;d\r\n"), (SEMICOLON, SAMPLE));
    // A file of one line.
    assert_eq!(whole(b"a;b;c"), (SEMICOLON, SAMPLE));
    // A byte order mark changes nothing.
    assert_eq!(whole(b"\xEF\xBB\xBFa|b\nc|d\n"), (PIPE, SAMPLE));
}

#[test]
fn commas_inside_quoted_fields_of_a_semicolon_file_do_not_count() {
    let sample = b"name;address;note\n\
        \"Smith, John\";\"1 Main St, Springfield\";\"a, b, c\"\n\
        \"Doe, Jane\";\"2 High St, Oxford\";none\n";
    assert_eq!(whole(sample), (SEMICOLON, SAMPLE));
}

#[test]
fn decimal_commas_point_to_the_semicolon() {
    // A header without commas, then prices with decimal commas.
    assert_eq!(
        whole(b"Name;Price;Qty\nApple;1,50;3\nPear;2,25;10\n"),
        (SEMICOLON, SAMPLE)
    );
    // Numbers only: both separators split every line the same way, and
    // every comma sits between two digits.
    assert_eq!(
        whole(b"1,5;2,5\n3,25;4,75\n10,0;0,5\n"),
        (SEMICOLON, SAMPLE)
    );
    // Commas between digits in a comma file whose other separator does not
    // split every line the same way.
    assert_eq!(whole(b"x,y\n1,2\n3,4\n"), (COMMA, SAMPLE));
}

/// A bank export: two lines of account details, then rows of four fields
/// with a decimal comma and a comma in the text. Splitting on commas gives
/// three fields in every row too, so the larger split wins.
#[test]
fn a_short_preamble_and_commas_in_text_do_not_hide_the_semicolon() {
    let mut sample = b"Account;12345\nPeriod;2026\n".to_vec();
    for row in 0..20 {
        sample.extend_from_slice(format!("{row};Shop, Main St;-12,50;EUR\n").as_bytes());
    }
    assert_eq!(whole(&sample), (SEMICOLON, SAMPLE));
}

#[test]
fn a_one_column_file_keeps_the_comma() {
    assert_eq!(whole(b"name\nalice\nbob\ncarol\n"), (COMMA, DEFAULT));
    assert_eq!(
        whole(b"\"Smith, John\"\n\"Doe; Jane\"\n\"Roe| Ann\"\n"),
        (COMMA, DEFAULT)
    );
}

#[test]
fn an_empty_file_keeps_the_comma() {
    assert_eq!(whole(b""), (COMMA, DEFAULT));
    assert_eq!(cut(b""), (COMMA, DEFAULT));
    assert_eq!(whole(b"\xEF\xBB\xBF"), (COMMA, DEFAULT));
    assert_eq!(whole(b"\n\n\r\n"), (COMMA, DEFAULT));
}

#[test]
fn a_record_the_sample_cuts_is_not_counted() {
    // The sample ends inside a quoted field full of commas.
    assert_eq!(
        cut(b"a;b\nc;d\ne;\"x,y,z\nmore,commas,here"),
        (SEMICOLON, SAMPLE)
    );
    // The sample ends inside a quoted field full of semicolons.
    assert_eq!(cut(b"a,b\nc,d\ne,\"x;y;z\nw;v;u;t"), (COMMA, SAMPLE));
    // A last line without a line end is cut unless the sample is the file.
    assert_eq!(cut(b"a;b\nc;d\ne"), (SEMICOLON, SAMPLE));
    // A first line longer than the sample leaves nothing to go on.
    assert_eq!(cut(b"a;b;c;d;e;f"), (COMMA, DEFAULT));
}

#[test]
fn no_clear_winner_keeps_the_comma() {
    // Comma and semicolon split every line into the same number of fields.
    assert_eq!(whole(b"a,b;c\nd;e,f\n"), (COMMA, SAMPLE));
    // Prose with commas and semicolons in no pattern.
    assert_eq!(
        whole(b"Hello, world; and more\nNo separators here\nOne; two, three, four\n"),
        (COMMA, DEFAULT)
    );
    // Two other separators tie.
    assert_eq!(whole(b"a;b|c\nd|e;f\n"), (COMMA, DEFAULT));
    // Rows of different lengths.
    assert_eq!(whole(b"a;b\nc;d;e\nf;g;h;i\nj\n"), (COMMA, DEFAULT));
}

/// When no field count is common enough, the one separator that splits
/// nearly every record into two or more fields wins: a header shorter than
/// the data rows, or rows missing some fields.
#[test]
fn the_only_separator_that_splits_nearly_every_record_wins() {
    // Data rows end with a quoted field that holds a line break.
    assert_eq!(
        whole(b"\"a\";\"b\";\"c\"\n\"1\";\"2\";\"3\";\"\n\"\n"),
        (SEMICOLON, SAMPLE)
    );
    let mut sample = b"a\tb\tc\td\n".to_vec();
    for row in 0..17 {
        let line: &[u8] = if row % 6 == 0 {
            b"x\ty\n"
        } else {
            b"1\t2\t3\t4\n"
        };
        sample.extend_from_slice(line);
    }
    assert_eq!(whole(&sample), (TAB, SAMPLE));
    // The comma splits nearly every record too: no clear winner.
    assert_eq!(whole(b"a;b,c\nd;e,f,g\nh;i;j,k\n"), (COMMA, DEFAULT));
}

#[test]
fn a_sep_line_decides() {
    let lines: [(&[u8], Separator); 4] = [
        (b"sep=,", COMMA),
        (b"sep=;", SEMICOLON),
        (b"sep=\t", TAB),
        (b"sep=|", PIPE),
    ];
    for (line, separator) in lines {
        let mut sample = line.to_vec();
        sample.extend_from_slice(b"\nname,city;x|y\tz\n1,2;3|4\t5\n");
        assert_eq!(whole(&sample), (separator, SEP_LINE), "{line:?}");
        assert_eq!(cut(&sample), (separator, SEP_LINE), "{line:?}");
    }
    // After a byte order mark, with a CRLF, in capitals, or as the whole file.
    assert_eq!(
        whole(b"\xEF\xBB\xBFsep=;\r\na,b,c\n"),
        (SEMICOLON, SEP_LINE)
    );
    assert_eq!(whole(b"SEP=|\na,b\n"), (PIPE, SEP_LINE));
    assert_eq!(whole(b"sep=;"), (SEMICOLON, SEP_LINE));
    // Anything else on the first line is data.
    assert_eq!(whole(b"sep=:\na,b\nc,d\n"), (COMMA, DEFAULT));
    assert_eq!(whole(b" sep=;\na;b\n"), (SEMICOLON, SAMPLE));
    assert_eq!(whole(b"sep=;;\na,b\n"), (COMMA, DEFAULT));
    // Only the first line counts.
    assert_eq!(whole(b"a,b\nsep=;\nc,d\ne,f\n"), (COMMA, DEFAULT));
}

/// At most the first 256 records of the sample count.
#[test]
fn only_the_first_records_count() {
    let mut sample = Vec::new();
    for _ in 0..256 {
        sample.extend_from_slice(b"a;b\n");
    }
    for _ in 0..1_000 {
        sample.extend_from_slice(b"a,b,c\n");
    }
    assert!(sample.len() < SEPARATOR_SAMPLE_BYTES);
    assert_eq!(whole(&sample), (SEMICOLON, SAMPLE));
}

#[test]
fn separators_map_to_their_bytes_and_dialects() {
    for separator in Separator::ALL {
        assert_eq!(Separator::from_byte(separator.byte()), Some(separator));
        assert_eq!(separator.dialect().delimiter(), separator.byte());
        assert_eq!(separator.dialect().quote(), b'"');
    }
    assert_eq!(
        Separator::ALL.map(Separator::byte),
        [b',', b';', b'\t', b'|']
    );
    assert_eq!(Separator::from_byte(b':'), None);
    assert_eq!(SEPARATOR_SAMPLE_BYTES, 64 * 1_024);
}
