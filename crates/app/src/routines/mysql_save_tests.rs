use super::{Failed, Kept, dry_run, keep_trigger_order, read_original, save};
use crate::routines::{SourceRef, rows_of, run_text};
use locus_core::connection::db::{
    BatchBuilder, DbError, DbObjectKind, Driver, ErrorKind, Outcome, Param, QueryControl,
    QueryEvent, QueryHandle, QueryOptions, channel, finished,
};
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::DbKind;
use locus_core::query::types::{Dialect, routine};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

const OLD: &str = "CREATE DEFINER=`root`@`%` PROCEDURE `p`()\nBEGIN SELECT \"a\"; END";

fn proc_ref() -> SourceRef {
    SourceRef {
        conn_id: "m".into(),
        schema: "db".into(),
        kind: DbObjectKind::Procedure,
        name: "p".into(),
        dialect: Dialect::Mysql,
        mariadb: false,
    }
}

/// A server with the one procedure `db.p`.
#[derive(Default)]
struct Server {
    ddl: Option<String>,
    log: Vec<String>,
    /// Statements starting with these fail with (code, message).
    refuse: Vec<(&'static str, i64, &'static str)>,
    /// SHOW CREATE returns NULL as the text.
    hide_text: bool,
}

#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Server>>);

struct Noop;
impl QueryControl for Noop {
    fn cancel(&self) {}
}

fn failed(code: i64, msg: &str) -> QueryHandle {
    finished(Outcome::Failed(
        DbError::new(ErrorKind::Query, msg).with_code(code),
    ))
}

/// A finished result with these rows (all of the same width).
pub(in crate::routines) fn rows(rows: &[&[Option<&str>]]) -> QueryHandle {
    let (sink, handle) = channel(4, Arc::new(Noop));
    let width = rows.first().map_or(0, |r| r.len());
    let mut b = BatchBuilder::new(width);
    for row in rows {
        row.iter().for_each(|c| b.push(c.map(str::as_bytes)));
        b.end_row();
    }
    let batch = b.finish();
    let meta = (0..width)
        .map(|_| locus_core::connection::db::ColumnMeta {
            name: String::new(),
            type_name: String::new(),
            nullable: None,
            origin: None,
        })
        .collect::<Vec<_>>();
    block_on(async {
        let _ = sink.send(QueryEvent::Columns(meta)).await;
        let _ = sink.send(QueryEvent::Batch(batch)).await;
        let _ = sink
            .send(QueryEvent::Finished(Outcome::Done { rows: 0 }))
            .await;
    });
    handle
}

impl Driver for Fake {
    fn kind(&self) -> &'static str {
        "mysql"
    }
    fn quote_identifier(&self, name: &str) -> String {
        format!("`{name}`")
    }
    fn kill_session(&self, _: u64) -> QueryHandle {
        finished(Outcome::Done { rows: 0 })
    }
    fn query(&self, sql: String, _: QueryOptions) -> QueryHandle {
        let mut s = self.0.lock().unwrap();
        s.log.push(sql.clone());
        if let Some((_, code, msg)) = s.refuse.iter().find(|r| sql.starts_with(r.0)) {
            return failed(*code, msg);
        }
        if sql.starts_with("SHOW CREATE") {
            return match &s.ddl {
                None => failed(1305, "PROCEDURE p does not exist"),
                Some(d) => rows(&[&[
                    Some("p"),
                    Some("ANSI_QUOTES"),
                    (!s.hide_text).then_some(d.as_str()),
                    Some("utf8mb4"),
                    Some("utf8mb4_bin"),
                    Some("utf8mb4_bin"),
                ]]),
            };
        }
        if sql.starts_with("DROP") {
            s.ddl = None;
        } else if sql.contains(" IF NOT EXISTS ") {
            assert!(s.ddl.is_some(), "the check runs while the object exists");
        } else if sql.starts_with("CREATE") {
            if sql.contains("SELEC ") {
                return failed(1064, "You have an error in your SQL syntax");
            }
            s.ddl = Some(sql.replace("`db`.", ""));
        }
        finished(Outcome::Done { rows: 0 })
    }
    fn session(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn Driver>, DbError>> + Send + '_>> {
        Box::pin(async { Ok(Box::new(self.clone()) as Box<dyn Driver>) })
    }
}

fn block_on<F: Future>(f: F) -> F::Output {
    gpui_kit::block_on(f)
}

fn run(server: Server, text: &str) -> (Result<(), Failed>, Server) {
    let fake = Fake(Arc::new(Mutex::new(server)));
    let driver = DriverHandle::from_driver(DbKind::Mysql, fake.clone());
    let r = proc_ref();
    let mut plan = routine::save_plan(r.dialect, false, &r.schema, r.kind, &r.name, text);
    let (create, drop_sql) = (plan.statements.remove(1), plan.statements.remove(0));
    let res = block_on(save(&driver, &r, drop_sql, create));
    let server = std::mem::take(&mut *fake.0.lock().unwrap());
    (res, server)
}

fn old() -> Server {
    Server {
        ddl: Some(OLD.into()),
        ..Default::default()
    }
}

fn dropped(s: &Server) -> bool {
    s.log.iter().any(|q| q.starts_with("DROP"))
}

const GOOD: &str = "CREATE PROCEDURE `db`.`p`() BEGIN SELECT 2; END";
const BROKEN: &str = "CREATE PROCEDURE `db`.`p`() BEGIN SELEC 2; END";

#[test]
fn a_good_text_replaces_the_object_with_its_sql_mode() {
    let (res, s) = run(old(), GOOD);
    assert!(res.is_ok(), "{res:?}");
    assert!(s.ddl.unwrap().contains("SELECT 2"));
    let mode = s.log.iter().position(|q| q.contains("ANSI_QUOTES"));
    assert!(mode.is_some() && mode < s.log.iter().position(|q| q.starts_with("DROP")));
}

#[test]
fn a_rejected_text_brings_the_original_back() {
    let (res, s) = run(old(), BROKEN);
    let f = res.unwrap_err();
    assert_eq!((f.err.code, f.kept), (Some(1064), Kept::Restored));
    assert_eq!(s.ddl.as_deref(), Some(OLD));
}

#[test]
fn a_new_object_is_created_without_a_drop() {
    let (res, s) = run(Server::default(), GOOD);
    assert!(res.is_ok() && s.ddl.is_some() && !dropped(&s));
    let (res, s) = run(Server::default(), BROKEN);
    assert_eq!(res.unwrap_err().kept, Kept::Untouched);
    assert!(!dropped(&s));
}

#[test]
fn nothing_is_dropped_when_the_original_cannot_be_read_or_created() {
    let hidden = Server {
        hide_text: true,
        ..old()
    };
    let refused = Server {
        refuse: vec![("SHOW CREATE", 1142, "denied")],
        ..old()
    };
    for server in [hidden, refused] {
        let (res, s) = run(server, GOOD);
        assert_eq!(res.unwrap_err().kept, Kept::Unreadable);
        assert!(!dropped(&s) && s.ddl.is_some());
    }
    // The DEFINER is someone this login may not name.
    let definer = Server {
        refuse: vec![("CREATE DEFINER=`root`@`%`", 1227, "Access denied")],
        ..old()
    };
    let (res, s) = run(definer, GOOD);
    assert_eq!(res.unwrap_err().kept, Kept::NotRestorable);
    assert!(!dropped(&s));
}

#[test]
fn a_server_without_if_not_exists_still_saves() {
    let check = "CREATE DEFINER=`root`@`%` PROCEDURE IF NOT EXISTS";
    let server = Server {
        refuse: vec![(check, 1064, "error near 'IF NOT EXISTS `db`.`p`()'")],
        ..old()
    };
    let (res, s) = run(server, GOOD);
    assert!(res.is_ok() && s.ddl.unwrap().contains("SELECT 2"));
}

#[test]
fn a_refused_drop_changes_nothing_and_a_failed_restore_hands_the_text_over() {
    let server = Server {
        refuse: vec![("DROP", 1370, "denied")],
        ..old()
    };
    let (res, s) = run(server, GOOD);
    assert_eq!(res.unwrap_err().kept, Kept::Untouched);
    assert_eq!(s.ddl.as_deref(), Some(OLD));

    let server = Server {
        refuse: vec![(
            "CREATE DEFINER=`root`@`%` PROCEDURE `db`",
            1290,
            "read-only",
        )],
        ..old()
    };
    let (res, s) = run(server, BROKEN);
    let Kept::Lost { text, why } = res.unwrap_err().kept else {
        panic!("the original is gone")
    };
    assert!(s.ddl.is_none());
    assert_eq!(why, "read-only");
    assert!(text.contains("ANSI_QUOTES") && text.contains("PROCEDURE `db`.`p`()"));
}

#[test]
fn trigger_order_and_check_statement() {
    let t = "CREATE TRIGGER `d`.`t` BEFORE INSERT ON `for each row` /* for each row */ for each\nrow SET NEW.a = 1";
    assert_eq!(
        keep_trigger_order(t, Some("n`x")),
        "CREATE TRIGGER `d`.`t` BEFORE INSERT ON `for each row` /* for each row */ for each\nrow PRECEDES `n``x` SET NEW.a = 1"
    );
    assert_eq!(keep_trigger_order(t, None), t);
    let own = "CREATE TRIGGER t BEFORE INSERT ON x FOR EACH ROW FOLLOWS u SET NEW.a = 1";
    assert_eq!(keep_trigger_order(own, Some("n")), own);
    assert_eq!(
        dry_run(
            "CREATE DEFINER=`event`@`%` EVENT `d`.`e` ON SCHEDULE",
            DbObjectKind::Event
        )
        .unwrap(),
        "CREATE DEFINER=`event`@`%` EVENT IF NOT EXISTS `d`.`e` ON SCHEDULE"
    );
}

// ---- live --------------------------------------------------------------------

/// Against a real MySQL server: `RT_MYSQL_URL` of a login that may create
/// databases and users. Works in the database `rtsrc_save` and drops it.
#[test]
fn live_mysql_failed_saves_restore_the_original() {
    let Ok(url) = std::env::var("RT_MYSQL_URL") else {
        eprintln!("RT_MYSQL_URL is not set, skipped");
        return;
    };
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (conn, password) =
        locus_core::connection::store::parse_url(&url).expect("RT_MYSQL_URL is a server URL");
    let handle = rt.handle().clone();
    rt.block_on(async move {
        let d = DriverHandle::connect(&handle, &conn, password, Default::default())
            .await
            .expect("connects");
        let clean = [
            "DROP DATABASE IF EXISTS rtsrc_save",
            "DROP USER IF EXISTS 'rtsrc_dev'@'%'",
        ];
        for s in clean {
            run_text(&d, s.into()).await.unwrap();
        }
        // The assertions run in a task, so a failure still drops the objects.
        let d = Arc::new(d);
        let d2 = d.clone();
        let mut dev = conn.clone();
        dev.user = "rtsrc_dev".into();
        dev.database = Some("rtsrc_save".into());
        let local = tokio::task::LocalSet::new();
        let h = handle.clone();
        let res = local
            .run_until(async move {
                tokio::task::spawn_local(async move { live(&d2, &h, dev).await }).await
            })
            .await;
        for s in clean {
            run_text(&*d, s.into()).await.unwrap();
        }
        if let Err(e) = res {
            std::panic::resume_unwind(e.into_panic());
        }
    });
}

async fn show(d: &DriverHandle, r: &SourceRef) -> Vec<Option<String>> {
    let what = format!("{:?}", r.kind).to_uppercase();
    let sql = format!("SHOW CREATE {what} `{}`.`{}`", r.schema, r.name);
    let mut rows = rows_of(d.query(sql, QueryOptions::default()))
        .await
        .unwrap();
    let mut row = rows.remove(0);
    if r.kind == DbObjectKind::Trigger {
        row.pop(); // Created
    }
    row
}

async fn try_save(d: &DriverHandle, r: &SourceRef, text: &str) -> Result<(), Failed> {
    let mut plan = routine::save_plan(r.dialect, false, &r.schema, r.kind, &r.name, text);
    let (create, drop_sql) = (plan.statements.remove(1), plan.statements.remove(0));
    save(d, r, drop_sql, create).await
}

async fn live(
    d: &DriverHandle,
    rt: &tokio::runtime::Handle,
    mut dev: locus_core::connection::store::SavedConnection,
) {
    let db = "rtsrc_save";
    let s = d.session().await.unwrap();
    for sql in [
        "CREATE DATABASE rtsrc_save",
        "USE rtsrc_save",
        "CREATE TABLE t (a INT, log VARCHAR(50) DEFAULT '')",
        "SET SESSION sql_mode = 'ANSI_QUOTES,PIPES_AS_CONCAT', collation_connection = 'utf8mb4_bin', time_zone = '+08:00'",
        "CREATE PROCEDURE p(IN x INT) COMMENT 'keep' SQL SECURITY INVOKER BEGIN SELECT \"a\", '它''s' || 'x' FROM \"t\"; SELECT 2; END",
        "CREATE FUNCTION f() RETURNS INT DETERMINISTIC RETURN 1",
        "CREATE TRIGGER t1 BEFORE INSERT ON t FOR EACH ROW SET NEW.log = NEW.log || '1'",
        "CREATE TRIGGER t2 BEFORE INSERT ON t FOR EACH ROW SET NEW.log = NEW.log || '2'",
        "CREATE EVENT e ON SCHEDULE EVERY 1 DAY STARTS '2035-01-01 08:00:00' DISABLE DO SELECT 1",
        "CREATE USER 'rtsrc_dev'@'%' IDENTIFIED BY 'Rtsrc-dev-1'",
        "GRANT ALL ON rtsrc_save.* TO 'rtsrc_dev'@'%'",
        "GRANT SHOW_ROUTINE ON *.* TO 'rtsrc_dev'@'%'",
    ] {
        run_text(&*s, sql.into())
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    let cases = [
        (
            DbObjectKind::Procedure,
            "p",
            "SELECT 2",
            "SELEC 2",
            "SELECT 3",
        ),
        (
            DbObjectKind::Function,
            "f",
            "RETURN 1",
            "SELEC 1",
            "RETURN 2",
        ),
        (DbObjectKind::Trigger, "t1", "'1'", "'1' 'x' +", "'one'"),
        (DbObjectKind::Event, "e", "SELECT 1", "SELEC 1", "SELECT 4"),
    ];
    let refs = |kind, name: &str| SourceRef {
        schema: db.into(),
        kind,
        name: name.into(),
        ..proc_ref()
    };
    for (kind, name, from, bad, good) in cases {
        let r = refs(kind, name);
        let before = show(d, &r).await;
        let text = read_original(d, &r).await.unwrap().unwrap().ddl;
        assert!(text.contains(from), "{text}");

        let f = try_save(d, &r, &text.replace(from, bad)).await.unwrap_err();
        assert_eq!((f.err.code, f.kept), (Some(1064), Kept::Restored), "{name}");
        assert_eq!(show(d, &r).await, before, "{name}: restored as it was");

        // CREATE goes through, a second statement fails.
        let f = try_save(d, &r, &format!("{};\nSELEC 1", text.replace(from, good))).await;
        if let Err(f) = f {
            assert_ne!(f.kept, Kept::Untouched, "{name}");
        }
        assert_eq!(
            show(d, &r).await,
            before,
            "{name}: restored after a half-run text"
        );

        try_save(d, &r, &text.replace(from, good)).await.unwrap();
        let after = show(d, &r).await;
        assert!(
            after.iter().flatten().any(|c| c.contains(good)),
            "{after:?}"
        );
        assert_eq!(after[1], before[1], "{name}: sql_mode is kept");
    }
    // Trigger order survived the failed and the good save.
    run_text(d, "INSERT INTO rtsrc_save.t (a) VALUES (1)".into())
        .await
        .unwrap();
    let rows = rows_of(d.execute(
        "SELECT log FROM rtsrc_save.t WHERE a = ?".into(),
        vec![Param::Text("1".into())],
        QueryOptions::default(),
    ))
    .await
    .unwrap();
    assert_eq!(rows[0][0].as_deref(), Some("one2"));

    // A login that may drop the routine but not create it for its DEFINER.
    dev.id = "rtsrc-dev".into();
    let dev = DriverHandle::connect(rt, &dev, "Rtsrc-dev-1".into(), Default::default())
        .await
        .expect("the limited login connects");
    let r = refs(DbObjectKind::Procedure, "p");
    let before = show(d, &r).await;
    let f = try_save(&dev, &r, GOOD.replace("`db`", "`rtsrc_save`").as_str())
        .await
        .unwrap_err();
    assert_eq!(f.kept, Kept::NotRestorable, "{:?}", f.err);
    assert_eq!(show(d, &r).await, before);
}
