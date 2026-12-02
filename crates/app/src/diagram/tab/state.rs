use super::*;

impl QueryTab {
    /// Scope on screen (the view's), else the saved one.
    pub fn diagram_scope(&self, cx: &App) -> Scope {
        match &self.dgm.view {
            Some(v) => v.read(cx).scope().clone(),
            None => self.dgm.state.scope.clone(),
        }
    }

    /// Scope and hidden tables as they are now (what `spaces.json` stores).
    pub fn diagram_state_now(&self, cx: &App) -> DiagramState {
        match &self.dgm.view {
            Some(v) => {
                let v = v.read(cx);
                DiagramState {
                    scope: v.scope().clone(),
                    hidden: v.hidden_tables(),
                    density: v.density(),
                    collapsed: v.collapsed_cards(),
                    edge_style: v.edge_style(),
                    hide_inferred: !v.show_inferred(),
                    color_groups: v.color_groups(),
                }
            }
            None => self.dgm.state.clone(),
        }
    }

    /// Old versions read a centred tab as "relations of one table".
    pub fn diagram_legacy_tables(&self, cx: &App) -> Option<Vec<String>> {
        match self.diagram_scope(cx) {
            Scope::Centre { table, .. } => Some(vec![bare(&table).to_string()]),
            _ => None,
        }
    }

    pub fn diagram_title(&self, cx: &App) -> String {
        match self.diagram_scope(cx) {
            Scope::Centre { table, .. } => {
                t!("diagram.relations_title", table = bare(&table).to_string()).into_owned()
            }
            Scope::Tables(_) => t!("erv3.query_title").into_owned(),
            Scope::All => t!(
                "diagram.title",
                schema = self
                    .diagram
                    .as_ref()
                    .map(|d| d.1.clone())
                    .unwrap_or_default()
            )
            .into_owned(),
        }
    }

    /// "whole schema · 12 tables" / "centred on orders · 4 tables" / "tables of this query · 3 tables".
    pub fn diagram_scope_text(&self, cx: &App) -> String {
        let n = self
            .dgm
            .view
            .as_ref()
            .map(|v| v.read(cx).visible_count())
            .unwrap_or(0);
        let what = match self.diagram_scope(cx) {
            Scope::All => t!("erv3.scope_all").into_owned(),
            Scope::Centre { table, .. } => {
                t!("erv3.scope_centre", table = bare(&table).to_string()).into_owned()
            }
            Scope::Tables(_) => t!("erv3.scope_tables").into_owned(),
        };
        t!("erv3.scope_n", scope = what, n = n.to_string()).into_owned()
    }

    /// Depth of a centred diagram.
    pub fn diagram_depth(&self, cx: &App) -> Option<Depth> {
        match self.diagram_scope(cx) {
            Scope::Centre { depth, .. } => Some(depth),
            _ => None,
        }
    }

    /// (tables on the canvas, foreign keys between them).
    pub fn diagram_counts(&self, cx: &App) -> Option<(usize, usize)> {
        let v = self.dgm.view.as_ref()?.read(cx);
        Some((v.visible_count(), v.visible_relation_count()))
    }

    pub fn diagram_zoom_pct(&self, cx: &App) -> Option<i32> {
        self.dgm
            .view
            .as_ref()
            .map(|v| (v.read(cx).zoom() * 100.0).round() as i32)
    }

    /// The driver can produce CREATE TABLE text.
    pub fn diagram_supports_ddl(&self) -> bool {
        use locus_core::connection::db::Driver as _;
        self.dgm
            .driver
            .as_ref()
            .and_then(|d| d.catalog())
            .is_some_and(|c| c.supported_kinds().contains(&DbObjectKind::Table))
    }

    pub(super) fn quote(&self, s: &str) -> String {
        self.dgm.driver.as_deref().map_or_else(
            || format!("\"{}\"", s.replace('"', "\"\"")),
            |driver| locus_core::connection::db::Driver::quote_identifier(driver, s),
        )
    }

    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(TabEvent::Changed);
        cx.emit(TabEvent::DiagramChanged);
        cx.notify();
    }
}
