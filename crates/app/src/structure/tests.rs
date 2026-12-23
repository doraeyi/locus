use super::*;
use crate::shell::ui_tests::{frame, in_window, locus, text_named};
use gpui_kit::TestAppContext;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
use locus_core::connection::db::{
    Catalog, ColumnInfo, DbError, Driver, ErrorKind, ForeignKey, Outcome, QueryHandle,
    QueryOptions, SchemaObject, StructColumn, TableStructure, finished,
};
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::{DbKind, Env, SavedConnection};
use parking_lot::Mutex as SyncMutex;
use std::prelude::v1::test;
use std::sync::Arc;

type CatFut<T> = std::pin::Pin<Box<dyn std::future::Future<Output = Result<T, DbError>> + Send>>;

struct SharedState {
    kind: DbKind,
    structure: TableStructure,
    ddl: String,
    queries: Vec<String>,
    session_queries: Vec<String>,
    fail_on_contains: Option<String>,
}

struct StubCatalog {
    state: Arc<SyncMutex<SharedState>>,
}

impl Catalog for StubCatalog {
    fn foreign_keys(&self, _: &str) -> CatFut<Vec<ForeignKey>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn schemas(&self) -> CatFut<Vec<String>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn objects(&self, _: &str) -> CatFut<Vec<SchemaObject>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn columns(&self, _: &str, _: &str) -> CatFut<Vec<ColumnInfo>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    fn current_schema(&self) -> CatFut<Option<String>> {
        Box::pin(async { Ok(None) })
    }
    fn structure(&self, _: &str, _: &str, _: u32) -> CatFut<TableStructure> {
        let st = self.state.lock().structure.clone();
        Box::pin(async move { Ok(st) })
    }
    fn ddl(&self, _: &str, _: DbObjectKind, _: &str) -> CatFut<String> {
        let ddl = self.state.lock().ddl.clone();
        Box::pin(async move { Ok(ddl) })
    }
}

struct StubDriver {
    state: Arc<SyncMutex<SharedState>>,
    catalog: StubCatalog,
}

impl StubDriver {
    fn new(kind: DbKind, cols: Vec<StructColumn>) -> (Self, Arc<SyncMutex<SharedState>>) {
        let state = Arc::new(SyncMutex::new(SharedState {
            kind,
            structure: TableStructure {
                columns: cols,
                ..Default::default()
            },
            ddl: "CREATE TABLE items (id INT);".into(),
            queries: Vec::new(),
            session_queries: Vec::new(),
            fail_on_contains: None,
        }));
        let cat = StubCatalog {
            state: state.clone(),
        };
        (
            Self {
                state: state.clone(),
                catalog: cat,
            },
            state,
        )
    }
}

struct StubSession {
    state: Arc<SyncMutex<SharedState>>,
}

impl Driver for StubSession {
    fn kind(&self) -> &'static str {
        match self.state.lock().kind {
            DbKind::Mysql => "mysql",
            DbKind::Postgres => "postgres",
            DbKind::Sqlite => "sqlite",
            _ => "stub",
        }
    }
    fn quote_identifier(&self, name: &str) -> String {
        match self.state.lock().kind {
            DbKind::Mysql => format!("`{}`", name.replace('`', "``")),
            _ => format!("\"{}\"", name.replace('"', "\"\"")),
        }
    }
    fn query(&self, sql: String, _: QueryOptions) -> QueryHandle {
        let mut st = self.state.lock();
        st.session_queries.push(sql.clone());
        if let Some(pat) = &st.fail_on_contains
            && sql.contains(pat.as_str())
        {
            return finished(Outcome::Failed(DbError::new(
                ErrorKind::Query,
                "simulated DDL failure",
            )));
        }
        finished(Outcome::Done { rows: 0 })
    }
    fn kill_session(&self, _: u64) -> QueryHandle {
        finished(Outcome::Done { rows: 0 })
    }
}

impl Driver for StubDriver {
    fn kind(&self) -> &'static str {
        match self.state.lock().kind {
            DbKind::Mysql => "mysql",
            DbKind::Postgres => "postgres",
            DbKind::Sqlite => "sqlite",
            _ => "stub",
        }
    }
    fn quote_identifier(&self, name: &str) -> String {
        match self.state.lock().kind {
            DbKind::Mysql => format!("`{}`", name.replace('`', "``")),
            _ => format!("\"{}\"", name.replace('"', "\"\"")),
        }
    }
    fn query(&self, sql: String, _: QueryOptions) -> QueryHandle {
        self.state.lock().queries.push(sql);
        finished(Outcome::Done { rows: 0 })
    }
    fn kill_session(&self, _: u64) -> QueryHandle {
        finished(Outcome::Done { rows: 0 })
    }
    fn session(
        &self,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Box<dyn Driver>, DbError>> + Send + '_>,
    > {
        let state = self.state.clone();
        Box::pin(async move { Ok(Box::new(StubSession { state }) as Box<dyn Driver>) })
    }
    fn catalog(&self) -> Option<&dyn Catalog> {
        Some(&self.catalog)
    }
}

fn col(name: &str, ty: &str, nullable: bool, pk: bool, auto: bool) -> StructColumn {
    StructColumn {
        name: name.into(),
        type_name: ty.into(),
        nullable,
        default: None,
        primary_key: pk,
        auto_increment: auto,
        comment: None,
        extra: None,
    }
}

fn saved_conn(id: &str, kind: DbKind) -> SavedConnection {
    SavedConnection {
        kind,
        id: id.into(),
        name: id.into(),
        host: "127.0.0.1".into(),
        port: 3306,
        user: "u".into(),
        database: Some("shop".into()),
        tls: Default::default(),
        allow_legacy_certs: false,
        program: None,
        color: None,
        icon: None,
        env: Env::Dev,
        read_only: false,
        ssh: None,
        mcp: None,
    }
}

fn open_with_stub(
    cx: &mut TestAppContext,
    id: &str,
    kind: DbKind,
    schema: &str,
    table: &str,
    cols: Vec<StructColumn>,
) -> (
    gpui_kit::AnyWindowHandle,
    gpui_kit::Entity<crate::shell::Locus>,
    Arc<SyncMutex<SharedState>>,
) {
    let (drv, state) = StubDriver::new(kind, cols);
    let (h, view) = locus(cx, 1300., vec![saved_conn(id, kind)], &[id], Some(id));
    in_window(cx, h, |window, cx| {
        view.update(cx, |l, cx| {
            *l.pool.slot(id).try_lock().unwrap() =
                Some(Arc::new(DriverHandle::from_driver(kind, drv)));
            l.open_structure(id.into(), schema.into(), table.into(), window, cx);
        });
    });
    for _ in 0..4 {
        frame(cx, h);
    }
    (h, view, state)
}

#[gpui_kit::test]
fn mysql_edit_name_and_type_updates_pending_bar_and_view_sql(cx: &mut TestAppContext) {
    let cols = vec![
        col("id", "int", false, true, true),
        col("title", "varchar(255)", false, false, false),
    ];
    let (h, _, _) = open_with_stub(cx, "m1", DbKind::Mysql, "shop", "items", cols);

    // No pending bar initially.
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-pending-bar").is_none());
        // Click second row's Name cell + press Enter to edit inline.
        w.click("st-col-name-2", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        w.press("enter", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-col-edit-input").is_some());
        w.press("ctrl-a", cx);
        w.input("heading", cx);
        w.press("enter", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }

    // Now edit Type cell via dropdown + custom text.
    in_window(cx, h, |w, cx| {
        w.click("st-col-type-2", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        w.press("enter", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-col-type-input").is_some());
        w.click("st-col-type-drop", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-col-type-menu").is_some());
        w.input("text", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        w.press("enter", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        assert_eq!(w.find("st-col-type-input").value(), Some("TEXT"));
        // Edit free text custom length and commit with Enter.
        w.press("ctrl-a", cx);
        w.input("varchar(64)", cx);
        w.press("enter", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }

    // Pending bar shows 1 modified; View SQL shows ALTER statement read-only.
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-pending-bar").is_some());
        assert!(w.try_find("st-pill-modified").is_some());
        let expected_pending = t!("structure.pending_count", n = "1").into_owned();
        assert!(!text_named(w, &expected_pending).is_empty());
        w.click("st-view-sql", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-apply-sql").is_some());
        assert!(w.try_find("st-apply-exec").is_none());
        assert!(
            !text_named(
                w,
                "ALTER TABLE `shop`.`items` CHANGE COLUMN `title` `heading` varchar(64) NOT NULL;"
            )
            .is_empty(),
            "View SQL displays expected ALTER statement"
        );
        w.click("st-apply-cancel", cx);
    });
    frame(cx, h);

    // Esc cancels inline edit without applying changes.
    in_window(cx, h, |w, cx| {
        w.click("st-col-name-2", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        w.press("enter", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        w.press("ctrl-a", cx);
        w.input("should_cancel", cx);
        w.press("escape", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, _| {
        assert!(!text_named(w, "heading").is_empty());
        assert!(text_named(w, "should_cancel").is_empty());
    });
}

#[gpui_kit::test]
fn add_row_delete_undo_and_discard(cx: &mut TestAppContext) {
    let cols = vec![
        col("id", "int", false, true, true),
        col("title", "varchar(255)", false, false, false),
    ];
    let (h, _, _) = open_with_stub(cx, "m1", DbKind::Mysql, "shop", "items", cols);

    // Click `+ Add column` row -> starts inline name editing immediately.
    in_window(cx, h, |w, cx| {
        w.click("st-add-row", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-col-edit-input").is_some());
        w.input("notes", cx);
        w.press("enter", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-pill-added").is_some());
        assert!(!text_named(w, "notes").is_empty());

        // Open row 2's `⋯` menu and delete it.
        w.click("st-col-menu-2", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        let del_lbl = t!("structure.menu_delete").into_owned();
        let center = text_named(w, &del_lbl)[0].bounds().center();
        w.pointer_down(center, MouseButton::Left, cx);
        w.pointer_up(center, MouseButton::Left, cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-pill-deleted").is_some());
        assert!(w.try_find("st-col-undo-2").is_some());

        // Undo restore removes the deleted pill.
        w.click("st-col-undo-2", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-pill-deleted").is_none());
        assert!(w.try_find("st-col-undo-2").is_none());

        // Discard resets all working copy edits and hides the pending bar.
        w.click("st-discard", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, _| {
        assert!(w.try_find("st-pending-bar").is_none());
        assert!(text_named(w, "notes").is_empty());
    });
}

#[gpui_kit::test]
fn sqlite_pre_disables_existing_type_and_nullable(cx: &mut TestAppContext) {
    let cols = vec![
        col("id", "INTEGER", false, true, true),
        col("name", "TEXT", true, false, false),
    ];
    let (h, _, _) = open_with_stub(cx, "s1", DbKind::Sqlite, "main", "items", cols);

    in_window(cx, h, |w, cx| {
        assert_eq!(w.find("st-col-null-2").disabled(), Some(true));
        // Trying to edit disabled type cell does nothing.
        w.click("st-col-type-2", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        w.press("enter", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-col-type-input").is_none());
        // Name cell IS editable on SQLite.
        w.click("st-col-name-2", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        w.press("enter", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, _| {
        assert!(w.try_find("st-col-edit-input").is_some());
    });
}

#[gpui_kit::test]
fn apply_postgres_runs_transaction_on_session_and_reloads(cx: &mut TestAppContext) {
    let cols = vec![
        col("id", "integer", false, true, true),
        col("title", "varchar(255)", true, false, false),
    ];
    let (h, view, state) = open_with_stub(cx, "p1", DbKind::Postgres, "public", "items_tx", cols);

    in_window(cx, h, |_, cx| {
        view.update(cx, |l, cx| {
            let tab = l.active_tab(cx);
            tab.update(cx, |t, cx| {
                if let Some(s) = t.structure.as_mut() {
                    s.editor.rows[1].col.name = "heading".into();
                    s.editor.rows[1].col.type_sql = "text".into();
                }
                t.sync_structure_dirty(cx);
                cx.notify();
            });
        });
    });
    for _ in 0..2 {
        frame(cx, h);
    }

    in_window(cx, h, |w, cx| {
        w.click("st-apply", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }

    // Update stub catalog columns so post-apply reload returns updated structure.
    state.lock().structure.columns[1].name = "heading".into();
    state.lock().structure.columns[1].type_name = "text".into();

    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-apply-warnings").is_some());
        w.click("st-apply-exec", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        if w.try_find("confirm-run").is_some() {
            w.click("confirm-run", cx);
        }
    });
    for _ in 0..6 {
        frame(cx, h);
    }

    assert_eq!(
        state.lock().session_queries,
        vec![
            "BEGIN",
            r#"ALTER TABLE "public"."items_tx" RENAME COLUMN "title" TO "heading""#,
            r#"ALTER TABLE "public"."items_tx" ALTER COLUMN "heading" TYPE text"#,
            "COMMIT",
        ]
    );
    in_window(cx, h, |w, _| {
        assert!(w.try_find("st-pending-bar").is_none());
        assert!(!text_named(w, "heading").is_empty());
    });
}

#[gpui_kit::test]
fn apply_failure_rolls_back_and_keeps_working_copy(cx: &mut TestAppContext) {
    let cols = vec![
        col("id", "integer", false, true, true),
        col("a", "text", true, false, false),
    ];
    let (h, view, state) = open_with_stub(cx, "p1", DbKind::Postgres, "public", "items_fail", cols);
    state.lock().fail_on_contains = Some("TYPE integer".into());

    in_window(cx, h, |_, cx| {
        view.update(cx, |l, cx| {
            let tab = l.active_tab(cx);
            tab.update(cx, |t, cx| {
                if let Some(s) = t.structure.as_mut() {
                    s.editor.rows[1].col.name = "a_new".into();
                    s.editor.rows[1].col.type_sql = "integer".into();
                }
                t.sync_structure_dirty(cx);
                cx.notify();
            });
        });
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        w.click("st-apply", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        w.click("st-apply-exec", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, cx| {
        if w.try_find("confirm-run").is_some() {
            w.click("confirm-run", cx);
        }
    });
    for _ in 0..5 {
        frame(cx, h);
    }

    assert_eq!(
        state.lock().session_queries,
        vec![
            "BEGIN",
            r#"ALTER TABLE "public"."items_fail" RENAME COLUMN "a" TO "a_new""#,
            r#"ALTER TABLE "public"."items_fail" ALTER COLUMN "a_new" TYPE integer"#,
            "ROLLBACK",
        ]
    );
    // Working copy stays modified so the user can fix it.
    in_window(cx, h, |w, _| {
        assert!(w.try_find("st-pending-bar").is_some());
    });
}

#[gpui_kit::test]
fn unsaved_guard_on_close_tab_and_refresh(cx: &mut TestAppContext) {
    let cols = vec![
        col("id", "int", false, true, true),
        col("title", "text", true, false, false),
    ];
    let (h, view, _) = open_with_stub(cx, "m1", DbKind::Mysql, "shop", "items", cols);

    in_window(cx, h, |_, cx| {
        view.update(cx, |l, cx| {
            let tab = l.active_tab(cx);
            tab.update(cx, |t, cx| {
                if let Some(s) = t.structure.as_mut() {
                    s.editor.rows[1].col.name = "heading".into();
                }
                t.sync_structure_dirty(cx);
                cx.notify();
            });
        });
    });
    for _ in 0..2 {
        frame(cx, h);
    }

    // Refresh while dirty asks before discarding; Cancel preserves edits.
    in_window(cx, h, |w, cx| {
        w.click("st-refresh", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-guard-cancel").is_some());
        assert!(w.try_find("st-guard-discard").is_some());
        w.click("st-guard-cancel", cx);
    });
    frame(cx, h);
    in_window(cx, h, |window, cx| {
        assert!(window.try_find("st-pending-bar").is_some());
        // Attempt closing tab -> guard dialog opens.
        view.update(cx, |l, cx| {
            let id = l.active_tab(cx).read(cx).id.clone();
            l.close_tab(&id, window, cx);
        });
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        assert!(w.try_find("st-guard-discard").is_some());
        w.click("st-guard-discard", cx);
    });
    for _ in 0..2 {
        frame(cx, h);
    }

    // Tab was closed and replaced with a fresh blank query tab.
    in_window(cx, h, |_, cx| {
        assert!(view.read(cx).active_tab(cx).read(cx).structure.is_none());
    });
}

#[gpui_kit::test]
fn changed_type_widening_shows_full_new_value_and_no_destructive_warning(cx: &mut TestAppContext) {
    let cols = vec![
        col("id", "int", false, true, true),
        col("title", "varchar(100)", true, false, false),
    ];
    let (h, view, _) = open_with_stub(cx, "m1", DbKind::Mysql, "shop", "items_widen", cols);

    in_window(cx, h, |_, cx| {
        view.update(cx, |l, cx| {
            let tab = l.active_tab(cx);
            tab.update(cx, |t, cx| {
                if let Some(s) = t.structure.as_mut() {
                    s.editor.rows[1].col.type_sql = "VARCHAR(255)".into();
                }
                t.sync_structure_dirty(cx);
                cx.notify();
            });
        });
    });
    for _ in 0..2 {
        frame(cx, h);
    }

    in_window(cx, h, |w, cx| {
        // New value keeps full width priority and is never truncated away by old value.
        let new_bounds = text_named(w, "VARCHAR(255)")[0].bounds();
        assert!(f32::from(new_bounds.size.width) > 40.);
        w.click("st-apply", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, _| {
        assert!(
            w.try_find("st-apply-warnings").is_none(),
            "pure widening varchar(100) -> VARCHAR(255) must not show destructive warning"
        );
        assert_ne!(w.find("st-apply-exec").disabled(), Some(true));
    });
}

#[gpui_kit::test]
fn apply_dialog_disables_execute_when_plan_has_unsupported_changes(cx: &mut TestAppContext) {
    let mut gen_col = col("g", "int", true, false, false);
    gen_col.extra = Some("VIRTUAL GENERATED".into());
    let cols = vec![col("id", "int", false, true, true), gen_col];
    let (h, view, _) = open_with_stub(cx, "m1", DbKind::Mysql, "shop", "items_unsup", cols);

    in_window(cx, h, |_, cx| {
        view.update(cx, |l, cx| {
            let tab = l.active_tab(cx);
            tab.update(cx, |t, cx| {
                if let Some(s) = t.structure.as_mut() {
                    // Modifying a MySQL generated column -> unsupported GeneratedColumn,
                    // plus an added column -> non-empty statements.
                    s.editor.rows[1].col.type_sql = "bigint".into();
                    s.editor.append_new_row();
                    s.editor.rows.last_mut().unwrap().col.name = "c".into();
                }
                t.sync_structure_dirty(cx);
                cx.notify();
            });
        });
    });
    for _ in 0..2 {
        frame(cx, h);
    }

    in_window(cx, h, |w, cx| {
        w.click("st-apply", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, _| {
        assert!(w.try_find("st-apply-unsupported").is_some());
        assert_eq!(w.find("st-apply-exec").disabled(), Some(true));
    });
}

#[test]
fn a_column_change_is_confirmed_as_alter_whatever_its_sql() {
    use locus_core::query::types::StatementKind;
    for sql in [
        "ALTER TABLE t DROP COLUMN a",
        "DECLARE @df0 sysname = (SELECT 1)\nEXEC(@sql0)",
        "EXEC sp_rename 't.a', 'b', 'COLUMN'",
    ] {
        let c = super::classify_change(sql);
        assert_eq!(c.keyword, "ALTER", "{sql}");
        assert!(c.writes && c.kind == StatementKind::Ddl, "{sql}");
    }
}
