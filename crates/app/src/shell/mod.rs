//! The main window: title bar, the Space sidebar (connections, vertical tab
//! list, Space switcher) and the work area (one or more split panes, each a
//! query tab with its own editor, results and status bar).

pub(crate) mod dnd;
pub(crate) mod files;
pub(crate) mod glass;
pub(crate) mod groups;
pub(crate) mod header;
pub(crate) mod icons;
mod initial;
pub(crate) mod keymap;
pub(crate) mod layout;
pub(crate) mod motion;
pub(crate) mod pages;
pub(crate) mod persist;
pub(crate) mod rail;
mod render;
pub(crate) mod shortcuts;
pub(crate) mod sidebar;
pub(crate) mod space_ops;
pub(crate) mod space_popover;
pub(crate) mod statusbar;
pub(crate) mod style;
pub(crate) mod tab_groups;
pub(crate) mod tab_list;
pub(crate) mod tab_menu;
pub(crate) mod tabs;
pub(crate) mod theme;
pub(crate) mod titlebar;
#[cfg(test)]
mod toggle_tests;
#[cfg(test)]
pub(crate) mod ui_inspect;
#[cfg(test)]
pub(crate) mod ui_tests;
pub(crate) mod welcome;
pub(crate) mod windows;

// The shell's imports are re-exported: feature modules (`crate::query`,
// `crate::palette`, ...) extend `Locus` with `use crate::shell::*;`.

pub(crate) use crate::connections::form::{ConnForm, ConnFormEvent};
pub(crate) use crate::query::tab::{QueryTab, RunMode, TabEvent};
pub(crate) use crate::ui::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu};
pub(crate) use crate::ui::{btn, seg, toast};
pub(crate) use gpui_kit::component::input::{InputEvent, InputState};
pub(crate) use gpui_kit::component::resizable::{
    ResizableState, h_resizable, resizable_panel, v_resizable,
};
pub(crate) use gpui_kit::component::scroll::ScrollableElement as _;
pub(crate) use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, TitleBar, WindowExt as _,
    h_flex, v_flex,
};
pub(crate) use gpui_kit::prelude::FluentBuilder as _;
pub(crate) use gpui_kit::*;
pub(crate) use locus_core::connection::db::{DbError, ErrorKind};
pub(crate) use locus_core::connection::pool::Pool;
pub(crate) use locus_core::connection::store::{SavedConnection, Store, Tls};
pub(crate) use locus_core::workspace::model::{LayoutData, SplitAxis};
pub(crate) use locus_core::workspace::spaces::{
    RightPanel, SPACE_HUES, SidebarMode, SidebarView, SpaceData, SpacesFile, TabData, default_limit,
};
pub(crate) use locus_settings::Settings;
pub(crate) use rust_i18n::t;
pub(crate) use std::sync::Arc;
pub(crate) use std::time::Duration;

pub(crate) use bartext::{bar_mono, bar_text};
pub(crate) use dnd::DropZone;
pub(crate) use layout::Layout;
pub(crate) use locus_core::workspace::groups::Groups;
pub(crate) use locus_ui::{bartext, scale};
pub(crate) use shortcuts::Shortcut;
pub(crate) use space_popover::SpacePopover;
pub(crate) use style::PopDialog;
pub(crate) use style::apply_theme;
pub(crate) use style::*;
pub(crate) use tab_list::TabDrag;

pub struct Space {
    pub id: String,
    pub name: String,
    pub color: usize,
    pub icon: Option<String>,
    /// Colours, intensity, light / dark (old hue-only Spaces get a one-colour theme on load).
    pub theme: locus_core::workspace::space_theme::SpaceTheme,
    pub connections: Vec<String>,
    pub tabs: Vec<Entity<QueryTab>>,
    pub layout: Layout,
    /// Split groups of this Space; the visible layout is one of them (or a single tab).
    pub groups: Groups,
    pub focused: usize,
    pub view: SidebarView,
    /// Bound folder of .sql files (new files are saved there by default).
    pub folder: Option<String>,
    /// The tab in front, with its connection group, when the sidebar was last drawn.
    pub(crate) seen_front: Option<(String, Option<String>)>,
}

impl Space {
    pub(crate) fn panes(&self) -> Vec<String> {
        let mut v = Vec::new();
        self.layout.leaves(&mut v);
        v
    }

    pub(crate) fn focused_tab_id(&self) -> String {
        let p = self.panes();
        p.get(self.focused)
            .or(p.first())
            .cloned()
            .unwrap_or_default()
    }

    pub(crate) fn tab(&self, id: &str, cx: &App) -> Option<Entity<QueryTab>> {
        self.tabs.iter().find(|t| t.read(cx).id == id).cloned()
    }

    /// Adds a newly opened tab: after the others, or before them when Settings ›
    /// New tab position is Top (pinned tabs still list first, see `ordered`).
    /// Restoring a Space does not come through here, so the saved order is kept.
    pub(crate) fn add_tab(&mut self, tab: Entity<QueryTab>, cx: &App) {
        if crate::settings::get(cx).new_tabs_on_top() {
            self.tabs.insert(0, tab);
        } else {
            self.tabs.push(tab);
        }
    }

    /// Tabs in list order: pinned first, then the rest, each in user order.
    pub(crate) fn ordered(&self, cx: &App) -> Vec<Entity<QueryTab>> {
        let mut v: Vec<_> = self
            .tabs
            .iter()
            .filter(|t| t.read(cx).pinned)
            .cloned()
            .collect();
        v.extend(self.tabs.iter().filter(|t| !t.read(cx).pinned).cloned());
        v
    }

    /// What the tint helpers draw this Space with.
    pub(crate) fn look(&self) -> crate::shell::style::Look {
        crate::shell::style::Look::of(&self.theme)
    }

    /// The Space colour as an accent (dots, icons, active marks): its first colour.
    pub(crate) fn accent(&self, cx: &App) -> Hsla {
        crate::shell::style::tint_color(self.theme.primary(), cx)
    }
}

#[derive(Clone, PartialEq)]
pub(crate) enum Rename {
    Tab(String),
}

pub struct Locus {
    pub(crate) store: Store,
    pub conns: Vec<SavedConnection>,
    pub spaces: Vec<Space>,
    pub active_space: usize,
    pub(crate) sidebar: SidebarMode,
    pub(crate) sidebar_width: f32,
    pub(crate) right_width: f32,
    pub(crate) resizing_right: bool,
    /// The root element's focus: key bindings in `Workspace` need a focused
    /// element inside it, so focus falls back here when the focused one goes away.
    pub(crate) focus: FocusHandle,
    /// Pane and region a dragged tab would land in.
    pub(crate) drop_hint: Option<(String, DropZone)>,
    pub(crate) space_pop: Option<SpacePopover>,
    pub(crate) welcome_url: Entity<InputState>,
    /// Sidebar content animation: sequence (restarts it), slide direction.
    pub(crate) anim_seq: u64,
    pub(crate) slide_dir: f32,
    /// What the side areas show while they slide shut.
    pub(crate) sidebar_shown: SidebarMode,
    pub(crate) right_shown: Option<RightPanel>,
    pub(crate) reduce_motion: bool,
    pub(crate) resizing_sidebar: bool,
    pub pool: Pool,
    pub(crate) close_requested: bool,
    /// Whether this window writes `spaces.json` (see `windows`).
    pub(crate) persist_spaces: bool,
    /// A pop-out window: one table view or diagram, no sidebar, rail or right panel. It turns
    /// into a normal window when a second tab appears (`leave_viewer_if_crowded`).
    pub(crate) viewer: bool,
    pub(crate) form: Option<Entity<ConnForm>>,
    pub(crate) renaming: Option<(Rename, Entity<InputState>, Subscription)>,
    pub(crate) objects: Entity<crate::connections::objects::ObjectTree>,
    pub(crate) history: Entity<crate::history::History>,
    /// The built-in MCP server (`crate::mcp`).
    pub(crate) mcp: Entity<crate::mcp::Mcp>,
    pub(crate) saved: Entity<crate::saved::SavedLib>,
    /// The Git panel: the Space folder's repository (`crate::git`).
    pub(crate) git: Entity<crate::git::GitPanel>,
    /// Tabs most recently shown, newest first (palette "recent").
    pub(crate) recent: Vec<String>,
    /// Catalog cache of autocomplete, shared by all tabs.
    pub(crate) completions: crate::query::completion::Cache,
    pub(crate) save_task: Option<Task<()>>,
    pub(crate) tab_subs: Vec<(String, Subscription)>,
    /// Runs once, right after the first frame (bench mode prints `ready` there).
    pub first_frame: Option<Box<dyn FnOnce(&mut Window, &mut App)>>,
    /// Keeps bench-mode state alive; unused otherwise.
    #[cfg(feature = "dev")]
    pub bench: Option<AnyEntity>,
    // ---- v3 shell state
    /// Sidebar "Connections" section expanded.
    pub(crate) conns_open: bool,
    /// Connection rows expanded to their schema list.
    pub(crate) toasts: Entity<toast::ToastHost>,
    /// Tab filter field (shown while the filter toggle is on) and its text.
    pub(crate) tab_search: Option<(Entity<InputState>, Subscription)>,
    pub(crate) tab_search_text: String,
    /// Sidebar tab list grouped by connection (saved in spaces.json).
    pub(crate) tabs_by_conn: bool,
    /// Folded connection groups of the tab list (connection id, `""` = no connection).
    pub(crate) folded_tab_groups: std::collections::BTreeSet<String>,
    /// Automatic hue (degrees) of the connections without a chosen colour (saved in spaces.json).
    pub(crate) conn_hues: std::collections::BTreeMap<String, f32>,
    /// Right-hand panel next to the panes.
    pub(crate) right_panel: Option<RightPanel>,
    pub(crate) schema_search: Entity<InputState>,
    /// Server version and round-trip time per open connection.
    pub(crate) conn_meta: std::collections::HashMap<String, crate::connections::meta::ConnMeta>,
    /// Production lock state (memory only).
    pub(crate) prod: crate::prod::ProdState,
    /// Last measured width of the card header (`shell/header.rs`,
    /// `diagram/ui.rs`), so its tools can drop labels when it gets narrow.
    pub(crate) card_head_w: std::rc::Rc<std::cell::Cell<f32>>,
    pub(crate) _subs: Vec<Subscription>,
}

/// `LOCUS_KEYLOG=<file>` (dev builds only): appends each keystroke, passwords
/// typed into forms included. Never compiled into a normal build.
#[cfg(feature = "dev")]
fn keylog(k: &gpui::Keystroke) {
    use std::io::Write as _;
    if let Some(f) = locus_settings::env::os_string(&locus_settings::env::KEYLOG)
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(f)
    {
        let _ = writeln!(f, "{:?} key={:?} ch={:?}", k.modifiers, k.key, k.key_char);
    }
}

impl Locus {
    pub fn new(
        store: Store,
        rt: tokio::runtime::Handle,
        initial_sql: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(
            store,
            rt,
            windows::Start::Restore(initial_sql.to_string()),
            window,
            cx,
        )
    }

    /// One window: the first restores `spaces.json`, the others start from the Spaces they are given.
    pub(crate) fn build(
        store: Store,
        rt: tokio::runtime::Handle,
        start: windows::Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let first = windows::count(cx) == 0;
        let viewer = matches!(start, windows::Start::Viewer(..));
        let mut conns = store.load();
        let file = match start {
            windows::Start::Seed(file, from) | windows::Start::Viewer(file, from) => {
                conns = from;
                *file
            }
            windows::Start::Restore(initial_sql) => {
                let file = if store.persists() {
                    SpacesFile::load()
                } else {
                    None
                };
                file.filter(|f| !f.spaces.is_empty())
                    .unwrap_or_else(|| initial::first_run_file(&conns, &initial_sql))
            }
        };

        let mut subs = Vec::new();
        subs.push(cx.observe_window_appearance(window, |_, window, cx| apply_theme(window, cx)));
        // Shortcuts are actions (`keymap`), handled on the root element. They
        // need focus inside it: when the focused element disappears, focus the root.
        subs.push(cx.on_focus_lost(window, |this, window, cx| {
            this.focus.focus(window, cx);
        }));
        // Dev only: an observer (it sees every keystroke, changes nothing).
        #[cfg(feature = "dev")]
        subs.push(cx.observe_keystrokes(|_, ev, _, _| keylog(&ev.keystroke)));
        let me = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            me.update(cx, |this, cx| this.should_close(window, cx))
                .unwrap_or(true)
        });

        // The automatic update check only for the real data folder, not the demo / UI-test
        // scenes (those still read update.json from their LOCUS_DATA_DIR).
        let updates = match crate::update::entity(cx) {
            Some(u) => u,
            None => crate::update::init(store.persists(), matches!(store, Store::Disk), cx),
        };
        subs.push(cx.observe(&updates, |_, _, cx| cx.notify()));

        let objects = cx.new(crate::connections::objects::ObjectTree::new);
        subs.push(cx.subscribe_in(
            &objects,
            window,
            |this, _, ev: &crate::connections::objects::ObjectsEvent, window, cx| {
                this.on_objects_event(ev, window, cx)
            },
        ));
        // History and saved queries are shared by every window (one file each).
        let (history, saved) = windows::Shared::stores(store.persists(), cx);
        // The token goes to Credential Manager only for the real data folder. One server
        // for the app: the first window starts it.
        let mcp_new = crate::mcp::entity(cx).is_none();
        let mcp = match crate::mcp::entity(cx) {
            Some(m) => m,
            None => crate::mcp::init(
                rt.clone(),
                matches!(store, Store::Disk) && !locus_paths::data_dir_override_is_set(),
                cx,
            ),
        };
        subs.push(cx.observe(&mcp, |_, _, cx| cx.notify()));
        subs.push(cx.subscribe_in(
            &mcp,
            window,
            |this, _, ev: &crate::mcp::McpEvent, window, cx| this.on_mcp_event(ev, window, cx),
        ));
        let welcome_url = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("welcome.url_placeholder").to_string())
        });
        subs.push(cx.subscribe_in(
            &welcome_url,
            window,
            |this, input, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } | InputEvent::Change = ev {
                    let text = input.read(cx).value().to_string();
                    if locus_core::connection::store::parse_url(&text).is_some() {
                        input.update(cx, |s, cx| s.set_value("", window, cx));
                        this.open_form_with(Some(text), None, window, cx);
                    }
                }
            },
        ));
        let schema_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("shell.schema_search").to_string())
        });
        subs.push(cx.subscribe_in(
            &schema_search,
            window,
            |this, input, ev: &InputEvent, _, cx| {
                if let InputEvent::Change = ev {
                    let q = input.read(cx).value().to_string();
                    this.objects.update(cx, |o, cx| o.set_filter(&q, cx));
                }
            },
        ));
        crate::redis::set_list_width(file.redis_list_width);
        let git = cx.new(|cx| crate::git::GitPanel::new(rt.clone(), window, cx));
        subs.push(cx.subscribe_in(
            &git,
            window,
            |this, _, ev: &crate::git::GitEvent, window, cx| this.on_git_event(ev, window, cx),
        ));
        // Back from the terminal or another editor: the work tree may have changed.
        subs.push(cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.git_file_saved(cx);
            }
        }));
        let mut this = Self {
            store,
            conns,
            spaces: Vec::new(),
            active_space: 0,
            sidebar: file.sidebar,
            sidebar_width: file.sidebar_width.clamp(180.0, 520.0),
            right_width: file.right_width.clamp(200.0, 640.0),
            resizing_right: false,
            resizing_sidebar: false,
            focus: cx.focus_handle(),
            drop_hint: None,
            space_pop: None,
            welcome_url,
            anim_seq: 0,
            slide_dir: 0.0,
            sidebar_shown: SidebarMode::Full,
            right_shown: None,
            reduce_motion: crate::settings::get(cx).reduce_motion,
            pool: Pool::new(rt),
            close_requested: false,
            form: None,
            renaming: None,
            objects,
            history,
            mcp,
            saved,
            git,
            persist_spaces: first,
            viewer,
            recent: Vec::new(),
            completions: Default::default(),
            save_task: None,
            tab_subs: Vec::new(),
            first_frame: None,
            #[cfg(feature = "dev")]
            bench: None,
            conns_open: true,
            toasts: toast::init(cx),
            tab_search: None,
            tab_search_text: String::new(),
            tabs_by_conn: file.tabs_by_conn,
            folded_tab_groups: file.folded_tab_groups.iter().cloned().collect(),
            conn_hues: file.conn_hues.clone(),
            right_panel: file
                .right_panel
                .filter(|p| crate::panels::is_registered(*p)),
            schema_search,
            conn_meta: Default::default(),
            prod: Default::default(),
            card_head_w: Default::default(),
            _subs: subs,
        };
        this.init_prod_locks();
        this.sync_mcp_conns(cx);
        if mcp_new {
            this.mcp.update(cx, |m, cx| m.apply(cx));
        }
        for sd in &file.spaces {
            let space = this.build_space(sd, window, cx);
            this.spaces.push(space);
        }
        let active = file.active_space.min(this.spaces.len() - 1);
        this.active_space = active;
        for i in 0..this.spaces.len() {
            this.sync_space_conns(i, cx);
        }
        // The tabs in front count as seen, so groups saved folded stay folded.
        for i in 0..this.spaces.len() {
            this.active_space = i;
            this.space_mut().seen_front = Some(this.front_tab(cx));
        }
        this.active_space = active;
        this.sync_git(cx);
        this.join_windows(window, cx);
        this
    }

    /// One restored Space: its tabs, split groups and layout.
    fn build_space(
        &mut self,
        sd: &SpaceData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Space {
        let this = self;
        let mut tabs = Vec::new();
        for td in &sd.tabs {
            tabs.push(this.make_tab(td, window, cx));
        }
        if tabs.is_empty() {
            tabs.push(this.make_tab(
                &this.blank_tab(sd.connections.first().cloned(), cx),
                window,
                cx,
            ));
        }
        let ids: Vec<String> = tabs.iter().map(|t| t.read(cx).id.clone()).collect();
        let mut groups = sd.groups.clone();
        groups.from_legacy(sd.layout.as_ref());
        groups.prune(|t| ids.iter().any(|i| i == t));
        let mut layout = sd.layout.as_ref().map(|l| Layout::from_data(l, cx));
        // Drop a layout that names tabs which no longer exist.
        if let Some(l) = &layout {
            let mut leaves = Vec::new();
            l.leaves(&mut leaves);
            if leaves.iter().any(|x| !ids.contains(x)) {
                layout = None;
            }
        }
        let layout = layout.unwrap_or_else(|| {
            let first = sd
                .active_tab
                .clone()
                .filter(|a| ids.contains(a))
                .unwrap_or_else(|| ids[0].clone());
            Layout::Tab(first)
        });
        let mut space = Space {
            id: sd.id.clone(),
            name: sd.name.clone(),
            color: sd.color,
            icon: sd.icon.clone(),
            theme: locus_core::workspace::space_theme::SpaceTheme::of(
                sd.color,
                sd.custom_hue,
                sd.theme.as_ref(),
            ),
            connections: sd
                .connections
                .iter()
                .filter(|c| this.conns.iter().any(|x| &x.id == *c))
                .cloned()
                .collect(),
            tabs,
            layout,
            groups,
            focused: sd.focused_pane,
            view: sd.view,
            folder: sd.folder.clone(),
            seen_front: None,
        };
        if space.panes().len() < 2 {
            // A lone tab that belongs to a group opens the whole group.
            let f = space.focused_tab_id();
            space.show_group_of(&f, cx);
        } else {
            space.sync_groups();
        }
        space
    }

    /// What the object tree asks for.
    fn on_objects_event(
        &mut self,
        ev: &crate::connections::objects::ObjectsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = self;
        match ev {
            crate::connections::objects::ObjectsEvent::OpenTable {
                conn_id,
                schema,
                table,
            } => this.open_table_view(conn_id.clone(), schema.clone(), table.clone(), window, cx),
            crate::connections::objects::ObjectsEvent::Connect(id) => {
                this.connect_for_tree(id.clone(), cx)
            }
            crate::connections::objects::ObjectsEvent::OpenSource {
                conn_id,
                schema,
                kind,
                name,
            } => this.open_source(
                conn_id.clone(),
                schema.clone(),
                *kind,
                name.clone(),
                window,
                cx,
            ),
            crate::connections::objects::ObjectsEvent::ImportInto {
                conn_id,
                schema,
                table,
            } => this.open_import(
                conn_id.clone(),
                schema.clone(),
                table.clone(),
                None,
                window,
                cx,
            ),
            crate::connections::objects::ObjectsEvent::NewObject { conn_id, sql } => {
                this.open_sql_draft(conn_id.clone(), sql.clone(), window, cx)
            }
            crate::connections::objects::ObjectsEvent::ShowStructure {
                conn_id,
                schema,
                table,
            } => this.open_structure(conn_id.clone(), schema.clone(), table.clone(), window, cx),
            crate::connections::objects::ObjectsEvent::ShowDdl {
                conn_id,
                schema,
                kind,
                name,
            } => this.show_ddl(
                conn_id.clone(),
                schema.clone(),
                *kind,
                name.clone(),
                window,
                cx,
            ),
            crate::connections::objects::ObjectsEvent::ExportTable {
                conn_id,
                schema,
                table,
            } => this.export_table(conn_id.clone(), schema.clone(), table.clone(), window, cx),
            crate::connections::objects::ObjectsEvent::ShowRelations {
                conn_id,
                schema,
                table,
            } => this.open_relations(conn_id.clone(), schema.clone(), table.clone(), window, cx),
            crate::connections::objects::ObjectsEvent::OpenTableWindow {
                conn_id,
                schema,
                table,
            } => this.open_table_window(conn_id.clone(), schema.clone(), table.clone(), window, cx),
            crate::connections::objects::ObjectsEvent::ShowRelationsWindow {
                conn_id,
                schema,
                table,
            } => this.open_relations_window(
                conn_id.clone(),
                schema.clone(),
                table.clone(),
                window,
                cx,
            ),
            crate::connections::objects::ObjectsEvent::Rename(req) => {
                this.rename_object(req.clone(), window, cx)
            }
            crate::connections::objects::ObjectsEvent::OpenConnDiagram(id) => {
                this.open_conn_diagram(id.clone(), window, cx)
            }
            crate::connections::objects::ObjectsEvent::NewQuery(id) => {
                this.new_tab_on(Some(id.clone()), window, cx)
            }
            crate::connections::objects::ObjectsEvent::OpenDiagram { conn_id, schema } => {
                this.open_diagram(conn_id.clone(), schema.clone(), window, cx)
            }
            crate::connections::objects::ObjectsEvent::CompareSchemas { a, b } => {
                this.compare_schemas(a.clone(), b.clone(), window, cx)
            }
        }
    }

    pub(crate) fn blank_tab(&self, conn: Option<String>, cx: &App) -> TabData {
        TabData {
            id: locus_core::connection::store::new_id() + "t",
            title: None,
            conn_id: conn,
            sql: String::new(),
            pinned: false,
            limit: if self.store.persists() {
                crate::settings::get(cx).default_limit()
            } else {
                default_limit()
            },
            path: None,
            modified: false,
            diagram: None,
            diagram_tables: None,
            diagram_state: None,
            page: None,
            obj: None,
            table_view: None,
        }
    }

    pub(crate) fn make_tab(
        &mut self,
        data: &TabData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<QueryTab> {
        let cache = self.completions.clone();
        let tab = cx.new(|cx| QueryTab::new(data, cache, window, cx));
        self.point_completion(&tab, cx);
        // Production tabs start in Manual transaction mode (setting).
        let mode = self.default_tx_mode(
            data.conn_id.as_deref(),
            locus_core::query::txn::TxMode::Auto,
            cx,
        );
        tab.update(cx, |t, _| t.tx.mode = mode);
        self.attach_page(&tab, data, window, cx);
        self.attach_object(&tab, data, window, cx);
        if let (Some(view), Some(kind)) = (
            data.table_view.clone(),
            data.conn_id
                .as_deref()
                .and_then(|id| self.conns.iter().find(|c| c.id == id))
                .map(|c| c.kind),
        ) {
            tab.update(cx, |t, cx| {
                t.enter_table_mode(view, kind, window, cx);
                // A restored view runs when it is first shown.
                if let Some(m) = t.table_mode.as_mut() {
                    m.run_on_show = true;
                }
            });
        }
        if data.diagram.is_some() {
            self.start_diagram(tab.clone(), cx);
        }
        let sub = cx.subscribe_in(
            &tab,
            window,
            |this, tab, ev: &TabEvent, window, cx| match ev {
                TabEvent::Rerun => {
                    let sql = tab.read(cx).last_sql.clone();
                    this.run_tab(tab.clone(), RunMode::Script, Some(sql), window, cx)
                }
                TabEvent::RerunView => {
                    if let Some(sql) = tab.update(cx, |t, _| t.view_sql()) {
                        this.run_tab(tab.clone(), RunMode::Script, Some(sql), window, cx)
                    }
                }
                TabEvent::Changed => this.schedule_save(cx),
                TabEvent::ApplyRequest => this.request_apply(tab.clone(), window, cx),
                TabEvent::CompileSource => this.compile_source(tab.clone(), window, cx),
                TabEvent::ReloadSource => this.request_reload_source(tab.clone(), window, cx),
                TabEvent::ApplyDone => {
                    if let Some(id) = tab.read(cx).conn_id.clone() {
                        this.after_run(&id, cx);
                    }
                }
                TabEvent::OpenTable { conn_id, sql } => {
                    this.open_query(conn_id.clone(), sql.clone(), window, cx)
                }
                TabEvent::BrowseTable {
                    conn_id,
                    schema,
                    table,
                } => {
                    this.open_table_view(conn_id.clone(), schema.clone(), table.clone(), window, cx)
                }
                TabEvent::RunSql(sql) => {
                    this.run_tab(tab.clone(), RunMode::Script, Some(sql.clone()), window, cx)
                }
                TabEvent::ShowQueryRelations { conn_id, tables } => {
                    this.open_query_relations(conn_id.clone(), tables.clone(), window, cx)
                }
                TabEvent::DiagramCentre {
                    conn_id,
                    schema,
                    table,
                } => this.open_relations(
                    conn_id.clone(),
                    schema.clone(),
                    crate::diagram::tab::bare(table).to_string(),
                    window,
                    cx,
                ),
                TabEvent::ShowStructure {
                    conn_id,
                    schema,
                    table,
                } => {
                    this.open_structure(conn_id.clone(), schema.clone(), table.clone(), window, cx)
                }
                TabEvent::OpenTrigger {
                    conn_id,
                    schema,
                    name,
                } => this.open_source(
                    conn_id.clone(),
                    schema.clone(),
                    locus_core::connection::db::DbObjectKind::Trigger,
                    name.clone(),
                    window,
                    cx,
                ),
                TabEvent::ApplyStructure { read_only } => {
                    this.open_structure_sql_dialog(tab.clone(), *read_only, window, cx)
                }
                TabEvent::DiagramJoin { sql } => this.insert_join(sql.clone(), window, cx),
                TabEvent::DiagramSql { conn_id, sql } => {
                    this.insert_diagram_sql(sql.clone(), Some(conn_id.clone()), window, cx)
                }
                TabEvent::DiagramShowInSchema { table } => {
                    this.show_in_schema(table.clone(), window, cx)
                }
                TabEvent::DiagramChanged => cx.notify(),
                TabEvent::Finished(e) => {
                    let e = e.clone();
                    this.after_run(&e.conn_id, cx);
                    this.tree_after_run(tab, &e, cx);
                    this.auto_plan(&e, cx);
                    this.history.update(cx, |h, cx| h.add(e, cx));
                }
            },
        );
        self.tab_subs.push((data.id.clone(), sub));
        tab
    }

    /// Gives each tab of a Space the list of that Space's connections (its picker).
    pub(crate) fn sync_space_conns(&mut self, si: usize, cx: &mut Context<Self>) {
        let list: Vec<SavedConnection> = self.spaces[si]
            .connections
            .iter()
            .filter_map(|id| self.conns.iter().find(|c| &c.id == id).cloned())
            .collect();
        for t in &self.spaces[si].tabs {
            t.update(cx, |t, cx| {
                t.space_conns = list.clone();
                cx.notify();
            });
        }
    }

    pub fn space(&self) -> &Space {
        &self.spaces[self.active_space]
    }

    pub(crate) fn space_mut(&mut self) -> &mut Space {
        &mut self.spaces[self.active_space]
    }

    /// The tab in the focused pane of the active Space.
    pub fn active_tab(&self, cx: &App) -> Entity<QueryTab> {
        let s = self.space();
        s.tab(&s.focused_tab_id(), cx)
            .unwrap_or_else(|| s.tabs[0].clone())
    }

    pub fn active_conn(&self, cx: &App) -> Option<&SavedConnection> {
        let id = self.active_tab(cx).read(cx).conn_id.clone()?;
        self.conns.iter().find(|c| c.id == id)
    }

    // ---- bench accessors ---------------------------------------------------

    #[cfg(feature = "dev")]
    pub fn tab_status<'a>(&'a self, cx: &'a App) -> &'a Entity<crate::query::status::RunStatus> {
        let s = self.space();
        let id = s.focused_tab_id();
        let t = s
            .tabs
            .iter()
            .find(|t| t.read(cx).id == id)
            .unwrap_or(&s.tabs[0]);
        &t.read(cx).status
    }

    #[cfg(feature = "dev")]
    pub fn tab_table<'a>(
        &'a self,
        cx: &'a App,
    ) -> Option<&'a Entity<gpui_kit::component::table::TableState<crate::results::grid::ResultGrid>>>
    {
        let s = self.space();
        let id = s.focused_tab_id();
        let t = s
            .tabs
            .iter()
            .find(|t| t.read(cx).id == id)
            .unwrap_or(&s.tabs[0]);
        t.read(cx).current_table()
    }

    #[cfg(feature = "dev")]
    pub fn tab_editor<'a>(&'a self, cx: &'a App) -> &'a Entity<crate::query::editor::SqlEditor> {
        let s = self.space();
        let id = s.focused_tab_id();
        let t = s
            .tabs
            .iter()
            .find(|t| t.read(cx).id == id)
            .unwrap_or(&s.tabs[0]);
        &t.read(cx).editor
    }

    #[cfg(feature = "dev")]
    pub fn tab_driver(
        &self,
        cx: &App,
    ) -> Option<Arc<locus_core::connection::driver::DriverHandle>> {
        self.active_tab(cx).read(cx).driver.clone()
    }

    /// Bench mode: a connection that is shown but never written to disk.
    #[cfg(feature = "dev")]
    pub fn add_ephemeral(&mut self, c: SavedConnection, password: String, cx: &mut Context<Self>) {
        if let Err(e) = self.store.set_password(&c, Some(&password)) {
            log::warn!("bench connection password not stored: {e}");
        }
        self.conns.retain(|x| x.id != c.id);
        self.conns.insert(0, c.clone());
        self.init_prod_locks();
        self.sync_mcp_conns(cx);
        let s = self.space_mut();
        s.connections.retain(|x| x != &c.id);
        s.connections.insert(0, c.id.clone());
        let tab = self.active_tab(cx);
        tab.update(cx, |t, _| {
            if t.conn_id.is_none() {
                t.conn_id = Some(c.id.clone());
            }
        });
        self.point_completion(&tab, cx);
        self.sync_space_conns(self.active_space, cx);
        cx.notify();
    }
}
