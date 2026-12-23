//! Bookkeeping of the statements of the run in flight (for the Messages tab and the row count).

use std::time::{Duration, Instant};

pub struct RunTrace {
    /// Statement texts of the running call, for the Messages tab.
    pub(crate) stmts: Vec<String>,
    pub(crate) stmt_mark: Instant,
    /// Time the open statement spent paused waiting for the user to page.
    paused_for: Duration,
    /// When the current pause started, while the result is paused.
    paused_at: Option<Instant>,
    pub(crate) open_stmt: Option<usize>,
    /// SQL Server: names the statement behind each result of the running batch.
    pub(crate) batch: Option<locus_core::query::types::BatchLabels>,
    /// SQL Server: the statement of the open result.
    pub(crate) open_sql: Option<String>,
    /// Oracle: a unit of this script was stored with compile errors and the script went on.
    pub(crate) invalid: Option<locus_core::connection::db::DbError>,
    /// Dialect and Production flag of the connection of the last run, for the row count.
    pub(crate) count_ctx: Option<(locus_core::query::types::SqlDialect, bool)>,
}

impl Default for RunTrace {
    fn default() -> Self {
        Self {
            stmts: Vec::new(),
            stmt_mark: Instant::now(),
            paused_for: Duration::ZERO,
            paused_at: None,
            open_stmt: None,
            batch: None,
            open_sql: None,
            invalid: None,
            count_ctx: None,
        }
    }
}

impl RunTrace {
    /// A new statement starts: its clock starts now, with no paused time.
    pub(crate) fn mark_stmt(&mut self) {
        self.stmt_mark = Instant::now();
        self.paused_for = Duration::ZERO;
        self.paused_at = None;
    }

    /// The result is paused waiting for the user: stop counting.
    pub(crate) fn pause_timer(&mut self) {
        if self.paused_at.is_none() {
            self.paused_at = Some(Instant::now());
        }
    }

    /// The user asked for more rows: count again.
    pub(crate) fn resume_timer(&mut self) {
        if let Some(at) = self.paused_at.take() {
            self.paused_for += at.elapsed();
        }
    }

    /// Time the open statement spent working, without the time it sat paused.
    pub(crate) fn active_elapsed(&self) -> Duration {
        let paused = self.paused_for + self.paused_at.map_or(Duration::ZERO, |at| at.elapsed());
        self.stmt_mark.elapsed().saturating_sub(paused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paused_time_is_not_counted() {
        let mut t = RunTrace {
            stmt_mark: Instant::now() - Duration::from_secs(100),
            paused_at: Some(Instant::now() - Duration::from_secs(90)),
            ..RunTrace::default()
        };
        assert!(t.active_elapsed() < Duration::from_secs(11));
        t.resume_timer();
        assert!(t.paused_for >= Duration::from_secs(90));
        assert!(t.active_elapsed() < Duration::from_secs(11));
        t.mark_stmt();
        assert!(t.active_elapsed() < Duration::from_secs(1));
    }
}
