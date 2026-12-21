//! The reader's saved choices on Linux: the theme, the rows' zoom and the
//! interface language, in `settings.ini` under the user's configuration
//! folder (`$XDG_CONFIG_HOME/leanrows`, or `~/.config/leanrows`).
//!
//! The file is a `GKeyFile` file, as `LeanMark` and `LeanDoc` write theirs:
//! the choices are the `Theme`, `Zoom` and `Language` keys of the `Reader`
//! group. Saving rewrites only those three keys and keeps every other line,
//! so groups a later version adds (the update check's, for one) and the
//! reader's own comments stay. Kept free of GTK so the rules are tested on
//! every target.

use leanrows_shell::localization::LanguageSetting;
use leanrows_shell::themes::ThemeMode;
use leanrows_shell::zoom::{DEFAULT_ZOOM, normalize_zoom};

/// The folder under the user's configuration folder.
pub const SETTINGS_FOLDER: &str = "leanrows";

/// The file in [`SETTINGS_FOLDER`].
pub const SETTINGS_FILE: &str = "settings.ini";

/// The group that holds the reader's choices.
pub const READER_GROUP: &str = "Reader";

/// The reader's choices. A missing file, group or key, or a value this
/// version does not know, gives the default: the system's theme and
/// language, and actual size.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReaderSettings {
    pub theme: ThemeMode,
    pub zoom: u32,
    pub language: LanguageSetting,
}

impl Default for ReaderSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            zoom: DEFAULT_ZOOM,
            language: LanguageSetting::System,
        }
    }
}

impl ReaderSettings {
    /// The choices in `text`, the contents of a settings file.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut settings = Self::default();
        let mut in_reader = false;
        for line in text.lines() {
            match entry(line) {
                Line::Group(name) => in_reader = name == READER_GROUP,
                Line::Key(key, value) if in_reader => match key {
                    "Theme" => settings.theme = ThemeMode::parse(value).unwrap_or_default(),
                    "Zoom" => settings.zoom = parse_zoom(value),
                    "Language" => settings.language = LanguageSetting::parse(value),
                    _ => {}
                },
                Line::Key(..) | Line::Other => {}
            }
        }
        settings
    }

    /// `existing`, the settings file as it is, with these choices written
    /// into its `Reader` group. Every other line stays as it was; a key
    /// written twice keeps its first line and loses the others, so the file
    /// reads back as these choices.
    #[must_use]
    pub fn write_into(self, existing: &str) -> String {
        set_keys(
            existing,
            READER_GROUP,
            &[
                ("Theme", self.theme.name().to_owned()),
                ("Zoom", self.zoom.to_string()),
                ("Language", self.language.name().to_owned()),
            ],
        )
    }
}

/// `existing`, a settings file as it is, with `values` written into its
/// `group`, which is added at the end when the file has none. Every other
/// line stays as it was; a key written twice keeps its first line and
/// loses the others, so the file reads back as these values.
#[must_use]
pub fn set_keys(existing: &str, group: &str, values: &[(&str, String)]) -> String {
    let mut written = vec![false; values.len()];
    let mut out = String::with_capacity(existing.len() + 64);
    let mut in_group = false;
    let mut saw_group = false;
    // Blank lines and comments in the group wait until the next key, so the
    // keys this adds go after the group's last key rather than after the
    // blank line before the next group.
    let mut waiting: Vec<&str> = Vec::new();
    for line in existing.lines() {
        match entry(line) {
            Line::Group(name) => {
                if in_group {
                    append_missing(&mut out, values, &mut written);
                    flush(&mut out, &mut waiting);
                }
                in_group = name == group;
                saw_group |= in_group;
            }
            Line::Other if in_group => {
                waiting.push(line);
                continue;
            }
            Line::Key(key, _) if in_group => {
                flush(&mut out, &mut waiting);
                if let Some(index) = values.iter().position(|(name, _)| *name == key) {
                    if !written[index] {
                        written[index] = true;
                        push_line(&mut out, &format!("{key}={}", values[index].1));
                    }
                    continue;
                }
            }
            Line::Key(..) | Line::Other => {}
        }
        push_line(&mut out, line);
    }
    if in_group {
        append_missing(&mut out, values, &mut written);
        flush(&mut out, &mut waiting);
    }
    if !saw_group {
        if !out.is_empty() && !out.ends_with("\n\n") {
            out.push('\n');
        }
        push_line(&mut out, &format!("[{group}]"));
        append_missing(&mut out, values, &mut written);
    }
    out
}

/// The value of `key` in `group`, as `GKeyFile` would read it: the first
/// one, with the spaces around it trimmed.
#[must_use]
pub fn group_value<'a>(text: &'a str, group: &str, key: &str) -> Option<&'a str> {
    let mut in_group = false;
    for line in text.lines() {
        match entry(line) {
            Line::Group(name) => in_group = name == group,
            Line::Key(name, value) if in_group && name == key => return Some(value),
            Line::Key(..) | Line::Other => {}
        }
    }
    None
}

/// Whether `text` is a file `GKeyFile` reads: every line is blank, a
/// comment, a `[group]` or a `key=value`, and no key comes before the first
/// group. A file that is not is never written over.
#[must_use]
pub fn is_key_file(text: &str) -> bool {
    let mut in_group = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        match entry(line) {
            Line::Group(name) if !name.is_empty() && !name.contains(['[', ']']) => {
                in_group = true;
            }
            Line::Key(key, _) if in_group && !key.is_empty() => {}
            Line::Group(_) | Line::Key(..) | Line::Other => return false,
        }
    }
    true
}

enum Line<'a> {
    Group(&'a str),
    Key(&'a str, &'a str),
    Other,
}

/// One line as `GKeyFile` reads it: a `[group]`, a `key=value` with the
/// spaces around both trimmed, or anything else (a comment, a blank line).
/// A key with a locale, such as `Theme[ja]`, is a key of its own, which
/// is kept and never read as a choice.
fn entry(line: &str) -> Line<'_> {
    let trimmed = line.trim();
    if trimmed.starts_with('#') || trimmed.is_empty() {
        return Line::Other;
    }
    if let Some(name) = trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        return Line::Group(name);
    }
    match trimmed.split_once('=') {
        Some((key, value)) => Line::Key(key.trim_end(), value.trim_start()),
        None => Line::Other,
    }
}

/// A saved zoom: a whole percent, or a number as `LeanMark` writes its own
/// (`g_key_file_set_double`), snapped to the nearest level. Anything else
/// is actual size.
fn parse_zoom(value: &str) -> u32 {
    value
        .parse::<f64>()
        .ok()
        .filter(|zoom| zoom.is_finite() && *zoom >= 0.0 && *zoom <= f64::from(u32::MAX))
        .map_or(DEFAULT_ZOOM, |zoom| {
            #[allow(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "checked to lie in 0..=u32::MAX above"
            )]
            let whole = zoom.round() as u32;
            normalize_zoom(whole)
        })
}

fn append_missing(out: &mut String, values: &[(&str, String)], written: &mut [bool]) {
    for ((key, value), done) in values.iter().zip(written.iter_mut()) {
        if !*done {
            *done = true;
            push_line(out, &format!("{key}={value}"));
        }
    }
}

fn flush(out: &mut String, waiting: &mut Vec<&str>) {
    for line in waiting.drain(..) {
        push_line(out, line);
    }
}

fn push_line(out: &mut String, line: &str) {
    out.push_str(line);
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use leanrows_shell::localization::LanguageSetting;
    use leanrows_shell::themes::ThemeMode;

    use super::ReaderSettings;

    const DUSK_JA: ReaderSettings = ReaderSettings {
        theme: ThemeMode::Dusk,
        zoom: 125,
        language: LanguageSetting::Japanese,
    };

    #[test]
    fn a_missing_or_empty_file_gives_the_defaults() {
        let defaults = ReaderSettings::parse("");
        assert_eq!(defaults.theme, ThemeMode::System);
        assert_eq!(defaults.zoom, 100);
        assert_eq!(defaults.language, LanguageSetting::System);
    }

    #[test]
    fn the_reader_group_is_read_and_other_groups_are_not() {
        let text = "[Updates]\nTheme=dark\nZoom=200\nLanguage=ja\n\n[Reader]\nTheme = dusk\nZoom=125\nLanguage=JA\n";
        assert_eq!(ReaderSettings::parse(text), DUSK_JA);
        let only_updates = "[Updates]\nTheme=dark\n";
        assert_eq!(
            ReaderSettings::parse(only_updates),
            ReaderSettings::default()
        );
    }

    #[test]
    fn russian_is_read_in_either_case_and_other_cyrillic_names_are_not() {
        for name in ["ru", "RU", "Ru"] {
            let text = format!("[Reader]\nLanguage={name}\n");
            assert_eq!(
                ReaderSettings::parse(&text).language,
                LanguageSetting::Russian,
                "{name}"
            );
        }
        for name in ["uk", "be", "ru-RU"] {
            let text = format!("[Reader]\nLanguage={name}\n");
            assert_eq!(
                ReaderSettings::parse(&text).language,
                LanguageSetting::System,
                "{name}"
            );
        }
    }

    #[test]
    fn unknown_values_fall_back_one_by_one() {
        let text = "[Reader]\nTheme=sepia\nZoom=wide\nLanguage=fr\n";
        assert_eq!(ReaderSettings::parse(text), ReaderSettings::default());
        let partly = "[Reader]\nTheme=sepia\nZoom=150\nLanguage=zh-cn\n";
        assert_eq!(
            ReaderSettings::parse(partly),
            ReaderSettings {
                theme: ThemeMode::System,
                zoom: 150,
                language: LanguageSetting::ChineseSimplified,
            }
        );
    }

    #[test]
    fn a_zoom_saved_as_a_double_snaps_to_a_level() {
        for (saved, zoom) in [
            ("125.000000", 125),
            ("124", 125),
            ("66.7", 67),
            ("301", 300),
            ("302", 100),
            ("49", 50),
            ("48", 100),
            ("-5", 100),
            ("nan", 100),
            ("1e40", 100),
        ] {
            let text = format!("[Reader]\nZoom={saved}\n");
            assert_eq!(ReaderSettings::parse(&text).zoom, zoom, "{saved}");
        }
    }

    #[test]
    fn comments_and_localized_keys_are_not_choices() {
        let text = "[Reader]\n# Theme=dusk\nTheme[ja]=dusk\nZoom[ja]=200\n";
        assert_eq!(ReaderSettings::parse(text), ReaderSettings::default());
    }

    #[test]
    fn writing_a_new_file_gives_the_reader_group() {
        assert_eq!(
            DUSK_JA.write_into(""),
            "[Reader]\nTheme=dusk\nZoom=125\nLanguage=ja\n"
        );
        assert_eq!(ReaderSettings::parse(&DUSK_JA.write_into("")), DUSK_JA);
    }

    #[test]
    fn writing_keeps_every_other_group_key_and_comment() {
        let existing = "# kept\n[Updates]\nCheck=true\nLastCheck=17\n\n[Reader]\n# the reader's note\nTheme=light\nWidth=narrow\nZoom=90\n\n[Later]\nKey=value\n";
        let written = DUSK_JA.write_into(existing);
        assert_eq!(
            written,
            "# kept\n[Updates]\nCheck=true\nLastCheck=17\n\n[Reader]\n# the reader's note\nTheme=dusk\nWidth=narrow\nZoom=125\nLanguage=ja\n\n[Later]\nKey=value\n"
        );
        assert_eq!(ReaderSettings::parse(&written), DUSK_JA);
    }

    #[test]
    fn writing_after_other_groups_adds_the_reader_group_at_the_end() {
        let existing = "[Updates]\nCheck=false\n";
        assert_eq!(
            DUSK_JA.write_into(existing),
            "[Updates]\nCheck=false\n\n[Reader]\nTheme=dusk\nZoom=125\nLanguage=ja\n"
        );
    }

    #[test]
    fn a_key_written_twice_keeps_one_line_with_the_new_value() {
        let existing = "[Reader]\nTheme=light\nTheme=dark\n";
        let written = DUSK_JA.write_into(existing);
        assert_eq!(written, "[Reader]\nTheme=dusk\nZoom=125\nLanguage=ja\n");
    }

    #[test]
    fn writing_twice_changes_nothing_more() {
        let once = DUSK_JA.write_into("[Updates]\nCheck=true\n");
        assert_eq!(DUSK_JA.write_into(&once), once);
    }
}
