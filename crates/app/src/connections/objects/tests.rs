//! The tree against a stub driver: its reads answer at once, on the test's own executor, so
//! nothing opens a thread or a file.
use super::*;
use crate::shell::ui_inspect::{
    assert_clean, assert_left_aligned, assert_right_aligned, bounds, dump_to_file,
};
use crate::shell::ui_tests::{frame, in_window, locus, open, sqlite};
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, TestAppContext};
use locus_core::connection::db::{
    Catalog, CatalogFuture, DbError, Driver, ErrorKind, ForeignKey, ObjectPage, Outcome,
    QueryHandle, QueryOptions, finished,
};
use locus_core::connection::store::{DbKind, Env};
use std::cell::RefCell;
use std::prelude::v1::test;
use std::rc::Rc;
use std::sync::Mutex;

#[derive(Default)]
struct Server {
    /// Every catalog read, in order.
    calls: Vec<String>,
    schemas: Vec<String>,
    objects: Vec<(DbObjectKind, ObjectEntry)>,
    /// Reads whose name contains this fail.
    fail: Option<String>,
    /// Rows a page holds at most, whatever was asked for (0 = no limit).
    page: usize,
}

type Shared = Arc<Mutex<Server>>;

struct Stub(Shared);

impl Stub {
    fn answer<T: Send + 'static>(
        &self,
        call: String,
        f: impl FnOnce(&Server) -> T,
    ) -> CatalogFuture<T> {
        let mut s = self.0.lock().unwrap();
        let bad = s.fail.as_ref().is_some_and(|f| call.contains(f.as_str()));
        s.calls.push(call);
        let r = if bad {
            Err(DbError::new(ErrorKind::Query, "stub failure"))
        } else {
            Ok(f(&s))
        };
        Box::pin(async move { r })
    }
}

impl Driver for Stub {
    fn kind(&self) -> &'static str {
        "stub"
    }
    fn query(&self, _: String, _: QueryOptions) -> QueryHandle {
        finished(Outcome::Done { rows: 0 })
    }
    fn kill_session(&self, _: u64) -> QueryHandle {
        finished(Outcome::Done { rows: 0 })
    }
    fn catalog(&self) -> Option<&dyn Catalog> {
        Some(self)
    }
}

impl Catalog for Stub {
    fn foreign_keys(&self, _: &str) -> CatalogFuture<Vec<ForeignKey>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn schemas(&self) -> CatalogFuture<Vec<String>> {
        self.answer("schemas".into(), |s| s.schemas.clone())
    }
    fn objects(&self, schema: &str) -> CatalogFuture<Vec<SchemaObject>> {
        self.answer(format!("objects {schema}"), |_| Vec::new())
    }
    fn columns(&self, _: &str, object: &str) -> CatalogFuture<Vec<ColumnInfo>> {
        self.answer(format!("columns {object}"), |_| {
            vec![ColumnInfo {
                name: "id".into(),
                type_name: "int".into(),
                nullable: false,
                primary_key: true,
            }]
        })
    }
    fn ddl(&self, schema: &str, _: DbObjectKind, name: &str) -> CatalogFuture<String> {
        let text = format!("CREATE TABLE {schema}.{name}");
        self.answer(format!("ddl {name}"), move |s| {
            format!("{text} -- read {}", s.calls.len())
        })
    }
    fn current_schema(&self) -> CatalogFuture<Option<String>> {
        Box::pin(async { Ok(None) })
    }
    fn supported_kinds(&self) -> Vec<DbObjectKind> {
        use DbObjectKind::*;
        vec![Table, View, Index, Function, Package, Trigger]
    }
    fn list_page(
        &self,
        _: &str,
        kind: DbObjectKind,
        filter: Option<&str>,
        cap: u32,
    ) -> CatalogFuture<ObjectPage> {
        let f = filter.map(str::to_string);
        let what = f.as_ref().map(|f| format!(" ~{f}")).unwrap_or_default();
        self.answer(format!("list {kind:?} {cap}{what}"), move |s| {
            let all: Vec<ObjectEntry> = s
                .objects
                .iter()
                .filter(|(k, e)| {
                    *k == kind && f.as_ref().is_none_or(|f| e.name.to_lowercase().contains(f))
                })
                .map(|(_, e)| e.clone())
                .collect();
            let total = all.len() as u64;
            let take = if s.page > 0 && f.is_none() {
                s.page * (cap / TREE_CAP) as usize
            } else {
                cap as usize
            };
            ObjectPage {
                entries: all.into_iter().take(take).collect(),
                total: Some(total),
            }
        })
    }
    fn principals(&self, _: u32) -> CatalogFuture<Vec<Principal>> {
        self.answer("principals".into(), |_| {
            vec![Principal {
                name: "root".into(),
                kind: "user".into(),
                detail: None,
            }]
        })
    }
    fn server_info(&self, _: u32) -> CatalogFuture<Vec<InfoItem>> {
        self.answer("info".into(), |_| {
            vec![InfoItem {
                group: "server".into(),
                name: "version".into(),
                value: "1".into(),
            }]
        })
    }
}

fn entry(kind: DbObjectKind, name: &str, detail: Option<&str>) -> (DbObjectKind, ObjectEntry) {
    (
        kind,
        ObjectEntry {
            name: name.into(),
            parent: None,
            detail: detail.map(str::to_string),
        },
    )
}

fn server() -> Shared {
    Arc::new(Mutex::new(Server {
        schemas: vec!["app".into(), "sales".into()],
        objects: vec![
            entry(DbObjectKind::Table, "customers", None),
            entry(DbObjectKind::Table, "orders", None),
            entry(DbObjectKind::View, "order_totals", None),
            entry(DbObjectKind::Index, "ix_orders", Some("UNIQUE (id)")),
            entry(DbObjectKind::Function, "order_count", Some("VALID")),
            entry(DbObjectKind::Function, "total", Some("INVALID")),
            entry(DbObjectKind::Package, "pkg", Some("VALID")),
        ],
        ..Default::default()
    }))
}

struct Fixture {
    h: AnyWindowHandle,
    tree: Entity<ObjectTree>,
    server: Shared,
    events: Rc<RefCell<Vec<ObjectsEvent>>>,
}

fn driver(kind: DbKind, server: &Shared) -> Arc<DriverHandle> {
    Arc::new(DriverHandle::from_driver(kind, Stub(server.clone())))
}

/// The tree alone in a window of width `w`, on a connection "main" of `kind`.
fn fixture(cx: &mut TestAppContext, w: f32, kind: DbKind, server: Shared) -> Fixture {
    let (h, tree) = open(cx, w, 600., |window, cx| {
        crate::shell::apply_theme(window, cx);
        cx.new(ObjectTree::new)
    });
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    cx.update(|cx| {
        cx.subscribe(&tree, move |_, ev: &ObjectsEvent, _| {
            sink.borrow_mut().push(ev.clone())
        })
        .detach();
    });
    let d = driver(kind, &server);
    tree.update(cx, |t, cx| {
        t.set_conns(vec![("c".into(), "main".into(), Some(d))], cx)
    });
    frame(cx, h);
    Fixture {
        h,
        tree,
        server,
        events,
    }
}

impl Fixture {
    fn ix(&self, cx: &mut TestAppContext, label: &str) -> usize {
        self.tree.read_with(cx, |t, _| {
            t.rows
                .iter()
                .position(|(_, r)| text(r) == label)
                .unwrap_or_else(|| panic!("no row {label:?} in {:#?}", labels(t)))
        })
    }
    fn toggle(&self, cx: &mut TestAppContext, label: &str) {
        let ix = self.ix(cx, label);
        self.tree.update(cx, |t, cx| t.toggle(ix, cx));
        frame(cx, self.h);
    }
    /// Opens the connection, schema "app" and the given folders.
    fn browse(&self, cx: &mut TestAppContext, kinds: &[DbObjectKind]) {
        self.toggle(cx, "main");
        self.toggle(cx, "app");
        for k in kinds {
            self.toggle(cx, &format!("[{k:?}]"));
        }
    }
    fn rows(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.tree.read_with(cx, |t, _| labels(t))
    }
    fn filter(&self, cx: &mut TestAppContext, q: &str) {
        self.tree.update(cx, |t, cx| t.set_filter(q, cx));
    }
    fn take_calls(&self) -> Vec<String> {
        let mut v = std::mem::take(&mut self.server.lock().unwrap().calls);
        v.sort();
        v
    }
    fn click(&self, cx: &mut TestAppContext, label: &str) {
        let ix = self.ix(cx, label);
        in_window(cx, self.h, |w, cx| w.click(("obj", ix), cx));
        frame(cx, self.h);
    }
    fn selected(&self, cx: &mut TestAppContext) -> Option<String> {
        self.tree
            .read_with(cx, |t, _| t.selected.as_ref().map(|s| s.name.clone()))
    }
    /// The labels of the row's right-click menu.
    fn menu(&self, cx: &mut TestAppContext, label: &str) -> Vec<String> {
        let ix = self.ix(cx, label);
        in_window(cx, self.h, |w, cx| w.right_click(("obj", ix), cx));
        frame(cx, self.h);
        in_window(cx, self.h, |w, _| {
            w.find_all_by_role(gpui_kit::Role::MenuItem)
                .iter()
                .filter_map(|e| e.label().map(str::to_string))
                .collect()
        })
    }
    fn pick(&self, cx: &mut TestAppContext, item: &str) {
        in_window(cx, self.h, |w, cx| {
            use gpui_kit::test::TestEventExt as _;
            let at = w
                .find_all_by_role(gpui_kit::Role::MenuItem)
                .into_iter()
                .find(|e| e.label() == Some(item))
                .expect("menu item")
                .bounds()
                .center();
            w.pointer_down(at, MouseButton::Left, cx);
            w.pointer_up(at, MouseButton::Left, cx);
        });
        frame(cx, self.h);
    }
}

/// A row as a short text: folders in brackets with their count once known.
fn text(r: &Row) -> String {
    match r {
        Row::Folder { kind, .. } => format!("[{kind:?}]"),
        Row::ConnFolder { info, .. } => if *info { "#info" } else { "#principals" }.into(),
        Row::Loading => "Loading".into(),
        Row::Error(e) => format!("Error {e}"),
        Row::Note(n) => format!("Note {n}"),
        Row::More { shown, .. } => format!("More {shown}"),
        Row::Search(None) => "Searching".into(),
        Row::Search(Some(_)) => "Search failed".into(),
        r => row_label(r).unwrap_or_default(),
    }
}

fn labels(t: &ObjectTree) -> Vec<String> {
    t.rows.iter().map(|(_, r)| text(r)).collect()
}

fn count_of(f: &Fixture, cx: &mut TestAppContext, k: DbObjectKind) -> Option<usize> {
    f.tree.read_with(cx, |t, _| {
        t.rows.iter().find_map(|(_, r)| match r {
            Row::Folder { kind, count, .. } if *kind == k => Some(*count),
            _ => None,
        })?
    })
}

const T: DbObjectKind = DbObjectKind::Table;
const V: DbObjectKind = DbObjectKind::View;
const F: DbObjectKind = DbObjectKind::Function;

// ---- refresh ---------------------------------------------------------------------

#[gpui_kit::test]
fn refresh_reads_what_is_open_and_keeps_the_rows(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Oracle, server());
    f.browse(cx, &[T]);
    f.toggle(cx, "orders");
    f.toggle(cx, "#info");
    f.toggle(cx, "#principals");
    let before = f.rows(cx);
    assert!(before.contains(&"root".to_string()) && before.contains(&"version 1".to_string()));
    f.take_calls();
    // Nothing turns into "Loading" while the answers are on their way.
    let during = f.tree.update(cx, |t, cx| {
        t.refresh(cx);
        labels(t)
    });
    assert_eq!(during, before);
    frame(cx, f.h);
    assert_eq!(f.rows(cx), before);
    // Each open node once, and no `objects` on an engine that pages.
    assert_eq!(
        f.take_calls(),
        [
            "columns orders",
            "info",
            "list Table 1000",
            "principals",
            "schemas"
        ]
    );
}

#[gpui_kit::test]
fn refresh_shows_changes_and_forgets_what_is_closed(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Oracle, server());
    f.browse(cx, &[T, V]);
    f.toggle(cx, "[View]");
    f.server.lock().unwrap().objects = vec![entry(T, "invoices", None), entry(V, "v_new", None)];
    f.tree.update(cx, |t, cx| t.refresh(cx));
    frame(cx, f.h);
    let rows = f.rows(cx);
    assert!(rows.contains(&"invoices".into()) && !rows.contains(&"orders".into()));
    // The closed folder is read when it is opened again.
    f.toggle(cx, "[View]");
    assert!(f.rows(cx).contains(&"v_new".into()));
}

#[gpui_kit::test]
fn refresh_keeps_the_load_more_size(cx: &mut TestAppContext) {
    let s = server();
    {
        let mut s = s.lock().unwrap();
        s.objects = (0..10).map(|i| entry(T, &format!("t{i}"), None)).collect();
        s.page = 3;
    }
    let f = fixture(cx, 400., DbKind::Oracle, s);
    f.browse(cx, &[T]);
    assert!(f.rows(cx).contains(&"More 3".into()));
    f.tree.update(cx, |t, cx| t.load_more("c", "app", T, cx));
    frame(cx, f.h);
    assert!(f.rows(cx).contains(&"More 6".into()));
    f.tree.update(cx, |t, cx| t.refresh(cx));
    frame(cx, f.h);
    assert!(f.rows(cx).contains(&"More 6".into()));
}

#[gpui_kit::test]
fn an_older_answer_does_not_replace_a_newer_one(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Oracle, server());
    f.browse(cx, &[T]);
    f.tree.update(cx, |t, cx| {
        t.refresh(cx);
        f.server.lock().unwrap().objects = vec![entry(T, "newest", None)];
        t.refresh(cx);
    });
    frame(cx, f.h);
    assert!(f.rows(cx).contains(&"newest".into()));
}

#[gpui_kit::test]
fn a_failed_refresh_says_so(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Oracle, server());
    f.browse(cx, &[T]);
    f.server.lock().unwrap().fail = Some("list Table".into());
    f.tree.update(cx, |t, cx| t.refresh(cx));
    frame(cx, f.h);
    assert!(f.rows(cx).contains(&"Error stub failure".into()));
}

#[gpui_kit::test]
fn a_reconnected_driver_replaces_the_old_one(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Oracle, server());
    f.browse(cx, &[T]);
    let other = server();
    let d = driver(DbKind::Oracle, &other);
    f.tree.update(cx, |t, cx| {
        t.set_conns(vec![("c".into(), "main".into(), Some(d))], cx);
        t.refresh(cx);
    });
    frame(cx, f.h);
    assert!(!other.lock().unwrap().calls.is_empty());
}

// ---- search ----------------------------------------------------------------------

#[gpui_kit::test]
fn a_matching_schema_can_be_browsed(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Oracle, server());
    f.browse(cx, &[]);
    f.filter(cx, "app");
    assert!(!f.rows(cx).contains(&"sales".into()));
    // Its folders are listed and open as usual.
    f.toggle(cx, "[Table]");
    let rows = f.rows(cx);
    assert!(rows.contains(&"customers".into()) && rows.contains(&"orders".into()));
    // So are the schemas below a matching connection.
    f.filter(cx, "main");
    let rows = f.rows(cx);
    assert!(rows.contains(&"sales".into()) && rows.contains(&"orders".into()));
}

#[gpui_kit::test]
fn folder_counts_follow_the_filter(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Oracle, server());
    f.browse(cx, &[T, F]);
    assert_eq!(count_of(&f, cx, T), Some(2));
    f.filter(cx, "custom");
    assert_eq!(f.rows(cx), ["main", "app", "[Table]", "customers"]);
    assert_eq!(count_of(&f, cx, T), Some(1));
    f.filter(cx, "app");
    assert_eq!(count_of(&f, cx, T), Some(2));
}

#[gpui_kit::test]
fn a_server_search_shows_that_it_runs_or_failed(cx: &mut TestAppContext) {
    let s = server();
    {
        let mut s = s.lock().unwrap();
        s.objects = (0..10).map(|i| entry(T, &format!("t{i}"), None)).collect();
        s.page = 3;
        s.fail = Some("~t8".into());
    }
    let f = fixture(cx, 400., DbKind::Oracle, s);
    f.browse(cx, &[T]);
    let during = f.tree.update(cx, |t, cx| {
        t.set_filter("t9", cx);
        labels(t)
    });
    assert_eq!(during, ["main", "app", "[Table]", "Searching"]);
    frame(cx, f.h);
    assert_eq!(f.rows(cx), ["main", "app", "[Table]", "t9"]);
    f.filter(cx, "t8");
    frame(cx, f.h);
    assert_eq!(f.rows(cx), ["main", "app", "[Table]", "Search failed"]);
}

// ---- selection -------------------------------------------------------------------

#[gpui_kit::test]
fn entries_are_selected_by_click_and_keyboard(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Oracle, server());
    f.browse(cx, &[T, F]);
    f.click(cx, "order_count");
    assert_eq!(f.selected(cx).as_deref(), Some("order_count"));
    cx.simulate_keystrokes(f.h, "down");
    assert_eq!(f.selected(cx).as_deref(), Some("total"));
    cx.simulate_keystrokes(f.h, "up up");
    assert_eq!(f.selected(cx).as_deref(), Some("orders"));
    cx.simulate_keystrokes(f.h, "enter down enter");
    let ev = f.events.borrow();
    assert!(matches!(&ev[..], [
        ObjectsEvent::OpenTable { table, .. },
        ObjectsEvent::OpenSource { name, kind: DbObjectKind::Function, .. },
    ] if table == "orders" && name == "order_count"));
}

#[gpui_kit::test]
fn only_tables_and_views_are_renamed(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Mysql, server());
    f.browse(cx, &[T, F]);
    for (row, can) in [("order_count", false), ("orders", true)] {
        let ix = f.ix(cx, row);
        in_window(cx, f.h, |w, cx| {
            f.tree.update(cx, |t, cx| {
                t.select_row(ix, w, cx);
                assert_eq!(t.has_selection(), can);
                assert_eq!(t.begin_rename(w, cx), can);
                assert_eq!(t.edit.is_some(), can);
            })
        });
    }
}

#[gpui_kit::test]
fn a_renamed_table_keeps_its_row_and_columns(cx: &mut TestAppContext) {
    let f = fixture(cx, 400., DbKind::Mysql, server());
    f.browse(cx, &[T]);
    f.toggle(cx, "orders");
    let req = RenameReq {
        conn_id: "c".into(),
        schema: "app".into(),
        kind: ObjectKind::Table,
        old: "orders".into(),
        new: "orders2".into(),
    };
    f.server.lock().unwrap().objects[1].1.name = "orders2".into();
    let during = in_window(cx, f.h, |w, cx| {
        f.tree.update(cx, |t, cx| {
            t.rename_succeeded(&req, w, cx);
            labels(t)
        })
    });
    assert!(during.contains(&"orders2".into()) && during.contains(&"id".into()));
    assert!(!during.contains(&"Loading".into()));
    frame(cx, f.h);
    assert_eq!(f.rows(cx), during);
    assert_eq!(f.selected(cx).as_deref(), Some("orders2"));
}

// ---- menus -----------------------------------------------------------------------

fn l(key: &str) -> String {
    t!(key).into_owned()
}

#[gpui_kit::test]
fn view_ddl_asks_for_the_view(cx: &mut TestAppContext) {
    let f = fixture(cx, 500., DbKind::Postgres, server());
    f.browse(cx, &[V]);
    let items = f.menu(cx, "order_totals");
    assert!(!items.contains(&l("imp.menu_into")), "{items:?}");
    assert!(!items.contains(&l("diagram.relations")), "{items:?}");
    assert!(items.contains(&l("exp2.export_table")), "{items:?}");
    f.pick(cx, &l("objects.view_ddl"));
    assert!(matches!(
        f.events.borrow().last(),
        Some(ObjectsEvent::ShowDdl { kind: DbObjectKind::View, name, .. }) if name == "order_totals"
    ));
}

#[gpui_kit::test]
fn a_table_menu_still_has_every_row(cx: &mut TestAppContext) {
    let f = fixture(cx, 500., DbKind::Postgres, server());
    f.browse(cx, &[T]);
    let items = f.menu(cx, "orders");
    for k in [
        "structure.open",
        "diagram.relations",
        "objects.view_ddl",
        "imp.menu_into",
        "exp2.export_table",
        "rename.menu",
    ] {
        assert!(items.contains(&l(k)), "{k}: {items:?}");
    }
}

#[gpui_kit::test]
fn entries_have_a_menu(cx: &mut TestAppContext) {
    let f = fixture(cx, 500., DbKind::Postgres, server());
    f.browse(cx, &[DbObjectKind::Index, F]);
    assert_eq!(f.menu(cx, "ix_orders"), [l("objects.copy_name")]);
    cx.simulate_keystrokes(f.h, "escape");
    frame(cx, f.h);
    assert_eq!(
        f.menu(cx, "total"),
        [
            l("routines.edit_source"),
            l("objects.view_ddl"),
            l("objects.copy_name")
        ]
    );
    f.pick(cx, &l("objects.copy_name"));
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), Some("total"));
}

#[gpui_kit::test]
fn folders_refresh_and_offer_new_code(cx: &mut TestAppContext) {
    let f = fixture(cx, 500., DbKind::Oracle, server());
    f.browse(cx, &[T]);
    assert_eq!(f.menu(cx, "[Table]"), [l("objects.refresh_folder")]);
    f.take_calls();
    f.pick(cx, &l("objects.refresh_folder"));
    assert_eq!(f.take_calls(), ["list Table 1000"]);
    assert_eq!(
        f.menu(cx, "[Package]"),
        [l("objects.new.package"), l("objects.refresh_folder")]
    );
    f.pick(cx, &l("objects.new.package"));
    assert!(matches!(
        f.events.borrow().last(),
        Some(ObjectsEvent::NewObject { conn_id, sql })
            if conn_id == "c" && sql.contains("PACKAGE BODY \"app\".")
    ));
}

#[test]
fn copy_name_leaves_out_the_arguments() {
    use menus::bare_name;
    assert_eq!(bare_name(true, F, "f(a integer, b text)"), "f");
    assert_eq!(
        bare_name(true, F, "\"My (f)\"\"x\"(a integer)"),
        "My (f)\"x"
    );
    assert_eq!(bare_name(true, F, "plain"), "plain");
    assert_eq!(bare_name(true, T, "odd(name)"), "odd(name)");
    let trg = DbObjectKind::Trigger;
    assert_eq!(bare_name(true, trg, "t ON orders"), "t");
    assert_eq!(bare_name(true, trg, "\"a ON b\" ON \"T 1\""), "a ON b");
    assert_eq!(bare_name(false, trg, "a ON b"), "a ON b");
}

// ---- layout ----------------------------------------------------------------------

const LONG: &str = "calculate_monthly_revenue(p_region character varying, p_from date, p_to date)";

#[gpui_kit::test]
fn ui_inspect_long_entries_keep_status_and_buttons(cx: &mut TestAppContext) {
    let s = server();
    s.lock().unwrap().objects = vec![
        entry(F, "a", Some("VALID")),
        entry(F, LONG, Some("INVALID")),
        entry(F, "z", None),
    ];
    let f = fixture(cx, 264., DbKind::Oracle, s);
    f.browse(cx, &[F]);
    let (short, long) = (f.ix(cx, "a"), f.ix(cx, LONG));
    let edge = 264. - BAR_ROOM;
    in_window(cx, f.h, |w, _| {
        dump_to_file(w, "schema-tree");
        let row = w.find(("obj", long)).bounds();
        let name = w.find(("entry-name", long)).bounds();
        let detail = w.find(("entry-detail", long)).bounds();
        assert!(
            f32::from(row.right()) <= edge + 0.5,
            "clear of the scrollbar: {row:?}"
        );
        assert!(name.right() <= detail.left() && detail.right() <= row.right());
        // The status keeps its whole width: 7 letters of 12 px text.
        assert!(detail.size.width > px(35.), "{detail:?}");
        assert!(name.size.width > px(60.), "{name:?}");
        assert_left_aligned(
            &[
                ("short", w.find(("entry-name", short)).bounds()),
                ("long", name),
            ],
            0.5,
        );
        assert!(!w.find(("obj-actions", long)).visible());
    });
    in_window(cx, f.h, |w, cx| w.hover(("obj", long), cx));
    frame(cx, f.h);
    let check_buttons = |w: &Window| {
        let row = w.find(("obj", long)).bounds();
        let actions = w.find(("obj-actions", long));
        assert!(actions.visible());
        assert_right_aligned(&[("row", row), ("buttons", actions.bounds())], 0.5);
        assert!((f32::from(row.right()) - edge).abs() <= 0.5, "{row:?}");
    };
    in_window(cx, f.h, |w, _| check_buttons(w));
    // Scrolled to the end, the name is whole and the buttons are still there.
    f.tree.update(cx, |t, cx| {
        let h = t.scroll.0.borrow().base_handle.clone();
        let max = h.max_offset();
        assert!(max.x > px(100.), "the long name scrolls: {max:?}");
        h.set_offset(point(-max.x, px(0.)));
        cx.notify();
    });
    frame(cx, f.h);
    in_window(cx, f.h, |w, cx| {
        use gpui_kit::test::TestEventExt as _;
        let y = w.find(("obj", long)).bounds().center().y;
        w.pointer_move(point(px(100.), y), None, cx);
    });
    frame(cx, f.h);
    in_window(cx, f.h, |w, _| {
        check_buttons(w);
        let name = w.find(("entry-name", long)).bounds();
        assert!(name.size.width > px(400.), "{name:?}");
    });
}

#[gpui_kit::test]
fn ui_inspect_last_row_ends_above_the_scrollbar(cx: &mut TestAppContext) {
    let s = server();
    s.lock().unwrap().objects = (0..60)
        .map(|i| entry(F, &format!("f{i:02}_{LONG}"), Some("VALID")))
        .collect();
    let f = fixture(cx, 264., DbKind::Oracle, s);
    f.browse(cx, &[F]);
    let last = f.ix(cx, &format!("f59_{LONG}"));
    in_window(cx, f.h, |w, cx| {
        f.tree.update(cx, |t, cx| {
            t.select_row(last, w, cx);
            t.scroll.scroll_to_item(last, ScrollStrategy::Nearest);
        })
    });
    frame(cx, f.h);
    in_window(cx, f.h, |w, _| {
        let row = w.find(("obj", last)).bounds();
        assert!(f32::from(row.bottom()) <= 600. - BAR_ROOM + 0.5, "{row:?}");
    });
}

/// The panel in the whole window, and a DDL run refreshing it once.
fn shell(
    cx: &mut TestAppContext,
    server: &Shared,
) -> (AnyWindowHandle, Entity<crate::shell::Locus>) {
    let mut c = sqlite("d1", "demo", Env::Dev);
    c.kind = DbKind::Postgres;
    let (h, view) = locus(cx, 1300., vec![c], &["d1"], Some("d1"));
    let d = driver(DbKind::Postgres, server);
    view.update(cx, |l, cx| {
        *l.pool.slot("d1").try_lock().unwrap() = Some(d);
        l.right_panel = Some(crate::shell::RightPanel::Schema);
        cx.notify();
    });
    frame(cx, h);
    let tree = view.read_with(cx, |l, _| l.objects.clone());
    for i in [0, 1, 2, 7] {
        // demo, app, tables, functions (below two tables, views and indexes)
        tree.update(cx, |t, cx| t.toggle(i, cx));
        frame(cx, h);
    }
    (h, view)
}

#[gpui_kit::test]
fn ui_inspect_schema_panel_is_clean(cx: &mut TestAppContext) {
    let s = server();
    let (h, view) = shell(cx, &s);
    let tree = view.read_with(cx, |l, _| l.objects.clone());
    assert!(
        tree.read_with(cx, |t, _| labels(t))
            .contains(&"order_count".to_string())
    );
    in_window(cx, h, |w, _| {
        let panel = bounds(w, "right-panel");
        let row = w.find(("obj", 0usize)).bounds();
        assert!(row.left() >= panel.left() && row.right() <= panel.right());
        assert_clean(w, "schema-panel");
    });
}

fn ran(sql: &str) -> locus_core::workspace::history::Entry {
    locus_core::workspace::history::Entry {
        conn_id: "d1".into(),
        sql: sql.into(),
        at: 0,
        ms: 1,
        rows: Some(0),
        error: None,
        params: Vec::new(),
        mcp_client: None,
    }
}

#[gpui_kit::test]
fn ddl_in_a_query_tab_refreshes_the_tree_once(cx: &mut TestAppContext) {
    let s = server();
    let (h, view) = shell(cx, &s);
    let tab = view.update(cx, |l, cx| l.active_tab(cx));
    let run = |cx: &mut TestAppContext, sql: &str| {
        tab.update(cx, |_, cx| {
            cx.emit(crate::shell::TabEvent::Finished(ran(sql)))
        });
        cx.run_until_parked();
    };
    let schema_reads = |cx: &mut TestAppContext| {
        cx.executor().advance_clock(Duration::from_millis(500));
        frame(cx, h);
        let calls = std::mem::take(&mut s.lock().unwrap().calls);
        calls.iter().filter(|c| *c == "schemas").count()
    };
    schema_reads(cx);
    run(cx, "SELECT 1");
    run(cx, "INSERT INTO t VALUES (1)");
    assert_eq!(schema_reads(cx), 0);
    run(cx, "CREATE TABLE a (id int); CREATE TABLE b (id int)");
    run(cx, "DROP TABLE a");
    assert_eq!(schema_reads(cx), 1);
    // Not committed yet: the tree waits for the end of the transaction.
    tab.update(cx, |t, _| t.tx.open = true);
    run(cx, "DROP TABLE b");
    assert_eq!(schema_reads(cx), 0);
    tab.update(cx, |t, _| t.tx.open = false);
    view.update(cx, |_, cx| cx.notify());
    frame(cx, h);
    assert_eq!(schema_reads(cx), 1);
}

#[gpui_kit::test]
fn view_ddl_again_shows_the_open_tab_with_the_new_text(cx: &mut TestAppContext) {
    let s = server();
    let (h, view) = shell(cx, &s);
    let show = |cx: &mut TestAppContext, name: &str| {
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                let (conn, schema) = ("d1".to_string(), "app".to_string());
                l.show_ddl(conn, schema, DbObjectKind::Table, name.into(), window, cx)
            })
        });
        frame(cx, h);
        view.update(cx, |l, cx| {
            let tab = l.active_tab(cx);
            let t = tab.read(cx);
            let text = t.editor.read(cx).state.read(cx).value().to_string();
            assert!(
                text.starts_with(&format!("CREATE TABLE app.{name} ")),
                "{text}"
            );
            assert!(!t.doc.modified);
            (t.id.clone(), text, l.space().tabs.len())
        })
    };
    let first = show(cx, "orders");
    let other = show(cx, "customers");
    assert_ne!(first.0, other.0);
    assert_eq!(other.2, first.2 + 1);
    let again = show(cx, "orders");
    assert_eq!((&again.0, again.2), (&first.0, other.2));
    assert_ne!(again.1, first.1, "read again");
    // Its connection was changed: it no longer shows that object.
    in_window(cx, h, |window, cx| {
        view.update(cx, |l, cx| {
            let tab = l.active_tab(cx);
            tab.update(cx, |t, cx| t.clear_run(window, cx));
        })
    });
    assert_ne!(show(cx, "orders").0, first.0);
}

#[gpui_kit::test]
fn new_object_opens_a_draft_that_is_not_run(cx: &mut TestAppContext) {
    let s = server();
    let (h, view) = shell(cx, &s);
    let tree = view.read_with(cx, |l, _| l.objects.clone());
    tree.update(cx, |_, cx| {
        cx.emit(ObjectsEvent::NewObject {
            conn_id: "d1".into(),
            sql: "CREATE FUNCTION f".into(),
        })
    });
    frame(cx, h);
    view.update(cx, |l, cx| {
        let tab = l.active_tab(cx);
        let t = tab.read(cx);
        assert_eq!(t.conn_id.as_deref(), Some("d1"));
        assert_eq!(
            t.editor.read(cx).state.read(cx).value().to_string(),
            "CREATE FUNCTION f"
        );
        assert!(!t.has_run);
    });
}
