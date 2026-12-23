//! Manual transactions of a query tab: the state after each run, Commit /
//! Rollback, the idle warning, the header controls and the Commit /
//! Rollback / Cancel prompt that closing, switching or quitting goes through.
//! The state machine is `locus_core::query::txn`.
use crate::shell::*;
use locus_core::query::txn::{Effect, Ended, TxMode, TxState};
use std::time::Instant;

const LOG: locus_log::Logger = locus_log::scoped!("txn");

impl QueryTab {
    /// The paused statement is given up: what follows it in the script never runs.
    pub(crate) fn tx_given_up(&mut self) {
        let at = self.out.messages.len();
        if let Some((_, classes)) = &mut self.txn.run {
            classes.truncate(at + 1);
        }
    }

    /// Back to Auto-commit once the transaction a script brought itself has ended.
    /// Dropping the session closes its connection.
    pub(crate) fn tx_settle(&mut self) {
        if self.tx.settle() {
            self.txn.session = None;
            self.txn.note = None;
            self.txn.idle_task = None;
        }
    }

    /// Updates the transaction after a run on the pinned session ended.
    pub(crate) fn tx_after_run(
        &mut self,
        outcome: &locus_core::connection::db::Outcome,
        cx: &mut Context<Self>,
    ) {
        if let locus_core::connection::db::Outcome::Failed(e) = outcome
            && e.kind == ErrorKind::Connect
            && !self.tx.open
        {
            self.txn.session = None;
        }
        let Some((engine, classes)) = self.txn.run.take() else {
            return;
        };
        let now = Instant::now();
        let was_open = self.tx.open;
        let k = self.out.messages.len().min(classes.len());
        let effect = match outcome {
            locus_core::connection::db::Outcome::Done { .. } => {
                for c in &classes {
                    self.tx.statement_done(engine, c, now);
                }
                Effect::None
            }
            // The CREATE ran (and committed); only its code has errors.
            locus_core::connection::db::Outcome::Failed(e)
                if locus_core::query::types::routine::is_compiled_with_errors(&e.message) =>
            {
                for c in &classes {
                    self.tx.statement_done(engine, c, now);
                }
                Effect::None
            }
            locus_core::connection::db::Outcome::Failed(e) => {
                for c in &classes[..k] {
                    self.tx.statement_done(engine, c, now);
                }
                self.tx.statement_failed(engine, e, now)
            }
            locus_core::connection::db::Outcome::Cancelled => {
                for c in &classes[..k] {
                    self.tx.statement_done(engine, c, now);
                }
                // Rows were left unread at the row cap: the statement itself counts as run,
                // except that PostgreSQL undoes a stopped INSERT .. RETURNING.
                let read_only = classes
                    .get(k)
                    .is_none_or(|c| c.kind == locus_core::query::types::StatementKind::Select);
                if self.out.truncated.is_some()
                    && (read_only || engine != locus_core::connection::store::DbKind::Postgres)
                {
                    Effect::None
                } else {
                    self.tx.statement_cancelled(engine, classes.get(k), now)
                }
            }
        };
        // PostgreSQL refuses everything but ROLLBACK now. The script brought its own
        // transaction and failed as a whole, so do that for the user; dropping the
        // session in `tx_settle` rolls back.
        if self.tx.adopted && self.tx.aborted && !was_open {
            locus_log::info!(
                LOG => "txn aborted script rolled back conn={} tab={}",
                self.conn_id.as_deref().unwrap_or(""),
                self.id
            );
            self.tx.rolled_back();
            crate::shell::toast::show(t!("txn.note_script_rolled_back").into_owned(), cx);
            cx.notify();
            return;
        }
        // The script ended without ending its transaction: say so, and watch it.
        // On SQL Server only the server knows (below).
        let left_open = self.tx.adopted && self.tx.open && !was_open;
        let mssql = engine == locus_core::connection::store::DbKind::SqlServer;
        if left_open && !mssql {
            crate::shell::toast::show(t!("txn.note_left_open").into_owned(), cx);
        }
        if left_open {
            self.tx_watch(cx);
        }
        let conn = self.conn_id.as_deref().unwrap_or("");
        self.txn.note = match (effect, self.tx.ended) {
            (Effect::Lost, _) => {
                locus_log::info!(LOG => "txn lost conn={} tab={}", conn, self.id);
                self.txn.session = None;
                let msg = t!("txn.note_lost").into_owned();
                crate::shell::toast::show(msg.clone(), cx);
                Some(msg)
            }
            (Effect::RolledBack, _) => {
                locus_log::info!(LOG => "txn server_rolled_back conn={} tab={}", conn, self.id);
                let msg = t!("txn.note_server_rollback").into_owned();
                crate::shell::toast::show(msg.clone(), cx);
                Some(msg)
            }
            (Effect::Aborted, _) => {
                locus_log::warn!(LOG => "txn aborted conn={} tab={}", conn, self.id);
                Some(t!("txn.note_aborted").into_owned())
            }
            (Effect::StatementUndone, _) => Some(t!("txn.note_statement_undone").into_owned()),
            (_, Some(Ended::ImplicitCommit)) if !self.tx.open => {
                locus_log::info!(LOG => "txn implicit_commit conn={} tab={}", conn, self.id);
                Some(t!("txn.note_ddl").into_owned())
            }
            (_, Some(Ended::Typed)) if !self.tx.open => {
                locus_log::info!(LOG => "txn ended_by_sql conn={} tab={}", conn, self.id);
                Some(t!("txn.note_typed").into_owned())
            }
            _ if self.tx.open => self.txn.note.take().filter(|_| self.tx.aborted),
            _ => None,
        };
        // SQL Server keeps the transaction after a cancelled or failed
        // statement unless the server ended it (XACT_ABORT ON, severe
        // errors): ask it instead of assuming.
        if mssql
            && self.tx.open
            && (self.tx.adopted || matches!(effect, Effect::StatementUndone))
            && let Some(session) = self.txn.session.clone()
        {
            // After most errors SQL Server goes on with the batch, so a COMMIT behind the
            // failed statement did run: that is no rollback.
            let ends = classes.iter().any(|c| {
                c.kind == locus_core::query::types::StatementKind::Transaction
                    && matches!(c.keyword.as_str(), "COMMIT" | "ROLLBACK")
            });
            cx.spawn(async move |this, cx| {
                let open = session.still_open().await;
                let _ = this.update(cx, |t, cx| match open {
                    Some(false) if ends && t.tx.open => t.note_ended_by_script(cx),
                    Some(false) => t.note_server_rollback(cx),
                    _ if left_open => {
                        crate::shell::toast::show(t!("txn.note_left_open").into_owned(), cx)
                    }
                    _ => {}
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// The script's own COMMIT / ROLLBACK ran although a statement before it failed.
    fn note_ended_by_script(&mut self, cx: &mut Context<Self>) {
        locus_log::info!(
            LOG => "txn ended_by_sql conn={} tab={} reason=still_open_false",
            self.conn_id.as_deref().unwrap_or(""),
            self.id
        );
        self.tx.committed();
        let msg = t!("txn.note_typed").into_owned();
        crate::shell::toast::show(msg.clone(), cx);
        self.txn.note = Some(msg);
        self.tx_settle();
        cx.notify();
    }

    /// The server says the transaction this tab thought open is gone: end it here too.
    pub(crate) fn note_server_rollback(&mut self, cx: &mut Context<Self>) {
        if matches!(self.tx.server_rolled_back(), Effect::RolledBack) {
            locus_log::info!(
                LOG => "txn server_rolled_back conn={} tab={} reason=still_open_false",
                self.conn_id.as_deref().unwrap_or(""),
                self.id
            );
            let msg = t!("txn.note_server_rollback").into_owned();
            crate::shell::toast::show(msg.clone(), cx);
            self.txn.note = Some(msg);
            self.tx_settle();
            cx.notify();
        }
    }

    /// Watches an open transaction for the idle warning.
    pub(crate) fn tx_watch(&mut self, cx: &mut Context<Self>) {
        let limit = crate::settings::get(cx).tx_idle();
        if limit.is_zero() {
            self.txn.idle_task = None;
            return;
        }
        self.txn.idle_task = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
                let go_on = this.update(cx, |t, cx| {
                    if !t.tx.open {
                        return false;
                    }
                    if t.tx.idle_warning_due(Instant::now(), limit) {
                        locus_log::info!(
                            LOG => "txn idle_warning conn={} tab={} idle_secs={}",
                            t.conn_id.as_deref().unwrap_or(""),
                            t.id,
                            limit.as_secs()
                        );
                        let mins = (limit.as_secs() / 60).to_string();
                        crate::shell::toast::show(
                            t!("txn.idle_warning", name = t.display_title(cx), n = mins)
                                .into_owned(),
                            cx,
                        );
                    }
                    true
                });
                if !matches!(go_on, Ok(true)) {
                    break;
                }
            }
        }));
    }

    /// Commit (`true`) or roll back the open transaction. A lost connection
    /// counts as rolled back by the server and is reported as such.
    pub(crate) fn end_tx(
        &mut self,
        commit: bool,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let Some(session) = self.txn.session.clone() else {
            locus_log::info!(
                LOG => "txn rollback conn={} tab={} session=none",
                self.conn_id.as_deref().unwrap_or(""),
                self.id
            );
            self.tx.rolled_back();
            self.tx_settle();
            return Task::ready(Ok(()));
        };
        if self.busy(cx) || self.ap.applying {
            return Task::ready(Err(t!("txn.busy").into_owned()));
        }
        cx.spawn(async move |this, cx| {
            let res = if commit {
                session.commit().await
            } else {
                session.rollback().await
            };
            this.update(cx, |t, cx| {
                let out = match &res {
                    Ok(()) => {
                        if commit {
                            t.tx.committed();
                        } else {
                            t.tx.rolled_back();
                        }
                        t.txn.note = Some(
                            if commit {
                                t!("txn.note_committed")
                            } else {
                                t!("txn.note_rolled_back")
                            }
                            .into_owned(),
                        );
                        Ok(())
                    }
                    Err(e) if e.kind == ErrorKind::Connect => {
                        locus_log::info!(
                            LOG => "txn lost conn={} tab={} during={}",
                            t.conn_id.as_deref().unwrap_or(""),
                            t.id,
                            if commit { "commit" } else { "rollback" }
                        );
                        t.tx.lost();
                        t.txn.session = None;
                        let msg = t!("txn.note_lost").into_owned();
                        t.txn.note = Some(msg.clone());
                        if commit { Err(msg) } else { Ok(()) }
                    }
                    Err(e) => Err(match e.code {
                        Some(c) => format!("[{c}] {}", e.message),
                        None => e.message.clone(),
                    }),
                };
                t.tx_settle();
                cx.notify();
                out
            })
            .map_err(|_| t!("error.driver_gone").into_owned())?
        })
    }

    /// Mode change while no transaction is open. Leaving Manual drops the pinned session.
    pub(crate) fn set_tx_mode(&mut self, mode: TxMode, cx: &mut Context<Self>) -> bool {
        if !self.tx.set_mode(mode) {
            return false;
        }
        if mode == TxMode::Auto {
            self.txn.session = None;
        }
        self.txn.note = None;
        cx.notify();
        true
    }

    /// The tab's connection changed: the old session goes (no transaction is open).
    pub(crate) fn reset_tx(&mut self, mode: TxMode) {
        self.txn.session = None;
        self.txn.stale = false;
        self.txn.run = None;
        self.txn.note = None;
        self.txn.idle_task = None;
        self.tx = TxState::default();
        self.tx.mode = mode;
    }
}

impl Locus {
    /// Mode a tab gets on `conn`: Manual for Production when the setting says so.
    pub(crate) fn default_tx_mode(&self, conn: Option<&str>, current: TxMode, cx: &App) -> TxMode {
        let prod = conn
            .and_then(|id| self.conns.iter().find(|c| c.id == id))
            .is_some_and(|c| c.env == locus_core::connection::store::Env::Prod);
        if prod && crate::settings::get(cx).prod_manual_tx() {
            TxMode::Manual
        } else {
            current
        }
    }

    /// Asks Commit / Rollback / Cancel for the open transactions of `tabs`,
    /// ends them, then runs `then`. Cancel leaves everything as it is.
    pub(crate) fn confirm_end_tx(
        &mut self,
        tabs: Vec<Entity<QueryTab>>,
        then: crate::prod::Cont,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let names: Vec<String> = tabs
            .iter()
            .map(|t| {
                let t = t.read(cx);
                let conn = t
                    .conn_id
                    .as_ref()
                    .and_then(|id| self.conns.iter().find(|c| &c.id == id))
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                format!(
                    "{} ({conn}, {})",
                    t.display_title(cx),
                    t!("txn.statements", n = t.tx.statements.to_string())
                )
            })
            .collect();
        let me = cx.entity().downgrade();
        window.open_pop_dialog(cx, move |dialog, _, _| {
            let (m1, m2) = (me.clone(), me.clone());
            let (t1, t2) = (tabs.clone(), tabs.clone());
            let (c1, c2) = (then.clone(), then.clone());
            dialog
                .title(t!("txn.prompt_title").to_string())
                .w(px(scale::W_DLG_S))
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            div()
                                .text_size(crate::shell::scale::text_rem(
                                    crate::shell::scale::TX_SM,
                                ))
                                .whitespace_normal()
                                .child(t!("txn.prompt_body").to_string()),
                        )
                        .children(names.iter().map(|n| {
                            div()
                                .text_size(crate::shell::scale::text_rem(
                                    crate::shell::scale::TX_SM,
                                ))
                                .font_weight(FontWeight::MEDIUM)
                                .child(n.clone())
                        }))
                        .child(
                            h_flex()
                                .gap(px(scale::S4))
                                .items_center()
                                .child(div().flex_1())
                                .child(
                                    btn::secondary("tx-cancel")
                                        .label(t!("txn.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    btn::danger("tx-rollback")
                                        .label(t!("txn.rollback").to_string())
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let _ = m1.update(cx, |this, cx| {
                                                this.end_tabs(
                                                    t1.clone(),
                                                    false,
                                                    c1.clone(),
                                                    window,
                                                    cx,
                                                )
                                            });
                                        }),
                                )
                                .child(
                                    btn::primary("tx-commit")
                                        .label(t!("txn.commit").to_string())
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let _ = m2.update(cx, |this, cx| {
                                                this.end_tabs(
                                                    t2.clone(),
                                                    true,
                                                    c2.clone(),
                                                    window,
                                                    cx,
                                                )
                                            });
                                        }),
                                ),
                        ),
                )
        });
    }

    /// [`confirm_end_tx`] from a path that has no `Window` (connection
    /// pickers, sidebar menus): opens the prompt on the active window.
    pub(crate) fn confirm_end_tx_later(
        &mut self,
        tabs: Vec<Entity<QueryTab>>,
        then: crate::prod::Cont,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity().downgrade();
        cx.defer(move |cx| {
            let Some(w) = cx.active_window() else { return };
            let _ = w.update(cx, |_, window, cx| {
                let _ = me.update(cx, |this, cx| this.confirm_end_tx(tabs, then, window, cx));
            });
        });
    }

    /// Ends every tab's transaction; `then` runs only when all ended.
    pub(crate) fn end_tabs(
        &mut self,
        tabs: Vec<Entity<QueryTab>>,
        commit: bool,
        then: crate::prod::Cont,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let jobs: Vec<_> = tabs
            .iter()
            .map(|t| t.update(cx, |t, cx| t.end_tx(commit, cx)))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let mut errors = Vec::new();
            for j in jobs {
                if let Err(e) = j.await {
                    errors.push(e);
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if errors.is_empty() {
                    then(this, window, cx);
                } else {
                    crate::shell::toast::show(
                        t!("txn.end_failed", msg = errors.join("; ")).into_owned(),
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Commit / Rollback of the active tab (header buttons, shortcuts, palette).
    pub(crate) fn tx_end_active(
        &mut self,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.active_tab(cx);
        if !tab.read(cx).tx.open {
            return;
        }
        self.end_tabs(
            vec![tab],
            commit,
            std::rc::Rc::new(|_, _, _| {}),
            window,
            cx,
        );
    }

    /// Auto-commit ⇄ Manual for the active tab; leaving Manual with an open
    /// transaction asks first.
    pub(crate) fn tx_toggle_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.active_tab(cx);
        let tx = &tab.read(cx).tx;
        if tx.manual() && !tx.shows_manual() {
            return; // a script with its own transaction runs right now
        }
        let next = if tab.read(cx).tx.manual() {
            TxMode::Auto
        } else {
            TxMode::Manual
        };
        if tab.read(cx).tx.needs_prompt() {
            let t2 = tab.clone();
            let then: crate::prod::Cont = std::rc::Rc::new(move |_, _, cx| {
                t2.update(cx, |t, cx| t.set_tx_mode(next, cx));
            });
            self.confirm_end_tx(vec![tab], then, window, cx);
        } else {
            tab.update(cx, |t, cx| t.set_tx_mode(next, cx));
        }
        cx.notify();
    }

    /// Tabs (any Space) with an open Manual transaction, optionally on one connection.
    pub(crate) fn open_tx_tabs(&self, conn: Option<&str>, cx: &App) -> Vec<Entity<QueryTab>> {
        self.spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .filter(|t| {
                let t = t.read(cx);
                t.tx.needs_prompt() && conn.is_none_or(|c| t.conn_id.as_deref() == Some(c))
            })
            .cloned()
            .collect()
    }

    /// Mode switch and, in Manual mode, the transaction pill with Commit / Rollback.
    pub(crate) fn render_tx_controls(
        &self,
        tab: &Entity<QueryTab>,
        conn: &SavedConnection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let tr = tab.read(cx);
        let manual = tr.tx.shows_manual();
        let mode = btn::ghost("tx-mode")
            .label(
                if manual {
                    t!("txn.mode_manual")
                } else {
                    t!("txn.mode_auto")
                }
                .into_owned(),
            )
            .tooltip(t!("txn.mode_tip").to_string())
            .on_click(cx.listener(|this, _, window, cx| this.tx_toggle_mode(window, cx)));
        let mut row = h_flex()
            .min_w_0()
            .flex_shrink(2.)
            .overflow_hidden()
            .gap(px(scale::S3))
            .items_center()
            .child(mode);
        if manual && tr.tx.open {
            let prod = conn.env == locus_core::connection::store::Env::Prod;
            let (bg, fg) = if prod {
                (t.red.opacity(0.14), t.red_text)
            } else {
                (t.yel.opacity(0.16), t.yel_text)
            };
            let label = if tr.tx.aborted {
                t!(
                    "txn.pill_aborted",
                    n = tr.tx.statements.to_string(),
                    conn = conn.name.clone()
                )
            } else {
                t!(
                    "txn.pill_open",
                    n = tr.tx.statements.to_string(),
                    conn = conn.name.clone()
                )
            };
            row = row
                .child(
                    h_flex()
                        .id("tx-pill")
                        .min_w_0()
                        .flex_shrink(2.)
                        .overflow_hidden()
                        .h(px(scale::H_CONTROL))
                        .px(px(scale::S4))
                        .gap(px(scale::S3))
                        .items_center()
                        .rounded(px(scale::R_SM))
                        .bg(bg)
                        .text_color(fg)
                        .font_weight(FontWeight::MEDIUM)
                        .when_some(tr.txn.note.clone(), |d, n| d.tooltip(tip(n)))
                        .child(div().size(px(6.)).rounded_full().bg(fg))
                        .child(
                            crate::shell::bar_text(label.into_owned(), scale::TX_SM, cx)
                                .min_w_0()
                                .truncate(),
                        )
                        .test_support(),
                )
                .child(
                    btn::primary("tx-commit-btn")
                        .disabled(tr.tx.aborted)
                        .label(t!("txn.commit").into_owned())
                        .tooltip(t!("txn.commit_tip").to_string())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.tx_end_active(true, window, cx)),
                        ),
                )
                .child(
                    btn::secondary("tx-rollback-btn")
                        .text_color(t.red_text)
                        .label(t!("txn.rollback").into_owned())
                        .tooltip(t!("txn.rollback_tip").to_string())
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.tx_end_active(false, window, cx)
                            }),
                        ),
                );
        } else if let Some(note) = tr.txn.note.clone().filter(|_| manual) {
            row = row.child(
                crate::shell::bar_text(note, scale::TX_XS, cx)
                    .min_w_0()
                    .truncate()
                    .text_color(t.tx3),
            );
        }
        row.into_any_element()
    }
}
