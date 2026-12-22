//! Oracle scripts of program units: how they are sent and what a unit that is
//! stored with compile errors does to the run.
use super::*;
use crate::shell::ui_tests::{frame, in_window, locus, runtime, sqlite};
// `super::*` brings a `test` macro of its own.
use core::prelude::v1::test;
use gpui_kit::TestAppContext;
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
        self.0.lock().push(sql);
        let (sink, h) = channel(4, Arc::new(NoCancel));
        if bad {
            let e = DbError::new(
                ErrorKind::Query,
                "ORA-24344: success with compilation error",
            );
            let _ = sink.blocking_send(QueryEvent::Finished(Outcome::Failed(e.with_code(24344))));
        } else {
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
    let sent = Sent::default();
    let (h, view) = locus(
        cx,
        1300.,
        vec![sqlite("d1", "demo", Env::Dev)],
        &["d1"],
        Some("d1"),
    );
    let mut conn = sqlite("d1", "demo", Env::Dev);
    conn.kind = DbKind::Oracle;
    let driver = DriverHandle::from_driver(DbKind::Oracle, Fake(sent.clone()));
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
            .map(|m| matches!(m.kind, MsgKind::Error(..)))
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
