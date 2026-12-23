//! Unified button system for Locus.
//!
//! Exactly four variants × two sizes, one corner radius (`R_SM` = 6 px):
//! - `btn::primary(id)`: accent fill. At most one per region (save, run, connect, commit).
//! - `btn::secondary(id)`: 1 px `ln2` border, transparent background.
//! - `btn::ghost(id)`: no border, `tx2` text. Toolbars, headers, in-row actions, icon buttons.
//! - `btn::danger(id)`: red fill, white text. Only the confirming destructive action inside a dialog.
//! - `btn::danger_ghost(id)`: red text, red wash on hover. Quiet destructive action in a form or popover.
//! - `btn::icon(id, icon)`: square icon-only button (Ghost by default; `.secondary()` etc. if needed).
//!
//! Default size is 28 px (`H_CONTROL`: px 12, text 13, icon 14, gap 6; 28×28 icon-only).
//! `.compact()` switches to 24 px (`H_COMPACT`: px 8, text 12, icon 14, gap 4; 24×24 icon-only).
use crate::bartext::bar_text;
use crate::scale::{H_COMPACT, H_CONTROL, R_SM, S2, S3, S4, S5, TX_BASE, TX_SM};
use crate::tooltip::Tip;
use crate::{icons, theme};
#[cfg(any(test, feature = "test-support"))]
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable, Selectable, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, FocusHandle, FontWeight, Hsla, InteractiveElement,
    Interactivity, IntoElement, MouseButton, ParentElement, RenderOnce, Role, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, Window, div, px,
};
use std::rc::Rc;

/// Canonical corner radius for every button (6 px).
pub(crate) const RADIUS: f32 = R_SM;
/// Icon size inside buttons (14 px).
pub(crate) const ICON_SIZE: f32 = 14.0;
/// Loading spinner size inside the 14×14 icon slot (12 px).
const SPINNER_SIZE: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Variant {
    Primary,
    Secondary,
    Ghost,
    Danger,
    /// Quiet destructive action: red text, red wash only on hover.
    DangerGhost,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BtnSize {
    Default,
    Compact,
}

impl BtnSize {
    pub(crate) fn height(self) -> f32 {
        match self {
            BtnSize::Default => H_CONTROL,
            BtnSize::Compact => H_COMPACT,
        }
    }

    fn pad_x(self) -> f32 {
        match self {
            BtnSize::Default => S5,
            BtnSize::Compact => S4,
        }
    }

    fn text_size(self) -> f32 {
        match self {
            BtnSize::Default => TX_BASE,
            BtnSize::Compact => TX_SM,
        }
    }

    fn gap(self) -> f32 {
        match self {
            BtnSize::Default => S3,
            BtnSize::Compact => S2,
        }
    }
}

/// What the buttons of the last frames were drawn with, for the UI tests.
#[cfg(any(test, feature = "test-support"))]
pub mod inspect {
    use std::cell::RefCell;

    /// One painted button.
    #[derive(Clone, Debug)]
    pub struct PaintedBtn {
        /// Element id.
        pub id: String,
        /// Square, without a label.
        pub icon_only: bool,
        /// Configured height.
        pub height: f32,
        /// Configured corner radius.
        pub radius: f32,
    }

    thread_local! {
        static PAINTED: RefCell<Vec<PaintedBtn>> = const { RefCell::new(Vec::new()) };
    }

    /// Forget the recorded buttons.
    pub fn clear() {
        PAINTED.with(|p| p.borrow_mut().clear());
    }

    /// Record one painted button.
    pub fn record(id: String, icon_only: bool, height: f32, radius: f32) {
        PAINTED.with(|p| {
            let mut list = p.borrow_mut();
            let entry = PaintedBtn {
                id,
                icon_only,
                height,
                radius,
            };
            if let Some(slot) = list.iter_mut().find(|b| b.id == entry.id) {
                *slot = entry;
            } else {
                list.push(entry);
            }
        });
    }

    /// The recorded buttons.
    pub fn snapshot() -> Vec<PaintedBtn> {
        PAINTED.with(|p| p.borrow().clone())
    }
}

/// Primary button (accent fill). At most one per region.
pub fn primary(id: impl Into<ElementId>) -> Btn {
    Btn::new(id, Variant::Primary)
}

/// Secondary button (1 px `ln2` border, transparent background).
pub fn secondary(id: impl Into<ElementId>) -> Btn {
    Btn::new(id, Variant::Secondary)
}

/// Ghost button (no border, `tx2` text). Toolbars, headers, in-row actions.
pub fn ghost(id: impl Into<ElementId>) -> Btn {
    Btn::new(id, Variant::Ghost)
}

/// Danger button (red fill, white text). Confirming destructive action inside a dialog only.
pub fn danger(id: impl Into<ElementId>) -> Btn {
    Btn::new(id, Variant::Danger)
}

/// Quiet danger button (red text and icon, subtle red wash on hover). For a destructive action
/// inside a form or popover that is not the confirming step (that one is `danger`).
pub fn danger_ghost(id: impl Into<ElementId>) -> Btn {
    Btn::new(id, Variant::DangerGhost)
}

/// Square icon-only button (Ghost by default; 28×28 or 24×24 with `.compact()`).
pub fn icon(id: impl Into<ElementId>, icon: impl Into<gpui_kit::component::Icon>) -> Btn {
    let mut b = Btn::new(id, Variant::Ghost);
    b.icon = Some(icon.into());
    b.icon_only = true;
    b
}

/// A Locus button; made by [`primary`], [`secondary`], [`ghost`], [`danger`], [`danger_ghost`] or [`icon`].
#[derive(IntoElement)]
pub struct Btn {
    id: ElementId,
    base: gpui_kit::base::Button,
    variant: Variant,
    size: BtnSize,
    icon: Option<gpui_kit::component::Icon>,
    icon_only: bool,
    label: Option<SharedString>,
    accessibility_label: Option<SharedString>,
    children: Vec<AnyElement>,
    dropdown_caret: bool,
    disabled: bool,
    selected: bool,
    open: bool,
    loading: bool,
    toggled: Option<bool>,
    tooltip: Option<SharedString>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    focus_handle: Option<FocusHandle>,
    tab_index: isize,
    tab_stop: bool,
}

impl Btn {
    fn new(id: impl Into<ElementId>, variant: Variant) -> Self {
        let id = id.into();
        Self {
            base: gpui_kit::base::Button::new(id.clone()),
            id,
            variant,
            size: BtnSize::Default,
            icon: None,
            icon_only: false,
            label: None,
            accessibility_label: None,
            children: Vec::new(),
            dropdown_caret: false,
            disabled: false,
            selected: false,
            open: false,
            loading: false,
            toggled: None,
            tooltip: None,
            on_click: None,
            focus_handle: None,
            tab_index: 0,
            tab_stop: true,
        }
    }

    /// Switch to the compact 24 px size (results strip, sidebar, panel headers, in-table).
    pub fn compact(mut self) -> Self {
        self.size = BtnSize::Compact;
        self
    }

    /// Switch to the primary variant.
    pub fn primary(mut self) -> Self {
        self.variant = Variant::Primary;
        self
    }

    /// Switch to the secondary variant.
    pub fn secondary(mut self) -> Self {
        self.variant = Variant::Secondary;
        self
    }

    #[expect(dead_code, reason = "part of the button API, no caller yet")]
    pub(crate) fn ghost(mut self) -> Self {
        self.variant = Variant::Ghost;
        self
    }

    #[expect(dead_code, reason = "part of the button API, no caller yet")]
    pub(crate) fn danger(mut self) -> Self {
        self.variant = Variant::Danger;
        self
    }

    /// Text label (clears icon-only mode).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self.icon_only = false;
        self
    }

    /// Leading 14 px icon.
    pub fn icon(mut self, icon: impl Into<gpui_kit::component::Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Show a trailing dropdown caret.
    pub fn dropdown_caret(mut self, show: bool) -> Self {
        self.dropdown_caret = show;
        if show {
            self.icon_only = false;
        }
        self
    }

    /// Tooltip text (stays quiet while any popup menu is open).
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Explicit accessible name when there is no visible label.
    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    /// Loading state: replaces the icon in place with a 12 px spinner without changing width.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Greyed out, with no click and no focus.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Draw the variant's selected fill.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    #[expect(dead_code, reason = "part of the button API, no caller yet")]
    pub(crate) fn toggled(mut self, toggled: bool) -> Self {
        self.toggled = Some(toggled);
        self
    }

    /// Called on click and on the keyboard's activation.
    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    #[expect(dead_code, reason = "part of the button API, no caller yet")]
    pub(crate) fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = Some(handle.clone());
        self
    }

    #[expect(dead_code, reason = "part of the button API, no caller yet")]
    pub(crate) fn tab_index(mut self, index: isize) -> Self {
        self.tab_index = index;
        self
    }

    #[expect(dead_code, reason = "part of the button API, no caller yet")]
    pub(crate) fn tab_stop(mut self, stop: bool) -> Self {
        self.tab_stop = stop;
        self
    }
}

impl Disableable for Btn {
    fn disabled(self, disabled: bool) -> Self {
        Btn::disabled(self, disabled)
    }
}

impl Selectable for Btn {
    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.selected
    }

    fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

impl Styled for Btn {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl ParentElement for Btn {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl InteractiveElement for Btn {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl From<Btn> for AnyElement {
    fn from(btn: Btn) -> Self {
        btn.into_any_element()
    }
}

#[derive(Clone, Copy)]
struct Colors {
    bg: Hsla,
    border: Hsla,
    fg: Hsla,
    hover_bg: Hsla,
    hover_fg: Hsla,
    active_bg: Hsla,
    active_fg: Hsla,
    selected_bg: Hsla,
    selected_fg: Hsla,
}

fn variant_colors(variant: Variant, t: &theme::Tokens) -> Colors {
    let none = gpui_kit::transparent_black();
    match variant {
        Variant::Primary => Colors {
            bg: t.acc,
            border: none,
            fg: t.acc_fg,
            hover_bg: t.acc_hover,
            hover_fg: t.acc_fg,
            active_bg: t.acc_active,
            active_fg: t.acc_fg,
            selected_bg: t.acc_active,
            selected_fg: t.acc_fg,
        },
        Variant::Secondary => Colors {
            bg: none,
            border: t.ln2,
            fg: t.tx,
            hover_bg: t.hv,
            hover_fg: t.tx,
            active_bg: t.on,
            active_fg: t.tx,
            selected_bg: t.on,
            selected_fg: t.tx,
        },
        Variant::Ghost => Colors {
            bg: none,
            border: none,
            fg: t.tx2,
            hover_bg: t.hv,
            hover_fg: t.tx,
            active_bg: t.on,
            active_fg: t.tx,
            selected_bg: t.on,
            selected_fg: t.tx,
        },
        Variant::DangerGhost => Colors {
            bg: none,
            border: none,
            fg: t.red_text,
            hover_bg: t.red.opacity(0.14),
            hover_fg: t.red_text,
            active_bg: t.red.opacity(0.24),
            active_fg: t.red_text,
            selected_bg: t.red.opacity(0.24),
            selected_fg: t.red_text,
        },
        Variant::Danger => Colors {
            bg: t.red,
            border: none,
            fg: gpui_kit::white(),
            hover_bg: t.red_hover,
            hover_fg: gpui_kit::white(),
            active_bg: t.red_active,
            active_fg: gpui_kit::white(),
            selected_bg: t.red_active,
            selected_fg: gpui_kit::white(),
        },
    }
}

impl RenderOnce for Btn {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::tokens(cx);
        let c = variant_colors(self.variant, t);
        let h = self.size.height();
        let pad_x = self.size.pad_x();
        let text_size = self.size.text_size();
        let gap = self.size.gap();
        let disabled = self.disabled;
        let loading = self.loading;
        let interactive = !(disabled || loading);
        let shows_selected = (self.selected || self.open) && !disabled;

        #[cfg(any(test, feature = "test-support"))]
        inspect::record(self.id.to_string(), self.icon_only, h, RADIUS);

        let mut base = self.base;
        let instance_style = base.style().clone();
        // Reset base's internal style so we can layer our canonical tokens and
        // still preserve caller layout styles (w_full, flex_1, min_w, ml, ...).
        *base.style() = StyleRefinement::default();

        let focus_handle = self.focus_handle.clone().unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone()
        });
        let is_focused = focus_handle.is_focused(window);

        let (bg, fg) = if shows_selected {
            (c.selected_bg, c.selected_fg)
        } else {
            (c.bg, c.fg)
        };

        let has_icon = self.icon.is_some();
        let spinner_overlay = loading && !has_icon && !self.icon_only;
        let icon_slot = |icon: Option<gpui_kit::component::Icon>| -> Option<AnyElement> {
            if loading && (has_icon || self.icon_only) {
                let inner = div()
                    .flex_none()
                    .size(px(ICON_SIZE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Spinner::new().with_size(px(SPINNER_SIZE)).color(fg));
                #[cfg(any(test, feature = "test-support"))]
                let inner = inner.id("btn-icon").test_support();
                Some(inner.into_any_element())
            } else {
                icon.map(|ic| {
                    let inner = div()
                        .flex_none()
                        .size(px(ICON_SIZE))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(ic.size(px(ICON_SIZE)));
                    #[cfg(any(test, feature = "test-support"))]
                    let inner = inner.id("btn-icon").test_support();
                    inner.into_any_element()
                })
            }
        };

        let a11y_label = self
            .accessibility_label
            .clone()
            .or_else(|| self.label.clone())
            .or_else(|| self.tooltip.clone());
        let tooltip = self.tooltip.clone();
        let has_children = !self.children.is_empty();

        // Build content:
        // - Icon-only: icon slot centered in the square; any extra children (e.g.
        //   ContextMenu's absolute overlay) are attached directly on `base`.
        // - Normal button: flex row with icon/spinner, bar_text label, custom children,
        //   and optional dropdown caret.
        let mut root = base
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(c.border)
            .bg(bg)
            .text_color(fg)
            .text_size(crate::scale::text_rem(text_size))
            .font_weight(FontWeight::MEDIUM)
            .whitespace_nowrap()
            .when(interactive, |b| b.cursor_pointer())
            .when(!interactive, |b| b.cursor_default())
            .when(disabled, |b| b.opacity(0.45))
            // Apply caller layout tweaks (w_full, flex_1, min_w, margins, ...).
            .refine_style(&instance_style)
            // Enforce canonical height, padding, square icon-only box, and radius.
            .h(px(h))
            .rounded(px(RADIUS))
            .when(self.icon_only, |b| b.w(px(h)).p_0())
            .when(!self.icon_only, |b| b.px(px(pad_x)).gap(px(gap)))
            // Always register hover so GPUI refreshes hover state when toggling selected/disabled.
            .hover(move |s| {
                if !interactive || shows_selected {
                    return s;
                }
                s.bg(c.hover_bg).text_color(c.hover_fg)
            })
            .when(interactive, |b| {
                b.active(move |s| s.bg(c.active_bg).text_color(c.active_fg))
            })
            .role(Role::Button)
            .selected(shows_selected)
            .disabled(disabled)
            .when_some(a11y_label, |b, label| b.accessibility_label(label))
            .when_some(self.toggled, |b, toggled| {
                b.aria_toggled(if toggled {
                    gpui_kit::accesskit::Toggled::True
                } else {
                    gpui_kit::accesskit::Toggled::False
                })
            })
            .track_focus(&focus_handle)
            .tab_index(self.tab_index)
            .tab_stop(self.tab_stop && !disabled)
            .when(!disabled, |b| {
                b.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    if loading {
                        cx.stop_propagation();
                        return;
                    }
                    // Avoid showing a keyboard focus ring on mouse click.
                    window.prevent_default();
                })
            })
            .when_some(self.on_click, |b, on_click| {
                b.on_click(move |ev, window, cx| {
                    if loading {
                        cx.stop_propagation();
                        return;
                    }
                    on_click(ev, window, cx);
                })
            })
            .when(loading, |b| b.on_click(|_, _, cx| cx.stop_propagation()))
            .when_some(tooltip, |b, text| {
                b.tooltip(move |window, cx| Tip::new(text.clone()).build(window, cx))
            });

        if self.icon_only {
            if let Some(ic) = icon_slot(self.icon) {
                root = root.child(ic);
            }
            if has_children {
                root = root.children(self.children);
            }
        } else {
            if let Some(ic) = icon_slot(self.icon) {
                root = root.child(ic);
            }
            if let Some(label) = self.label {
                root = root
                    .child(bar_text(label, text_size, cx).when(spinner_overlay, |d| d.invisible()));
            }
            if has_children {
                if spinner_overlay {
                    root = root.child(
                        div()
                            .flex()
                            .items_center()
                            .invisible()
                            .children(self.children),
                    );
                } else {
                    root = root.children(self.children);
                }
            }
            if self.dropdown_caret {
                root = root.child(
                    icons::icon("caret-down")
                        .size(px(12.))
                        .flex_none()
                        .opacity(0.75)
                        .when(spinner_overlay, |d| d.invisible()),
                );
            }
            if spinner_overlay {
                let overlay = div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Spinner::new().with_size(px(SPINNER_SIZE)).color(fg));
                #[cfg(any(test, feature = "test-support"))]
                let overlay = overlay.id("btn-spinner").test_support();
                root = root.child(overlay);
            }
        }

        // Focus ring: 2 px `focus` ring offset 1 px outside the 1 px button border.
        if is_focused && !disabled {
            root = root.child(
                div()
                    .flex_none()
                    .absolute()
                    .top(px(-4.))
                    .left(px(-4.))
                    .right(px(-4.))
                    .bottom(px(-4.))
                    .border(px(2.))
                    .border_color(t.focus)
                    .rounded(px(RADIUS + 3.)),
            );
        }

        root
    }
}
