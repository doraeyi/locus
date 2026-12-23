//! Structure tabs: the editable structure of one table or view (columns,
//! indexes, foreign keys both ways, triggers, checks, DDL), like TablePlus /
//! DataGrip. Data comes from `Catalog::structure` and `Catalog::ddl`
//! (`db_core::struct_sql`), cached per connection and table until the tab's
//! Refresh. Column changes are planned by `locus_core::query::alter_columns`
//! and executed through the Production gate.
use crate::shell::*;
use crate::ui::input;
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::input::TextareaState;
use locus_core::connection::db::{
    DbError, DbObjectKind, Driver as _, ErrorKind, Outcome, QueryEvent, QueryOptions,
    TableStructure,
};
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::DbKind;
use locus_core::query::alter_columns::Plan;
use locus_core::util::copyfmt::Dialect;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

pub(crate) mod columns_editor;
#[cfg(test)]
mod tests;
pub(crate) mod type_picker;
mod ui;

/// Rows the catalog may return per section.
const CAP: u32 = 500;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StructureRef {
    pub conn_id: String,
    pub schema: String,
    pub table: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Columns,
    Indexes,
    ForeignKeys,
    Triggers,
    Checks,
    Ddl,
}

pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(String),
}

pub struct Structure {
    pub r: StructureRef,
    pub section: Section,
    pub data: Load<Arc<TableStructure>>,
    pub ddl: Load<String>,
    /// Sideways scroll of the structure tables (the name column stays put).
    pub hscroll: ScrollHandle,
    pub(crate) editor: columns_editor::ColumnsEditor,
    pub(crate) grid_focus: FocusHandle,
}

impl Structure {
    pub(crate) fn new(r: StructureRef, dialect: Dialect, cx: &App) -> Self {
        Self {
            section: last_section(&r),
            r,
            data: Load::Loading,
            ddl: Load::Loading,
            hscroll: Default::default(),
            editor: columns_editor::ColumnsEditor {
                dialect,
                ..Default::default()
            },
            grid_focus: cx.focus_handle(),
        }
    }
}

/// The section last chosen per table, so a reopened tab comes back to it (this run only).
fn last_sections() -> &'static Mutex<HashMap<StructureRef, Section>> {
    static C: OnceLock<Mutex<HashMap<StructureRef, Section>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

pub(crate) fn remember_section(r: &StructureRef, s: Section) {
    last_sections().lock().insert(r.clone(), s);
}

pub(crate) fn last_section(r: &StructureRef) -> Section {
    last_sections()
        .lock()
        .get(r)
        .copied()
        .unwrap_or(Section::Columns)
}

type Entry = (Arc<TableStructure>, Result<String, String>);

fn cache() -> &'static Mutex<HashMap<StructureRef, Entry>> {
    static C: OnceLock<Mutex<HashMap<StructureRef, Entry>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Reads the structure and the DDL (table first, then view).
async fn read(
    driver: Arc<locus_core::connection::driver::DriverHandle>,
    r: StructureRef,
) -> Result<Entry, locus_core::connection::db::DbError> {
    let cat = driver.catalog().ok_or_else(|| {
        locus_core::connection::db::DbError::new(
            locus_core::connection::db::ErrorKind::Internal,
            "no catalog",
        )
    })?;
    let st = cat.structure(&r.schema, &r.table, CAP).await?;
    let ddl = match cat.ddl(&r.schema, DbObjectKind::Table, &r.table).await {
        Ok(d) => Ok(d),
        Err(_) => cat
            .ddl(&r.schema, DbObjectKind::View, &r.table)
            .await
            .map_err(|e| e.message),
    };
    Ok((Arc::new(st), ddl))
}

async fn drain_query(mut h: locus_core::connection::db::QueryHandle) -> Result<(), DbError> {
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Finished(Outcome::Failed(e)) => return Err(e),
            QueryEvent::Finished(Outcome::Cancelled) => {
                return Err(DbError::new(ErrorKind::Internal, "cancelled"));
            }
            QueryEvent::Finished(_) => return Ok(()),
            _ => {}
        }
    }
    Err(DbError::new(ErrorKind::Internal, "driver closed"))
}

/// Runs `plan.statements`. When `plan.transactional`, pins one session via
/// `driver.session()` and runs `BEGIN` (`BEGIN TRANSACTION` for SQL Server),
/// statements, and `COMMIT` (rolling back on failure). If the driver does not
/// support pinned sessions, runs sequentially and returns `Ok(false)` (non-atomic).
async fn execute_alter_plan(driver: &DriverHandle, plan: &Plan) -> Result<bool, DbError> {
    if plan.transactional
        && let Ok(session) = driver.session().await
    {
        let begin = if driver.engine_kind() == DbKind::SqlServer {
            "BEGIN TRANSACTION"
        } else {
            "BEGIN"
        };
        drain_query(session.query(begin.into(), QueryOptions::default())).await?;
        for sql in &plan.statements {
            if let Err(e) = drain_query(session.query(sql.clone(), QueryOptions::default())).await {
                let _ =
                    drain_query(session.query("ROLLBACK".into(), QueryOptions::default())).await;
                return Err(e);
            }
        }
        if let Err(e) = drain_query(session.query("COMMIT".into(), QueryOptions::default())).await {
            let _ = drain_query(session.query("ROLLBACK".into(), QueryOptions::default())).await;
            return Err(e);
        }
        return Ok(true);
    }
    for sql in &plan.statements {
        drain_query(driver.query(sql.clone(), QueryOptions::default())).await?;
    }
    Ok(false)
}

/// A planned column change for the confirmation. SQL Server needs batches (`DECLARE ..`)
/// and procedures (`EXEC sp_rename ..`) for some: they alter the table all the same.
fn classify_change(sql: &str) -> locus_core::query::types::Classified {
    let mut c = locus_core::query::types::classify(sql);
    if matches!(c.keyword.as_str(), "DECLARE" | "EXEC") {
        c.kind = locus_core::query::types::StatementKind::Ddl;
        c.keyword = "ALTER".into();
        c.writes = true;
    }
    c
}

impl Locus {
    /// Opens (or shows) the Structure tab of a table or view.
    pub(crate) fn open_structure(
        &mut self,
        conn_id: String,
        schema: String,
        table: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let schema = if schema.is_empty() {
            self.default_schema(&conn_id).unwrap_or_default()
        } else {
            schema
        };
        let r = StructureRef {
            conn_id: conn_id.clone(),
            schema,
            table,
        };
        let found = self
            .space()
            .tabs
            .iter()
            .find(|t| t.read(cx).structure.as_ref().is_some_and(|s| s.r == r))
            .cloned();
        if let Some(t) = found {
            let id = t.read(cx).id.clone();
            return self.show_tab(&id, window, cx);
        }
        self.ensure_conn_in_space(&conn_id, cx);
        let mut data = self.blank_tab(Some(conn_id), cx);
        data.title = Some(r.table.clone());
        let dialect = self.structure_dialect(&r.conn_id);
        let caps = self.structure_mysql_caps(&r.conn_id);
        let driver = self.pool.open_driver(&r.conn_id);
        let tab = self.make_tab(&data, window, cx);
        let state = tab.read(cx).editor.read(cx).state.clone();
        state.update(cx, |s, cx| s.set_readonly(true, cx));
        tab.update(cx, |t, cx| {
            t.driver = driver;
            let mut st = Structure::new(r, dialect, cx);
            st.editor.flavor = caps.flavor;
            st.editor.rename_column = caps.rename_column;
            t.structure = Some(st);
        });
        let s = self.space_mut();
        s.add_tab(tab.clone(), cx);
        s.show_alone(&data.id, cx);
        self.sync_space_conns(self.active_space, cx);
        self.schedule_save(cx);
        self.load_structure(tab, false, window, cx);
        cx.notify();
    }

    /// Fills the tab from the cache, or from the server (`force` = Refresh).
    pub(crate) fn load_structure(
        &mut self,
        tab: Entity<QueryTab>,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(r) = tab.read(cx).structure.as_ref().map(|s| s.r.clone()) else {
            return;
        };
        let dialect = self.structure_dialect(&r.conn_id);
        let caps = self.structure_mysql_caps(&r.conn_id);
        if !force && let Some(hit) = cache().lock().get(&r).cloned() {
            let driver = self.pool.open_driver(&r.conn_id);
            tab.update(cx, |t, cx| {
                if let Some(d) = driver {
                    t.driver = Some(d);
                }
                t.set_structure(dialect, caps, Ok(hit), window, cx);
            });
            self.ensure_pg_udts_loaded(&tab, window, cx);
            return;
        }
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            // A tab restored at startup: the connection opens later (first run or
            // tree click). Wait for it instead of failing for good.
            if !force && !r.conn_id.is_empty() {
                tab.update(cx, |t, cx| {
                    if let Some(s) = t.structure.as_mut() {
                        s.data = Load::Loading;
                        s.ddl = Load::Loading;
                    }
                    cx.notify();
                });
                cx.spawn_in(window, async move |this, cx| {
                    for _ in 0..600 {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(1))
                            .await;
                        let Ok(ready) =
                            this.update(cx, |this, _| this.pool.open_driver(&r.conn_id).is_some())
                        else {
                            return;
                        };
                        if ready {
                            let _ = this.update_in(cx, |this, window, cx| {
                                this.load_structure(tab.clone(), false, window, cx)
                            });
                            return;
                        }
                        if tab.update(cx, |t, _| t.structure.is_none()) {
                            return;
                        }
                    }
                    // Gave up (the connection was never opened): say so, Refresh tries again.
                    let _ = tab.update_in(cx, |t, window, cx| {
                        t.set_structure(
                            dialect,
                            caps,
                            Err(t!("error.no_connection").into_owned()),
                            window,
                            cx,
                        )
                    });
                })
                .detach();
                return;
            }
            tab.update(cx, |t, cx| {
                t.set_structure(
                    dialect,
                    caps,
                    Err(t!("error.no_connection").into_owned()),
                    window,
                    cx,
                )
            });
            return;
        };
        let dialect = crate::results::ui::dialect_of(Some(&driver));
        tab.update(cx, |t, cx| {
            t.driver = Some(driver.clone());
            if let Some(s) = t.structure.as_mut() {
                s.data = Load::Loading;
                s.ddl = Load::Loading;
            }
            cx.notify();
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = read(driver, r.clone()).await;
            if let Ok(e) = &res {
                cache().lock().insert(r.clone(), e.clone());
            }
            let caps = this
                .update(cx, |this, _| this.structure_mysql_caps(&r.conn_id))
                .unwrap_or(caps);
            let _ = tab.update_in(cx, |t, window, cx| {
                t.set_structure(dialect, caps, res.map_err(|e| e.message), window, cx)
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.ensure_pg_udts_loaded(&tab, window, cx);
            });
        })
        .detach();
    }

    pub(crate) fn ensure_pg_udts_loaded(
        &self,
        tab: &Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((conn_id, need)) = tab.read(cx).structure.as_ref().map(|s| {
            (
                s.r.conn_id.clone(),
                s.editor.dialect == Dialect::Postgres
                    && s.editor.cached_udts.is_none()
                    && !s.editor.udt_loading,
            )
        }) else {
            return;
        };
        if !need {
            return;
        }
        let Some(driver) = self.pool.open_driver(&conn_id) else {
            return;
        };
        tab.update(cx, |t, _| {
            if let Some(s) = t.structure.as_mut() {
                s.editor.udt_loading = true;
            }
        });
        let weak_tab = tab.downgrade();
        cx.spawn_in(window, async move |_, cx| {
            let udts = type_picker::fetch_pg_user_types(&driver).await;
            let _ = weak_tab.update(cx, |t, cx| {
                let picker_list = t.structure.as_mut().and_then(|s| {
                    s.editor.udt_loading = false;
                    s.editor.cached_udts = Some(udts.clone());
                    match &s.editor.editing {
                        Some(columns_editor::ActiveCellEdit::Type { picker, .. }) => {
                            Some(picker.list.clone())
                        }
                        _ => None,
                    }
                });
                if let Some(list) = picker_list
                    && !udts.is_empty()
                {
                    let udts = udts;
                    list.update(cx, |l, cx| {
                        l.delegate_mut().set_user_types(udts);
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn request_refresh_structure(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !tab.read(cx).has_structure_changes() {
            self.load_structure(tab, true, window, cx);
            return;
        }
        self.confirm_discard_structure(
            tab.clone(),
            window,
            cx,
            Rc::new(move |wb, window, cx| wb.load_structure(tab.clone(), true, window, cx)),
        );
    }

    pub(crate) fn confirm_discard_structure(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
        on_discard: crate::prod::Cont,
    ) {
        let table = tab
            .read(cx)
            .structure
            .as_ref()
            .map(|s| s.r.table.clone())
            .unwrap_or_default();
        self.confirm_discard(
            t!("structure.unsaved_title").into_owned(),
            t!("structure.unsaved_body", table = table).into_owned(),
            on_discard,
            window,
            cx,
        );
    }

    /// Asks before unsaved work is thrown away; `on_discard` runs when the user agrees.
    pub(crate) fn confirm_discard(
        &mut self,
        title: String,
        body: String,
        on_discard: crate::prod::Cont,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity().downgrade();
        window.open_pop_dialog(cx, move |dialog, _, _| {
            let me = me.clone();
            let on_discard = on_discard.clone();
            dialog.title(title.clone()).w(px(scale::W_DLG_S)).child(
                v_flex()
                    .gap(px(scale::S5))
                    .child(
                        div()
                            .text_size(scale::text_rem(scale::TX_BASE))
                            .whitespace_normal()
                            .child(body.clone()),
                    )
                    .child(
                        h_flex()
                            .gap(px(scale::S4))
                            .items_center()
                            .child(div().flex_1())
                            .child(
                                btn::secondary("st-guard-cancel")
                                    .label(t!("common.cancel").to_string())
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                btn::danger("st-guard-discard")
                                    .label(t!("structure.discard").to_string())
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let _ = me.update(cx, |this, cx| {
                                            on_discard(this, window, cx);
                                        });
                                    }),
                            ),
                    ),
            )
        });
    }

    pub(crate) fn open_structure_sql_dialog(
        &mut self,
        tab: Entity<QueryTab>,
        read_only: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (r, dialect, plan_res) = {
            let tr = tab.read(cx);
            let Some(s) = tr.structure.as_ref() else {
                return;
            };
            let driver = self
                .pool
                .open_driver(&s.r.conn_id)
                .or_else(|| tr.driver.clone());
            let quote: Box<dyn Fn(&str) -> String> = match driver {
                Some(d) => Box::new(move |n| d.quote_identifier(n)),
                None => Box::new(move |n| columns_editor::default_quote(s.editor.dialect, n)),
            };
            (
                s.r.clone(),
                s.editor.dialect,
                s.editor.plan(&s.r.schema, &s.r.table, &*quote),
            )
        };
        let Ok(plan) = plan_res else {
            return;
        };
        let sql_text = plan
            .statements
            .iter()
            .map(|s| format!("{s};"))
            .collect::<Vec<_>>()
            .join("\n");
        let sql_state = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(12)
                .default_value(sql_text.clone())
        });
        let warnings: Vec<String> = plan
            .destructive
            .iter()
            .map(columns_editor::destructive_text)
            .collect();
        let unsupported: Vec<String> = plan
            .unsupported
            .iter()
            .map(|u| {
                format!(
                    "{}: {}",
                    u.column,
                    columns_editor::unsupported_text(&u.reason)
                )
            })
            .collect();
        let tx_note = if plan.transactional {
            t!("structure.apply_tx_note").into_owned()
        } else {
            t!("structure.apply_non_tx_note").into_owned()
        };
        let can_exec = !read_only && !plan.statements.is_empty() && plan.unsupported.is_empty();
        let has_destructive = !warnings.is_empty();
        let title = if read_only {
            t!("structure.sql_preview_title", table = r.table.clone()).into_owned()
        } else {
            t!("structure.apply_title", table = r.table.clone()).into_owned()
        };
        let _ = dialect;
        let me = cx.entity().downgrade();
        window.open_pop_dialog(cx, move |dialog, _, cx| {
            let t = crate::shell::theme::tokens(cx);
            let mut body = v_flex()
                .gap(px(scale::S5))
                .child(
                    div()
                        .id("st-apply-sql")
                        .test_support()
                        .test_text(sql_text.clone())
                        .font_family(cx.theme().mono_font_family.clone())
                        .child(input::area(&sql_state).readonly(true).h(px(220.))),
                )
                .child(
                    div()
                        .text_size(scale::text_rem(scale::TX_SM))
                        .text_color(t.tx3)
                        .child(tx_note.clone()),
                );
            if !warnings.is_empty() {
                let mut box_el = v_flex()
                    .id("st-apply-warnings")
                    .test_support()
                    .gap(px(scale::S2))
                    .px(px(scale::S5))
                    .py(px(scale::S4))
                    .rounded(px(scale::R_MD))
                    .border_1()
                    .border_color(t.red)
                    .bg(t.red.opacity(0.08));
                for w in &warnings {
                    box_el = box_el.child(
                        h_flex()
                            .gap(px(scale::S3))
                            .items_center()
                            .child(
                                crate::shell::icons::icon("warn")
                                    .size(px(14.))
                                    .text_color(t.red_text),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(scale::text_rem(scale::TX_SM))
                                    .text_color(t.red_text)
                                    .whitespace_normal()
                                    .child(w.clone()),
                            ),
                    );
                }
                body = body.child(box_el);
            }
            if !unsupported.is_empty() {
                let mut box_el = v_flex()
                    .id("st-apply-unsupported")
                    .test_support()
                    .gap(px(scale::S2))
                    .px(px(scale::S5))
                    .py(px(scale::S4))
                    .rounded(px(scale::R_MD))
                    .border_1()
                    .border_color(t.yel)
                    .bg(t.yel.opacity(0.08));
                for u in &unsupported {
                    box_el = box_el.child(
                        div()
                            .text_size(scale::text_rem(scale::TX_SM))
                            .text_color(t.yel_text)
                            .whitespace_normal()
                            .child(u.clone()),
                    );
                }
                body = body.child(box_el);
            }
            let copy_text = sql_text.clone();
            let exec_btn = if !read_only {
                let mut b = if has_destructive {
                    btn::danger("st-apply-exec")
                } else {
                    btn::primary("st-apply-exec")
                };
                let (me, r, tab, plan) = (me.clone(), r.clone(), tab.clone(), plan.clone());
                b = b
                    .label(t!("structure.execute").to_string())
                    .disabled(!can_exec)
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let (r, tab, plan) = (r.clone(), tab.clone(), plan.clone());
                        let _ = me.update(cx, |this, cx| {
                            this.gate_alter_columns(r, tab, plan, window, cx)
                        });
                    });
                Some(b)
            } else {
                None
            };
            dialog.title(title.clone()).w(px(scale::W_DLG_M)).child(
                body.child(
                    h_flex()
                        .gap(px(scale::S4))
                        .items_center()
                        .child(
                            btn::secondary("st-copy-sql")
                                .label(t!("structure.copy_sql").to_string())
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_text.clone(),
                                    ));
                                    crate::shell::toast::show(
                                        t!("structure.sql_copied").to_string(),
                                        cx,
                                    );
                                }),
                        )
                        .child(div().flex_1())
                        .child(
                            btn::secondary("st-apply-cancel")
                                .label(
                                    t!(if read_only {
                                        "structure.close"
                                    } else {
                                        "common.cancel"
                                    })
                                    .to_string(),
                                )
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .children(exec_btn),
                ),
            )
        });
    }

    fn gate_alter_columns(
        &mut self,
        r: StructureRef,
        tab: Entity<QueryTab>,
        plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conn) = self.conns.iter().find(|c| c.id == r.conn_id).cloned() else {
            return;
        };
        let preview = plan.statements.join(";\n");
        let classified = plan.statements.iter().map(|s| classify_change(s)).collect();
        let go: crate::prod::Cont = Rc::new(move |wb, window, cx| {
            wb.run_alter_columns(r.clone(), tab.clone(), plan.clone(), window, cx)
        });
        self.gate(
            crate::prod::Gated {
                tab: None,
                conn,
                classified,
                preview,
                go,
            },
            window,
            cx,
        );
    }

    fn run_alter_columns(
        &mut self,
        r: StructureRef,
        tab: Entity<QueryTab>,
        plan: Plan,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = execute_alter_plan(&driver, &plan).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.after_run(&r.conn_id, cx);
                // Outside a transaction the statements before a failed one stay.
                if res.is_ok() || !plan.transactional {
                    this.objects
                        .update(cx, |o, cx| o.refresh_after_ddl(&r.conn_id, cx));
                }
                match res {
                    Ok(atomic) => {
                        let msg = if plan.transactional && !atomic {
                            format!(
                                "{} {}",
                                t!("structure.apply_done"),
                                t!("structure.apply_non_atomic_warn")
                            )
                        } else {
                            t!("structure.apply_done").into_owned()
                        };
                        crate::shell::toast::show(msg, cx);
                        this.load_structure(tab, true, window, cx);
                    }
                    Err(e) => crate::shell::toast::show(
                        t!("structure.apply_failed", msg = e.message).to_string(),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }

    pub(crate) fn structure_mysql_caps(
        &self,
        conn_id: &str,
    ) -> locus_core::query::alter_columns::MysqlCaps {
        let ver = self.conn_version(conn_id);
        locus_core::query::alter_columns::MysqlCaps::from_version(ver.as_deref())
    }

    pub(crate) fn sync_structure_mysql_caps(&self, conn_id: &str, cx: &mut App) {
        let caps = self.structure_mysql_caps(conn_id);
        let tabs: Vec<Entity<QueryTab>> = self
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter().cloned())
            .collect();
        for tab in tabs {
            if tab
                .read(cx)
                .structure
                .as_ref()
                .is_some_and(|s| s.r.conn_id == conn_id)
            {
                tab.update(cx, |t, cx| {
                    if let Some(s) = t.structure.as_mut() {
                        s.editor.set_mysql_caps(caps);
                        cx.notify();
                    }
                });
            }
        }
    }

    pub(crate) fn structure_dialect(&self, conn_id: &str) -> locus_core::util::copyfmt::Dialect {
        if let Some(driver) = self.pool.open_driver(conn_id) {
            return crate::results::ui::dialect_of(Some(&driver));
        }
        self.conns
            .iter()
            .find(|c| c.id == conn_id)
            .map(|c| locus_core::connection::engine::spec(c.kind).copy_dialect)
            .unwrap_or(locus_core::util::copyfmt::Dialect::Mysql)
    }
}

impl QueryTab {
    fn set_structure(
        &mut self,
        dialect: locus_core::util::copyfmt::Dialect,
        caps: locus_core::query::alter_columns::MysqlCaps,
        res: Result<Entry, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.editor.read(cx).state.clone();
        let Some(s) = self.structure.as_mut() else {
            return;
        };
        s.editor.flavor = caps.flavor;
        s.editor.rename_column = caps.rename_column;
        let mut ddl_text = None;
        match res {
            Err(e) => {
                s.data = Load::Failed(e.clone());
                s.ddl = Load::Failed(e);
            }
            Ok((st, ddl)) => {
                s.editor.reseed(dialect, &st);
                s.data = Load::Ready(st);
                s.ddl = match ddl {
                    Ok(d) => {
                        ddl_text = Some(d.clone());
                        Load::Ready(d)
                    }
                    Err(e) => Load::Failed(e),
                };
            }
        }
        self.doc.modified = false;
        if let Some(d) = ddl_text {
            state.update(cx, |st, cx| {
                st.set_readonly(false, cx);
                st.set_value(d, window, cx);
                st.set_readonly(true, cx);
            });
        }
        cx.notify();
    }
}
