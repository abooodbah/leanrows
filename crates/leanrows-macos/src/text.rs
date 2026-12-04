//! Cell text through Core Text.
//!
//! The grid draws each visible cell as one `CTLine` in the font it holds. The
//! line takes its colour from the context's fill colour, so the grid sets the
//! colour once per run of cells. Nothing here keeps a line after drawing it:
//! only the visible cells are ever laid out.

use objc2_core_foundation::{
    CFAttributedString, CFDictionary, CFRetained, CFString, CFType, CGFloat, CGPoint,
};
use objc2_core_graphics::CGContext;
use objc2_core_text::{
    CTFont, CTFontUIFontType, CTLine, kCTFontAttributeName,
    kCTForegroundColorFromContextAttributeName,
};

/// The grid's font and the attributes its lines share.
pub struct CellFont {
    /// Holds the font, the attribute every line shares.
    attributes: CFRetained<CFDictionary<CFString, CFType>>,
    ascent: CGFloat,
    descent: CGFloat,
}

impl CellFont {
    /// The system's user-interface font at `size` points.
    #[must_use]
    pub fn system(size: CGFloat) -> Option<Self> {
        // SAFETY: `CTFontCreateUIFontForLanguage` takes a font type, a size
        // and an optional language; a null language means the user's.
        #[allow(unsafe_code)]
        let font =
            unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::System, size, None) }?;
        // SAFETY: the Core Text attribute keys are constant strings that the
        // framework defines and keeps for the life of the process.
        #[allow(unsafe_code)]
        let (font_key, colour_key) = unsafe {
            (
                kCTFontAttributeName,
                kCTForegroundColorFromContextAttributeName,
            )
        };
        // SAFETY: `kCFBooleanTrue` is a constant the framework defines.
        #[allow(unsafe_code)]
        let yes = unsafe { objc2_core_foundation::kCFBooleanTrue }?;
        let font_value: &CFType = &font;
        let yes_value: &CFType = yes;
        let attributes =
            CFDictionary::from_slices(&[font_key, colour_key], &[font_value, yes_value]);
        // SAFETY: `font` is a valid CTFont for both calls.
        #[allow(unsafe_code)]
        let (ascent, descent) = unsafe { (font.ascent(), font.descent()) };
        Some(Self {
            attributes,
            ascent,
            descent,
        })
    }

    #[must_use]
    pub const fn ascent(&self) -> CGFloat {
        self.ascent
    }

    #[must_use]
    pub const fn descent(&self) -> CGFloat {
        self.descent
    }

    /// Draws `text` with its baseline at `baseline`, in the context's fill
    /// colour. The caller clips to the cell. The context's text matrix must
    /// already undo a flipped view's flip.
    pub fn draw(&self, context: &CGContext, text: &str, baseline: CGPoint) {
        if text.is_empty() {
            return;
        }
        let string = CFString::from_str(text);
        // SAFETY: the string and the attribute dictionary are valid CF
        // objects; a null allocator means the default one.
        #[allow(unsafe_code)]
        let Some(attributed) = (unsafe {
            CFAttributedString::new(None, Some(&string), Some(self.attributes.as_opaque()))
        }) else {
            return;
        };
        // SAFETY: `attributed` is a valid attributed string.
        #[allow(unsafe_code)]
        let line = unsafe { CTLine::with_attributed_string(&attributed) };
        CGContext::set_text_position(Some(context), baseline.x, baseline.y);
        // SAFETY: `line` and `context` are valid; `drawRect:` holds the
        // context for the duration of the call.
        #[allow(unsafe_code)]
        unsafe {
            line.draw(context);
        }
    }
}
