//! What a diagram needs to know about one schema, read once and kept for the
//! session: every table with its columns (one bulk read, not one per table),
//! the declared foreign keys and the relations guessed from column names.
//!
//! A diagram tab of any scope is built from this; opening the diagram of
//! another table of the same schema does not touch the server again. The
//! cache is emptied by the schema tree's refresh and by the diagram's own
//! reload.

use er_diagram::{DiagramModel, Relation};
use locus_core::connection::db::{ColumnInfo, DbError, ErrorKind, ForeignKey};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

const LOG: locus_log::Logger = locus_log::scoped!("diagram");

/// The tables, keys and guessed relations of one schema.
pub struct SchemaMeta {
    /// Cards and relations (declared and inferred), no indexes or comments.
    pub model: DiagramModel,
    /// The server held more columns than one read takes: the last tables are
    /// missing.
    pub truncated: bool,
}

type Key = (String, String);

/// What was read, per connection and schema.
#[derive(Default)]
struct Cache {
    metas: HashMap<Key, Arc<SchemaMeta>>,
    /// Bumped by every invalidation; a read that started before one is not stored.
    generation: u64,
}

impl Cache {
    fn cached(&self, conn: &str, schema: &str) -> Option<Arc<SchemaMeta>> {
        self.metas
            .get(&(conn.to_string(), schema.to_string()))
            .cloned()
    }

    fn store(&mut self, conn: &str, schema: &str, meta: Arc<SchemaMeta>, generation: u64) {
        if self.generation == generation {
            self.metas
                .insert((conn.to_string(), schema.to_string()), meta);
        }
    }

    fn invalidate(&mut self, conn: &str, schema: Option<&str>) {
        self.generation += 1;
        self.metas
            .retain(|(c, s), _| !(c == conn && schema.is_none_or(|x| x == s)));
    }

    fn invalidate_all(&mut self) {
        self.generation += 1;
        self.metas.clear();
    }
}

static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

pub fn generation() -> u64 {
    CACHE.lock().generation
}

pub fn cached(conn: &str, schema: &str) -> Option<Arc<SchemaMeta>> {
    CACHE.lock().cached(conn, schema)
}

/// Keeps `meta` unless the cache was invalidated since `generation` was taken.
pub fn store(conn: &str, schema: &str, meta: Arc<SchemaMeta>, generation: u64) {
    CACHE.lock().store(conn, schema, meta, generation);
}

/// Forgets one schema of a connection (`Some`) or all of its schemas (`None`).
pub fn invalidate(conn: &str, schema: Option<&str>) {
    CACHE.lock().invalidate(conn, schema);
}

/// Forgets everything (the tree's "refresh all").
pub fn invalidate_all() {
    CACHE.lock().invalidate_all();
}

/// Relations guessed from names (`customer_id` -> `customers.id`) that the
/// schema does not declare; drawn dashed.
pub fn inferred_relations(
    schema: &str,
    tables: &[(String, Vec<ColumnInfo>)],
    fks: &[ForeignKey],
) -> Vec<Relation> {
    locus_core::query::joinsug::infer_fks(tables, fks)
        .into_iter()
        .map(|fk| Relation {
            name: String::new(),
            from_table: format!("{schema}.{}", fk.table),
            from_columns: fk.columns,
            to_table: format!("{schema}.{}", fk.ref_table),
            to_columns: fk.ref_columns,
            inferred: true,
        })
        .collect()
}

/// The model of a schema from its catalog reads: declared keys, then the
/// guessed ones for columns no declared key covers.
pub fn build(
    schema: &str,
    tables: &[(String, Vec<ColumnInfo>)],
    fks: &[ForeignKey],
    truncated: bool,
) -> SchemaMeta {
    let mut model = DiagramModel::from_catalog(schema, tables, fks);
    model.add_inferred(inferred_relations(schema, tables, fks));
    SchemaMeta { model, truncated }
}

/// The two catalog reads: columns of every table, foreign keys. Both are
/// started before either is awaited, so they run side by side.
pub async fn read(
    driver: Arc<locus_core::connection::driver::DriverHandle>,
    schema: String,
) -> Result<(locus_core::connection::db::SchemaColumns, Vec<ForeignKey>), DbError> {
    use locus_core::connection::db::Driver as _;
    let Some(cat) = driver.catalog() else {
        return Err(DbError::new(
            ErrorKind::Internal,
            rust_i18n::t!("objects.not_available").to_string(),
        ));
    };
    let _t = locus_log::time!(LOG => "diagram meta read").warn_if_gt(Duration::from_secs(5));
    let fks = cat.foreign_keys(&schema);
    let cols = locus_core::connection::db::read_schema_columns(cat, &schema);
    let cols = cols.await.inspect_err(|e| {
        locus_log::warn!(
            LOG => "diagram columns read failed schema={} kind={:?} code={:?}",
            schema,
            e.kind,
            e.code
        );
    })?;
    let fks = fks.await.inspect_err(|e| {
        locus_log::warn!(
            LOG => "diagram foreign_keys read failed schema={} kind={:?} code={:?}",
            schema,
            e.kind,
            e.code
        );
    })?;
    Ok((cols, fks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use er_diagram::{Depth, Scope, scoped_tables};

    fn col(name: &str, ty: &str, pk: bool) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: ty.into(),
            nullable: !pk,
            primary_key: pk,
        }
    }

    fn table(name: &str, cols: &[(&str, bool)]) -> (String, Vec<ColumnInfo>) {
        (
            name.into(),
            cols.iter().map(|(c, pk)| col(c, "int", *pk)).collect(),
        )
    }

    /// customers <- orders <- lines (declared); lines.product_id -> products
    /// and invoices.order_id -> orders only by name; `lonely` has nothing.
    fn schema() -> SchemaMeta {
        let tables = vec![
            table("customers", &[("id", true)]),
            table("orders", &[("id", true), ("customer_id", false)]),
            table(
                "lines",
                &[("id", true), ("order_id", false), ("product_id", false)],
            ),
            table("products", &[("id", true)]),
            table("invoices", &[("id", true), ("order_id", false)]),
            table("lonely", &[("id", true)]),
        ];
        let fks = vec![
            ForeignKey {
                name: "fk_orders_customer".into(),
                table: "orders".into(),
                columns: vec!["customer_id".into()],
                ref_schema: String::new(),
                ref_table: "customers".into(),
                ref_columns: vec!["id".into()],
            },
            ForeignKey {
                name: "fk_lines_order".into(),
                table: "lines".into(),
                columns: vec!["order_id".into()],
                ref_schema: String::new(),
                ref_table: "orders".into(),
                ref_columns: vec!["id".into()],
            },
        ];
        build("s", &tables, &fks, false)
    }

    fn near(meta: &SchemaMeta, centre: &str, depth: Depth) -> Vec<String> {
        let scope = Scope::Centre {
            table: format!("s.{centre}"),
            depth,
        };
        let mut v: Vec<String> = scoped_tables(&meta.model, &scope)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        v.sort();
        v
    }

    #[test]
    fn declared_and_inferred_relations_are_in_the_model() {
        let m = schema();
        let (declared, inferred): (Vec<_>, Vec<_>) =
            m.model.relations.iter().partition(|r| !r.inferred);
        assert_eq!(declared.len(), 2);
        // lines.product_id -> products, invoices.order_id -> orders
        assert_eq!(inferred.len(), 2);
        assert!(inferred.iter().any(|r| r.from_table == "s.invoices"
            && r.to_table == "s.orders"
            && r.from_columns == ["order_id"]));
        // a declared key is not guessed again
        assert!(!inferred.iter().any(|r| r.from_table == "s.orders"));
    }

    #[test]
    fn neighbourhood_follows_declared_and_inferred_keys_both_ways() {
        let m = schema();
        // orders: customers (declared, out), lines (declared, in),
        // invoices (inferred, in)
        assert_eq!(
            near(&m, "orders", Depth::Hops(1)),
            ["s.customers", "s.invoices", "s.lines", "s.orders"]
        );
        // products: lines (inferred, in); nothing else at one hop
        assert_eq!(
            near(&m, "products", Depth::Hops(1)),
            ["s.lines", "s.products"]
        );
        // invoices: orders (inferred, out)
        assert_eq!(
            near(&m, "invoices", Depth::Hops(1)),
            ["s.invoices", "s.orders"]
        );
        // two hops from products reach orders through lines
        assert!(near(&m, "products", Depth::Hops(2)).contains(&"s.orders".to_string()));
        // an unrelated table stays alone, and is never pulled in
        assert_eq!(near(&m, "lonely", Depth::All), ["s.lonely"]);
        assert!(!near(&m, "orders", Depth::All).contains(&"s.lonely".to_string()));
    }

    #[test]
    fn cache_is_per_connection_and_schema_and_invalidation_wins_over_a_late_store() {
        // Its own cache: other tests refresh the shared one.
        let mut cache = Cache::default();
        let (c, s) = ("c", "s");
        let g = cache.generation;
        let meta = Arc::new(schema());
        cache.store(c, s, meta.clone(), g);
        assert!(cache.cached(c, s).is_some());
        assert!(cache.cached(c, "other").is_none());
        assert!(cache.cached("other-conn", s).is_none());

        // the tree's refresh of this schema
        cache.invalidate(c, Some(s));
        assert!(cache.cached(c, s).is_none());
        // a read that started before the refresh finishes afterwards: dropped
        cache.store(c, s, meta.clone(), g);
        assert!(cache.cached(c, s).is_none());

        // a read started after it is kept; refreshing another schema keeps it
        cache.store(c, s, meta, cache.generation);
        cache.invalidate(c, Some("other"));
        assert!(cache.cached(c, s).is_some());
        // all schemas of the connection
        cache.invalidate(c, None);
        assert!(cache.cached(c, s).is_none());
    }
}
