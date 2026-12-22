//! What the tree has loaded and how it is read again: every loadable node, the reads
//! themselves, and refresh (whole tree, one connection, one schema or one folder).
//!
//! A read never clears what is already shown: the old rows stay until the new ones
//! arrive, so a refresh does not flash or move the scroll position.
use super::*;
use locus_core::connection::db::{CatalogFuture, DbError};

/// One thing read from the server.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum Node {
    Schemas(String),
    /// Tables and views of a schema (engines without `list_page`).
    Objects(String, String),
    Columns(String, String, String),
    List(LKey),
    /// Server-side name search in a truncated folder.
    Found(LKey),
    Principals(String),
    Info(String),
}

impl Node {
    fn conn(&self) -> &str {
        match self {
            Node::Schemas(c) | Node::Principals(c) | Node::Info(c) => c,
            Node::Objects(c, _) | Node::Columns(c, _, _) => c,
            Node::List(k) | Node::Found(k) => &k.0,
        }
    }

    fn schema(&self) -> Option<&str> {
        match self {
            Node::Schemas(_) | Node::Principals(_) | Node::Info(_) => None,
            Node::Objects(_, s) | Node::Columns(_, s, _) => Some(s),
            Node::List(k) | Node::Found(k) => Some(&k.1),
        }
    }
}

/// How long a refresh after DDL waits for more DDL.
const DDL_SETTLE: Duration = Duration::from_millis(150);

fn loaded<T>(r: Result<T, DbError>) -> Load<T> {
    r.map(Load::Loaded)
        .unwrap_or_else(|e| Load::Failed(e.message))
}

/// Shows "Loading" only where nothing is shown yet.
fn begin<K: std::hash::Hash + Eq, T>(map: &mut HashMap<K, Load<T>>, k: K) {
    let e = map.entry(k).or_insert(Load::Loading);
    if !matches!(e, Load::Loaded(_)) {
        *e = Load::Loading;
    }
}

impl ObjectTree {
    /// Runs one catalog read. The answer of an older read of the same node is dropped.
    fn fetch<T: 'static>(
        &mut self,
        node: Node,
        fut: CatalogFuture<T>,
        done: impl FnOnce(&mut Self, Result<T, DbError>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.seq += 1;
        let ticket = self.seq;
        self.tickets.insert(node.clone(), ticket);
        cx.spawn(async move |this, cx| {
            let _t = locus_log::time!(LOG => "load tree node").warn_if_gt(Duration::from_secs(5));
            let r = fut.await;
            if let Err(ref e) = r {
                locus_log::warn!(
                    LOG => "tree load failed node={:?} kind={:?} code={:?}",
                    node,
                    e.kind,
                    e.code
                );
            }
            let _ = this.update(cx, |t, cx| {
                if t.tickets.get(&node) != Some(&ticket) {
                    return;
                }
                t.tickets.remove(&node);
                done(t, r, cx);
                t.rebuild();
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads a node (again).
    pub(super) fn load(&mut self, node: Node, cx: &mut Context<Self>) {
        let Some(d) = self.driver(node.conn()) else {
            return;
        };
        let Some(cat) = d.catalog() else { return };
        match node.clone() {
            Node::Schemas(c) => {
                let fut = cat.schemas();
                begin(&mut self.schemas, c.clone());
                self.fetch(
                    node,
                    fut,
                    move |t, r, cx| {
                        t.schemas.insert(c, loaded(r));
                        t.load_missing(cx);
                    },
                    cx,
                );
            }
            Node::Objects(c, s) => {
                let fut = cat.objects(&s);
                begin(&mut self.objects, (c.clone(), s.clone()));
                self.fetch(
                    node,
                    fut,
                    move |t, r, _| {
                        t.objects.insert((c, s), loaded(r));
                    },
                    cx,
                );
            }
            Node::Columns(c, s, o) => {
                let fut = cat.columns(&s, &o);
                begin(&mut self.columns, (c.clone(), s.clone(), o.clone()));
                self.fetch(
                    node,
                    fut,
                    move |t, r, _| {
                        t.columns.insert((c, s, o), loaded(r));
                    },
                    cx,
                );
            }
            Node::List(k) => {
                let cap = self.pages.get(&k).map_or(TREE_CAP, |p| p.cap);
                self.load_list(k, cap, false, cx);
            }
            Node::Found(k) => {
                let q = self.filter.clone();
                let fut = cat.list_page(&k.1, k.2, Some(&q), FILTER_CAP);
                // The rows of the same search stay while it is asked again.
                if !matches!(self.found.get(&k), Some((old, Load::Loaded(_))) if *old == q) {
                    self.found.insert(k.clone(), (q.clone(), Load::Loading));
                }
                self.fetch(
                    node,
                    fut,
                    move |t, r, _| {
                        t.found.insert(k, (q, loaded(r.map(|p| p.entries))));
                    },
                    cx,
                );
            }
            Node::Principals(c) => {
                let fut = cat.principals(TREE_CAP);
                begin(&mut self.principals, c.clone());
                self.fetch(
                    node,
                    fut,
                    move |t, r, _| {
                        t.principals.insert(c, loaded(r));
                    },
                    cx,
                );
            }
            Node::Info(c) => {
                let fut = cat.server_info(TREE_CAP);
                begin(&mut self.infos, c.clone());
                self.fetch(
                    node,
                    fut,
                    move |t, r, _| {
                        t.infos.insert(c, loaded(r));
                    },
                    cx,
                );
            }
        }
    }

    /// Reads the first `cap` rows of a folder. `more`: "load more" was clicked, so the button
    /// spins and a failure leaves the rows that are there.
    fn load_list(&mut self, k: LKey, cap: u32, more: bool, cx: &mut Context<Self>) {
        let Some(d) = self.driver(&k.0) else { return };
        let Some(fut) = d.catalog().map(|c| c.list_page(&k.1, k.2, None, cap)) else {
            return;
        };
        begin(&mut self.lists, k.clone());
        let page = self.pages.entry(k.clone()).or_insert(Page {
            cap,
            total: None,
            busy: false,
        });
        page.busy = more;
        self.fetch(
            Node::List(k.clone()),
            fut,
            move |t, r, cx| {
                match r {
                    Ok(p) => {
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
                    Err(e) => {
                        if let Some(p) = t.pages.get_mut(&k) {
                            p.busy = false;
                        }
                        if !more {
                            t.lists.insert(k, Load::Failed(e.message));
                        }
                    }
                }
                t.search_server(cx);
            },
            cx,
        );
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
        self.load_list(k, cap, true, cx);
        self.rebuild();
        cx.notify();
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
            .filter(|k| {
                self.expanded.contains(&folder_key(&k.0, &k.1, k.2))
                    && self.truncated(k)
                    && !self.container_hit(&k.0, &k.1)
                    && !self.found.get(k).is_some_and(|(q, _)| *q == self.filter)
            })
            .cloned()
            .collect();
        for k in ks {
            self.load(Node::Found(k), cx);
        }
    }

    fn has(&self, n: &Node) -> bool {
        match n {
            Node::Schemas(c) => self.schemas.contains_key(c),
            Node::Objects(c, s) => self.objects.contains_key(&(c.clone(), s.clone())),
            Node::Columns(c, s, o) => self
                .columns
                .contains_key(&(c.clone(), s.clone(), o.clone())),
            Node::List(k) => self.lists.contains_key(k),
            Node::Found(k) => self.found.contains_key(k),
            Node::Principals(c) => self.principals.contains_key(c),
            Node::Info(c) => self.infos.contains_key(c),
        }
    }

    /// Every node whose rows are listed: it and all of its parents are expanded.
    pub(super) fn open_nodes(&self) -> Vec<Node> {
        let mut out = Vec::new();
        let is_open = |p: &[&str]| self.expanded.contains(&key(p));
        for k in &self.expanded {
            let p: Vec<&str> = k.split('\u{1f}').collect();
            let c = p[0];
            if !is_open(&[c]) || self.driver(c).is_none_or(|d| d.catalog().is_none()) {
                continue;
            }
            let conn = c.to_string();
            if p.len() == 1 {
                out.push(Node::Schemas(conn));
                continue;
            }
            match p[1] {
                "#info" => {
                    out.push(Node::Info(conn));
                    continue;
                }
                "#principals" => {
                    out.push(Node::Principals(conn));
                    continue;
                }
                _ => {}
            }
            let s = p[1];
            let listed = matches!(self.schemas.get(c),
                Some(Load::Loaded(v)) if v.iter().any(|x| x == s));
            if !listed || !is_open(&[c, s]) {
                continue;
            }
            let schema = s.to_string();
            match p.get(2) {
                // The folders of these engines count from one list.
                None if !self.paged(c) => out.push(Node::Objects(conn, schema)),
                None => {}
                Some(f) if f.starts_with('#') => {
                    if let Some(kind) = self
                        .kinds(c)
                        .into_iter()
                        .find(|kind| folder_key(c, s, *kind) == *k)
                        && !self.is_table_list(c, kind)
                    {
                        out.push(Node::List((conn, schema, kind)));
                    }
                }
                Some(o) => {
                    let folder_open = [DbObjectKind::Table, DbObjectKind::View]
                        .iter()
                        .any(|kind| self.expanded.contains(&folder_key(c, s, *kind)));
                    if folder_open {
                        out.push(Node::Columns(conn, schema, o.to_string()));
                    }
                }
            }
        }
        out
    }

    /// Reads what is open and was never read.
    pub(super) fn load_missing(&mut self, cx: &mut Context<Self>) {
        for n in self.open_nodes() {
            if !self.has(&n) {
                self.load(n, cx);
            }
        }
    }

    /// Reads the open part of the tree again: all of it, one connection or one schema. What is
    /// closed is forgotten, and read when it is opened next.
    pub(super) fn reload(
        &mut self,
        conn: Option<&str>,
        schema: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        match conn {
            Some(c) => crate::diagram::meta::invalidate(c, schema),
            None => crate::diagram::meta::invalidate_all(),
        }
        let in_scope = |n: &Node| {
            conn.is_none_or(|c| n.conn() == c)
                && schema.is_none_or(|s| n.schema() == Some(s))
                // A closed connection keeps its state (its error, or what it showed).
                && self.driver(n.conn()).is_some()
        };
        let mut nodes: Vec<Node> = self.open_nodes();
        // The sidebar reads whether the schema list came through, open or not.
        for c in self.schemas.keys() {
            let n = Node::Schemas(c.clone());
            if !nodes.contains(&n) {
                nodes.push(n);
            }
        }
        // A search in progress is asked again as well.
        for (k, (q, _)) in &self.found {
            if *q == self.filter && nodes.contains(&Node::List(k.clone())) {
                nodes.push(Node::Found(k.clone()));
            }
        }
        nodes.retain(|n| in_scope(n));
        let keep: HashSet<Node> = nodes.iter().cloned().collect();
        let stale: Vec<Node> = self
            .cached_nodes()
            .into_iter()
            .chain(self.tickets.keys().cloned())
            .filter(|n| in_scope(n) && !keep.contains(n))
            .collect();
        for n in stale {
            self.forget(&n);
        }
        for n in nodes {
            self.load(n, cx);
        }
        self.rebuild();
        cx.notify();
    }

    fn cached_nodes(&self) -> Vec<Node> {
        let mut v: Vec<Node> = Vec::new();
        v.extend(self.schemas.keys().cloned().map(Node::Schemas));
        v.extend(
            self.objects
                .keys()
                .map(|k| Node::Objects(k.0.clone(), k.1.clone())),
        );
        v.extend(
            self.columns
                .keys()
                .map(|k| Node::Columns(k.0.clone(), k.1.clone(), k.2.clone())),
        );
        v.extend(self.lists.keys().cloned().map(Node::List));
        v.extend(self.found.keys().cloned().map(Node::Found));
        v.extend(self.principals.keys().cloned().map(Node::Principals));
        v.extend(self.infos.keys().cloned().map(Node::Info));
        v
    }

    /// Drops a node's rows and the answer that may still be on its way.
    fn forget(&mut self, n: &Node) {
        self.tickets.remove(n);
        match n {
            Node::Schemas(c) => {
                self.schemas.remove(c);
            }
            Node::Objects(c, s) => {
                self.objects.remove(&(c.clone(), s.clone()));
            }
            Node::Columns(c, s, o) => {
                self.columns.remove(&(c.clone(), s.clone(), o.clone()));
            }
            Node::List(k) => {
                self.lists.remove(k);
                self.pages.remove(k);
            }
            Node::Found(k) => {
                self.found.remove(k);
            }
            Node::Principals(c) => {
                self.principals.remove(c);
            }
            Node::Info(c) => {
                self.infos.remove(c);
            }
        }
    }

    /// The panel's Refresh button.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.reload(None, None, cx);
        // An open connection that could not be reached is tried again.
        let retry: Vec<String> = self
            .conns
            .iter()
            .filter(|c| {
                c.2.is_none()
                    && self.expanded.contains(&key(&[&c.0]))
                    && matches!(self.schemas.get(&c.0), Some(Load::Failed(_)))
            })
            .map(|c| c.0.clone())
            .collect();
        for c in retry {
            self.schemas.insert(c.clone(), Load::Loading);
            cx.emit(ObjectsEvent::Connect(c));
        }
        self.rebuild();
        cx.notify();
    }

    /// "Refresh" on a folder: its list, and the columns shown below its tables.
    pub(super) fn refresh_folder(
        &mut self,
        conn: &str,
        schema: &str,
        kind: DbObjectKind,
        cx: &mut Context<Self>,
    ) {
        let tables = matches!(kind, DbObjectKind::Table | DbObjectKind::View);
        let own = if self.is_table_list(conn, kind) {
            Node::Objects(conn.to_string(), schema.to_string())
        } else {
            Node::List((conn.to_string(), schema.to_string(), kind))
        };
        if tables {
            crate::diagram::meta::invalidate(conn, Some(schema));
            let open = self.open_nodes();
            let cols: Vec<Node> = self
                .cached_nodes()
                .into_iter()
                .filter(|n| {
                    matches!(n, Node::Columns(..)) && n.conn() == conn && n.schema() == Some(schema)
                })
                .collect();
            for n in cols {
                if open.contains(&n) {
                    self.load(n, cx);
                } else {
                    self.forget(&n);
                }
            }
        }
        if let Node::List(k) = &own {
            self.found.remove(k);
            self.tickets.remove(&Node::Found(k.clone()));
        }
        self.load(own, cx);
        self.rebuild();
        cx.notify();
    }

    /// DDL ran on `conn`: its open part is read again, once for DDL that follows closely.
    pub fn refresh_after_ddl(&mut self, conn: &str, cx: &mut Context<Self>) {
        let c = conn.to_string();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DDL_SETTLE).await;
            let _ = this.update(cx, |t, cx| t.reload(Some(&c), None, cx));
        });
        // Replacing the task drops the earlier timer.
        self.ddl_timers.insert(conn.to_string(), task);
    }
}
