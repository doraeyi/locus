use super::*;

impl Locus {
    /// Production and not unlocked.
    pub(crate) fn conn_locked(&self, c: &SavedConnection) -> bool {
        c.env == Env::Prod && !self.prod.unlocked.contains_key(&c.id)
    }

    /// Every Production connection starts locked: its sessions are read-only
    /// from the first connect.
    pub(crate) fn init_prod_locks(&mut self) {
        let ids: Vec<String> = self
            .conns
            .iter()
            .filter(|c| c.env == Env::Prod)
            .map(|c| c.id.clone())
            .collect();
        for id in ids {
            self.pool
                .ro_flag(&id)
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Puts the connection's open sessions (and ones still connecting) in the
    /// mode its lock state asks for.
    fn sync_ro(&mut self, id: &str) {
        let on = self
            .conns
            .iter()
            .find(|c| c.id == id)
            .is_some_and(|c| self.conn_locked(c));
        self.pool.set_read_only(id, on);
    }

    /// The connection was edited, closed or deleted: lock it again (it is
    /// reconnected on the next run) and recompute its read-only mode.
    pub(crate) fn prod_conn_closed(&mut self, id: &str, cx: &mut Context<Self>) {
        self.relock(id, "disconnect", cx);
        self.sync_ro(id);
    }

    pub(crate) fn relock(&mut self, id: &str, cause: &str, cx: &mut Context<Self>) {
        if self.prod.unlocked.remove(id).is_none() {
            return;
        }
        if let Some(c) = self.conns.iter().find(|c| c.id == id) {
            let mut e = audit::Entry::new(&c.name, env_str(c.env), "relock");
            e.cause = Some(cause);
            audit_append(&e);
        }
        self.sync_ro(id);
        cx.notify();
    }

    pub(crate) fn lock_all_prod(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.prod.unlocked.keys().cloned().collect();
        for id in ids {
            self.relock(&id, "lock_all", cx);
        }
    }

    pub(super) fn do_unlock(
        &mut self,
        id: &str,
        mode: UnlockMode,
        reason: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.conns.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        let until = (mode == UnlockMode::Timed).then(|| Instant::now() + guard::unlock_duration());
        let dur = match mode {
            UnlockMode::Timed => format!("{}s", guard::unlock_duration().as_secs()),
            UnlockMode::NextRun => "next_run".into(),
            UnlockMode::UntilDisconnect => "until_disconnect".into(),
        };
        let mut e = audit::Entry::new(&c.name, env_str(c.env), "unlock");
        // Optional: an empty reason leaves the field out of the entry.
        e.reason = guard::unlock_reason(reason);
        e.duration = Some(&dur);
        audit_append(&e);
        self.prod.unlocked.insert(
            id.to_string(),
            Unlock {
                mode,
                until,
                spent: false,
            },
        );
        self.sync_ro(id);
        self.ensure_ticker(cx);
        cx.notify();
    }

    /// A confirmed write was handed to the run: "next run only" ends with it.
    pub(super) fn mark_sent(&mut self, id: &str) {
        if let Some(u) = self.prod.unlocked.get_mut(id)
            && u.mode == UnlockMode::NextRun
        {
            u.spent = true;
        }
    }

    /// A run or Apply ended on `conn_id`.
    pub(crate) fn after_run(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        if self.prod.unlocked.get(conn_id).is_some_and(|u| u.spent) {
            self.relock(conn_id, "next_run_used", cx);
        }
    }

    /// One timer task while any timed unlock exists: it sleeps until the next
    /// deadline (or 30 s, to refresh the minutes shown) and does nothing else.
    fn ensure_ticker(&mut self, cx: &mut Context<Self>) {
        if self.prod.ticker_alive || !self.prod.unlocked.values().any(|u| u.until.is_some()) {
            return;
        }
        self.prod.ticker_alive = true;
        self.prod.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = this.update(cx, |this, cx| this.prod_tick(cx));
                match wait {
                    Ok(Some(d)) => cx.background_executor().timer(d).await,
                    _ => break,
                }
            }
        }));
    }

    fn prod_tick(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let now = Instant::now();
        let expired: Vec<String> = self
            .prod
            .unlocked
            .iter()
            .filter(|(_, u)| u.until.is_some_and(|t| t <= now))
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            self.relock(&id, "expired", cx);
        }
        let next = self.prod.unlocked.values().filter_map(|u| u.until).min();
        let Some(next) = next else {
            self.prod.ticker_alive = false;
            cx.notify();
            return None;
        };
        cx.notify();
        Some(
            next.saturating_duration_since(now)
                .min(Duration::from_secs(30))
                .max(Duration::from_millis(50)),
        )
    }

    pub(super) fn secs_left(&self, id: &str) -> Option<u64> {
        let t = self.prod.unlocked.get(id)?.until?;
        Some(t.saturating_duration_since(Instant::now()).as_secs())
    }

    /// Entry of every path that sends SQL on a connection.
    pub(crate) fn gate(&mut self, g: Gated, window: &mut Window, cx: &mut Context<Self>) {
        // A read-only SQLite file refuses every write: say so before any confirm dialog.
        if locus_core::connection::engine::spec(g.conn.kind).uses_file_path
            && g.conn.read_only
            && guard::WriteInfo::of(&g.classified).is_some()
        {
            crate::shell::toast::show(t!("wavea.sqlite_ro_blocked").to_string(), cx);
            return;
        }
        let confirm = crate::settings::get(cx).confirm_nonprod();
        let locked = self.conn_locked(&g.conn);
        match guard::decide(g.conn.env, locked, &g.classified, confirm) {
            Decision::Send => (g.go.clone())(self, window, cx),
            Decision::Blocked(info) => {
                self.audit_write(&g.conn, "blocked", &info, &g.preview);
                self.open_blocked(g, info, window, cx);
            }
            Decision::Confirm { info, type_keyword } => {
                self.open_confirm(g, info, type_keyword, window, cx)
            }
        }
    }

    /// Like `gate`, for an action the user already confirmed in its own dialog (the activity
    /// page's kill): a lock still blocks it, but the second Production confirmation is
    /// skipped. The send is audited as a confirmed one.
    pub(crate) fn gate_confirmed(&mut self, g: Gated, window: &mut Window, cx: &mut Context<Self>) {
        let confirm = crate::settings::get(cx).confirm_nonprod();
        let locked = self.conn_locked(&g.conn);
        if let Decision::Confirm { info, .. } =
            guard::decide(g.conn.env, locked, &g.classified, confirm)
        {
            self.audit_write(&g.conn, "confirmed_sent", &info, &g.preview);
            (g.go.clone())(self, window, cx);
            return;
        }
        self.gate(g, window, cx);
    }

    pub(super) fn audit_write(
        &self,
        c: &SavedConnection,
        event: &str,
        info: &WriteInfo,
        sql: &str,
    ) {
        let mut e = audit::Entry::new(&c.name, env_str(c.env), event);
        e.keywords = info.keywords.clone();
        e.sql = Some(sql);
        audit_append(&e);
    }

    /// Apply of staged grid edits.
    pub(crate) fn request_apply(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stmts = tab.read(cx).staged_statements(cx);
        if stmts.is_empty() {
            return;
        }
        let go: Cont = {
            let tab = tab.clone();
            Rc::new(move |_, window, cx| tab.update(cx, |t, cx| t.apply_edits(window, cx)))
        };
        let conn = tab
            .read(cx)
            .conn_id
            .as_ref()
            .and_then(|id| self.conns.iter().find(|c| &c.id == id))
            .cloned();
        let Some(conn) = conn else {
            return go(self, window, cx);
        };
        let classified: Vec<Classified> = stmts.iter().map(|s| classify(&s.sql)).collect();
        let preview = crate::query::tab::preview_text(&stmts, tab.read(cx).tx.manual());
        self.gate(
            Gated {
                tab: Some(tab),
                conn,
                classified,
                preview,
                go,
            },
            window,
            cx,
        );
    }

    /// Classifies `sql` for a run.
    pub(crate) fn classify_run(sql: &str) -> Vec<Classified> {
        classify_script(sql)
    }
}

/// Appends one entry to `audit.log`. Unit tests keep the entries in memory
/// instead ([`TEST_AUDIT`]), so they never write to the real data folder.
fn audit_append(e: &audit::Entry) {
    #[cfg(test)]
    TEST_AUDIT.with(|a| {
        a.borrow_mut()
            .push(serde_json::to_value(e).unwrap_or_default())
    });
    #[cfg(not(test))]
    audit::append(e);
}

#[cfg(test)]
thread_local! {
    /// Entries `audit_append` recorded on this test's thread.
    pub(crate) static TEST_AUDIT: std::cell::RefCell<Vec<serde_json::Value>> =
        const { std::cell::RefCell::new(Vec::new()) };
}
