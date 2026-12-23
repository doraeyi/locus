//! More than one window. Every window is its own `Locus`: its own Spaces, tabs, connection
//! list (per Space), sidebar, panes, connection pool and Production locks. What the app has
//! only once is shared: the settings, the query history, the saved queries, the update check,
//! the MCP server and the data files.
//!
//! - **Spaces file.** `spaces.json` is the state of one window, the *persistent* one: the first
//!   window. The others are session windows (their tabs are not restored on the next start).
//!   When the persistent window is closed, the oldest window left takes over, so the file
//!   always follows a window that is still open.
//! - **Front window.** Things that must happen once, not once per window (an MCP confirm
//!   dialog, an MCP history entry, the toast host), go to the window used last.
//! - **Connections.** `connections.json` is shared; a window picks up another window's
//!   changes when it is activated (`Locus::reload_conns`).
use super::*;

/// App-wide state shared by every window (a global).
pub(crate) struct Shared {
    pub history: Entity<crate::history::History>,
    pub saved: Entity<crate::saved::SavedLib>,
    windows: Vec<Win>,
    /// The window used last.
    front: Option<EntityId>,
}

impl Global for Shared {}

struct Win {
    locus: WeakEntity<Locus>,
    handle: AnyWindowHandle,
}

impl Shared {
    /// The shared stores: created by the first window, handed to the others.
    pub(crate) fn stores(
        persist: bool,
        cx: &mut App,
    ) -> (
        Entity<crate::history::History>,
        Entity<crate::saved::SavedLib>,
    ) {
        if let Some(s) = cx.try_global::<Shared>() {
            return (s.history.clone(), s.saved.clone());
        }
        let history = cx.new(|_| crate::history::History::new(persist));
        let saved = cx.new(|_| crate::saved::SavedLib::new(persist));
        cx.set_global(Shared {
            history: history.clone(),
            saved: saved.clone(),
            windows: Vec::new(),
            front: None,
        });
        (history, saved)
    }

    fn alive(&mut self) -> Vec<(Entity<Locus>, AnyWindowHandle)> {
        self.windows.retain(|w| w.locus.upgrade().is_some());
        self.windows
            .iter()
            .filter_map(|w| Some((w.locus.upgrade()?, w.handle)))
            .collect()
    }
}

fn shared(cx: &mut App) -> Option<&mut Shared> {
    cx.has_global::<Shared>().then(|| cx.global_mut::<Shared>())
}

/// Windows that are open (not counting one that is being built).
pub(crate) fn count(cx: &mut App) -> usize {
    shared(cx).map(|s| s.alive().len()).unwrap_or(0)
}

/// Adds a window; it is the front one.
pub(crate) fn register(me: &Entity<Locus>, handle: AnyWindowHandle, cx: &mut App) {
    let s = cx.global_mut::<Shared>();
    s.windows.push(Win {
        locus: me.downgrade(),
        handle,
    });
    s.front = Some(me.entity_id());
}

pub(crate) fn set_front(id: EntityId, cx: &mut App) {
    if let Some(s) = shared(cx) {
        s.front = Some(id);
    }
}

/// Whether window `id` is the one used last (the oldest one when that window is gone).
pub(crate) fn is_front(id: EntityId, cx: &mut App) -> bool {
    let Some(s) = shared(cx) else {
        return true;
    };
    let alive = s.alive();
    match s.front {
        Some(f) if alive.iter().any(|(l, _)| l.entity_id() == f) => f == id,
        _ => alive.first().is_none_or(|(l, _)| l.entity_id() == id),
    }
}

/// Every other open window.
pub(crate) fn others(me: EntityId, cx: &mut App) -> Vec<(Entity<Locus>, AnyWindowHandle)> {
    shared(cx)
        .map(|s| {
            s.alive()
                .into_iter()
                .filter(|(l, _)| l.entity_id() != me)
                .collect()
        })
        .unwrap_or_default()
}

/// A window went away: the oldest one left takes over `spaces.json` (if this one had it) and
/// the toasts.
fn released(had_spaces_file: bool, cx: &mut App) {
    let Some(s) = shared(cx) else {
        return;
    };
    // A pop-out viewer never takes spaces.json: its single tab is not the workspace.
    let alive = s.alive();
    let Some((next, _)) = alive
        .iter()
        .find(|(l, _)| !l.read(cx).viewer)
        .or(alive.first())
        .cloned()
    else {
        return;
    };
    next.update(cx, |l, cx| {
        if had_spaces_file && !l.viewer {
            l.persist_spaces = true;
            l.schedule_save(cx);
        }
        toast::use_host(&l.toasts, cx);
    });
}

/// How a window starts.
pub(crate) enum Start {
    /// The first window: restore `spaces.json` (or the first-run Space with this SQL).
    Restore(String),
    /// A further window: exactly these Spaces, with the connection list of the window it came from.
    Seed(Box<SpacesFile>, Vec<SavedConnection>),
    /// A pop-out window: one table view or diagram, no sidebar (see `Locus::viewer`).
    Viewer(Box<SpacesFile>, Vec<SavedConnection>),
}

impl Locus {
    /// The Spaces of a new window: one Space like the active one (name, look, connections,
    /// folder, sidebar), holding `tab` or a blank query on the active connection.
    fn window_file(&self, tab: Option<TabData>, viewer: bool, cx: &App) -> SpacesFile {
        let s = self.space();
        let tab = tab.unwrap_or_else(|| {
            let conn = self
                .active_tab(cx)
                .read(cx)
                .conn_id
                .clone()
                .or_else(|| s.connections.first().cloned());
            self.blank_tab(conn, cx)
        });
        let mut connections = if viewer {
            Vec::new()
        } else {
            s.connections.clone()
        };
        if let Some(c) = &tab.conn_id
            && !connections.contains(c)
        {
            connections.push(c.clone());
        }
        let mut file = self.snapshot(cx);
        file.spaces = vec![SpaceData {
            id: locus_core::connection::store::new_id(),
            name: s.name.clone(),
            color: s.color,
            icon: s.icon.clone(),
            custom_hue: Some(s.theme.primary().h),
            theme: Some(s.theme.clone()),
            connections,
            tabs: vec![tab],
            active_tab: None,
            layout: None,
            focused_pane: 0,
            view: s.view,
            folder: s.folder.clone(),
            groups: Default::default(),
        }];
        file.active_space = 0;
        if viewer {
            file.sidebar = SidebarMode::Hidden;
            file.right_panel = None;
        }
        file
    }

    /// Opens another window, a little down and to the right of this one.
    fn open_window_with(&self, file: SpacesFile, viewer: bool, window: &Window, cx: &mut App) {
        let store = self.store.clone();
        let rt = self.pool.rt().clone();
        let conns = self.conns.clone();
        // Maximised: the size it would have restored to.
        let mut b = match window.window_bounds() {
            WindowBounds::Windowed(b)
            | WindowBounds::Maximized(b)
            | WindowBounds::Fullscreen(b) => b,
        };
        b.origin += point(px(28.), px(28.));
        let mut opts = TitleBar::window_options();
        opts.window_bounds = Some(WindowBounds::Windowed(b));
        opts.window_min_size = Some(size(px(720.), px(480.)));
        if let Some(tb) = &mut opts.titlebar {
            tb.title = Some(t!("app.title").to_string().into());
        }
        let result = gpui_kit::open_window(opts, cx, move |window, cx| {
            apply_theme(window, cx);
            let file = Box::new(file);
            let start = if viewer {
                Start::Viewer(file, conns)
            } else {
                Start::Seed(file, conns)
            };
            cx.new(|cx| Locus::build(store, rt, start, window, cx))
        });
        if let Err(e) = result {
            log::warn!("new window could not be opened: {e}");
            toast::show(
                t!("shell.window_failed", msg = e.to_string()).to_string(),
                cx,
            );
        }
    }

    /// Ctrl+Shift+N: an empty window of its own.
    pub(crate) fn new_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let file = self.window_file(None, false, cx);
        self.open_window_with(file, false, window, cx);
    }

    /// Whether a tab can leave for another window: a running query or an open transaction
    /// belongs to this window's connection.
    pub(crate) fn can_move_to_window(&self, id: &str, cx: &App) -> bool {
        self.space().tab(id, cx).is_some_and(|t| {
            let t = t.read(cx);
            !t.busy(cx) && !t.tx.needs_prompt()
        })
    }

    /// "Move to new window": the tab (text, file, connection, page, diagram or table view; not
    /// its result rows) opens in a new window and closes here.
    pub(crate) fn move_tab_to_new_window(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_move_to_window(id, cx) {
            toast::show(t!("shell.move_window_busy").to_string(), cx);
            return;
        }
        let Some(tab) = self.space().tab(id, cx) else {
            return;
        };
        let mut data = tab.read(cx).data(cx);
        data.pinned = false;
        // A table view or a diagram opens as a pop-out viewer, the rest as a window of its own.
        let viewer = Self::poppable(&data);
        let file = self.window_file(Some(data), viewer, cx);
        self.open_window_with(file, viewer, window, cx);
        self.close_tab_now(id, window, cx);
    }

    /// A table view or a relationship diagram: what a pop-out viewer shows.
    pub(crate) fn poppable(data: &TabData) -> bool {
        data.table_view.is_some() || data.diagram.is_some()
    }

    /// The pop-out button of the tab in front: its table view or diagram moves to a viewer window.
    pub(crate) fn pop_out_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.active_tab(cx).read(cx).id.clone();
        self.move_tab_to_new_window(&id, window, cx);
    }

    /// "Open in new window" on a table in the schema tree: its table view alone in a viewer
    /// window (the table view runs when the window first shows it).
    pub(crate) fn open_table_window(
        &mut self,
        conn_id: String,
        schema: String,
        table: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut data = self.blank_tab(Some(conn_id), cx);
        data.table_view = Some(locus_core::query::table_view::TableView::new(schema, table));
        let file = self.window_file(Some(data), true, cx);
        self.open_window_with(file, true, window, cx);
    }

    /// "Show relations in new window": the diagram centred on a table, alone in a viewer window.
    pub(crate) fn open_relations_window(
        &mut self,
        conn_id: String,
        schema: String,
        table: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let scope = er_diagram::Scope::Centre {
            table: format!("{schema}.{table}"),
            depth: er_diagram::Depth::Hops(1),
        };
        let data = self.diagram_tab_data(conn_id, schema, scope, cx);
        let file = self.window_file(Some(data), true, cx);
        self.open_window_with(file, true, window, cx);
    }

    /// A viewer window shows one tab; once there are more (new query, a link followed from
    /// the table view) it becomes a normal window with its sidebar.
    pub(crate) fn leave_viewer_if_crowded(&mut self, cx: &mut Context<Self>) {
        if !self.viewer || self.spaces[0].tabs.len() < 2 {
            return;
        }
        self.viewer = false;
        self.sidebar = SidebarMode::Full;
        // Nobody writes spaces.json: this window is a workspace now.
        let me = cx.entity_id();
        if others(me, cx).iter().all(|(l, _)| l.read(cx).viewer) {
            self.persist_spaces = true;
        }
        self.schedule_save(cx);
    }

    /// Whether the header of `tab` offers "Open in new window": a table view or a diagram
    /// that is not already in a pop-out window.
    pub(crate) fn can_pop_out(&self, tab: &Entity<QueryTab>, cx: &App) -> bool {
        let t = tab.read(cx);
        !self.viewer && (t.table_mode.is_some() || t.diagram.is_some())
    }

    /// The header button that moves the table view / diagram in front to its own window.
    pub(crate) fn pop_out_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        btn::icon("pop-out", crate::shell::icons::icon("external-link"))
            .tooltip(t!("shell.pop_out").into_owned())
            .on_click(cx.listener(|this, _, window, cx| this.pop_out_active(window, cx)))
    }

    /// Whether this window writes `spaces.json`.
    pub(crate) fn saves_spaces(&self) -> bool {
        self.persist_spaces && self.store.persists()
    }

    /// Picks up connections another window saved or deleted (activation).
    pub(crate) fn reload_conns(&mut self, cx: &mut Context<Self>) {
        if !self.store.persists() {
            return;
        }
        let list = self.store.load();
        let same = list.len() == self.conns.len()
            && list
                .iter()
                .zip(&self.conns)
                .all(|(a, b)| serde_json::to_value(a).ok() == serde_json::to_value(b).ok());
        if same {
            return;
        }
        let gone: Vec<String> = self
            .conns
            .iter()
            .filter(|c| !list.iter().any(|x| x.id == c.id))
            .map(|c| c.id.clone())
            .collect();
        let changed: Vec<String> = list
            .iter()
            .filter(|c| {
                self.conns.iter().any(|x| {
                    x.id == c.id && serde_json::to_value(x).ok() != serde_json::to_value(*c).ok()
                })
            })
            .map(|c| c.id.clone())
            .collect();
        self.conns = list;
        self.init_prod_locks();
        self.sync_mcp_conns(cx);
        for id in gone.iter().chain(&changed) {
            self.pool
                .retire_with_reason(id, "changed in another window");
            self.prod_conn_closed(id, cx);
        }
        for s in &mut self.spaces {
            s.connections.retain(|c| !gone.contains(c));
        }
        for t in self
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .cloned()
            .collect::<Vec<_>>()
        {
            t.update(cx, |t, cx| {
                if t.conn_id.as_ref().is_some_and(|c| gone.contains(c)) {
                    t.conn_id = None;
                    cx.notify();
                }
            });
        }
        for i in 0..self.spaces.len() {
            self.sync_space_conns(i, cx);
        }
        self.schedule_save(cx);
        cx.notify();
    }

    /// Makes this entity one window of the app: listed, front when used, and the oldest
    /// window left takes over what it held once it is gone. Called at the end of `build`.
    pub(crate) fn join_windows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.entity();
        let id = me.entity_id();
        register(&me, window.window_handle(), cx);
        cx.on_release(|this, cx| released(this.persist_spaces, cx))
            .detach();
        self._subs.push(
            cx.observe_window_activation(window, move |this, window, cx| {
                if window.is_window_active() {
                    // "Transparency effects" may have been switched in Windows meanwhile.
                    if crate::shell::style::material_changed(cx) {
                        apply_theme(window, cx);
                    }
                    set_front(id, cx);
                    toast::use_host(&this.toasts, cx);
                    this.reload_conns(cx);
                }
            }),
        );
        // Settings saved in one window: theme, fonts and motion in all of them.
        self._subs
            .push(cx.observe_global_in::<crate::settings::AppSettings>(
                window,
                |this, window, cx| {
                    this.reduce_motion = crate::settings::get(cx).reduce_motion;
                    apply_theme(window, cx);
                    this.refresh_grids(cx);
                    cx.notify();
                },
            ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::ui_tests::{in_window, locus, sqlite};
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestQueryExt as _;
    use locus_core::connection::store::Env;
    // `super::*` brings GPUI's `test` macro; plain `#[test]` must stay Rust's.
    use std::prelude::v1::test;

    fn window_count(cx: &mut TestAppContext) -> usize {
        cx.update(|cx| cx.windows().len())
    }

    /// The `Locus` of the window opened by "New window" (the only other one).
    fn other_of(cx: &mut TestAppContext, me: &Entity<Locus>) -> (Entity<Locus>, AnyWindowHandle) {
        cx.update(|cx| others(me.entity_id(), cx))
            .into_iter()
            .next()
            .expect("a second window")
    }

    #[gpui_kit::test]
    fn new_window_is_a_second_independent_window(cx: &mut TestAppContext) {
        let (h, a) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        assert_eq!(window_count(cx), 1);
        assert!(a.read_with(cx, |l, _| l.persist_spaces));

        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| l.new_window(window, cx))
        });
        cx.run_until_parked();
        assert_eq!(window_count(cx), 2);
        let (b, bh) = other_of(cx, &a);

        // Only the first window writes spaces.json.
        assert!(!b.read_with(cx, |l, _| l.persist_spaces));
        // Its own Space with one blank query; the first window is untouched.
        assert_eq!(
            b.read_with(cx, |l, cx| (
                l.spaces.len(),
                l.space().tabs.len(),
                l.active_tab(cx).read(cx).data(cx).sql
            )),
            (1, 1, String::new())
        );
        assert_eq!(
            a.read_with(cx, |l, _| (l.spaces.len(), l.space().tabs.len())),
            (1, 1)
        );

        // Tabs opened in one window do not show up in the other.
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| l.new_tab(window, cx))
        });
        assert_eq!(a.read_with(cx, |l, _| l.space().tabs.len()), 2);
        assert_eq!(b.read_with(cx, |l, _| l.space().tabs.len()), 1);
        in_window(cx, bh, |window, cx| {
            b.update(cx, |l, cx| l.new_tab(window, cx))
        });
        in_window(cx, bh, |window, cx| {
            b.update(cx, |l, cx| l.new_tab(window, cx))
        });
        assert_eq!(a.read_with(cx, |l, _| l.space().tabs.len()), 2);
        assert_eq!(b.read_with(cx, |l, _| l.space().tabs.len()), 3);

        // History and saved queries are one store for the app.
        assert_eq!(
            a.read_with(cx, |l, _| l.history.entity_id()),
            b.read_with(cx, |l, _| l.history.entity_id())
        );
        assert_eq!(
            a.read_with(cx, |l, _| l.saved.entity_id()),
            b.read_with(cx, |l, _| l.saved.entity_id())
        );

        // Closing the first window hands spaces.json to the one left.
        in_window(cx, h, |window, _| window.remove_window());
        // (the test holds the entity too; the window is gone once that goes)
        drop(a);
        cx.run_until_parked();
        assert_eq!(window_count(cx), 1);
        assert!(b.read_with(cx, |l, _| l.persist_spaces));
    }

    #[gpui_kit::test]
    fn move_tab_opens_it_in_a_new_window(cx: &mut TestAppContext) {
        let (h, a) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| {
                let mut data = l.blank_tab(Some("d1".into()), cx);
                data.sql = "SELECT 42;".into();
                let tab = l.make_tab(&data, window, cx);
                l.space_mut().add_tab(tab, cx);
                l.new_tab(window, cx);
            })
        });
        let (id, before) = a.read_with(cx, |l, cx| {
            let t = l
                .space()
                .tabs
                .iter()
                .find(|t| t.read(cx).data(cx).sql == "SELECT 42;")
                .expect("tab");
            (t.read(cx).id.clone(), l.space().tabs.len())
        });
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| l.move_tab_to_new_window(&id, window, cx))
        });
        cx.run_until_parked();
        assert_eq!(window_count(cx), 2);
        // Gone here, there in the new window, with its text and connection.
        assert_eq!(a.read_with(cx, |l, _| l.space().tabs.len()), before - 1);
        let (b, _) = other_of(cx, &a);
        let (sql, conn) = b.read_with(cx, |l, cx| {
            let t = l.active_tab(cx);
            let t = t.read(cx);
            (t.data(cx).sql, t.conn_id.clone())
        });
        assert_eq!((sql.as_str(), conn.as_deref()), ("SELECT 42;", Some("d1")));
        assert_eq!(b.read_with(cx, |l, _| l.space().tabs.len()), 1);
    }

    #[gpui_kit::test]
    fn new_window_space_keeps_the_connection_list(cx: &mut TestAppContext) {
        let (_, a) = locus(
            cx,
            1300.,
            vec![
                sqlite("d1", "demo", Env::Dev),
                sqlite("d2", "two", Env::Dev),
            ],
            &["d1", "d2"],
            Some("d1"),
        );
        let file = a.read_with(cx, |l, cx| l.window_file(None, false, cx));
        assert_eq!(file.spaces.len(), 1);
        assert_eq!(file.spaces[0].connections, ["d1", "d2"]);
        assert_eq!(file.spaces[0].tabs.len(), 1);
        assert_eq!(file.spaces[0].tabs[0].conn_id.as_deref(), Some("d1"));
    }

    // ---- pop-out viewer windows ------------------------------------------------------

    use crate::shell::ui_inspect::{assert_clean, assert_v_centers_aligned, bounds, dump_to_file};

    fn has(w: &Window, id: &str) -> bool {
        w.elements()
            .iter()
            .any(|e| e.path().last().is_some_and(|p| p.to_string() == id))
    }

    fn frames(cx: &mut TestAppContext, h: AnyWindowHandle) {
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
    }

    /// The table view's header has a pop-out button in line with the other header tools;
    /// pressing it moves the table to a window of its own and leaves the first one intact.
    #[gpui_kit::test]
    fn ui_inspect_table_header_pop_out_button_opens_a_viewer(cx: &mut TestAppContext) {
        // A table view or diagram shown for the first time connects (a driver thread).
        cx.executor().allow_parking();
        let (h, a) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| {
                l.add_table_view("d1".into(), "main".into(), "users".into(), window, cx);
            })
        });
        frames(cx, h);
        in_window(cx, h, |w, _| {
            dump_to_file(w, "table-header-pop-out");
            let pop = bounds(w, "pop-out");
            let refresh = bounds(w, "table-refresh");
            assert_v_centers_aligned(&[("pop-out", pop), ("table-refresh", refresh)], 0.5);
            assert_eq!(
                f32::from(pop.size.width),
                crate::shell::scale::H_CONTROL,
                "{pop:?}"
            );
            assert_clean(w, "table header with pop-out");
        });
        let tabs = a.read_with(cx, |l, _| l.space().tabs.len());
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| l.pop_out_active(window, cx))
        });
        cx.run_until_parked();
        assert_eq!(window_count(cx), 2);
        assert_eq!(a.read_with(cx, |l, _| l.space().tabs.len()), tabs - 1);
        let (b, _) = other_of(cx, &a);
        assert!(b.read_with(cx, |l, cx| l.viewer
            && l.active_tab(cx).read(cx).table_mode.is_some()));
    }

    /// A viewer shows the table and its own header only: no sidebar, rail, right panel,
    /// sidebar toggle or pop-out button. It never writes spaces.json.
    #[gpui_kit::test]
    fn ui_inspect_viewer_window_has_no_sidebar_or_rail(cx: &mut TestAppContext) {
        // A table view or diagram shown for the first time connects (a driver thread).
        cx.executor().allow_parking();
        let (h, a) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| {
                l.open_table_window("d1".into(), "main".into(), "users".into(), window, cx)
            })
        });
        cx.run_until_parked();
        assert_eq!(window_count(cx), 2);
        let (b, bh) = other_of(cx, &a);
        // Wait deterministically for the background table query to finish before
        // inspecting the idle state, then verify the running (`stop`) state too.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            frames(cx, bh);
            let done = !b.read_with(cx, |l, cx| l.active_tab(cx).read(cx).busy(cx));
            if done || std::time::Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            !b.read_with(cx, |l, cx| l.active_tab(cx).read(cx).busy(cx)),
            "viewer table query did not finish within timeout"
        );
        assert!(b.read_with(cx, |l, _| l.viewer && !l.persist_spaces));
        in_window(cx, bh, |w, _| {
            dump_to_file(w, "viewer-table");
            assert!(has(w, "table-refresh"));
            assert!(!has(w, "stop"));
            assert_clean(w, "viewer window");
            for gone in ["sb-search", "rail", "pop-out", "toggle-sidebar"] {
                assert!(!has(w, gone), "{gone} should not be in a viewer window");
            }
            let pane = bounds(w, "table-pane");
            assert!(
                f32::from(pane.left()) < 24.,
                "the table starts at the window's left padding: {pane:?}"
            );
            assert!(
                f32::from(pane.size.width) > 1200.,
                "the table takes the whole width: {pane:?}"
            );
        });
        // Explicitly verify the running state (`stop` button with centered `Esc` hint).
        cx.update(|cx| {
            let tab = b.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| {
                t.status.update(cx, |s, cx| {
                    s.set_phase(locus_core::query::status::Phase::Running, cx);
                });
            });
            b.update(cx, |_, cx| cx.notify());
        });
        crate::shell::ui_tests::frame(cx, bh);
        in_window(cx, bh, |w, _| {
            assert!(has(w, "stop"));
            assert_clean(w, "viewer window (running)");
        });
        // The first window keeps its own sidebar.
        frames(cx, h);
        in_window(cx, h, |w, _| assert!(has(w, "sb-search") && has(w, "rail")));
    }

    #[gpui_kit::test]
    fn viewer_becomes_a_normal_window_with_a_second_tab(cx: &mut TestAppContext) {
        // A table view or diagram shown for the first time connects (a driver thread).
        cx.executor().allow_parking();
        let (h, a) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| {
                l.open_relations_window("d1".into(), "main".into(), "users".into(), window, cx)
            })
        });
        cx.run_until_parked();
        let (b, bh) = other_of(cx, &a);
        assert!(b.read_with(cx, |l, cx| l.viewer
            && l.active_tab(cx).read(cx).diagram.is_some()));
        in_window(cx, bh, |window, cx| {
            b.update(cx, |l, cx| l.new_tab(window, cx))
        });
        frames(cx, bh);
        assert!(!b.read_with(cx, |l, _| l.viewer));
        in_window(cx, bh, |w, _| {
            assert!(has(w, "sb-search") && has(w, "rail"))
        });
    }

    /// Closing the first window never hands spaces.json to a viewer.
    #[gpui_kit::test]
    fn a_viewer_never_takes_spaces_json(cx: &mut TestAppContext) {
        // A table view or diagram shown for the first time connects (a driver thread).
        cx.executor().allow_parking();
        let (h, a) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| {
                l.open_table_window("d1".into(), "main".into(), "users".into(), window, cx)
            })
        });
        cx.run_until_parked();
        let (b, _) = other_of(cx, &a);
        in_window(cx, h, |window, _| window.remove_window());
        drop(a);
        cx.run_until_parked();
        assert_eq!(window_count(cx), 1);
        assert!(!b.read_with(cx, |l, _| l.persist_spaces));
    }

    /// The diagram header has the pop-out button too, in line with its other tools; the
    /// viewer it opens has no sidebar or rail. (The sweep is not run on diagrams: the zoom
    /// placeholder "—" is 1.5 px off-centre there in the main window too, as before.)
    #[gpui_kit::test]
    fn ui_inspect_diagram_header_pop_out_button_and_viewer_layout(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (h, a) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| {
                l.open_relations("d1".into(), "main".into(), "users".into(), window, cx)
            })
        });
        frames(cx, h);
        in_window(cx, h, |w, _| {
            dump_to_file(w, "diagram-header-pop-out");
            let pop = bounds(w, "pop-out");
            let export = bounds(w, "er-export");
            assert_v_centers_aligned(&[("pop-out", pop), ("er-export", export)], 0.5);
            assert_eq!(f32::from(pop.size.width), crate::shell::scale::H_CONTROL);
        });
        in_window(cx, h, |window, cx| {
            a.update(cx, |l, cx| l.pop_out_active(window, cx))
        });
        cx.run_until_parked();
        let (b, bh) = other_of(cx, &a);
        assert!(b.read_with(cx, |l, cx| l.viewer
            && l.active_tab(cx).read(cx).diagram.is_some()));
        frames(cx, bh);
        in_window(cx, bh, |w, _| {
            dump_to_file(w, "viewer-diagram");
            assert!(!has(w, "pop-out") && !has(w, "rail") && !has(w, "sb-search"));
        });
    }
}
