//! The confirmation dialog's row count: before an UPDATE or DELETE runs, the
//! same table and `WHERE` are counted with a read-only `SELECT COUNT(*)`
//! (`locus_core::query::types::count_query`), so a wrong condition shows as a
//! surprising number instead of only as SQL text.
use super::*;
use locus_core::connection::db::{
    Cell as DbCell, Driver as _, ErrorKind, Outcome, QueryEvent, QueryOptions,
};
use locus_core::connection::driver::DriverHandle;
use locus_core::query::types::{StatementKind, count_query};
use std::cell::RefCell;
use std::sync::Arc;
use std::time::Duration;

const LOG: locus_log::Logger = locus_log::scoped!("prod");

/// How long the count may run before it is stopped (on the server, and here as a backstop).
const LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Estimate {
    Counting,
    Rows(u64),
    /// Stopped after [`LIMIT`].
    TooSlow,
    /// The count failed: the dialog shows nothing rather than a guess.
    Unknown,
}

/// Shared between the count task and the dialog, which reads it on every frame.
pub(super) type EstimateCell = Rc<RefCell<Estimate>>;

/// The count of one open dialog. Dropping it (the dialog closed: Cancel, Esc or
/// Run) stops the count, which drops its query handle and so cancels it on the
/// server: it must not keep running next to the confirmed write.
pub(super) struct Estimating {
    pub(super) cell: EstimateCell,
    abort: tokio::task::AbortHandle,
}

impl Drop for Estimating {
    fn drop(&mut self) {
        self.abort.abort();
    }
}

async fn count(d: Arc<DriverHandle>, sql: String) -> Estimate {
    let opts = QueryOptions {
        timeout: Some(LIMIT),
        ..Default::default()
    };
    let mut h = d.query(sql, opts);
    let read = async {
        let mut n = None;
        while let Some(ev) = h.next().await {
            match ev {
                QueryEvent::Batch(b) if b.rows() > 0 => {
                    if let DbCell::Text(v) = b.cell(0, 0) {
                        n = v.trim().parse::<u64>().ok();
                    }
                }
                QueryEvent::Finished(Outcome::Done { .. }) => break,
                QueryEvent::Finished(Outcome::Failed(e)) if e.kind == ErrorKind::Timeout => {
                    return Estimate::TooSlow;
                }
                QueryEvent::Finished(Outcome::Failed(e)) => {
                    locus_log::debug!(LOG => "row count failed kind={:?} code={:?}", e.kind, e.code);
                    return Estimate::Unknown;
                }
                QueryEvent::Finished(_) => return Estimate::Unknown,
                _ => {}
            }
        }
        n.map_or(Estimate::Unknown, Estimate::Rows)
    };
    tokio::time::timeout(LIMIT + Duration::from_secs(2), read)
        .await
        .unwrap_or(Estimate::TooSlow)
}

impl Locus {
    /// Starts counting the rows the confirmed run will touch. `None` when the
    /// run is not a single UPDATE / DELETE the rewrite understands; the dialog
    /// then shows no count.
    pub(super) fn start_estimate(
        &mut self,
        g: &Gated,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Estimating> {
        let [one] = g.classified.as_slice() else {
            return None;
        };
        if !matches!(one.kind, StatementKind::Update | StatementKind::Delete) {
            return None;
        }
        // A manual transaction runs on the tab's own session: another connection sees
        // neither its uncommitted rows nor its `USE` / `search_path`, and may wait on its locks.
        if g.tab.as_ref().is_some_and(|t| t.read(cx).tx.manual()) {
            return None;
        }
        let sql = count_query(&g.preview)?;
        let conn = g.conn.clone();
        let password = self
            .store
            .password(&conn.id)
            .ok()
            .flatten()
            .unwrap_or_default();
        let slot = self.pool.slot(&conn.id);
        let ro = self.pool.ro_flag(&conn.id);
        let rt = self.pool.rt().clone();
        let task = rt.clone().spawn(async move {
            // The run is about to use this connection anyway: connect now when it is not open.
            let d = {
                let mut g = slot.lock().await;
                match g.as_ref() {
                    Some(d) => d.clone(),
                    None => match DriverHandle::connect(&rt, &conn, password, ro).await {
                        Ok(d) => {
                            let d = Arc::new(d);
                            *g = Some(d.clone());
                            d
                        }
                        Err(_) => return Estimate::Unknown,
                    },
                }
            };
            count(d, sql).await
        });
        let abort = task.abort_handle();
        let cell: EstimateCell = Rc::new(RefCell::new(Estimate::Counting));
        let out = cell.clone();
        cx.spawn_in(window, async move |_, cx| {
            let e = task.await.unwrap_or(Estimate::Unknown);
            *out.borrow_mut() = e;
            let _ = cx.update(|window, _| window.refresh());
        })
        .detach();
        Some(Estimating { cell, abort })
    }
}

/// The dialog line for the current state of the count; nothing for `Unknown`.
pub(super) fn estimate_line(e: Estimate, t: &crate::shell::theme::Tokens) -> Option<Div> {
    let line = div().text_size(text_rem(TX_BASE));
    Some(match e {
        Estimate::Counting => line
            .text_color(t.tx3)
            .child(t!("prod.estimate_counting").into_owned()),
        Estimate::Rows(1) => line
            .font_weight(FontWeight::SEMIBOLD)
            .child(t!("prod.estimate_one").into_owned()),
        Estimate::Rows(0) => line
            .text_color(t.tx3)
            .child(t!("prod.estimate_none").into_owned()),
        Estimate::Rows(n) => line
            .font_weight(FontWeight::SEMIBOLD)
            .child(t!("prod.estimate_rows", n = locus_core::util::fmt::count(n)).into_owned()),
        Estimate::TooSlow => line
            .text_color(t.tx3)
            .child(t!("prod.estimate_slow", s = LIMIT.as_secs().to_string()).into_owned()),
        Estimate::Unknown => return None,
    })
}
