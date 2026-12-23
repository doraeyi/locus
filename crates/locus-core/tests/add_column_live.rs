//! Live integration tests for Add column (`query::add_column` & `query::column_types`)
//! against real MySQL / MariaDB (`BENCH_DSN`) and PostgreSQL (`PG_TEST_*`).
//! Tests skip cleanly when the relevant environment variable is absent.

#![allow(clippy::print_stderr, reason = "test output")]

use db_core::structure::TableStructure;
use db_core::{Cell, DbError, Driver, Outcome, QueryEvent, QueryOptions};
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::{DbKind, Env, SavedConnection, Tls};
use locus_core::query::add_column::{self as ac, NewColumn, Position};
use locus_core::query::column_types::{common_types, format_pg_user_type, pg_user_types_sql};
use locus_core::util::copyfmt::Dialect;
use std::borrow::Cow;
use std::sync::Arc;

async fn connect_mysql() -> Option<(Arc<DriverHandle>, String)> {
    let Ok(dsn) = std::env::var("BENCH_DSN") else {
        eprintln!("SKIPPED: BENCH_DSN is not set; live MySQL/MariaDB add-column tests did not run");
        return None;
    };
    let (mut c, pw) = locus_core::connection::store::parse_dsn(&dsn).expect("valid BENCH_DSN");
    let schema = c
        .database
        .clone()
        .filter(|s| !s.is_empty())
        .expect("BENCH_DSN must include a database");
    let rt = tokio::runtime::Handle::current();
    let mut last = None;
    for tls in [Tls::Disabled, Tls::Unverified] {
        c.tls = tls;
        match DriverHandle::connect(&rt, &c, pw.clone(), Default::default()).await {
            Ok(d) => return Some((Arc::new(d), schema)),
            Err(e) => last = Some(e),
        }
    }
    panic!("cannot connect to BENCH_DSN: {last:?}");
}

async fn connect_postgres() -> Option<Arc<DriverHandle>> {
    let Ok(pw) = std::env::var("PG_TEST_PASSWORD") else {
        eprintln!(
            "SKIPPED: PG_TEST_PASSWORD is not set; live PostgreSQL add-column tests did not run"
        );
        return None;
    };
    let env = |n: &str, default: &str| std::env::var(n).unwrap_or_else(|_| default.to_string());
    let dbs: Vec<String> = match std::env::var("PG_TEST_DB") {
        Ok(d) => vec![d],
        Err(_) => vec!["blog".into(), "postgres".into()],
    };
    let modes: Vec<Tls> = match std::env::var("PG_TEST_TLS").as_deref() {
        Ok("require") => vec![Tls::Required],
        Ok("require-unverified") => vec![Tls::Unverified],
        Ok("disabled") => vec![Tls::Disabled],
        _ => vec![Tls::Unverified, Tls::Disabled],
    };
    let host = env("PG_TEST_HOST", "127.0.0.1");
    let port: u16 = env("PG_TEST_PORT", "5434").parse().expect("PG_TEST_PORT");
    let user = env("PG_TEST_USER", "blog");
    let rt = tokio::runtime::Handle::current();
    let mut last = String::new();
    for db in &dbs {
        for tls in &modes {
            let conn = SavedConnection {
                kind: DbKind::Postgres,
                id: "live-ac-pg".into(),
                name: "live-ac-pg".into(),
                host: host.clone(),
                port,
                user: user.clone(),
                database: Some(db.clone()),
                tls: *tls,
                allow_legacy_certs: false,
                program: None,
                color: None,
                icon: None,
                env: Env::Local,
                read_only: false,
                ssh: None,
                mcp: None,
            };
            match DriverHandle::connect(&rt, &conn, pw.clone(), Default::default()).await {
                Ok(d) => return Some(Arc::new(d)),
                Err(e) => last = format!("db {db:?} tls {tls:?}: {:?} {}", e.kind, e.message),
            }
        }
    }
    panic!("cannot connect to PostgreSQL test server: {last}");
}

async fn exec_sql(d: &DriverHandle, sql: &str) -> Result<(), DbError> {
    let mut h = d.query(sql.to_string(), QueryOptions::default());
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Finished(Outcome::Done { .. }) => return Ok(()),
            QueryEvent::Finished(Outcome::Failed(e)) => return Err(e),
            QueryEvent::Finished(Outcome::Cancelled) => {
                return Err(DbError::new(db_core::ErrorKind::Internal, "cancelled"));
            }
            _ => {}
        }
    }
    Err(DbError::new(
        db_core::ErrorKind::Internal,
        "stream ended without Finished",
    ))
}

async fn exec_ok(d: &DriverHandle, sql: &str) {
    exec_sql(d, sql)
        .await
        .unwrap_or_else(|e| panic!("SQL failed:\n{sql}\nerror: {e}"));
}

async fn exec_statements_ok(d: &DriverHandle, stmts: &[String]) {
    for s in stmts {
        exec_ok(d, s).await;
    }
}

async fn read_structure(d: &DriverHandle, schema: &str, table: &str) -> TableStructure {
    d.catalog()
        .expect("catalog")
        .structure(schema, table, 500)
        .await
        .unwrap_or_else(|e| panic!("structure({schema}, {table}) failed: {e}"))
}

async fn query_col_text(d: &DriverHandle, sql: &str) -> Vec<Option<String>> {
    let mut h = d.query(sql.to_string(), QueryOptions::default());
    let mut out = Vec::new();
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Batch(b) => {
                for r in 0..b.rows() {
                    out.push(cell_text(b.cell(r, 0)).map(|s| s.into_owned()));
                }
            }
            QueryEvent::Finished(Outcome::Done { .. }) => return out,
            QueryEvent::Finished(Outcome::Failed(e)) => panic!("SQL failed:\n{sql}\nerror: {e}"),
            QueryEvent::Finished(Outcome::Cancelled) => panic!("cancelled"),
            _ => {}
        }
    }
    out
}

async fn server_version(d: &DriverHandle, sql: &str) -> String {
    let mut h = d.query(sql.to_string(), QueryOptions::default());
    while let Some(ev) = h.next().await {
        if let QueryEvent::Batch(b) = ev
            && b.rows() > 0
            && b.columns() > 0
            && let Some(s) = cell_text(b.cell(0, 0))
        {
            return s.into_owned();
        }
    }
    "<unknown>".into()
}

fn cell_text(cell: Cell<'_>) -> Option<Cow<'_, str>> {
    match cell {
        Cell::Null => None,
        Cell::Text(s) => Some(Cow::Borrowed(s)),
        Cell::Bytes(b) => Some(String::from_utf8_lossy(b)),
    }
}

fn col<'a>(st: &'a TableStructure, name: &str) -> &'a db_core::structure::StructColumn {
    st.columns
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("column {name:?} missing in {:?}", st.columns))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mysql_statements_and_structure() {
    let Some((d, schema)) = connect_mysql().await else {
        return;
    };
    println!(
        "[mysql_statements_and_structure] version={}",
        server_version(&d, "SELECT VERSION()").await
    );
    let table = "live_ac_stmt_t";
    let qual = format!(
        "{}.{}",
        d.quote_identifier(&schema),
        d.quote_identifier(table)
    );
    let quote = |n: &str| d.quote_identifier(n);

    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    exec_ok(
        &d,
        &format!(
            "CREATE TABLE {qual} (id INT PRIMARY KEY, name VARCHAR(64) NOT NULL) ENGINE=InnoDB"
        ),
    )
    .await;
    exec_ok(
        &d,
        &format!("INSERT INTO {qual} (id, name) VALUES (1, 'row1'), (2, 'row2')"),
    )
    .await;

    // 1. NOT NULL with DEFAULT on table with existing rows
    let stmts = ac::statements(
        Dialect::Mysql,
        &schema,
        table,
        &NewColumn {
            name: "status".into(),
            type_sql: "VARCHAR(32)".into(),
            nullable: false,
            default_sql: "'pending'".into(),
            comment: String::new(),
            position: Position::End,
        },
        &quote,
    )
    .unwrap();
    exec_statements_ok(&d, &stmts).await;

    // 2. Nullable without default
    let stmts = ac::statements(
        Dialect::Mysql,
        &schema,
        table,
        &NewColumn {
            name: "notes".into(),
            type_sql: "TEXT".into(),
            nullable: true,
            default_sql: String::new(),
            comment: String::new(),
            position: Position::End,
        },
        &quote,
    )
    .unwrap();
    exec_statements_ok(&d, &stmts).await;

    // 3. Comment containing single quote and newline
    let comment_val = "line 1\nit's line 2";
    let stmts = ac::statements(
        Dialect::Mysql,
        &schema,
        table,
        &NewColumn {
            name: "meta".into(),
            type_sql: "VARCHAR(100)".into(),
            nullable: true,
            default_sql: String::new(),
            comment: comment_val.into(),
            position: Position::End,
        },
        &quote,
    )
    .unwrap();
    exec_statements_ok(&d, &stmts).await;

    // 4. FIRST
    let stmts = ac::statements(
        Dialect::Mysql,
        &schema,
        table,
        &NewColumn {
            name: "head_col".into(),
            type_sql: "INT".into(),
            nullable: true,
            default_sql: String::new(),
            comment: String::new(),
            position: Position::First,
        },
        &quote,
    )
    .unwrap();
    exec_statements_ok(&d, &stmts).await;

    // 5. AFTER col (and reserved words order, user)
    let stmts = ac::statements(
        Dialect::Mysql,
        &schema,
        table,
        &NewColumn {
            name: "order".into(),
            type_sql: "INT".into(),
            nullable: false,
            default_sql: "0".into(),
            comment: String::new(),
            position: Position::After("id".into()),
        },
        &quote,
    )
    .unwrap();
    exec_statements_ok(&d, &stmts).await;

    let stmts = ac::statements(
        Dialect::Mysql,
        &schema,
        table,
        &NewColumn {
            name: "user".into(),
            type_sql: "VARCHAR(50)".into(),
            nullable: true,
            default_sql: String::new(),
            comment: String::new(),
            position: Position::After("order".into()),
        },
        &quote,
    )
    .unwrap();
    exec_statements_ok(&d, &stmts).await;

    // Re-read structure and verify
    let st = read_structure(&d, &schema, table).await;
    let names: Vec<&str> = st.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "head_col", "id", "order", "user", "name", "status", "notes", "meta"
        ]
    );

    let c_status = col(&st, "status");
    assert!(!c_status.nullable);
    assert_eq!(
        c_status.default.as_deref().map(|s| s.trim_matches('\'')),
        Some("pending"),
        "status default: {:?}",
        c_status.default
    );

    let c_notes = col(&st, "notes");
    assert!(c_notes.nullable);
    assert_eq!(c_notes.default, None);

    let c_meta = col(&st, "meta");
    assert_eq!(c_meta.comment.as_deref(), Some(comment_val));

    let c_order = col(&st, "order");
    assert!(!c_order.nullable);
    assert_eq!(c_order.default.as_deref(), Some("0"));

    assert!(col(&st, "user").nullable);

    let statuses = query_col_text(&d, &format!("SELECT status FROM {qual} ORDER BY id")).await;
    assert_eq!(
        statuses,
        vec![Some("pending".to_string()), Some("pending".to_string())]
    );

    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mysql_common_types_all_accepted() {
    let Some((d, schema)) = connect_mysql().await else {
        return;
    };
    let ver = server_version(&d, "SELECT VERSION()").await;
    println!("[mysql_common_types_all_accepted] version={ver}");
    let table = "live_ac_types_t";
    let qual = format!(
        "{}.{}",
        d.quote_identifier(&schema),
        d.quote_identifier(table)
    );
    let quote = |n: &str| d.quote_identifier(n);

    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    exec_ok(
        &d,
        &format!("CREATE TABLE {qual} (id INT PRIMARY KEY) ENGINE=InnoDB"),
    )
    .await;

    let mut failures = Vec::new();
    for (i, &ty) in common_types(Dialect::Mysql).iter().enumerate() {
        let col_name = format!("c_{i}");
        let stmts = ac::statements(
            Dialect::Mysql,
            &schema,
            table,
            &NewColumn {
                name: col_name.clone(),
                type_sql: ty.into(),
                nullable: true,
                default_sql: String::new(),
                comment: String::new(),
                position: Position::End,
            },
            &quote,
        )
        .unwrap();
        for sql in stmts {
            if let Err(e) = exec_sql(&d, &sql).await {
                failures.push(format!("{ty}: {e}"));
            }
        }
    }

    let st = read_structure(&d, &schema, table).await;
    let added = st.columns.len() - 1;
    println!(
        "[mysql_common_types_all_accepted] ({ver}) added {added}/{} columns",
        common_types(Dialect::Mysql).len()
    );
    for i in 0..common_types(Dialect::Mysql).len() {
        let c = col(&st, &format!("c_{i}"));
        assert!(!c.type_name.is_empty());
    }
    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    assert!(
        failures.is_empty(),
        "MySQL/MariaDB ({ver}) rejected types:\n{}",
        failures.join("\n")
    );
    assert_eq!(added, common_types(Dialect::Mysql).len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mysql_bare_word_default_behavior() {
    let Some((d, schema)) = connect_mysql().await else {
        return;
    };
    let ver = server_version(&d, "SELECT VERSION()").await;
    let table = "live_ac_default_t";
    let qual = format!(
        "{}.{}",
        d.quote_identifier(&schema),
        d.quote_identifier(table)
    );
    let quote = |n: &str| d.quote_identifier(n);

    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    exec_ok(
        &d,
        &format!("CREATE TABLE {qual} (id INT PRIMARY KEY) ENGINE=InnoDB"),
    )
    .await;

    let stmts = ac::statements(
        Dialect::Mysql,
        &schema,
        table,
        &NewColumn {
            name: "bad_def".into(),
            type_sql: "VARCHAR(64)".into(),
            nullable: true,
            default_sql: "abc".into(),
            comment: String::new(),
            position: Position::End,
        },
        &quote,
    )
    .unwrap();
    let res = exec_sql(&d, &stmts[0]).await;
    println!(
        "[mysql_bare_word_default_behavior] ({ver}) sql=`{}` -> {res:?}",
        stmts[0]
    );
    assert!(
        res.is_err(),
        "expected bare-word DEFAULT abc to be rejected on MySQL/MariaDB ({ver})"
    );
    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_statements_and_structure() {
    let Some(d) = connect_postgres().await else {
        return;
    };
    println!(
        "[postgres_statements_and_structure] version={}",
        server_version(&d, "SELECT current_setting('server_version')").await
    );
    let schema = "live_ac_sch";
    let table = "live_ac_stmt_t";
    let qual = format!(
        "{}.{}",
        d.quote_identifier(schema),
        d.quote_identifier(table)
    );
    let quote = |n: &str| d.quote_identifier(n);

    exec_ok(
        &d,
        &format!("CREATE SCHEMA IF NOT EXISTS {}", d.quote_identifier(schema)),
    )
    .await;
    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    exec_ok(
        &d,
        &format!("CREATE TABLE {qual} (id integer PRIMARY KEY, name text NOT NULL)"),
    )
    .await;
    exec_ok(
        &d,
        &format!("INSERT INTO {qual} (id, name) VALUES (1, 'row1'), (2, 'row2')"),
    )
    .await;

    // 1. NOT NULL with DEFAULT on table with existing rows
    let stmts = ac::statements(
        Dialect::Postgres,
        schema,
        table,
        &NewColumn {
            name: "status".into(),
            type_sql: "varchar(32)".into(),
            nullable: false,
            default_sql: "'pending'".into(),
            comment: String::new(),
            position: Position::End,
        },
        &quote,
    )
    .unwrap();
    exec_statements_ok(&d, &stmts).await;

    // 2. Nullable without default
    let stmts = ac::statements(
        Dialect::Postgres,
        schema,
        table,
        &NewColumn {
            name: "notes".into(),
            type_sql: "text".into(),
            nullable: true,
            default_sql: String::new(),
            comment: String::new(),
            position: Position::End,
        },
        &quote,
    )
    .unwrap();
    exec_statements_ok(&d, &stmts).await;

    // 3. Comment containing single quote and newline
    let comment_val = "line 1\nit's line 2";
    let stmts = ac::statements(
        Dialect::Postgres,
        schema,
        table,
        &NewColumn {
            name: "meta".into(),
            type_sql: "varchar(100)".into(),
            nullable: true,
            default_sql: String::new(),
            comment: comment_val.into(),
            position: Position::End,
        },
        &quote,
    )
    .unwrap();
    assert_eq!(stmts.len(), 2);
    exec_statements_ok(&d, &stmts).await;

    // 4. Reserved word columns: order, user
    for col_name in ["order", "user"] {
        let stmts = ac::statements(
            Dialect::Postgres,
            schema,
            table,
            &NewColumn {
                name: col_name.into(),
                type_sql: "text".into(),
                nullable: false,
                default_sql: "'x'".into(),
                comment: String::new(),
                position: Position::End,
            },
            &quote,
        )
        .unwrap();
        exec_statements_ok(&d, &stmts).await;
    }

    let st = read_structure(&d, schema, table).await;
    let names: Vec<&str> = st.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        ["id", "name", "status", "notes", "meta", "order", "user"]
    );

    let c_status = col(&st, "status");
    assert!(!c_status.nullable);
    assert!(
        c_status
            .default
            .as_deref()
            .is_some_and(|v| v.contains("pending")),
        "status default: {:?}",
        c_status.default
    );

    let c_notes = col(&st, "notes");
    assert!(c_notes.nullable);
    assert_eq!(c_notes.default, None);

    let c_meta = col(&st, "meta");
    assert_eq!(c_meta.comment.as_deref(), Some(comment_val));

    assert!(!col(&st, "order").nullable);
    assert!(!col(&st, "user").nullable);

    let statuses = query_col_text(&d, &format!("SELECT status FROM {qual} ORDER BY id")).await;
    assert_eq!(
        statuses,
        vec![Some("pending".to_string()), Some("pending".to_string())]
    );

    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    let _ = exec_sql(
        &d,
        &format!("DROP SCHEMA IF EXISTS {}", d.quote_identifier(schema)),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_common_types_all_accepted() {
    let Some(d) = connect_postgres().await else {
        return;
    };
    let ver = server_version(&d, "SELECT current_setting('server_version')").await;
    println!("[postgres_common_types_all_accepted] version={ver}");
    let schema = "public";
    let table = "live_ac_types_t";
    let qual = format!(
        "{}.{}",
        d.quote_identifier(schema),
        d.quote_identifier(table)
    );
    let quote = |n: &str| d.quote_identifier(n);

    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    exec_ok(&d, &format!("CREATE TABLE {qual} (id integer PRIMARY KEY)")).await;

    let mut failures = Vec::new();
    for (i, &ty) in common_types(Dialect::Postgres).iter().enumerate() {
        let col_name = format!("c_{i}");
        let stmts = ac::statements(
            Dialect::Postgres,
            schema,
            table,
            &NewColumn {
                name: col_name,
                type_sql: ty.into(),
                nullable: true,
                default_sql: String::new(),
                comment: String::new(),
                position: Position::End,
            },
            &quote,
        )
        .unwrap();
        for sql in stmts {
            if let Err(e) = exec_sql(&d, &sql).await {
                failures.push(format!("{ty}: {e}"));
            }
        }
    }

    let st = read_structure(&d, schema, table).await;
    let added = st.columns.len() - 1;
    println!(
        "[postgres_common_types_all_accepted] ({ver}) added {added}/{} columns",
        common_types(Dialect::Postgres).len()
    );
    for i in 0..common_types(Dialect::Postgres).len() {
        let c = col(&st, &format!("c_{i}"));
        assert!(!c.type_name.is_empty());
    }
    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    assert!(
        failures.is_empty(),
        "PostgreSQL ({ver}) rejected types:\n{}",
        failures.join("\n")
    );
    assert_eq!(added, common_types(Dialect::Postgres).len());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_udt_query_format_and_add_column() {
    let Some(d) = connect_postgres().await else {
        return;
    };
    let quote = |n: &str| d.quote_identifier(n);

    // Prepare schemas & tables & UDTs
    exec_ok(&d, "CREATE SCHEMA IF NOT EXISTS \"billing\"").await;
    exec_ok(&d, "CREATE SCHEMA IF NOT EXISTS \"sales\"").await;
    exec_ok(&d, "DROP TABLE IF EXISTS \"public\".\"live_ac_udt_pub\"").await;
    exec_ok(&d, "DROP TABLE IF EXISTS \"sales\".\"live_ac_udt_sales\"").await;

    for drop_sql in [
        "DROP TYPE IF EXISTS \"public\".\"live_ac_mood\"",
        "DROP DOMAIN IF EXISTS \"public\".\"live_ac_pos_int\"",
        "DROP TYPE IF EXISTS \"billing\".\"live_ac_currency\"",
        "DROP TYPE IF EXISTS \"public\".\"user\"",
        "DROP TYPE IF EXISTS \"public\".\"LiveAcMixed\"",
    ] {
        exec_ok(&d, drop_sql).await;
    }

    exec_ok(
        &d,
        "CREATE TYPE \"public\".\"live_ac_mood\" AS ENUM ('sad', 'ok', 'happy')",
    )
    .await;
    exec_ok(
        &d,
        "CREATE DOMAIN \"public\".\"live_ac_pos_int\" AS integer CHECK (VALUE > 0)",
    )
    .await;
    exec_ok(
        &d,
        "CREATE TYPE \"billing\".\"live_ac_currency\" AS ENUM ('USD', 'EUR', 'JPY')",
    )
    .await;
    exec_ok(
        &d,
        "CREATE TYPE \"public\".\"user\" AS ENUM ('admin', 'member')",
    )
    .await;
    exec_ok(
        &d,
        "CREATE TYPE \"public\".\"LiveAcMixed\" AS ENUM ('A', 'B')",
    )
    .await;

    exec_ok(
        &d,
        "CREATE TABLE \"public\".\"live_ac_udt_pub\" (id integer PRIMARY KEY)",
    )
    .await;
    exec_ok(
        &d,
        "CREATE TABLE \"sales\".\"live_ac_udt_sales\" (id integer PRIMARY KEY)",
    )
    .await;

    // Run pg_user_types_sql() through the real driver and check Cell variants too
    let mut h = d.query(pg_user_types_sql().to_string(), QueryOptions::default());
    let mut raw_pairs: Vec<(String, String)> = Vec::new();
    let mut saw_text = false;
    let mut saw_bytes = false;
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Batch(b) => {
                for r in 0..b.rows() {
                    for c in 0..2 {
                        match b.cell(r, c) {
                            Cell::Text(_) => saw_text = true,
                            Cell::Bytes(_) => saw_bytes = true,
                            Cell::Null => {}
                        }
                    }
                    let s = cell_text(b.cell(r, 0)).unwrap().into_owned();
                    let t = cell_text(b.cell(r, 1)).unwrap().into_owned();
                    raw_pairs.push((s, t));
                }
            }
            QueryEvent::Finished(Outcome::Done { .. }) => break,
            QueryEvent::Finished(Outcome::Failed(e)) => panic!("pg_user_types_sql failed: {e}"),
            QueryEvent::Finished(Outcome::Cancelled) => panic!("cancelled"),
            _ => {}
        }
    }
    println!("[postgres_udt] saw_text={saw_text}, saw_bytes={saw_bytes}, rows={raw_pairs:?}");

    let expected = [
        ("public", "live_ac_mood", "live_ac_mood"),
        ("public", "live_ac_pos_int", "live_ac_pos_int"),
        ("billing", "live_ac_currency", "billing.live_ac_currency"),
        ("public", "user", "\"user\""),
        ("public", "LiveAcMixed", "\"LiveAcMixed\""),
    ];

    for (sch, nm, want_fmt) in expected {
        assert!(
            raw_pairs.iter().any(|(s, t)| s == sch && t == nm),
            "expected ({sch}, {nm}) in {raw_pairs:?}"
        );
        let fmt = format_pg_user_type(sch, nm, &quote);
        assert_eq!(fmt, want_fmt, "format_pg_user_type({sch}, {nm})");

        for (target_schema, target_table) in [
            ("public", "live_ac_udt_pub"),
            ("sales", "live_ac_udt_sales"),
        ] {
            let col_name = format!("col_{sch}_{nm}");
            let stmts = ac::statements(
                Dialect::Postgres,
                target_schema,
                target_table,
                &NewColumn {
                    name: col_name.clone(),
                    type_sql: fmt.clone(),
                    nullable: true,
                    default_sql: String::new(),
                    comment: String::new(),
                    position: Position::End,
                },
                &quote,
            )
            .unwrap();
            exec_statements_ok(&d, &stmts).await;
        }
    }

    for (target_schema, target_table) in [
        ("public", "live_ac_udt_pub"),
        ("sales", "live_ac_udt_sales"),
    ] {
        let st = read_structure(&d, target_schema, target_table).await;
        assert_eq!(
            st.columns.len(),
            1 + expected.len(),
            "{target_schema}.{target_table}"
        );
        for (sch, nm, _) in expected {
            let c = col(&st, &format!("col_{sch}_{nm}"));
            assert!(!c.type_name.is_empty());
        }
    }

    // Cleanup
    exec_ok(&d, "DROP TABLE IF EXISTS \"public\".\"live_ac_udt_pub\"").await;
    exec_ok(&d, "DROP TABLE IF EXISTS \"sales\".\"live_ac_udt_sales\"").await;
    for drop_sql in [
        "DROP TYPE IF EXISTS \"public\".\"live_ac_mood\"",
        "DROP DOMAIN IF EXISTS \"public\".\"live_ac_pos_int\"",
        "DROP TYPE IF EXISTS \"billing\".\"live_ac_currency\"",
        "DROP TYPE IF EXISTS \"public\".\"user\"",
        "DROP TYPE IF EXISTS \"public\".\"LiveAcMixed\"",
    ] {
        exec_ok(&d, drop_sql).await;
    }
    let _ = exec_sql(&d, "DROP SCHEMA IF EXISTS \"billing\"").await;
    let _ = exec_sql(&d, "DROP SCHEMA IF EXISTS \"sales\"").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_bare_word_default_behavior() {
    let Some(d) = connect_postgres().await else {
        return;
    };
    let ver = server_version(&d, "SELECT current_setting('server_version')").await;
    let schema = "public";
    let table = "live_ac_default_t";
    let qual = format!(
        "{}.{}",
        d.quote_identifier(schema),
        d.quote_identifier(table)
    );
    let quote = |n: &str| d.quote_identifier(n);

    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
    exec_ok(&d, &format!("CREATE TABLE {qual} (id integer PRIMARY KEY)")).await;

    let stmts = ac::statements(
        Dialect::Postgres,
        schema,
        table,
        &NewColumn {
            name: "bad_def".into(),
            type_sql: "varchar(64)".into(),
            nullable: true,
            default_sql: "abc".into(),
            comment: String::new(),
            position: Position::End,
        },
        &quote,
    )
    .unwrap();
    let res = exec_sql(&d, &stmts[0]).await;
    println!(
        "[postgres_bare_word_default_behavior] ({ver}) sql=`{}` -> {res:?}",
        stmts[0]
    );
    assert!(
        res.is_err(),
        "expected bare-word DEFAULT abc to be rejected on PostgreSQL ({ver})"
    );
    exec_ok(&d, &format!("DROP TABLE IF EXISTS {qual}")).await;
}
