//! Sidebar tab list grouped by connection: one foldable header per connection
//! (its colour, name, tab count and a "new query here" button), its tabs below.
use super::*;

/// Colour dot in a group header and the line that runs down from it.
const GROUP_DOT: f32 = 8.0;
const GROUP_LINE: f32 = 2.0;
/// How far the tabs of a group are set in: their icons stand under the name in the header.
const GROUP_INDENT: f32 = GROUP_DOT + scale::S4;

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

/// The red "PROD" tag of a sidebar row.
pub(crate) fn prod_tag(cx: &App) -> impl IntoElement {
    let env = locus_core::connection::store::Env::Prod;
    let (bg, fg) = crate::shell::theme::env_colors(env, cx);
    div()
        .id("tab-prod")
        .flex_none()
        .px(px(scale::S3))
        .rounded(px(4.))
        .bg(bg)
        .text_color(fg)
        .text_size(scale::text_rem(scale::TX_TINY))
        .font_weight(FontWeight::SEMIBOLD)
        .child(env.badge())
        .test_support()
}

impl Locus {
    /// Are there tabs of two or more connections to tell apart?
    pub(crate) fn tabs_of_many_conns(&self, cx: &App) -> bool {
        let tabs = self.space().tabs.iter().map(|t| t.read(cx));
        let mut conns = tabs
            .filter(|t| !t.pinned)
            .filter_map(|t| t.conn_id.as_ref());
        conns.next().is_some_and(|first| conns.any(|c| c != first))
    }

    /// Whether the tab list has connection headers: with one connection they would only
    /// repeat its name.
    pub(crate) fn tabs_grouped(&self, cx: &App) -> bool {
        self.tabs_by_conn && self.tabs_of_many_conns(cx)
    }

    /// The connection a split group is listed under: that of its first tab in list order.
    pub(crate) fn split_conn(&self, panes: &[String], cx: &App) -> Option<String> {
        let mut tabs = self.space().tabs.iter().map(|t| t.read(cx));
        tabs.find(|t| panes.contains(&t.id))?.conn_id.clone()
    }

    /// The tabs of the active Space from top to bottom as the sidebar lists them, each with its
    /// connection group (`None` = in none: pinned, or no headers are shown). The panes of a split
    /// group stand together at the place of its first tab. Whatever means "next" or "below"
    /// uses this order, not the stored one.
    pub(crate) fn listed_tabs(&self, cx: &App) -> Vec<(Option<String>, Entity<QueryTab>)> {
        let s = self.space();
        let (pinned, rest): (Vec<_>, Vec<_>) =
            s.ordered(cx).into_iter().partition(|t| t.read(cx).pinned);
        let mut rows: Vec<(String, Vec<Entity<QueryTab>>)> = Vec::new();
        let mut done: Vec<&str> = Vec::new();
        for tab in rest {
            let key = tab.read(cx).conn_id.clone().unwrap_or_default();
            let Some(g) = s.groups.group_of(&tab.read(cx).id) else {
                rows.push((key, vec![tab]));
                continue;
            };
            if !done.contains(&g.id.as_str()) {
                done.push(&g.id);
                rows.push((key, g.panes.iter().filter_map(|p| s.tab(p, cx)).collect()));
            }
        }
        let mut out: Vec<_> = pinned.into_iter().map(|t| (None, t)).collect();
        if !self.tabs_grouped(cx) {
            out.extend(rows.into_iter().flat_map(|(_, v)| v).map(|t| (None, t)));
            return out;
        }
        let keys: Vec<String> = rows.iter().map(|(k, _)| k.clone()).collect();
        for key in group_order(&keys, &s.connections) {
            for (_, tabs) in rows.iter().filter(|(k, _)| *k == key) {
                out.extend(tabs.iter().map(|t| (Some(key.clone()), t.clone())));
            }
        }
        out
    }

    /// The tab in front of the active Space and its connection group.
    pub(crate) fn front_tab(&self, cx: &App) -> (String, Option<String>) {
        let id = self.space().focused_tab_id();
        let group = self
            .listed_tabs(cx)
            .into_iter()
            .find(|(_, t)| t.read(cx).id == id)
            .and_then(|(g, _)| g);
        (id, group)
    }

    /// Opens the folded group of a tab that has just come to the front, however it got there
    /// (a table opened from the schema, the palette, another connection picked, ...). Folding
    /// the group of the tab already in front stays possible.
    pub(crate) fn unfold_new_front_tab(&mut self, cx: &mut Context<Self>) {
        let front = self.front_tab(cx);
        if self.space().seen_front.as_ref() == Some(&front) {
            return;
        }
        if let Some(g) = &front.1
            && self.folded_tab_groups.remove(g)
        {
            self.schedule_save(cx);
        }
        self.space_mut().seen_front = Some(front);
    }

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

    /// Colour of connection group `key`, grey for tabs without a connection.
    fn tab_group_color(&self, key: &str, cx: &App) -> Hsla {
        match self.conns.iter().find(|c| c.id == key) {
            Some(c) => self.conn_color(&c.id, cx),
            None => crate::shell::theme::tokens(cx).tx5,
        }
    }

    /// The rows of an open connection group: set in so that their icons stand under the name
    /// in the header, with a line down from the header's dot.
    pub(crate) fn render_tab_group_rows(
        &self,
        ix: usize,
        key: &str,
        rows: Vec<AnyElement>,
        cx: &App,
    ) -> Div {
        v_flex()
            .flex_none()
            .relative()
            .pl(px(GROUP_INDENT))
            .children(rows)
            .child(
                div()
                    .id(("tab-group-line", ix))
                    .test_support()
                    .absolute()
                    .left(px(scale::S4 + (GROUP_DOT - GROUP_LINE) / 2.))
                    .top_0()
                    .bottom(px(scale::S2))
                    .w(px(GROUP_LINE))
                    .rounded(px(GROUP_LINE / 2.))
                    .bg(self.tab_group_color(key, cx).opacity(0.55)),
            )
    }

    /// Header of one connection group: colour dot, name, tab count, chevron and,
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
        let dot = self.tab_group_color(key, cx);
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
            .pl(px(scale::S4))
            .pr(px(scale::S2))
            .gap(px(scale::S4))
            .items_center()
            .rounded(px(scale::R_SM))
            .text_size(scale::text_rem(scale::TX_SM))
            .text_color(if front { t.tx1 } else { t.tx3 })
            .cursor_pointer()
            .hover(|st| st.bg(t.hv).text_color(t.tx))
            .child(
                div()
                    .id(("tab-group-dot", ix))
                    .test_support()
                    .flex_none()
                    .size(px(GROUP_DOT))
                    .rounded_full()
                    .bg(dot),
            )
            .child(
                div()
                    .id(("tab-group-name", ix))
                    .test_support()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .when(prod, |h| h.child(prod_tag(cx)))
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
            .child(
                // As wide as the close button of a tab, so the two stand in one column.
                h_flex()
                    .id(("tab-group-chevron", ix))
                    .test_support()
                    .flex_none()
                    .w(px(scale::H_COMPACT))
                    .justify_center()
                    .child(
                        crate::shell::icons::icon(if folded {
                            "chevron-right"
                        } else {
                            "caret-down"
                        })
                        .size(px(10.)),
                    ),
            )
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
