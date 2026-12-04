//! Pinned session and notes of a tab in Manual transaction mode (the mode itself is `QueryTab::tx`;
//! the methods are in `query/txn.rs`).

use gpui_kit::*;

#[derive(Default)]
pub struct TxnSlots {
    /// The pinned connection of Manual mode.
    pub session: Option<locus_core::query::txn::TxSession>,
    /// Engine and statements of the run in flight on the pinned session.
    pub(crate) run: Option<(
        locus_core::connection::store::DbKind,
        Vec<locus_core::query::types::Classified>,
    )>,
    /// What the pill says besides the count (DDL committed, rolled back by the server, ...).
    pub note: Option<String>,
    pub(crate) idle_task: Option<Task<()>>,
    /// `session` was opened with settings the connection no longer has: it is
    /// kept only for the transaction still open on it.
    pub(crate) stale: bool,
    /// Counts `settings_changed`: work that opened a session before the change
    /// (an Apply still running) sees another number when it pins that session.
    pub(crate) settings_epoch: u64,
}

impl TxnSlots {
    /// The connection's settings changed (another host, another file): the pinned
    /// session goes now, or, when a transaction is open on it, once that ends, so
    /// uncommitted work is never dropped silently.
    pub(crate) fn settings_changed(&mut self, tx_open: bool) {
        self.settings_epoch = self.settings_epoch.wrapping_add(1);
        if tx_open {
            self.stale = true;
        } else {
            self.session = None;
            self.stale = false;
        }
    }

    /// The pinned session the next run uses. A stale one no transaction holds any
    /// more is dropped, so the run opens a new session with the current settings.
    pub(crate) fn for_next_run(
        &mut self,
        tx_open: bool,
    ) -> Option<locus_core::query::txn::TxSession> {
        if self.stale && !tx_open {
            self.session = None;
            self.stale = false;
        }
        self.session.clone()
    }

    /// Pins `session`, taken at `epoch` (`settings_epoch` when the work started).
    /// When the settings changed meanwhile the session is stale: it is kept for
    /// the transaction it may hold, and the first run after that ends reconnects.
    pub(crate) fn pin(&mut self, session: locus_core::query::txn::TxSession, epoch: u64) {
        self.session = Some(session);
        if epoch != self.settings_epoch {
            self.stale = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TxnSlots;
    use locus_core::connection::driver::DriverHandle;
    use locus_core::query::txn::TxSession;

    /// A real pinned session on a throwaway SQLite file.
    async fn session(name: &str) -> TxSession {
        let p = std::env::temp_dir().join(format!("locus-txn-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        locus_core::connection::driver::create_sqlite_file(&p).unwrap();
        let c = locus_core::connection::store::sqlite_connection(&p.display().to_string());
        let rt = tokio::runtime::Handle::current();
        let d = DriverHandle::connect(&rt, &c, String::new(), Default::default())
            .await
            .unwrap();
        TxSession::open(&d, "c").await.unwrap()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn new_settings_drop_an_idle_session() {
        let mut slots = TxnSlots {
            session: Some(session("idle").await),
            ..Default::default()
        };
        assert!(
            slots.for_next_run(false).is_some(),
            "reused while unchanged"
        );
        slots.settings_changed(false);
        assert!(
            slots.for_next_run(false).is_none(),
            "the next run reconnects"
        );
        assert!(!slots.stale);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_open_transaction_keeps_its_session_until_it_ends() {
        let mut slots = TxnSlots {
            session: Some(session("open").await),
            ..Default::default()
        };
        slots.settings_changed(true);
        assert!(
            slots.for_next_run(true).is_some(),
            "Commit / Rollback still reach the open transaction"
        );
        // The transaction ended: the next run opens a session with the new settings.
        assert!(slots.for_next_run(false).is_none());
        assert!(!slots.stale);
    }

    /// An Apply that opened its session before the connection was edited pins
    /// it when it finishes: that session must not outlive the transaction.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_session_pinned_after_an_edit_is_stale() {
        let mut slots = TxnSlots::default();
        let epoch = slots.settings_epoch;
        let old = session("apply").await;
        slots.settings_changed(false);
        slots.pin(old, epoch);
        assert!(
            slots.for_next_run(true).is_some(),
            "the transaction the Apply began still reaches its session"
        );
        assert!(
            slots.for_next_run(false).is_none(),
            "once it ends, the next run reconnects"
        );

        // Nothing changed meanwhile: the session is kept as usual.
        let epoch = slots.settings_epoch;
        slots.pin(session("apply-same").await, epoch);
        assert!(slots.for_next_run(false).is_some());
    }
}
