//! Short transitions shared by the controls and the app shell. All of them are over at once
//! with "reduce motion" (the app's setting or the Windows one), and none asks for frames at rest.
use crate::theme;
use gpui_kit::base::{Transition, transition};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, ElementId, IntoElement, RenderOnce, Styled,
    Window, ease_out_quint, px,
};
use std::time::Duration;

/// Colour changes and things that appear in place (menus, toasts, tab content).
pub const FAST: Duration = Duration::from_millis(130);
/// Things that change size (panels, sections).
pub const NORMAL: Duration = Duration::from_millis(180);

/// Where a two-state change is now: 0 = off, 1 = on. The first call for an `id` starts at its
/// target; a later change of `on` glides there, also from the middle of the previous change.
/// Call it while rendering.
pub fn progress(
    id: impl Into<ElementId>,
    on: bool,
    time: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    glide(id, if on { 1.0 } else { 0.0 }, time, window, cx)
}

/// Like [`progress`], for a number (a width): what to draw now on the way to `target`.
/// With a zero `time` it follows at once.
pub fn glide(
    id: impl Into<ElementId>,
    target: f32,
    time: Duration,
    window: &mut Window,
    cx: &mut App,
) -> f32 {
    if theme::reduce_motion(cx) {
        return target;
    }
    let policy = Transition::new(time).ease(ease_out_quint());
    transition(id.into(), target, policy, window, cx)
}

/// An element drawn from the [`progress`] of `on`, for code that has no `Window` at hand.
pub fn eased<E: IntoElement>(
    id: impl Into<ElementId>,
    on: bool,
    time: Duration,
    draw: impl FnOnce(f32) -> E + 'static,
) -> Eased {
    Eased {
        id: id.into(),
        on,
        time,
        draw: Box::new(move |v| draw(v).into_any_element()),
    }
}

/// See [`eased`].
#[derive(IntoElement)]
pub struct Eased {
    id: ElementId,
    on: bool,
    time: Duration,
    draw: Box<dyn FnOnce(f32) -> AnyElement>,
}

impl RenderOnce for Eased {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let v = progress(self.id, self.on, self.time, window, cx);
        (self.draw)(v)
    }
}

/// Fades `el` in, coming from `dy` px below its place (negative: above), the first time `id`
/// is on screen.
pub fn appear<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    dy: f32,
    el: E,
    cx: &App,
) -> AnyElement {
    if theme::reduce_motion(cx) {
        return el.into_any_element();
    }
    el.with_animation(
        id,
        Animation::new(FAST).with_easing(ease_out_quint()),
        move |el, v| {
            let el = el.opacity(v);
            if dy == 0.0 {
                el
            } else {
                el.top(px(dy * (1.0 - v)))
            }
        },
    )
    .into_any_element()
}
