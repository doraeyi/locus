//! Open connections, shared by every tab that uses the same saved connection
//! (in any Space). A connection is opened on the first Run that needs it.
//! After a connection-level failure the slot is emptied, so the next Run
//! connects again instead of failing forever.

use crate::connection::driver::DriverHandle;
use db_core::Driver as _;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const LOG: locus_log::Logger = locus_log::scoped!("conn");

/// One saved connection's driver, opened lazily. The async mutex makes two
/// tabs that run at the same moment share one connect instead of racing.
pub type Slot = Arc<tokio::sync::Mutex<Option<Arc<DriverHandle>>>>;

pub struct Pool {
    rt: tokio::runtime::Handle,
    slots: HashMap<String, Slot>,
    /// Per connection: its sessions must be server-side read-only (locked Production).
    ro: HashMap<String, Arc<AtomicBool>>,
}

impl Pool {
    pub fn new(rt: tokio::runtime::Handle) -> Self {
        Self {
            rt,
            slots: HashMap::new(),
            ro: HashMap::new(),
        }
    }

    pub fn rt(&self) -> &tokio::runtime::Handle {
        &self.rt
    }

    /// The read-only flag a new connection reads when it finishes connecting.
    pub fn ro_flag(&mut self, conn_id: &str) -> Arc<AtomicBool> {
        self.ro.entry(conn_id.to_string()).or_default().clone()
    }

    /// Sets the flag and puts the open driver (or the one being connected) in
    /// the matching mode.
    pub fn set_read_only(&mut self, conn_id: &str, on: bool) {
        self.ro_flag(conn_id).store(on, Ordering::SeqCst);
        let slot = self.slot(conn_id);
        self.rt.spawn(async move {
            if let Some(d) = slot.lock().await.as_ref() {
                d.set_read_only(on);
            }
        });
    }

    pub fn slot(&mut self, conn_id: &str) -> Slot {
        self.slots.entry(conn_id.to_string()).or_default().clone()
    }

    /// Settings changed or the connection was deleted: the next Run opens a
    /// new driver. The old one stays alive 10 s so a KILL it sent can finish.
    pub fn retire(&mut self, conn_id: &str) {
        self.retire_with_reason(conn_id, "retired");
    }

    /// Like [`retire`](Self::retire), recording `reason` in the log.
    pub fn retire_with_reason(&mut self, conn_id: &str, reason: &str) {
        crate::connection::tunnel::close(&self.rt, conn_id);
        let removed = self.slots.remove(conn_id);
        locus_log::info!(
            LOG => "retired connection conn={} reason={} had_slot={}",
            conn_id,
            reason,
            removed.is_some()
        );
        if let Some(slot) = removed {
            self.rt.spawn(async move {
                let old = slot.lock().await.take();
                tokio::time::sleep(Duration::from_secs(10)).await;
                drop(old);
            });
        }
    }

    /// Already-open driver, if any (bench mode, edit apply).
    pub fn open_driver(&self, conn_id: &str) -> Option<Arc<DriverHandle>> {
        self.slots
            .get(conn_id)
            .and_then(|s| s.try_lock().ok().and_then(|g| g.clone()))
    }
}

/// Empties `slot` if it still holds `driver` (another tab may have
/// reconnected already).
pub async fn invalidate(slot: &Slot, driver: &Arc<DriverHandle>) {
    invalidate_with_reason(slot, driver, "invalidated").await;
}

/// Like [`invalidate`], recording `reason` in the log.
pub async fn invalidate_with_reason(slot: &Slot, driver: &Arc<DriverHandle>, reason: &str) {
    invalidate_with_conn_id(slot, driver, "-", reason).await;
}

/// Like [`invalidate_with_reason`], including the saved connection id in the log.
pub async fn invalidate_with_conn_id(
    slot: &Slot,
    driver: &Arc<DriverHandle>,
    conn_id: &str,
    reason: &str,
) {
    let mut g = slot.lock().await;
    if g.as_ref().is_some_and(|d| Arc::ptr_eq(d, driver)) {
        locus_log::info!(
            LOG => "invalidated connection conn={} engine={} reason={}",
            conn_id,
            driver.kind(),
            reason
        );
        *g = None;
    }
}
