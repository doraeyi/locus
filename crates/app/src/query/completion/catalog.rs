use super::*;

const LOG: locus_log::Logger = locus_log::scoped!("completion");

const KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "NULL",
    "IS",
    "IN",
    "LIKE",
    "BETWEEN",
    "EXISTS",
    "JOIN",
    "LEFT",
    "RIGHT",
    "INNER",
    "OUTER",
    "CROSS",
    "ON",
    "USING",
    "GROUP BY",
    "ORDER BY",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "AS",
    "DISTINCT",
    "UNION",
    "ALL",
    "INSERT INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE FROM",
    "CREATE TABLE",
    "ALTER TABLE",
    "DROP TABLE",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "ASC",
    "DESC",
    "COUNT",
    "SUM",
    "AVG",
    "MIN",
    "MAX",
    "COALESCE",
    "IFNULL",
    "CAST",
    "CONCAT",
    "NOW",
    "SHOW",
    "DESCRIBE",
    "EXPLAIN",
    "WITH",
    "START TRANSACTION",
    "COMMIT",
    "ROLLBACK",
    "PRIMARY KEY",
    "FOREIGN KEY",
    "REFERENCES",
    "INDEX",
    "DEFAULT",
    "AUTO_INCREMENT",
    "TRUE",
    "FALSE",
];

/// Rows one prefix read asks the server for (the popup shows at most 200).
const PREFIX_ROWS: u32 = 500;

impl SqlCompletions {
    /// Builds the item list for `ask.prefix` (after `ask.qualifier.` if any)
    /// from the cache, and says which catalog pieces are missing.
    pub(super) fn answer(&self, conn: &str, ask: &Ask) -> (Vec<CompletionItem>, Vec<Need>) {
        let Ask {
            qualifier,
            quoted,
            prefix,
            stmt,
            before,
            fold,
            by_prefix,
        } = ask;
        let (fold, by_prefix, quoted) = (*fold, *by_prefix, *quoted);
        let (qualifier, prefix, stmt, before) = (
            qualifier.as_deref(),
            prefix.as_str(),
            stmt.as_str(),
            before.as_str(),
        );
        let cache = self.cache.lock();
        let c = cache.get(conn);
        let mut items = Vec::new();
        let mut needs = Vec::new();
        let p = prefix.to_lowercase();
        let ok = |s: &str| p.is_empty() || s.to_lowercase().starts_with(&p);
        let current = c.and_then(|c| c.current.clone()).flatten();
        if c.is_none_or(|c| c.current.is_none()) {
            needs.push(Need::Current);
        }
        let known: &[String] = c.and_then(|c| c.schemas.as_deref()).unwrap_or(&[]);
        let expect = expect_of(before, prefix);
        let refs = table_refs(stmt);
        // Names of one schema starting with the typed prefix: the whole list, or the
        // slice for this prefix; asks for it when it is not cached yet.
        let add_objects = |items: &mut Vec<CompletionItem>, needs: &mut Vec<Need>, schema: &str| {
            let have: Option<Vec<CompletionItem>> = c.and_then(|c| {
                if by_prefix {
                    let objs = c.slices.get(schema)?.lookup(prefix)?;
                    Some(objs.iter().filter(|o| ok(&o.name)).map(obj_item).collect())
                } else {
                    let objs = c.objects.get(schema)?;
                    Some(objs.iter().filter(|o| ok(&o.name)).map(obj_item).collect())
                }
            });
            match have {
                Some(v) => items.extend(v),
                None if by_prefix => needs.push(Need::Prefixed(schema.into(), prefix.into())),
                None => needs.push(Need::Objects(schema.into())),
            }
        };
        // `(schema, table, table as written)` of an alias or table named in the statement;
        // the first two are what the catalog knows them by.
        let resolve = |name: &str| -> Option<(String, String, String)> {
            refs.iter()
                .find(|(a, _, t)| a.eq_ignore_ascii_case(name) || t.eq_ignore_ascii_case(name))
                .and_then(|(_, s, t)| {
                    let s = s.clone().or_else(|| current.clone())?;
                    Some((
                        resolve_ident(fold, &s, false, known),
                        fold_ident(fold, t),
                        t.clone(),
                    ))
                })
        };
        match qualifier {
            Some(q) => {
                // alias / table -> its columns; schema -> its tables.
                let columns_of =
                    |items: &mut Vec<CompletionItem>,
                     needs: &mut Vec<Need>,
                     (schema, table, written): (String, String, String)| {
                        let key = (schema, table);
                        match c.and_then(|c| c.columns.get(&key)) {
                            Some(cols) => {
                                items.extend(cols.iter().filter(|x| ok(&x.name)).map(|x| {
                                    item(
                                        x.name.clone(),
                                        CompletionItemKind::FIELD,
                                        Some(x.type_name.clone()),
                                    )
                                }))
                            }
                            None => {
                                let alt = (written != key.1).then_some(written);
                                needs.push(Need::Columns(key.0, key.1, alt));
                            }
                        }
                    };
                if let Some(key) = resolve(q) {
                    columns_of(&mut items, &mut needs, key);
                } else if c.is_none_or(|c| c.schemas.is_none()) {
                    // Whether `q` is a schema is known once the list is here.
                    needs.push(Need::Schemas);
                } else {
                    let s = resolve_ident(fold, q, quoted, known);
                    if known.contains(&s) {
                        add_objects(&mut items, &mut needs, &s);
                    } else if let Some(cur) = &current {
                        // Not a schema: a table of the current schema (`fnd_user.`).
                        let t = if quoted {
                            q.to_string()
                        } else {
                            fold_ident(fold, q)
                        };
                        columns_of(&mut items, &mut needs, (cur.clone(), t, q.to_string()));
                    }
                }
            }
            None => {
                // After JOIN / ON: tables related by a foreign key, first.
                if let Some(ctx) = joinsug::context(before, prefix) {
                    let head = before.strip_suffix(prefix).unwrap_or(before);
                    let jrefs = table_refs(head);
                    let mut schemas: Vec<String> = jrefs
                        .iter()
                        .filter_map(|(_, s, _)| s.as_deref())
                        .map(|s| resolve_ident(fold, s, false, known))
                        .collect();
                    schemas.extend(current.clone());
                    schemas.sort();
                    schemas.dedup();
                    let mut rels: Vec<Rel> = Vec::new();
                    for s in schemas {
                        match c.and_then(|c| c.fks.get(&s)) {
                            Some(v) => rels.extend(v.iter().cloned().map(|fk| Rel {
                                schema: s.clone(),
                                fk,
                            })),
                            None => needs.push(Need::Fks(s)),
                        }
                    }
                    let q = c.and_then(|c| c.quote).unwrap_or('"');
                    match ctx {
                        Ctx::AfterJoin => {
                            for s in joinsug::suggest_tables(&rels, &jrefs, current.as_deref(), q) {
                                let text = s.insert_with_on(q);
                                if ok(&text) {
                                    items.push(item(
                                        text,
                                        CompletionItemKind::CLASS,
                                        Some(format!("FK {}", s.key)),
                                    ));
                                }
                            }
                        }
                        Ctx::AfterOn => {
                            for on in joinsug::suggest_on(&rels, &jrefs, current.as_deref(), q) {
                                if ok(&on) {
                                    items.push(item(
                                        on,
                                        CompletionItemKind::SNIPPET,
                                        Some(t!("sq.fk_on").into_owned()),
                                    ));
                                }
                            }
                        }
                    }
                }
                for k in KEYWORDS {
                    if (!p.is_empty() || expect == Expect::Any) && ok(k) {
                        items.push(item((*k).to_string(), CompletionItemKind::KEYWORD, None));
                    }
                }
                match c.and_then(|c| c.schemas.as_ref()) {
                    Some(s) => items.extend(
                        s.iter()
                            .filter(|x| ok(x))
                            .map(|x| item(x.clone(), CompletionItemKind::MODULE, None)),
                    ),
                    None => needs.push(Need::Schemas),
                }
                if let Some(cur) = &current {
                    add_objects(&mut items, &mut needs, cur);
                }
                // Columns of the tables named in this statement.
                for (alias, _, _) in &refs {
                    if let Some((schema, table, written)) = resolve(alias) {
                        let key = (schema, table);
                        match c.and_then(|c| c.columns.get(&key)) {
                            Some(cols) => {
                                items.extend(cols.iter().filter(|x| ok(&x.name)).map(|x| {
                                    item(
                                        x.name.clone(),
                                        CompletionItemKind::FIELD,
                                        Some(format!("{} · {}", key.1, x.type_name)),
                                    )
                                }))
                            }
                            None => {
                                let alt = (written != key.1).then_some(written);
                                needs.push(Need::Columns(key.0, key.1, alt));
                            }
                        }
                    }
                }
            }
        }
        // What the position asks for goes first (stable: FK suggestions already lead).
        if expect != Expect::Any {
            items.sort_by_key(|i| rank(expect, i));
        }
        items.dedup_by(|a, b| a.label == b.label && a.kind == b.kind);
        // Schemas matching a typed prefix are few: keep them ahead of the cut, or a
        // large schema's tables (Oracle EBS: hundreds of `MS*` names) push `MSI` out.
        if !p.is_empty() {
            let lead = items.iter().take_while(|i| rank(expect, i) == 0).count();
            let (schemas, rest): (Vec<_>, Vec<_>) = items
                .drain(lead..)
                .partition(|i| i.kind == Some(CompletionItemKind::MODULE));
            items.extend(schemas);
            items.extend(rest);
        }
        items.truncate(200);
        (items, needs)
    }
}

fn obj_item(o: &SchemaObject) -> CompletionItem {
    let kind = if o.kind == ObjectKind::View {
        CompletionItemKind::INTERFACE
    } else {
        CompletionItemKind::CLASS
    };
    let detail = (o.kind == ObjectKind::Synonym).then(|| "SYNONYM".to_string());
    item(o.name.clone(), kind, detail)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Need {
    Current,
    Schemas,
    /// Every table and view of a schema.
    Objects(String),
    /// The names of a schema that start with a prefix.
    Prefixed(String, String),
    /// Columns of `(schema, table)`; the second spelling of the table is tried when the first has none.
    Columns(String, String, Option<String>),
    Fks(String),
}

/// Fetches what `needs` lists into the cache.
/// Logs a failed catalog fetch: connection id and error kind only (the message can echo SQL).
fn warn_catalog(conn: &str, what: &str, e: &locus_core::connection::db::DbError) {
    locus_log::warn!(
        LOG => "completion catalog failed conn={} what={} kind={:?} code={:?}",
        conn,
        what,
        e.kind,
        e.code
    );
}

async fn fill(cache: Cache, conn: String, driver: Arc<DriverHandle>, needs: Vec<Need>) {
    let Some(cat) = driver.catalog() else { return };
    let _t = locus_log::time!(LOG => "completion catalog fill").warn_if_gt(Duration::from_secs(5));
    for n in needs {
        match n {
            Need::Current => {
                if let Ok(cur) = cat
                    .current_schema()
                    .await
                    .inspect_err(|e| warn_catalog(&conn, "current_schema", e))
                {
                    cache.lock().entry(conn.clone()).or_default().current = Some(cur);
                }
            }
            Need::Schemas => {
                if let Ok(s) = cat
                    .schemas()
                    .await
                    .inspect_err(|e| warn_catalog(&conn, "schemas", e))
                {
                    cache.lock().entry(conn.clone()).or_default().schemas = Some(s);
                }
            }
            Need::Objects(s) => {
                if let Ok(o) = cat
                    .objects(&s)
                    .await
                    .inspect_err(|e| warn_catalog(&conn, "objects", e))
                {
                    cache
                        .lock()
                        .entry(conn.clone())
                        .or_default()
                        .objects
                        .insert(s, o);
                }
            }
            Need::Prefixed(s, p) => {
                if let Ok(slice) = cat
                    .objects_by_prefix(&s, &p, PREFIX_ROWS)
                    .await
                    .inspect_err(|e| warn_catalog(&conn, "objects by prefix", e))
                {
                    cache
                        .lock()
                        .entry(conn.clone())
                        .or_default()
                        .slices
                        .entry(s)
                        .or_default()
                        .insert(&p, slice);
                }
            }
            Need::Fks(s) => {
                let q = driver
                    .quote_identifier("a")
                    .chars()
                    .next()
                    .filter(|c| !c.is_alphanumeric());
                // A failed read is not cached: the next keystroke asks again.
                if let Ok(fks) = cat
                    .foreign_keys(&s)
                    .await
                    .inspect_err(|e| warn_catalog(&conn, "foreign_keys", e))
                {
                    let mut g = cache.lock();
                    let e = g.entry(conn.clone()).or_default();
                    e.fks.insert(s, fks);
                    e.quote = q.or(Some('"'));
                }
            }
            Need::Columns(s, t, alt) => {
                let mut res = cat.columns(&s, &t).await;
                if let (Ok(v), Some(alt)) = (&res, &alt)
                    && v.is_empty()
                {
                    res = cat.columns(&s, alt).await;
                }
                if let Ok(c) = res.inspect_err(|e| warn_catalog(&conn, "columns", e)) {
                    cache
                        .lock()
                        .entry(conn.clone())
                        .or_default()
                        .columns
                        .insert((s, t), c);
                }
            }
        }
    }
}

/// Fetches what `needs` lists and answers again. A qualifier can need the schema list
/// before it knows what to ask for, so this repeats while there is something new to
/// fetch; a round that brings nothing (a failed read is not cached) ends it, and the
/// next keystroke asks again.
pub(super) async fn settle(
    me: &SqlCompletions,
    conn: &str,
    driver: Arc<DriverHandle>,
    ask: &Ask,
    mut needs: Vec<Need>,
) -> Vec<CompletionItem> {
    for _ in 0..3 {
        fill(
            me.cache.clone(),
            conn.to_string(),
            driver.clone(),
            needs.clone(),
        )
        .await;
        let (items, more) = me.answer(conn, ask);
        if more.is_empty() || more == needs {
            return items;
        }
        needs = more;
    }
    me.answer(conn, ask).0
}
#[cfg(test)]
#[path = "catalog_tests.rs"]
mod catalog_tests;
#[cfg(test)]
#[path = "live_tests.rs"]
mod live_tests;
