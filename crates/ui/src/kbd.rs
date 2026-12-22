//! The keyboard hint.
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Div, FontWeight, ParentElement, Styled, div, px};

/// A keyboard hint (`kbd`).
pub fn kbd(text: &'static str, cx: &App) -> Div {
    let t = crate::theme::tokens(cx);
    div()
        .flex_none()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(t.tx4)
        .child(text)
}
