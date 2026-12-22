//! The menu rows. Every right-click / dropdown menu in the app builds its rows here, on the
//! frame in this module (`crate::menu`), which draws them in the shared geometry: 28 px rows,
//! 13 px labels, a 16 px icon column (`tx3`) 8 px from the row edge and 8 px from the label in
//! every row, the shortcut right-aligned in 12 px mono `tx4`, destructive rows in `red_text`
//! with a red highlight, disabled rows in `tx5`, section titles in 12 px semibold `tx4` on the
//! label's x, a 12 px panel radius with 4 px padding, 1 px separators and a 224 px minimum width.
//!
//! Rules: group rows with `PopupMenu::separator()` (safe actions first, destructive last), put
//! long lists into `PopupMenu::submenu_with_icon` (with a [`slot`] icon), never style a row
//! at the call site.
use super::{PopupMenu, PopupMenuItem};
use gpui_kit::component::Icon;
use gpui_kit::{
    App, Edges, Entity, Hsla, IntoElement, ParentElement as _, Pixels, Point, Styled as _, Window,
    anchored, deferred, px,
};

/// The icon of a row: the named glyph, or none (the column stays, so labels keep one x).
pub fn slot(name: Option<&str>) -> Icon {
    match name {
        Some(n) => crate::icons::icon(n),
        None => Icon::empty(),
    }
}

/// One row: label, optional icon, optional shortcut, danger or not.
pub fn row(
    label: String,
    icon: Option<&'static str>,
    kbd: Option<&'static str>,
    danger: bool,
    f: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(slot(icon))
        .kbd(kbd)
        .danger(danger)
        .on_click(move |_, w, cx| f(w, cx))
}

/// A plain row.
pub fn item(
    label: String,
    icon: Option<&'static str>,
    f: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    row(label, icon, None, false, f)
}

/// A destructive row (Delete …): red, last in the menu behind a separator.
pub fn danger(
    label: String,
    icon: Option<&'static str>,
    f: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    row(label, icon, None, true, f)
}

/// A row without a click handler yet: the caller adds `.on_click(..)` (a `|_, w, cx|` closure).
pub fn plain(label: String, icon: Option<&'static str>) -> PopupMenuItem {
    PopupMenuItem::new(label).icon(slot(icon))
}

/// A row that cannot be used now (muted, no click, skipped by the keyboard). Prefer hiding a
/// row; use this only where seeing that the action exists helps.
pub fn off(label: String, icon: Option<&'static str>, kbd: Option<&'static str>) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(slot(icon))
        .kbd(kbd)
        .disabled(true)
}

/// A section title inside a menu (muted, semibold, not clickable).
pub fn head(label: String) -> PopupMenuItem {
    PopupMenuItem::label(label)
}

/// A row for call sites that chain `.on_click(..)` / `.disabled(..)` themselves.
pub fn new(label: impl Into<String>) -> PopupMenuItem {
    plain(label.into(), None)
}

/// Marks a row of a pick list as the current one: a check in the icon column.
pub trait Tick {
    /// Set or clear the check.
    fn tick(self, on: bool) -> Self;
}

impl Tick for PopupMenuItem {
    fn tick(self, on: bool) -> Self {
        self.checked(on)
    }
}

/// A row with a muted value on the right (a row count, ...) and a check mark in the
/// icon column when `checked`.
pub fn meta_row(
    label: String,
    meta: Option<String>,
    checked: bool,
    f: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .meta(meta)
        .tick(checked)
        .on_click(move |_, w, cx| f(w, cx))
}

/// What stands in the icon column of a Space row.
#[derive(Clone)]
pub enum Lead {
    /// A glyph in the given colour.
    Icon(Icon, Hsla),
    /// A dot in the given colour.
    Dot(Hsla),
}

fn lead_icon(lead: Lead) -> Icon {
    match lead {
        Lead::Icon(i, c) => i.text_color(c),
        Lead::Dot(c) => slot(Some("dot")).text_color(c),
    }
}

/// A choice row (one of several, e.g. a Space): the lead in the icon column and, for the
/// current one, a check on the right.
pub fn choice(
    label: String,
    lead: Lead,
    checked: bool,
    f: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(lead_icon(lead))
        .mark(checked)
        .on_click(move |_, w, cx| f(w, cx))
}

/// An action row in the same layout as [`choice`], for menus that mix both.
pub fn lead_item(
    label: String,
    lead: Lead,
    f: impl Fn(&mut Window, &mut App) + 'static,
) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(lead_icon(lead))
        .on_click(move |_, w, cx| f(w, cx))
}

/// A menu entity shown at window position `pos` above everything else, clamped inside the
/// window with the menus' 4 px margin. Use this for every menu opened by hand (grid cells,
/// diagram tables); `context_menu` / `dropdown_menu` do the same themselves.
pub fn popup_at(menu: &Entity<PopupMenu>, pos: Point<Pixels>) -> impl IntoElement {
    deferred(
        anchored()
            .position(pos)
            .snap_to_window_with_margin(Edges::all(px(crate::menu::EDGE)))
            .child(menu.clone()),
    )
    .with_priority(1)
}
