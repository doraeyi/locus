use super::joinedit::{OriginPlan, key_plan, plan_origins};
use super::*;
use crate::ui::input;

impl QueryTab {
    // ---- editability -----------------------------------------------------

    pub(super) fn check_editable(&mut self, cx: &mut Context<Self>) {
        let Some(driver) = self.driver.clone() else {
            return;
        };
        let single_result = self.out.results.len() == 1;
        let conn = self
            .conn_id
            .as_ref()
            .and_then(|id| self.space_conns.iter().find(|c| &c.id == id));
        let default_db = conn.and_then(|c| c.database.clone());
        let conn_read_only = conn.is_some_and(|c| c.refuses_writes());
        for r in &self.out.results {
            self.check_result_editable(
                r.table.clone(),
                &driver,
                &default_db,
                single_result,
                conn_read_only,
                cx,
            );
        }
    }

    /// Decides whether one result grid is editable (single table, keys known, the
    /// connection takes writes) and wires its foreign-key navigation; the column list
    /// from the catalog arrives asynchronously.
    fn check_result_editable(
        &self,
        table: Entity<TableState<ResultGrid>>,
        driver: &Arc<locus_core::connection::driver::DriverHandle>,
        default_db: &Option<String>,
        single_result: bool,
        conn_read_only: bool,
        cx: &mut Context<Self>,
    ) {
        let cols = table.read(cx).delegate().rs.columns().to_vec();
        if cols.is_empty() {
            return;
        }
        let reason = |key: &str| Some(t!(key).into_owned());
        if driver.is_oracle() {
            table.update(cx, |t, cx| {
                t.delegate_mut().read_only_reason = reason("edit.ro_oracle");
                cx.notify();
            });
            return;
        }
        let mut origins: Vec<_> = cols.iter().map(|c| c.origin.clone()).collect();
        // Drivers without column origins (sidecar): a plain single-table
        // SELECT names its table; columns are then taken by name.
        if single_result
            && origins.iter().all(Option::is_none)
            && let Some(tr) = locus_core::query::types::single_table(self.base_sql())
            && let Some(schema) = tr.schema.clone().or_else(|| default_db.clone())
        {
            origins = cols
                .iter()
                .map(|c| {
                    Some(locus_core::connection::db::ColumnOrigin {
                        schema: schema.clone(),
                        table: tr.table.clone(),
                        column: c.name.clone(),
                    })
                })
                .collect();
        }
        // An empty schema is a column of a derived table: not editable. Columns of
        // several tables are edited table by table (`joinedit.rs`).
        match plan_origins(&origins) {
            OriginPlan::Expression => {
                table.update(cx, |t, cx| {
                    t.delegate_mut().read_only_reason = reason("edit.ro_expression");
                    cx.notify();
                });
                return;
            }
            OriginPlan::Joined { groups, loose } => {
                self.check_joined(table, driver, groups, loose, conn_read_only, cx);
                return;
            }
            OriginPlan::Single => {}
        }
        let o = origins[0].clone().unwrap();
        let col_names: Vec<String> = origins
            .iter()
            .map(|x| x.as_ref().unwrap().column.clone())
            .collect();
        // Foreign-key navigation: same single-table check, keys of that schema.
        if let Some(fk_fut) = driver.catalog().map(|c| c.foreign_keys(&o.schema)) {
            let ctx = crate::results::grid::FkCtx {
                schema: o.schema.clone(),
                table: o.table.clone(),
                cols: col_names.clone(),
                fks: Vec::new(),
                out_cols: vec![false; col_names.len()],
                driver: driver.clone(),
                dialect: crate::results::ui::dialect_of(Some(driver)),
            };
            table.update(cx, |t, _| t.delegate_mut().fk = vec![ctx]);
            let table = table.clone();
            cx.spawn(async move |_, cx| {
                if let Ok(fks) = fk_fut.await {
                    table.update(cx, |t, cx| {
                        t.delegate_mut().set_fks(0, fks);
                        cx.notify();
                    });
                }
            })
            .detach();
        }
        // A read-only connection would refuse the edits only when they are applied:
        // say so now. Foreign-key navigation above still works, it only reads.
        if conn_read_only {
            table.update(cx, |t, cx| {
                t.delegate_mut().read_only_reason = reason("edit.ro_connection");
                cx.notify();
            });
            return;
        }
        let Some(catalog_fut) = driver.catalog().map(|c| c.columns(&o.schema, &o.table)) else {
            table.update(cx, |t, cx| {
                t.delegate_mut().read_only_reason = Some(t!("edit.ro_no_catalog").into_owned());
                cx.notify();
            });
            return;
        };
        let d = driver.clone();
        cx.spawn(async move |_, cx| {
            let res = catalog_fut.await;
            table.update(cx, |t, cx| {
                let g = t.delegate_mut();
                match res {
                    Err(e) => {
                        g.read_only_reason =
                            Some(t!("edit.ro_catalog_error", msg = e.message).into_owned())
                    }
                    Ok(info) => set_edit_target(g, &info, &col_names, &d, &o),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// A message from a result grid: open a foreign-key lookup in a new tab, or redraw the
    /// footer (selection numbers).
    pub(super) fn grid_up(&mut self, m: crate::results::grid::GridUp, cx: &mut Context<Self>) {
        use crate::results::grid::GridUp;
        match m {
            GridUp::Open(sql) => {
                if let Some(conn_id) = self.conn_id.clone() {
                    cx.emit(TabEvent::OpenTable { conn_id, sql });
                }
            }
            GridUp::Stats => cx.notify(),
            GridUp::Col(a) => self.col_act(a, cx),
            GridUp::ColMenu(menu, pos) => self.show_grid_menu(menu, pos, cx),
        }
    }

    // ---- apply staged edits ---------------------------------------------

    /// The staged statements Apply would send (empty when nothing is staged).
    pub fn staged_statements(&self, cx: &App) -> Vec<Statement> {
        self.current_table()
            .map(|t| t.read(cx).delegate().statements())
            .unwrap_or_default()
    }

    /// Sends the staged edits. Only the shell calls this, after the
    /// Production gate (`TabEvent::ApplyRequest`).
    pub fn apply_edits(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = self.current_table().cloned() else {
            return;
        };
        let Some(driver) = self.driver.clone() else {
            return;
        };
        let stmts = table.read(cx).delegate().statements();
        if stmts.is_empty() || self.ap.applying || self.busy(cx) {
            return;
        }
        self.ap.applying = true;
        self.ap.error = None;
        let tx = self.tx.manual().then(|| {
            (
                self.txn.for_next_run(self.tx.open),
                !self.tx.open,
                self.conn_id.clone().unwrap_or_default(),
            )
        });
        // A connection edit while this Apply runs makes the session it pins stale.
        let epoch = self.txn.settings_epoch;
        let task = cx.spawn_in(window, async move |this, cx| {
            let res = match tx {
                // Manual mode: the edits join the tab's transaction; nothing commits.
                Some((session, begin, conn_id)) => {
                    let n = stmts.len() as u32;
                    let session = match session {
                        Some(s) => Ok(s),
                        None => locus_core::query::txn::TxSession::open(&driver, &conn_id)
                            .await
                            .map_err(|e| e.message),
                    };
                    match session {
                        Ok(s) => {
                            let res = locus_core::query::apply::apply_in_tx(
                                &*s.driver, s.engine, begin, stmts,
                            )
                            .await;
                            // A failed statement can end the transaction on SQL Server.
                            let ended = res.is_err() && s.still_open().await == Some(false);
                            let _ = this.update(cx, |t, cx| {
                                t.txn.pin(s, epoch);
                                if begin {
                                    t.tx.began(Instant::now());
                                    t.txn.note = None;
                                    t.tx_watch(cx);
                                }
                                if res.is_ok() {
                                    t.tx.applied(n, Instant::now());
                                }
                                if ended {
                                    t.note_server_rollback(cx);
                                }
                                cx.notify();
                            });
                            res
                        }
                        Err(e) => Err(e),
                    }
                }
                None => locus_core::query::apply::apply(driver, stmts).await,
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.ap.applying = false;
                this.ap.task = None;
                cx.emit(TabEvent::ApplyDone);
                match res {
                    Ok(()) => {
                        // Show what is stored now (generated keys, defaults, triggers).
                        table.update(cx, |t, _| t.delegate_mut().discard());
                        let _ = window;
                        cx.emit(TabEvent::Rerun);
                    }
                    Err(e) => this.ap.error = Some(e),
                }
                cx.notify();
            });
        });
        self.ap.task = Some(task);
        cx.notify();
    }

    pub fn preview_edits(&self, window: &mut Window, cx: &mut App) {
        let Some(table) = self.current_table() else {
            return;
        };
        let stmts = table.read(cx).delegate().statements();
        let engine = self.driver.as_ref().map(|d| d.engine_kind());
        let text = preview_text(&stmts, engine.unwrap_or_default(), self.tx.manual());
        let state = cx.new(|cx| {
            gpui_kit::component::input::TextareaState::new(window, cx)
                .rows(14)
                .default_value(text)
        });
        window.open_pop_dialog(cx, move |dialog, _, cx| {
            dialog
                .title(t!("edit.preview_title").to_string())
                .w(px(760.))
                .child(
                    v_flex()
                        .gap(px(sc::S4))
                        .child(
                            div()
                                .text_size(sc::text_rem(sc::TX_BASE))
                                .text_color(cx.theme().muted_foreground)
                                .child(t!("edit.preview_note").to_string()),
                        )
                        .child(input::area(&state).readonly(true).h(px(320.))),
                )
        });
    }

    // ---- grid keys --------------------------------------------------------

    /// The grid in front, when it (or its cell editor) has focus.
    pub(super) fn focused_table(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<Entity<TableState<ResultGrid>>> {
        let table = self.current_table()?.clone();
        table
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx)
            .then_some(table)
    }

    /// A cell of the focused grid is being edited.
    pub fn grid_editing(&self, window: &Window, cx: &App) -> bool {
        self.focused_table(window, cx)
            .is_some_and(|t| t.read(cx).delegate().is_editing())
    }

    /// Esc in a cell edit: drop the edit, keep the grid focused.
    pub fn grid_cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = self.focused_table(window, cx) else {
            return;
        };
        table.update(cx, |t, cx| t.delegate_mut().cancel_edit(cx));
        table.read(cx).focus_handle(cx).focus(window, cx);
    }

    /// The focused grid, when it is not editing a cell (the cell editor keeps its keys).
    pub(super) fn grid_for_keys(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<Entity<TableState<ResultGrid>>> {
        self.focused_table(window, cx)
            .filter(|t| !t.read(cx).delegate().is_editing())
    }

    /// Ctrl+Shift+C: the column name(s) of the selection.
    pub(super) fn grid_copy_columns(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(table) = self.grid_for_keys(window, cx) else {
            return false;
        };
        let sel = table.read(cx).selection();
        let g = table.read(cx).delegate();
        let cols = g.rs.columns();
        let names: Vec<String> = match (g.range_bounds(), sel) {
            (Some((_, cs)), _) => cs
                .filter_map(|c| cols.get(c).map(|x| x.name.clone()))
                .collect(),
            (None, TableSelection::Cell(_, c) | TableSelection::Column(c)) => cols
                .get(c)
                .map(|x| vec![x.name.clone()])
                .unwrap_or_default(),
            _ => cols.iter().map(|x| x.name.clone()).collect(),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(names.join(", ")));
        true
    }

    /// Ctrl+C: the range, else the cell / row / column, as TSV.
    pub(super) fn grid_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.grid_for_keys(window, cx) else {
            return false;
        };
        let g = table.read(cx).delegate();
        if let Some(text) = g.copy_selected_rows().or_else(|| g.copy_range()) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            return true;
        }
        let sel = table.read(cx).selection();
        let g = table.read(cx).delegate();
        let n = g.rs.columns().len();
        let text = match sel {
            TableSelection::Cell(r, c) => Some(g.copy_rows_tsv(&[r], c..c + 1)),
            TableSelection::Row(r) => Some(g.copy_rows_tsv(&[r], 0..n)),
            TableSelection::Column(c) => {
                Some(g.copy_rows_tsv(&(0..g.rows_count_all()).collect::<Vec<_>>(), c..c + 1))
            }
            TableSelection::None => None,
        };
        let Some(text) = text else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    /// Shift+arrow: grow the range from the selected cell.
    pub(super) fn grid_extend(
        &mut self,
        dr: isize,
        dc: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(table) = self.grid_for_keys(window, cx) else {
            return false;
        };
        let from = match table.read(cx).selection() {
            TableSelection::Cell(r, c) => (r, c),
            TableSelection::Row(r) => (r, 0),
            _ => (0, 0),
        };
        table.update(cx, |t, cx| {
            let end = t.delegate_mut().extend_range(from, dr, dc);
            t.delegate_mut().range_changed(cx);
            t.scroll_to_row(end.0, cx);
            cx.notify();
        });
        true
    }

    /// Delete: mark the rows picked in the row-number gutter for deletion (or restore them).
    pub(super) fn grid_delete_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.grid_for_keys(window, cx) else {
            return false;
        };
        let g = table.read(cx).delegate();
        if !g.rows_editable() || g.rows_selected() == 0 || self.ap.applying {
            return false;
        }
        table.update(cx, |t, cx| {
            t.delegate_mut().delete_selected();
            cx.notify();
        });
        cx.notify();
        true
    }

    /// F2 / Enter on a cell: edit it, or open the viewer when read-only.
    pub(super) fn grid_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.grid_for_keys(window, cx) else {
            return false;
        };
        let TableSelection::Cell(r, c) = table.read(cx).selection() else {
            return false;
        };
        table.update(cx, |t, cx| {
            if t.delegate().can_edit(r, c) {
                t.delegate_mut().start_edit(r, c, window, cx);
            } else {
                open_viewer(t.delegate(), r, c, window, cx);
            }
        });
        true
    }

    /// Shift+Enter on a cell whose value has a line break: its popup with the whole value.
    pub(super) fn grid_show_value(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(table) = self.grid_for_keys(window, cx) else {
            return false;
        };
        let TableSelection::Cell(r, c) = table.read(cx).selection() else {
            return false;
        };
        if !table.read(cx).delegate().cell_has_break(r, c) {
            return false;
        }
        table.update(cx, |t, cx| {
            t.delegate_mut().toggle_value_popup(r, c, window, cx)
        });
        true
    }

    /// The grid's key handlers (context `Grid`, see `shell::keymap`). A key that
    /// does not apply goes on to the table's own bindings.
    pub(super) fn grid_actions(el: Div, cx: &mut Context<Self>) -> Div {
        use crate::shell::keymap::act;
        fn done(handled: bool, cx: &mut App) {
            if !handled {
                cx.propagate();
            }
        }
        el.key_context("Grid")
            .on_action(cx.listener(|this, _: &act::GridCopy, w, cx| {
                let h = this.grid_copy(w, cx);
                done(h, cx)
            }))
            .on_action(cx.listener(|this, _: &act::GridCopyColumns, w, cx| {
                let h = this.grid_copy_columns(w, cx);
                done(h, cx)
            }))
            .on_action(cx.listener(|this, _: &act::GridExtendUp, w, cx| {
                let h = this.grid_extend(-1, 0, w, cx);
                done(h, cx)
            }))
            .on_action(cx.listener(|this, _: &act::GridExtendDown, w, cx| {
                let h = this.grid_extend(1, 0, w, cx);
                done(h, cx)
            }))
            .on_action(cx.listener(|this, _: &act::GridExtendLeft, w, cx| {
                let h = this.grid_extend(0, -1, w, cx);
                done(h, cx)
            }))
            .on_action(cx.listener(|this, _: &act::GridExtendRight, w, cx| {
                let h = this.grid_extend(0, 1, w, cx);
                done(h, cx)
            }))
            .on_action(cx.listener(|this, _: &act::GridShowValue, w, cx| {
                let h = this.grid_show_value(w, cx);
                done(h, cx)
            }))
            .on_action(cx.listener(|this, _: &act::GridEdit, w, cx| {
                let h = this.grid_edit(w, cx);
                done(h, cx)
            }))
            .on_action(cx.listener(|this, _: &act::GridDeleteRows, w, cx| {
                let h = this.grid_delete_rows(w, cx);
                done(h, cx)
            }))
    }
}

/// Keys, quoting and the reason (if any) a result cannot be edited, from the table's columns.
fn set_edit_target(
    g: &mut ResultGrid,
    info: &[locus_core::connection::db::ColumnInfo],
    names: &[String],
    d: &Arc<locus_core::connection::driver::DriverHandle>,
    o: &locus_core::connection::db::ColumnOrigin,
) {
    match key_plan(info, names, d.is_sqlite(), &o.table, false) {
        Err(why) => g.read_only_reason = Some(why),
        Ok(key) => {
            let quoted_table = format!(
                "{}.{}",
                d.quote_identifier(&o.schema),
                d.quote_identifier(&o.table)
            );
            let quoted_columns: Vec<String> = names.iter().map(|n| d.quote_identifier(n)).collect();
            g.targets = vec![EditTarget {
                schema: o.schema.clone(),
                table: o.table.clone(),
                cols: (0..names.len()).collect(),
                key_names: key.iter().map(|&k| names[k].clone()).collect(),
                insert_defaults: locus_core::query::apply::insert_defaults_sql(
                    d.engine_kind(),
                    &quoted_table,
                    &quoted_columns[key[0]],
                ),
                key,
                quoted_table,
                quoted_columns,
            }];
            g.writable = true;
            g.read_only_reason = None;
        }
    }
}
