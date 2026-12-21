//! Themes, the settings panel and the interface language on an X display,
//! driven by `--tabs-test`: the GTK port of the Windows language smoke
//! (`tests/qa/Test-LeanRowsLanguages.ps1`), the theme button, the settings
//! panel and the label width check.
//!
//! - Each launch keeps its settings in a folder of the test's own
//!   (`XDG_CONFIG_HOME`); the tests write and read `leanrows/settings.ini`
//!   there.
//! - The words a window must show come from the shared string tables, not
//!   from text written here.
//! - Keys go through the window's own shortcut table (`key`), and the
//!   theme, settings and Esc keys once more as real key presses from
//!   `xdotool`.
//! - What a theme paints is read back from the drawn chrome's pixels.
//!
//! These need an X display, a session bus, `xdotool` and `xsettingsd`, so
//! they are ignored in the ordinary test run. CI runs them under
//! `xvfb-run` and `dbus-run-session`; the label width check runs in its own
//! job with the Noto CJK fonts installed.

#![cfg(target_os = "linux")]

mod display;

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use leanrows_shell::localization::{Language, Strings, english, strings_for};
use leanrows_shell::shortcuts::SHORTCUTS;
use leanrows_shell::themes::{DARK, DIM, DUSK, LIGHT, ThemeColors};

/// The longest one command may take to answer.
const STEP_TIMEOUT: Duration = Duration::from_mins(1);

/// The longest a condition may take to hold after a command.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(30);

/// A small file to open in the language checks.
const SMALL_CSV: &str = "name,count\nalpha,1\nbeta,2\n";

/// The settings panel's width inside its 1 px left border, as GTK reports
/// it: `settings_panel.rs`'s `PANEL_WIDTH` of 320, as the Windows panel's.
/// Its words wrap to fit it in every language.
const PANEL_WIDTH: u64 = 319;

/// The widest the window's minimum width may be, in px, in every language,
/// with and without the settings panel: the toolbar's first narrow stage
/// leaves Match case, the Find arrows, Reload and Go to row to the More
/// menu, so the window fits a 960 px wide screen area.
const NARROWEST_WINDOW: u64 = 960;

/// Whether a window whose minimum width is `width` px fits
/// [`NARROWEST_WINDOW`].
fn fits_the_narrowest_window(width: u64) -> bool {
    width <= NARROWEST_WINDOW
}

#[test]
fn the_narrowest_window_takes_960_px_and_refuses_961() {
    assert!(fits_the_narrowest_window(960));
    assert!(!fits_the_narrowest_window(961));
}

/// A running `--tabs-test` window.
struct App {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
}

impl App {
    /// Starts a window whose settings live in `config`, with `environment`
    /// on top of the pinned C locale.
    fn start(config: &Path, environment: &[(&str, &str)]) -> Result<Self, String> {
        let mut command = display::command();
        command
            .arg("--tabs-test")
            .env("XDG_CONFIG_HOME", config)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        for (name, value) in environment {
            if value.is_empty() {
                command.env_remove(name);
            } else {
                command.env(name, value);
            }
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("cannot start {}: {error}", display::BINARY))?;
        let stdin = child.stdin.take().ok_or("the app has no stdin")?;
        let stdout = child.stdout.take().ok_or("the app has no stdout")?;
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut app = Self {
            child,
            stdin,
            lines,
        };
        app.reply("ready")?;
        Ok(app)
    }

    /// The next report named `reply`; earlier reports are printed and
    /// skipped.
    fn reply(&mut self, reply: &str) -> Result<String, String> {
        let wanted = format!("\"reply\":\"{reply}\"");
        loop {
            let line = self
                .lines
                .recv_timeout(STEP_TIMEOUT)
                .map_err(|_| format!("no {reply} report from the app"))?;
            if !line.starts_with('{') {
                continue;
            }
            println!("app: {line}");
            if line.contains(&wanted) {
                return Ok(line);
            }
        }
    }

    /// Sends one command and returns the report named `reply`.
    fn run(&mut self, command: &str, reply: &str) -> Result<String, String> {
        writeln!(self.stdin, "{command}")
            .map_err(|error| format!("cannot send {command}: {error}"))?;
        self.stdin
            .flush()
            .map_err(|error| format!("cannot send {command}: {error}"))?;
        self.reply(reply)
    }

    /// Sends one command whose report is the tabs report.
    fn send(&mut self, command: &str) -> Result<String, String> {
        let verb = command.split(' ').next().unwrap_or(command).to_owned();
        self.run(command, &verb)
    }

    /// Opens a file and waits until its tab settles.
    fn open(&mut self, path: &Path) -> Result<(), String> {
        self.run(&format!("open {}", path.display()), "open")?;
        self.run("wait", "wait")?;
        Ok(())
    }

    /// The settings report, once a frame was drawn after the last change.
    fn settings(&mut self) -> Result<String, String> {
        self.run("settings", "settings")
    }

    /// Every word the window shows, in tree order.
    fn words(&mut self) -> Result<Vec<String>, String> {
        let line = self.run("labels", "labels")?;
        Ok(json_strings(&line, "words"))
    }

    /// The first settings report for which `holds` is true, within
    /// [`SETTLE_TIMEOUT`].
    fn until(&mut self, what: &str, holds: impl Fn(&str) -> bool) -> Result<String, String> {
        let deadline = Instant::now() + SETTLE_TIMEOUT;
        loop {
            let line = self.settings()?;
            if holds(&line) {
                return Ok(line);
            }
            if Instant::now() > deadline {
                return Err(format!("{what} did not happen: {line}"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn finish(mut self) -> Result<(), String> {
        let _ = writeln!(self.stdin);
        drop(self.stdin);
        let status = display::wait_with_timeout(self.child, Duration::from_secs(30))?;
        if status.success {
            Ok(())
        } else {
            Err(String::from("the app did not exit 0"))
        }
    }
}

/// A new, empty folder for one test.
fn scratch(name: &str) -> Result<PathBuf, String> {
    let directory =
        std::env::temp_dir().join(format!("leanrows-settings-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    Ok(directory)
}

/// Writes `text` as the settings file under `config`.
fn save_settings(config: &Path, text: &str) -> Result<(), String> {
    let folder = config.join("leanrows");
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    std::fs::write(folder.join("settings.ini"), text).map_err(|error| error.to_string())
}

/// The settings file under `config`, or an empty string.
fn saved(config: &Path) -> String {
    std::fs::read_to_string(config.join("leanrows").join("settings.ini")).unwrap_or_default()
}

/// The string after `"key":` in a flat JSON line, unescaped.
fn text(line: &str, key: &str) -> String {
    display::string(line, key).map(unescape).unwrap_or_default()
}

fn flag(line: &str, key: &str) -> bool {
    display::boolean(line, key).unwrap_or(false)
}

fn count(line: &str, key: &str) -> u64 {
    display::number(line, key).unwrap_or(u64::MAX)
}

/// A JSON string's text.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('b') => out.push('\u{08}'),
            Some('f') => out.push('\u{0C}'),
            Some('u') => {
                let code: String = chars.by_ref().take(4).collect();
                if let Some(decoded) = u32::from_str_radix(&code, 16).ok().and_then(char::from_u32)
                {
                    out.push(decoded);
                }
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// The strings of the array after `"key":` in a JSON line.
fn json_strings(line: &str, key: &str) -> Vec<String> {
    let Some(start) = line.find(&format!("\"{key}\":[")) else {
        return Vec::new();
    };
    let mut values = Vec::new();
    let mut rest = &line[start + key.len() + 4..];
    while let Some(open) = rest.strip_prefix('"') {
        let mut escaped = false;
        let mut end = None;
        for (index, character) in open.char_indices() {
            match character {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => {
                    end = Some(index);
                    break;
                }
                _ => escaped = false,
            }
        }
        let Some(end) = end else {
            break;
        };
        values.push(unescape(&open[..end]));
        rest = open[end + 1..].trim_start_matches(',');
    }
    values
}

/// The objects of the array after `"key":` in a JSON line, as text.
fn json_objects<'a>(line: &'a str, key: &str) -> Vec<&'a str> {
    let Some(start) = line.find(&format!("\"{key}\":[")) else {
        return Vec::new();
    };
    let body = &line[start + key.len() + 4..];
    let mut objects = Vec::new();
    let (mut depth, mut in_string, mut escaped, mut from) = (0_u32, false, false, 0);
    for (index, character) in body.char_indices() {
        if in_string {
            match character {
                '\\' if !escaped => escaped = true,
                '"' if !escaped => in_string = false,
                _ => escaped = false,
            }
            continue;
        }
        match character {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    from = index;
                }
                depth += 1;
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    objects.push(&body[from..=index]);
                }
            }
            ']' if depth == 0 => break,
            _ => {}
        }
    }
    objects
}

/// Runs `xdotool` with `arguments`.
fn xdotool(arguments: &[&str]) -> Result<String, String> {
    let output = Command::new("timeout")
        .arg("10")
        .arg("xdotool")
        .args(arguments)
        .output()
        .map_err(|error| format!("cannot run xdotool: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "xdotool {arguments:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Focuses the window named `title` and returns a key press function.
fn real_keys(title: &str) -> Result<impl Fn(&str) -> Result<String, String>, String> {
    let window = xdotool(&["search", "--sync", "--onlyvisible", "--name", title])?;
    let window = window.lines().next().unwrap_or_default().to_owned();
    xdotool(&["windowfocus", "--sync", &window])?;
    Ok(|keys: &str| xdotool(&["key", "--clearmodifiers", keys]))
}

/// An XSETTINGS manager that gives the display a theme name, as a desktop
/// does, until it is dropped.
struct ThemeSettings {
    manager: Child,
    directory: PathBuf,
}

impl ThemeSettings {
    fn start(theme: &str) -> Result<Self, String> {
        let directory = scratch("xsettings")?;
        let config = directory.join("xsettingsd.conf");
        std::fs::write(&config, format!("Net/ThemeName \"{theme}\"\n"))
            .map_err(|error| error.to_string())?;
        let manager = Command::new("xsettingsd")
            .arg("-c")
            .arg(&config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("cannot start xsettingsd: {error}"))?;
        // xsettingsd takes the XSETTINGS selection when it starts; give it
        // a moment before GTK opens the display.
        std::thread::sleep(Duration::from_secs(1));
        Ok(Self { manager, directory })
    }
}

impl Drop for ThemeSettings {
    fn drop(&mut self) {
        let _ = self.manager.kill();
        let _ = self.manager.wait();
        let _ = std::fs::remove_dir_all(&self.directory);
    }
}

/// The words the Windows language smoke checks, from `language`'s table.
fn checked_words(table: &Strings) -> [(&'static str, &'static str); 5] {
    [
        ("open_button", table.open_button),
        ("empty_open_button", table.empty_open_button),
        ("welcome_caption", table.welcome_caption),
        ("welcome_body", table.welcome_body),
        ("idle_file_meta", table.idle_file_meta),
    ]
}

/// Checks that `words` shows `language`'s words, and not the English Open
/// button when `language` is not English.
fn assert_shows(words: &[String], language: Language, what: &str) {
    for (key, word) in checked_words(strings_for(language)) {
        assert!(
            words.contains(&format!("label:{word}")),
            "{what}: the window does not show {key} as {word:?}; it shows {words:?}"
        );
    }
    if language != Language::English {
        let english_open = format!("label:{}", english().open_button);
        assert!(
            !words.contains(&english_open),
            "{what}: the Open button is still in English: {words:?}"
        );
    }
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_window_shows_the_saved_language_or_the_systems() -> Result<(), String> {
    // As the Windows smoke: each choice saved where the panel saves it.
    // `system` follows the locale, here Japanese through LANGUAGE.
    for (choice, language) in [
        ("ja", Language::Japanese),
        ("zh-CN", Language::ChineseSimplified),
        ("ru", Language::Russian),
        ("en", Language::English),
        ("system", Language::Japanese),
    ] {
        let config = scratch(&format!("saved-{choice}"))?;
        save_settings(&config, &format!("[Reader]\nLanguage={choice}\n"))?;
        let mut app = App::start(&config, &[("LANGUAGE", "ja_JP")])?;
        let words = app.words()?;
        assert_shows(&words, language, choice);
        let report = app.settings()?;
        assert_eq!(text(&report, "language"), language.tag(), "{report}");
        assert_eq!(text(&report, "language_setting"), choice, "{report}");
        // GLib names the locale as locale.alias spells it, ja_JP.eucJP on
        // Ubuntu; the window resolves that to Japanese.
        assert!(text(&report, "system_tag").starts_with("ja_JP"), "{report}");
        // The settings path is the scratch folder's, as GLib reads
        // XDG_CONFIG_HOME.
        assert_eq!(
            PathBuf::from(text(&report, "settings_path")),
            config.join("leanrows").join("settings.ini"),
            "{report}"
        );
        app.finish()?;
        // Only reading the choice never writes the file.
        assert_eq!(saved(&config), format!("[Reader]\nLanguage={choice}\n"));
        let _ = std::fs::remove_dir_all(&config);
    }
    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_locale_picks_the_language_when_nothing_is_saved() -> Result<(), String> {
    // GLib's order: LANGUAGE before LC_ALL, LC_MESSAGES and LANG. LC_ALL
    // stays C.UTF-8, which the C library always has.
    for (language_variable, language) in [
        ("ja_JP", Language::Japanese),
        ("zh_CN", Language::ChineseSimplified),
        ("zh_CN:ja", Language::ChineseSimplified),
        ("ru_RU", Language::Russian),
        ("ru_RU.UTF-8", Language::Russian),
        ("uk_UA", Language::English),
        ("be_BY", Language::English),
        ("zh_TW", Language::English),
        ("fr_FR", Language::English),
        ("", Language::English),
    ] {
        let config = scratch("locale")?;
        let mut app = App::start(&config, &[("LANGUAGE", language_variable)])?;
        assert_shows(&app.words()?, language, language_variable);
        let report = app.settings()?;
        assert_eq!(text(&report, "language_setting"), "system", "{report}");
        app.finish()?;
        assert_eq!(saved(&config), "", "nothing chosen, nothing saved");
        let _ = std::fs::remove_dir_all(&config);
    }
    // A saved English stands over a Japanese locale.
    let config = scratch("locale-saved")?;
    save_settings(&config, "[Reader]\nLanguage=en\n")?;
    let mut app = App::start(&config, &[("LANGUAGE", "ja_JP")])?;
    assert_shows(&app.words()?, Language::English, "saved en over ja");
    app.finish()?;
    let _ = std::fs::remove_dir_all(&config);
    Ok(())
}

/// The words of a window with two files open, so the tab strip shows,
/// the Go to row box open, and the settings panel open.
fn words_with_everything_built(app: &mut App, files: &[PathBuf; 2]) -> Result<Vec<String>, String> {
    for file in files {
        app.open(file)?;
    }
    app.send("key <Control>g")?;
    app.run("key F1", "key")?;
    words_with_goto_shown(app)
}

/// Every word the window shows with the Go to row box shown again: after
/// a choice in the panel the box is no longer shown.
fn words_with_goto_shown(app: &mut App) -> Result<Vec<String>, String> {
    app.send("key <Control>g")?;
    app.words()
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn a_language_switch_shows_what_a_launch_in_that_language_shows() -> Result<(), String> {
    let folder = scratch("switch")?;
    let files = [folder.join("small.csv"), folder.join("second.csv")];
    for file in &files {
        std::fs::write(file, SMALL_CSV).map_err(|error| error.to_string())?;
    }
    for (choice, language) in [
        ("ja", Language::Japanese),
        ("zh-CN", Language::ChineseSimplified),
        ("ru", Language::Russian),
    ] {
        // A launch in the language.
        let cold_config = scratch(&format!("cold-{choice}"))?;
        save_settings(&cold_config, &format!("[Reader]\nLanguage={choice}\n"))?;
        let mut cold = App::start(&cold_config, &[])?;
        let cold_words = words_with_everything_built(&mut cold, &files)?;
        cold.finish()?;
        let open = format!("label:{}", strings_for(language).open_button);
        assert!(
            cold_words.contains(&open),
            "cold: no {open:?} in {cold_words:?}"
        );

        // A launch in English, switched from the panel.
        let live_config = scratch(&format!("live-{choice}"))?;
        save_settings(&live_config, "# kept\n[Updates]\nCheck=true\n")?;
        let mut live = App::start(&live_config, &[])?;
        let english_words = words_with_everything_built(&mut live, &files)?;
        assert_ne!(
            english_words, cold_words,
            "the launches differ before the switch"
        );
        let switched = live.run(&format!("choose language {choice}"), "choose")?;
        assert_eq!(text(&switched, "language"), language.tag(), "{switched}");
        assert_eq!(text(&switched, "language_radio"), choice, "{switched}");
        let live_words = words_with_goto_shown(&mut live)?;
        live.finish()?;
        assert_eq!(
            live_words, cold_words,
            "after the switch to {choice} the window shows other words than a launch in it"
        );
        // The choice is saved with the theme and zoom, after the groups
        // the file already held.
        assert_eq!(
            saved(&live_config),
            format!(
                "# kept\n[Updates]\nCheck=true\n\n[Reader]\nTheme=system\nZoom=100\nLanguage={choice}\n"
            )
        );
        let _ = std::fs::remove_dir_all(&cold_config);
        let _ = std::fs::remove_dir_all(&live_config);
    }
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}

/// Checks that the window paints `colors`: the toolbar and status strip
/// on the surface colour, the empty state on the canvas, the grid's text
/// in the primary text colour, and GTK's dark controls for a dark theme.
fn assert_paints(report: &str, colors: &ThemeColors, dark: bool) {
    assert!(flag(report, "painted"), "{report}");
    assert_eq!(
        text(report, "toolbar_pixel"),
        colors.surface.hex(),
        "{report}"
    );
    assert_eq!(
        text(report, "status_pixel"),
        colors.surface.hex(),
        "{report}"
    );
    assert_eq!(text(report, "empty_pixel"), colors.canvas.hex(), "{report}");
    assert_eq!(
        text(report, "grid_color"),
        colors.text_primary.hex(),
        "{report}"
    );
    assert_eq!(flag(report, "prefer_dark"), dark, "{report}");
}

/// The desktop turns its dark preference on while Light is chosen: the
/// window keeps Light's own controls, and System then follows the
/// desktop's new preference, and its next one. Starts and ends on System.
fn assert_follows_the_desktops_dark(app: &mut App) -> Result<(), String> {
    app.send("key <Control><Shift>t")?;
    app.until("light again", |line| text(line, "theme") == "light")?;
    let turned = app.run("desktop-dark true", "desktop-dark")?;
    assert!(!flag(&turned, "prefer_dark"), "{turned}");
    for _ in ["dark", "dim", "dusk", "system"] {
        app.send("key <Control><Shift>t")?;
    }
    let followed = app.until("system again", |line| text(line, "theme") == "system")?;
    assert!(flag(&followed, "prefer_dark"), "{followed}");
    let off = app.run("desktop-dark false", "desktop-dark")?;
    assert!(!flag(&off, "prefer_dark"), "{off}");
    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn each_theme_paints_its_colours_and_is_kept_for_the_next_launch() -> Result<(), String> {
    let config = scratch("themes")?;
    let mut app = App::start(&config, &[])?;
    let system = app.settings()?;
    assert_eq!(text(&system, "theme"), "system", "{system}");
    assert!(!flag(&system, "painted"), "{system}");
    assert!(!flag(&system, "prefer_dark"), "{system}");
    assert_eq!(text(&system, "swatch"), "lr-swatch-system", "{system}");
    assert_eq!(
        text(&system, "theme_label"),
        english().theme_system,
        "{system}"
    );
    assert_eq!(
        text(&system, "theme_tooltip"),
        "Theme: System (Light) (Ctrl+Shift+T)",
        "{system}"
    );
    assert_eq!(
        text(&system, "settings_tooltip"),
        "Settings and shortcuts (Ctrl+/)",
        "{system}"
    );
    assert!(
        !flag(&system, "panel_built"),
        "the panel is built on first open: {system}"
    );
    let desktop = (
        text(&system, "toolbar_pixel"),
        text(&system, "empty_pixel"),
        text(&system, "grid_color"),
    );

    // The theme shortcut steps through the themes in LeanMark's order.
    for (name, label, colors, dark) in [
        ("light", english().theme_light, &LIGHT, false),
        ("dark", english().theme_dark, &DARK, true),
        ("dim", english().theme_dim, &DIM, true),
        ("dusk", english().theme_dusk, &DUSK, true),
    ] {
        app.send("key <Control><Shift>t")?;
        let report = app.until(name, |line| text(line, "theme") == name)?;
        assert_paints(&report, colors, dark);
        assert_eq!(
            text(&report, "swatch"),
            format!("lr-swatch-{name}"),
            "{report}"
        );
        assert_eq!(text(&report, "theme_label"), label, "{report}");
        assert_eq!(
            text(&report, "theme_tooltip"),
            format!("Theme: {label} (Ctrl+Shift+T)"),
            "{report}"
        );
        assert_eq!(
            saved(&config),
            format!("[Reader]\nTheme={name}\nZoom=100\nLanguage=system\n")
        );
    }
    // Back to System: the desktop's theme again, nothing of Dusk's left.
    app.send("key <Control><Shift>t")?;
    let back = app.until("system", |line| text(line, "theme") == "system")?;
    assert!(!flag(&back, "painted"), "{back}");
    assert!(!flag(&back, "prefer_dark"), "{back}");
    assert_eq!(
        (
            text(&back, "toolbar_pixel"),
            text(&back, "empty_pixel"),
            text(&back, "grid_color"),
        ),
        desktop,
        "{back}"
    );

    assert_follows_the_desktops_dark(&mut app)?;

    // The theme button steps the same way.
    let clicked = app.run("click theme", "click")?;
    assert_eq!(text(&clicked, "theme"), "light", "{clicked}");
    // So does the More menu's entry, which names the theme shown.
    let menu = app.run("more-menu", "more-menu")?;
    assert!(
        menu.contains("{\"label\":\"Theme: Light\",\"action\":\"change-theme\""),
        "{menu}"
    );
    app.run("menu change-theme", "menu")?;
    app.until("the menu's theme", |line| text(line, "theme") == "dark")?;
    // The panel's choices pick a theme directly and stay in step.
    app.run("key F1", "key")?;
    let chosen = app.run("choose theme dim", "choose")?;
    assert_paints(&chosen, &DIM, true);
    assert_eq!(text(&chosen, "theme_radio"), "dim", "{chosen}");
    app.send("key <Control><Shift>t")?;
    let stepped = app.until("dusk", |line| text(line, "theme") == "dusk")?;
    assert_eq!(text(&stepped, "theme_radio"), "dusk", "{stepped}");
    app.finish()?;

    // The next launch starts in Dusk.
    let mut again = App::start(&config, &[])?;
    let restored = again.settings()?;
    assert_eq!(text(&restored, "theme"), "dusk", "{restored}");
    assert_paints(&restored, &DUSK, true);
    again.finish()?;
    let _ = std::fs::remove_dir_all(&config);
    Ok(())
}

#[test]
#[ignore = "needs X11 and xsettingsd; CI runs it"]
fn high_contrast_stands_a_saved_theme_down() -> Result<(), String> {
    let config = scratch("contrast")?;
    let written = "[Reader]\nTheme=dusk\nZoom=100\nLanguage=system\n";
    save_settings(&config, written)?;
    let result = ThemeSettings::start("HighContrast").and_then(|settings| {
        let run = (|| {
            let mut app = App::start(&config, &[])?;
            let report = app.settings()?;
            app.finish()?;
            Ok::<String, String>(report)
        })();
        drop(settings);
        run
    });
    let report = result?;
    assert!(flag(&report, "high_contrast"), "{report}");
    // Dusk paints nothing and asks for no dark controls; the choice stays.
    assert!(!flag(&report, "painted"), "{report}");
    assert!(!flag(&report, "prefer_dark"), "{report}");
    assert_ne!(
        text(&report, "toolbar_pixel"),
        DUSK.surface.hex(),
        "{report}"
    );
    assert_eq!(text(&report, "theme"), "dusk", "{report}");
    // The theme button says high contrast stands the theme down, and whose
    // setting that is.
    assert_eq!(
        text(&report, "theme_tooltip"),
        "Theme: Dusk (desktop high contrast) (Ctrl+Shift+T)",
        "{report}"
    );
    assert_eq!(saved(&config), written);
    let _ = std::fs::remove_dir_all(&config);
    Ok(())
}

/// Checks that the open panel shows every shortcut, its headings, the
/// language names and the version.
fn assert_panel_words(words: &[String], text_table: &Strings) {
    for shortcut in SHORTCUTS {
        let keys = format!("label:{}", shortcut.keys(text_table));
        let action = format!("label:{}", shortcut.action(text_table));
        assert!(
            words.contains(&keys) && words.contains(&action),
            "{keys} {action}"
        );
    }
    for word in [
        text_table.settings_title,
        text_table.settings_theme,
        text_table.settings_zoom,
        text_table.settings_language,
        text_table.settings_shortcuts,
        text_table.settings_zoom_reset,
        text_table.language_system,
        "English",
        "简体中文",
        "日本語",
    ] {
        assert!(
            words.contains(&format!("label:{word}")),
            "{word} in {words:?}"
        );
    }
    assert!(
        words.contains(&format!("label:LeanRows {}", env!("CARGO_PKG_VERSION"))),
        "the version: {words:?}"
    );
    assert!(
        words.contains(&format!("tooltip:{}", text_table.settings_close)),
        "{words:?}"
    );
}

#[test]
#[ignore = "needs an X display and xdotool; CI runs it under xvfb-run and dbus-run-session"]
fn the_settings_panel_lists_every_shortcut_and_gives_the_focus_back() -> Result<(), String> {
    let config = scratch("panel")?;
    let mut app = App::start(&config, &[])?;
    let closed = app.settings()?;
    assert!(!flag(&closed, "panel_built"), "{closed}");
    assert_eq!(text(&closed, "focus"), "empty_open", "{closed}");

    // F1 opens the panel on the chosen theme.
    app.run("key F1", "key")?;
    let open = app.settings()?;
    assert!(
        flag(&open, "panel_open") && flag(&open, "panel_visible"),
        "{open}"
    );
    assert_eq!(text(&open, "focus"), "theme:system", "{open}");
    assert_eq!(text(&open, "theme_radio"), "system", "{open}");
    assert_eq!(text(&open, "language_radio"), "system", "{open}");
    // One row per shortcut, and one heading per group.
    let text_table = english();
    let mut groups: Vec<&str> = Vec::new();
    for shortcut in SHORTCUTS {
        let group = shortcut.group(text_table);
        if groups.last() != Some(&group) {
            groups.push(group);
        }
    }
    assert_eq!(
        count(&open, "shortcut_rows"),
        u64::try_from(SHORTCUTS.len() + groups.len()).unwrap_or(u64::MAX),
        "{open}"
    );
    assert_panel_words(&app.words()?, text_table);
    // F1 again closes it and gives the focus back.
    app.run("key F1", "key")?;
    let shut = app.settings()?;
    assert!(
        !flag(&shut, "panel_open") && !flag(&shut, "panel_visible"),
        "{shut}"
    );
    assert_eq!(text(&shut, "focus"), "empty_open", "{shut}");
    // Ctrl+/ and the settings button open it; its close button shuts it.
    app.run("key <Control>slash", "key")?;
    assert!(flag(&app.settings()?, "panel_open"));
    let by_close = app.run("click settings-close", "click")?;
    assert!(!flag(&by_close, "panel_open"), "{by_close}");
    // The More menu's entry opens it, with the settings key beside it.
    let menu = app.run("more-menu", "more-menu")?;
    assert!(
        menu.contains("{\"label\":\"Settings and shortcuts\",\"action\":\"settings\",\"target\":\"\",\"enabled\":true,\"checked\":null,\"accel\":\"<Control>slash\"}"),
        "{menu}"
    );
    app.run("menu settings", "menu")?;
    let by_menu = app.until("the menu's settings", |line| flag(line, "panel_open"))?;
    assert_eq!(text(&by_menu, "focus"), "theme:system", "{by_menu}");
    app.run("click settings-close", "click")?;
    let by_button = app.run("click settings", "click")?;
    assert!(flag(&by_button, "panel_open"), "{by_button}");

    // The zoom buttons zoom the rows, show it, and keep it.
    let zoomed = app.run("click zoom-in", "click")?;
    assert_eq!(count(&zoomed, "grid_zoom"), 110, "{zoomed}");
    assert_eq!(text(&zoomed, "zoom_value"), "110%", "{zoomed}");
    assert_eq!(
        saved(&config),
        "[Reader]\nTheme=system\nZoom=110\nLanguage=system\n"
    );
    app.send("key <Control>plus")?;
    let keyed = app.until("Ctrl++", |line| count(line, "zoom") == 125)?;
    assert_eq!(text(&keyed, "zoom_value"), "125%", "{keyed}");
    let reset = app.run("click zoom-reset", "click")?;
    assert_eq!(count(&reset, "grid_zoom"), 100, "{reset}");
    app.run("click zoom-out", "click")?;
    app.run("click settings", "click")?;

    // Real key presses: the theme key, the settings key, and Esc in the
    // panel, which closes it.
    let press = real_keys("LeanRows")?;
    press("ctrl+shift+t")?;
    let before = app.until("Ctrl+Shift+T", |line| text(line, "theme") == "light")?;
    let outside = text(&before, "focus");
    assert!(
        !outside.starts_with("theme:") && outside != "panel",
        "{before}"
    );
    press("ctrl+slash")?;
    let opened = app.until("Ctrl+/", |line| flag(line, "panel_open"))?;
    assert_eq!(text(&opened, "focus"), "theme:light", "{opened}");
    press("Escape")?;
    let escaped = app.until("Esc", |line| !flag(line, "panel_open"))?;
    assert_eq!(text(&escaped, "focus"), outside, "{escaped}");
    app.finish()?;

    // The next launch keeps the zoom.
    let mut again = App::start(&config, &[])?;
    let restored = again.settings()?;
    assert_eq!(count(&restored, "grid_zoom"), 90, "{restored}");
    again.finish()?;
    assert_eq!(
        saved(&config),
        "[Reader]\nTheme=light\nZoom=90\nLanguage=system\n"
    );
    let _ = std::fs::remove_dir_all(&config);
    Ok(())
}

/// A menu or box label's words as GTK shows them: no `&` mnemonic marks.
fn shown(label: &str) -> String {
    label.replace('&', "")
}

#[test]
#[ignore = "needs an X display; CI runs it under xvfb-run and dbus-run-session"]
fn the_narrow_toolbar_leaves_four_controls_to_the_more_menu() -> Result<(), String> {
    let config = scratch("narrow")?;
    let fixture = config.join("small.csv");
    std::fs::write(&fixture, SMALL_CSV).map_err(|error| error.to_string())?;
    let mut app = App::start(&config, &[])?;
    app.open(&fixture)?;
    let table = english();

    // The toolbar shows the Find box, the theme, settings, Open and More;
    // Match case, the Find arrows, Reload and Go to row are not shown.
    let words = app.words()?;
    for kept in [
        format!("label:{}", table.open_button),
        format!("tooltip:{}", table.gesture_more_menu),
    ] {
        assert!(words.contains(&kept), "no {kept:?} in {words:?}");
    }
    for left in [
        format!("label:{}", table.match_case),
        format!("label:{}", table.reload_button),
        format!("label:{}", table.goto_button),
        format!("tooltip:{}", shown(table.menu_find_previous)),
        format!("tooltip:{}", shown(table.menu_find_next)),
    ] {
        assert!(!words.contains(&left), "{left:?} shows in {words:?}");
    }

    // Ctrl+G opens the Go to row box under More, with the focus in it.
    app.send("key <Control>g")?;
    app.until("Ctrl+G", |line| text(line, "focus") == "goto")?;
    let words = app.words()?;
    let label = format!("label:{}", shown(table.goto_label));
    assert!(words.contains(&label), "no {label:?} in {words:?}");

    // The More menu has each of the four.
    let menu = app.run("more-menu", "more-menu")?;
    for entry in [
        table.menu_reload,
        table.menu_find_next,
        table.menu_find_previous,
        table.menu_goto,
        table.menu_match_case,
    ] {
        let wanted = format!("\"label\":\"{}\"", shown(entry));
        assert!(menu.contains(&wanted), "no {wanted} in {menu}");
    }
    app.finish()?;
    let _ = std::fs::remove_dir_all(&config);
    Ok(())
}

#[test]
#[ignore = "needs an X display; CI runs it with fonts-noto-cjk in its own job"]
fn every_label_fits_in_chinese_and_japanese() -> Result<(), String> {
    // CI names the font family the labels must be drawn with.
    let wanted_family = std::env::var("LEANROWS_GTK_CJK_FONT").unwrap_or_default();
    let folder = scratch("widths")?;
    let fixture = folder.join("small.csv");
    std::fs::write(&fixture, SMALL_CSV).map_err(|error| error.to_string())?;
    let mut measured = Vec::new();
    for choice in ["en", "zh-CN", "ja", "ru"] {
        let config = scratch(&format!("widths-{choice}"))?;
        save_settings(&config, &format!("[Reader]\nLanguage={choice}\n"))?;
        let mut app = App::start(&config, &[])?;
        // The welcome state, then a file with the panel open, measured
        // once a frame shows the panel.
        let welcome = app.run("label-widths", "label-widths")?;
        app.open(&fixture)?;
        app.run("key F1", "key")?;
        app.until("the panel", |line| flag(line, "panel_visible"))?;
        let panel = app.run("label-widths", "label-widths")?;
        app.finish()?;
        // The window's minimum width, printed for the record: the toolbar
        // leaves four controls to the More menu, so the window fits
        // NARROWEST_WINDOW in every language, with the panel open too.
        for (state, report) in [("welcome", &welcome), ("panel", &panel)] {
            let minimum = count(report, "minimum_width");
            println!("{choice} {state}: minimum width {minimum} px");
            assert!(
                fits_the_narrowest_window(minimum),
                "{choice} {state}: minimum width {minimum} px is over {NARROWEST_WINDOW} px"
            );
        }
        assert_eq!(
            count(&panel, "panel_width"),
            PANEL_WIDTH,
            "{choice}: {panel}"
        );
        measured.push((choice, [welcome, panel], config));
    }
    for (choice, reports, config) in &measured {
        let choice = *choice;
        for report in reports {
            let labels = json_objects(report, "labels");
            assert!(labels.len() > 10, "{choice}: {report}");
            let mut cjk_families = Vec::new();
            for label in labels {
                let words = text(label, "text");
                assert_eq!(
                    count(label, "unknown_glyphs"),
                    0,
                    "{choice}: no font has every glyph of {words:?}: {label}"
                );
                // Pango cut no label short, and a label that does not wrap
                // has its whole natural width.
                let fits = !flag(label, "ellipsized")
                    && (flag(label, "wraps") || count(label, "width") >= count(label, "natural"));
                assert!(fits, "{choice}: {words:?} is clipped: {label}");
                if words
                    .chars()
                    .any(|character| u32::from(character) >= 0x3000)
                {
                    cjk_families.push(text(label, "families"));
                }
            }
            println!("{choice}: CJK labels drawn with {cjk_families:?}");
            if choice == "zh-CN" || choice == "ja" {
                assert!(!cjk_families.is_empty(), "{choice}: no CJK label");
                if !wanted_family.is_empty() {
                    for families in &cjk_families {
                        assert!(
                            families.contains(&wanted_family),
                            "{choice}: a CJK label is drawn with {families}, not {wanted_family}"
                        );
                    }
                }
            }
        }
        let _ = std::fs::remove_dir_all(config);
    }
    let _ = std::fs::remove_dir_all(&folder);
    Ok(())
}
