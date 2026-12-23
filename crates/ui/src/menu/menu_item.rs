// Adapted from gpui-component 0.9.1 `src/menu/menu_item.rs`, Copyright 2024 - 2026 Longbridge,
// Apache-2.0. Changed for Locus: Locus tokens and row geometry, danger and keyboard-focus states.

use crate::scale::*;
use crate::theme;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, RenderOnce, Role, SharedString, StatefulInteractiveElement as _, Styled, Window,
    accesskit::Toggled, div, px,
};

/// Row height of every menu row (more compact than the 32 px `H_ROW` of lists and bars).
pub const ROW: f32 = 28.;
/// Left and right inner space of a row.
pub const PAD_L: f32 = S4;
pub const PAD_R: f32 = 10.;
/// Width of the keyboard-focus ring, drawn inside the row (part of the left / right space).
const RING: f32 = 1.;

/// The colours of one row in its current state.
#[derive(Clone, Copy)]
pub struct RowColors {
    pub text: Hsla,
    pub icon: Hsla,
    pub quiet: Hsla,
}

/// Text, icon and muted colours of a row: `tx` / `tx3` / `tx4` at rest, `tx1` when
/// highlighted, `red_text` for a destructive row, `tx5` when disabled.
pub fn row_colors(cx: &App, danger: bool, disabled: bool, selected: bool) -> RowColors {
    let t = theme::tokens(cx);
    if disabled {
        return RowColors {
            text: t.tx5,
            icon: t.tx5,
            quiet: t.tx5,
        };
    }
    if danger {
        return RowColors {
            text: t.red_text,
            icon: t.red_text,
            quiet: t.tx4,
        };
    }
    RowColors {
        text: if selected { t.tx1 } else { t.tx },
        icon: if selected { t.tx1 } else { t.tx3 },
        quiet: t.tx4,
    }
}

/// Background of a highlighted destructive row: `red` at 16 % (dark) / 12 % (light).
fn red_hover(cx: &App) -> Hsla {
    let t = theme::tokens(cx);
    let mut c = t.red;
    c.a = if t.dark { 0.16 } else { 0.12 };
    c
}

#[derive(IntoElement)]
pub struct MenuItemElement {
    id: ElementId,
    aria_label: Option<SharedString>,
    disabled: bool,
    selected: bool,
    keyboard: bool,
    danger: bool,
    checked: Option<bool>,
    expanded: Option<bool>,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    on_hover: Option<Box<dyn Fn(&bool, &mut Window, &mut App) + 'static>>,
    children: Vec<AnyElement>,
}

impl MenuItemElement {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            aria_label: None,
            disabled: false,
            selected: false,
            keyboard: false,
            danger: false,
            checked: None,
            expanded: None,
            on_click: None,
            on_hover: None,
            children: Vec::new(),
        }
    }

    /// Highlighted (pointer or keyboard).
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Highlighted by the keyboard: adds the focus ring.
    pub fn keyboard(mut self, keyboard: bool) -> Self {
        self.keyboard = keyboard;
        self
    }

    /// A destructive row: red text and a red highlight.
    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    /// Whether the item is checked, for assistive technology, or `None` for an item that is
    /// not an option. The check mark itself is drawn by the menu.
    pub fn checked(mut self, checked: Option<bool>) -> Self {
        self.checked = checked;
        self
    }

    /// A submenu row: whether its submenu is shown.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_hover(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Box::new(handler));
        self
    }
}

impl ParentElement for MenuItemElement {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for MenuItemElement {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme::tokens(cx);
        let colors = row_colors(cx, self.danger, self.disabled, self.selected);
        let highlight = if self.danger { red_hover(cx) } else { t.on };
        div()
            .id(self.id)
            .test_support()
            .role(Role::MenuItem)
            .when_some(self.aria_label, |this, label| this.aria_label(label))
            .aria_selected(self.selected)
            .when_some(self.expanded, |this, e| this.aria_expanded(e))
            .when_some(self.checked, |this, checked| {
                this.aria_toggled(if checked {
                    Toggled::True
                } else {
                    Toggled::False
                })
            })
            .relative()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(ROW))
            .gap(px(S4))
            .pl(px(PAD_L - RING))
            .pr(px(PAD_R - RING))
            .border(px(RING))
            .border_color(gpui_kit::transparent_black())
            .rounded(px(R_MD))
            .text_size(text_rem(TX_BASE))
            .text_color(colors.text)
            .when_some(self.on_hover, |this, on_hover| {
                this.on_hover(move |hovered, window, cx| (on_hover)(hovered, window, cx))
            })
            .when(!self.disabled, |this| {
                // Not `group_hover` on the item's own group: GPUI styles an element before
                // registering its group, and that fallback keeps the pointer's item lit after
                // a key moves the highlight away.
                this.when(self.selected, |this| this.bg(highlight))
                    .when(self.selected && self.keyboard, |this| {
                        this.border_color(t.sel_ring)
                    })
                    .active(|this| this.bg(if self.danger { highlight } else { t.tile_on }))
                    .when_some(self.on_click, |this, on_click| {
                        this.on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(on_click)
                    })
            })
            .children(self.children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn aria_label_sets_accessible_name(_cx: &mut gpui_kit::TestAppContext) {
        let item = MenuItemElement::new("open").aria_label("Open");
        assert_eq!(item.aria_label, Some("Open".into()));
    }
}
