//! Schema introspection, for the schema browser and autocomplete.

use crate::{DbError, ErrorKind};
use std::future::Future;
use std::pin::Pin;

/// Awaitable from any executor; the driver does the I/O on its own runtime.
pub type CatalogFuture<T> = Pin<Box<dyn Future<Output = Result<T, DbError>> + Send + 'static>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectKind {
    Table,
    View,
    /// Oracle synonym: reads like a table, its columns are those of its target.
    Synonym,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaObject {
    pub name: String,
    pub kind: ObjectKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnInfo {
    pub name: String,
    /// Full type as the server writes it, e.g. `varchar(191)`.
    pub type_name: String,
    pub nullable: bool,
    pub primary_key: bool,
}

/// One foreign key: `table.columns` references `ref_table.ref_columns`,
/// column lists in key order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKey {
    pub name: String,
    pub table: String,
    pub columns: Vec<String>,
    pub ref_schema: String,
    pub ref_table: String,
    pub ref_columns: Vec<String>,
}

/// Columns of every table of one schema, from [`Catalog::schema_columns`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaColumns {
    /// Tables (not views) with their columns in ordinal order, sorted by name.
    pub tables: Vec<(String, Vec<ColumnInfo>)>,
    /// The server answered with more rows than the read allows: the last
    /// tables are missing (a table cut in the middle is dropped whole).
    pub truncated: bool,
}

impl SchemaColumns {
    /// Groups `(table, column)` rows by table, keeping the order in which the
    /// tables first appear and the order of the columns within each.
    pub fn from_rows(rows: impl IntoIterator<Item = (String, ColumnInfo)>) -> Self {
        let mut tables: Vec<(String, Vec<ColumnInfo>)> = Vec::new();
        let mut at: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        for (table, col) in rows {
            match at.get(&table) {
                Some(&i) => tables[i].1.push(col),
                None => {
                    at.insert(table.clone(), tables.len());
                    tables.push((table, vec![col]));
                }
            }
        }
        Self {
            tables,
            truncated: false,
        }
    }
}

/// `information_schema` read of every column of every table of one schema
/// (bound parameter: the schema, twice). The table list is a sub-select, not a
/// join: a join with `TABLES` made MariaDB open every table definition twice
/// as slowly (35 s against 4 s for 3,000 tables). Columns are `table, column, type, nullable,
/// key`: the same fields as `Catalog::columns` plus the table. Views and
/// system views are left out the way `objects` classifies them.
pub const MYSQL_SCHEMA_COLUMNS_SQL: &str = "SELECT c.TABLE_NAME, c.COLUMN_NAME, c.COLUMN_TYPE, c.IS_NULLABLE, c.COLUMN_KEY \
     FROM information_schema.COLUMNS c \
     WHERE c.TABLE_SCHEMA = ? AND c.TABLE_NAME IN \
         (SELECT t.TABLE_NAME FROM information_schema.TABLES t \
          WHERE t.TABLE_SCHEMA = ? AND t.TABLE_TYPE NOT LIKE '%VIEW') \
     ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION";

pub trait Catalog: Send + Sync {
    /// Every foreign key declared on the tables of one schema, sorted by
    /// table then key name. For the relationship diagram.
    fn foreign_keys(&self, schema: &str) -> CatalogFuture<Vec<ForeignKey>>;
    /// Schemas (MySQL: databases) the user can see, in server order.
    fn schemas(&self) -> CatalogFuture<Vec<String>>;
    /// Tables and views of one schema, sorted by name.
    fn objects(&self, schema: &str) -> CatalogFuture<Vec<SchemaObject>>;
    /// Columns of one table or view, in ordinal order.
    fn columns(&self, schema: &str, object: &str) -> CatalogFuture<Vec<ColumnInfo>>;
    /// The schema new queries run in, if any (MySQL: `SELECT DATABASE()`).
    fn current_schema(&self) -> CatalogFuture<Option<String>>;

    /// Whether autocomplete should ask [`objects_by_prefix`](Self::objects_by_prefix)
    /// instead of reading the whole schema with [`objects`](Self::objects)
    /// (schemas with tens of thousands of tables, views and synonyms).
    fn prefix_objects(&self) -> bool {
        false
    }

    /// Tables, views and (where the server has them) synonyms of `schema`
    /// whose name starts with `prefix`, ignoring case, sorted by name, at
    /// most `cap`. Default: filters [`objects`](Self::objects).
    fn objects_by_prefix(
        &self,
        schema: &str,
        prefix: &str,
        cap: u32,
    ) -> CatalogFuture<crate::complete::ObjectSlice> {
        let fut = self.objects(schema);
        let prefix = prefix.to_string();
        Box::pin(async move {
            Ok(crate::complete::ObjectSlice::from_all(
                fut.await?,
                &prefix,
                cap as usize,
            ))
        })
    }

    /// The columns of every table of one schema in a few statements instead of
    /// one per table. `None` when the driver has no bulk read: use
    /// [`read_schema_columns`], which then falls back to `objects` + `columns`.
    fn schema_columns(&self, schema: &str) -> Option<CatalogFuture<SchemaColumns>> {
        let _ = schema;
        None
    }

    // ---- additive: more kinds, details, DDL, server level ----
    // Every list takes a row cap (`cap`) and is filtered by schema / owner.
    // Defaults: empty list / "not supported", so a driver opts in per method.

    /// Kinds this driver can list with [`list_objects`](Self::list_objects).
    fn supported_kinds(&self) -> Vec<DbObjectKind> {
        Vec::new()
    }

    /// Objects of one kind in one schema, sorted by name, at most `cap`.
    fn list_objects(
        &self,
        schema: &str,
        kind: DbObjectKind,
        cap: u32,
    ) -> CatalogFuture<Vec<ObjectEntry>> {
        let _ = (schema, kind, cap);
        Box::pin(async { Ok(Vec::new()) })
    }

    /// One page of a folder: the first `cap` objects whose name contains
    /// `filter` (case-insensitive, evaluated on the server), and how many
    /// match in all when the driver can count. Default: `list_objects`.
    fn list_page(
        &self,
        schema: &str,
        kind: DbObjectKind,
        filter: Option<&str>,
        cap: u32,
    ) -> CatalogFuture<ObjectPage> {
        let fut = self.list_objects(schema, kind, cap);
        let f = filter.map(str::to_lowercase);
        Box::pin(async move {
            let mut entries = fut.await?;
            if let Some(f) = f {
                entries.retain(|e| e.name.to_lowercase().contains(&f));
            }
            Ok(ObjectPage {
                entries,
                total: None,
            })
        })
    }

    /// Indexes or triggers of one table (`kind` = Index / Trigger).
    fn children(
        &self,
        schema: &str,
        table: &str,
        kind: DbObjectKind,
        cap: u32,
    ) -> CatalogFuture<Vec<ObjectEntry>> {
        let _ = (schema, table, kind, cap);
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Parameters of a procedure or function, in order.
    fn routine_params(
        &self,
        schema: &str,
        kind: DbObjectKind,
        name: &str,
        cap: u32,
    ) -> CatalogFuture<Vec<RoutineParam>> {
        let _ = (schema, kind, name, cap);
        Box::pin(async { Ok(Vec::new()) })
    }

    /// The CREATE text of one object. `Err` (kind Internal) when the driver
    /// cannot produce it for this kind.
    fn ddl(&self, schema: &str, kind: DbObjectKind, name: &str) -> CatalogFuture<String> {
        let _ = (schema, kind, name);
        Box::pin(async {
            Err(DbError::new(
                ErrorKind::Internal,
                "DDL is not supported for this object",
            ))
        })
    }

    /// Everything the Structure tab shows about one table or view except its
    /// DDL (columns, indexes, foreign keys both ways, checks, triggers).
    fn structure(
        &self,
        schema: &str,
        table: &str,
        cap: u32,
    ) -> CatalogFuture<crate::structure::TableStructure> {
        let _ = (schema, table, cap);
        Box::pin(async {
            Err(DbError::new(
                ErrorKind::Internal,
                "table structure is not supported by this driver",
            ))
        })
    }

    /// Users (and roles) the connected account can see.
    fn principals(&self, cap: u32) -> CatalogFuture<Vec<Principal>> {
        let _ = cap;
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Server information: version, charset, session variables, storage.
    fn server_info(&self, cap: u32) -> CatalogFuture<Vec<InfoItem>> {
        let _ = cap;
        Box::pin(async { Ok(Vec::new()) })
    }
}

// ---- more object kinds, details, DDL, server level (all additive) ----

/// Kinds of objects an object browser can list under a schema. More will be
/// added: always keep a `_` arm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DbObjectKind {
    Table,
    View,
    MaterializedView,
    Index,
    Sequence,
    Procedure,
    Function,
    Package,
    Trigger,
    Event,
    Synonym,
    Type,
    Extension,
}

impl DbObjectKind {
    /// Plural English label for a tree node (the UI translates it).
    pub fn label(self) -> &'static str {
        match self {
            DbObjectKind::Table => "Tables",
            DbObjectKind::View => "Views",
            DbObjectKind::MaterializedView => "Materialized views",
            DbObjectKind::Index => "Indexes",
            DbObjectKind::Sequence => "Sequences",
            DbObjectKind::Procedure => "Procedures",
            DbObjectKind::Function => "Functions",
            DbObjectKind::Package => "Packages",
            DbObjectKind::Trigger => "Triggers",
            DbObjectKind::Event => "Events",
            DbObjectKind::Synonym => "Synonyms",
            DbObjectKind::Type => "Types",
            DbObjectKind::Extension => "Extensions",
        }
    }
}

/// One listed object. `parent` is the table an index or trigger belongs to
/// (`None` for a PostgreSQL trigger, whose name is `trigger ON table`);
/// `detail` is a short second column: index columns / uniqueness, trigger
/// timing and event, event status, object status (VALID / INVALID).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectEntry {
    pub name: String,
    pub parent: Option<String>,
    pub detail: Option<String>,
}

/// Result of [`Catalog::list_page`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectPage {
    pub entries: Vec<ObjectEntry>,
    /// Number of objects that match, when the server could count them.
    pub total: Option<u64>,
}

/// One parameter of a routine. `position` 0 with no name is the return value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoutineParam {
    pub position: u32,
    pub name: Option<String>,
    /// `IN`, `OUT`, `INOUT` (`None` for a return value).
    pub mode: Option<String>,
    pub type_name: String,
}

/// A user or role of the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Principal {
    pub name: String,
    /// `user` or `role`.
    pub kind: String,
    pub detail: Option<String>,
}

/// One line of server information. `group` is e.g. `server`, `charset`,
/// `session variable`, `storage` (MySQL engines), `tablespace` (Oracle).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InfoItem {
    pub group: String,
    pub name: String,
    pub value: String,
}

/// Columns of every table of `schema`: the driver's bulk read when it has
/// one, else `objects` followed by `columns` of each table in turn.
pub async fn read_schema_columns(
    cat: &dyn Catalog,
    schema: &str,
) -> Result<SchemaColumns, DbError> {
    if let Some(fut) = cat.schema_columns(schema) {
        return fut.await;
    }
    let mut tables = Vec::new();
    for o in cat
        .objects(schema)
        .await?
        .into_iter()
        .filter(|o| o.kind == ObjectKind::Table)
    {
        let cols = cat.columns(schema, &o.name).await?;
        tables.push((o.name, cols));
    }
    Ok(SchemaColumns {
        tables,
        truncated: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: "int".into(),
            nullable: false,
            primary_key: name == "id",
        }
    }

    #[test]
    fn rows_group_by_table_in_first_seen_order() {
        let sc = SchemaColumns::from_rows([
            ("b".to_string(), col("id")),
            ("b".to_string(), col("x")),
            ("a".to_string(), col("id")),
            ("b".to_string(), col("y")),
        ]);
        let names: Vec<_> = sc.tables.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(names, ["b", "a"]);
        assert_eq!(sc.tables[0].1.len(), 3);
        assert_eq!(sc.tables[0].1[2].name, "y");
        assert!(!sc.truncated);
    }

    struct Fake;
    impl Catalog for Fake {
        fn foreign_keys(&self, _: &str) -> CatalogFuture<Vec<ForeignKey>> {
            Box::pin(async { Ok(vec![]) })
        }
        fn schemas(&self) -> CatalogFuture<Vec<String>> {
            Box::pin(async { Ok(vec![]) })
        }
        fn objects(&self, _: &str) -> CatalogFuture<Vec<SchemaObject>> {
            Box::pin(async {
                Ok(vec![
                    SchemaObject {
                        name: "t".into(),
                        kind: ObjectKind::Table,
                    },
                    SchemaObject {
                        name: "v".into(),
                        kind: ObjectKind::View,
                    },
                ])
            })
        }
        fn columns(&self, _: &str, o: &str) -> CatalogFuture<Vec<ColumnInfo>> {
            let c = vec![col(&format!("{o}_id"))];
            Box::pin(async { Ok(c) })
        }
        fn current_schema(&self) -> CatalogFuture<Option<String>> {
            Box::pin(async { Ok(None) })
        }
    }

    #[test]
    fn mysql_bulk_sql_binds_the_schema_once_and_skips_views() {
        let sql = MYSQL_SCHEMA_COLUMNS_SQL;
        assert_eq!(sql.matches('?').count(), 2);
        assert!(sql.contains("c.TABLE_SCHEMA = ?") && sql.contains("t.TABLE_SCHEMA = ?"));
        assert!(!sql.contains("JOIN"));
        assert!(sql.contains("NOT LIKE '%VIEW'"));
        assert!(sql.ends_with("ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION"));
    }
    #[test]
    fn default_reads_tables_one_by_one() {
        let sc = futures::executor::block_on(read_schema_columns(&Fake, "s")).unwrap();
        assert_eq!(sc.tables.len(), 1);
        assert_eq!(sc.tables[0].0, "t");
        assert_eq!(sc.tables[0].1[0].name, "t_id");
    }
}
