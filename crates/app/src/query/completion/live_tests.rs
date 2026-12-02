use super::*;

#[::core::prelude::v1::test]
#[ignore = "needs the local MariaDB (BENCH_DSN)"]
fn mariadb_completion_still_lists_schemas_tables_and_columns() {
    let dsn = std::env::var("BENCH_DSN").expect("BENCH_DSN");
    let (conn, password) = locus_core::connection::store::parse_dsn(&dsn).expect("a mysql DSN");
    let db = conn.database.clone().expect("a database in the DSN");
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let driver = Arc::new(
            DriverHandle::connect(
                &tokio::runtime::Handle::current(),
                &conn,
                password,
                Default::default(),
            )
            .await
            .unwrap_or_else(|e| panic!("{:?}", e.kind)),
        );
        let me = SqlCompletions {
            cache: Arc::default(),
            target: Arc::default(),
        };
        let by_prefix = driver.catalog().unwrap().prefix_objects();
        assert!(!by_prefix, "MySQL reads whole schemas");
        let ask = |q: Option<&str>, prefix: &str, stmt: &str| Ask {
            qualifier: q.map(str::to_string),
            quoted: false,
            prefix: prefix.into(),
            stmt: stmt.into(),
            before: format!("{stmt}{prefix}"),
            fold: driver.ident_fold(),
            by_prefix,
        };
        // `db.` : the tables of the schema, found through the schema list in two rounds.
        let a = ask(Some(&db), "", "");
        let (_, needs) = me.answer("c", &a);
        let tables = settle(&me, "c", driver.clone(), &a, needs).await;
        assert!(!tables.is_empty(), "no tables listed after `{db}.`");
        // `alias.`: the columns of its table.
        let t = tables[0].label.clone();
        let stmt = format!("select * from {db}.{t} x where ");
        let a = ask(Some("x"), "", &stmt);
        let (_, needs) = me.answer("c", &a);
        let cols = settle(&me, "c", driver.clone(), &a, needs).await;
        assert!(!cols.is_empty(), "no columns for {t}");
        // Unqualified names and schemas after FROM.
        let a = ask(None, "", "select * from ");
        let (_, needs) = me.answer("c", &a);
        let all = settle(&me, "c", driver.clone(), &a, needs).await;
        assert!(
            all.iter()
                .any(|i| i.kind == Some(CompletionItemKind::MODULE))
        );
        println!(
            "tables={} columns={} unqualified={}",
            tables.len(),
            cols.len(),
            all.len()
        );
    });
}
