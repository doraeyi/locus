//! Editing a result that joins tables. Every column keeps the table it comes from
//! (the driver's column origin); a table whose whole primary key is in the result can
//! be edited and linked to, the rest stays read-only with a reason. The planning here
//! is plain data in, data out, so it is tested without a window or a server.
use super::*;
use locus_core::connection::db::{ColumnInfo, ColumnOrigin};

/// The result columns that come from one table of a join.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct JoinGroup {
    pub schema: String,
    pub table: String,
    /// Result column indexes.
    pub cols: Vec<usize>,
    /// Table column name of each of `cols`.
    pub names: Vec<String>,
    /// The same table column is in the result twice (a self-join, or one column
    /// repeated): which row a cell belongs to cannot be told, so none is editable.
    pub repeated: bool,
}

/// What the column origins of a result say.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum OriginPlan {
    /// A column is not a table column (or there is none): the whole result is read-only.
    Expression,
    /// Columns of one table only.
    Single,
    /// Columns of several tables; `loose` are the result columns of no table
    /// (expressions, derived tables).
    Joined {
        groups: Vec<JoinGroup>,
        loose: Vec<usize>,
    },
}

/// Groups the result columns by origin table, in order of first appearance.
pub(super) fn plan_origins(origins: &[Option<ColumnOrigin>]) -> OriginPlan {
    // An empty schema is a column of a derived table: it has no table of its own.
    let real = |o: &Option<ColumnOrigin>| o.as_ref().filter(|o| !o.schema.is_empty()).cloned();
    let mut groups: Vec<JoinGroup> = Vec::new();
    let mut loose = Vec::new();
    for (i, o) in origins.iter().enumerate() {
        let Some(o) = real(o) else {
            loose.push(i);
            continue;
        };
        let at = match groups
            .iter()
            .position(|g| g.schema == o.schema && g.table == o.table)
        {
            Some(at) => at,
            None => {
                groups.push(JoinGroup {
                    schema: o.schema.clone(),
                    table: o.table.clone(),
                    cols: Vec::new(),
                    names: Vec::new(),
                    repeated: false,
                });
                groups.len() - 1
            }
        };
        let g = &mut groups[at];
        g.repeated |= g.names.iter().any(|n| n.eq_ignore_ascii_case(&o.column));
        g.cols.push(i);
        g.names.push(o.column);
    }
    match groups.len() {
        0 => OriginPlan::Expression,
        1 if !loose.is_empty() => OriginPlan::Expression,
        1 => OriginPlan::Single,
        _ => OriginPlan::Joined { groups, loose },
    }
}

/// Where the primary key of a table sits among the result columns that come from it
/// (`names`: their table column names): positions in `names`, in key order, or why the
/// key cannot be used. `joined` words the missing-key reason for a table of a join.
pub(super) fn key_plan(
    info: &[ColumnInfo],
    names: &[String],
    sqlite: bool,
    table: &str,
    joined: bool,
) -> Result<Vec<usize>, String> {
    let mut pk: Vec<String> = info
        .iter()
        .filter(|c| c.primary_key)
        .map(|c| c.name.clone())
        .collect();
    // SQLite: a table without a primary key is keyed by its
    // rowid when the result carries it (`SELECT rowid, * ...`).
    if pk.is_empty()
        && sqlite
        && !info.is_empty()
        && let Some(r) = names.iter().find(|n| {
            ["rowid", "_rowid_", "oid"]
                .iter()
                .any(|k| n.eq_ignore_ascii_case(k))
        })
    {
        pk.push(r.clone());
    }
    if pk.is_empty() && sqlite {
        return Err(t!("sqlite.ro_no_pk_rowid", table = table.to_string()).into_owned());
    }
    if pk.is_empty() {
        return Err(t!("edit.ro_no_pk", table = table.to_string()).into_owned());
    }
    pk.iter()
        .map(|k| {
            names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(k))
                .ok_or_else(|| {
                    if joined {
                        t!(
                            "edit.ro_join_pk_missing",
                            table = table.to_string(),
                            column = k.clone()
                        )
                        .into_owned()
                    } else {
                        t!("edit.ro_pk_missing", column = k.clone()).into_owned()
                    }
                })
        })
        .collect()
}

/// What the catalog says about a joined result: the tables that can be edited and linked
/// to, why each other column is read-only, and one line for the lock over the grid.
#[derive(Debug)]
pub(super) struct JoinOutcome {
    pub targets: Vec<EditTarget>,
    /// Per result column: why it is read-only (`None` = editable).
    pub col_reasons: Vec<Option<String>>,
    /// Every distinct reason; `None` when all columns are editable.
    pub reason: Option<String>,
}

/// Decides each table of a join from its catalog columns. `infos` has one entry per group:
/// `None` for a group that was not looked up (repeated), else the columns or the error text.
pub(super) fn plan_join(
    groups: &[JoinGroup],
    loose: &[usize],
    ncols: usize,
    infos: &[Option<Result<Vec<ColumnInfo>, String>>],
    sqlite: bool,
    quote: &dyn Fn(&str) -> String,
) -> JoinOutcome {
    let mut col_reasons: Vec<Option<String>> = vec![None; ncols];
    let mut reasons: Vec<String> = Vec::new();
    let note = |why: String, reasons: &mut Vec<String>| {
        if !reasons.contains(&why) {
            reasons.push(why);
        }
    };
    for &c in loose {
        let why = t!("edit.ro_expression").into_owned();
        col_reasons[c] = Some(why.clone());
        note(why, &mut reasons);
    }
    let mut targets = Vec::new();
    for (g, info) in groups.iter().zip(infos) {
        let planned = match info {
            None => Err(t!("edit.ro_join_repeated", table = g.table.clone()).into_owned()),
            Some(Err(msg)) => Err(t!("edit.ro_catalog_error", msg = msg.clone()).into_owned()),
            Some(Ok(info)) => key_plan(info, &g.names, sqlite, &g.table, true),
        };
        match planned {
            Err(why) => {
                for &c in &g.cols {
                    col_reasons[c] = Some(why.clone());
                }
                note(why, &mut reasons);
            }
            Ok(pos) => {
                let mut quoted_columns = vec![String::new(); ncols];
                for (&c, n) in g.cols.iter().zip(&g.names) {
                    quoted_columns[c] = quote(n);
                }
                targets.push(EditTarget {
                    schema: g.schema.clone(),
                    table: g.table.clone(),
                    cols: g.cols.clone(),
                    key: pos.iter().map(|&p| g.cols[p]).collect(),
                    key_names: pos.iter().map(|&p| g.names[p].clone()).collect(),
                    quoted_table: format!("{}.{}", quote(&g.schema), quote(&g.table)),
                    quoted_columns,
                    insert_defaults: String::new(),
                });
            }
        }
    }
    JoinOutcome {
        targets,
        col_reasons,
        reason: (!reasons.is_empty()).then(|| reasons.join(" ")),
    }
}

impl QueryTab {
    /// A result that joins tables: link every table that has its key in the result, and
    /// make its columns editable once the catalog has answered (unless the connection is
    /// read-only). Columns of a table without its key, and expressions, stay read-only.
    pub(super) fn check_joined(
        &self,
        table: Entity<TableState<ResultGrid>>,
        driver: &Arc<locus_core::connection::driver::DriverHandle>,
        groups: Vec<JoinGroup>,
        loose: Vec<usize>,
        conn_read_only: bool,
        cx: &mut Context<Self>,
    ) {
        let ncols = table.read(cx).delegate().rs.columns().len();
        let dialect = crate::results::ui::dialect_of(Some(driver));
        // Foreign-key navigation, one context per table that can be told apart.
        let fk_groups: Vec<&JoinGroup> = groups.iter().filter(|g| !g.repeated).collect();
        let ctxs: Vec<_> = fk_groups
            .iter()
            .map(|g| {
                let mut cols = vec![String::new(); ncols];
                for (&c, n) in g.cols.iter().zip(&g.names) {
                    cols[c] = n.clone();
                }
                crate::results::grid::FkCtx {
                    schema: g.schema.clone(),
                    table: g.table.clone(),
                    cols,
                    fks: Vec::new(),
                    out_cols: vec![false; ncols],
                    driver: driver.clone(),
                    dialect,
                }
            })
            .collect();
        let fk_futs: Vec<_> = fk_groups
            .iter()
            .filter_map(|g| driver.catalog().map(|c| c.foreign_keys(&g.schema)))
            .collect();
        let have_fks = fk_futs.len() == ctxs.len();
        table.update(cx, |t, cx| {
            let g = t.delegate_mut();
            g.joined = true;
            let d = driver.clone();
            g.src_ctx = Some((
                std::rc::Rc::new(move |n: &str| d.quote_identifier(n)),
                dialect,
            ));
            if have_fks {
                g.fk = ctxs;
            }
            cx.notify();
        });
        if have_fks {
            let table = table.clone();
            cx.spawn(async move |_, cx| {
                for (i, fut) in fk_futs.into_iter().enumerate() {
                    if let Ok(fks) = fut.await {
                        table.update(cx, |t, cx| {
                            t.delegate_mut().set_fks(i, fks);
                            cx.notify();
                        });
                    }
                }
            })
            .detach();
        }
        let Some(catalog) = driver.catalog() else {
            table.update(cx, |t, cx| {
                t.delegate_mut().read_only_reason = Some(t!("edit.ro_no_catalog").into_owned());
                cx.notify();
            });
            return;
        };
        let futs: Vec<_> = groups
            .iter()
            .map(|g| (!g.repeated).then(|| catalog.columns(&g.schema, &g.table)))
            .collect();
        let d = driver.clone();
        cx.spawn(async move |_, cx| {
            let mut infos = Vec::new();
            for f in futs {
                infos.push(match f {
                    Some(f) => Some(f.await.map_err(|e| e.message)),
                    None => None,
                });
            }
            let out = plan_join(&groups, &loose, ncols, &infos, d.is_sqlite(), &|n: &str| {
                d.quote_identifier(n)
            });
            table.update(cx, |t, cx| {
                let g = t.delegate_mut();
                g.col_reasons = out.col_reasons;
                g.targets = out.targets;
                g.writable = !conn_read_only && !g.targets.is_empty();
                g.read_only_reason = if conn_read_only {
                    Some(t!("edit.ro_connection").into_owned())
                } else if g.targets.is_empty() {
                    out.reason
                        .or_else(|| Some(t!("edit.ro_expression").into_owned()))
                } else {
                    out.reason
                };
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in gpui's own `test` attribute.
    use super::{
        ColumnInfo, ColumnOrigin, JoinGroup, OriginPlan, key_plan, plan_join, plan_origins,
    };
    use rust_i18n::t;

    fn origin(schema: &str, table: &str, column: &str) -> Option<ColumnOrigin> {
        Some(ColumnOrigin {
            schema: schema.into(),
            table: table.into(),
            column: column.into(),
        })
    }

    fn col(name: &str, primary_key: bool) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: "int".into(),
            nullable: false,
            primary_key,
        }
    }

    fn q(s: &str) -> String {
        format!("`{s}`")
    }

    /// `SELECT o.id, o.total, c.id, c.name FROM orders o JOIN customers c ...`
    fn orders_customers() -> Vec<Option<ColumnOrigin>> {
        vec![
            origin("shop", "orders", "id"),
            origin("shop", "orders", "total"),
            origin("shop", "customers", "id"),
            origin("shop", "customers", "name"),
        ]
    }

    fn two_tables() -> (Vec<JoinGroup>, Vec<usize>) {
        match plan_origins(&orders_customers()) {
            OriginPlan::Joined { groups, loose } => (groups, loose),
            p => panic!("not joined: {p:?}"),
        }
    }

    #[test]
    fn origins_split_into_one_group_per_table() {
        let (groups, loose) = two_tables();
        assert!(loose.is_empty());
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].table, "orders");
        assert_eq!(groups[0].cols, [0, 1]);
        assert_eq!(groups[1].table, "customers");
        assert_eq!(groups[1].cols, [2, 3]);
        assert_eq!(groups[1].names, ["id", "name"]);
        assert!(!groups[0].repeated && !groups[1].repeated);
    }

    #[test]
    fn one_table_stays_the_single_table_case() {
        let o = vec![origin("s", "t", "a"), origin("s", "t", "b")];
        assert_eq!(plan_origins(&o), OriginPlan::Single);
        // An expression next to one table keeps the whole result read-only, as before.
        let o = vec![origin("s", "t", "a"), None];
        assert_eq!(plan_origins(&o), OriginPlan::Expression);
        let o = vec![origin("s", "t", "a"), origin("", "d", "x")];
        assert_eq!(plan_origins(&o), OriginPlan::Expression);
        assert_eq!(plan_origins(&[None, None]), OriginPlan::Expression);
    }

    #[test]
    fn expressions_and_derived_columns_are_loose_in_a_join() {
        let mut o = orders_customers();
        o.push(None);
        o.push(origin("", "d", "x"));
        let OriginPlan::Joined { groups, loose } = plan_origins(&o) else {
            panic!("not joined")
        };
        assert_eq!(groups.len(), 2);
        assert_eq!(loose, [4, 5]);
    }

    #[test]
    fn a_self_join_is_marked_repeated() {
        // `FROM emp e JOIN emp m ON m.id = e.manager_id`, then a second table.
        let o = vec![
            origin("s", "emp", "id"),
            origin("s", "emp", "name"),
            origin("s", "emp", "id"),
            origin("s", "dept", "id"),
        ];
        let OriginPlan::Joined { groups, .. } = plan_origins(&o) else {
            panic!("not joined")
        };
        assert!(groups[0].repeated);
        assert!(!groups[1].repeated);
    }

    #[test]
    fn both_tables_with_their_keys_are_editable_through_their_own_key() {
        let (groups, loose) = two_tables();
        let infos = vec![
            Some(Ok(vec![col("id", true), col("total", false)])),
            Some(Ok(vec![col("id", true), col("name", false)])),
        ];
        let out = plan_join(&groups, &loose, 4, &infos, false, &q);
        assert!(out.reason.is_none());
        assert!(out.col_reasons.iter().all(Option::is_none));
        assert_eq!(out.targets.len(), 2);
        let c = &out.targets[1];
        assert_eq!(c.quoted_table, "`shop`.`customers`");
        assert_eq!(c.key, [2]);
        assert_eq!(c.key_names, ["id"]);
        assert_eq!(c.quoted_columns, ["", "", "`id`", "`name`"]);
        assert_eq!(out.targets[0].key, [0]);
    }

    #[test]
    fn a_table_whose_key_is_not_in_the_result_stays_read_only() {
        // Only `customers.name` is selected: its key `id` is not in the result.
        let o = vec![
            origin("shop", "orders", "id"),
            origin("shop", "orders", "total"),
            origin("shop", "customers", "name"),
        ];
        let OriginPlan::Joined { groups, loose } = plan_origins(&o) else {
            panic!("not joined")
        };
        let infos = vec![
            Some(Ok(vec![col("id", true), col("total", false)])),
            Some(Ok(vec![col("id", true), col("name", false)])),
        ];
        let out = plan_join(&groups, &loose, 3, &infos, false, &q);
        assert_eq!(out.targets.len(), 1);
        assert_eq!(out.targets[0].table, "orders");
        assert_eq!(out.col_reasons[0], None);
        assert_eq!(out.col_reasons[1], None);
        let why = out.col_reasons[2].as_deref().unwrap();
        assert_eq!(
            why,
            t!(
                "edit.ro_join_pk_missing",
                table = "customers",
                column = "id"
            )
        );
        assert_eq!(out.reason.as_deref(), Some(why));
    }

    #[test]
    fn a_table_without_a_primary_key_or_catalog_answer_is_read_only() {
        let (groups, loose) = two_tables();
        let infos = vec![
            Some(Ok(vec![col("id", false), col("total", false)])),
            Some(Err("boom".to_string())),
        ];
        let out = plan_join(&groups, &loose, 4, &infos, false, &q);
        assert!(out.targets.is_empty());
        assert_eq!(
            out.col_reasons[0].as_deref().unwrap(),
            t!("edit.ro_no_pk", table = "orders")
        );
        assert_eq!(
            out.col_reasons[3].as_deref().unwrap(),
            t!("edit.ro_catalog_error", msg = "boom")
        );
    }

    #[test]
    fn expressions_and_repeated_tables_get_their_own_reasons() {
        let mut o = orders_customers();
        o.push(None);
        let OriginPlan::Joined { groups, loose } = plan_origins(&o) else {
            panic!("not joined")
        };
        let infos = vec![Some(Ok(vec![col("id", true), col("total", false)])), None];
        let out = plan_join(&groups, &loose, 5, &infos, false, &q);
        assert_eq!(out.targets.len(), 1);
        assert_eq!(
            out.col_reasons[4].as_deref().unwrap(),
            t!("edit.ro_expression")
        );
        assert_eq!(
            out.col_reasons[2].as_deref().unwrap(),
            t!("edit.ro_join_repeated", table = "customers")
        );
    }

    #[test]
    fn sqlite_keys_a_table_without_a_primary_key_by_its_rowid() {
        let info = vec![col("a", false)];
        let names = vec!["rowid".to_string(), "a".to_string()];
        assert_eq!(key_plan(&info, &names, true, "t", true), Ok(vec![0]));
        assert!(key_plan(&info, &["a".to_string()], true, "t", true).is_err());
        assert!(key_plan(&info, &names, false, "t", true).is_err());
    }

    #[test]
    fn single_table_reasons_keep_their_wording() {
        let info = vec![col("id", true)];
        assert_eq!(
            key_plan(&info, &["name".to_string()], false, "t", false),
            Err(t!("edit.ro_pk_missing", column = "id").into_owned())
        );
        assert_eq!(
            key_plan(&[col("id", false)], &["id".to_string()], false, "t", false),
            Err(t!("edit.ro_no_pk", table = "t").into_owned())
        );
    }
}
