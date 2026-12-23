//! Sidebar tab list grouped by connection: one foldable header per connection
//! (its colour, name, tab count and a "new query here" button), its tabs below.
use super::*;

/// Order of the connection groups: the Space's connections in their sidebar
/// order, then connections from other Spaces as the tabs meet them, and tabs
/// without a connection (`""`) last.
pub(crate) fn group_order(keys: &[String], space_conns: &[String]) -> Vec<String> {
    let mut out: Vec<String> = space_conns
        .iter()
        .filter(|c| keys.contains(c))
        .cloned()
        .collect();
    for k in keys {
        if !k.is_empty() && !out.contains(k) {
            out.push(k.clone());
        }
    }
    if keys.iter().any(String::is_empty) {
        out.push(String::new());
    }
    out
}

impl Locus {
    pub(crate) fn toggle_tabs_by_conn(&mut self, cx: &mut Context<Self>) {
        self.tabs_by_conn = !self.tabs_by_conn;
        self.schedule_save(cx);
        cx.notify();
    }

    pub(crate) fn toggle_tab_group(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.folded_tab_groups.remove(key) {
            self.folded_tab_groups.insert(key.to_string());
        }
        self.schedule_save(cx);
        cx.notify();
    }

    /// Whether the tabs of group `key` are listed. A search looks into folded groups too.
    pub(crate) fn tab_group_open(&self, key: &str) -> bool {
        !self.tab_search_text.trim().is_empty() || !self.folded_tab_groups.contains(key)
    }

    /// Header of one connection group: chevron, colour dot, name, tab count and,
    /// on hover, "new query here". `key` is the connection id, `""` for no connection.
    pub(crate) fn render_tab_group_head(
        &self,
        ix: usize,
        key: &str,
        n: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let conn = self.conns.iter().find(|c| c.id == key);
        let folded = !self.tab_group_open(key);
        // Folded, the header stands in for the tab in front.
        let front = folded
            && self
                .active_tab(cx)
                .read(cx)
                .conn_id
                .as_deref()
                .unwrap_or_default()
                == key;
        let dot = match conn {
            Some(c) => self.conn_color(&c.id, cx),
            None => t.tx5,
        };
        let name = conn.map_or_else(|| t!("sidebar.no_conn").into_owned(), |c| c.name.clone());
        let prod = conn.is_some_and(|c| c.env == locus_core::connection::store::Env::Prod);
        let group = SharedString::from(format!("tab-group-{ix}"));
        let k = key.to_string();
        h_flex()
            .id(("tab-group", ix))
            .test_support()
            .group(group.clone())
            .flex_none()
            .h(px(scale::H_COMPACT))
            .mt(px(if ix == 0 { 0. } else { scale::S3 }))
            .px(px(scale::S3))
            .gap(px(scale::S3))
            .items_center()
            .rounded(px(scale::R_SM))
            .text_size(scale::text_rem(scale::TX_SM))
            .text_color(if front { t.tx1 } else { t.tx3 })
            .cursor_pointer()
            .hover(|st| st.bg(t.hv).text_color(t.tx))
            .child(
                crate::shell::icons::icon(if folded {
                    "chevron-right"
                } else {
                    "caret-down"
                })
                .size(px(10.)),
            )
            .child(div().flex_none().size(px(8.)).rounded_full().bg(dot))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .when(prod, |h| {
                let env = locus_core::connection::store::Env::Prod;
                let (bg, fg) = crate::shell::theme::env_colors(env, cx);
                h.child(
                    div()
                        .flex_none()
                        .px(px(scale::S3))
                        .rounded(px(4.))
                        .bg(bg)
                        .text_color(fg)
                        .text_size(scale::text_rem(scale::TX_TINY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(env.badge()),
                )
            })
            .child(div().flex_none().text_color(t.tx4).child(n.to_string()))
            .child(div().flex_1())
            .when(conn.is_some(), |h| {
                let c = k.clone();
                h.child(
                    div()
                        .flex_none()
                        .invisible()
                        .group_hover(group.clone(), |s| s.visible())
                        .child(
                            btn::icon(("tab-group-new", ix), crate::shell::icons::icon("plus"))
                                .compact()
                                .tooltip(t!("shell.new_query_here").into_owned())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.new_tab_on(Some(c.clone()), window, cx);
                                })),
                        ),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_tab_group(&k, cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::group_order;

    fn v(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn space_order_first_then_others_then_none() {
        let keys = v(&["b", "", "x", "a", "b"]);
        assert_eq!(
            group_order(&keys, &v(&["a", "b", "c"])),
            v(&["a", "b", "x", ""])
        );
    }

    #[test]
    fn no_tabs_no_groups() {
        assert!(group_order(&[], &v(&["a"])).is_empty());
    }
}
