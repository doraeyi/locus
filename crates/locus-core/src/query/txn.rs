//! Transaction control of one query tab: Auto-commit (every statement on the
//! shared pool driver commits on its own) or Manual (the tab owns a pinned
//! session, the first writing statement sends `START TRANSACTION`, and the
//! user ends it with Commit / Rollback).
//!
//! [`TxState`] is the pure state machine the tab header, the pill and the
//! close / switch prompts read. [`TxSession`] is the pinned connection.
//!
//! What each engine does when something goes wrong inside a transaction
//! (the pill says it; nothing ends silently):
//!
//! | Event | MySQL / MariaDB | PostgreSQL | SQLite | Oracle |
//! |---|---|---|---|---|
//! | Cancel (KILL QUERY / cancel request / interrupt / break) | statement undone, transaction open | SELECT: only that statement stops (the driver keeps a savepoint); else transaction aborted, only Rollback works | an interrupted INSERT / UPDATE / DELETE rolls the whole transaction back | statement undone (ORA-01013), transaction open |
//! | Statement error | statement undone (deadlock 1213: whole transaction rolled back) | transaction aborted | statement undone | statement undone |
//! | DDL | commits the transaction (implicit commit) | transactional | transactional | commits the transaction |
//! | Lost connection | server rolls back | server rolls back | (file: rolled back) | server rolls back |

use crate::connection::driver::DriverHandle;
use crate::connection::engine;
use crate::connection::store::DbKind;
use db_core::classify::{Classified, StatementKind};
use db_core::{DbError, Driver, ErrorKind, Outcome, QueryEvent, QueryOptions};
use std::sync::Arc;
use std::time::{Duration, Instant};

const LOG: locus_log::Logger = locus_log::scoped!("txn");

/// The text that opens a transaction. SQL Server has its own; the other engines take
/// `START TRANSACTION` (SQLite maps it to `BEGIN`, the Oracle sidecar to a `*sql.Tx`).
pub fn begin_sql(engine: DbKind) -> &'static str {
    match engine {
        DbKind::SqlServer => "BEGIN TRANSACTION",
        _ => "START TRANSACTION",
    }
}

/// Marks a point inside the open transaction. `name` is a plain identifier of ours.
pub fn savepoint_sql(engine: DbKind, name: &str) -> String {
    match engine {
        DbKind::SqlServer => format!("SAVE TRANSACTION {name}"),
        _ => format!("SAVEPOINT {name}"),
    }
}

/// Undoes everything after [`savepoint_sql`]; the transaction stays open.
pub fn rollback_to_sql(engine: DbKind, name: &str) -> String {
    match engine {
        DbKind::SqlServer => format!("ROLLBACK TRANSACTION {name}"),
        _ => format!("ROLLBACK TO SAVEPOINT {name}"),
    }
}

pub const COMMIT: &str = "COMMIT";
pub const ROLLBACK: &str = "ROLLBACK";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TxMode {
    #[default]
    Auto,
    Manual,
}

pub fn engine_of(d: &DriverHandle) -> DbKind {
    d.engine_kind()
}

/// Why the last transaction ended without the user's Commit / Rollback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// A DDL statement committed it (MySQL / Oracle).
    ImplicitCommit,
    /// The server rolled it back (deadlock, interrupted SQLite write).
    ServerRollback,
    /// The connection dropped; the server rolled it back.
    Lost,
    /// A COMMIT / ROLLBACK typed in the editor.
    Typed,
}

#[derive(Clone, Debug, Default)]
pub struct TxState {
    pub mode: TxMode,
    /// A transaction is open on the pinned session.
    pub open: bool,
    /// Statements run since it opened.
    pub statements: u32,
    /// PostgreSQL after an error: only Rollback works.
    pub aborted: bool,
    /// How the previous transaction ended, when not by Commit / Rollback.
    pub ended: Option<Ended>,
    pub last_activity: Option<Instant>,
    warned: bool,
    /// Auto-commit tab whose script has a `BEGIN` of its own: Manual until that
    /// transaction ends ([`TxState::adopt`], [`TxState::settle`]).
    pub adopted: bool,
}

/// What a lost connection, cancel or failure did, for the message the tab shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    None,
    /// Statement undone, transaction still open.
    StatementUndone,
    /// Transaction still open, but only Rollback works (PostgreSQL).
    Aborted,
    /// The server rolled the transaction back.
    RolledBack,
    /// The connection was lost; the server rolled back.
    Lost,
}

impl TxState {
    pub fn manual(&self) -> bool {
        self.mode == TxMode::Manual
    }

    /// An Auto-commit tab is about to run `stmts`. A `BEGIN` among them needs a connection
    /// of the tab's own, as Manual mode has: on the shared pool the statements of the next
    /// run could go to another connection, and another tab could get into the transaction.
    pub fn adopt(&mut self, stmts: &[Classified]) {
        let begins = stmts.iter().any(|c| {
            c.kind == StatementKind::Transaction && matches!(c.keyword.as_str(), "BEGIN" | "START")
        });
        if self.mode == TxMode::Auto && begins {
            *self = TxState {
                mode: TxMode::Manual,
                adopted: true,
                ..TxState::default()
            };
        }
    }

    /// The transaction of an adopted script has ended: back to Auto-commit.
    /// `true`: the pinned session is no longer needed.
    pub fn settle(&mut self) -> bool {
        if !self.adopted || self.open {
            return false;
        }
        *self = TxState::default();
        true
    }

    /// Manual as the user sees it: a script that brings its own transaction shows
    /// nothing unless it leaves the transaction open.
    pub fn shows_manual(&self) -> bool {
        self.manual() && (self.open || !self.adopted)
    }

    /// Closing the tab, switching its connection or quitting must ask.
    pub fn needs_prompt(&self) -> bool {
        self.manual() && self.open
    }

    /// Switching mode: Auto → Manual is free; Manual → Auto needs the
    /// transaction ended first (the caller asks).
    pub fn set_mode(&mut self, mode: TxMode) -> bool {
        if self.mode == mode {
            return true;
        }
        if self.open {
            return false;
        }
        *self = TxState {
            mode,
            ..TxState::default()
        };
        true
    }

    /// Before a run in Manual mode: does `START TRANSACTION` go first? Only
    /// a statement that is not a plain SELECT starts one.
    pub fn needs_begin(&self, stmts: &[Classified]) -> bool {
        self.manual()
            && !self.adopted
            && !self.open
            && stmts
                .iter()
                .any(|c| !matches!(c.kind, StatementKind::Select | StatementKind::Transaction))
    }

    pub fn began(&mut self, now: Instant) {
        self.open = true;
        self.statements = 0;
        self.aborted = false;
        self.ended = None;
        self.touch(now);
    }

    fn touch(&mut self, now: Instant) {
        self.last_activity = Some(now);
        self.warned = false;
    }

    /// One statement of a run finished without error.
    pub fn statement_done(&mut self, engine: DbKind, c: &Classified, now: Instant) {
        if !self.manual() {
            return;
        }
        self.touch(now);
        if c.kind == StatementKind::Transaction {
            match c.keyword.as_str() {
                "COMMIT" | "ROLLBACK" | "ABORT" | "END" => {
                    if self.open {
                        self.end(Some(Ended::Typed));
                    }
                }
                "START" | "BEGIN" if !self.open => self.began(now),
                _ => {}
            }
            return;
        }
        if !self.open {
            return;
        }
        self.statements += 1;
        if engine::spec(engine).implicitly_commits(c) {
            self.end(Some(Ended::ImplicitCommit));
        }
    }

    /// A grid Apply of `n` statements joined the open transaction.
    pub fn applied(&mut self, n: u32, now: Instant) {
        if self.open {
            self.statements += n;
            self.touch(now);
        }
    }

    /// The statement failed with `e` inside the transaction.
    pub fn statement_failed(&mut self, engine: DbKind, e: &DbError, now: Instant) -> Effect {
        if !self.manual() {
            return Effect::None;
        }
        self.touch(now);
        if e.kind == ErrorKind::Connect {
            return self.lost();
        }
        if !self.open {
            return Effect::None;
        }
        match engine {
            DbKind::Postgres => {
                self.aborted = true;
                Effect::Aborted
            }
            DbKind::Mysql if e.code == Some(1213) => {
                self.end(Some(Ended::ServerRollback));
                Effect::RolledBack
            }
            // Deadlock victim: SQL Server rolled the transaction back.
            DbKind::SqlServer if e.code == Some(1205) => {
                self.end(Some(Ended::ServerRollback));
                Effect::RolledBack
            }
            _ => Effect::StatementUndone,
        }
    }

    /// The user cancelled `c` while it ran inside the transaction.
    pub fn statement_cancelled(
        &mut self,
        engine: DbKind,
        c: Option<&Classified>,
        now: Instant,
    ) -> Effect {
        if !self.manual() || !self.open {
            return Effect::None;
        }
        self.touch(now);
        match engine {
            // The driver goes back to the savepoint it set before the SELECT.
            DbKind::Postgres
                if !self.aborted && c.is_some_and(|c| c.kind == StatementKind::Select) =>
            {
                Effect::StatementUndone
            }
            DbKind::Postgres => {
                self.aborted = true;
                Effect::Aborted
            }
            DbKind::Sqlite
                if c.is_some_and(|c| {
                    matches!(
                        c.kind,
                        StatementKind::Insert | StatementKind::Update | StatementKind::Delete
                    )
                }) =>
            {
                self.end(Some(Ended::ServerRollback));
                Effect::RolledBack
            }
            _ => Effect::StatementUndone,
        }
    }

    /// The pinned connection is gone: the server rolled back.
    pub fn lost(&mut self) -> Effect {
        if self.open {
            self.end(Some(Ended::Lost));
            Effect::Lost
        } else {
            Effect::None
        }
    }

    /// The server ended the transaction on its own (found after the fact,
    /// e.g. SQL Server's `@@TRANCOUNT` is 0 after a cancel).
    pub fn server_rolled_back(&mut self) -> Effect {
        if self.open {
            self.end(Some(Ended::ServerRollback));
            Effect::RolledBack
        } else {
            Effect::None
        }
    }

    pub fn committed(&mut self) {
        self.end(None);
    }

    pub fn rolled_back(&mut self) {
        self.end(None);
    }

    fn end(&mut self, why: Option<Ended>) {
        self.open = false;
        self.aborted = false;
        self.statements = 0;
        self.ended = why;
        self.warned = false;
    }

    /// True once per idle stretch, when the open transaction has had no
    /// statement for `limit` (0 = never warn).
    pub fn idle_warning_due(&mut self, now: Instant, limit: Duration) -> bool {
        if limit.is_zero() || !self.open || self.warned {
            return false;
        }
        let due = self
            .last_activity
            .is_some_and(|t| now.duration_since(t) >= limit);
        if due {
            self.warned = true;
        }
        due
    }
}

/// Classifies `sql` statement by statement and, for the end of a
/// transaction, tells `ROLLBACK TO ...` and `COMMIT AND CHAIN` apart from
/// `ROLLBACK` and `COMMIT`: they leave one open.
pub fn classify(sql: &str) -> Vec<Classified> {
    db_core::sql::split_statements(sql)
        .into_iter()
        .map(|r| {
            let text = &sql[r];
            let mut c = db_core::classify::classify(text);
            if c.kind == StatementKind::Transaction
                && matches!(c.keyword.as_str(), "COMMIT" | "ROLLBACK" | "END" | "ABORT")
                && db_core::classify::tx_step(text).is_none()
            {
                c.keyword.push_str(" (stays open)");
            }
            c
        })
        .collect()
}

/// The tab's pinned connection for Manual mode.
#[derive(Clone)]
pub struct TxSession {
    pub driver: Arc<dyn Driver>,
    pub engine: DbKind,
    pub conn_id: String,
}

impl TxSession {
    pub async fn open(d: &DriverHandle, conn_id: &str) -> Result<TxSession, DbError> {
        match d.session().await {
            Ok(s) => {
                let engine = engine_of(d);
                locus_log::debug!(LOG => "txn session opened conn={} engine={:?}", conn_id, engine);
                Ok(TxSession {
                    driver: Arc::from(s),
                    engine,
                    conn_id: conn_id.to_string(),
                })
            }
            Err(e) => {
                locus_log::warn!(
                    LOG => "txn session open failed conn={} kind={:?} code={:?}",
                    conn_id,
                    e.kind,
                    e.code
                );
                Err(e)
            }
        }
    }

    pub async fn begin(&self) -> Result<(), DbError> {
        match control(&*self.driver, begin_sql(self.engine)).await {
            Ok(()) => {
                locus_log::info!(LOG => "txn begin conn={} engine={:?}", self.conn_id, self.engine);
                Ok(())
            }
            Err(e) => {
                locus_log::warn!(
                    LOG => "txn begin failed conn={} engine={:?} kind={:?} code={:?}",
                    self.conn_id,
                    self.engine,
                    e.kind,
                    e.code
                );
                Err(e)
            }
        }
    }

    /// SQL Server only: whether the session still has a transaction open
    /// (`@@TRANCOUNT > 0`). A cancel or an error can end it on the server
    /// (`XACT_ABORT ON`, deadlock, severe errors). `None` for other engines
    /// or when the check itself fails.
    pub async fn still_open(&self) -> Option<bool> {
        if self.engine != DbKind::SqlServer {
            return None;
        }
        let mut h = self
            .driver
            .query("SELECT @@TRANCOUNT".into(), QueryOptions::default());
        let mut n = None;
        while let Some(ev) = h.next().await {
            match ev {
                QueryEvent::Batch(b) if b.rows() > 0 => {
                    if let db_core::Cell::Text(t) = b.cell(0, 0) {
                        n = t.trim().parse::<u32>().ok();
                    }
                }
                QueryEvent::Finished(Outcome::Done { .. }) => return n.map(|n| n > 0),
                QueryEvent::Finished(_) => return None,
                _ => {}
            }
        }
        None
    }

    pub async fn commit(&self) -> Result<(), DbError> {
        if self.engine == DbKind::Postgres {
            // PostgreSQL answers COMMIT in an aborted transaction with a ROLLBACK and no
            // error: ask first, so that lost changes are never reported as committed.
            control(&*self.driver, "SELECT 1").await?;
        }
        match control(&*self.driver, COMMIT).await {
            Ok(()) => {
                locus_log::info!(LOG => "txn commit conn={} engine={:?}", self.conn_id, self.engine);
                Ok(())
            }
            Err(e) => {
                locus_log::warn!(
                    LOG => "txn commit failed conn={} engine={:?} kind={:?} code={:?}",
                    self.conn_id,
                    self.engine,
                    e.kind,
                    e.code
                );
                Err(e)
            }
        }
    }

    pub async fn rollback(&self) -> Result<(), DbError> {
        match control(&*self.driver, ROLLBACK).await {
            Ok(()) => {
                locus_log::info!(LOG => "txn rollback conn={} engine={:?}", self.conn_id, self.engine);
                Ok(())
            }
            Err(e) => {
                locus_log::warn!(
                    LOG => "txn rollback failed conn={} engine={:?} kind={:?} code={:?}",
                    self.conn_id,
                    self.engine,
                    e.kind,
                    e.code
                );
                Err(e)
            }
        }
    }
}

/// Runs a statement without a result and waits for its end.
pub async fn control(d: &dyn Driver, sql: &str) -> Result<(), DbError> {
    let mut h = d.query(sql.to_string(), QueryOptions::default());
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Finished(Outcome::Failed(e)) => return Err(e),
            QueryEvent::Finished(Outcome::Cancelled) => {
                return Err(DbError::new(ErrorKind::Query, "cancelled"));
            }
            QueryEvent::Finished(_) => return Ok(()),
            _ => {}
        }
    }
    Err(DbError::new(ErrorKind::Connect, "the connection is gone"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(sql: &str) -> Classified {
        classify(sql).remove(0)
    }

    fn manual() -> TxState {
        TxState {
            mode: TxMode::Manual,
            ..Default::default()
        }
    }

    #[test]
    fn auto_mode_never_opens_or_prompts() {
        let mut s = TxState::default();
        assert!(!s.needs_begin(&classify("INSERT INTO t VALUES (1)")));
        s.statement_done(
            DbKind::Mysql,
            &c("INSERT INTO t VALUES (1)"),
            Instant::now(),
        );
        assert!(!s.open && !s.needs_prompt());
    }

    #[test]
    fn first_write_begins_and_counts() {
        let mut s = manual();
        assert!(
            !s.needs_begin(&classify("SELECT 1")),
            "a plain SELECT does not open a transaction"
        );
        let stmts = classify("SELECT 1; INSERT INTO t VALUES (1); UPDATE t SET a = 2");
        assert!(s.needs_begin(&stmts));
        let now = Instant::now();
        s.began(now);
        for st in &stmts {
            s.statement_done(DbKind::Mysql, st, now);
        }
        assert!(s.open && s.statements == 3 && s.needs_prompt());
        assert!(!s.needs_begin(&stmts), "already open");
        s.committed();
        assert!(!s.open && s.statements == 0 && s.ended.is_none());
    }

    #[test]
    fn ddl_commits_on_mysql_and_oracle_only() {
        for (e, ends) in [
            (DbKind::Mysql, true),
            (DbKind::Oracle, true),
            (DbKind::Postgres, false),
            (DbKind::Sqlite, false),
        ] {
            let mut s = manual();
            s.began(Instant::now());
            s.statement_done(e, &c("INSERT INTO t VALUES (1)"), Instant::now());
            s.statement_done(e, &c("CREATE TABLE x (a int)"), Instant::now());
            assert_eq!(!s.open, ends, "{e:?}");
            assert_eq!(s.ended == Some(Ended::ImplicitCommit), ends, "{e:?}");
        }
    }

    #[test]
    fn typed_commit_and_rollback_end_but_rollback_to_does_not() {
        let mut s = manual();
        s.began(Instant::now());
        s.statement_done(
            DbKind::Postgres,
            &c("ROLLBACK TO SAVEPOINT a"),
            Instant::now(),
        );
        assert!(s.open);
        s.statement_done(DbKind::Postgres, &c("COMMIT"), Instant::now());
        assert!(!s.open && s.ended == Some(Ended::Typed));
        s.statement_done(DbKind::Postgres, &c("BEGIN"), Instant::now());
        assert!(s.open, "a typed BEGIN opens");
        s.statement_done(DbKind::Postgres, &c("ROLLBACK"), Instant::now());
        assert!(!s.open);
    }

    #[test]
    fn a_script_with_its_own_begin_is_manual_only_while_open() {
        let now = Instant::now();
        let run = |s: &mut TxState, sql: &str| {
            let stmts = classify(sql);
            s.adopt(&stmts);
            assert!(!s.needs_begin(&stmts), "it brings its own BEGIN: {sql}");
            for c in &stmts {
                s.statement_done(DbKind::Postgres, c, now);
            }
            s.settle()
        };
        let mut s = TxState::default();
        assert!(!run(&mut s, "UPDATE t SET a = 1") && !s.manual());
        for whole in [
            "BEGIN; UPDATE t SET a = 1; COMMIT",
            "BEGIN; DELETE FROM t; END",
        ] {
            assert!(run(&mut s, whole), "{whole}");
            assert!(!s.manual() && !s.open);
        }
        assert!(!run(&mut s, "BEGIN; UPDATE t SET a = 1"));
        assert!(s.shows_manual() && s.needs_prompt() && s.statements == 1);
        assert!(!run(&mut s, "COMMIT AND CHAIN") && s.open);
        assert!(run(&mut s, "COMMIT") && !s.manual());
        // Manual chosen by the user stays Manual.
        let mut s = manual();
        assert!(!run(&mut s, "BEGIN; COMMIT") && s.manual());
    }

    #[test]
    fn failures_and_cancels_per_engine() {
        let now = Instant::now();
        let q = DbError::new(ErrorKind::Query, "x");
        let mut s = manual();
        s.began(now);
        assert_eq!(
            s.statement_failed(DbKind::Postgres, &q, now),
            Effect::Aborted
        );
        assert!(s.open && s.aborted);

        let mut s = manual();
        s.began(now);
        assert_eq!(
            s.statement_cancelled(DbKind::Postgres, Some(&c("SELECT 1")), now),
            Effect::StatementUndone
        );
        assert!(s.open && !s.aborted, "a stopped SELECT keeps it");
        assert_eq!(
            s.statement_cancelled(DbKind::Postgres, Some(&c("DELETE FROM t")), now),
            Effect::Aborted
        );

        let mut s = manual();
        s.began(now);
        assert_eq!(
            s.statement_failed(DbKind::Mysql, &q, now),
            Effect::StatementUndone
        );
        let mut dl = DbError::new(ErrorKind::Query, "deadlock");
        dl.code = Some(1213);
        assert_eq!(
            s.statement_failed(DbKind::Mysql, &dl, now),
            Effect::RolledBack
        );
        assert!(!s.open && s.ended == Some(Ended::ServerRollback));

        let mut s = manual();
        s.began(now);
        assert_eq!(
            s.statement_cancelled(DbKind::Mysql, Some(&c("UPDATE t SET a = 1")), now),
            Effect::StatementUndone
        );
        assert!(s.open, "KILL QUERY keeps the MySQL transaction");
        assert_eq!(
            s.statement_cancelled(DbKind::Sqlite, Some(&c("SELECT 1")), now),
            Effect::StatementUndone
        );
        assert_eq!(
            s.statement_cancelled(DbKind::Sqlite, Some(&c("DELETE FROM t")), now),
            Effect::RolledBack
        );
        assert!(!s.open);

        let mut s = manual();
        s.began(now);
        assert_eq!(
            s.statement_failed(
                DbKind::Oracle,
                &DbError::new(ErrorKind::Connect, "gone"),
                now
            ),
            Effect::Lost
        );
        assert!(!s.open && s.ended == Some(Ended::Lost));
    }

    #[test]
    fn mode_switch_needs_closed_transaction() {
        let mut s = manual();
        s.began(Instant::now());
        assert!(!s.set_mode(TxMode::Auto));
        s.rolled_back();
        assert!(s.set_mode(TxMode::Auto) && s.mode == TxMode::Auto);
    }

    #[test]
    fn idle_warning_once_per_stretch() {
        let t0 = Instant::now();
        let mut s = manual();
        let lim = Duration::from_secs(60);
        assert!(!s.idle_warning_due(t0 + lim, lim), "closed: no warning");
        s.began(t0);
        assert!(!s.idle_warning_due(t0 + Duration::from_secs(30), lim));
        assert!(s.idle_warning_due(t0 + lim, lim));
        assert!(!s.idle_warning_due(t0 + lim * 2, lim), "once");
        s.statement_done(DbKind::Mysql, &c("INSERT INTO t VALUES (1)"), t0 + lim * 2);
        assert!(
            s.idle_warning_due(t0 + lim * 3, lim),
            "again after activity"
        );
        assert!(!s.idle_warning_due(t0 + lim * 9, Duration::ZERO), "0 = off");
    }
}
