//! Tooltips that stay away while a menu is open, so one never lies on top of a menu:
//! [`tip`] and [`Tip`] wrap gpui-component's tooltip; [`watch_menus`] counts the open menus.
use crate::menu::PopupMenu;
use gpui_kit::{
    AnyView, App, AppContext as _, Context, IntoElement, Render, SharedString, Window, div,
};

/// Menus open right now (`PopupMenu` entities alive); see [`watch_menus`].
static OPEN_MENUS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Counts open menus (Locus's own and the kit's, e.g. a text input's) so that tooltips can
/// stay away while one is open.
pub fn watch_menus(cx: &mut App) {
    use std::sync::atomic::Ordering::Relaxed;
    cx.observe_new(|_: &mut PopupMenu, _, cx| {
        OPEN_MENUS.fetch_add(1, Relaxed);
        cx.on_release(|_, _| {
            OPEN_MENUS.fetch_sub(1, Relaxed);
        })
        .detach();
    })
    .detach();
    cx.observe_new(|_: &mut gpui_kit::component::menu::PopupMenu, _, cx| {
        OPEN_MENUS.fetch_add(1, Relaxed);
        cx.on_release(|_, _| {
            OPEN_MENUS.fetch_sub(1, Relaxed);
        })
        .detach();
    })
    .detach();
}

/// A tooltip that draws nothing while a menu is open, so it never lies on top of one.
struct Quiet(AnyView);

impl Render for Quiet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if OPEN_MENUS.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            div().into_any_element()
        } else {
            self.0.clone().into_any_element()
        }
    }
}

/// A tooltip builder for `Element::tooltip`.
pub fn tip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        let inner = gpui_kit::component::tooltip::Tooltip::new(text.clone()).build(window, cx);
        cx.new(|_| Quiet(inner)).into()
    }
}

/// Drop-in for the kit's `Tooltip::new(text).build(window, cx)` that stays quiet while a menu
/// is open.
pub struct Tip(SharedString);

impl Tip {
    /// A tooltip with this text.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Tip(text.into())
    }

    /// The tooltip view.
    pub fn build(self, window: &mut Window, cx: &mut App) -> AnyView {
        let inner = gpui_kit::component::tooltip::Tooltip::new(self.0).build(window, cx);
        cx.new(|_| Quiet(inner)).into()
    }
}
