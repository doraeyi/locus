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
            widest: None,
            tickets: HashMap::new(),
            seq: 0,
            ddl_timers: HashMap::new(),
            pending_ddl: Vec::new(),
        }
    }

    /// Called by the shell when the Space or a connection's state changed.
    pub fn set_conns(
        &mut self,
        conns: Vec<(String, String, Option<Arc<DriverHandle>>)>,
        cx: &mut Context<Self>,
    ) {
        let same = conns.len() == self.conns.len()
            && conns.iter().zip(&self.conns).all(|(a, b)| {
                // A reconnect hands out another driver: the old one is dead.
                let driver = match (&a.2, &b.2) {
                    (Some(x), Some(y)) => Arc::ptr_eq(x, y),
                    (x, y) => x.is_none() && y.is_none(),
                };
                a.0 == b.0 && a.1 == b.1 && driver
            });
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
                self.load(Node::Schemas(c), cx);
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

    /// Opens or closes a connection, schema, folder or table row.
    pub(super) fn toggle(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some((_, row)) = self.rows.get(ix) else {
            return;
        };
        let k = match row {
            Row::Conn { id, .. } => key(&[id]),
            Row::Schema { conn, schema, .. } => key(&[conn, schema]),
            Row::Object {
                conn, schema, obj, ..
            } => key(&[conn, schema, &obj.name]),
            Row::Folder {
                conn, schema, kind, ..
            } => folder_key(conn, schema, *kind),
            Row::ConnFolder { conn, info, .. } => {
                key(&[conn, if *info { "#info" } else { "#principals" }])
            }
            _ => return,
        };
        let closed_conn = match row {
            Row::Conn {
                id,
                connected: false,
                ..
            } => Some(id.clone()),
            _ => None,
        };
        if !self.expanded.remove(&k) {
            self.expanded.insert(k);
            match closed_conn {
                Some(id) => {
                    self.schemas.insert(id.clone(), Load::Loading);
                    cx.emit(ObjectsEvent::Connect(id));
                }
                None => {
                    self.load_missing(cx);
                    self.search_server(cx);
                }
            }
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
        {
            cx.emit(ObjectsEvent::OpenTable {
                conn_id: conn,
                schema,
                table: obj.name,
            });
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
        self.widest = widest_row(&rows);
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
        // Below a connection or schema that matches, a folder is browsed, not searched.
        let searching = !self.filter.is_empty() && !self.container_hit(id, s);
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
                let found = self
                    .found
                    .get(&lk)
                    .filter(|(q, _)| searching && *q == self.filter)
                    .map(|(_, l)| l);
                let v = match found {
                    Some(Load::Loaded(f)) => f,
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
                // Until the server answered, only the rows loaded so far were searched: say so.
                match found {
                    Some(Load::Loading) => rows.push((3, Row::Search(None))),
                    Some(Load::Failed(e)) => rows.push((3, Row::Search(Some(e.clone())))),
                    _ => {}
                }
                if !searching && self.truncated(&lk) {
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
