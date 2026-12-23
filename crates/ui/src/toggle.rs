//! Locus checkbox, radio and switch.
//!
//! - `toggle::checkbox(id)`: a 14 px box.
//! - `toggle::radio_group(id)` of `toggle::radio(id)`: one choice.
//! - `toggle::switch(id)`: a 36×20 px on/off track.
//!
//! All three are controlled: pass `checked` (the group: `selected`) and write the
//! new value back in `on_change`. Click, Space / Enter, focus and the accessibility
//! role and state come from `gpui_kit::base`; this file only draws them.
use crate::bartext::bar_text;
use crate::scale::{H_BADGE, R_XS, S1, S4, S5, TX_BASE, text_rem};
use crate::theme;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, RenderOnce, SharedString, Styled as _, TestSupportExt as _, Window, div,
    px,
};
use std::rc::Rc;

/// Side of a checkbox box and diameter of a radio.
const BOX: f32 = 14.0;
/// The switch track is `SWITCH_W` × `H_BADGE`; its thumb sits `S1` inside the 1 px border.
const SWITCH_W: f32 = 36.0;
const THUMB: f32 = H_BADGE - 2.0 * (S1 + 1.0);
const THUMB_TRAVEL: f32 = SWITCH_W - 2.0 * (S1 + 1.0) - THUMB;
/// Group name that lets the box or track react to a pointer anywhere on the control.
const HOVER: &str = "ui-toggle";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Checkbox,
    Radio,
    Switch,
}

type ChangeHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// A checkbox.
pub fn checkbox(id: impl Into<ElementId>) -> Toggle {
    Toggle::new(id, Kind::Checkbox)
}

/// One choice of a [`radio_group`].
pub fn radio(id: impl Into<ElementId>) -> Toggle {
    Toggle::new(id, Kind::Radio)
}

/// An on / off switch.
pub fn switch(id: impl Into<ElementId>) -> Toggle {
    Toggle::new(id, Kind::Switch)
}

/// Radios in a column (`.horizontal()`: in a wrapping row), one of them selected.
pub fn radio_group(id: impl Into<ElementId>) -> RadioGroup {
    RadioGroup {
        id: id.into(),
        horizontal: false,
        selected: None,
        radios: Vec::new(),
        on_change: None,
    }
}

/// A checkbox, radio or switch.
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    kind: Kind,
    label: Option<SharedString>,
    checked: bool,
    disabled: bool,
    /// (one-based position, size) of a radio in its group.
    position: Option<(usize, usize)>,
    on_change: Option<ChangeHandler>,
}

impl Toggle {
    fn new(id: impl Into<ElementId>, kind: Kind) -> Self {
        Self {
            id: id.into(),
            kind,
            label: None,
            checked: false,
            disabled: false,
            position: None,
            on_change: None,
        }
    }

    /// Visible text; part of the click target and the accessible name.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The current value.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Dimmed, with no click and no focus.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Called with the next value. A checked radio does not call it.
    pub fn on_change(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// The box, dot or track.
    fn indicator(&self, focused: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let t = theme::tokens(cx);
        let on = self.checked;
        let disabled = self.disabled;
        let none = gpui_kit::transparent_black();
        // The off state is told apart by its border alone: at least 3:1 on the dialog,
        // page and panel backgrounds. Dark `tx5` falls short of that on dialogs.
        let off = if t.dark { t.tx4 } else { t.tx5 };
        let (bg, border) = match (on, self.kind) {
            (true, _) => (t.acc, t.acc),
            (false, Kind::Switch) => (t.on, off),
            (false, _) => (none, off),
        };
        let (w, h) = match self.kind {
            Kind::Switch => (SWITCH_W, H_BADGE),
            _ => (BOX, BOX),
        };
        let mut shape = div()
            .id(SharedString::from(format!("{}-box", self.id)))
            .relative()
            .flex_none()
            .w(px(w))
            .h(px(h))
            .flex()
            .items_center()
            .border_1()
            .border_color(border)
            .bg(bg)
            .when(!disabled, |d| {
                d.group_hover(HOVER, move |s| {
                    if on {
                        s.bg(t.acc_hover).border_color(t.acc_hover)
                    } else {
                        s.border_color(t.tx2)
                    }
                })
            });
        shape = match self.kind {
            Kind::Checkbox => shape.justify_center().rounded(px(R_XS)).when(on, |d| {
                d.child(
                    Icon::new(IconName::Check)
                        .size(px(BOX - 2.0))
                        .text_color(t.acc_fg),
                )
            }),
            Kind::Radio => shape.justify_center().rounded_full().when(on, |d| {
                d.child(div().size(px(BOX - 8.0)).rounded_full().bg(t.acc_fg))
            }),
            Kind::Switch => {
                // Travels only when the value changes, and asks for no frames at rest.
                let still = theme::reduce_motion(cx);
                let policy = cx.theme().motion_tokens().spring_move.with_travel(!still);
                let x = gpui_kit::base::spring(
                    (self.id.clone(), "thumb"),
                    px(if on { THUMB_TRAVEL } else { 0.0 }),
                    policy,
                    window,
                    cx,
                );
                shape.px(px(S1)).rounded_full().child(
                    div()
                        .id(SharedString::from(format!("{}-thumb", self.id)))
                        .relative()
                        .left(x)
                        .flex_none()
                        .size(px(THUMB))
                        .rounded_full()
                        .bg(if on { t.acc_fg } else { t.tx3 })
                        .test_support(),
                )
            }
        };
        if focused {
            let ring = div()
                .absolute()
                .top(px(-4.))
                .left(px(-4.))
                .right(px(-4.))
                .bottom(px(-4.))
                .border(px(2.))
                .border_color(t.focus);
            shape = shape.child(match self.kind {
                Kind::Checkbox => ring.rounded(px(R_XS + 3.)),
                _ => ring.rounded_full(),
            });
        }
        shape.test_support().into_any_element()
    }
}

impl RenderOnce for Toggle {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::tokens(cx);
        let disabled = self.disabled;
        let checked = self.checked;
        let focus = window
            .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
            .read(cx)
            .clone();
        let focused = !disabled && focus.is_focused(window);
        let indicator = self.indicator(focused, window, cx);
        let label = self.label.clone().map(|text| {
            div()
                .id(SharedString::from(format!("{}-label", self.id)))
                .min_w_0()
                .child(bar_text(text, TX_BASE, cx).min_w_0().whitespace_normal())
                .test_support()
        });
        let on_change = self.on_change;

        // The three base controls share no trait, only these method names.
        macro_rules! dress {
            ($base:expr) => {
                $base
                    .checked(checked)
                    .disabled(disabled)
                    .track_focus(&focus)
                    .flex()
                    .items_center()
                    .gap(px(S4))
                    .group(HOVER)
                    .text_size(text_rem(TX_BASE))
                    .text_color(t.tx)
                    .when(!disabled, |d| d.cursor_pointer())
                    .when(disabled, |d| d.opacity(0.45))
                    .when_some(self.label, |d, text| d.accessibility_label(text))
                    .child(indicator)
                    .children(label)
                    // A pointer press leaves focus where it was.
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            };
        }

        match self.kind {
            Kind::Checkbox => dress!(gpui_kit::base::Checkbox::new(self.id))
                .when_some(on_change, |d, f| {
                    d.on_change(move |next, _: &ClickEvent, window, cx| {
                        let next = matches!(next, gpui_kit::base::CheckboxState::Checked);
                        f(&next, window, cx)
                    })
                })
                .into_any_element(),
            Kind::Radio => dress!(gpui_kit::base::Radio::new(self.id))
                .when_some(self.position, |d, (at, of)| d.set_position(at, of))
                .when_some(on_change, |d, f| {
                    d.on_change(move |next, _, window, cx| f(&next, window, cx))
                })
                .into_any_element(),
            Kind::Switch => dress!(gpui_kit::base::Switch::new(self.id))
                .when_some(on_change, |d, f| {
                    d.on_change(move |next, _, window, cx| f(&next, window, cx))
                })
                .into_any_element(),
        }
    }
}

type SelectHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// Radios of which one is selected.
#[derive(IntoElement)]
pub struct RadioGroup {
    id: ElementId,
    horizontal: bool,
    selected: Option<usize>,
    radios: Vec<Toggle>,
    on_change: Option<SelectHandler>,
}

impl RadioGroup {
    /// Lay the radios out in a wrapping row.
    pub fn horizontal(mut self) -> Self {
        self.horizontal = true;
        self
    }

    /// Index of the selected radio.
    pub fn selected(mut self, index: Option<usize>) -> Self {
        self.selected = index;
        self
    }

    /// Called with the index of a newly chosen radio.
    pub fn on_change(mut self, handler: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Add a radio.
    pub fn child(mut self, radio: Toggle) -> Self {
        self.radios.push(radio);
        self
    }
}

impl RenderOnce for RadioGroup {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let total = self.radios.len();
        let selected = self.selected;
        let on_change = self.on_change;
        let radios = self.radios.into_iter().enumerate().map(|(ix, mut radio)| {
            radio.checked = selected == Some(ix);
            radio.position = Some((ix + 1, total));
            if let Some(f) = on_change.clone() {
                radio = radio.on_change(move |_, window, cx| f(&ix, window, cx));
            }
            radio
        });
        let (axis, horizontal) = if self.horizontal {
            (gpui_kit::Axis::Horizontal, true)
        } else {
            (gpui_kit::Axis::Vertical, false)
        };
        gpui_kit::base::RadioGroup::new(self.id)
            .axis(axis)
            .flex()
            .when(horizontal, |d| d.w_full().flex_wrap().gap(px(S5)))
            .when(!horizontal, |d| d.flex_col().gap(px(S4)))
            .children(radios)
    }
}
