//! The keyboard hint.
use gpui_kit::{App, Div, FontWeight, ParentElement, Styled, div};

/// A keyboard hint (`kbd`).
pub fn kbd(text: &'static str, cx: &App) -> Div {
    let t = crate::theme::tokens(cx);
    div()
        .flex_none()
        .text_size(crate::scale::text_rem(crate::scale::TX_TINY))
        .font_weight(FontWeight::MEDIUM)
        .font_family(crate::theme::ui_mono(cx))
        .text_color(t.tx4)
        .child(text)
}
