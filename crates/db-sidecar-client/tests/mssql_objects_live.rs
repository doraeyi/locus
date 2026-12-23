//! SQL Server's object tree, stored code, structure and generated DDL through
//! the sidecar. Ignored by default and gated by the environment of `mssql_live.rs`:
//! `cargo test -p db-sidecar-client --test mssql_objects_live -- --ignored`
//!
//! WRITES, but only in a database of its own, `wb_objects_test`: it refuses to
//! run when that exists, and drops it at the end (also after a failure).
mod common;
use common::*;
use db_core::dictionary::Dialect;
use db_core::routine::{mssql_source, save_plan};
use db_core::{Catalog, ConnectOptions, DbObjectKind, Driver, Outcome, TlsMode};
use db_sidecar_client::SidecarDriver;

const DB: &str = "wb_objects_test";

const SETUP: &str = "CREATE SCHEMA [s x]
GO
CREATE TYPE dbo.Phone FROM varchar(20) NOT NULL
GO
CREATE TYPE dbo.Ids AS TABLE (id int NOT NULL PRIMARY KEY, note nvarchar(50) NULL DEFAULT N'?', CHECK (id > 0))
GO
CREATE SEQUENCE dbo.seq1 AS int START WITH 5 INCREMENT BY 2 MINVALUE 1 MAXVALUE 100 CYCLE CACHE 10
GO
CREATE TABLE dbo.parent (a int NOT NULL, b int NOT NULL, CONSTRAINT pk_parent PRIMARY KEY (b, a))
GO
CREATE TABLE [s x].[child]]1] (
  id bigint IDENTITY(10,5) NOT NULL CONSTRAINT pk_child PRIMARY KEY,
  pa int NULL, pb int NULL,
  name nvarchar(80) COLLATE Latin1_General_BIN NOT NULL CONSTRAINT df_name DEFAULT (N'it''s <b>&'),
  price decimal(10,2) NOT NULL DEFAULT 0,
  at datetime2(3) NULL DEFAULT sysdatetime(),
  body varchar(max) NULL, tel dbo.Phone,
  total AS (price * 2) PERSISTED,
  CONSTRAINT uq_child UNIQUE (name DESC, pa),
  CONSTRAINT ck_price CHECK (price >= 0),
  CONSTRAINT fk_parent FOREIGN KEY (pb, pa) REFERENCES dbo.parent (b, a) ON DELETE CASCADE)
GO
CREATE INDEX ix_part ON [s x].[child]]1] (pa DESC, pb) INCLUDE (price) WHERE pa IS NOT NULL
GO
EXEC sys.sp_addextendedproperty 'MS_Description', N'the 名稱', 'SCHEMA', 's x', 'TABLE', 'child]1', 'COLUMN', 'name'
GO
CREATE VIEW dbo.v1 AS SELECT a FROM dbo.parent
GO
CREATE SYNONYM dbo.syn1 FOR dbo.parent
GO
CREATE PROCEDURE [p[1]]] @id int, @out nvarchar(30) OUTPUT, @t dbo.Ids READONLY AS SELECT @id AS id
GO
CREATE FUNCTION dbo.f_scalar(@v decimal(9,3)) RETURNS decimal(9,3) AS BEGIN RETURN @v + 1; END
GO
CREATE FUNCTION dbo.f_table(@v int) RETURNS TABLE AS RETURN SELECT a FROM dbo.parent WHERE a = @v
GO
CREATE PROCEDURE dbo.secret WITH ENCRYPTION AS SELECT 1
GO
CREATE TRIGGER [s x].trg ON [s x].[child]]1] AFTER INSERT, UPDATE AS SET NOCOUNT ON
GO
CREATE ROLE wb_role";

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

async fn mssql(database: Option<&str>) -> SidecarDriver {
    let opts = ConnectOptions {
        allow_legacy_certs: false,
        program: None,
        host: env("MSSQL_TEST_HOST"),
        port: std::env::var("MSSQL_TEST_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(1433),
        user: env("MSSQL_TEST_USER"),
        password: env("MSSQL_TEST_PASSWORD"),
        database: database.map(Into::into),
        tls: TlsMode::RequireUnverified,
    };
    SidecarDriver::spawn_driver(
        &tokio::runtime::Handle::current(),
        sidecar_exe(),
        "mssql",
        opts,
    )
    .await
    .unwrap_or_else(|e| panic!("sidecar did not connect: {:?} {}", e.kind, e.message))
}

async fn run(d: &SidecarDriver, sql: &str) -> Result<(), String> {
    let (_, o) = drain(&mut d.query(sql.into(), opts())).await;
    match o {
        Outcome::Failed(e) => Err(e.message),
        _ => Ok(()),
    }
}

#[tokio::test]
#[ignore = "needs a live SQL Server (MSSQL_TEST_* environment); writes its own database"]
async fn mssql_objects_source_structure_and_ddl() {
    let admin = mssql(None).await;
    run(&admin, &format!("CREATE DATABASE {DB}"))
        .await
        .expect("a database of its own");
    let r = tokio::spawn(async {
        let d = mssql(Some(DB)).await;
        run(&d, SETUP).await.expect("setup");
        let c = d.catalog().unwrap();
        lists(c).await;
        structure(c).await;
        ddl_round_trip(&d).await;
        source(&d).await;
        go_counts(&d).await;
    })
    .await;
    run(
        &admin,
        &format!("ALTER DATABASE {DB} SET SINGLE_USER WITH ROLLBACK IMMEDIATE; DROP DATABASE {DB}"),
    )
    .await
    .expect("cleanup");
    if let Err(e) = r {
        std::panic::resume_unwind(e.into_panic());
    }
}

async fn lists(c: &dyn Catalog) {
    use DbObjectKind::*;
    let show = |v: Vec<db_core::ObjectEntry>| {
        v.into_iter()
            .map(|e| {
                format!(
                    "{}|{}|{}",
                    e.name,
                    e.parent.unwrap_or_default(),
                    e.detail.unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
    };
    for (schema, kind, want) in [
        ("dbo", Table, vec!["parent||"]),
        ("dbo", View, vec!["v1||"]),
        ("dbo", Sequence, vec!["seq1||"]),
        ("dbo", Procedure, vec!["p[1]||", "secret||"]),
        (
            "dbo",
            Function,
            vec!["f_scalar||decimal(9,3)", "f_table||table"],
        ),
        ("dbo", Type, vec!["Ids||table", "Phone||varchar(20)"]),
        ("dbo", Synonym, vec!["syn1||[dbo].[parent]"]),
        ("dbo", Index, vec!["pk_parent|parent|UNIQUE (b, a)"]),
        (
            "s x",
            Index,
            vec![
                "ix_part|child]1|(pa DESC, pb)",
                "pk_child|child]1|UNIQUE (id)",
                "uq_child|child]1|UNIQUE (name DESC, pa)",
            ],
        ),
        ("s x", Trigger, vec!["trg|child]1|AFTER INSERT OR UPDATE"]),
    ] {
        assert!(c.supported_kinds().contains(&kind));
        let got = show(c.list_objects(schema, kind, 100).await.unwrap());
        assert_eq!(got, want, "{schema} {kind:?}");
        // A full page is counted, and the count is of every match.
        let page = c.list_page(schema, kind, None, 1).await.unwrap();
        assert_eq!(page.total, Some(want.len() as u64), "{schema} {kind:?}");
    }
    let found = c.list_page("dbo", Procedure, Some("P[1"), 50).await;
    assert_eq!(
        show(found.unwrap().entries),
        ["p[1]||"],
        "`[` is no pattern"
    );
    let of_table = c.children("s x", "child]1", Trigger, 10).await.unwrap();
    assert_eq!(of_table.len(), 1);
    assert_eq!(c.children("s x", "x", Index, 10).await.unwrap().len(), 0);

    let params = |kind, name: &'static str| async move {
        let p = c.routine_params("dbo", kind, name, 50).await.unwrap();
        p.into_iter()
            .map(|p| {
                format!(
                    "{} {} {} {}",
                    p.position,
                    p.name.unwrap_or_default(),
                    p.mode.unwrap_or_default(),
                    p.type_name
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        params(Procedure, "p[1]").await,
        [
            "1 @id IN int",
            "2 @out OUT nvarchar(30)",
            "3 @t IN [dbo].[Ids]"
        ]
    );
    assert_eq!(
        params(Function, "f_scalar").await,
        ["0   decimal(9,3)", "1 @v IN decimal(9,3)"]
    );

    let who = c.principals(100).await.unwrap();
    assert!(who.iter().any(|p| p.kind == "user" && p.name == "dbo"));
    assert!(who.iter().any(|p| p.kind == "role" && p.name == "wb_role"));
    let info = c.server_info(100).await.unwrap();
    for group in ["server", "charset", "session variable", "storage"] {
        assert!(info.iter().any(|i| i.group == group), "{group}: {info:?}");
    }
    assert!(info.iter().any(|i| i.name == "database" && i.value == DB));
}

async fn structure(c: &dyn Catalog) {
    let s = c.structure("s x", "child]1", 500).await.unwrap();
    let col = |n: &str| s.columns.iter().find(|c| c.name == n).unwrap();
    assert_eq!(s.columns.len(), 9);
    assert!(col("id").auto_increment && col("id").primary_key && !col("id").nullable);
    assert_eq!(col("name").type_name, "nvarchar(80)");
    assert_eq!(col("name").default.as_deref(), Some("N'it''s <b>&'"));
    assert_eq!(col("name").comment.as_deref(), Some("the 名稱"));
    assert_eq!(col("price").type_name, "decimal(10,2)");
    assert_eq!(col("price").default.as_deref(), Some("0"));
    assert_eq!(col("at").type_name, "datetime2(3)");
    assert_eq!(col("body").type_name, "varchar(max)");
    assert_eq!(col("tel").type_name, "[dbo].[Phone]");
    assert_eq!(
        col("total").extra.as_deref(),
        Some("AS ([price]*(2)) PERSISTED")
    );
    assert_eq!(col("name").extra, None);
    let names: Vec<_> = s.indexes.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["pk_child", "ix_part", "uq_child"]);
    assert_eq!(s.indexes[1].columns, ["pa", "pb"]);
    assert!(s.indexes[0].primary && s.indexes[2].unique);
    let fk = &s.foreign_keys[0];
    assert_eq!(
        (&fk.columns[..], &fk.ref_columns[..]),
        (
            &["pb".to_string(), "pa".into()][..],
            &["b".to_string(), "a".into()][..]
        )
    );
    assert_eq!(
        (fk.on_delete.as_str(), fk.on_update.as_str()),
        ("CASCADE", "NO ACTION")
    );
    assert_eq!(s.checks[0].expression, "[price]>=(0)");
    assert_eq!(s.triggers[0].name, "trg");
    let p = c.structure("dbo", "parent", 500).await.unwrap();
    assert_eq!(p.referenced_by[0].table, "child]1");
    assert_eq!(
        c.structure("dbo", "v1", 500).await.unwrap().columns.len(),
        1
    );
}

/// The generated text makes the same object again, so its text is the same.
async fn ddl_round_trip(d: &SidecarDriver) {
    use DbObjectKind::*;
    let c = d.catalog().unwrap();
    for (schema, kind, name, drop) in [
        ("s x", Table, "child]1", "DROP TABLE [s x].[child]]1]"),
        ("dbo", Sequence, "seq1", "DROP SEQUENCE dbo.seq1"),
        ("dbo", Synonym, "syn1", "DROP SYNONYM dbo.syn1"),
        ("dbo", View, "v1", "DROP VIEW dbo.v1"),
        (
            "dbo",
            Type,
            "Ids",
            "DROP PROCEDURE [p[1]]]; DROP TYPE dbo.Ids",
        ),
    ] {
        let one = c.ddl(schema, kind, name).await.unwrap();
        run(d, drop).await.unwrap();
        run(d, &one).await.unwrap_or_else(|e| panic!("{e}\n{one}"));
        assert_eq!(c.ddl(schema, kind, name).await.unwrap(), one);
    }
    let phone = c.ddl("dbo", Type, "Phone").await.unwrap();
    assert_eq!(
        phone,
        "CREATE TYPE [dbo].[Phone] FROM varchar(20) NOT NULL;"
    );
    let e = c.ddl("dbo", Procedure, "secret").await.unwrap_err();
    assert!(e.message.contains("encrypted"), "{}", e.message);
}

/// `GO n` runs its batch n times.
async fn go_counts(d: &SidecarDriver) {
    let script = "CREATE TABLE dbo.gone (n int IDENTITY, k int)\nGO\n\
                  INSERT dbo.gone (k) VALUES (1);\nGO 5\nINSERT dbo.gone (k) VALUES (2)";
    run(d, script).await.unwrap();
    let check = "IF (SELECT COUNT(*) FROM dbo.gone WHERE k = 1) <> 5 \
                 OR (SELECT COUNT(*) FROM dbo.gone WHERE k = 2) <> 1 THROW 50001, 'wrong count', 1";
    run(d, check).await.unwrap();
    let e = run(d, "SELECT 1\nGO 10001").await.unwrap_err();
    assert!(e.contains("syntax"), "{e}");
}

/// Read, change and save the way the Source tab does.
async fn source(d: &SidecarDriver) {
    use DbObjectKind::*;
    let c = d.catalog().unwrap();
    let read = |kind, name: &'static str| async move {
        mssql_source(&c.ddl("dbo", kind, name).await.unwrap(), "dbo", name)
    };
    let save = |kind, name: &'static str, text: String| async move {
        let p = save_plan(Dialect::Mssql, false, "dbo", kind, name, &text);
        run(d, &p.statements[0]).await
    };
    let text = read(Function, "f_scalar").await;
    assert!(text.starts_with("ALTER FUNCTION dbo.f_scalar("), "{text}");
    let new = text.replace("@v + 1", "@v + 2");
    save(Function, "f_scalar", new.clone()).await.unwrap();
    // Reading what was saved gives the same text: nothing moves or piles up.
    assert_eq!(read(Function, "f_scalar").await.trim_end(), new.trim_end());

    // A broken version is refused with its line, and the old one stays.
    let bad = new.replace("BEGIN RETURN", "BEGIN\n\nSELEC");
    let e = save(Function, "f_scalar", bad).await.unwrap_err();
    assert!(e.contains("line 3"), "{e}");
    assert_eq!(read(Function, "f_scalar").await.trim_end(), new.trim_end());

    // The stored text still has the old name after a rename.
    run(d, "EXEC sp_rename 'dbo.f_table', 'f_new'; EXEC('CREATE FUNCTION dbo.f_table() RETURNS TABLE AS RETURN SELECT 7 AS seven')")
        .await
        .unwrap();
    let text = read(Function, "f_new").await;
    assert!(
        text.starts_with("ALTER FUNCTION [dbo].[f_new](@v int)"),
        "{text}"
    );
    save(Function, "f_new", text.replace("a = @v", "a > @v"))
        .await
        .unwrap();
    assert!(
        read(Function, "f_table").await.contains("seven"),
        "untouched"
    );
}
