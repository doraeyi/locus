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
