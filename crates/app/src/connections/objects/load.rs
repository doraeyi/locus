use super::*;

impl ObjectTree {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            selected: None,
            edit: None,
            reveal: false,
            compare_base: None,
            conns: Vec::new(),
            expanded: HashSet::new(),
            schemas: HashMap::new(),
            objects: HashMap::new(),
            columns: HashMap::new(),
            lists: HashMap::new(),
            pages: HashMap::new(),
            found: HashMap::new(),
            principals: HashMap::new(),
            infos: HashMap::new(),
            rows: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            filter: String::new(),
            _tasks: Vec::new(),
        }
    }

    /// Called by the shell when the Space or a connection's state changed.
    pub fn set_conns(
        &mut self,
        conns: Vec<(String, String, Option<Arc<DriverHandle>>)>,
        cx: &mut Context<Self>,
    ) {
        let same = conns.len() == self.conns.len()
            && conns
                .iter()
                .zip(&self.conns)
                .all(|(a, b)| a.0 == b.0 && a.1 == b.1 && a.2.is_some() == b.2.is_some());
        if !same {
            self.conns = conns;
            // A connection that was expanded while connecting: load it now.
            let ready: Vec<String> = self
                .conns
                .iter()
                .filter(|c| {
                    c.2.is_some()
                        && self.expanded.contains(&key(&[&c.0]))
                        && !matches!(self.schemas.get(&c.0), Some(Load::Loaded(_)))
                })
                .map(|c| c.0.clone())
                .collect();
            for c in ready {
                self.load_schemas(&c, cx);
            }
            self.rebuild();
            cx.notify();
        }
    }

    pub(super) fn driver(&self, conn: &str) -> Option<Arc<DriverHandle>> {
        self.conns
            .iter()
            .find(|c| c.0 == conn)
            .and_then(|c| c.2.clone())
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        crate::diagram::meta::invalidate_all();
        self.schemas.clear();
        self.objects.clear();
        self.columns.clear();
        self.lists.clear();
        self.pages.clear();
        self.found.clear();
        self.principals.clear();
        self.infos.clear();
        // Re-load what is open.
        let open: Vec<String> = self.expanded.iter().cloned().collect();
        for k in open {
            let p: Vec<&str> = k.split('\u{1f}').collect();
            match p.len() {
                1 => self.load_schemas(p[0], cx),
                2 => self.load_objects(p[0], p[1], cx),
                // A category folder ("#Package"): its list, or the table list.
                3 if p[2].starts_with('#') => {
                    if let Some(kind) = self
                        .kinds(p[0])
                        .into_iter()
                        .find(|kind| folder_key(p[0], p[1], *kind) == k)
                        && !self.is_table_list(p[0], kind)
                    {
                        self.load_list(p[0], p[1], kind, cx);
                    }
                }
                3 => self.load_columns(p[0], p[1], p[2], cx),
                _ => {}
            }
        }
        self.rebuild();
        cx.notify();
    }

    fn load_schemas(&mut self, conn: &str, cx: &mut Context<Self>) {
        let Some(d) = self.driver(conn) else { return };
        let Some(fut) = d.catalog().map(|c| c.schemas()) else {
            return;
        };
        self.schemas.insert(conn.to_string(), Load::Loading);
        let c = conn.to_string();
        self._tasks.push(cx.spawn(async move |this, cx| {
            let _t = locus_log::time!(LOG => "load schemas").warn_if_gt(Duration::from_secs(5));
            let r = fut.await;
            if let Err(ref e) = r {
                locus_log::warn!(
                    LOG => "load schemas failed conn={} kind={:?} code={:?}",
                    c,
                    e.kind,
                    e.code
                );
            }
            let _ = this.update(cx, |t, cx| {
                t.schemas.insert(
                    c,
                    r.map(Load::Loaded)
                        .unwrap_or_else(|e| Load::Failed(e.message)),
                );
                t.rebuild();
                cx.notify();
            });
        }));
    }

    pub(super) fn load_objects(&mut self, conn: &str, schema: &str, cx: &mut Context<Self>) {
        let Some(d) = self.driver(conn) else { return };
        let Some(fut) = d.catalog().map(|c| c.objects(schema)) else {
            return;
        };
        let k = (conn.to_string(), schema.to_string());
        self.objects.insert(k.clone(), Load::Loading);
        self._tasks.push(cx.spawn(async move |this, cx| {
            let _t = locus_log::time!(LOG => "load objects").warn_if_gt(Duration::from_secs(5));
            let r = fut.await;
            if let Err(ref e) = r {
                locus_log::warn!(
                    LOG => "load objects failed conn={} schema={} kind={:?} code={:?}",
                    k.0,
                    k.1,
                    e.kind,
                    e.code
                );
            }
            let _ = this.update(cx, |t, cx| {
                t.objects.insert(
                    k,
                    r.map(Load::Loaded)
                        .unwrap_or_else(|e| Load::Failed(e.message)),
                );
                t.rebuild();
                cx.notify();
            });
        }));
    }

    pub(super) fn load_columns(
        &mut self,
        conn: &str,
        schema: &str,
        obj: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(d) = self.driver(conn) else { return };
        let Some(fut) = d.catalog().map(|c| c.columns(schema, obj)) else {
            return;
        };
        let k = (conn.to_string(), schema.to_string(), obj.to_string());
        self.columns.insert(k.clone(), Load::Loading);
        self._tasks.push(cx.spawn(async move |this, cx| {
            let _t = locus_log::time!(LOG => "load columns").warn_if_gt(Duration::from_secs(5));
            let r = fut.await;
            if let Err(ref e) = r {
                locus_log::warn!(
                    LOG => "load columns failed conn={} schema={} table={} kind={:?} code={:?}",
                    k.0,
                    k.1,
                    k.2,
                    e.kind,
                    e.code
                );
            }
            let _ = this.update(cx, |t, cx| {
                t.columns.insert(
                    k,
                    r.map(Load::Loaded)
                        .unwrap_or_else(|e| Load::Failed(e.message)),
                );
                t.rebuild();
                cx.notify();
            });
        }));
    }

    pub(super) fn toggle(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some((_, row)) = self.rows.get(ix).cloned() else {
            return;
        };
        let (k, load): (String, Box<dyn FnOnce(&mut Self, &mut Context<Self>)>) = match row {
            Row::Conn {
                id,
                connected: true,
                ..
            } => {
                let c = id.clone();
                (
                    key(&[&id]),
                    Box::new(move |t, cx| {
                        if !t.schemas.contains_key(&c) {
                            t.load_schemas(&c, cx)
                        }
                    }),
                )
            }
            Row::Schema { conn, schema, .. } => {
                let (c, s) = (conn.clone(), schema.clone());
                (
                    key(&[&conn, &schema]),
                    Box::new(move |t, cx| {
                        if !t.paged(&c) && !t.objects.contains_key(&(c.clone(), s.clone())) {
                            t.load_objects(&c, &s, cx)
                        }
                    }),
                )
            }
            Row::Object {
                conn, schema, obj, ..
            } => {
                let (c, s, o) = (conn.clone(), schema.clone(), obj.name.clone());
                (
                    key(&[&conn, &schema, &obj.name]),
                    Box::new(move |t, cx| {
                        if !t.columns.contains_key(&(c.clone(), s.clone(), o.clone())) {
                            t.load_columns(&c, &s, &o, cx)
                        }
                    }),
                )
            }
            Row::Conn {
                id,
                connected: false,
                ..
            } => {
                let k = key(&[&id]);
                if !self.expanded.remove(&k) {
                    self.expanded.insert(k);
                    self.schemas.insert(id.clone(), Load::Loading);
                    cx.emit(ObjectsEvent::Connect(id));
                }
                self.rebuild();
                cx.notify();
                return;
            }
            _ => return,
        };
        if !self.expanded.remove(&k) {
            self.expanded.insert(k);
            load(self, cx);
        }
        self.rebuild();
        cx.notify();
    }

    pub(super) fn open_table(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some((
            _,
            Row::Object {
                conn, schema, obj, ..
            },
        )) = self.rows.get(ix).cloned()
            && let Some(d) = self.driver(&conn)
        {
            let sql = format!(
                "SELECT * FROM {}.{}",
                d.quote_identifier(&schema),
                d.quote_identifier(&obj.name)
            );
            cx.emit(ObjectsEvent::OpenTable { conn_id: conn, sql });
        }
    }

    fn status_rows<T>(
        load: Option<&Load<T>>,
        depth: usize,
        rows: &mut Vec<(usize, Row)>,
    ) -> Option<()> {
        match load {
            None | Some(Load::Loading) => rows.push((depth, Row::Loading)),
            Some(Load::Failed(e)) => rows.push((depth, Row::Error(e.clone()))),
            Some(Load::Loaded(_)) => return Some(()),
        }
        None
    }

    pub(super) fn rebuild(&mut self) {
        let mut rows = Vec::new();
        if self.conns.is_empty() {
            rows.push((0, Row::Note(t!("objects.no_connections").into_owned())));
        }
        for (id, name, d) in &self.conns {
            let open = self.expanded.contains(&key(&[id]));
            let connected = d.is_some();
            rows.push((
                0,
                Row::Conn {
                    id: id.clone(),
                    name: name.clone(),
                    connected,
                    open,
                },
            ));
            if !connected {
                if open {
                    let _ = Self::status_rows(self.schemas.get(id), 1, &mut rows);
                }
                continue;
            }
            if d.as_ref().is_some_and(|d| d.catalog().is_none()) {
                rows.push((1, Row::Note(t!("objects.not_available").into_owned())));
                continue;
            }
            if !open {
                continue;
            }
            let sl = self.schemas.get(id);
            if Self::status_rows(sl, 1, &mut rows).is_none() {
                continue;
            }
            let Some(Load::Loaded(schemas)) = sl else {
                continue;
            };
            for s in schemas {
                self.push_schema_rows(id, s, &mut rows);
            }
            self.push_conn_folder_rows(id, d, &mut rows);
        }
        if !self.filter.is_empty() {
            rows = filter_rows(rows, &self.filter);
        }
        self.rows = rows;
        if self.reveal
            && let Some(ix) = self.selected_ix()
        {
            self.reveal = false;
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }

    /// Rows of one schema: its row and, when open, its category folders.
    fn push_schema_rows(&self, id: &str, s: &str, rows: &mut Vec<(usize, Row)>) {
        let (id, s) = (&id.to_string(), &s.to_string());
        let sopen = self.expanded.contains(&key(&[id, s]));
        rows.push((
            1,
            Row::Schema {
                conn: id.clone(),
                schema: s.clone(),
                open: sopen,
            },
        ));
        if !self.expanded.contains(&key(&[id, s])) {
            return;
        }
        // Category folders, as the driver supports them (DBeaver-like).
        for kind in self.kinds(id) {
            self.push_folder_rows(id, s, kind, rows);
        }
    }

    /// Rows of one category folder of a schema: its row and, when open, the objects below.
    fn push_folder_rows(
        &self,
        id: &str,
        s: &str,
        kind: DbObjectKind,
        rows: &mut Vec<(usize, Row)>,
    ) {
        let (id, s) = (&id.to_string(), &s.to_string());
        let ol = self.objects.get(&(id.clone(), s.clone()));
        let fopen = self.expanded.contains(&folder_key(id, s, kind));
        let lk: LKey = (id.clone(), s.clone(), kind);
        let table_like = self.is_table_list(id, kind);
        let of = self.pages.get(&lk).and_then(|p| p.total);
        let count = if table_like {
            match ol {
                Some(Load::Loaded(objs)) => {
                    Some(objs.iter().filter(|o| same_kind(o, kind)).count())
                }
                _ => None,
            }
        } else {
            match self.lists.get(&(id.clone(), s.clone(), kind)) {
                Some(Load::Loaded(v)) => Some(v.len()),
                _ => None,
            }
        };
        rows.push((
            2,
            Row::Folder {
                conn: id.clone(),
                schema: s.clone(),
                kind,
                open: fopen,
                count,
                of,
            },
        ));
        if !fopen {
            return;
        }
        if table_like {
            if Self::status_rows(ol, 3, rows).is_none() {
                return;
            }
            let Some(Load::Loaded(objs)) = ol else {
                return;
            };
            for o in objs.iter().filter(|o| same_kind(o, kind)) {
                let oopen = self.expanded.contains(&key(&[id, s, &o.name]));
                rows.push((
                    3,
                    Row::Object {
                        conn: id.clone(),
                        schema: s.clone(),
                        obj: o.clone(),
                        open: oopen,
                    },
                ));
                if !oopen {
                    continue;
                }
                let cl = self.columns.get(&(id.clone(), s.clone(), o.name.clone()));
                if Self::status_rows(cl, 4, rows).is_none() {
                    continue;
                }
                if let Some(Load::Loaded(cols)) = cl {
                    rows.extend(cols.iter().map(|c| (4, Row::Column(c.clone()))));
                }
            }
        } else {
            let l = self.lists.get(&(id.clone(), s.clone(), kind));
            if Self::status_rows(l, 3, rows).is_none() {
                return;
            }
            if let Some(Load::Loaded(v)) = l {
                // A name filter on a truncated folder: what the server found.
                let v = match self.found.get(&lk) {
                    Some((q, Load::Loaded(f))) if *q == self.filter => f,
                    _ => v,
                };
                if v.is_empty() {
                    rows.push((3, Row::Note(t!("objects.none").into_owned())));
                }
                let table_kind = matches!(kind, DbObjectKind::Table | DbObjectKind::View);
                for e in v {
                    if table_kind {
                        let obj = SchemaObject {
                            name: e.name.clone(),
                            kind: if kind == DbObjectKind::View {
                                ObjectKind::View
                            } else {
                                ObjectKind::Table
                            },
                        };
                        let oopen = self.expanded.contains(&key(&[id, s, &obj.name]));
                        rows.push((
                            3,
                            Row::Object {
                                conn: id.clone(),
                                schema: s.clone(),
                                obj: obj.clone(),
                                open: oopen,
                            },
                        ));
                        if oopen {
                            let cl = self.columns.get(&(id.clone(), s.clone(), obj.name.clone()));
                            if Self::status_rows(cl, 4, rows).is_some()
                                && let Some(Load::Loaded(cols)) = cl
                            {
                                rows.extend(cols.iter().map(|c| (4, Row::Column(c.clone()))));
                            }
                        }
                    } else {
                        rows.push((
                            3,
                            Row::Entry {
                                conn: id.clone(),
                                schema: s.clone(),
                                kind,
                                entry: e.clone(),
                            },
                        ));
                    }
                }
                if self.filter.is_empty() && self.truncated(&lk) {
                    let p = self.pages.get(&lk);
                    rows.push((
                        3,
                        Row::More {
                            conn: id.clone(),
                            schema: s.clone(),
                            kind,
                            shown: v.len(),
                            total: p.and_then(|p| p.total),
                            busy: p.is_some_and(|p| p.busy),
                        },
                    ));
                }
            }
        }
    }

    /// Connection level folders: users / roles and server info.
    fn push_conn_folder_rows(
        &self,
        id: &String,
        d: &Option<Arc<DriverHandle>>,
        rows: &mut Vec<(usize, Row)>,
    ) {
        let sqlite = d.as_ref().is_some_and(|d| d.is_sqlite());
        for info in [false, true] {
            if sqlite && !info {
                continue;
            }
            let k = key(&[id, if info { "#info" } else { "#principals" }]);
            let fopen = self.expanded.contains(&k);
            rows.push((
                1,
                Row::ConnFolder {
                    conn: id.clone(),
                    info,
                    open: fopen,
                },
            ));
            if !fopen {
                continue;
            }
            if info {
                let l = self.infos.get(id);
                if Self::status_rows(l, 2, rows).is_none() {
                    continue;
                }
                if let Some(Load::Loaded(v)) = l {
                    rows.extend(v.iter().map(|i| (2, Row::Info(i.clone()))));
                }
            } else {
                let l = self.principals.get(id);
                if Self::status_rows(l, 2, rows).is_none() {
                    continue;
                }
                if let Some(Load::Loaded(v)) = l {
                    rows.extend(v.iter().map(|p| (2, Row::Principal(p.clone()))));
                }
            }
        }
    }
}

impl ObjectTree {
    /// The shell could not open `conn`: show it as the connection's error row.
    pub fn connect_failed(&mut self, conn: &str, msg: String, cx: &mut Context<Self>) {
        self.schemas.insert(conn.to_string(), Load::Failed(msg));
        self.rebuild();
        cx.notify();
    }
}
