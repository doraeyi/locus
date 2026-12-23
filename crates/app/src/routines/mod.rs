//! Source tabs: the stored source of a package, procedure, function,
//! trigger, type or event, edited in the SQL editor and saved back with
//! "Compile" (Oracle) / "Save to database". The SQL and parsing live in
//! `locus_core::query::types::routine`; this file runs it through the normal query path and
//! the Production gate.
use crate::shell::scale::*;
use crate::shell::*;
use crate::ui::bartext::bar_text;
use locus_core::connection::db::{
    Cell, DbObjectKind, Driver, Outcome, QueryEvent, QueryHandle, QueryOptions,
};
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::DbKind;
use locus_core::query::types::{CompileError, Part, routine};
use locus_core::query::types::{Dialect, Row, Stmt};
use std::collections::HashMap;
use std::rc::Rc;

mod locate;
mod mysql_save;
mod ops;
mod parts;
#[cfg(test)]
mod tests;

/// Which object a Source tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRef {
    pub conn_id: String,
    pub schema: String,
    pub kind: DbObjectKind,
    pub name: String,
    pub dialect: Dialect,
    pub mariadb: bool,
}

/// State of a Source tab (kept on its `QueryTab`).
pub struct Source {
    pub r: SourceRef,
    pub part: Part,
    /// Editor text of the part that is not shown.
    pub hidden: HashMap<Part, String>,
    /// Source as the server had it when opened or last saved: the base of
    /// the "changed by someone else" check.
    /// A part is missing until it is known.
    pub opened: HashMap<Part, String>,
    /// Editor text of a part as loaded or last compiled / saved. A part whose
    /// text differs has unsaved edits.
    pub saved: HashMap<Part, String>,
    /// Oracle `ALL_OBJECTS.STATUS` per part.
    pub status: HashMap<Part, String>,
    /// Of the last compile; `line` / `col` are places in the editor's text.
    pub errors: Vec<CompileError>,
    pub busy: bool,
    /// Result of the last compile / save: (ok, text).
    pub note: Option<(bool, String)>,
    /// Every part, its baseline and the status were read from the server (a
    /// restored tab starts without them).
    pub loaded: bool,
    owner: WeakEntity<Locus>,
}

/// `None` for engines without stored routines (SQLite: its triggers are shown as DDL).
pub fn dialect_of(kind: DbKind) -> Option<Dialect> {
    locus_core::connection::engine::spec(kind).routine_dialect
}

/// Runs one statement with bound parameters and returns its rows as text.
async fn fetch(driver: &dyn Driver, s: Stmt) -> Result<Vec<Row>, DbError> {
    rows_of(driver.execute(s.sql, s.params, QueryOptions::default())).await
}

/// The rows of a running query as text.
async fn rows_of(mut h: QueryHandle) -> Result<Vec<Row>, DbError> {
    let mut cols = 0;
    let mut rows = Vec::new();
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Columns(c) => cols = c.len(),
            QueryEvent::Batch(b) => {
                for r in 0..b.rows() {
                    rows.push(
                        (0..cols)
                            .map(|c| match b.cell(r, c) {
                                Cell::Null => None,
                                Cell::Text(s) => Some(s.to_string()),
                                Cell::Bytes(x) => Some(String::from_utf8_lossy(x).into_owned()),
                            })
                            .collect(),
                    );
                }
            }
            QueryEvent::Finished(Outcome::Failed(e)) => return Err(e),
            QueryEvent::Finished(_) => break,
            _ => {}
        }
    }
    Ok(rows)
}

/// Sends one statement as text (no parameters: a body may hold `?`).
async fn run_text(driver: &dyn Driver, sql: String) -> Result<(), DbError> {
    let mut h = driver.query(sql, QueryOptions::default());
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
    Err(DbError::new(
        ErrorKind::Internal,
        "the statement never finished",
    ))
}

/// The current source of one part, as an editable CREATE statement.
pub async fn read_source(
    driver: Arc<DriverHandle>,
    r: SourceRef,
    part: Part,
) -> Result<String, DbError> {
    match r.dialect {
        Dialect::Oracle => {
            let s = routine::oracle_source_stmt(&r.schema, r.kind, &r.name, part)
                .ok_or_else(|| DbError::new(ErrorKind::Internal, "not a stored program unit"))?;
            Ok(routine::oracle_source_text(
                &fetch(&*driver, s).await?,
                &r.schema,
            ))
        }
        Dialect::Mysql | Dialect::Postgres | Dialect::Mssql => {
            let fut = driver.catalog().map(|c| c.ddl(&r.schema, r.kind, &r.name));
            let ddl = match fut {
                Some(f) => f.await?,
                None => return Err(DbError::new(ErrorKind::Internal, "no catalog")),
            };
            Ok(match r.dialect {
                Dialect::Mysql => routine::mysql_qualify(&ddl, &r.schema, r.kind),
                Dialect::Mssql => routine::mssql_source(&ddl, &r.schema, &r.name),
                _ => routine::postgres_source(&ddl, r.kind),
            })
        }
    }
}

async fn read_status(driver: &DriverHandle, r: &SourceRef) -> HashMap<Part, String> {
    let mut out = HashMap::new();
    let Some(s) = (r.dialect == Dialect::Oracle)
        .then(|| routine::oracle_status_stmt(&r.schema, r.kind, &r.name))
        .flatten()
    else {
        return out;
    };
    if let Ok(rows) = fetch(driver, s).await {
        for row in rows {
            let ty = row.first().cloned().flatten().unwrap_or_default();
            let st = row.get(1).cloned().flatten().unwrap_or_default();
            let part = if ty.ends_with("BODY") {
                Part::Body
            } else {
                Part::Spec
            };
            out.insert(part, st);
        }
    }
    out
}

struct Opened {
    parts: HashMap<Part, String>,
    status: HashMap<Part, String>,
}

/// The parts an object of this kind has.
fn parts_of(r: &SourceRef) -> &'static [Part] {
    if routine::has_body(r.dialect, r.kind) {
        &[Part::Spec, Part::Body]
    } else {
        &[Part::Spec]
    }
}

async fn read_all(driver: Arc<DriverHandle>, r: SourceRef) -> Result<Opened, DbError> {
    let mut parts = HashMap::new();
    for p in parts_of(&r) {
        parts.insert(*p, read_source(driver.clone(), r.clone(), *p).await?);
    }
    let status = read_status(&driver, &r).await;
    Ok(Opened { parts, status })
}

struct Saved {
    /// The CREATE was stored but does not compile (Oracle).
    with_errors: bool,
    errors: Vec<CompileError>,
    status: HashMap<Part, String>,
    fresh: HashMap<Part, String>,
}

async fn save(
    driver: Arc<DriverHandle>,
    r: SourceRef,
    part: Part,
    plan: routine::SavePlan,
) -> Result<Saved, mysql_save::Failed> {
    let mut with_errors = false;
    let mut statements = plan.statements;
    if !plan.atomic && statements.len() == 2 {
        let (create, drop) = (statements.remove(1), statements.remove(0));
        mysql_save::save(&driver, &r, drop, create).await?;
    }
    for sql in statements {
        match run_text(&*driver, sql).await {
            Ok(()) => {}
            Err(e)
                if r.dialect == Dialect::Oracle && routine::is_compiled_with_errors(&e.message) =>
            {
                with_errors = true
            }
            Err(e) => return Err(e.into()),
        }
    }
    let mut errors = Vec::new();
    if r.dialect == Dialect::Oracle
        && let Some(s) = routine::oracle_errors_stmt(&r.schema, r.kind, &r.name, part)
    {
        errors = routine::parse_errors(&fetch(&*driver, s).await?);
    }
    let status = read_status(&driver, &r).await;
    // Both parts: compiling one can change the other's status and source.
    let mut fresh = HashMap::new();
    for p in parts_of(&r) {
        if let Ok(f) = read_source(driver.clone(), r.clone(), *p).await {
            fresh.insert(*p, f);
        }
    }
    Ok(Saved {
        with_errors: with_errors || errors.iter().any(|e| !e.warning),
        errors,
        status,
        fresh,
    })
}

// ---- the tab ---------------------------------------------------------------

impl QueryTab {
    fn editor_text(&self, cx: &App) -> String {
        self.editor.read(cx).state.read(cx).value().to_string()
    }

    fn set_editor_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.doc.baseline = text.clone();
        let state = self.editor.read(cx).state.clone();
        state.update(cx, |s, cx| s.set_value(text, window, cx));
    }

    fn goto_error(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(src) = &self.routine else { return };
        let Some(e) = src.errors.get(ix) else { return };
        let line = e.line.saturating_sub(1);
        let col = e.col.saturating_sub(1);
        let state = self.editor.read(cx).state.clone();
        state.update(cx, |s, cx| {
            s.set_cursor_position(
                gpui_kit::component::input::Position::new(line, col),
                window,
                cx,
            )
        });
        state.read(cx).focus_handle(cx).focus(window, cx);
    }

    /// Toolbar above the editor of a Source tab.
    pub(crate) fn render_routine_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let src = self.routine.as_ref()?;
        let t = crate::shell::theme::tokens(cx);
        let mut bar = h_flex()
            .id("src-bar")
            .flex_none()
            .gap(px(S4))
            .px(px(S5))
            .py(px(S2))
            .items_center()
            .text_size(text_rem(TX_SM))
            .border_b_1()
            .border_color(t.ln)
            .child(
                crate::shell::icons::icon("script")
                    .xsmall()
                    .text_color(t.tx3),
            )
            .child(
                bar_text(format!("{}.{}", src.r.schema, src.r.name), TX_SM, cx)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(
                bar_text(
                    crate::connections::objects::kind_label(src.r.kind),
                    TX_SM,
                    cx,
                )
                .text_color(t.tx3),
            );
        if let Some(st) = src.status.get(&src.part) {
            let bad = st != "VALID";
            let (bg, fg) = badge_colors(t, bad);
            let label = if bad {
                t!("routines.invalid")
            } else {
                t!("routines.valid")
            };
            bar = bar.child(
                h_flex()
                    .id("src-status")
                    .flex_none()
                    .items_center()
                    .px(px(S3))
                    .py(px(S1))
                    .rounded(px(R_XS))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(bg)
                    .text_color(fg)
                    .child(bar_text(label.into_owned(), TX_XS, cx))
                    .test_support(),
            );
        }
        if routine::has_body(src.r.dialect, src.r.kind) {
            let me = cx.entity().downgrade();
            let item = |part: Part, label: String, id: &'static str| {
                let me = me.clone();
                crate::shell::seg::SegItem::new(
                    id,
                    label,
                    src.part == part,
                    Rc::new(move |_, window, cx| {
                        let _ = me.update(cx, |t, cx| t.switch_part(part, window, cx));
                    }),
                )
            };
            bar = bar.child(crate::shell::seg::seg(
                vec![
                    item(Part::Spec, t!("routines.spec").into_owned(), "src-spec"),
                    item(Part::Body, t!("routines.body").into_owned(), "src-body"),
                ],
                cx,
            ));
        }
        bar = bar
            .child(div().flex_1())
            .children(src.note.as_ref().map(|(ok, text)| {
                div()
                    .max_w(px(360.))
                    .truncate()
                    .text_color(if *ok { t.grn_text } else { t.red_text })
                    .child(text.clone())
            }));
        let label = if src.r.dialect == Dialect::Oracle {
            t!("routines.compile")
        } else {
            t!("routines.save")
        };
        let busy = src.busy;
        bar = bar
            .child(
                btn::icon("src-reload", Icon::new(IconName::RefreshCw))
                    .disabled(busy)
                    .tooltip(t!("routines.reload").to_string())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if !busy {
                            cx.emit(TabEvent::ReloadSource);
                        }
                    })),
            )
            .child(
                btn::primary("src-compile")
                    .loading(busy)
                    .label(label.into_owned())
                    .on_click(cx.listener(move |_, _, _, cx| {
                        if !busy {
                            cx.emit(TabEvent::CompileSource);
                        }
                    })),
            );
        Some(bar.test_support().into_any_element())
    }

    /// Error list under the editor of a Source tab (replaces the results).
    pub(crate) fn render_routine_errors(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let src = self.routine.as_ref()?;
        let t = crate::shell::theme::tokens(cx);
        if src.errors.is_empty() {
            // The toolbar cuts a long failure; here it is whole.
            if let Some((false, text)) = &src.note {
                return Some(
                    div()
                        .id("src-message")
                        .size_full()
                        .overflow_y_scroll()
                        .p(px(S5))
                        .text_size(text_rem(TX_SM))
                        .text_color(t.red_text)
                        .whitespace_normal()
                        .child(text.clone())
                        .test_support()
                        .into_any_element(),
                );
            }
            let invalid = src.status.get(&src.part).is_some_and(|s| s != "VALID");
            let text = if invalid {
                // Broken before this tab compiled it: its errors were not read.
                t!("routines.invalid_hint")
            } else if src.dialect_is_oracle() {
                t!("routines.no_errors")
            } else {
                t!("routines.save_hint")
            };
            return Some(crate::query::tab::empty(text.into_owned(), cx));
        }
        let mut list = v_flex()
            .id("src-errors")
            .size_full()
            .overflow_y_scroll()
            .text_size(text_rem(TX_SM));
        list =
            list.child(
                div().px(px(S5)).py(px(S2)).text_color(t.tx3).child(
                    t!("routines.errors_title", n = src.errors.len().to_string()).into_owned(),
                ),
            );
        for (ix, e) in src.errors.iter().enumerate() {
            list = list.child(
                h_flex()
                    .id(("src-err", ix))
                    .gap(px(S4))
                    .px(px(S5))
                    .py(px(S1))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.hv))
                    .child(
                        Icon::new(if e.warning {
                            IconName::TriangleAlert
                        } else {
                            IconName::CircleX
                        })
                        .xsmall()
                        .flex_none()
                        .text_color(if e.warning {
                            t.yel_text
                        } else {
                            t.red_text
                        }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(72.))
                            .font_family(crate::shell::theme::ui_mono(cx))
                            .text_color(t.tx3)
                            .child(format!("{}:{}", e.line, e.col)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .child(e.text.clone()),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.goto_error(ix, window, cx)),
                    ),
            );
        }
        Some(list.into_any_element())
    }
}

/// Background and text of the VALID / INVALID badge: a tint of the status colour
/// under its text colour.
fn badge_colors(t: &crate::shell::theme::Tokens, bad: bool) -> (Hsla, Hsla) {
    if bad {
        (t.red.opacity(0.12), t.red_text)
    } else {
        (t.grn.opacity(0.12), t.grn_text)
    }
}

impl Source {
    fn dialect_is_oracle(&self) -> bool {
        self.r.dialect == Dialect::Oracle
    }
}

// ---- restoring Source / Structure tabs after a restart ------------------------

/// `DbObjectKind` from the debug name stored in `spaces.json`.
fn kind_from_name(s: &str) -> Option<DbObjectKind> {
    use DbObjectKind::*;
    [
        Table,
        View,
        MaterializedView,
        Index,
        Sequence,
        Procedure,
        Function,
        Package,
        Trigger,
        Event,
        Synonym,
        Type,
        Extension,
    ]
    .into_iter()
    .find(|k| format!("{k:?}") == s)
}

impl QueryTab {
    /// The object a Source / Structure tab shows, for `spaces.json`.
    pub fn obj_ref(&self, cx: &App) -> Option<locus_core::workspace::spaces::ObjRef> {
        use locus_core::workspace::spaces::{ObjRef, ObjTab};
        if let Some(s) = &self.routine {
            return Some(ObjRef {
                tab: ObjTab::Source,
                schema: s.r.schema.clone(),
                kind: format!("{:?}", s.r.kind),
                name: s.r.name.clone(),
                source: Some(self.source_data(s, cx)),
            });
        }
        self.structure.as_ref().map(|s| ObjRef {
            tab: ObjTab::Structure,
            schema: s.r.schema.clone(),
            kind: "Table".into(),
            name: s.r.table.clone(),
            source: None,
        })
    }
}

impl Locus {
    /// Gives a tab restored from `spaces.json` its Source / Structure state
    /// back (called by `make_tab`). The editor text is the one saved with the
    /// tab, so unsaved edits survive; the rest is read from the server when the
    /// connection is open.
    pub(crate) fn attach_object(
        &mut self,
        tab: &Entity<QueryTab>,
        data: &TabData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use locus_core::workspace::spaces::ObjTab;
        let (Some(o), Some(conn_id)) = (data.obj.as_ref(), data.conn_id.clone()) else {
            return;
        };
        match o.tab {
            ObjTab::Structure => {
                let r = crate::structure::StructureRef {
                    conn_id,
                    schema: o.schema.clone(),
                    table: o.name.clone(),
                };
                let state = tab.read(cx).editor.read(cx).state.clone();
                state.update(cx, |s, cx| s.set_readonly(true, cx));
                let dialect = self.structure_dialect(&r.conn_id);
                tab.update(cx, |t, cx| {
                    t.structure = Some(crate::structure::Structure::new(r, dialect, cx))
                });
                self.load_structure(tab.clone(), false, window, cx);
            }
            ObjTab::Source => {
                let Some(kind) = kind_from_name(&o.kind) else {
                    return;
                };
                let Some(conn) = self.conns.iter().find(|c| c.id == conn_id).cloned() else {
                    return;
                };
                let Some(dialect) = dialect_of(conn.kind).filter(|d| routine::editable(*d, kind))
                else {
                    return;
                };
                let mariadb = self
                    .conn_version(&conn_id)
                    .is_some_and(|v| v.contains("MariaDB"));
                let r = SourceRef {
                    conn_id,
                    schema: o.schema.clone(),
                    kind,
                    name: o.name.clone(),
                    dialect,
                    mariadb,
                };
                let owner = cx.entity().downgrade();
                tab.update(cx, |t, _| {
                    t.routine = Some(Source::restored(r, data, o.source.as_ref(), owner));
                });
                self.watch_source(tab, window, cx);
            }
        }
    }
}
