//! `Catalog::schema_columns` against the local MariaDB: the bulk read gives the
//! same columns as `columns()` of each table, and leaves views out. Names start
//! with `dbw_sc_`. The ignored test times the bulk read against one `columns()`
//! call per table on a big schema (`dgm_big`, see the PR).
mod common;

use common::*;
use db_core::{Driver, Outcome, QueryOptions};
use std::time::Instant;

fn run_ok(d: &impl Driver, sql: &str) {
    let got = collect(&mut d.query(sql.into(), QueryOptions::default()));
    assert!(
        matches!(got.outcome, Outcome::Done { .. }),
        "{sql}: {:?}",
        got.outcome
    );
}

#[test]
fn bulk_columns_match_per_table_columns_and_skip_views() {
    let d = connect();
    let schema = dsn().database;
    for s in [
        "DROP VIEW IF EXISTS dbw_sc_view",
        "DROP TABLE IF EXISTS dbw_sc_b",
        "DROP TABLE IF EXISTS dbw_sc_a",
        "CREATE TABLE dbw_sc_a (id INT PRIMARY KEY, name VARCHAR(40) NOT NULL, price DECIMAL(10,2) NULL) ENGINE=InnoDB",
        "CREATE TABLE dbw_sc_b (k1 INT NOT NULL, k2 INT NOT NULL, note TEXT, PRIMARY KEY (k1, k2)) ENGINE=InnoDB",
        "CREATE VIEW dbw_sc_view AS SELECT id FROM dbw_sc_a",
    ] {
        run_ok(&d, s);
    }
    let cat = d.catalog().unwrap();
    let bulk = block_on(cat.schema_columns(&schema).expect("bulk read")).unwrap();
    assert!(!bulk.truncated);
    assert!(bulk.tables.iter().all(|(t, _)| t != "dbw_sc_view"));
    for t in ["dbw_sc_a", "dbw_sc_b"] {
        let one = block_on(cat.columns(&schema, t)).unwrap();
        let got = &bulk.tables.iter().find(|(n, _)| n == t).unwrap().1;
        assert_eq!(*got, one, "{t}");
    }
    for s in [
        "DROP VIEW dbw_sc_view",
        "DROP TABLE dbw_sc_b",
        "DROP TABLE dbw_sc_a",
    ] {
        run_ok(&d, s);
    }
}

/// `DGM_SCHEMA=dgm_big cargo test -p db-mysql --release --test schema_columns -- --ignored --nocapture`
#[test]
#[ignore = "needs the dgm_big schema (thousands of tables) on the local MariaDB"]
fn time_bulk_against_per_table() {
    let d = connect();
    let schema = std::env::var("DGM_SCHEMA").unwrap_or_else(|_| "dgm_big".into());
    let cat = d.catalog().unwrap();

    let t = Instant::now();
    let bulk = block_on(cat.schema_columns(&schema).unwrap()).unwrap();
    let bulk_ms = ms(t.elapsed());
    let cols: usize = bulk.tables.iter().map(|(_, c)| c.len()).sum();
    eprintln!(
        "bulk: {} tables, {cols} columns in {bulk_ms:.0} ms",
        bulk.tables.len()
    );

    let t = Instant::now();
    let objects = block_on(cat.objects(&schema)).unwrap();
    let mut n = 0;
    for o in objects
        .iter()
        .filter(|o| o.kind == db_core::ObjectKind::Table)
    {
        n += block_on(cat.columns(&schema, &o.name)).unwrap().len();
    }
    eprintln!(
        "per table: {n} columns in {:.0} ms (objects + one columns() each)",
        ms(t.elapsed())
    );
    assert_eq!(n, cols);
}
