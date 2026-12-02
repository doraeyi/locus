//! Segmented control (the mock's `.seg`): a `hv` track with radius 6 and 2 px padding,
//! segments 24 px high with radius 4 (concentric with the track), the selected one on
//! `on` + `tx`. Used for every "pick one" choice instead of primary buttons. [`seg`] sizes
//! segments by their labels (toolbars); [`seg_fill`] splits a row into equal segments.
use super::scale::*;
use super::*;
use std::rc::Rc;

pub(crate) type SegClick = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub(crate) struct SegItem {
    pub id: SharedString,
    pub label: String,
    pub on: bool,
    /// Text colour of the selected item (e.g. red for Production); `None` = `tx`.
    pub tone: Option<Hsla>,
    pub click: SegClick,
}

impl SegItem {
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
            click,
        }
    }
    pub fn tone(mut self, c: Hsla) -> Self {
        self.tone = Some(c);
        self
    }
}

/// Build the control for a toolbar or a form row: as wide as its items, each
/// segment sized by its label. Items that do not fit the parent wrap into extra rows.
pub(crate) fn seg(items: Vec<SegItem>, cx: &App) -> AnyElement {
    build(items, false, cx)
}

/// Build the control to fill its row (a dialog or form field, a panel switcher):
/// the row splits into equal segments whatever their labels, and a label that does
/// not fit its segment ends in "…".
pub(crate) fn seg_fill(items: Vec<SegItem>, cx: &App) -> AnyElement {
    build(items, true, cx)
}

fn build(items: Vec<SegItem>, fill: bool, cx: &App) -> AnyElement {
    let t = super::theme::tokens(cx);
    let mut row = h_flex()
        .gap(px(S1))
        .p(px(S1))
        .rounded(px(R_SM))
        .bg(t.hv)
        .when(fill, |r| r.w_full())
        .when(!fill, |r| r.flex_wrap());
    for it in items {
        let click = it.click.clone();
        let sel = it.on;
        let col = if sel { it.tone.unwrap_or(t.tx) } else { t.tx2 };
        let name = SharedString::from(it.label.clone());
        let label = bar_text(it.label, TX_SM, cx);
        row = row.child(
            h_flex()
                .id(it.id)
                .h(px(H_CONTROL - 2.0 * S1))
                // Fill: a zero basis, so every segment gets the same share.
                .when(fill, |d| d.flex_1().min_w_0().px(px(S4)))
                .when(!fill, |d| d.flex_grow_1().px(px(S5)))
                .items_center()
                .justify_center()
                .rounded(px(R_SM - S1))
                .cursor_pointer()
                .text_color(col)
                .when(sel, |d| d.bg(t.on).font_weight(FontWeight::MEDIUM))
                .when(!sel, |d| d.hover(|h| h.bg(t.hv).text_color(t.tx)))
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
                .test_support(),
        );
    }
    row.into_any_element()
}
