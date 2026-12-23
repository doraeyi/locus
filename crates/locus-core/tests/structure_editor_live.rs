//! Live structure-editor tests against MySQL 8.4, MariaDB 11.8, PostgreSQL 17 and SQL Server.
//!
//! Environment variables (reusing the repo conventions):
//! - MySQL 8.4: `MYSQL_TEST_DSN` (or `BENCH_DSN` if it points to MySQL)
//! - MariaDB 11.8: `MARIADB_TEST_DSN` (or `BENCH_DSN` if it points to MariaDB)
//! - SQL Server 2012+: `MSSQL_TEST_HOST`, `MSSQL_TEST_PORT`, `MSSQL_TEST_USER`, `MSSQL_TEST_PASSWORD`
//! - PostgreSQL 17: `PG_TEST_PASSWORD`, `PG_TEST_HOST`, `PG_TEST_PORT`, `PG_TEST_USER`,
//!   `PG_TEST_DB`, `PG_TEST_TLS`
//!
//! Tests skip cleanly when the matching environment variables are absent.

#![allow(clippy::print_stdout, clippy::print_stderr, reason = "test output")]

use db_core::{Cell, ConnectOptions, Driver, Outcome, QueryEvent, QueryOptions, TlsMode};
use db_postgres::PgDriver;
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::{DbKind, Tls, parse_dsn};
use locus_core::query::alter_columns::{self, EditColumn, MysqlCaps, MysqlFlavor};
use locus_core::query::column_types;
use locus_core::query::txn::TxSession;
use locus_core::util::copyfmt::Dialect;
use std::sync::Arc;

async fn exec_all(d: &dyn Driver, stmts: &[String]) {
    for sql in stmts {
        let mut h = d.query(sql.clone(), QueryOptions::default());
        while let Some(ev) = h.next().await {
            if let QueryEvent::Finished(Outcome::Failed(e)) = ev {
                panic!("SQL failed: {sql}\nerror: {e}");
            }
        }
    }
}

async fn query_rows(d: &dyn Driver, sql: &str) -> Vec<Vec<Option<String>>> {
    let mut h = d.query(sql.to_string(), QueryOptions::default());
    let mut rows = Vec::new();
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Batch(b) => {
                for r in 0..b.rows() {
                    rows.push(
                        (0..b.columns())
                            .map(|c| match b.cell(r, c) {
                                Cell::Null => None,
                                Cell::Text(s) => Some(s.to_string()),
                                Cell::Bytes(x) => Some(String::from_utf8_lossy(x).into_owned()),
                            })
                            .collect(),
                    );
                }
            }
            QueryEvent::Finished(Outcome::Failed(e)) => {
                panic!("SQL failed: {sql}\nerror: {e}");
            }
            _ => {}
        }
    }
    rows
}

async fn connect_mysql_dsn(dsn: &str) -> Arc<DriverHandle> {
    let (mut c, pw) = parse_dsn(dsn).expect("valid MySQL/MariaDB DSN");
    c.tls = Tls::Disabled;
    let rt = tokio::runtime::Handle::current();
    Arc::new(
        DriverHandle::connect(&rt, &c, pw, Default::default())
            .await
            .expect("connect to MySQL/MariaDB"),
    )
}

async fn server_version(d: &dyn Driver) -> String {
    let rows = query_rows(d, "SELECT VERSION()").await;
    rows.first()
        .and_then(|r| r.first())
        .and_then(|c| c.clone())
        .unwrap_or_default()
}

async fn connect_mysql_flavor(
    want_flavor: MysqlFlavor,
) -> Option<(Arc<DriverHandle>, String, String, MysqlFlavor)> {
    let primary_var = match want_flavor {
        MysqlFlavor::MariaDb => "MARIADB_TEST_DSN",
        MysqlFlavor::Mysql => "MYSQL_TEST_DSN",
    };
    let label = match want_flavor {
        MysqlFlavor::MariaDb => "MariaDB",
        MysqlFlavor::Mysql => "MySQL",
    };
    if let Ok(dsn) = std::env::var(primary_var)
        && !dsn.trim().is_empty()
    {
        let (c, _) = parse_dsn(&dsn).expect("valid DSN");
        let schema = c.database.clone().unwrap_or_else(|| "locus".into());
        let d = connect_mysql_dsn(&dsn).await;
        let ver = server_version(&*d).await;
        let detected = MysqlFlavor::from_version(Some(&ver));
        assert_eq!(
            detected, want_flavor,
            "{primary_var} pointed to {ver} (detected {detected:?}, expected {want_flavor:?})"
        );
        return Some((d, schema, ver, detected));
    }
    if let Ok(dsn) = std::env::var("BENCH_DSN")
        && !dsn.trim().is_empty()
    {
        let (c, _) = parse_dsn(&dsn).expect("valid BENCH_DSN");
        let schema = c.database.clone().unwrap_or_else(|| "locus".into());
        let d = connect_mysql_dsn(&dsn).await;
        let ver = server_version(&*d).await;
        let detected = MysqlFlavor::from_version(Some(&ver));
        if detected == want_flavor {
            return Some((d, schema, ver, detected));
        }
        eprintln!(
            "SKIPPED ({label}): {primary_var} is unset and BENCH_DSN is {detected:?} ({ver})"
        );
        return None;
    }
    eprintln!("SKIPPED ({label}): neither {primary_var} nor BENCH_DSN is set");
    None
}

async fn connect_pg() -> Option<(Arc<DriverHandle>, String)> {
    let Ok(password) = std::env::var("PG_TEST_PASSWORD") else {
        eprintln!("SKIPPED (PostgreSQL): PG_TEST_PASSWORD is not set");
        return None;
    };
    if password.is_empty() {
        eprintln!("SKIPPED (PostgreSQL): PG_TEST_PASSWORD is empty");
        return None;
    }
    let env_or =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_string());
    let dbs: Vec<String> = match std::env::var("PG_TEST_DB") {
        Ok(d) => vec![d],
        Err(_) => vec!["blog".into(), "postgres".into()],
    };
    let modes: Vec<TlsMode> = match std::env::var("PG_TEST_TLS").as_deref() {
        Ok("require") => vec![TlsMode::Require],
        Ok("require-unverified") => vec![TlsMode::RequireUnverified],
        Ok("disabled") => vec![TlsMode::Disabled],
        _ => vec![TlsMode::RequireUnverified, TlsMode::Disabled],
    };
    let host = env_or("PG_TEST_HOST", "127.0.0.1");
    let port: u16 = env_or("PG_TEST_PORT", "5434")
        .parse()
        .expect("PG_TEST_PORT");
    let user = env_or("PG_TEST_USER", "blog");

    let mut last = String::new();
    for db in &dbs {
        for tls in &modes {
            let opts = ConnectOptions {
                allow_legacy_certs: false,
                program: None,
                host: host.clone(),
                port,
                user: user.clone(),
                password: password.clone(),
                database: Some(db.clone()),
                tls: *tls,
            };
            match PgDriver::connect(&tokio::runtime::Handle::current(), opts).await {
                Ok(pg) => {
                    let schema = pg
                        .catalog()
                        .unwrap()
                        .current_schema()
                        .await
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| "public".into());
                    return Some((
                        Arc::new(DriverHandle::from_driver(DbKind::Postgres, pg)),
                        schema,
                    ));
                }
                Err(e) => last = format!("db={db} tls={tls:?}: {}", e.message),
            }
        }
    }
    panic!("cannot connect to PostgreSQL test server: {last}");
}

fn new_edit(name: &str, type_sql: &str) -> EditColumn {
    EditColumn {
        origin: None,
        name: name.into(),
        type_sql: type_sql.into(),
        nullable: true,
        default_sql: None,
        comment: None,
        deleted: false,
    }
}

fn find_mut<'a>(rows: &'a mut [EditColumn], name: &str) -> &'a mut EditColumn {
    rows.iter_mut()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("missing column {name}"))
}

async fn run_mysql_family_suite(d: &DriverHandle, schema: &str, table: &str, ver: &str) {
    let caps = MysqlCaps::from_version(Some(ver));
    let flavor = caps.flavor;
    let label = match flavor {
        MysqlFlavor::MariaDb => "MariaDB",
        MysqlFlavor::Mysql => "MySQL",
    };
    let quote = |n: &str| d.quote_identifier(n);
    let qtable = format!("{}.{}", quote(schema), quote(table));
    exec_all(d, &[format!("DROP TABLE IF EXISTS {qtable}")]).await;

    let expr_default = match flavor {
        MysqlFlavor::MariaDb => "DEFAULT uuid()",
        MysqlFlavor::Mysql => "DEFAULT (uuid())",
    };
    let create_sql = format!(
        "CREATE TABLE {qtable} (
            id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
            str_col VARCHAR(50) NULL DEFAULT 'abc' COMMENT 'str comment',
            quote_str_col VARCHAR(50) NULL DEFAULT 'it''s fine',
            expr_col VARCHAR(36) NOT NULL {expr_default},
            ts_col DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
            upd_col DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
            num_col INT NOT NULL DEFAULT 0,
            old_col VARCHAR(40) NULL DEFAULT 'init' COMMENT 'old comment',
            drop_col TEXT NULL,
            swap_a INT NULL,
            swap_b VARCHAR(20) NULL,
            chain_a INT NULL,
            chain_b VARCHAR(15) NULL,
            move_me INT NULL
        )"
    );
    exec_all(d, &[create_sql]).await;

    let cat = d.catalog().expect("catalog");
    let st = cat.structure(schema, table, 500).await.expect("structure");

    // 1. Untouched no-op diff on freshly read structure (must produce NO statements).
    let untouched = alter_columns::from_original(Dialect::Mysql, flavor, &st.columns);
    let noop = alter_columns::plan(
        Dialect::Mysql,
        caps,
        schema,
        table,
        &st.columns,
        &untouched,
        &quote,
    )
    .expect("plan noop");
    assert!(
        noop.statements.is_empty(),
        "[{label}] expected no-op diff on untouched structure, got: {:?}",
        noop.statements
    );
    assert!(noop.unsupported.is_empty());
    assert!(noop.destructive.is_empty());

    // 2a. Round-trip rename/comment on string, expression (uuid()), CURRENT_TIMESTAMP,
    // and ON UPDATE columns. Pure renames on MySQL 8.0+ / MariaDB 10.5+ emit
    // `RENAME COLUMN` instead of re-emitting `DEFAULT (uuid())`.
    let mut e_rt = alter_columns::from_original(Dialect::Mysql, flavor, &st.columns);
    find_mut(&mut e_rt, "str_col").comment = Some("str comment 2".into());
    find_mut(&mut e_rt, "expr_col").name = "expr_col2".into();
    find_mut(&mut e_rt, "ts_col").name = "ts_col2".into();
    find_mut(&mut e_rt, "upd_col").name = "upd_col2".into();
    let p_rt = alter_columns::plan(
        Dialect::Mysql,
        caps,
        schema,
        table,
        &st.columns,
        &e_rt,
        &quote,
    )
    .expect("plan round-trip");
    println!("[{label}] round-trip SQL: {:?}", p_rt.statements);
    assert!(!p_rt.transactional);
    assert_eq!(p_rt.statements.len(), 1);
    assert!(p_rt.unsupported.is_empty(), "{:?}", p_rt.unsupported);
    if caps.rename_column {
        assert!(
            p_rt.statements[0].contains("RENAME COLUMN `expr_col` TO `expr_col2`"),
            "[{label}] expected RENAME COLUMN for expr_col: {:?}",
            p_rt.statements[0]
        );
    }
    exec_all(d, &p_rt.statements).await;

    let st_rt = cat
        .structure(schema, table, 500)
        .await
        .expect("structure rt");

    // 2b. Build comprehensive structural edits (including pure-renaming the
    // `DEFAULT (uuid())` column `expr_col2 -> expr_col3` in the same table-rebuilding
    // ALTER that adds `first_col FIRST`, which triggers MySQL 8.4 binlog error 1674
    // if `CHANGE COLUMN` re-emits `DEFAULT (uuid())`):
    // - rename expr_col2 -> expr_col3 (pure rename)
    // - rename + type + nullable + default + comment on old_col -> new_col
    // - drop drop_col
    // - rename swap: swap_a <-> swap_b
    // - rename chain: chain_a -> chain_b, chain_b -> chain_c
    // - move move_me AFTER new_col
    // - add at FIRST, AFTER move_me, and END
    let mut e = alter_columns::from_original(Dialect::Mysql, flavor, &st_rt.columns);
    find_mut(&mut e, "expr_col2").name = "expr_col3".into();

    {
        let c = find_mut(&mut e, "old_col");
        c.name = "new_col".into();
        c.type_sql = "varchar(80)".into();
        c.nullable = false;
        c.default_sql = Some("'updated'".into());
        c.comment = Some("new comment".into());
    }
    find_mut(&mut e, "drop_col").deleted = true;

    {
        let idx_a = e.iter().position(|c| c.name == "swap_a").unwrap();
        let idx_b = e.iter().position(|c| c.name == "swap_b").unwrap();
        e[idx_a].name = "swap_b".into();
        e[idx_b].name = "swap_a".into();
    }
    {
        let idx_a = e.iter().position(|c| c.name == "chain_a").unwrap();
        let idx_b = e.iter().position(|c| c.name == "chain_b").unwrap();
        e[idx_a].name = "chain_b".into();
        e[idx_b].name = "chain_c".into();
    }

    // Move move_me right after new_col (tests CHANGE old_col->new_col + MODIFY move_me AFTER new_col in one ALTER).
    let mv_idx = e.iter().position(|c| c.name == "move_me").unwrap();
    let mv = e.remove(mv_idx);
    let new_col_idx = e.iter().position(|c| c.name == "new_col").unwrap();
    e.insert(new_col_idx + 1, mv);

    // Add FIRST, AFTER move_me, and END.
    e.insert(0, new_edit("first_col", "tinyint(1)"));
    let mid_after = e.iter().position(|c| c.name == "move_me").unwrap() + 1;
    e.insert(mid_after, new_edit("mid_col", "varchar(32)"));
    e.push(new_edit("end_col", "bigint"));

    let p = alter_columns::plan(
        Dialect::Mysql,
        caps,
        schema,
        table,
        &st_rt.columns,
        &e,
        &quote,
    )
    .expect("plan edits");
    println!("[{label}] planned SQL: {:?}", p.statements);
    assert!(!p.transactional);
    assert_eq!(
        p.statements.len(),
        1,
        "MySQL/MariaDB should emit a single ALTER"
    );
    assert!(
        p.unsupported.is_empty(),
        "[{label}] unexpected unsupported: {:?}",
        p.unsupported
    );
    if caps.rename_column {
        assert!(
            p.statements[0].contains("RENAME COLUMN `expr_col2` TO `expr_col3`"),
            "[{label}] expected RENAME COLUMN for expr_col2 -> expr_col3: {:?}",
            p.statements[0]
        );
    }
    assert!(
        !p.statements[0].contains("`ts_col2`"),
        "untouched ts_col2 should not be modified"
    );
    assert!(
        !p.statements[0].contains("`upd_col2`"),
        "untouched upd_col2 should not be modified"
    );

    exec_all(d, &p.statements).await;

    // 3. Re-read structure and verify every resulting column.
    let st2 = cat
        .structure(schema, table, 500)
        .await
        .expect("structure after");
    let names: Vec<&str> = st2.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "first_col",
            "id",
            "str_col",
            "quote_str_col",
            "expr_col3",
            "ts_col2",
            "upd_col2",
            "num_col",
            "new_col",
            "move_me",
            "mid_col",
            "swap_b",
            "swap_a",
            "chain_b",
            "chain_c",
            "end_col",
        ]
    );

    let col = |n: &str| {
        st2.columns
            .iter()
            .find(|c| c.name == n)
            .unwrap_or_else(|| panic!("missing {n}"))
    };
    assert_eq!(col("str_col").comment.as_deref(), Some("str comment 2"));
    assert_eq!(col("new_col").type_name, "varchar(80)");
    assert!(!col("new_col").nullable);
    assert_eq!(col("new_col").comment.as_deref(), Some("new comment"));
    assert!(
        col("upd_col2")
            .extra
            .as_deref()
            .is_some_and(|ex| ex.to_ascii_lowercase().contains("on update")),
        "[{label}] expected ON UPDATE preserved in extra: {:?}",
        col("upd_col2").extra
    );
    assert!(col("swap_b").type_name.starts_with("int"));
    assert_eq!(col("swap_a").type_name, "varchar(20)");
    assert!(col("chain_b").type_name.starts_with("int"));
    assert_eq!(col("chain_c").type_name, "varchar(15)");

    // 4. Insert a row and confirm expr_col3 actually evaluates uuid() (36 chars, not literal "uuid()").
    exec_all(
        d,
        &[format!("INSERT INTO {qtable} (`new_col`) VALUES ('row1')")],
    )
    .await;
    let rows = query_rows(d, &format!("SELECT `expr_col3` FROM {qtable}")).await;
    let uuid_val = rows[0][0].as_deref().expect("expr_col3 non-null");
    assert_ne!(
        uuid_val, "uuid()",
        "[{label}] expr_col3 was turned into literal string 'uuid()'"
    );
    assert_eq!(
        uuid_val.len(),
        36,
        "[{label}] expected UUID length 36, got {uuid_val:?}"
    );

    // 5. Post-alter structure must also produce a no-op diff!
    let untouched2 = alter_columns::from_original(Dialect::Mysql, flavor, &st2.columns);
    let noop2 = alter_columns::plan(
        Dialect::Mysql,
        caps,
        schema,
        table,
        &st2.columns,
        &untouched2,
        &quote,
    )
    .unwrap();
    assert!(
        noop2.statements.is_empty(),
        "[{label}] post-alter no-op failed: {:?}",
        noop2.statements
    );

    // 6. Verify swap + move past anchored columns + ADD AFTER swapped column in one ALTER.
    let mut e3 = alter_columns::from_original(Dialect::Mysql, flavor, &st2.columns);
    // Move (swap_b, swap_a) to the end and swap their names back to (swap_a, swap_b),
    // and insert after_swap right after the swapped swap_b.
    let sb_idx = e3.iter().position(|c| c.name == "swap_b").unwrap();
    let mut sb = e3.remove(sb_idx);
    let sa_idx = e3.iter().position(|c| c.name == "swap_a").unwrap();
    let mut sa = e3.remove(sa_idx);
    sb.name = "swap_a".into();
    sa.name = "swap_b".into();
    e3.push(sb);
    e3.push(sa);
    let end_idx = e3.iter().position(|c| c.name == "end_col").unwrap();
    // Place after_swap after swap_b (before a final column or keep end_col last?
    // swap_a and swap_b are after end_col, so inserting after swap_a puts it before swap_b).
    let sa_new_idx = e3.iter().position(|c| c.name == "swap_a").unwrap();
    e3.insert(sa_new_idx + 1, new_edit("after_swap", "int"));
    let _ = end_idx;

    let p3 = alter_columns::plan(
        Dialect::Mysql,
        caps,
        schema,
        table,
        &st2.columns,
        &e3,
        &quote,
    )
    .expect("plan swap+move+add");
    println!("[{label}] swap+move+add SQL: {:?}", p3.statements);
    assert!(p3.unsupported.is_empty(), "{:?}", p3.unsupported);
    exec_all(d, &p3.statements).await;

    let st3 = cat
        .structure(schema, table, 500)
        .await
        .expect("structure 3");
    let tail: Vec<&str> = st3
        .columns
        .iter()
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(tail, vec!["swap_a", "after_swap", "swap_b"]);

    exec_all(d, &[format!("DROP TABLE IF EXISTS {qtable}")]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mysql_8_structure_editor_live() {
    let Some((d, schema, ver, _flavor)) = connect_mysql_flavor(MysqlFlavor::Mysql).await else {
        return;
    };
    println!("MySQL version: {ver}");
    run_mysql_family_suite(&d, &schema, "wb_test_se_mysql", &ver).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mariadb_11_structure_editor_live() {
    let Some((d, schema, ver, _flavor)) = connect_mysql_flavor(MysqlFlavor::MariaDb).await else {
        return;
    };
    println!("MariaDB version: {ver}");
    run_mysql_family_suite(&d, &schema, "wb_test_se_mariadb", &ver).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_17_structure_editor_live() {
    let Some((d, schema)) = connect_pg().await else {
        return;
    };
    let quote = |n: &str| d.quote_identifier(n);
    let table = "wb_test_se_pg";
    let qtable = format!("{}.{}", quote(&schema), quote(table));
    let udt_ns = "wb_test_se_ns";

    exec_all(
        &*d,
        &[
            format!("DROP TABLE IF EXISTS {qtable}"),
            format!("DROP SCHEMA IF EXISTS {} CASCADE", quote(udt_ns)),
            format!("DROP TYPE IF EXISTS {}.wb_se_mood", quote(&schema)),
            format!("DROP DOMAIN IF EXISTS {}.wb_se_posint", quote(&schema)),
            format!("CREATE SCHEMA {}", quote(udt_ns)),
            format!(
                "CREATE TYPE {}.wb_se_mood AS ENUM ('happy', 'sad')",
                quote(&schema)
            ),
            format!(
                "CREATE DOMAIN {}.wb_se_posint AS integer CHECK (VALUE > 0)",
                quote(&schema)
            ),
            format!(
                "CREATE TYPE {}.wb_se_status AS ENUM ('open', 'closed')",
                quote(udt_ns)
            ),
            format!(
                "CREATE TABLE {qtable} (
                    id integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                    str_col varchar(50) NULL DEFAULT 'abc',
                    expr_col text NULL DEFAULT md5('seed'),
                    ts_col timestamp without time zone NOT NULL DEFAULT CURRENT_TIMESTAMP,
                    num_col integer NOT NULL DEFAULT 0,
                    old_col varchar(40) NULL DEFAULT 'init',
                    drop_col text NULL,
                    swap_a integer NULL,
                    swap_b varchar(20) NULL
                )"
            ),
            format!("COMMENT ON COLUMN {qtable}.\"str_col\" IS 'str comment'"),
            format!("COMMENT ON COLUMN {qtable}.\"old_col\" IS 'old comment'"),
        ],
    )
    .await;

    let cat = d.catalog().expect("catalog");
    let st = cat.structure(&schema, table, 500).await.expect("structure");

    // 1. Untouched no-op diff on freshly read structure.
    let untouched =
        alter_columns::from_original(Dialect::Postgres, MysqlFlavor::Mysql, &st.columns);
    let noop = alter_columns::plan(
        Dialect::Postgres,
        MysqlFlavor::Mysql,
        &schema,
        table,
        &st.columns,
        &untouched,
        &quote,
    )
    .unwrap();
    assert!(noop.statements.is_empty(), "PG noop: {:?}", noop.statements);
    assert!(noop.unsupported.is_empty());
    assert!(noop.destructive.is_empty());

    // 2. Fetch enum & domain UDTs using column_types::pg_user_types_sql + format_pg_user_type.
    let udt_rows = query_rows(&*d, column_types::pg_user_types_sql()).await;
    let udts: Vec<String> = udt_rows
        .iter()
        .filter_map(|r| {
            let s = r.first()?.as_deref()?;
            let n = r.get(1)?.as_deref()?;
            Some(column_types::format_pg_user_type(s, n, &quote))
        })
        .collect();
    println!("[PG] UDTs from column_types: {udts:?}");
    let mood_ty = udts
        .iter()
        .find(|u| u.contains("wb_se_mood"))
        .expect("wb_se_mood in pg_user_types_sql")
        .clone();
    let domain_ty = udts
        .iter()
        .find(|u| u.contains("wb_se_posint"))
        .expect("wb_se_posint in pg_user_types_sql")
        .clone();
    let ns_enum_ty = udts
        .iter()
        .find(|u| u.contains("wb_se_status"))
        .expect("wb_se_status in pg_user_types_sql")
        .clone();
    assert_eq!(ns_enum_ty, format!("{udt_ns}.wb_se_status"));

    // 3. Plan edits: rename+type+nullable+default+comment, drop, rename swap, add UDT columns.
    let mut e = alter_columns::from_original(Dialect::Postgres, MysqlFlavor::Mysql, &st.columns);
    {
        let c = find_mut(&mut e, "old_col");
        c.name = "new_col".into();
        c.type_sql = "varchar(80)".into();
        c.nullable = false;
        c.default_sql = Some("'updated'".into());
        c.comment = Some("new comment".into());
    }
    find_mut(&mut e, "drop_col").deleted = true;
    {
        let idx_a = e.iter().position(|c| c.name == "swap_a").unwrap();
        let idx_b = e.iter().position(|c| c.name == "swap_b").unwrap();
        e[idx_a].name = "swap_b".into();
        e[idx_b].name = "swap_a".into();
    }
    e.push(new_edit("mood_col", &mood_ty));
    e.push(new_edit("pos_col", &domain_ty));
    e.push(new_edit("status_col", &ns_enum_ty));

    let p = alter_columns::plan(
        Dialect::Postgres,
        MysqlFlavor::Mysql,
        &schema,
        table,
        &st.columns,
        &e,
        &quote,
    )
    .expect("plan PG");
    assert!(p.transactional);
    assert!(p.unsupported.is_empty(), "{:?}", p.unsupported);
    println!("[PG] planned statements: {:?}", p.statements);

    // 4. Execute wrapped in BEGIN / COMMIT.
    let tx = TxSession::open(&d, "pg-live").await.expect("TxSession");
    tx.begin().await.expect("BEGIN");
    exec_all(&*tx.driver, &p.statements).await;
    tx.commit().await.expect("COMMIT");

    // 5. Re-read structure and assert results.
    let st2 = cat
        .structure(&schema, table, 500)
        .await
        .expect("structure after");
    let names: Vec<&str> = st2.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "id",
            "str_col",
            "expr_col",
            "ts_col",
            "num_col",
            "new_col",
            "swap_b",
            "swap_a",
            "mood_col",
            "pos_col",
            "status_col",
        ]
    );
    let col = |n: &str| {
        st2.columns
            .iter()
            .find(|c| c.name == n)
            .unwrap_or_else(|| panic!("missing {n}"))
    };
    assert_eq!(col("new_col").type_name, "character varying(80)");
    assert!(!col("new_col").nullable);
    assert_eq!(
        col("new_col").default.as_deref(),
        Some("'updated'::character varying")
    );
    assert_eq!(col("new_col").comment.as_deref(), Some("new comment"));
    assert_eq!(col("swap_b").type_name, "integer");
    assert_eq!(col("swap_a").type_name, "character varying(20)");
    assert_eq!(col("mood_col").type_name, "wb_se_mood");
    assert_eq!(col("pos_col").type_name, "wb_se_posint");
    assert_eq!(
        col("status_col").type_name,
        format!("{udt_ns}.wb_se_status")
    );

    // 6. Post-alter no-op diff.
    let untouched2 =
        alter_columns::from_original(Dialect::Postgres, MysqlFlavor::Mysql, &st2.columns);
    let noop2 = alter_columns::plan(
        Dialect::Postgres,
        MysqlFlavor::Mysql,
        &schema,
        table,
        &st2.columns,
        &untouched2,
        &quote,
    )
    .unwrap();
    assert!(
        noop2.statements.is_empty(),
        "PG post-alter no-op failed: {:?}",
        noop2.statements
    );

    exec_all(
        &*d,
        &[
            format!("DROP TABLE IF EXISTS {qtable}"),
            format!("DROP SCHEMA IF EXISTS {} CASCADE", quote(udt_ns)),
            format!("DROP TYPE IF EXISTS {}.wb_se_mood", quote(&schema)),
            format!("DROP DOMAIN IF EXISTS {}.wb_se_posint", quote(&schema)),
        ],
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn postgres_17_extension_and_user_types_live() {
    let Some((d, schema)) = connect_pg().await else {
        return;
    };
    let quote = |n: &str| d.quote_identifier(n);
    let table = "wb_test_se_ext_types";
    let qtable = format!("{}.{}", quote(&schema), quote(table));

    // Record which extensions already exist so cleanup only drops extensions this test created.
    let pre_exts: std::collections::HashSet<String> =
        query_rows(&*d, "SELECT extname::text FROM pg_extension")
            .await
            .into_iter()
            .filter_map(|r| r.into_iter().next().flatten())
            .collect();

    let exts = ["citext", "hstore", "pg_trgm", "btree_gist"];
    for ext in exts {
        exec_all(
            &*d,
            &[format!("CREATE EXTENSION IF NOT EXISTS {}", quote(ext))],
        )
        .await;
    }

    exec_all(
        &*d,
        &[
            format!("DROP TABLE IF EXISTS {qtable}"),
            format!("DROP TYPE IF EXISTS {}.wb_se_ext_enum", quote(&schema)),
            format!("DROP DOMAIN IF EXISTS {}.wb_se_ext_dom", quote(&schema)),
            format!("DROP TYPE IF EXISTS {}.wb_se_ext_comp", quote(&schema)),
            format!("DROP TYPE IF EXISTS {}.wb_se_ext_rng", quote(&schema)),
            format!(
                "CREATE TYPE {}.wb_se_ext_enum AS ENUM ('a', 'b')",
                quote(&schema)
            ),
            format!(
                "CREATE DOMAIN {}.wb_se_ext_dom AS text CHECK (char_length(VALUE) > 0)",
                quote(&schema)
            ),
            format!(
                "CREATE TYPE {}.wb_se_ext_comp AS (k text, v integer)",
                quote(&schema)
            ),
            format!(
                "CREATE TYPE {}.wb_se_ext_rng AS RANGE (SUBTYPE = int4)",
                quote(&schema)
            ),
            format!("CREATE TABLE {qtable} (id integer PRIMARY KEY)"),
        ],
    )
    .await;

    let rows = query_rows(&*d, column_types::pg_user_types_sql()).await;
    println!("[PG ext/udt] rows={rows:?}");

    // Ensure index-internal opclass storage types are excluded.
    let names: Vec<&str> = rows.iter().filter_map(|r| r.get(1)?.as_deref()).collect();
    for internal in ["gtrgm", "ghstore", "ltree_gist", "intbig_gkey"] {
        assert!(
            !names.contains(&internal),
            "unexpected internal type {internal} in {names:?}"
        );
    }
    assert!(
        !names.iter().any(|n| n.starts_with("gbtreekey")),
        "unexpected gbtreekey* type in {names:?}"
    );

    // Check every expected extension and user-defined type is returned with the right kind/ext.
    let expected = [
        ("citext", "b", Some("citext")),
        ("hstore", "b", Some("hstore")),
        ("wb_se_ext_enum", "e", None),
        ("wb_se_ext_dom", "d", None),
        ("wb_se_ext_comp", "c", None),
        ("wb_se_ext_rng", "r", None),
    ];
    for (i, (want_name, want_kind, want_ext)) in expected.iter().enumerate() {
        let hit = rows
            .iter()
            .find(|r| r.get(1).and_then(|c| c.as_deref()) == Some(*want_name))
            .unwrap_or_else(|| panic!("missing {want_name} in {rows:?}"));
        let sch = hit[0].as_deref().unwrap();
        let kind = hit[2].as_deref().unwrap();
        let ext = hit[3].as_deref();
        assert_eq!(kind, *want_kind, "{want_name} kind");
        assert_eq!(ext, *want_ext, "{want_name} ext");

        let ty_sql = column_types::format_pg_user_type(sch, want_name, &quote);
        let stmts = locus_core::query::add_column::statements(
            Dialect::Postgres,
            &schema,
            table,
            &locus_core::query::add_column::NewColumn {
                name: format!("col_{i}"),
                type_sql: ty_sql,
                nullable: true,
                default_sql: String::new(),
                comment: String::new(),
                position: locus_core::query::add_column::Position::End,
            },
            &quote,
        )
        .unwrap();
        exec_all(&*d, &stmts).await;
    }

    // Cleanup only what this test created.
    exec_all(
        &*d,
        &[
            format!("DROP TABLE IF EXISTS {qtable}"),
            format!("DROP TYPE IF EXISTS {}.wb_se_ext_enum", quote(&schema)),
            format!("DROP DOMAIN IF EXISTS {}.wb_se_ext_dom", quote(&schema)),
            format!("DROP TYPE IF EXISTS {}.wb_se_ext_comp", quote(&schema)),
            format!("DROP TYPE IF EXISTS {}.wb_se_ext_rng", quote(&schema)),
        ],
    )
    .await;
    for ext in exts.into_iter().rev() {
        if !pre_exts.contains(ext) {
            exec_all(&*d, &[format!("DROP EXTENSION IF EXISTS {}", quote(ext))]).await;
        }
    }
}

async fn connect_mssql(database: &str) -> Option<Arc<DriverHandle>> {
    let host = std::env::var("MSSQL_TEST_HOST").ok()?;
    let user = std::env::var("MSSQL_TEST_USER").ok()?;
    let password = std::env::var("MSSQL_TEST_PASSWORD").ok()?;
    let port = std::env::var("MSSQL_TEST_PORT").ok();
    // Any DSN will do for the fields a server connection has.
    let (mut c, _) = parse_dsn("mysql://u:p@h:1/d").expect("a DSN");
    c.kind = DbKind::SqlServer;
    c.host = host;
    c.port = port.and_then(|p| p.parse().ok()).unwrap_or(1433);
    c.user = user;
    c.database = Some(database.into());
    c.tls = Tls::Unverified;
    let rt = tokio::runtime::Handle::current();
    let d = DriverHandle::connect(&rt, &c, password, Default::default()).await;
    Some(Arc::new(d.expect("connect to SQL Server")))
}

/// Writes only its own table `dbo.[wb alter]]t]` in `tempdb`.
#[tokio::test]
async fn sql_server_defaults_and_comments() {
    let Some(d) = connect_mssql("tempdb").await else {
        eprintln!("skipped: MSSQL_TEST_* is not set");
        return;
    };
    const TABLE: &str = "wb alter]t";
    let drop = ["DROP TABLE IF EXISTS dbo.[wb alter]]t]".to_string()];
    exec_all(&*d, &drop).await;
    exec_all(
        &*d,
        &["CREATE TABLE dbo.[wb alter]]t] (id int NOT NULL, \
           [it's] int NOT NULL CONSTRAINT df_mine DEFAULT 1, plain varchar(10) NULL, \
           gone int NULL DEFAULT 5, twice AS (id * 2)); INSERT dbo.[wb alter]]t] (id) VALUES (1)"
            .to_string()],
    )
    .await;
    // Applies `edit` to what the server has now and returns the columns after it.
    let step = async |edit: &dyn Fn(&mut Vec<EditColumn>)| {
        let read = async || {
            let c = d.catalog().expect("a catalog");
            c.structure("dbo", TABLE, 100).await.unwrap().columns
        };
        let cols = read().await;
        let caps = MysqlCaps::from_version(None);
        let mut e = alter_columns::from_original(Dialect::SqlServer, caps.flavor, &cols);
        edit(&mut e);
        let quote = |n: &str| d.quote_identifier(n);
        let p =
            alter_columns::plan(Dialect::SqlServer, caps, "dbo", TABLE, &cols, &e, &quote).unwrap();
        assert!(p.unsupported.is_empty(), "{:?}", p.unsupported);
        exec_all(&*d, &p.statements).await;
        let after = read().await;
        // Nothing left to do: what was typed is what the server has.
        let mut again = alter_columns::from_original(Dialect::SqlServer, caps.flavor, &after);
        again.retain(|c| !c.deleted);
        assert!(alter_columns::diff(Dialect::SqlServer, caps.flavor, &after, &again).is_empty());
        after
    };
    let names = async || {
        query_rows(
            &*d,
            "SELECT name FROM sys.default_constraints WHERE parent_object_id = OBJECT_ID('dbo.[wb alter]]t]') ORDER BY name",
        )
        .await
        .into_iter()
        .map(|r| r[0].clone().unwrap_or_default())
        .collect::<Vec<_>>()
    };

    // Rename, new type and a kept default; a default and a comment where none was; a drop.
    let c = step(&|e| {
        e[1].name = "學生 [x]".into();
        e[1].type_sql = "bigint".into();
        e[1].nullable = true;
        e[2].default_sql = Some("'it''s'".into());
        e[2].comment = Some("註解 it's".into());
        e[3].deleted = true;
        e[4].comment = Some("computed".into());
    })
    .await;
    assert_eq!(c.len(), 4);
    assert_eq!(
        (c[1].name.as_str(), c[1].type_name.as_str()),
        ("學生 [x]", "bigint")
    );
    assert!(c[1].nullable);
    assert_eq!(c[1].default.as_deref(), Some("1"));
    assert!(
        names().await.contains(&"df_mine".to_string()),
        "keeps its name"
    );
    assert_eq!(c[2].default.as_deref(), Some("'it''s'"));
    assert_eq!(c[2].comment.as_deref(), Some("註解 it's"));
    assert_eq!(c[3].comment.as_deref(), Some("computed"));

    // Both changed, and a column added with both.
    let c = step(&|e| {
        e[1].default_sql = Some("7".into());
        e[1].nullable = false;
        e[2].comment = Some("other".into());
        let mut new = e[2].clone();
        new.origin = None;
        new.name = "added".into();
        e.push(new);
    })
    .await;
    assert_eq!(c[1].default.as_deref(), Some("7"));
    assert!(!c[1].nullable);
    assert!(names().await.contains(&"df_mine".to_string()));
    assert_eq!(c[2].comment.as_deref(), Some("other"));
    assert_eq!(c[4].name, "added");
    assert_eq!(c[4].comment.as_deref(), Some("other"));
    assert_eq!(c[4].default.as_deref(), Some("'it''s'"));

    // Only NOT NULL <-> NULL on a column with a default; both taken away elsewhere.
    let c = step(&|e| {
        e[1].nullable = true;
        e[2].default_sql = None;
        e[2].comment = None;
    })
    .await;
    assert!(c[1].nullable && c[1].default.as_deref() == Some("7"));
    assert_eq!((&c[2].default, &c[2].comment), (&None, &None));
    exec_all(&*d, &drop).await;
}
