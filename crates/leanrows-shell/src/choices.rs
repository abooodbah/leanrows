//! The separator, encoding and sheet choices every frontend offers: the
//! menu words, what a reload or a menu choice opens again, and the status
//! strip's note on each.

use leanrows_core::{Separator, TextEncoding};

use crate::document_engine::{
    DocumentEncoding, DocumentSeparator, EncodingOrigin, OpenChoices, SeparatorOrigin,
};
use crate::localization::{fill, strings};
use crate::worker::WorkerSheets;

/// The separator a reload keeps: the reader's choice, not a detected one,
/// which is detected again.
#[must_use]
pub fn separator_kept_on_reload(separator: Option<DocumentSeparator>) -> Option<Separator> {
    separator
        .filter(|separator| separator.origin == SeparatorOrigin::Chosen)
        .map(|separator| separator.separator)
}

/// The Separator menu's words for `separator`.
#[must_use]
pub fn separator_menu_label(separator: Separator) -> &'static str {
    let text = strings();
    match separator {
        Separator::Comma => text.menu_separator_comma,
        Separator::Semicolon => text.menu_separator_semicolon,
        Separator::Tab => text.menu_separator_tab,
        Separator::Pipe => text.menu_separator_pipe,
    }
}

/// The separator's name in the status strip.
#[must_use]
pub fn separator_name(separator: Separator) -> &'static str {
    let text = strings();
    match separator {
        Separator::Comma => text.separator_comma,
        Separator::Semicolon => text.separator_semicolon,
        Separator::Tab => text.separator_tab,
        Separator::Pipe => text.separator_pipe,
    }
}

/// The status bar's note on the separator: empty for the extension's own
/// separator, otherwise its name and how it was decided.
#[must_use]
pub fn separator_status_prefix(separator: Option<DocumentSeparator>) -> String {
    let Some(separator) =
        separator.filter(|separator| separator.separator != separator.extension_default)
    else {
        return String::new();
    };
    let text = strings();
    let template = match separator.origin {
        SeparatorOrigin::Chosen => text.status_separator_chosen,
        SeparatorOrigin::SepLine => text.status_separator_line,
        SeparatorOrigin::Sample | SeparatorOrigin::Extension => text.status_separator_detected,
    };
    fill(
        template,
        &[("separator", &separator_name(separator.separator))],
    )
}

/// The encoding a reload keeps: the reader's choice, not a detected one,
/// which is detected again.
#[must_use]
pub fn encoding_kept_on_reload(encoding: Option<DocumentEncoding>) -> Option<TextEncoding> {
    encoding
        .filter(|encoding| encoding.origin == EncodingOrigin::Chosen)
        .map(|encoding| encoding.encoding)
}

/// The Encoding menu's words for `encoding`.
#[must_use]
pub fn encoding_menu_label(encoding: TextEncoding) -> &'static str {
    let text = strings();
    match encoding {
        TextEncoding::Utf8 => text.menu_encoding_utf8,
        TextEncoding::Windows1252 => text.menu_encoding_windows_1252,
    }
}

/// The status bar's note on the encoding: empty for UTF-8, otherwise its
/// name and how it was decided.
#[must_use]
pub fn encoding_status_prefix(encoding: Option<DocumentEncoding>) -> String {
    let Some(encoding) = encoding.filter(|encoding| encoding.encoding != TextEncoding::Utf8) else {
        return String::new();
    };
    let text = strings();
    let template = match encoding.origin {
        EncodingOrigin::Chosen => text.status_encoding_chosen,
        EncodingOrigin::Sample | EncodingOrigin::Default => text.status_encoding_detected,
    };
    fill(template, &[("encoding", &encoding.encoding.name())])
}

/// What Reload opens: the same sheet, and the separator and encoding the
/// reader chose; detected ones are detected again.
#[must_use]
pub fn reload_choices(
    sheets: Option<&WorkerSheets>,
    separator: Option<DocumentSeparator>,
    encoding: Option<DocumentEncoding>,
) -> OpenChoices {
    OpenChoices {
        sheet: sheets.map(|sheets| sheets.current),
        separator: separator_kept_on_reload(separator),
        encoding: encoding_kept_on_reload(encoding),
    }
}

/// What choosing `chosen` in the Separator menu opens: the file again
/// with it and the chosen encoding, or nothing when the file has no
/// separator or already uses this one.
#[must_use]
pub fn separator_choices(
    separator: Option<DocumentSeparator>,
    encoding: Option<DocumentEncoding>,
    chosen: Separator,
) -> Option<OpenChoices> {
    let current = separator?;
    if current.separator == chosen {
        return None;
    }
    Some(OpenChoices {
        separator: Some(chosen),
        encoding: encoding_kept_on_reload(encoding),
        ..OpenChoices::default()
    })
}

/// What choosing `chosen` in the Encoding menu opens: the file again with
/// it and the chosen separator, or nothing when the file has no encoding
/// or already uses this one.
#[must_use]
pub fn encoding_choices(
    separator: Option<DocumentSeparator>,
    encoding: Option<DocumentEncoding>,
    chosen: TextEncoding,
) -> Option<OpenChoices> {
    let current = encoding?;
    if current.encoding == chosen {
        return None;
    }
    Some(OpenChoices {
        encoding: Some(chosen),
        separator: separator_kept_on_reload(separator),
        ..OpenChoices::default()
    })
}

/// What Next sheet (or Previous sheet) opens: the workbook again at the
/// next shown sheet, wrapping; nothing with fewer than two sheets.
#[must_use]
pub fn sheet_choices(sheets: Option<&WorkerSheets>, forward: bool) -> Option<OpenChoices> {
    let sheet = sheets?.adjacent(forward)?;
    Some(OpenChoices {
        sheet: Some(sheet),
        ..OpenChoices::default()
    })
}

#[cfg(test)]
mod tests {
    use super::{
        encoding_choices, encoding_kept_on_reload, encoding_status_prefix, reload_choices,
        separator_choices, separator_kept_on_reload, separator_status_prefix, sheet_choices,
    };
    use crate::document_engine::{
        DocumentEncoding, DocumentSeparator, EncodingOrigin, OpenChoices, SeparatorOrigin,
        SheetChoice,
    };
    use crate::worker::WorkerSheets;
    use leanrows_core::{Separator, TextEncoding};

    #[test]
    fn reload_keeps_only_a_chosen_separator() {
        let separator = |origin| {
            Some(DocumentSeparator {
                separator: Separator::Pipe,
                origin,
                extension_default: Separator::Comma,
            })
        };
        assert_eq!(
            separator_kept_on_reload(separator(SeparatorOrigin::Chosen)),
            Some(Separator::Pipe)
        );
        for origin in [
            SeparatorOrigin::Sample,
            SeparatorOrigin::SepLine,
            SeparatorOrigin::Extension,
        ] {
            assert_eq!(separator_kept_on_reload(separator(origin)), None);
        }
        assert_eq!(separator_kept_on_reload(None), None);
        assert_eq!(separator_status_prefix(None), "");
    }

    #[test]
    fn reload_keeps_only_a_chosen_encoding() {
        let encoding = |origin| {
            Some(DocumentEncoding {
                encoding: TextEncoding::Windows1252,
                origin,
            })
        };
        assert_eq!(
            encoding_kept_on_reload(encoding(EncodingOrigin::Chosen)),
            Some(TextEncoding::Windows1252)
        );
        assert_eq!(
            encoding_kept_on_reload(encoding(EncodingOrigin::Sample)),
            None
        );
        assert_eq!(
            encoding_kept_on_reload(encoding(EncodingOrigin::Default)),
            None
        );
        assert_eq!(encoding_kept_on_reload(None), None);
    }

    fn sheets(current: usize, indexes: &[usize]) -> WorkerSheets {
        WorkerSheets {
            choices: indexes
                .iter()
                .map(|index| SheetChoice {
                    index: *index,
                    name: format!("Sheet {index}"),
                })
                .collect(),
            current,
        }
    }

    #[test]
    fn reopening_keeps_only_the_readers_choices() {
        let chosen = Some(DocumentSeparator {
            separator: Separator::Semicolon,
            origin: SeparatorOrigin::Chosen,
            extension_default: Separator::Comma,
        });
        let detected = Some(DocumentSeparator {
            separator: Separator::Semicolon,
            origin: SeparatorOrigin::Sample,
            extension_default: Separator::Comma,
        });
        let western = Some(DocumentEncoding {
            encoding: TextEncoding::Windows1252,
            origin: EncodingOrigin::Chosen,
        });
        let book = sheets(3, &[1, 3, 4]);
        // Reload keeps the sheet and what the reader chose.
        assert_eq!(
            reload_choices(Some(&book), chosen, western),
            OpenChoices {
                sheet: Some(3),
                separator: Some(Separator::Semicolon),
                encoding: Some(TextEncoding::Windows1252),
            }
        );
        assert_eq!(reload_choices(None, detected, None), OpenChoices::default());
        // A separator: a new one keeps the chosen encoding; the same one
        // and a file without a separator open nothing.
        assert_eq!(
            separator_choices(detected, western, Separator::Pipe),
            Some(OpenChoices {
                separator: Some(Separator::Pipe),
                encoding: Some(TextEncoding::Windows1252),
                sheet: None,
            })
        );
        assert_eq!(
            separator_choices(detected, western, Separator::Semicolon),
            None
        );
        assert_eq!(separator_choices(None, western, Separator::Pipe), None);
        // An encoding keeps the chosen separator, not a detected one.
        assert_eq!(
            encoding_choices(chosen, western, TextEncoding::Utf8),
            Some(OpenChoices {
                encoding: Some(TextEncoding::Utf8),
                separator: Some(Separator::Semicolon),
                sheet: None,
            })
        );
        assert_eq!(
            encoding_choices(detected, western, TextEncoding::Utf8),
            Some(OpenChoices {
                encoding: Some(TextEncoding::Utf8),
                ..OpenChoices::default()
            })
        );
        assert_eq!(
            encoding_choices(chosen, western, TextEncoding::Windows1252),
            None
        );
        assert_eq!(encoding_choices(chosen, None, TextEncoding::Utf8), None);
        // Sheets wrap and need two.
        assert_eq!(
            sheet_choices(Some(&book), true).and_then(|choices| choices.sheet),
            Some(4)
        );
        assert_eq!(
            sheet_choices(Some(&sheets(4, &[1, 3, 4])), true).and_then(|choices| choices.sheet),
            Some(1)
        );
        assert_eq!(
            sheet_choices(Some(&sheets(1, &[1, 3, 4])), false).and_then(|choices| choices.sheet),
            Some(4)
        );
        assert_eq!(sheet_choices(Some(&sheets(1, &[1])), true), None);
        assert_eq!(sheet_choices(None, true), None);
    }

    #[test]
    fn the_status_names_a_separator_or_encoding_that_is_not_the_default() {
        assert_eq!(encoding_status_prefix(None), "");
        let chosen = DocumentSeparator {
            separator: Separator::Semicolon,
            origin: SeparatorOrigin::Chosen,
            extension_default: Separator::Comma,
        };
        assert!(!separator_status_prefix(Some(chosen)).is_empty());
        let default = DocumentSeparator {
            separator: Separator::Comma,
            origin: SeparatorOrigin::Chosen,
            extension_default: Separator::Comma,
        };
        assert_eq!(separator_status_prefix(Some(default)), "");
        let utf8 = DocumentEncoding {
            encoding: TextEncoding::Utf8,
            origin: EncodingOrigin::Chosen,
        };
        assert_eq!(encoding_status_prefix(Some(utf8)), "");
        let latin = DocumentEncoding {
            encoding: TextEncoding::Windows1252,
            origin: EncodingOrigin::Chosen,
        };
        assert!(!encoding_status_prefix(Some(latin)).is_empty());
    }
}
