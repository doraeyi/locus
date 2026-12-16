// Adapted from gpui-component 0.9.1 `src/menu/dropdown_menu.rs`, Copyright 2024 - 2026
// Longbridge, Apache-2.0. Changed for Locus: opens the local `PopupMenu` in the kit's public
// `Popover`; the trigger focus handle for action shortcut hints is removed.

use std::rc::Rc;

use super::PopupMenu;
use gpui_kit::component::{Selectable, button::Button, popover::Popover};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Anchor, App, Context, DismissEvent, ElementId, Entity, Focusable as _, InteractiveElement,
    IntoElement, RenderOnce, SharedString, Styled, Window,
};

/// A dropdown menu for buttons.
pub(crate) trait DropdownMenu:
    Styled + Selectable + InteractiveElement + IntoElement + 'static
{
    /// A dropdown menu anchored to the trigger's top-left corner.
    fn dropdown_menu(
        self,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> DropdownMenuPopover<Self> {
        self.dropdown_menu_with_anchor(Anchor::TopLeft, f)
    }

    /// A dropdown menu anchored to the given corner.
    fn dropdown_menu_with_anchor(
        mut self,
        anchor: impl Into<Anchor>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> DropdownMenuPopover<Self> {
        let id = self.interactivity().element_id.clone();

        DropdownMenuPopover::new(id.unwrap_or(0.into()), anchor, self, f)
    }
}

impl DropdownMenu for Button {}
impl DropdownMenu for crate::shell::btn::Btn {}

type Builder = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

#[derive(IntoElement)]
pub(crate) struct DropdownMenuPopover<T: Selectable + IntoElement + 'static> {
    id: ElementId,
    anchor: Anchor,
    trigger: T,
    builder: Rc<Builder>,
    on_open_change: Option<Rc<dyn Fn(&bool, &mut Window, &mut App)>>,
}

impl<T> DropdownMenuPopover<T>
where
    T: Selectable + IntoElement + 'static,
{
    fn new(
        id: ElementId,
        anchor: impl Into<Anchor>,
        trigger: T,
        builder: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        Self {
            id: SharedString::from(format!("dropdown-menu:{:?}", id)).into(),
            anchor: anchor.into(),
            trigger,
            builder: Rc::new(builder),
            on_open_change: None,
        }
    }

    /// Set the anchor corner for the dropdown menu popover.
    #[allow(dead_code)]
    pub fn anchor(mut self, anchor: impl Into<Anchor>) -> Self {
        self.anchor = anchor.into();
        self
    }

    /// Add a callback to be called when the menu opens or closes, with the new open state.
    #[allow(dead_code)]
    pub fn on_open_change(
        mut self,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(callback));
        self
    }
}

#[derive(Default)]
struct DropdownMenuState {
    menu: Option<Entity<PopupMenu>>,
}

impl<T> RenderOnce for DropdownMenuPopover<T>
where
    T: Selectable + IntoElement + 'static,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let builder = self.builder.clone();
        let menu_state =
            window.use_keyed_state(self.id.clone(), cx, |_, _| DropdownMenuState::default());

        Popover::new(SharedString::from(format!("popover:{}", self.id)))
            .appearance(false)
            .overlay_closable(false)
            .trigger(self.trigger)
            .anchor(self.anchor)
            .when_some(self.on_open_change, |this, callback| {
                this.on_open_change(move |open, window, cx| callback(open, window, cx))
            })
            .content(move |_, window, cx| {
                // The content closure runs on every render, so the menu is made once and kept
                // in state; it is dropped on dismiss so the next open rebuilds its items.
                if let Some(menu) = menu_state.read(cx).menu.clone() {
                    return menu;
                }
                let builder = builder.clone();
                let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                    builder(menu, window, cx)
                });
                menu_state.update(cx, |state, _| {
                    state.menu = Some(menu.clone());
                });
                menu.focus_handle(cx).focus(window, cx);

                // Close the popover when the menu is dismissed. Hold Weak handles: the
                // listener lives as long as `menu`, which `menu_state` owns, so a strong
                // capture would close the cycle `menu_state -> menu -> listener -> menu_state`
                // and leak both when the trigger stops being rendered while the menu is open.
                let popover_state = cx.entity().downgrade();
                window
                    .subscribe(&menu, cx, {
                        let menu_state = menu_state.downgrade();
                        move |_, _: &DismissEvent, window, cx| {
                            if let Some(popover_state) = popover_state.upgrade() {
                                popover_state.update(cx, |state, cx| {
                                    state.dismiss(window, cx);
                                });
                            }
                            _ = menu_state.update(cx, |state, _| {
                                state.menu = None;
                            });
                        }
                    })
                    .detach();

                menu
            })
    }
}
