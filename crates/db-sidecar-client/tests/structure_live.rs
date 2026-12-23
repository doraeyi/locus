//! Table structure on Oracle through the sidecar. Ignored by default:
//! `cargo test -p db-sidecar-client --test structure_live -- --ignored`
//! READ ONLY: dictionary SELECT statements, each capped; picks one small table of the
//! connected user. Only with ORACLE_TEST_WRITE=1 it makes and drops its own,
//! `WB_TEST_STRUCT`. Same ORACLE_TEST_* environment as `oracle_live.rs`.
mod common;
use common::*;
use db_core::{ConnectOptions, DbObjectKind, Driver, Outcome, QueryEvent, TlsMode};
use db_sidecar_client::SidecarDriver;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

#[tokio::test]
#[ignore = "needs a live Oracle server (ORACLE_TEST_* environment)"]
async fn structure_of_a_user_table() {
    let options = ConnectOptions {
        allow_legacy_certs: false,
        program: None,
        host: env("ORACLE_TEST_HOST"),
        port: env("ORACLE_TEST_PORT").parse().expect("ORACLE_TEST_PORT"),
        user: env("ORACLE_TEST_USER"),
        password: env("ORACLE_TEST_PASSWORD"),
        database: Some(env("ORACLE_TEST_SERVICE")),
        tls: TlsMode::Disabled,
    };
    let d = SidecarDriver::spawn_driver(
        &tokio::runtime::Handle::current(),
        sidecar_exe(),
        "oracle",
        options,
    )
    .await
    .unwrap_or_else(|e| panic!("sidecar did not connect: {:?} {}", e.kind, e.message));
    let owner = std::env::var("ORACLE_TEST_OWNER")
        .unwrap_or_else(|_| env("ORACLE_TEST_USER").to_uppercase());
    let c = d.catalog().unwrap();
    let own = std::env::var("ORACLE_TEST_WRITE").is_ok_and(|v| v == "1");
    let t = if own {
        run(
            &d,
            "CREATE TABLE WB_TEST_STRUCT (A NUMBER PRIMARY KEY, B VARCHAR2(9) CHECK (B > 'a'))",
        )
        .await;
        "WB_TEST_STRUCT".to_string()
    } else {
        let tables = c
            .list_objects(&owner, DbObjectKind::Table, 5)
            .await
            .unwrap();
        tables.first().expect("no table in the schema").name.clone()
    };
    let s = c.structure(&owner, &t, 200).await;
    let ddl = c.ddl(&owner, DbObjectKind::Table, &t).await;
    if own {
        run(&d, "DROP TABLE WB_TEST_STRUCT PURGE").await;
    }
    let s = s.unwrap();
    assert!(!s.columns.is_empty(), "{t}");
    assert!(s.columns.iter().all(|c| !c.type_name.is_empty()));
    println!(
        "{t}: {} columns, {} indexes, {} fks, {} referenced by, {} checks, {} triggers",
        s.columns.len(),
        s.indexes.len(),
        s.foreign_keys.len(),
        s.referenced_by.len(),
        s.checks.len(),
        s.triggers.len()
    );
    assert!(ddl.is_ok(), "{ddl:?}");
    if own {
        assert_eq!((s.columns.len(), s.indexes.len()), (2, 1));
    }
}

async fn run(d: &SidecarDriver, sql: &str) {
    let mut h = d.query(sql.into(), opts());
    while let Some(ev) = h.next().await {
        if let QueryEvent::Finished(o) = ev {
            assert!(matches!(o, Outcome::Done { .. }), "{sql}: {o:?}");
        }
    }
}
