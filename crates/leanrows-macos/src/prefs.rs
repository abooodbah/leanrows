//! The reader's settings: theme, language and zoom.
//!
//! They are the app's only writes outside `~/Library/Caches/LeanRows`, and
//! they go to `NSUserDefaults` under the bundle identifier, so they live in
//! `~/Library/Preferences/io.github.abooodbah.LeanRows.plist` whether the app
//! runs from its bundle or as a bare binary. The keys and values are the
//! Windows app's registry names: `Theme`, `Language` and `ZoomPercent`.
//!
//! The test modes neither read nor write them, so a CI run starts from the
//! defaults and leaves nothing behind.

use leanrows_shell::localization::LanguageSetting;
use leanrows_shell::zoom::{DEFAULT_ZOOM, normalize_zoom};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_foundation::{NSBundle, NSLocale, NSString, NSUserDefaults};

use leanrows_shell::themes::ThemeMode;

/// The bundle identifier, as in the app's `Info.plist`.
pub const BUNDLE_IDENTIFIER: &str = "io.github.abooodbah.LeanRows";

const THEME_KEY: &str = "Theme";
const LANGUAGE_KEY: &str = "Language";
const ZOOM_KEY: &str = "ZoomPercent";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Prefs {
    pub theme: ThemeMode,
    pub language: LanguageSetting,
    /// The grid's zoom in percent, one of `leanrows_shell::zoom::ZOOM_LEVELS`.
    pub zoom: u32,
}

impl Prefs {
    /// The settings a fresh install starts with.
    #[must_use]
    pub const fn defaults() -> Self {
        Self {
            theme: ThemeMode::System,
            language: LanguageSetting::System,
            zoom: DEFAULT_ZOOM,
        }
    }

    /// Reads the settings from `store`. A missing or unknown value falls
    /// back to its default, as on Windows.
    #[must_use]
    pub fn load(store: &NSUserDefaults) -> Self {
        let text = |key: &str| {
            store
                .stringForKey(&NSString::from_str(key))
                .map(|value| value.to_string())
                .unwrap_or_default()
        };
        let zoom = u32::try_from(store.integerForKey(&NSString::from_str(ZOOM_KEY)))
            .ok()
            .filter(|zoom| *zoom > 0)
            .map_or(DEFAULT_ZOOM, normalize_zoom);
        Self {
            theme: ThemeMode::parse(&text(THEME_KEY)).unwrap_or_default(),
            language: LanguageSetting::parse(&text(LANGUAGE_KEY)),
            zoom,
        }
    }

    /// Writes the settings to `store`.
    pub fn save(self, store: &NSUserDefaults) {
        let set = |key: &str, value: &str| {
            let value = NSString::from_str(value);
            // SAFETY: an NSString is a property-list object, as the
            // defaults require.
            #[allow(unsafe_code)]
            unsafe {
                store.setObject_forKey(Some(&value), &NSString::from_str(key));
            }
        };
        set(THEME_KEY, self.theme.name());
        set(LANGUAGE_KEY, self.language.name());
        store.setInteger_forKey(
            isize::try_from(self.zoom).unwrap_or(100),
            &NSString::from_str(ZOOM_KEY),
        );
    }
}

/// The defaults under [`BUNDLE_IDENTIFIER`]. From the bundle that is the
/// standard store; from a bare binary it is the same domain opened by name,
/// rather than one named after the executable.
#[must_use]
pub fn store() -> Option<Retained<NSUserDefaults>> {
    let bundled = NSBundle::mainBundle()
        .bundleIdentifier()
        .is_some_and(|identifier| identifier.to_string() == BUNDLE_IDENTIFIER);
    if bundled {
        Some(NSUserDefaults::standardUserDefaults())
    } else {
        NSUserDefaults::initWithSuiteName(
            NSUserDefaults::alloc(),
            Some(&NSString::from_str(BUNDLE_IDENTIFIER)),
        )
    }
}

/// The first of the reader's preferred languages, such as `ja-JP`.
#[must_use]
pub fn system_language_tag() -> String {
    NSLocale::preferredLanguages()
        .firstObject()
        .map(|tag| tag.to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::Prefs;
    use leanrows_shell::localization::LanguageSetting;
    use leanrows_shell::themes::ThemeMode;
    use objc2::AnyThread;
    use objc2_foundation::{NSString, NSUserDefaults};

    const SUITE: &str = "io.github.abooodbah.LeanRows.unit-tests";

    #[test]
    fn settings_round_trip_and_bad_values_fall_back() -> Result<(), String> {
        let suite = NSString::from_str(SUITE);
        let store = NSUserDefaults::initWithSuiteName(NSUserDefaults::alloc(), Some(&suite))
            .ok_or("no test defaults")?;
        store.removePersistentDomainForName(&suite);
        assert_eq!(Prefs::load(&store), Prefs::defaults());

        let chosen = Prefs {
            theme: ThemeMode::Dusk,
            language: LanguageSetting::Japanese,
            zoom: 150,
        };
        chosen.save(&store);
        assert_eq!(Prefs::load(&store), chosen);

        store.setInteger_forKey(133, &NSString::from_str("ZoomPercent"));
        store.setInteger_forKey(-5, &NSString::from_str("Theme"));
        let loaded = Prefs::load(&store);
        assert_eq!(loaded.zoom, 125);
        assert_eq!(loaded.theme, ThemeMode::System);
        store.removePersistentDomainForName(&suite);
        Ok(())
    }
}
