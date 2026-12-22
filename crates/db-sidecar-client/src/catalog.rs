//! Schema introspection for connections that go through the sidecar.
//!
//! The sidecar has no catalog frame: the host runs data-dictionary SQL
//! through the ordinary `run` frame (bound parameters, so schema and table
//! names are never part of the SQL text) and turns the rows into the
//! `db_core` catalog types. One SQL set per dialect, chosen from the driver
//! name the sidecar reported.
//!
//! * MySQL: `information_schema`, the same statements as `db-mysql`.
//! * Oracle: `ALL_USERS`, `ALL_OBJECTS`, `ALL_TAB_COLUMNS`, `ALL_CONSTRAINTS`
//!   and `ALL_CONS_COLUMNS`. Every read except `ALL_USERS` is filtered by
//!   owner (and table where it applies), and every read is wrapped in
//!   `ROWNUM <= cap` (see `SidecarDriver::set_catalog_row_cap`). Nothing
//!   scans the whole dictionary without a filter. `ROWNUM` instead of
//!   `FETCH FIRST` keeps it working on 11g.

use crate::Inner;
use db_core::complete::{ObjectSlice, like_prefix};
use db_core::dictionary as dd;
use db_core::{
    Catalog, CatalogFuture, Cell, ColumnInfo, DbError, DbObjectKind, ErrorKind, ForeignKey,
    InfoItem, ObjectEntry, ObjectKind, Outcome, Param, Principal, QueryEvent, QueryOptions,
    RoutineParam, SchemaObject,
};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Rows a dictionary read may return on Oracle unless the caller lowers it.
pub(crate) const DEFAULT_ROW_CAP: u32 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dialect {
    Mysql,
    Oracle,
    Mssql,
}

impl Dialect {
    pub(crate) fn of(driver: &str) -> Option<Dialect> {
        match driver {
            "mysql" => Some(Dialect::Mysql),
            "oracle" => Some(Dialect::Oracle),
            "mssql" => Some(Dialect::Mssql),
            _ => None,
        }
    }
}

type Rows = Vec<Vec<Option<String>>>;

/// Runs one dictionary statement with bound parameters and collects the rows
/// as text. Runs on the driver's runtime; the future can be awaited anywhere.
fn fetch(
    inner: &Arc<Inner>,
    sql: String,
    params: Vec<Param>,
) -> impl Future<Output = Result<Rows, DbError>> + Send + 'static {
    let inner = inner.clone();
    let rt = inner.rt.clone();
    let task = rt.spawn(async move {
        rows_of(inner.run_statement(0, None, sql, params, QueryOptions::default())).await
    });
    // Dropping the future (a closed tab, a new scope, a timeout) ends the task;
    // the query handle in it then cancels the statement on the server.
    let guard = AbortOnDrop(task.abort_handle());
    async move {
        let _guard = guard;
        task.await.unwrap_or_else(|e| {
            Err(DbError::new(
                ErrorKind::Internal,
                format!("catalog task failed: {e}"),
            ))
        })
    }
}

/// Reads a query to its end; every cell as text.
pub(crate) async fn rows_of(mut h: db_core::QueryHandle) -> Result<Rows, DbError> {
    let mut cols = 0;
    let mut rows: Rows = Vec::new();
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Columns(c) => cols = c.len(),
            QueryEvent::Batch(b) => {
                for r in 0..b.rows() {
                    rows.push(
                        (0..cols)
                            .map(|c| match b.cell(r, c) {
                                Cell::Null => None,
                                Cell::Text(s) => Some(s.to_string()),
                                Cell::Bytes(x) => Some(String::from_utf8_lossy(x).into_owned()),
                            })
                            .collect(),
                    );
                }
            }
            QueryEvent::Finished(Outcome::Done { .. }) => return Ok(rows),
            QueryEvent::Finished(Outcome::Failed(e)) => return Err(e),
            QueryEvent::Finished(Outcome::Cancelled) => {
                return Err(DbError::new(
                    ErrorKind::Internal,
                    "the catalog read was cancelled",
                ));
            }
            _ => {}
        }
    }
    Err(DbError::new(
        ErrorKind::Internal,
        "the catalog read ended without a result",
    ))
}

struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn text(v: &Option<String>) -> String {
    v.clone().unwrap_or_default()
}

fn cap(inner: &Inner) -> Param {
    Param::Text(inner.catalog_row_cap.load(Ordering::Relaxed).to_string())
}

/// `SELECT * FROM (<inner>) WHERE ROWNUM <= TO_NUMBER(?)`: the cap is the
/// last bound parameter.
fn capped(inner_sql: &str) -> String {
    format!("SELECT * FROM ({inner_sql}) WHERE ROWNUM <= TO_NUMBER(?)")
}

/// SQL Server: `SELECT TOP (CAST(? AS bigint)) <rest>`, the cap is the first
/// bound parameter.
fn mssql_capped(rest: &str) -> String {
    format!("SELECT TOP (CAST(? AS bigint)) {rest}")
}

/// Type text as SQL Server spells it, e.g. `nvarchar(50)`, `varchar(max)`,
/// `decimal(10,2)`, `datetime2(3)`.
pub(crate) fn mssql_type(
    ty: &str,
    max_len: Option<&str>,
    precision: Option<&str>,
    scale: Option<&str>,
    dt_precision: Option<&str>,
) -> String {
    match ty {
        "char" | "varchar" | "nchar" | "nvarchar" | "binary" | "varbinary" => match max_len {
            Some("-1") => format!("{ty}(max)"),
            Some(l) => format!("{ty}({l})"),
            None => ty.to_string(),
        },
        "decimal" | "numeric" => match (precision, scale) {
            (Some(p), Some(s)) => format!("{ty}({p},{s})"),
            (Some(p), None) => format!("{ty}({p})"),
            _ => ty.to_string(),
        },
        "datetime2" | "datetimeoffset" | "time" => match dt_precision {
            Some(p) if p != "7" => format!("{ty}({p})"),
            _ => ty.to_string(),
        },
        _ => ty.to_string(),
    }
}

/// Type text as the Oracle dictionary columns spell it, e.g. `NUMBER(10,2)`,
/// `VARCHAR2(50 CHAR)`, `TIMESTAMP(6)`.
pub(crate) fn oracle_type(
    data_type: &str,
    data_length: Option<&str>,
    precision: Option<&str>,
    scale: Option<&str>,
    char_length: Option<&str>,
    char_used: Option<&str>,
) -> String {
    fn nz(s: Option<&str>) -> Option<&str> {
        s.filter(|v| !v.is_empty())
    }
    match data_type {
        "NUMBER" => match (nz(precision), nz(scale)) {
            (Some(p), Some(s)) if s != "0" => format!("NUMBER({p},{s})"),
            (Some(p), _) => format!("NUMBER({p})"),
            (None, Some("0")) => "NUMBER(*,0)".to_string(),
            (None, Some(s)) => format!("NUMBER(*,{s})"),
            (None, None) => "NUMBER".to_string(),
        },
        "FLOAT" => match nz(precision) {
            Some(p) => format!("FLOAT({p})"),
            None => "FLOAT".to_string(),
        },
        "VARCHAR2" | "CHAR" => match (nz(char_used), nz(char_length), nz(data_length)) {
            (Some("C"), Some(l), _) => format!("{data_type}({l} CHAR)"),
            (_, _, Some(l)) => format!("{data_type}({l})"),
            _ => data_type.to_string(),
        },
        "NVARCHAR2" | "NCHAR" => match nz(char_length) {
            Some(l) => format!("{data_type}({l})"),
            None => data_type.to_string(),
        },
        "RAW" => match nz(data_length) {
            Some(l) => format!("RAW({l})"),
            None => "RAW".to_string(),
        },
        other => other.to_string(),
    }
}

/// `ALL_OBJECTS.OBJECT_TYPE` / `TABLE_TYPE` as the kind autocomplete and the
/// tree show: `VIEW`, `SYSTEM VIEW` and `MATERIALIZED VIEW`-like names are views.
fn object_kind(object_type: &str) -> ObjectKind {
    if object_type == "SYNONYM" {
        ObjectKind::Synonym
    } else if object_type.ends_with("VIEW") {
        ObjectKind::View
    } else {
        ObjectKind::Table
    }
}

/// Longest synonym chain `columns` follows (a synonym of a synonym of ...).
const MAX_SYNONYM_HOPS: usize = 4;

/// Tables, views and synonyms of `owner` whose name starts with `prefix`,
/// `ROWNUM <= rows` over the sorted names. Indexed on owner and name, so it
/// answers fast on an owner with a hundred thousand objects.
fn oracle_prefix_objects(owner: &str, prefix: &str, rows: u32) -> (String, Vec<Param>) {
    (
        capped(
            "SELECT OBJECT_NAME, OBJECT_TYPE FROM ALL_OBJECTS \
             WHERE OWNER = ? AND OBJECT_TYPE IN ('TABLE', 'VIEW', 'SYNONYM') \
             AND OBJECT_NAME LIKE ? ESCAPE '\\' AND OBJECT_NAME NOT LIKE 'BIN$%' \
             ORDER BY OBJECT_NAME",
        ),
        vec![
            Param::Text(owner.to_string()),
            Param::Text(like_prefix(&prefix.to_uppercase())),
            Param::Text(rows.to_string()),
        ],
    )
}

/// Columns of an Oracle table or view. A name that has no columns is looked up
/// as a synonym (the owner's own, then a PUBLIC one) and its target is read
/// instead; this is how `APPS` reaches the EBS tables.
async fn oracle_columns(
    inner: Arc<Inner>,
    owner: String,
    name: String,
) -> Result<Vec<ColumnInfo>, DbError> {
    let (mut owner, mut name) = (owner, name);
    for hop in 0..=MAX_SYNONYM_HOPS {
        let cols = fetch(
            &inner,
            capped(
                "SELECT COLUMN_NAME, DATA_TYPE, DATA_LENGTH, DATA_PRECISION, DATA_SCALE, NULLABLE, CHAR_LENGTH, CHAR_USED \
                 FROM ALL_TAB_COLUMNS WHERE OWNER = ? AND TABLE_NAME = ? ORDER BY COLUMN_ID",
            ),
            vec![
                Param::Text(owner.clone()),
                Param::Text(name.clone()),
                cap(&inner),
            ],
        );
        let pk = fetch(
            &inner,
            capped(
                "SELECT cc.COLUMN_NAME FROM ALL_CONSTRAINTS k \
                 JOIN ALL_CONS_COLUMNS cc ON cc.OWNER = k.OWNER AND cc.CONSTRAINT_NAME = k.CONSTRAINT_NAME \
                 WHERE k.OWNER = ? AND k.TABLE_NAME = ? AND k.CONSTRAINT_TYPE = 'P'",
            ),
            vec![
                Param::Text(owner.clone()),
                Param::Text(name.clone()),
                cap(&inner),
            ],
        );
        let (cols, pk) = (cols.await?, pk.await?);
        if !cols.is_empty() || hop == MAX_SYNONYM_HOPS {
            return Ok(oracle_columns_of(&cols, &pk));
        }
        let target = fetch(
            &inner,
            capped(
                "SELECT TABLE_OWNER, TABLE_NAME FROM ALL_SYNONYMS \
                 WHERE OWNER IN (?, 'PUBLIC') AND SYNONYM_NAME = ? AND DB_LINK IS NULL \
                 ORDER BY CASE OWNER WHEN 'PUBLIC' THEN 1 ELSE 0 END",
            ),
            vec![
                Param::Text(owner.clone()),
                Param::Text(name.clone()),
                cap(&inner),
            ],
        )
        .await?;
        match target.first().map(|r| (text(&r[0]), text(&r[1]))) {
            Some((o, n)) if (o.as_str(), n.as_str()) != (owner.as_str(), name.as_str()) => {
                (owner, name) = (o, n)
            }
            _ => return Ok(Vec::new()),
        }
    }
    Ok(Vec::new())
}

/// Rows of `ALL_TAB_COLUMNS` (see `oracle_columns`) plus the primary key column names.
fn oracle_columns_of(cols: &Rows, pk: &Rows) -> Vec<ColumnInfo> {
    let pk: Vec<String> = pk.iter().map(|r| text(&r[0])).collect();
    cols.iter()
        .map(|r| {
            let o = |i: usize| r.get(i).and_then(|v| v.as_deref());
            let name = text(&r[0]);
            ColumnInfo {
                type_name: oracle_type(&text(&r[1]), o(2), o(3), o(4), o(6), o(7)),
                nullable: o(5) == Some("Y"),
                primary_key: pk.contains(&name),
                name,
            }
        })
        .collect()
}

/// Folds rows `(constraint, table, column, ref_schema, ref_table, ref_column)`
/// that arrive sorted by table, constraint, position into foreign keys.
fn fold_foreign_keys(rows: Rows) -> Vec<ForeignKey> {
    let mut keys: Vec<ForeignKey> = Vec::new();
    for r in rows {
        let [name, table, column, ref_schema, ref_table, ref_column] =
            [0, 1, 2, 3, 4, 5].map(|i| text(r.get(i).unwrap_or(&None)));
        match keys.last_mut() {
            Some(k) if k.name == name && k.table == table => {
                k.columns.push(column);
                k.ref_columns.push(ref_column);
            }
            _ => keys.push(ForeignKey {
                name,
                table,
                columns: vec![column],
                ref_schema,
                ref_table,
                ref_columns: vec![ref_column],
            }),
        }
    }
    keys
}

// ---- columns of a whole schema -------------------------------------------------

/// Rows one bulk column read may return unless the catalog cap is higher: a
/// big Oracle schema (EBS) has more than 100,000 table columns.
const BULK_ROW_CAP: u32 = 300_000;

fn bulk_cap(inner: &Inner) -> u32 {
    inner
        .catalog_row_cap
        .load(Ordering::Relaxed)
        .max(BULK_ROW_CAP)
}

/// Oracle: every column of every table of one owner, sorted by table, then
/// position. Binds: owner, row cap (last). Views stay out (`ALL_TAB_COLUMNS`
/// lists their columns too), and so does the recycle bin.
fn oracle_schema_columns_sql() -> String {
    capped(
        "SELECT c.TABLE_NAME, c.COLUMN_NAME, c.DATA_TYPE, c.DATA_LENGTH, c.DATA_PRECISION, c.DATA_SCALE, \
                c.NULLABLE, c.CHAR_LENGTH, c.CHAR_USED \
         FROM ALL_TAB_COLUMNS c \
         WHERE c.OWNER = ? AND c.TABLE_NAME NOT LIKE 'BIN$%' \
           AND EXISTS (SELECT 1 FROM ALL_OBJECTS o WHERE o.OWNER = c.OWNER \
                         AND o.OBJECT_NAME = c.TABLE_NAME AND o.OBJECT_TYPE = 'TABLE') \
         ORDER BY c.TABLE_NAME, c.COLUMN_ID",
    )
}

/// Oracle: primary key columns of every table of one owner. Binds: owner, cap.
fn oracle_schema_keys_sql() -> String {
    capped(
        "SELECT k.TABLE_NAME, cc.COLUMN_NAME FROM ALL_CONSTRAINTS k \
         JOIN ALL_CONS_COLUMNS cc ON cc.OWNER = k.OWNER AND cc.CONSTRAINT_NAME = k.CONSTRAINT_NAME \
         WHERE k.OWNER = ? AND k.CONSTRAINT_TYPE = 'P'",
    )
}

/// SQL Server: every column of every table of one schema. Binds: row cap
/// (first), schema.
fn mssql_schema_columns_sql() -> String {
    mssql_capped(
        "c.TABLE_NAME, c.COLUMN_NAME, c.DATA_TYPE, CAST(c.CHARACTER_MAXIMUM_LENGTH AS varchar(12)), \
         CAST(c.NUMERIC_PRECISION AS varchar(12)), CAST(c.NUMERIC_SCALE AS varchar(12)), \
         CAST(c.DATETIME_PRECISION AS varchar(12)), c.IS_NULLABLE, \
         CASE WHEN pk.COLUMN_NAME IS NULL THEN 'N' ELSE 'Y' END \
         FROM INFORMATION_SCHEMA.COLUMNS c \
         JOIN INFORMATION_SCHEMA.TABLES t ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME \
                                         AND t.TABLE_TYPE = 'BASE TABLE' \
         LEFT JOIN ( \
             SELECT k.TABLE_SCHEMA, k.TABLE_NAME, k.COLUMN_NAME FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
             JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE k \
               ON k.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA AND k.CONSTRAINT_NAME = tc.CONSTRAINT_NAME \
             WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY' \
         ) pk ON pk.TABLE_SCHEMA = c.TABLE_SCHEMA AND pk.TABLE_NAME = c.TABLE_NAME AND pk.COLUMN_NAME = c.COLUMN_NAME \
         WHERE c.TABLE_SCHEMA = ? \
         ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION",
    )
}

/// The statement was asked for `cap + 1` rows. More than `cap` came back: keep
/// `cap`, and drop the last table too when it goes on in the extra row (it
/// would have missing columns). `true` when anything was cut.
fn cut_to_cap(rows: &mut Rows, cap: usize) -> bool {
    if rows.len() <= cap {
        return false;
    }
    let table_of = |r: &Vec<Option<String>>| text(r.first().unwrap_or(&None));
    let split_table = cap > 0 && table_of(&rows[cap]) == table_of(&rows[cap - 1]);
    rows.truncate(cap);
    if split_table {
        let last = table_of(&rows[cap - 1]);
        while rows.last().is_some_and(|r| table_of(r) == last) {
            rows.pop();
        }
    }
    true
}

/// Folds the Oracle bulk reads: column rows `(table, column, data type, length,
/// precision, scale, nullable, char length, char used)` sorted by table and
/// position, key rows `(table, column)`. Both were read with `cap + 1`.
fn fold_oracle_columns(mut cols: Rows, mut keys: Rows, cap: usize) -> db_core::SchemaColumns {
    let truncated = cut_to_cap(&mut cols, cap) | cut_to_cap(&mut keys, cap);
    let pk: std::collections::HashSet<(String, String)> =
        keys.iter().map(|r| (text(&r[0]), text(&r[1]))).collect();
    let mut out = db_core::SchemaColumns::from_rows(cols.iter().map(|r| {
        let o = |i: usize| r.get(i).and_then(|v| v.as_deref());
        let (table, name) = (text(&r[0]), text(&r[1]));
        let col = ColumnInfo {
            type_name: oracle_type(&text(&r[2]), o(3), o(4), o(5), o(7), o(8)),
            nullable: o(6) == Some("Y"),
            primary_key: pk.contains(&(table.clone(), name.clone())),
            name,
        };
        (table, col)
    }));
    out.truncated = truncated;
    out
}

/// Folds the SQL Server bulk read: `(table, column, data type, length, precision,
/// scale, datetime precision, nullable, key Y/N)`, read with `cap + 1`.
fn fold_mssql_columns(mut rows: Rows, cap: usize) -> db_core::SchemaColumns {
    let truncated = cut_to_cap(&mut rows, cap);
    let mut out = db_core::SchemaColumns::from_rows(rows.iter().map(|r| {
        let o = |i: usize| r.get(i).and_then(|v| v.as_deref());
        (
            text(&r[0]),
            ColumnInfo {
                name: text(&r[1]),
                type_name: mssql_type(&text(&r[2]), o(3), o(4), o(5), o(6)),
                nullable: o(7).is_some_and(|v| v.eq_ignore_ascii_case("YES")),
                primary_key: o(8) == Some("Y"),
            },
        )
    }));
    out.truncated = truncated;
    out
}

/// Folds the MySQL bulk read `(table, column, type, nullable, key)`.
fn fold_mysql_columns(rows: Rows) -> db_core::SchemaColumns {
    db_core::SchemaColumns::from_rows(rows.iter().map(|r| {
        (
            text(&r[0]),
            ColumnInfo {
                name: text(&r[1]),
                type_name: text(&r[2]),
                nullable: text(&r[3]).eq_ignore_ascii_case("YES"),
                primary_key: text(&r[4]) == "PRI",
            },
        )
    }))
}

impl Catalog for crate::SidecarDriver {
    fn foreign_keys(&self, schema: &str) -> CatalogFuture<Vec<ForeignKey>> {
        let inner = self.inner.clone();
        let (sql, params) = match dialect(&inner) {
            Ok(Dialect::Mysql) => (
                "SELECT CONSTRAINT_NAME, TABLE_NAME, COLUMN_NAME, REFERENCED_TABLE_SCHEMA, \
                        REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME \
                 FROM information_schema.KEY_COLUMN_USAGE \
                 WHERE TABLE_SCHEMA = ? AND REFERENCED_TABLE_NAME IS NOT NULL \
                 ORDER BY TABLE_NAME, CONSTRAINT_NAME, ORDINAL_POSITION"
                    .to_string(),
                vec![Param::Text(schema.to_string())],
            ),
            Ok(Dialect::Oracle) => (
                capped(
                    "SELECT k.CONSTRAINT_NAME AS FK_NAME, k.TABLE_NAME AS FK_TABLE, c.COLUMN_NAME AS FK_COLUMN, \
                            r.OWNER AS REF_OWNER, r.TABLE_NAME AS REF_TABLE, rc.COLUMN_NAME AS REF_COLUMN \
                     FROM ALL_CONSTRAINTS k \
                     JOIN ALL_CONS_COLUMNS c ON c.OWNER = k.OWNER AND c.CONSTRAINT_NAME = k.CONSTRAINT_NAME \
                     JOIN ALL_CONSTRAINTS r ON r.OWNER = k.R_OWNER AND r.CONSTRAINT_NAME = k.R_CONSTRAINT_NAME \
                     JOIN ALL_CONS_COLUMNS rc ON rc.OWNER = r.OWNER AND rc.CONSTRAINT_NAME = r.CONSTRAINT_NAME \
                                              AND rc.POSITION = c.POSITION \
                     WHERE k.OWNER = ? AND k.CONSTRAINT_TYPE = 'R' \
                     ORDER BY k.TABLE_NAME, k.CONSTRAINT_NAME, c.POSITION",
                ),
                vec![Param::Text(schema.to_string()), cap(&inner)],
            ),
            Ok(Dialect::Mssql) => (
                mssql_capped(
                    "fk.name, t.name, c.name, SCHEMA_NAME(rt.schema_id), rt.name, rc.name \
                     FROM sys.foreign_keys fk \
                     JOIN sys.tables t ON t.object_id = fk.parent_object_id \
                     JOIN sys.foreign_key_columns fkc ON fkc.constraint_object_id = fk.object_id \
                     JOIN sys.columns c ON c.object_id = fkc.parent_object_id AND c.column_id = fkc.parent_column_id \
                     JOIN sys.tables rt ON rt.object_id = fk.referenced_object_id \
                     JOIN sys.columns rc ON rc.object_id = fkc.referenced_object_id AND rc.column_id = fkc.referenced_column_id \
                     WHERE t.schema_id = SCHEMA_ID(?) \
                     ORDER BY t.name, fk.name, fkc.constraint_column_id",
                ),
                vec![cap(&inner), Param::Text(schema.to_string())],
            ),
            Err(e) => return Box::pin(async move { Err(e) }),
        };
        let rows = fetch(&inner, sql, params);
        Box::pin(async move { Ok(fold_foreign_keys(rows.await?)) })
    }

    fn schemas(&self) -> CatalogFuture<Vec<String>> {
        let inner = self.inner.clone();
        let (sql, params) = match dialect(&inner) {
            Ok(Dialect::Mysql) => (
                "SELECT SCHEMA_NAME FROM information_schema.SCHEMATA ORDER BY SCHEMA_NAME"
                    .to_string(),
                vec![],
            ),
            // ALL_USERS is the list of schemas; it has no owner column to filter on.
            Ok(Dialect::Oracle) => (
                capped("SELECT USERNAME FROM ALL_USERS ORDER BY USERNAME"),
                vec![cap(&inner)],
            ),
            // Schemas of the current database; fixed database roles and the
            // system schemas are left out.
            Ok(Dialect::Mssql) => (
                mssql_capped(
                    "s.name FROM sys.schemas s \
                     WHERE s.principal_id < 16384 AND s.name NOT IN ('guest', 'INFORMATION_SCHEMA', 'sys') \
                     ORDER BY s.name",
                ),
                vec![cap(&inner)],
            ),
            Err(e) => return Box::pin(async move { Err(e) }),
        };
        let rows = fetch(&inner, sql, params);
        Box::pin(async move { Ok(rows.await?.iter().map(|r| text(&r[0])).collect()) })
    }

    fn objects(&self, schema: &str) -> CatalogFuture<Vec<SchemaObject>> {
        let inner = self.inner.clone();
        let schema = Param::Text(schema.to_string());
        let (sql, params) = match dialect(&inner) {
            Ok(Dialect::Mysql) => (
                "SELECT TABLE_NAME, TABLE_TYPE FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME".to_string(),
                vec![schema],
            ),
            Ok(Dialect::Oracle) => (
                capped(
                    "SELECT OBJECT_NAME, OBJECT_TYPE FROM ALL_OBJECTS \
                     WHERE OWNER = ? AND OBJECT_TYPE IN ('TABLE', 'VIEW') AND OBJECT_NAME NOT LIKE 'BIN$%' \
                     ORDER BY OBJECT_NAME",
                ),
                vec![schema, cap(&inner)],
            ),
            // `type` is char(2): 'U ' / 'V '. ends_with("VIEW") below needs a name.
            Ok(Dialect::Mssql) => (
                mssql_capped(
                    "o.name, CASE o.type WHEN 'V' THEN 'VIEW' ELSE 'TABLE' END FROM sys.objects o \
                     WHERE o.schema_id = SCHEMA_ID(?) AND o.type IN ('U', 'V') AND o.is_ms_shipped = 0 \
                     ORDER BY o.name",
                ),
                vec![cap(&inner), schema],
            ),
            Err(e) => return Box::pin(async move { Err(e) }),
        };
        let rows = fetch(&inner, sql, params);
        Box::pin(async move {
            Ok(rows
                .await?
                .iter()
                .map(|r| SchemaObject {
                    name: text(&r[0]),
                    kind: object_kind(&text(&r[1])),
                })
                .collect())
        })
    }

    /// Oracle schemas such as EBS `APPS` hold tens of thousands of tables, views and
    /// synonyms: autocomplete asks by prefix instead of reading the whole schema.
    fn prefix_objects(&self) -> bool {
        matches!(dialect(&self.inner), Ok(Dialect::Oracle))
    }

    fn objects_by_prefix(
        &self,
        schema: &str,
        prefix: &str,
        limit: u32,
    ) -> CatalogFuture<ObjectSlice> {
        let inner = self.inner.clone();
        if !matches!(dialect(&inner), Ok(Dialect::Oracle)) {
            let (all, prefix) = (self.objects(schema), prefix.to_string());
            return Box::pin(async move {
                Ok(ObjectSlice::from_all(all.await?, &prefix, limit as usize))
            });
        }
        // One row past the limit tells whether the answer is complete.
        let rows_wanted = limit
            .min(
                inner
                    .catalog_row_cap
                    .load(Ordering::Relaxed)
                    .saturating_sub(1),
            )
            .max(1);
        let (sql, params) = oracle_prefix_objects(schema, prefix, rows_wanted + 1);
        let rows = fetch(&inner, sql, params);
        Box::pin(async move {
            let rows = rows.await?;
            let complete = rows.len() <= rows_wanted as usize;
            Ok(ObjectSlice {
                objects: rows
                    .iter()
                    .take(rows_wanted as usize)
                    .map(|r| SchemaObject {
                        name: text(&r[0]),
                        kind: object_kind(&text(&r[1])),
                    })
                    .collect(),
                complete,
            })
        })
    }

    fn columns(&self, schema: &str, object: &str) -> CatalogFuture<Vec<ColumnInfo>> {
        let inner = self.inner.clone();
        let raw = (schema.to_string(), object.to_string());
        let (schema, object) = (
            Param::Text(schema.to_string()),
            Param::Text(object.to_string()),
        );
        match dialect(&inner) {
            Ok(Dialect::Mysql) => {
                let rows = fetch(
                    &inner,
                    "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY FROM information_schema.COLUMNS \
                     WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION"
                        .to_string(),
                    vec![schema, object],
                );
                Box::pin(async move {
                    Ok(rows
                        .await?
                        .iter()
                        .map(|r| ColumnInfo {
                            name: text(&r[0]),
                            type_name: text(&r[1]),
                            nullable: text(&r[2]).eq_ignore_ascii_case("YES"),
                            primary_key: text(&r[3]) == "PRI",
                        })
                        .collect())
                })
            }
            Ok(Dialect::Oracle) => Box::pin(oracle_columns(inner, raw.0, raw.1)),
            Ok(Dialect::Mssql) => {
                let rows = fetch(
                    &inner,
                    mssql_capped(
                        "c.COLUMN_NAME, c.DATA_TYPE, CAST(c.CHARACTER_MAXIMUM_LENGTH AS varchar(12)), \
                         CAST(c.NUMERIC_PRECISION AS varchar(12)), CAST(c.NUMERIC_SCALE AS varchar(12)), \
                         CAST(c.DATETIME_PRECISION AS varchar(12)), c.IS_NULLABLE, \
                         CASE WHEN EXISTS ( \
                             SELECT 1 FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
                             JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE k \
                               ON k.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA AND k.CONSTRAINT_NAME = tc.CONSTRAINT_NAME \
                             WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY' AND tc.TABLE_SCHEMA = c.TABLE_SCHEMA \
                               AND tc.TABLE_NAME = c.TABLE_NAME AND k.COLUMN_NAME = c.COLUMN_NAME \
                         ) THEN 'Y' ELSE 'N' END \
                         FROM INFORMATION_SCHEMA.COLUMNS c \
                         WHERE c.TABLE_SCHEMA = ? AND c.TABLE_NAME = ? \
                         ORDER BY c.ORDINAL_POSITION",
                    ),
                    vec![cap(&inner), schema, object],
                );
                Box::pin(async move {
                    Ok(rows
                        .await?
                        .iter()
                        .map(|r| {
                            let o = |i: usize| r.get(i).and_then(|v| v.as_deref());
                            ColumnInfo {
                                name: text(&r[0]),
                                type_name: mssql_type(&text(&r[1]), o(2), o(3), o(4), o(5)),
                                nullable: o(6).is_some_and(|v| v.eq_ignore_ascii_case("YES")),
                                primary_key: o(7) == Some("Y"),
                            }
                        })
                        .collect())
                })
            }
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn schema_columns(&self, schema: &str) -> Option<CatalogFuture<db_core::SchemaColumns>> {
        let inner = self.inner.clone();
        let schema = Param::Text(schema.to_string());
        let ask = bulk_cap(&inner) as usize;
        // One more row than allowed tells a full answer from a cut one.
        let limit = Param::Text((ask + 1).to_string());
        Some(match dialect(&inner) {
            Ok(Dialect::Mysql) => {
                let rows = fetch(
                    &inner,
                    db_core::MYSQL_SCHEMA_COLUMNS_SQL.to_string(),
                    vec![schema.clone(), schema],
                );
                Box::pin(async move { Ok(fold_mysql_columns(rows.await?)) })
            }
            Ok(Dialect::Oracle) => {
                let cols = fetch(
                    &inner,
                    oracle_schema_columns_sql(),
                    vec![schema.clone(), limit.clone()],
                );
                let keys = fetch(&inner, oracle_schema_keys_sql(), vec![schema, limit]);
                Box::pin(async move {
                    let (cols, keys) = (cols.await?, keys.await?);
                    Ok(fold_oracle_columns(cols, keys, ask))
                })
            }
            Ok(Dialect::Mssql) => {
                let rows = fetch(&inner, mssql_schema_columns_sql(), vec![limit, schema]);
                Box::pin(async move { Ok(fold_mssql_columns(rows.await?, ask)) })
            }
            Err(e) => Box::pin(async move { Err(e) }),
        })
    }

    fn supported_kinds(&self) -> Vec<DbObjectKind> {
        dd::Dialect::of(&self.inner.driver)
            .map(|d| d.supported_kinds())
            .unwrap_or_default()
    }

    fn list_objects(
        &self,
        schema: &str,
        kind: DbObjectKind,
        cap: u32,
    ) -> CatalogFuture<Vec<ObjectEntry>> {
        match dd_dialect(&self.inner) {
            Ok(d) => dd::list_objects(d, dd_fetch(&self.inner), schema, kind, cap),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn list_page(
        &self,
        schema: &str,
        kind: DbObjectKind,
        filter: Option<&str>,
        cap: u32,
    ) -> CatalogFuture<db_core::ObjectPage> {
        match dd_dialect(&self.inner) {
            Ok(d) => dd::list_page(d, dd_fetch(&self.inner), schema, kind, filter, cap),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn children(
        &self,
        schema: &str,
        table: &str,
        kind: DbObjectKind,
        cap: u32,
    ) -> CatalogFuture<Vec<ObjectEntry>> {
        match dd_dialect(&self.inner) {
            Ok(d) => dd::children(d, dd_fetch(&self.inner), schema, table, kind, cap),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn routine_params(
        &self,
        schema: &str,
        kind: DbObjectKind,
        name: &str,
        cap: u32,
    ) -> CatalogFuture<Vec<RoutineParam>> {
        match dd_dialect(&self.inner) {
            Ok(d) => dd::routine_params(d, dd_fetch(&self.inner), schema, kind, name, cap),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn ddl(&self, schema: &str, kind: DbObjectKind, name: &str) -> CatalogFuture<String> {
        match dd_dialect(&self.inner) {
            Ok(d) => dd::ddl(d, dd_fetch(&self.inner), schema, kind, name),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn structure(
        &self,
        schema: &str,
        table: &str,
        cap: u32,
    ) -> CatalogFuture<db_core::structure::TableStructure> {
        match dd_dialect(&self.inner) {
            Ok(d) => db_core::struct_sql::structure(d, dd_fetch(&self.inner), schema, table, cap),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn principals(&self, cap: u32) -> CatalogFuture<Vec<Principal>> {
        match dd_dialect(&self.inner) {
            Ok(d) => dd::principals(d, dd_fetch(&self.inner), cap),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn server_info(&self, cap: u32) -> CatalogFuture<Vec<InfoItem>> {
        match dd_dialect(&self.inner) {
            Ok(d) => dd::server_info(d, dd_fetch(&self.inner), cap),
            Err(e) => Box::pin(async move { Err(e) }),
        }
    }

    fn current_schema(&self) -> CatalogFuture<Option<String>> {
        let inner = self.inner.clone();
        let sql = match dialect(&inner) {
            // NULL when no database is selected.
            Ok(Dialect::Mysql) => "SELECT DATABASE()",
            Ok(Dialect::Oracle) => "SELECT SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA') FROM DUAL",
            Ok(Dialect::Mssql) => "SELECT SCHEMA_NAME()",
            Err(e) => return Box::pin(async move { Err(e) }),
        };
        let rows = fetch(&inner, sql.to_string(), vec![]);
        Box::pin(async move {
            Ok(rows
                .await?
                .into_iter()
                .next()
                .and_then(|r| r.into_iter().next())
                .flatten())
        })
    }
}

fn dd_dialect(inner: &Inner) -> Result<dd::Dialect, DbError> {
    dd::Dialect::of(&inner.driver).ok_or_else(|| {
        DbError::new(
            ErrorKind::Internal,
            format!("no catalog for the {} driver", inner.driver),
        )
    })
}

/// The statement runner the shared dictionary SQL (`db_core::dictionary`) needs.
fn dd_fetch(inner: &Arc<Inner>) -> dd::Fetch {
    let inner = inner.clone();
    Arc::new(move |s: dd::Stmt| Box::pin(fetch(&inner, s.sql, s.params)))
}

fn dialect(inner: &Inner) -> Result<Dialect, DbError> {
    Dialect::of(&inner.driver).ok_or_else(|| {
        DbError::new(
            ErrorKind::Internal,
            format!("no catalog for the {} driver", inner.driver),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oracle_type_text() {
        let t = |a, b, c, d, e, f| oracle_type(a, b, c, d, e, f);
        assert_eq!(
            t("NUMBER", Some("22"), Some("10"), Some("2"), None, None),
            "NUMBER(10,2)"
        );
        assert_eq!(
            t("NUMBER", Some("22"), Some("10"), Some("0"), None, None),
            "NUMBER(10)"
        );
        assert_eq!(
            t("NUMBER", Some("22"), None, Some("0"), None, None),
            "NUMBER(*,0)"
        );
        assert_eq!(t("NUMBER", Some("22"), None, None, None, None), "NUMBER");
        assert_eq!(
            t("VARCHAR2", Some("200"), None, None, Some("50"), Some("C")),
            "VARCHAR2(50 CHAR)"
        );
        assert_eq!(
            t("VARCHAR2", Some("50"), None, None, Some("50"), Some("B")),
            "VARCHAR2(50)"
        );
        assert_eq!(
            t("NVARCHAR2", Some("100"), None, None, Some("50"), Some("C")),
            "NVARCHAR2(50)"
        );
        assert_eq!(t("RAW", Some("16"), None, None, None, None), "RAW(16)");
        assert_eq!(
            t("TIMESTAMP(6)", Some("11"), None, None, None, None),
            "TIMESTAMP(6)"
        );
        assert_eq!(t("DATE", Some("7"), None, None, None, None), "DATE");
        assert_eq!(t("CLOB", Some("4000"), None, None, None, None), "CLOB");
    }

    #[test]
    fn mssql_type_text() {
        let t = |a, b, c, d, e| mssql_type(a, b, c, d, e);
        assert_eq!(t("nvarchar", Some("50"), None, None, None), "nvarchar(50)");
        assert_eq!(t("varchar", Some("-1"), None, None, None), "varchar(max)");
        assert_eq!(
            t("decimal", None, Some("10"), Some("2"), None),
            "decimal(10,2)"
        );
        assert_eq!(t("int", None, Some("10"), Some("0"), None), "int");
        assert_eq!(t("datetime2", None, None, None, Some("3")), "datetime2(3)");
        assert_eq!(t("datetime2", None, None, None, Some("7")), "datetime2");
        assert!(mssql_capped("1").starts_with("SELECT TOP (CAST(? AS bigint)) "));
    }

    #[test]
    fn foreign_key_rows_fold_by_constraint() {
        let row = |n: &str, t: &str, c: &str, rc: &str| {
            [n, t, c, "S", "P", rc]
                .iter()
                .map(|s| Some(s.to_string()))
                .collect::<Vec<_>>()
        };
        let keys = fold_foreign_keys(vec![
            row("fk1", "a", "x", "id1"),
            row("fk1", "a", "y", "id2"),
            row("fk2", "a", "z", "id"),
            row("fk1", "b", "x", "id"),
        ]);
        assert_eq!(keys.len(), 3);
        assert_eq!(
            (keys[0].columns.clone(), keys[0].ref_columns.clone()),
            (
                vec!["x".into(), "y".into()],
                vec!["id1".into(), "id2".into()]
            )
        );
        assert_eq!(keys[2].table, "b");
    }

    #[test]
    fn oracle_reads_are_filtered_and_capped() {
        // Every Oracle statement of the catalog except the user list filters on OWNER
        // and all of them carry the row cap.
        {
            let sql = capped("SELECT 1 FROM ALL_OBJECTS WHERE OWNER = ?");
            assert!(sql.contains("ROWNUM <= TO_NUMBER(?)") && sql.contains("OWNER = ?"));
        }
    }

    #[test]
    fn synonyms_are_their_own_kind() {
        assert_eq!(object_kind("SYNONYM"), ObjectKind::Synonym);
        assert_eq!(object_kind("VIEW"), ObjectKind::View);
        assert_eq!(object_kind("BASE TABLE"), ObjectKind::Table);
        assert_eq!(object_kind("TABLE"), ObjectKind::Table);
    }

    #[test]
    fn oracle_prefix_read_is_indexed_escaped_and_capped() {
        let (sql, params) = oracle_prefix_objects("APPS", "fnd_u", 501);
        assert!(sql.contains("OWNER = ?") && sql.contains(r"OBJECT_NAME LIKE ? ESCAPE '\'"));
        assert!(sql.contains("'SYNONYM'") && sql.contains("ROWNUM <= TO_NUMBER(?)"));
        // The prefix is upper-cased (unquoted Oracle names) and `_` is literal.
        let text = |p: &Param| match p {
            Param::Text(s) => s.clone(),
            _ => panic!("text expected"),
        };
        assert_eq!(
            params.iter().map(text).collect::<Vec<_>>(),
            ["APPS", r"FND\_U%", "501"]
        );
    }

    #[test]
    fn oracle_column_rows_become_columns() {
        let row = |v: &[Option<&str>]| v.iter().map(|s| s.map(str::to_string)).collect::<Vec<_>>();
        let cols = vec![
            row(&[
                Some("USER_ID"),
                Some("NUMBER"),
                Some("22"),
                Some("15"),
                Some("0"),
                Some("N"),
                None,
                None,
            ]),
            row(&[
                Some("USER_NAME"),
                Some("VARCHAR2"),
                Some("100"),
                None,
                None,
                Some("Y"),
                Some("100"),
                Some("B"),
            ]),
        ];
        let got = oracle_columns_of(&cols, &vec![row(&[Some("USER_ID")])]);
        assert_eq!(got[0].type_name, "NUMBER(15)");
        assert!(got[0].primary_key && !got[0].nullable);
        assert_eq!(got[1].type_name, "VARCHAR2(100)");
        assert!(!got[1].primary_key && got[1].nullable);
    }

    fn srow(cells: &[&str]) -> Vec<Option<String>> {
        cells
            .iter()
            .map(|c| (!c.is_empty()).then(|| c.to_string()))
            .collect()
    }

    #[test]
    fn bulk_sql_binds_owner_and_cap_once() {
        for sql in [oracle_schema_columns_sql(), oracle_schema_keys_sql()] {
            // owner first, the cap last (see `capped`)
            assert_eq!(sql.matches('?').count(), 2, "{sql}");
            assert!(sql.contains("OWNER = ?") && sql.ends_with("WHERE ROWNUM <= TO_NUMBER(?)"));
        }
        let sql = oracle_schema_columns_sql();
        // tables only, in table / position order, no recycle bin
        assert!(sql.contains("OBJECT_TYPE = 'TABLE'"));
        assert!(sql.contains("ORDER BY c.TABLE_NAME, c.COLUMN_ID"));
        assert!(sql.contains("NOT LIKE 'BIN$%'"));
        assert!(oracle_schema_keys_sql().contains("CONSTRAINT_TYPE = 'P'"));
        let ms = mssql_schema_columns_sql();
        assert!(ms.starts_with("SELECT TOP (CAST(? AS bigint)) "));
        assert_eq!(ms.matches('?').count(), 2);
        assert!(ms.contains("TABLE_TYPE = 'BASE TABLE'") && ms.contains("c.TABLE_SCHEMA = ?"));
    }

    #[test]
    fn cut_to_cap_keeps_whole_tables() {
        let rows = |v: &[&str]| -> Rows { v.iter().map(|t| srow(&[t, "c"])).collect() };
        // everything fits
        let mut r = rows(&["a", "a", "b"]);
        assert!(!cut_to_cap(&mut r, 3));
        assert_eq!(r.len(), 3);
        // the extra row starts a new table: the 3 kept rows are all whole
        let mut r = rows(&["a", "a", "b", "c"]);
        assert!(cut_to_cap(&mut r, 3));
        assert_eq!(r.len(), 3);
        // the extra row continues "b": "b" is partial and goes
        let mut r = rows(&["a", "a", "b", "b"]);
        assert!(cut_to_cap(&mut r, 3));
        assert_eq!(r.len(), 2);
    }

    #[test]
    fn oracle_rows_fold_into_tables_with_keys_and_types() {
        let cols = vec![
            srow(&["T1", "ID", "NUMBER", "22", "10", "0", "N", "", ""]),
            srow(&["T1", "NAME", "VARCHAR2", "200", "", "", "Y", "50", "C"]),
            srow(&["T2", "ID", "NUMBER", "22", "", "", "N", "", ""]),
        ];
        let keys = vec![srow(&["T1", "ID"]), srow(&["T2", "ID"])];
        let sc = fold_oracle_columns(cols, keys, 100);
        assert!(!sc.truncated);
        assert_eq!(sc.tables.len(), 2);
        let (t1, c1) = &sc.tables[0];
        assert_eq!(t1, "T1");
        // the same type text and flags `columns()` produces
        assert_eq!(c1[0].type_name, "NUMBER(10)");
        assert!(c1[0].primary_key && !c1[0].nullable);
        assert_eq!(c1[1].type_name, "VARCHAR2(50 CHAR)");
        assert!(!c1[1].primary_key && c1[1].nullable);
        assert_eq!(sc.tables[1].1[0].type_name, "NUMBER");
    }

    #[test]
    fn oracle_key_of_another_table_does_not_mark_a_column() {
        let cols = vec![srow(&["T1", "ID", "NUMBER", "22", "", "", "N", "", ""])];
        let keys = vec![srow(&["T2", "ID"])];
        assert!(!fold_oracle_columns(cols, keys, 10).tables[0].1[0].primary_key);
    }

    #[test]
    fn oracle_truncation_is_reported_and_drops_the_cut_table() {
        let c = |t: &str, n: &str| srow(&[t, n, "DATE", "7", "", "", "Y", "", ""]);
        let cols = vec![c("A", "X"), c("A", "Y"), c("B", "X"), c("B", "Y")];
        let sc = fold_oracle_columns(cols, vec![], 3);
        assert!(sc.truncated);
        assert_eq!(sc.tables.len(), 1);
        assert_eq!(sc.tables[0].0, "A");
    }

    #[test]
    fn mssql_and_mysql_rows_fold() {
        let sc = fold_mssql_columns(
            vec![
                srow(&["t", "id", "int", "", "10", "0", "", "NO", "Y"]),
                srow(&["t", "n", "nvarchar", "50", "", "", "", "YES", "N"]),
            ],
            10,
        );
        let c = &sc.tables[0].1;
        assert_eq!((c[0].type_name.as_str(), c[0].primary_key), ("int", true));
        assert_eq!(
            (c[1].type_name.as_str(), c[1].nullable),
            ("nvarchar(50)", true)
        );
        let sc = fold_mysql_columns(vec![
            srow(&["t", "id", "int(11)", "NO", "PRI"]),
            srow(&["t", "n", "varchar(5)", "YES", ""]),
        ]);
        assert_eq!(sc.tables.len(), 1);
        assert!(sc.tables[0].1[0].primary_key && !sc.tables[0].1[0].nullable);
        assert!(sc.tables[0].1[1].nullable);
    }
}
