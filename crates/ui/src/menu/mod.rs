//! Popup, context and dropdown menus.
//!
//! Adapted from the `menu` module of gpui-component 0.9.1
//! (<https://github.com/longbridge/gpui-kit>), Copyright 2024 - 2026 Longbridge, licensed under
//! the Apache License, Version 2.0 (see `THIRD_PARTY_LICENSES.md`). Changed for Locus: the
//! geometry and colours of the design tokens (28 px rows, 12 px panel radius, 1 px separators,
//! danger rows), Home / End, the scrollbar only when the menu overflows, and the parts Locus
//! does not use (application menu bar, links, actions as items, custom element rows) removed.
//!
//! Rows are made with the helpers in `rows`; the other files are the frame:
//! [`PopupMenu`] (items, keyboard, submenus, dismiss and focus), [`ContextMenuExt`] (open on
//! right click / long press at the pointer) and [`DropdownMenu`] (open from a button).

mod context_menu;
mod dropdown_menu;
mod menu_item;
mod popup_menu;
mod rows;

use gpui_kit::{App, KeyBinding};

pub use context_menu::ContextMenuExt;
pub use dropdown_menu::DropdownMenu;
pub use popup_menu::{PopupMenu, PopupMenuItem};
pub use rows::*;

/// Key context of an open menu.
pub(crate) const CONTEXT: &str = "PopupMenu";

/// Binds the menu keys. Call once at startup, after `gpui_kit::init`.
pub fn init(cx: &mut App) {
    use gpui_kit::base::actions::{
        Cancel, Confirm, SelectDown, SelectFirst, SelectLast, SelectLeft, SelectRight, SelectUp,
    };
    cx.bind_keys([
        KeyBinding::new("enter", Confirm { secondary: false }, Some(CONTEXT)),
        KeyBinding::new("space", Confirm { secondary: false }, Some(CONTEXT)),
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
        KeyBinding::new("up", SelectUp, Some(CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(CONTEXT)),
        KeyBinding::new("left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("home", SelectFirst, Some(CONTEXT)),
        KeyBinding::new("end", SelectLast, Some(CONTEXT)),
    ]);
}

#[allow(unused_imports)]
pub use menu_item::ROW;
#[allow(unused_imports)]
pub use popup_menu::{EDGE, HEAD, ICON, LABEL_X, MAX_W, MIN_W, PANEL_PAD, PANEL_RADIUS, SEP_GAP};
