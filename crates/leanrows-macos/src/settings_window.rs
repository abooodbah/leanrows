//! The settings window: theme, language, zoom, and every keyboard shortcut.
//!
//! It holds the same sections as the Windows settings panel, in the same
//! order, without the update check: the macOS app makes no network request,
//! so there is nothing to switch on. Cmd+, or F1 opens it; Esc closes it.
//! It is built again when the language changes.

use leanrows_shell::localization::{LanguageSetting, current, fill, strings};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSFont, NSPanel, NSPopUpButton,
    NSResponder, NSScrollView, NSTextField, NSView, NSWindowStyleMask,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSPoint, NSRect, NSSize, NSString};

use crate::menus::plain;
use crate::prefs::Prefs;
use crate::shortcuts::{SHORTCUTS, groups};
use leanrows_shell::themes::ThemeMode;

const WIDTH: f64 = 520.0;
const HEIGHT: f64 = 600.0;
const MARGIN: f64 = 20.0;
const LINE: f64 = 22.0;
const KEYS_WIDTH: f64 = 170.0;
/// Three lines of the small note font.
const NOTE_HEIGHT: f64 = 44.0;

#[allow(unsafe_code)]
mod flipped {
    use super::{NSObject, NSResponder, NSView};
    use objc2::{MainThreadOnly, define_class};

    define_class!(
        // SAFETY: NSView may be subclassed; `Flipped` adds no ivars and does
        // not implement `Drop`.
        #[unsafe(super(NSView, NSResponder, NSObject))]
        #[thread_kind = MainThreadOnly]
        pub struct Flipped;

        impl Flipped {
            #[unsafe(method(isFlipped))]
            fn is_flipped(&self) -> bool {
                true
            }
        }
    );
}

use flipped::Flipped;

/// The settings window and the controls the app updates.
pub struct SettingsWindow {
    pub panel: Retained<NSPanel>,
    pub theme: Retained<NSPopUpButton>,
    pub language: Retained<NSPopUpButton>,
    zoom: Retained<NSTextField>,
    /// How many shortcut rows the list shows.
    pub shortcut_rows: usize,
}

impl SettingsWindow {
    /// Builds the window for `prefs`. `target` receives `themeChosen:`,
    /// `languageChosen:` and `menuCommand:` (for the zoom buttons).
    #[must_use]
    #[allow(
        clippy::too_many_lines,
        reason = "it lays out the window's sections in order"
    )]
    pub fn new(mtm: MainThreadMarker, target: &AnyObject, prefs: Prefs) -> Self {
        let text = strings();
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT));
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            frame,
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: the app keeps a strong reference to the panel, so it must
        // not release itself when closed.
        #[allow(unsafe_code)]
        unsafe {
            panel.setReleasedWhenClosed(false);
        }
        panel.setTitle(&NSString::from_str(&plain(text.settings_title)));

        let document = Flipped::alloc(mtm).set_ivars(());
        // SAFETY: `initWithFrame:` is NSView's designated initializer.
        #[allow(unsafe_code)]
        let document: Retained<Flipped> =
            unsafe { msg_send![super(document), initWithFrame: frame] };
        let mut y = MARGIN;
        let place_at = |view: &NSView, x: f64, y: f64, width: f64, height: f64| {
            view.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)));
            document.addSubview(view);
        };

        let heading = label(mtm, &plain(text.settings_title));
        heading.setFont(Some(&NSFont::boldSystemFontOfSize(17.0)));
        place_at(&heading, MARGIN, y, WIDTH - 2.0 * MARGIN, 24.0);
        y += 40.0;

        place_at(&section(mtm, text.settings_theme), MARGIN, y, 200.0, LINE);
        y += LINE + 4.0;
        let theme = popup(mtm, target, sel!(themeChosen:));
        for mode in ThemeMode::ALL {
            theme.addItemWithTitle(&NSString::from_str(mode.label()));
        }
        theme.selectItemAtIndex(index_of(&ThemeMode::ALL, prefs.theme));
        place_at(&theme, MARGIN, y, 220.0, 26.0);
        y += 40.0;

        place_at(
            &section(mtm, text.settings_language),
            MARGIN,
            y,
            200.0,
            LINE,
        );
        y += LINE + 4.0;
        let language = popup(mtm, target, sel!(languageChosen:));
        for setting in LanguageSetting::ALL {
            language.addItemWithTitle(&NSString::from_str(&setting.label_in(current())));
        }
        language.selectItemAtIndex(index_of(&LanguageSetting::ALL, prefs.language));
        place_at(&language, MARGIN, y, 220.0, 26.0);
        y += 40.0;

        place_at(&section(mtm, text.settings_zoom), MARGIN, y, 200.0, LINE);
        y += LINE + 4.0;
        let zoom_out = button(mtm, "−", target, crate::shortcuts::Command::ZoomOut);
        place_at(&zoom_out, MARGIN, y, 40.0, 26.0);
        let zoom = label(mtm, &format!("{}%", prefs.zoom));
        zoom.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        place_at(&zoom, MARGIN + 44.0, y, 60.0, 22.0);
        let zoom_in = button(mtm, "+", target, crate::shortcuts::Command::ZoomIn);
        place_at(&zoom_in, MARGIN + 108.0, y, 40.0, 26.0);
        let reset = button(
            mtm,
            &plain(text.settings_zoom_reset),
            target,
            crate::shortcuts::Command::ActualSize,
        );
        place_at(&reset, MARGIN + 156.0, y, 90.0, 26.0);
        y += 44.0;

        place_at(
            &section(mtm, text.settings_shortcuts),
            MARGIN,
            y,
            300.0,
            LINE,
        );
        y += LINE + 4.0;
        let mut shortcut_rows = 0;
        for group in groups(text) {
            let title = label(mtm, group);
            title.setFont(Some(&NSFont::boldSystemFontOfSize(13.0)));
            place_at(&title, MARGIN, y, WIDTH - 2.0 * MARGIN, LINE);
            y += LINE;
            for entry in SHORTCUTS.iter().filter(|entry| entry.group(text) == group) {
                place_at(
                    &label(mtm, entry.keys(text)),
                    MARGIN + 12.0,
                    y,
                    KEYS_WIDTH,
                    LINE,
                );
                place_at(
                    &label(mtm, entry.action(text)),
                    MARGIN + 12.0 + KEYS_WIDTH,
                    y,
                    WIDTH - 2.0 * MARGIN - 12.0 - KEYS_WIDTH,
                    LINE,
                );
                shortcut_rows += 1;
                y += LINE;
            }
            y += 8.0;
        }

        place_at(&section(mtm, text.settings_places), MARGIN, y, 300.0, LINE);
        y += LINE + 4.0;
        let note = NSTextField::wrappingLabelWithString(
            &NSString::from_str(text.settings_places_note),
            mtm,
        );
        note.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        place_at(&note, MARGIN, y, WIDTH - 2.0 * MARGIN, NOTE_HEIGHT);
        y += NOTE_HEIGHT + 4.0;
        // SAFETY: the target is the app delegate, which lives as long as the
        // app; `forgetPlaces:` takes the sender.
        #[allow(unsafe_code)]
        let forget = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(text.settings_places_forget),
                Some(target),
                Some(sel!(forgetPlaces:)),
                mtm,
            )
        };
        place_at(&forget, MARGIN, y, 320.0, 26.0);
        y += 44.0;

        // Esc closes the window, as on Windows.
        // SAFETY: `performClose:` is NSWindow's, sent to this panel.
        #[allow(unsafe_code)]
        let close = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(&plain(text.settings_close)),
                Some(&panel),
                Some(sel!(performClose:)),
                mtm,
            )
        };
        close.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        place_at(&close, WIDTH - MARGIN - 140.0, y, 140.0, 26.0);
        y += 40.0;

        document.setFrameSize(NSSize::new(WIDTH, y));
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), frame);
        scroll.setHasVerticalScroller(true);
        scroll.setDocumentView(Some(&document));
        scroll.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        panel.setContentView(Some(&scroll));
        panel.center();

        Self {
            panel,
            theme,
            language,
            zoom,
            shortcut_rows,
        }
    }

    pub fn show(&self) {
        self.panel.makeKeyAndOrderFront(None);
    }

    pub fn set_zoom(&self, zoom: u32) {
        self.zoom
            .setStringValue(&NSString::from_str(&fill("{zoom}%", &[("zoom", &zoom)])));
    }

    pub fn set_theme(&self, theme: ThemeMode) {
        self.theme
            .selectItemAtIndex(index_of(&ThemeMode::ALL, theme));
    }
}

fn index_of<T: PartialEq + Copy>(all: &[T], value: T) -> isize {
    all.iter()
        .position(|item| *item == value)
        .and_then(|index| isize::try_from(index).ok())
        .unwrap_or(0)
}

fn label(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    NSTextField::labelWithString(&NSString::from_str(text), mtm)
}

/// A section heading: the Windows panel's capitals, in a small bold font.
fn section(mtm: MainThreadMarker, text: &str) -> Retained<NSTextField> {
    let heading = label(mtm, &plain(text));
    heading.setFont(Some(&NSFont::boldSystemFontOfSize(11.0)));
    heading
}

fn popup(
    mtm: MainThreadMarker,
    target: &AnyObject,
    action: objc2::runtime::Sel,
) -> Retained<NSPopUpButton> {
    let popup = NSPopUpButton::initWithFrame_pullsDown(
        NSPopUpButton::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(220.0, 26.0)),
        false,
    );
    // SAFETY: the target is the app delegate, which lives as long as the
    // app, and the action takes the sender.
    #[allow(unsafe_code)]
    unsafe {
        popup.setTarget(Some(target));
        popup.setAction(Some(action));
    }
    popup
}

fn button(
    mtm: MainThreadMarker,
    title: &str,
    target: &AnyObject,
    command: crate::shortcuts::Command,
) -> Retained<NSButton> {
    // SAFETY: the target is the app delegate, which lives as long as the
    // app; `menuCommand:` takes the sender and reads its tag.
    #[allow(unsafe_code)]
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(sel!(menuCommand:)),
            mtm,
        )
    };
    button.setTag(crate::menus::tag_of(command));
    button
}
