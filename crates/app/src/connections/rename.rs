//! Rename of a table or view from the schema tree (F2): builds the engine's statement
//! (`locus_core::query::rename`), sends it through the Production gate, and tells the tree and the
//! open Structure tabs what happened.
use super::objects::RenameReq;
use crate::shell::*;
use locus_core::connection::db::{
    DbError, Driver as _, ErrorKind, Outcome, QueryEvent, QueryOptions,
};
use std::rc::Rc;

/// Sends one statement as text and waits for its end.
async fn run_text(
    driver: &locus_core::connection::driver::DriverHandle,
    sql: String,
) -> Result<(), DbError> {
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
    Ok(())
}

impl Locus {
    /// F2 or the palette command: renames the table selected in the Schema panel. False when
    /// nothing is selected (a toast says so).
    /// `from_palette`: the palette's dialog is still fading out.
    pub(crate) fn rename_selected(
        &mut self,
        from_palette: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.objects.read(cx).has_selection() {
            crate::shell::toast::show(t!("rename.select_first").to_string(), cx);
            return false;
        }
        if self.right_panel != Some(RightPanel::Schema) {
            self.set_right_panel(Some(RightPanel::Schema), cx);
        }
        // From the palette: its dialog hands the focus back to what it covered while it fades
        // out, which would take it from the new field, so the field opens after that.
        let wait = if from_palette { 350 } else { 30 };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(wait))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.objects.update(cx, |o, cx| o.begin_rename(window, cx));
            });
        })
        .detach();
        true
    }
    /// The tree committed a new name. Open Manual transactions on the connection end first (the
    /// DDL would wait on their locks, or commit them behind their back), then the gate.
    pub(crate) fn rename_object(
        &mut self,
        req: RenameReq,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conn) = self.conns.iter().find(|c| c.id == req.conn_id).cloned() else {
            return self.rename_failed(&req, t!("error.no_connection").to_string(), window, cx);
        };
        let Some(driver) = self.pool.open_driver(&req.conn_id) else {
            return self.rename_failed(&req, t!("error.no_connection").to_string(), window, cx);
        };
        let dialect = crate::results::ui::dialect_of(Some(&driver));
        let Some(sql) = locus_core::query::rename::statement(
            dialect,
            req.kind,
            &req.schema,
            &req.old,
            &req.new,
            &|n| driver.quote_identifier(n),
        ) else {
            return self.rename_failed(&req, t!("rename.unsupported").to_string(), window, cx);
        };
        let start: crate::prod::Cont = {
            let (req, sql, conn) = (req.clone(), sql, conn);
            Rc::new(move |wb, window, cx| {
                wb.gate_rename(req.clone(), conn.clone(), sql.clone(), window, cx)
            })
        };
        let open = self.open_tx_tabs(Some(&req.conn_id), cx);
        if open.is_empty() {
            start(self, window, cx);
        } else {
            self.confirm_end_tx(open, start, window, cx);
        }
    }

    fn gate_rename(
        &mut self,
        req: RenameReq,
        conn: locus_core::connection::store::SavedConnection,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let classified = Self::classify_run(&sql);
        let go: crate::prod::Cont = {
            let (req, sql) = (req, sql.clone());
            Rc::new(move |wb, window, cx| wb.run_rename(req.clone(), sql.clone(), window, cx))
        };
        self.gate(
            crate::prod::Gated {
                tab: None,
                conn,
                classified,
                preview: sql,
                go,
            },
            window,
            cx,
        );
    }

    /// Sends the statement. Only the gate calls this.
    fn run_rename(
        &mut self,
        req: RenameReq,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(driver) = self.pool.open_driver(&req.conn_id) else {
            return self.rename_failed(&req, t!("error.no_connection").to_string(), window, cx);
        };
        self.objects.update(cx, |o, cx| o.rename_running(cx));
        cx.spawn_in(window, async move |this, cx| {
            let res = run_text(&driver, sql).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.after_run(&req.conn_id, cx);
                match res {
                    Ok(()) => this.rename_done(&req, window, cx),
                    Err(e) => this.rename_failed(&req, e.message, window, cx),
                }
            });
        })
        .detach();
    }

    fn rename_failed(
        &mut self,
        req: &RenameReq,
        msg: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = req;
        crate::shell::toast::show(t!("rename.failed", msg = msg).to_string(), cx);
        self.objects.update(cx, |o, cx| o.rename_failed(window, cx));
    }

    /// The server renamed it: the tree reads the schema again, and Structure tabs that show the
    /// table follow the new name (their title and a reload).
    fn rename_done(&mut self, req: &RenameReq, window: &mut Window, cx: &mut Context<Self>) {
        self.objects
            .update(cx, |o, cx| o.rename_succeeded(req, window, cx));
        let tabs: Vec<Entity<QueryTab>> = self
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .filter(|t| {
                t.read(cx).structure.as_ref().is_some_and(|s| {
                    s.r.conn_id == req.conn_id && s.r.schema == req.schema && s.r.table == req.old
                })
            })
            .cloned()
            .collect();
        for t in tabs {
            t.update(cx, |t, cx| {
                if let Some(s) = t.structure.as_mut() {
                    s.r.table = req.new.clone();
                }
                if t.title.as_deref() == Some(req.old.as_str()) {
                    t.title = Some(req.new.clone());
                }
                cx.notify();
            });
            self.load_structure(t, true, window, cx);
        }
        self.schedule_save(cx);
        cx.notify();
    }
}
