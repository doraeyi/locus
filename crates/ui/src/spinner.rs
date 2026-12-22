//! The loading spinner.
use gpui_kit::{AnyElement, Hsla, IntoElement};

/// Loading spinner (gpui-component's own, animated only while it is on screen): use it only
/// for a state that is actually waiting, so an idle window schedules no frames.
pub fn spinner(color: Hsla) -> AnyElement {
    use gpui_kit::component::Sizable as _;
    gpui_kit::component::spinner::Spinner::new()
        .xsmall()
        .color(color)
        .into_any_element()
}
