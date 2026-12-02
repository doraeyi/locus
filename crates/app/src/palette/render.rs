use super::*;
use std::ops::Range;

/// `text` with the matched characters coloured.
fn marked(text: &str, hits: &[usize], t: &crate::shell::theme::Tokens) -> AnyElement {
    if hits.is_empty() {
        return div().child(text.to_string()).into_any_element();
    }
    let mut ranges: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    let hl = HighlightStyle {
        color: Some(t.acc_hit()),
        font_weight: Some(FontWeight::SEMIBOLD),
        ..Default::default()
    };
    for (ci, (bi, ch)) in text.char_indices().enumerate() {
        if hits.contains(&ci) {
            ranges.push((bi..bi + ch.len_utf8(), hl));
        }
    }
    StyledText::new(text.to_string())
        .with_highlights(ranges)
        .into_any_element()
}

impl crate::shell::theme::Tokens {
    /// Colour of matched characters in the palette (`mark` in the mockup).
    fn acc_hit(&self) -> Hsla {
        if self.dark {
            Hsla::from(rgb(0xf0a36c))
        } else {
            Hsla::from(rgb(0xb4561a))
        }
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::shell::theme::tokens(cx);
        let (scope, q) = self.effective(cx);
        let mono = cx.theme().mono_font_family.clone();
        let chips = self.palette_chips(scope, cx);
        let list = self.palette_list(scope, &q, cx);
        let hint = |keys: &'static str, what: String| {
            h_flex()
                .gap(px(S2))
                .child(div().font_family(mono.clone()).child(keys))
                .child(what)
        };
        v_flex()
            .key_context("Palette")
            .id("palette")
            .w_full()
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                if k.modifiers.control || k.modifiers.alt || k.modifiers.platform {
                    return;
                }
                match k.key.as_str() {
                    "down" => this.step(1, cx),
                    "up" => this.step(-1, cx),
                    "tab" => this.cycle(k.modifiers.shift, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(S4))
                    .px(px(S6))
                    .h(px(50.))
                    .items_center()
                    .border_b_1()
                    .border_color(t.ln)
                    .child(
                        crate::shell::icons::icon("search")
                            .size(px(16.))
                            .text_color(t.tx3),
                    )
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.input).appearance(false).bordered(false)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(mono.clone())
                            .text_size(px(TX_XS))
                            .text_color(t.tx3)
                            .child("Esc"),
                    ),
            )
            .child(chips)
            .child(list)
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(16.))
                    .px(px(S6))
                    .py(px(S4))
                    .border_t_1()
                    .border_color(t.ln)
                    .text_size(px(TX_XS))
                    .text_color(t.tx3)
                    .child(hint("↑ ↓", t!("pal.h_select").into_owned()))
                    .child(hint("Enter", t!("pal.h_open").into_owned()))
                    .child(hint("Tab", t!("pal.h_scope").into_owned()))
                    .child(div().flex_1())
                    .child(t!("pal.h_all_spaces").into_owned()),
            )
    }
}

impl Palette {
    /// Scope chips under the input.
    fn palette_chips(&self, scope: Scope, cx: &mut Context<Self>) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        let mut chips = h_flex()
            .flex_none()
            .gap(px(4.))
            .px(px(S5))
            .py(px(S4))
            .border_b_1()
            .border_color(t.ln);
        for (i, s) in Scope::ALL.iter().copied().enumerate() {
            let on = s == scope;
            chips = chips.child(
                h_flex()
                    .id(("pal-chip", i))
                    .h(px(H_COMPACT))
                    .px(px(S4))
                    .gap(px(S2))
                    .items_center()
                    .rounded_full()
                    .cursor_pointer()
                    .text_size(px(TX_SM))
                    .text_color(if on { t.acc } else { t.tx3 })
                    .bg(if on { t.acc.opacity(0.16) } else { t.hv })
                    .child(t!(s.label_key()).into_owned())
                    .children(s.prefix().map(|c| {
                        div()
                            .font_family(mono.clone())
                            .opacity(0.6)
                            .child(c.to_string())
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| this.set_chip(s, window, cx))),
            );
        }
        chips
    }

    /// Result list: headings, items or the empty message.
    fn palette_list(&self, scope: Scope, q: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = crate::shell::theme::tokens(cx);
        let mut list = v_flex()
            .id("pal-list")
            .max_h(px(420.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(6.))
            .py(px(4.));
        let mut any = false;
        for (ri, r) in self.results.iter().enumerate() {
            match r {
                Res::Head(h) => {
                    list = list.child(
                        div()
                            .px(px(S4))
                            .pt(px(9.))
                            .pb(px(4.))
                            .text_size(px(TX_XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.tx3)
                            .child(h.to_uppercase()),
                    );
                }
                Res::Item { item, label_hits } => {
                    any = true;
                    list = list.child(self.palette_item_row(ri, item, label_hits, cx));
                }
            }
        }
        if !any {
            let msg = if scope == Scope::Objects && self.no_catalog && q.is_empty() {
                t!("pal.no_catalog").into_owned()
            } else if q.is_empty() {
                t!("pal.empty_scope").into_owned()
            } else {
                t!("pal.no_match", q = q.to_string()).into_owned()
            };
            list = list.child(
                div()
                    .min_h(px(100.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(S6))
                    .text_size(px(TX_BASE))
                    .text_color(t.tx3)
                    .text_center()
                    .child(msg),
            );
        }
        list
    }

    /// One result row: icon or engine badge, label, badges, detail and keys.
    fn palette_item_row(
        &self,
        ri: usize,
        item: &PalItem,
        label_hits: &[usize],
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        let it = item;
        let on = ri == self.sel;
        let icon: AnyElement = match it.badge {
            Some((kind, maria)) => {
                let (label, color) = crate::shell::theme::db_badge(kind, maria, cx);
                let (bg, fg) = crate::shell::theme::badge_colors(color, cx);
                div()
                    .w(px(20.))
                    .h(px(16.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(bg)
                    .text_color(fg)
                    .text_size(px(9.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .font_family(mono.clone())
                    .child(label)
                    .into_any_element()
            }
            None => crate::shell::icons::icon(&it.icon)
                .size(px(14.))
                .text_color(t.tx3)
                .into_any_element(),
        };
        h_flex()
            .id(("pal-item", ri))
            .h(px(H_ROW + S1))
            .px(px(S4))
            .gap(px(S4))
            .items_center()
            .rounded(px(R_MD))
            .cursor_pointer()
            .text_size(px(TX_BASE))
            .text_color(t.tx)
            .when(on, |r| r.bg(t.acc.opacity(0.15)))
            .child(
                div()
                    .w(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(marked(&it.label, label_hits, t)),
            )
            .children(it.env.filter(|e| *e == Env::Prod).map(|e| {
                let (bg, fg) = crate::shell::theme::env_colors(e, cx);
                div()
                    .flex_none()
                    .px(px(5.))
                    .h(px(15.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .bg(bg)
                    .text_color(fg)
                    .text_size(px(9.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(e.badge())
            }))
            .children(it.hue.map(|h| {
                match it.space_icon.clone() {
                    Some(i) => Icon::new(i)
                        .size(px(12.))
                        .text_color(crate::shell::style::tint_color(h, cx))
                        .into_any_element(),
                    None => div()
                        .flex_none()
                        .size(px(7.))
                        .rounded_full()
                        .bg(crate::shell::style::tint_color(h, cx))
                        .into_any_element(),
                }
            }))
            .child(
                div()
                    .flex_none()
                    .max_w(px(220.))
                    .truncate()
                    .text_size(px(TX_XS))
                    .text_color(t.tx3)
                    .child(it.detail.clone()),
            )
            .children((!it.keys.is_empty()).then(|| {
                div()
                    .flex_none()
                    .font_family(mono.clone())
                    .text_size(px(TX_XS))
                    .text_color(t.tx3)
                    .child(it.keys.clone())
            }))
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.sel != ri {
                    this.sel = ri;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sel = ri;
                this.pick(cx);
            }))
    }
}
