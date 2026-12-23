//! Segmented control (the mock's `.seg`): a `hv` track with radius 6 and 2 px padding,
//! segments 24 px high with radius 4 (concentric with the track), the selected one on
//! `on` + `tx`. Used for every "pick one" choice instead of primary buttons. [`seg`] sizes
//! segments by their labels (toolbars); [`seg_fill`] splits a row into equal segments.
use crate::bartext::bar_text;
use crate::motion;
use crate::scale::*;
use gpui_kit::TestSupportExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement,
    Role, SharedString, StatefulInteractiveElement as _, Styled, Window, px,
};
use std::rc::Rc;

/// Click handler of one segment.
pub type SegClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// One choice of a segmented control.
pub struct SegItem {
    /// Element id.
    pub id: SharedString,
    /// Segment text.
    pub label: String,
    /// Whether it is the selected one.
    pub on: bool,
    /// Text colour of the selected item (e.g. red for a risky choice); `None` = `tx`.
    pub tone: Option<Hsla>,
    /// Optional `(bg, border)` fill when selected (e.g. red pill for a risky choice).
    pub tone_fill: Option<(Hsla, Hsla)>,
    /// Called on click.
    pub click: SegClick,
}

impl SegItem {
    /// A segment with the default colours.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<String>,
        on: bool,
        click: SegClick,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on,
            tone: None,
            tone_fill: None,
            click,
        }
    }
    /// Text colour when selected.
    pub fn tone(mut self, c: Hsla) -> Self {
        self.tone = Some(c);
        self
    }
    /// Background and border when selected.
    pub fn tone_fill(mut self, bg: Hsla, border: Hsla) -> Self {
        self.tone_fill = Some((bg, border));
        self
    }
}

/// Build the control for a toolbar or a form row: as wide as its items, each
/// segment sized by its label. Items that do not fit the parent wrap into extra rows.
pub fn seg(items: Vec<SegItem>, cx: &App) -> AnyElement {
    build(items, false, false, cx)
}

/// Build the control to fill its row (a dialog or form field, a panel switcher):
/// the row splits into equal segments whatever their labels, and a label that does
/// not fit its segment ends in "…".
pub fn seg_fill(items: Vec<SegItem>, cx: &App) -> AnyElement {
    build(items, true, false, cx)
}

/// Bordered `hv`-track segmented control for forms (`bg(hv)`, `1 px ln` border, `pop` active pill).
pub fn seg_fill_panel(items: Vec<SegItem>, cx: &App) -> AnyElement {
    build(items, true, true, cx)
}

fn build(items: Vec<SegItem>, fill: bool, panel: bool, cx: &App) -> AnyElement {
    let t = crate::theme::tokens(cx);
    let mut row = h_flex()
        .gap(px(S1))
        .p(px(S1))
        .rounded(px(R_SM))
        .bg(t.hv)
        .when(panel, |r| r.border_1().border_color(t.ln))
        .when(fill, |r| r.w_full())
        .when(!fill, |r| r.flex_wrap());
    for it in items {
        let click = it.click.clone();
        let sel = it.on;
        let col = if sel {
            it.tone.unwrap_or(if panel { t.tx1 } else { t.tx })
        } else if panel {
            t.tx3
        } else {
            t.tx2
        };
        let name = SharedString::from(it.label.clone());
        let label = bar_text(it.label, TX_SM, cx);
        let fill_style = it.tone_fill;
        let fade = SharedString::from(format!("{}-on", it.id));
        let segment = h_flex()
            .id(it.id)
            .h(px(H_CONTROL - 2.0 * S1))
            // Fill: a zero basis, so every segment gets the same share.
            .when(fill, |d| d.flex_1().min_w_0().px(px(S4)))
            .when(!fill, |d| d.flex_grow_1().px(px(S5)))
            .items_center()
            .justify_center()
            .rounded(px(R_XS))
            .cursor_pointer()
            .text_color(col)
            .when(sel, |d| {
                let d = d.font_weight(FontWeight::MEDIUM);
                if let Some((bg, border)) = fill_style {
                    d.bg(bg).border_1().border_color(border)
                } else if panel {
                    d.bg(t.pop).border_1().border_color(t.ln2)
                } else {
                    d
                }
            })
            .when(!sel && !panel, |d| d.hover(|h| h.bg(t.hv).text_color(t.tx)))
            .when(!sel && panel, |d| d.hover(|h| h.text_color(t.tx)))
            .child(if fill {
                label.min_w_0().truncate()
            } else {
                label
            })
            .on_click(move |e, w, cx| click(e, w, cx))
            // One tab of a tab list to assistive technology (and to the UI tests).
            .role(Role::Tab)
            .aria_selected(sel)
            .aria_label(name)
            .test_support();
        // The plain fill fades with the selection; a bordered one is there at once.
        let plain = !panel && fill_style.is_none();
        row = row.child(motion::eased(fade, sel, motion::FAST, move |v| {
            segment.when(plain && v > 0.0, |d| d.bg(t.on.opacity(v)))
        }));
    }
    row.into_any_element()
}
