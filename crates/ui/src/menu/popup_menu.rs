// Adapted from gpui-component 0.9.1 `src/menu/popup_menu.rs`, Copyright 2024 - 2026 Longbridge,
// Apache-2.0. Changed for Locus: row and panel geometry from the design tokens, danger / meta /
// shortcut-text / trailing-check items, section titles, Home / End, the keyboard-focus ring,
// the scrollbar only when the items overflow; application-menu, link, action and custom-element
// items removed.

use super::menu_item::{MenuItemElement, PAD_L, ROW, row_colors};
use crate::scale::*;
use crate::theme;
use gpui_kit::base::actions::{
    Cancel, Confirm, SelectDown, SelectFirst, SelectLast, SelectLeft, SelectRight, SelectUp,
};
use gpui_kit::base::{ElementExt as _, TestSupportExt as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, IconName, Side, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::{
    Anchor, App, AppContext as _, Bounds, ClickEvent, Context, DismissEvent, Edges, Entity,
    EventEmitter, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseDownEvent,
    ParentElement, Pixels, Point, Render, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, WeakEntity, Window, anchored, deferred,
    div, px,
};
use std::rc::Rc;

/// How many frames a newly opened scrollable menu waits for its items to be measured before
/// it gives up scrolling to the checked item.
const SCROLL_TO_CHECKED_FRAMES: u8 = 4;

/// Panel: inner space around the rows, corner radius, narrowest and widest.
pub const PANEL_PAD: f32 = S2;
/// Corner radius of the menu panel.
pub const PANEL_RADIUS: f32 = R_LG;
/// Narrowest menu.
pub const MIN_W: f32 = 224.;
/// Widest menu.
pub const MAX_W: f32 = 420.;
/// Icon column: glyph box and the space between it and the label.
pub const ICON: f32 = 16.;
/// Section title row height (4 px under a row), and where every label starts inside its row.
pub const HEAD: f32 = ROW - S2;
/// Distance from a row's edge to its label.
pub const LABEL_X: f32 = PAD_L + ICON + S4;
/// Separator: 1 px line, 4 px above and below, inset 4 px from the rows' edges.
pub const SEP_GAP: f32 = S2;
/// Space kept between a menu and the window edge.
pub const EDGE: f32 = S2;
/// How far a submenu overlaps the row it opens from, horizontally.
const SUB_OVERLAP: f32 = S2;
/// Space between a label and what follows it on the right (with the row's 8 px gap: 24 px).
const LABEL_TRAIL: f32 = S6;

/// An item in a popup menu.
pub enum PopupMenuItem {
    /// A separator line.
    Separator,
    /// A section title (muted, semibold, not clickable).
    Label(SharedString),
    /// A clickable row.
    Item {
        /// Icon in the icon column.
        icon: Option<Icon>,
        /// Row text.
        label: SharedString,
        /// Muted and not clickable.
        disabled: bool,
        /// `Some` for a row that is an option: whether it is the current one (a check in the
        /// icon column, reported to assistive technology).
        checked: Option<bool>,
        /// A destructive row, drawn red.
        danger: bool,
        /// A muted value right of the label (a row count, ...).
        meta: Option<SharedString>,
        /// The shortcut, right-aligned in mono.
        kbd: Option<SharedString>,
        /// A check on the right (for rows whose icon column holds their own icon).
        mark: bool,
        /// Called when the row is chosen.
        handler: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    },
    /// A row that opens another popup menu.
    Submenu {
        /// Icon in the icon column.
        icon: Option<Icon>,
        /// Row text.
        label: SharedString,
        /// Muted and not openable.
        disabled: bool,
        /// The submenu.
        menu: Entity<PopupMenu>,
    },
}

impl FluentBuilder for PopupMenuItem {}
impl PopupMenuItem {
    /// A row with the given label.
    #[inline]
    pub fn new(label: impl Into<SharedString>) -> Self {
        PopupMenuItem::Item {
            icon: None,
            label: label.into(),
            disabled: false,
            checked: None,
            danger: false,
            meta: None,
            kbd: None,
            mark: false,
            handler: None,
        }
    }

    /// A row that opens another popup menu.
    #[inline]
    pub fn submenu(label: impl Into<SharedString>, menu: Entity<PopupMenu>) -> Self {
        PopupMenuItem::Submenu {
            icon: None,
            label: label.into(),
            disabled: false,
            menu,
        }
    }

    /// A line between two groups of rows.
    #[inline]
    pub fn separator() -> Self {
        PopupMenuItem::Separator
    }

    /// A section title.
    #[inline]
    pub fn label(label: impl Into<SharedString>) -> Self {
        PopupMenuItem::Label(label.into())
    }

    /// The icon in the row's icon column (items and submenus).
    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        match &mut self {
            PopupMenuItem::Item { icon: i, .. } | PopupMenuItem::Submenu { icon: i, .. } => {
                *i = Some(icon.into());
            }
            _ => {}
        }
        self
    }

    /// Items and submenus only.
    pub fn disabled(mut self, disabled: bool) -> Self {
        match &mut self {
            PopupMenuItem::Item { disabled: d, .. }
            | PopupMenuItem::Submenu { disabled: d, .. } => {
                *d = disabled;
            }
            _ => {}
        }
        self
    }

    /// Makes the row an option, checked or not: a checked one shows a check in its icon column.
    pub fn checked(mut self, checked: bool) -> Self {
        if let PopupMenuItem::Item { checked: c, .. } = &mut self {
            *c = Some(checked);
        }
        self
    }

    /// A destructive row: red text and icon, red highlight.
    pub fn danger(mut self, danger: bool) -> Self {
        if let PopupMenuItem::Item { danger: d, .. } = &mut self {
            *d = danger;
        }
        self
    }

    /// A muted value right of the label.
    pub fn meta(mut self, meta: Option<impl Into<SharedString>>) -> Self {
        if let PopupMenuItem::Item { meta: m, .. } = &mut self {
            *m = meta.map(Into::into);
        }
        self
    }

    /// The shortcut shown on the right.
    pub fn kbd(mut self, kbd: Option<impl Into<SharedString>>) -> Self {
        if let PopupMenuItem::Item { kbd: k, .. } = &mut self {
            *k = kbd.map(Into::into);
        }
        self
    }

    /// A check on the right of the row.
    pub fn mark(mut self, mark: bool) -> Self {
        if let PopupMenuItem::Item { mark: m, .. } = &mut self {
            *m = mark;
        }
        self
    }

    /// Items only.
    pub fn on_click<F>(mut self, handler: F) -> Self
    where
        F: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        if let PopupMenuItem::Item { handler: h, .. } = &mut self {
            *h = Some(Rc::new(handler));
        }
        self
    }

    #[inline]
    fn is_clickable(&self) -> bool {
        matches!(
            self,
            PopupMenuItem::Item {
                disabled: false,
                ..
            } | PopupMenuItem::Submenu {
                disabled: false,
                ..
            }
        )
    }

    #[inline]
    fn is_separator(&self) -> bool {
        matches!(self, PopupMenuItem::Separator)
    }

    #[inline]
    fn is_checked(&self) -> bool {
        matches!(
            self,
            PopupMenuItem::Item {
                checked: Some(true),
                ..
            }
        )
    }

    fn a11y_label(&self) -> Option<SharedString> {
        match self {
            PopupMenuItem::Item { label, .. }
            | PopupMenuItem::Label(label)
            | PopupMenuItem::Submenu { label, .. } => Some(label.clone()),
            PopupMenuItem::Separator => None,
        }
    }
}

/// An open menu: its rows, keyboard selection and submenus.
pub struct PopupMenu {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) menu_items: Vec<PopupMenuItem>,
    /// The focus to restore on dismiss.
    pub previous_focus_handle: Option<FocusHandle>,
    selected_index: Option<usize>,
    /// The highlight was moved by the keyboard (draws the focus ring).
    keyboard: bool,
    /// The highlighted submenu row shows its submenu (pointer on it, or opened by key).
    submenu_open: bool,
    min_width: Option<Pixels>,
    max_width: Option<Pixels>,
    max_height: Option<Pixels>,
    bounds: Bounds<Pixels>,
    /// The parent menu of this menu, if this is a submenu.
    parent_menu: Option<WeakEntity<Self>>,
    scrollable: bool,
    /// The items were taller than the menu on the last frame (shows the scrollbar).
    overflows: bool,
    /// Frames left to scroll the checked item into view on open. Zero once done, so the
    /// user's scrolling is not overridden afterwards.
    scroll_to_checked_frames: u8,
    scroll_handle: ScrollHandle,
    // This will update on render
    submenu_anchor: (Anchor, Pixels),

    /// Paint priority for this menu layer. The top-level menu starts at 1 and each nested
    /// submenu increments it, so deeper levels are always drawn on top of shallower ones.
    ///
    /// The top-level menu relies on its container (`Popover`, `ContextMenu`, `popup_at`) to
    /// `deferred`-draw it, and each submenu is deferred once in `render_item` with
    /// `priority + 1`. Keeping a single deferred layer per level matters because GPUI caps
    /// nested deferred depth. Deferring is also what lets a submenu open from a scrolled menu:
    /// a deferred draw has no inherited content mask, while the scroll offset is still baked
    /// into its anchor.
    priority: usize,

    _subscriptions: Vec<Subscription>,
}

impl PopupMenu {
    /// An empty menu.
    pub fn new(cx: &mut App) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            previous_focus_handle: None,
            parent_menu: None,
            menu_items: Vec::new(),
            selected_index: None,
            keyboard: false,
            submenu_open: false,
            min_width: None,
            max_width: None,
            max_height: None,
            bounds: Bounds::default(),
            scrollable: false,
            overflows: false,
            scroll_to_checked_frames: SCROLL_TO_CHECKED_FRAMES,
            scroll_handle: ScrollHandle::default(),
            submenu_anchor: (Anchor::TopLeft, Pixels::ZERO),
            priority: gpui_kit::base::POPUP_PRIORITY,
            _subscriptions: vec![],
        }
    }

    /// A menu entity filled by `f`.
    pub fn build(
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(Self, &mut Window, &mut Context<PopupMenu>) -> Self,
    ) -> Entity<Self> {
        cx.new(|cx| f(Self::new(cx), window, cx))
    }

    /// Set the focus to restore when the menu is dismissed.
    pub(crate) fn set_previous_focus(
        &mut self,
        handle: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.previous_focus_handle = handle.clone();

        for item in &self.menu_items {
            if let PopupMenuItem::Submenu { menu, .. } = item {
                menu.update(cx, |menu, cx| {
                    menu.set_previous_focus(handle.clone(), cx);
                });
            }
        }
    }

    /// Minimum width, default [`MIN_W`].
    #[allow(dead_code)]
    pub fn min_w(mut self, width: impl Into<Pixels>) -> Self {
        self.min_width = Some(width.into());
        self
    }

    /// Maximum width, default [`MAX_W`].
    #[allow(dead_code)]
    pub fn max_w(mut self, width: impl Into<Pixels>) -> Self {
        self.max_width = Some(width.into());
        self
    }

    /// Maximum height of a [`Self::scrollable`] menu, default half of the window height, at
    /// most 450 px. Other menus are only limited by the window.
    pub fn max_h(mut self, height: impl Into<Pixels>) -> Self {
        self.max_height = Some(height.into());
        self
    }

    /// A long list: limited to [`Self::max_h`], scrolled to its checked item on open.
    pub fn scrollable(mut self, scrollable: bool) -> Self {
        self.scrollable = scrollable;
        self
    }

    /// Add a separator (never two in a row, never first).
    pub fn separator(mut self) -> Self {
        if self.menu_items.is_empty() {
            return self;
        }

        if let Some(PopupMenuItem::Separator) = self.menu_items.last() {
            return self;
        }

        self.menu_items.push(PopupMenuItem::separator());
        self
    }

    /// Add a section title.
    #[allow(dead_code)]
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.menu_items.push(PopupMenuItem::label(label.into()));
        self
    }

    /// Add a submenu row.
    #[allow(dead_code)]
    pub fn submenu(
        self,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        self.submenu_with_icon(None, label, window, cx, f)
    }

    /// Add a submenu row with an icon.
    pub fn submenu_with_icon(
        mut self,
        icon: Option<Icon>,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> Self {
        let submenu = PopupMenu::build(window, cx, f);
        let parent_menu = cx.entity().downgrade();
        let parent_priority = self.priority;
        submenu.update(cx, |view, _| {
            view.parent_menu = Some(parent_menu);
            view.priority = parent_priority + 1;
        });

        self.menu_items.push(
            PopupMenuItem::submenu(label, submenu).when_some(icon, |this, icon| this.icon(icon)),
        );
        self
    }

    /// Add an item.
    pub fn item(mut self, item: impl Into<PopupMenuItem>) -> Self {
        let item: PopupMenuItem = item.into();
        self.menu_items.push(item);
        self
    }

    pub(crate) fn active_submenu(&self) -> Option<Entity<PopupMenu>> {
        if let Some(ix) = self.selected_index
            && let Some(PopupMenuItem::Submenu { menu, .. }) = self.menu_items.get(ix)
        {
            return Some(menu.clone());
        }
        None
    }

    /// The items are taller than the menu (it scrolls and shows the scrollbar).
    #[cfg(any(test, feature = "test-support"))]
    pub fn overflows(&self) -> bool {
        self.overflows
    }

    /// True when the menu has no rows.
    pub fn is_empty(&self) -> bool {
        self.menu_items.is_empty()
    }

    fn clickable_menu_items(&self) -> impl Iterator<Item = (usize, &PopupMenuItem)> {
        self.menu_items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.is_clickable())
    }

    fn on_click(
        &mut self,
        ix: usize,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.prevent_default();
        self.selected_index = Some(ix);
        self.keyboard = false;
        self.activate(event, window, cx);
    }

    fn confirm(&mut self, _: &Confirm, window: &mut Window, cx: &mut Context<Self>) {
        self.keyboard = true;
        self.activate(&ClickEvent::default(), window, cx);
    }

    fn activate(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index else {
            return;
        };
        let item = self.menu_items.get(index);
        if !item.is_some_and(PopupMenuItem::is_clickable) {
            return;
        }
        match item {
            Some(PopupMenuItem::Item { handler, .. }) => {
                if let Some(handler) = handler.clone() {
                    handler(event, window, cx);
                }
                self.dismiss(&Cancel, window, cx)
            }
            Some(PopupMenuItem::Submenu {
                disabled: false, ..
            }) => {
                self._select_submenu(window, cx);
            }
            _ => {}
        }
    }

    fn set_selected_index(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.selected_index != Some(ix) {
            self.selected_index = Some(ix);
            self.scroll_handle.scroll_to_item(ix);
            cx.notify();
        }
    }

    /// Scroll a scrollable menu once, as it opens, so its checked item is the first one in
    /// view, the way a native picker opens on its current value.
    ///
    /// `ScrollHandle::scroll_to_top_of_item` is not used: it measures the item against the
    /// container bounds recorded on the previous frame, which a just-opened `anchored` menu
    /// does not have at its final position yet. The offset here is the distance between the
    /// first item and the checked one, measured in the same frame. Items are measured on the
    /// first prepaint, so until then this asks for another frame, up to
    /// `SCROLL_TO_CHECKED_FRAMES` times.
    fn scroll_to_checked_item(&mut self, cx: &mut Context<Self>) {
        if !self.scrollable || self.scroll_to_checked_frames == 0 {
            return;
        }

        // Only a trailing separator is not rendered, so an item's index is also its index
        // among the scroll container's children.
        let checked_ix = self.menu_items.iter().position(|item| item.is_checked());
        let Some(ix) = checked_ix.filter(|ix| *ix > 0) else {
            self.scroll_to_checked_frames = 0;
            return;
        };

        match (
            self.scroll_handle.bounds_for_item(0),
            self.scroll_handle.bounds_for_item(ix),
        ) {
            (Some(first), Some(checked)) => {
                self.scroll_to_checked_frames = 0;
                let mut offset = self.scroll_handle.offset();
                offset.y = first.top() - checked.top();
                self.scroll_handle.set_offset(offset);
            }
            _ => {
                self.scroll_to_checked_frames -= 1;
                cx.notify();
            }
        }
    }

    /// Highlights `ix` from the keyboard.
    fn key_select(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        if let Some(ix) = ix {
            self.keyboard = true;
            if self.selected_index != Some(ix) {
                self.submenu_open = false;
            }
            self.set_selected_index(ix, cx);
            cx.notify();
        }
    }

    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let ix = self.selected_index.unwrap_or(0);
        let prev = self
            .menu_items
            .iter()
            .enumerate()
            .rev()
            .find(|(i, item)| *i < ix && item.is_clickable())
            .map(|(i, _)| i)
            .or_else(|| self.clickable_menu_items().last().map(|(i, _)| i));
        self.key_select(prev, cx);
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let next = match self.selected_index {
            None => None,
            Some(ix) => self
                .menu_items
                .iter()
                .enumerate()
                .find(|(i, item)| *i > ix && item.is_clickable())
                .map(|(i, _)| i),
        }
        .or_else(|| self.clickable_menu_items().next().map(|(i, _)| i));
        self.key_select(next, cx);
    }

    fn select_first(&mut self, _: &SelectFirst, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let first = self.clickable_menu_items().next().map(|(i, _)| i);
        self.key_select(first, cx);
    }

    fn select_last(&mut self, _: &SelectLast, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let last = self.clickable_menu_items().last().map(|(i, _)| i);
        self.key_select(last, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        let handled = if matches!(self.submenu_anchor.0, Anchor::TopLeft | Anchor::BottomLeft) {
            self._unselect_submenu(window, cx)
        } else {
            self._select_submenu(window, cx)
        };

        if self.parent_side(cx).is_left() {
            self._focus_parent_menu(window, cx);
        }

        if !handled && self.parent_menu.is_none() {
            cx.propagate();
        }
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        let handled = if matches!(self.submenu_anchor.0, Anchor::TopLeft | Anchor::BottomLeft) {
            self._select_submenu(window, cx)
        } else {
            self._unselect_submenu(window, cx)
        };

        if self.parent_side(cx).is_right() {
            self._focus_parent_menu(window, cx);
        }

        if !handled && self.parent_menu.is_none() {
            cx.propagate();
        }
    }

    fn _select_submenu(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(active_submenu) = self.active_submenu() else {
            return false;
        };
        let keyboard = self.keyboard;
        self.submenu_open = true;
        // Focus the submenu, so that it handles the keys.
        active_submenu.update(cx, |view, cx| {
            let first_clickable_ix = view.clickable_menu_items().next().map(|(ix, _)| ix);
            view.keyboard = keyboard;
            if let Some(ix) = first_clickable_ix {
                view.set_selected_index(ix, cx);
            } else {
                view.selected_index = None;
                cx.notify();
            }
            view.focus_handle.focus(window, cx);
        });
        cx.notify();
        true
    }

    fn _unselect_submenu(&mut self, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(active_submenu) = self.active_submenu() else {
            return false;
        };
        self.submenu_open = false;
        active_submenu.update(cx, |view, cx| {
            view.selected_index = None;
            cx.notify();
        });
        cx.notify();
        true
    }

    fn _focus_parent_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.parent_menu.as_ref().and_then(|p| p.upgrade()) else {
            return;
        };
        self.selected_index = None;
        parent.update(cx, |view, cx| {
            view.keyboard = true;
            view.submenu_open = false;
            view.focus_handle.focus(window, cx);
            cx.notify();
        });
    }

    fn parent_side(&self, cx: &App) -> Side {
        let Some(parent) = self.parent_menu.as_ref().and_then(|p| p.upgrade()) else {
            return Side::Left;
        };
        match parent.read(cx).submenu_anchor.0 {
            Anchor::TopRight | Anchor::BottomRight => Side::Right,
            _ => Side::Left,
        }
    }

    /// Dismiss the menu and the entire parent chain.
    ///
    /// The submenu is closed together with its parent, same as macOS menus.
    fn dismiss(&mut self, _: &Cancel, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_index = None;
        cx.emit(DismissEvent);

        // Focus back to the previous focused handle, unless the item's click handler has
        // already moved focus elsewhere (e.g. opened a dialog and focused its input).
        let focus_moved_away =
            window.focused(cx).is_some() && !self.focus_handle.contains_focused(window, cx);
        if !focus_moved_away && let Some(handle) = self.previous_focus_handle.as_ref() {
            window.focus(handle, cx);
        }

        let Some(parent_menu) = self.parent_menu.clone() else {
            return;
        };

        // Dismiss parent menu, when this menu is dismissed
        _ = parent_menu.update(cx, |view, cx| {
            view.dismiss(&Cancel, window, cx);
        });
    }

    fn handle_dismiss(
        &mut self,
        position: &Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Do not dismiss, if click inside the parent menu
        if let Some(parent) = self.parent_menu.as_ref().and_then(|p| p.upgrade())
            && parent
                .read(cx)
                .bounds
                .dilate(px(PANEL_PAD))
                .contains(position)
        {
            return;
        }

        // Do not dismiss if there is an active submenu: the click may be inside the submenu,
        // let the submenu handle it. Otherwise the submenu is dismissed before its item's
        // `on_click`.
        if self.submenu_open && self.active_submenu().is_some() {
            return;
        }

        self.dismiss(&Cancel, window, cx);
    }

    fn on_mouse_down_out(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_dismiss(&e.position, window, cx);
    }

    /// Calculate the anchor corner and left offset for child submenu: on the right, its rows'
    /// left edge [`SUB_OVERLAP`] px inside this row's right edge, or the mirror on the left when
    /// it would run past the window.
    fn update_submenu_menu_anchor(&mut self, window: &Window, cx: &App) {
        let bounds = self.bounds;
        // The submenu's width is the one it was last drawn at, or this menu's own until it
        // has been drawn.
        let submenu_width = self
            .selected_index
            .and_then(|ix| match self.menu_items.get(ix) {
                Some(PopupMenuItem::Submenu { menu, .. }) => Some(menu.read(cx).bounds.size.width),
                _ => None,
            })
            .filter(|width| *width > Pixels::ZERO)
            .unwrap_or(bounds.size.width);
        let row_w = bounds.size.width;
        let (anchor, left) = if bounds.right() + submenu_width > window.viewport_size().width {
            (Anchor::TopRight, px(SUB_OVERLAP + PANEL_PAD))
        } else {
            (Anchor::TopLeft, row_w - px(SUB_OVERLAP + PANEL_PAD))
        };

        let is_bottom_pos = bounds.origin.y + bounds.size.height > window.bounds().size.height;
        self.submenu_anchor = if is_bottom_pos {
            (anchor.other_side_along(gpui_kit::Axis::Vertical), left)
        } else {
            (anchor, left)
        };
    }

    /// The icon column: the row's icon (or a check for a checked option), 16 px.
    fn icon_cell(
        icon: Option<Icon>,
        checked: bool,
        color: gpui_kit::Hsla,
        cx: &App,
    ) -> impl IntoElement {
        let icon = if checked {
            Some(crate::icons::icon("check").text_color(theme::tokens(cx).acc_text))
        } else {
            icon
        };
        div()
            .id("menu-icon")
            .test_support()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(ICON))
            .text_color(color)
            .children(icon.map(|i| i.size(px(ICON))))
    }

    /// A label box: `size` px text on the bar baseline, cut off with an ellipsis.
    fn label_cell(label: SharedString, size: f32, trail: f32, cx: &App) -> impl IntoElement {
        div()
            .id("menu-label")
            .flex()
            .flex_1()
            .min_w_0()
            .mr(px(trail))
            .child(
                crate::bartext::bar_text(label, size, cx)
                    .flex_1()
                    .min_w_0()
                    .truncate(),
            )
            .test_support()
    }

    fn render_item(
        &self,
        ix: usize,
        item: &PopupMenuItem,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let t = theme::tokens(cx);
        let selected = self.selected_index == Some(ix);

        let row = |disabled: bool, danger: bool, cx: &mut Context<Self>| {
            MenuItemElement::new(ix)
                .selected(selected)
                .keyboard(self.keyboard)
                .danger(danger)
                .disabled(disabled)
                .on_hover(cx.listener(move |this, hovered, window, cx| {
                    if *hovered {
                        // Pointing elsewhere closes the open submenu; take back the focus the
                        // keyboard may have moved into it.
                        if this.selected_index != Some(ix)
                            && this.active_submenu().is_some_and(|submenu| {
                                submenu.focus_handle(cx).contains_focused(window, cx)
                            })
                        {
                            this.focus_handle.focus(window, cx);
                        }
                        this.selected_index = Some(ix);
                        this.keyboard = false;
                        this.submenu_open = true;
                    } else if this.selected_index == Some(ix)
                        && !matches!(this.menu_items.get(ix), Some(PopupMenuItem::Submenu { .. }))
                        // A key press ends hover under a still pointer; keep the highlight so
                        // the next arrow key moves on from this item.
                        && !window.last_input_was_keyboard()
                    {
                        this.selected_index = None;
                    }
                    cx.notify();
                }))
                .when_some(item.a11y_label(), |this, label| this.aria_label(label))
        };

        match item {
            PopupMenuItem::Separator => div()
                .id(("menu-sep", ix))
                .flex_none()
                .h(px(1.))
                .mx(px(SEP_GAP))
                .my(px(SEP_GAP))
                .bg(t.ln2)
                .test_support()
                .into_any_element(),
            PopupMenuItem::Label(label) => div()
                .id(("menu-head", ix))
                .role(Role::Label)
                .aria_label(label.clone())
                .flex()
                .flex_none()
                .items_center()
                .h(px(HEAD))
                .pl(px(LABEL_X))
                .pr(px(super::menu_item::PAD_R))
                .text_size(px(TX_SM))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(t.tx4)
                .child(Self::label_cell(label.clone(), TX_SM, 0., cx))
                .test_support()
                .into_any_element(),
            PopupMenuItem::Item {
                icon,
                label,
                disabled,
                checked,
                danger,
                meta,
                kbd,
                mark,
                ..
            } => {
                let colors = row_colors(cx, *danger, *disabled, selected);
                let tx2 = t.tx2;
                row(*disabled, *danger, cx)
                    .checked(*checked)
                    .when(!disabled, |this| {
                        this.on_click(cx.listener(move |this, event, window, cx| {
                            this.on_click(ix, event, window, cx)
                        }))
                    })
                    .child(Self::icon_cell(
                        icon.clone(),
                        *checked == Some(true),
                        colors.icon,
                        cx,
                    ))
                    .child(Self::label_cell(label.clone(), TX_BASE, LABEL_TRAIL, cx))
                    .children(meta.clone().map(|m| {
                        crate::bartext::bar_text(m, TX_BASE, cx)
                            .flex_none()
                            .text_color(colors.quiet)
                    }))
                    .when(*mark, |this| {
                        this.child(
                            crate::icons::icon("check")
                                .size(px(ICON))
                                .flex_none()
                                .text_color(tx2),
                        )
                    })
                    .children(kbd.clone().map(|k| {
                        crate::bartext::bar_mono(k, TX_SM, cx)
                            .flex_none()
                            .text_color(colors.quiet)
                    }))
                    .into_any_element()
            }
            PopupMenuItem::Submenu {
                icon,
                label,
                menu,
                disabled,
            } => {
                let colors = row_colors(cx, false, *disabled, selected);
                let (anchor, left) = self.submenu_anchor;
                let is_bottom_pos = matches!(anchor, Anchor::BottomLeft | Anchor::BottomRight);
                let ring = px(1.);
                row(*disabled, false, cx)
                    .when(!disabled, |this| {
                        this.on_click(cx.listener(move |this, event, window, cx| {
                            this.on_click(ix, event, window, cx)
                        }))
                    })
                    .child(Self::icon_cell(icon.clone(), false, colors.icon, cx))
                    .child(Self::label_cell(label.clone(), TX_BASE, LABEL_TRAIL, cx))
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .size(px(14.))
                            .flex_none()
                            .text_color(t.tx3),
                    )
                    .expanded(selected && self.submenu_open)
                    .when(selected && self.submenu_open, |this| {
                        // Out of the row's flow: placed at the row's top (or bottom) left corner.
                        this.child(
                            div()
                                .absolute()
                                .left(-ring)
                                .when(is_bottom_pos, |d| d.bottom(-ring))
                                .when(!is_bottom_pos, |d| d.top(-ring))
                                .child(
                                    deferred(
                                        anchored()
                                            .anchor(anchor)
                                            .child(
                                                div()
                                                    .id("submenu")
                                                    .test_support()
                                                    .occlude()
                                                    .when(is_bottom_pos, |this| {
                                                        this.top(px(PANEL_PAD))
                                                    })
                                                    .when(!is_bottom_pos, |this| {
                                                        this.top(px(-PANEL_PAD))
                                                    })
                                                    .left(left)
                                                    .child(menu.clone()),
                                            )
                                            .snap_to_window_with_margin(Edges::all(px(EDGE))),
                                    )
                                    .with_priority(self.priority + 1),
                                ),
                        )
                    })
                    .into_any_element()
            }
        }
    }
}

impl FluentBuilder for PopupMenu {}
impl EventEmitter<DismissEvent> for PopupMenu {}
impl Focusable for PopupMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PopupMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_submenu_menu_anchor(window, cx);

        // Submenus attached through `item()` + `PopupMenuItem::submenu()` have no parent wired
        // at construction time. Wire them here so the dismiss chain, click-outside checks and
        // keyboard navigation treat them the same as `submenu()`-built children.
        let parent = cx.entity().downgrade();
        let parent_priority = self.priority;
        for item in &self.menu_items {
            if let PopupMenuItem::Submenu { menu, .. } = item
                && menu.read(cx).parent_menu.is_none()
            {
                menu.update(cx, |menu, _| {
                    menu.parent_menu = Some(parent.clone());
                    menu.priority = parent_priority + 1;
                });
            }
        }

        self.scroll_to_checked_item(cx);

        let view = cx.entity().clone();
        let items_count = self.menu_items.len();
        let window_h = window.viewport_size().height;

        // A scrollable list stops at its own height; every menu stops at the window, and only
        // a menu that is cut off there shows the scrollbar.
        let max_height = if self.scrollable {
            self.max_height
                .unwrap_or_else(|| (window_h * 0.5).min(px(450.)))
        } else {
            window_h
        }
        .min(window_h - px(EDGE * 2.));
        let overflows = self.overflows;

        let items = self
            .menu_items
            .iter()
            .enumerate()
            // Ignore last separator
            .filter(|(ix, item)| !(*ix + 1 == items_count && item.is_separator()))
            .map(|(ix, item)| self.render_item(ix, item, cx))
            .collect::<Vec<_>>();

        div()
            .id("popup-menu")
            .test_support()
            .role(Role::Menu)
            .flex_none()
            .key_context(super::CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_first))
            .on_action(cx.listener(Self::select_last))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::dismiss))
            .on_mouse_down_out(cx.listener(Self::on_mouse_down_out))
            .flex()
            .flex_col()
            .popover_style(cx)
            .bg(theme::tokens(cx).pop)
            .text_color(theme::tokens(cx).tx)
            .rounded(px(PANEL_RADIUS))
            // The padding is on the panel, not the scroll container: GPUI counts a scroll
            // container's padding into its scroll range, which would let a menu that fits
            // scroll by 8 px and show the scrollbar.
            .p(px(PANEL_PAD))
            .min_w(self.min_width.unwrap_or(px(MIN_W)))
            .max_w(self.max_width.unwrap_or(px(MAX_W)))
            .relative()
            .occlude()
            .child(
                div()
                    .id("items")
                    .flex()
                    .flex_col()
                    // Content height up to `max_h`: a menu placed in a small pane (`popup_at`)
                    // must not shrink to the pane and scroll.
                    .flex_none()
                    .w_full()
                    .max_h(max_height - px(PANEL_PAD * 2.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .children(items)
                    .on_prepaint(move |bounds, _, cx| {
                        view.update(cx, |menu, cx| {
                            let width_changed = menu.bounds.size.width != bounds.size.width;
                            menu.bounds = bounds;
                            let overflows = menu.scroll_handle.max_offset().y > px(0.5);
                            if overflows != menu.overflows {
                                menu.overflows = overflows;
                                cx.notify();
                            }
                            if width_changed
                                && let Some(parent) = menu
                                    .parent_menu
                                    .as_ref()
                                    .and_then(|parent| parent.upgrade())
                            {
                                parent.update(cx, |_, cx| cx.notify());
                            }
                        });
                    }),
            )
            .when(overflows, |this| {
                this.vertical_scrollbar(&self.scroll_handle)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn popup_menu_item_a11y_label_uses_visible_label(cx: &mut gpui_kit::TestAppContext) {
        let submenu = cx.update(|cx| cx.new(|cx| PopupMenu::new(cx)));

        assert_eq!(PopupMenuItem::new("Open").a11y_label(), Some("Open".into()));
        assert_eq!(
            PopupMenuItem::label("Recent files").a11y_label(),
            Some("Recent files".into())
        );
        assert_eq!(
            PopupMenuItem::submenu("More", submenu).a11y_label(),
            Some("More".into())
        );
        assert_eq!(PopupMenuItem::separator().a11y_label(), None);
    }
}
