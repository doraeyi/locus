//! Oracle scripts of program units: how they are sent and what a unit that is
//! stored with compile errors does to the run.
use super::*;
use crate::shell::ui_tests::{frame, in_window, locus, runtime, sqlite};
// `super::*` brings a `test` macro of its own.
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use locus_core::connection::db::{Driver, QueryHandle, channel, finished};
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::Env;
use parking_lot::Mutex;
use std::future::Future;
use std::pin::Pin;

type Sent = Arc<Mutex<Vec<String>>>;

/// Records what it is sent; a text with `nope` is stored with compile errors.
struct Fake(Sent);

struct NoCancel;
impl locus_core::connection::db::QueryControl for NoCancel {
    fn cancel(&self) {}
}

impl Driver for Fake {
    fn kind(&self) -> &'static str {
        "fake"
    }
    fn query(&self, sql: String, _: QueryOptions) -> QueryHandle {
        let bad = sql.contains("nope");
        let prints = sql.contains("PRINT");
        self.0.lock().push(sql);
        let (sink, h) = channel(4, Arc::new(NoCancel));
        if bad {
            let e = DbError::new(
                ErrorKind::Query,
                "ORA-24344: success with compilation error",
            );
            let _ = sink.blocking_send(QueryEvent::Finished(Outcome::Failed(e.with_code(24344))));
        } else {
            if prints {
                let _ = sink.blocking_send(QueryEvent::Notice {
                    text: "學生\nline 2".into(),
                    before: true,
                });
            }
            let _ = sink.blocking_send(QueryEvent::Affected { rows: 0 });
            let _ = sink.blocking_send(QueryEvent::Finished(Outcome::Done { rows: 0 }));
        }
        h
    }
    fn kill_session(&self, _: u64) -> QueryHandle {
        finished(Outcome::Done { rows: 0 })
    }
    fn session(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn Driver>, DbError>> + Send + '_>> {
        Box::pin(async { Ok(Box::new(Fake(self.0.clone())) as Box<dyn Driver>) })
    }
}

/// Runs `script` on a fake Oracle: what was sent, the phase, and whether each message is an error.
fn run(cx: &mut TestAppContext, script: &str) -> (Vec<String>, Phase, Vec<bool>) {
    let (sent, phase, messages) = run_on(cx, DbKind::Oracle, script);
    (sent, phase, messages.into_iter().map(|m| m.1).collect())
}

/// Runs `script` on a fake server: what was sent, the phase, and of each message the
/// statement it names and whether it is an error.
fn run_on(
    cx: &mut TestAppContext,
    kind: DbKind,
    script: &str,
) -> (Vec<String>, Phase, Vec<(String, bool)>) {
    let sent = Sent::default();
    let (h, view) = locus(
        cx,
        1300.,
        vec![sqlite("d1", "demo", Env::Dev)],
        &["d1"],
        Some("d1"),
    );
    let mut conn = sqlite("d1", "demo", Env::Dev);
    conn.kind = kind;
    let driver = DriverHandle::from_driver(kind, Fake(sent.clone()));
    let slot: Slot = Arc::new(tokio::sync::Mutex::new(Some(Arc::new(driver))));
    let stmts = split_statements(script)
        .into_iter()
        .map(|r| script[r].to_string())
        .collect();
    let tab = in_window(cx, h, |window, cx| {
        let tab = view.read(cx).active_tab(cx);
        tab.update(cx, |t, cx| {
            t.run_sql(
                script.to_string(),
                stmts,
                conn,
                Ok(String::new()),
                slot,
                Default::default(),
                runtime(),
                window,
                cx,
            )
        });
        tab
    });
    cx.run_until_parked();
    frame(cx, h);
    let (phase, errors) = cx.update(|cx| {
        let t = tab.read(cx);
        let errors = t
            .out
            .messages
            .iter()
            .map(|m| {
                let sql = m.sql.clone().unwrap_or_default();
                (sql, matches!(m.kind, MsgKind::Error(..)))
            })
            .collect();
        (t.status.read(cx).phase, errors)
    });
    let sent = sent.lock().clone();
    (sent, phase, errors)
}

#[gpui_kit::test]
fn a_script_of_units_runs_unit_by_unit_and_reports_the_invalid_one(cx: &mut TestAppContext) {
    let bad = "CREATE PROCEDURE a IS\nBEGIN nope; END;";
    let good = "CREATE PROCEDURE b IS\nBEGIN NULL; END;";
    let (sent, phase, errors) = run(cx, &format!("{bad}\n/\n{good}\n/\n"));
    assert_eq!(sent, [bad, good], "goes on after a compile error");
    assert_eq!(phase, Phase::Failed);
    assert_eq!(errors, [true, false]);
}

#[gpui_kit::test]
fn a_valid_script_of_units_succeeds(cx: &mut TestAppContext) {
    let (sent, phase, errors) = run(
        cx,
        "CREATE PACKAGE p AS\n PROCEDURE x;\nEND;\n/\nCREATE PACKAGE BODY p AS\n PROCEDURE x IS BEGIN NULL; END;\nEND;\n/\n",
    );
    assert_eq!(sent.len(), 2);
    assert_eq!((phase, errors), (Phase::Done, vec![false, false]));
}

#[gpui_kit::test]
fn anonymous_blocks_run_one_by_one(cx: &mut TestAppContext) {
    let a = "BEGIN\n x;\n y;\nEND;";
    let b = "DECLARE\n v NUMBER;\nBEGIN\n z;\nEND;";
    let (sent, phase, errors) = run(cx, &format!("{a}\n/\nSELECT 1 FROM DUAL;\n{b}\n/\n"));
    assert_eq!(sent, [a, "SELECT 1 FROM DUAL", b]);
    assert_eq!((phase, errors), (Phase::Done, vec![false; 3]));
}

#[gpui_kit::test]
fn plain_scripts_and_single_units_are_sent_whole(cx: &mut TestAppContext) {
    let (sent, phase, _) = run(cx, "DELETE FROM a; DELETE FROM b");
    assert_eq!(
        (sent, phase),
        (
            vec!["DELETE FROM a; DELETE FROM b".to_string()],
            Phase::Done
        )
    );
    let one = "CREATE PROCEDURE a IS\nBEGIN nope; END;\n/\n";
    let (sent, phase, errors) = run(cx, one);
    assert_eq!((sent, phase), (vec![one.to_string()], Phase::Failed));
    assert_eq!(errors, [true]);
}

#[gpui_kit::test]
fn a_sql_server_script_runs_batch_by_batch(cx: &mut TestAppContext) {
    let script =
        "SET DATEFIRST 1; DELETE a\nGO\nPRINT 1 PRINT 2\nGO 2\nSET LOCK_TIMEOUT 1\nDROP nope\n";
    let (sent, phase, messages) = run_on(cx, DbKind::SqlServer, script);
    assert_eq!(
        sent,
        [
            "SET DATEFIRST 1; DELETE a\n",
            "PRINT 1 PRINT 2\n",
            "PRINT 1 PRINT 2\n",
            "SET LOCK_TIMEOUT 1\nDROP nope\n"
        ]
    );
    assert_eq!(phase, Phase::Failed);
    let messages: Vec<_> = messages.iter().map(|(s, e)| (s.as_str(), *e)).collect();
    assert_eq!(
        messages,
        [
            ("DELETE a", false),
            ("PRINT 1 PRINT 2", false),
            ("PRINT 1 PRINT 2", false),
            ("SET LOCK_TIMEOUT 1", true)
        ]
    );
}

#[gpui_kit::test]
fn printed_text_shows_under_its_statement(cx: &mut TestAppContext) {
    let (h, view) = locus(
        cx,
        1300.,
        vec![sqlite("d1", "demo", Env::Dev)],
        &["d1"],
        Some("d1"),
    );
    let tab = cx.update(|cx| view.read(cx).active_tab(cx));
    in_window(cx, h, |window, cx| {
        tab.update(cx, |t, cx| {
            let driver = DriverHandle::from_driver(DbKind::Oracle, Fake(Sent::default()));
            t.run_sql(
                "PRINT 'x'".into(),
                vec!["PRINT 'x'".into()],
                sqlite("d1", "demo", Env::Dev),
                Ok(String::new()),
                Arc::new(tokio::sync::Mutex::new(Some(Arc::new(driver)))),
                Default::default(),
                runtime(),
                window,
                cx,
            )
        })
    });
    cx.run_until_parked();
    frame(cx, h);
    tab.read_with(cx, |t, _| {
        assert_eq!(t.out.notice_text(0).as_deref(), Some("學生\nline 2"));
    });
    // Drawn below the line of its statement, inside the same box.
    in_window(cx, h, |w, _| {
        let row = w.find(("msg", 0usize)).bounds();
        let text = w.find(("notice", 0usize)).bounds();
        assert!(text.top() > row.top() && text.bottom() <= row.bottom());
        assert!(text.left() >= row.left() && text.right() <= row.right());
    });
}

#[test]
fn printed_text_is_kept_per_statement_and_capped() {
    use crate::query::run_output::RunOutput;
    let msg = |index| Message {
        index,
        sql: None,
        kind: MsgKind::Rows(1),
        elapsed: Default::default(),
    };
    let mut o = RunOutput::default();
    o.push_notice("a".into(), true, false);
    // The result set of the first statement is open: "b" is its own, "c" is the next one's.
    o.push_notice("b".into(), false, true);
    o.push_notice("c".into(), true, true);
    o.messages.push(msg(0));
    o.messages.push(msg(1));
    o.push_notice("d".into(), false, false);
    // The run ended before this one's statement got a message.
    o.push_notice("e".into(), true, false);
    assert_eq!(o.notice_text(0).as_deref(), Some("a\nb"));
    assert_eq!(o.notice_text(1).as_deref(), Some("c\nd\ne"));
    let mut long = RunOutput::default();
    long.messages.push(msg(0));
    long.push_notice("學".repeat(20_000), false, false);
    let kept = long.notice_text(0).unwrap();
    assert!(kept.len() < 33_000 && kept.ends_with("學…"));
    // Messages shows the first 1,000, the rest can be copied; the memory has a limit too.
    for _ in 0..2000 {
        o.push_notice("x".into(), true, false);
    }
    assert_eq!((o.notices_hidden(), o.notices_dropped), (1005, 0));
    assert_eq!(o.notice_text(1).unwrap().lines().count(), 998);
    assert_eq!(o.all_notices().lines().count(), 2005);
    for _ in 0..1000 {
        long.push_notice("x".repeat(30_000), true, false);
    }
    assert!(long.notices_dropped > 400 && long.all_notices().len() < 17 << 20);
}

/// Runs `sql` in the active tab on a real server and waits for its end.
fn run_real(
    cx: &mut TestAppContext,
    h: AnyWindowHandle,
    tab: &Entity<QueryTab>,
    conn: &SavedConnection,
    slot: &Slot,
    rt: &tokio::runtime::Handle,
    password: &str,
    sql: &str,
) -> Phase {
    in_window(cx, h, |window, cx| {
        tab.update(cx, |t, cx| {
            t.run_sql(
                sql.to_string(),
                split_statements(sql)
                    .into_iter()
                    .map(|r| sql[r].to_string())
                    .collect(),
                conn.clone(),
                Ok(password.to_string()),
                slot.clone(),
                Default::default(),
                rt.clone(),
                window,
                cx,
            )
        })
    });
    wait_real(cx, h, tab)
}

/// Until the run ended or paused at the end of a page.
fn wait_real(cx: &mut TestAppContext, h: AnyWindowHandle, tab: &Entity<QueryTab>) -> Phase {
    let phase = |cx: &mut TestAppContext| cx.update(|cx| tab.read(cx).status.read(cx).phase);
    for _ in 0..1000 {
        cx.run_until_parked();
        if phase(cx) == Phase::Paused || !cx.update(|cx| tab.read(cx).busy(cx)) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    frame(cx, h);
    phase(cx)
}

/// An Auto-commit tab whose scripts bring their own `BEGIN`. `fails`: a statement the
/// server refuses.
fn own_transactions(
    cx: &mut TestAppContext,
    conn: SavedConnection,
    password: &str,
    table: &str,
    fails: &str,
) {
    let begin = match conn.kind {
        DbKind::SqlServer => "BEGIN TRANSACTION",
        _ => "BEGIN",
    };
    cx.executor().allow_parking();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let (h, view) = locus(cx, 1300., vec![conn.clone()], &["d1"], Some("d1"));
    let tab = cx.update(|cx| view.read(cx).active_tab(cx));
    let slot: Slot = Arc::new(tokio::sync::Mutex::new(None));
    let run = |cx: &mut TestAppContext, sql: &str| {
        let phase = run_real(cx, h, &tab, &conn, &slot, rt.handle(), password, sql);
        let state = cx.update(|cx| {
            let t = tab.read(cx);
            (t.tx.manual(), t.tx.open, t.txn.session.is_some())
        });
        (phase, state)
    };
    let auto = (false, false, false);
    let open = (true, true, true);
    assert_eq!(
        run(cx, &format!("CREATE TABLE {table} (a int)")),
        (Phase::Done, auto)
    );
    // A whole transaction: back to Auto-commit after it.
    let whole = format!("{begin}; INSERT INTO {table} VALUES (1); COMMIT");
    assert_eq!(run(cx, &whole), (Phase::Done, auto));
    // One statement at a time: BEGIN keeps its transaction for the next runs.
    assert_eq!(run(cx, begin), (Phase::Done, open));
    assert_eq!(
        run(cx, &format!("INSERT INTO {table} VALUES (2)")),
        (Phase::Done, open)
    );
    assert_eq!(run(cx, "ROLLBACK"), (Phase::Done, auto));
    // It fails in the middle: PostgreSQL's is rolled back, elsewhere the user decides.
    let bad = format!("{begin}; INSERT INTO {table} VALUES (3); {fails}; COMMIT");
    let pg = conn.kind == DbKind::Postgres;
    assert_eq!(run(cx, &bad), (Phase::Failed, if pg { auto } else { open }));
    if !pg {
        assert_eq!(run(cx, "ROLLBACK"), (Phase::Done, auto));
    }
    // The next query works, and sees only what was committed.
    assert_eq!(
        run(cx, &format!("SELECT a FROM {table}")),
        (Phase::Done, auto)
    );
    assert_eq!(cx.update(|cx| tab.read(cx).out.rows_total), 1);
    // SQL Server goes on after such an error: the COMMIT ran, the tab must not say otherwise.
    if conn.kind == DbKind::SqlServer {
        let on = format!("{begin}; DELETE FROM {table} WHERE a = 9; SELECT 1/0; COMMIT");
        assert_eq!(run(cx, &on).0, Phase::Failed);
        for _ in 0..500 {
            cx.run_until_parked();
            if !cx.update(|cx| tab.read(cx).tx.manual()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        cx.update(|cx| {
            let t = &tab.read(cx).tx;
            assert!(!t.manual() && t.ended.is_none());
        });
    }
    // A SELECT is left at its first page inside the transaction: Commit still commits.
    if pg {
        let insert = format!("{begin}; INSERT INTO {table} VALUES (4)");
        assert_eq!(run(cx, &insert), (Phase::Done, open));
        cx.update(|cx| tab.update(cx, |t, _| t.limit = Some(10)));
        let rows = "SELECT generate_series(1, 300000)";
        let phase = run_real(cx, h, &tab, &conn, &slot, rt.handle(), password, rows);
        assert_eq!(phase, Phase::Paused);
        tab.update(cx, |t, cx| t.cancel(cx));
        assert_eq!(wait_real(cx, h, &tab), Phase::Done);
        let commit = tab.update(cx, |t, cx| t.end_tx(true, cx));
        let done = std::rc::Rc::new(std::cell::RefCell::new(None));
        let d2 = done.clone();
        cx.spawn(async move |_| *d2.borrow_mut() = Some(commit.await))
            .detach();
        for _ in 0..500 {
            cx.run_until_parked();
            if done.borrow().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(*done.borrow(), Some(Ok(())));
        assert!(!cx.update(|cx| tab.read(cx).tx.manual()));
        let all = format!("SELECT a FROM {table}");
        run_real(cx, h, &tab, &conn, &slot, rt.handle(), password, &all);
        assert_eq!(cx.update(|cx| tab.read(cx).out.rows_total), 2);
    }
    let drop = format!("DROP TABLE {table}");
    let phase = run_real(cx, h, &tab, &conn, &slot, rt.handle(), password, &drop);
    assert_eq!(phase, Phase::Done);
}

#[gpui_kit::test]
fn a_script_with_its_own_transaction_on_sqlite(cx: &mut TestAppContext) {
    let file = std::env::temp_dir().join(format!("locus-own-tx-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&file);
    locus_core::connection::driver::create_sqlite_file(&file).unwrap();
    let mut conn = locus_core::connection::store::sqlite_connection(&file.display().to_string());
    conn.id = "d1".into();
    own_transactions(cx, conn, "", "t", "INSERT INTO no_such_table VALUES (1)");
    let _ = std::fs::remove_file(&file);
}

/// A server of `<prefix>_TEST_HOST` / `_PORT` / `_USER` / `_PASSWORD` / `_DB`; the test is
/// skipped without them.
fn own_transactions_on(cx: &mut TestAppContext, kind: DbKind, prefix: &str, fails: &str) {
    let env = |n: &str| std::env::var(format!("{prefix}_TEST_{n}")).ok();
    let (Some(host), Some(port), Some(password)) = (env("HOST"), env("PORT"), env("PASSWORD"))
    else {
        return;
    };
    let mut conn = sqlite("d1", "demo", Env::Dev);
    conn.kind = kind;
    conn.host = host;
    conn.port = port.parse().unwrap();
    conn.user = env("USER").unwrap_or_default();
    conn.database = env("DB");
    conn.tls = match kind {
        DbKind::SqlServer => locus_core::connection::store::Tls::Unverified,
        _ => locus_core::connection::store::Tls::Disabled,
    };
    let table = format!("locus_own_tx_{}", std::process::id());
    own_transactions(cx, conn, &password, &table, fails);
}

/// Here a failed statement aborts the transaction.
#[gpui_kit::test]
fn a_script_with_its_own_transaction_on_postgres(cx: &mut TestAppContext) {
    own_transactions_on(cx, DbKind::Postgres, "PG", "SELECT 1/0");
}

#[gpui_kit::test]
fn a_script_with_its_own_transaction_on_mysql(cx: &mut TestAppContext) {
    own_transactions_on(cx, DbKind::Mysql, "MYSQL", "SELECT * FROM no_such_table");
}

#[gpui_kit::test]
fn a_script_with_its_own_transaction_on_sql_server(cx: &mut TestAppContext) {
    own_transactions_on(
        cx,
        DbKind::SqlServer,
        "MSSQL",
        "SELECT * FROM no_such_table",
    );
}
