use super::*;

impl ObjectTree {
    /// Folders of a schema: what the driver supports, else tables and views.
    pub(super) fn kinds(&self, conn: &str) -> Vec<DbObjectKind> {
        let k = self
            .driver(conn)
            .and_then(|d| d.catalog().map(|c| c.supported_kinds()))
            .unwrap_or_default();
        if k.is_empty() {
            vec![DbObjectKind::Table, DbObjectKind::View]
        } else {
            k
        }
    }

    /// Engines whose catalog lists every kind (tables too) through `list_page`;
    /// SQLite has no such catalog and uses `objects()` for tables and views.
    pub(super) fn paged(&self, conn: &str) -> bool {
        self.driver(conn)
            .and_then(|d| d.catalog().map(|c| !c.supported_kinds().is_empty()))
            .unwrap_or(false)
    }

    /// Tables / views served by `objects()` (no paging) rather than `list_page`.
    pub(super) fn is_table_list(&self, conn: &str, kind: DbObjectKind) -> bool {
        matches!(kind, DbObjectKind::Table | DbObjectKind::View) && !self.paged(conn)
    }

    pub(super) fn load_list(
        &mut self,
        conn: &str,
        schema: &str,
        kind: DbObjectKind,
        cx: &mut Context<Self>,
    ) {
        self.load_page(conn, schema, kind, None, TREE_CAP, cx);
    }

    /// "Load more": the folder is read again with `TREE_CAP` more rows.
    pub(super) fn load_more(
        &mut self,
        conn: &str,
        schema: &str,
        kind: DbObjectKind,
        cx: &mut Context<Self>,
    ) {
        let k = (conn.to_string(), schema.to_string(), kind);
        let cap = self
            .pages
            .get(&k)
            .map_or(TREE_CAP, |p| p.cap)
            .saturating_add(TREE_CAP)
            .min(MAX_CAP);
        self.load_page(conn, schema, kind, None, cap, cx);
    }

    /// Reads a folder (first `cap` rows, optionally only names containing
    /// `filter`) through the catalog's server-side paging.
    fn load_page(
        &mut self,
        conn: &str,
        schema: &str,
        kind: DbObjectKind,
        filter: Option<String>,
        cap: u32,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.driver(conn) else { return };
        let Some(fut) = d
            .catalog()
            .map(|c| c.list_page(schema, kind, filter.as_deref(), cap))
        else {
            return;
        };
        let k: LKey = (conn.to_string(), schema.to_string(), kind);
        match &filter {
            Some(q) => {
                self.found.insert(k.clone(), (q.clone(), Load::Loading));
            }
            None => {
                let more = matches!(self.lists.get(&k), Some(Load::Loaded(_)));
                if more {
                    if let Some(p) = self.pages.get_mut(&k) {
                        p.busy = true;
                    }
                } else {
                    self.lists.insert(k.clone(), Load::Loading);
                }
                self.pages
                    .entry(k.clone())
                    .and_modify(|p| p.cap = cap)
                    .or_insert(Page {
                        cap,
                        total: None,
                        busy: more,
                    });
            }
        }
        self._tasks.push(cx.spawn(async move |this, cx| {
            let _t = locus_log::time!(LOG => "load page").warn_if_gt(Duration::from_secs(5));
            let r = fut.await;
            if let Err(ref e) = r {
                locus_log::warn!(
                    LOG => "load page failed conn={} schema={} object_kind={:?} error_kind={:?} code={:?}",
                    k.0,
                    k.1,
                    k.2,
                    e.kind,
                    e.code
                );
            }
            let _ = this.update(cx, |t, cx| {
                match (filter, r) {
                    (Some(q), r) => {
                        t.found.insert(
                            k,
                            (
                                q,
                                r.map(|p| Load::Loaded(p.entries))
                                    .unwrap_or_else(|e| Load::Failed(e.message)),
                            ),
                        );
                    }
                    (None, Ok(p)) => {
                        t.pages.insert(
                            k.clone(),
                            Page {
                                cap,
                                total: p.total,
                                busy: false,
                            },
                        );
                        t.lists.insert(k, Load::Loaded(p.entries));
                    }
                    (None, Err(e)) => {
                        if let Some(pg) = t.pages.get_mut(&k) {
                            pg.busy = false;
                        }
                        if !matches!(t.lists.get(&k), Some(Load::Loaded(_))) {
                            t.lists.insert(k, Load::Failed(e.message));
                        }
                    }
                }
                t.rebuild();
                cx.notify();
            });
        }));
    }

    /// A folder shows fewer rows than the server has (or may have).
    pub(super) fn truncated(&self, k: &LKey) -> bool {
        let Some(Load::Loaded(v)) = self.lists.get(k) else {
            return false;
        };
        match self.pages.get(k) {
            Some(Page { total: Some(t), .. }) => *t > v.len() as u64,
            Some(Page { cap, .. }) => v.len() as u64 >= u64::from(*cap),
            None => false,
        }
    }

    /// The tree filter changed: every open, truncated folder asks the server
    /// for the names that contain it (bounded), so rows beyond the cap are found.
    pub(super) fn search_server(&mut self, cx: &mut Context<Self>) {
        if self.filter.is_empty() {
            return;
        }
        let ks: Vec<LKey> = self
            .lists
            .keys()
            .filter(|k| self.expanded.contains(&folder_key(&k.0, &k.1, k.2)) && self.truncated(k))
            .cloned()
            .collect();
        for k in ks {
            if self.found.get(&k).is_some_and(|(q, _)| *q == self.filter) {
                continue;
            }
            let q = self.filter.clone();
            self.load_page(&k.0, &k.1, k.2, Some(q), FILTER_CAP, cx);
        }
    }

    fn load_conn_folder(&mut self, conn: &str, info: bool, cx: &mut Context<Self>) {
        let Some(d) = self.driver(conn) else { return };
        let Some(cat) = d.catalog() else { return };
        let c = conn.to_string();
        if info {
            let fut = cat.server_info(TREE_CAP);
            self.infos.insert(c.clone(), Load::Loading);
            self._tasks.push(cx.spawn(async move |this, cx| {
                let _t =
                    locus_log::time!(LOG => "load server_info").warn_if_gt(Duration::from_secs(5));
                let r = fut.await;
                if let Err(ref e) = r {
                    locus_log::warn!(
                        LOG => "load server_info failed conn={} kind={:?} code={:?}",
                        c,
                        e.kind,
                        e.code
                    );
                }
                let _ = this.update(cx, |t, cx| {
                    t.infos.insert(
                        c,
                        r.map(Load::Loaded)
                            .unwrap_or_else(|e| Load::Failed(e.message)),
                    );
                    t.rebuild();
                    cx.notify();
                });
            }));
        } else {
            let fut = cat.principals(TREE_CAP);
            self.principals.insert(c.clone(), Load::Loading);
            self._tasks.push(cx.spawn(async move |this, cx| {
                let _t =
                    locus_log::time!(LOG => "load principals").warn_if_gt(Duration::from_secs(5));
                let r = fut.await;
                if let Err(ref e) = r {
                    locus_log::warn!(
                        LOG => "load principals failed conn={} kind={:?} code={:?}",
                        c,
                        e.kind,
                        e.code
                    );
                }
                let _ = this.update(cx, |t, cx| {
                    t.principals.insert(
                        c,
                        r.map(Load::Loaded)
                            .unwrap_or_else(|e| Load::Failed(e.message)),
                    );
                    t.rebuild();
                    cx.notify();
                });
            }));
        }
    }

    /// Folders and connection folders; returns true when the row was one of them.
    pub(super) fn toggle_extra(&mut self, ix: usize, cx: &mut Context<Self>) -> bool {
        let Some((_, row)) = self.rows.get(ix).cloned() else {
            return false;
        };
        match row {
            Row::Folder {
                conn, schema, kind, ..
            } => {
                let k = folder_key(&conn, &schema, kind);
                if !self.expanded.remove(&k) {
                    self.expanded.insert(k);
                    if self.is_table_list(&conn, kind) {
                        if !self.objects.contains_key(&(conn.clone(), schema.clone())) {
                            self.load_objects(&conn, &schema, cx);
                        }
                    } else if !self
                        .lists
                        .contains_key(&(conn.clone(), schema.clone(), kind))
                    {
                        self.load_list(&conn, &schema, kind, cx);
                    }
                }
            }
            Row::ConnFolder { conn, info, .. } => {
                let k = key(&[&conn, if info { "#info" } else { "#principals" }]);
                if !self.expanded.remove(&k) {
                    self.expanded.insert(k);
                    let loaded = if info {
                        self.infos.contains_key(&conn)
                    } else {
                        self.principals.contains_key(&conn)
                    };
                    if !loaded {
                        self.load_conn_folder(&conn, info, cx);
                    }
                }
            }
            _ => return false,
        }
        self.rebuild();
        cx.notify();
        true
    }
}
