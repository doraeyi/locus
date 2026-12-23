use super::*;

/// First start (or an older install with only connections.json): everything goes into one default Space.
pub(super) fn first_run_file(conns: &[SavedConnection], initial_sql: &str) -> SpacesFile {
    SpacesFile {
        spaces: vec![SpaceData {
            id: locus_core::connection::store::new_id(),
            name: t!("space.default").into_owned(),
            color: 0,
            icon: None,
            custom_hue: None,
            theme: None,
            connections: conns.iter().map(|c| c.id.clone()).collect(),
            tabs: vec![TabData {
                id: locus_core::connection::store::new_id() + "t",
                title: None,
                conn_id: conns.first().map(|c| c.id.clone()),
                sql: initial_sql.to_string(),
                pinned: false,
                limit: default_limit(),
                path: None,
                modified: false,
                diagram: None,
                diagram_tables: None,
                diagram_state: None,
                page: None,
                obj: None,
                table_view: None,
            }],
            active_tab: None,
            layout: None,
            focused_pane: 0,
            view: SidebarView::Tabs,
            folder: None,
            groups: Default::default(),
        }],
        active_space: 0,
        sidebar: SidebarMode::Full,
        sidebar_width: locus_core::workspace::spaces::default_sidebar_width(),
        right_width: locus_core::workspace::spaces::default_right_width(),
        redis_list_width: locus_core::workspace::spaces::default_redis_list_width(),
        right_panel: None,
        tabs_by_conn: locus_core::workspace::spaces::default_tabs_by_conn(),
        folded_tab_groups: Vec::new(),
        conn_hues: Default::default(),
    }
}
