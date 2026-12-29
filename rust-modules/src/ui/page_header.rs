//! Pieces shared by Settings pages that keep the app's existing top bar: the Back disc the
//! shared bar borrows its free top-left corner for, and the content title/subtitle line.

use crate::ui::{theme, Painter, Rect};

/// The content's left margin (the mockup's 33px at 1412 wide).
pub(crate) const MARGIN_X: f32 = 72.0;
/// The content title and subtitle lines under the shared bar.
pub(crate) const TITLE_CY: f32 = 134.0;
pub(crate) const SUBTITLE_CY: f32 = 182.0;
pub(crate) const TITLE_SZ: i32 = 32;
pub(crate) const SUBTITLE_SZ: i32 = 28;

pub(crate) fn draw_title(p: Painter, text: &str) {
    let Ok(cs) = std::ffi::CString::new(text) else { return };
    crate::ui::label::Label::new(cs.as_ptr(), TITLE_SZ, theme::TEXT_PRIMARY)
        .face(crate::text::FontRole::InterfaceMedium)
        .v(crate::ui::label::VAlign::Middle)
        .draw(p, Rect::new(MARGIN_X, TITLE_CY - 24.0, 1920.0 - 2.0 * MARGIN_X, 48.0));
}

pub(crate) fn draw_subtitle(p: Painter, text: &str, ink: [f32; 4]) {
    let Ok(cs) = std::ffi::CString::new(text) else { return };
    crate::ui::label::Label::new(cs.as_ptr(), SUBTITLE_SZ, ink)
        .face(crate::text::FontRole::InterfaceSubTight)
        .v(crate::ui::label::VAlign::Middle)
        .draw(p, Rect::new(MARGIN_X, SUBTITLE_CY - 24.0, 1920.0 - 2.0 * MARGIN_X, 48.0));
}
