//! Oracle: a `CREATE PACKAGE / PROCEDURE / FUNCTION / TRIGGER / TYPE` whose code
//! has errors is stored INVALID and the server answers with the warning
//! ORA-24344, which go-ora drops: the statement looks successful. The same goes for
//! `ALTER .. COMPILE` of a stored one. After such a statement `ALL_ERRORS` is read on the same session and its errors end the
//! query as `Failed` with code 24344, so every caller (editor, scripts, Manual
//! mode, MCP, Source tabs) sees them.

use crate::catalog::rows_of;
use crate::process::Proc;
use crate::{Inner, STREAM_CAPACITY};
use db_core::routine::{OracleUnit, oracle_units, parse_errors};
use db_core::{
    Canceller, DbError, Outcome, QueryControl, QueryEvent, QueryHandle, QueryOptions, channel,
};
use std::sync::Arc;
use std::time::Duration;

/// `ALL_ERRORS` is given this long; after that the statement counts as it ended.
const READ_TIMEOUT: Duration = Duration::from_secs(15);

/// The units `sql` compiles and the text itself; `None` when there is nothing to check.
pub(crate) fn compiled_units(inner: &Inner, sql: &str) -> Option<(Vec<OracleUnit>, String)> {
    if inner.driver != "oracle" {
        return None;
    }
    let units = oracle_units(sql);
    (!units.is_empty()).then(|| (units, sql.to_string()))
}

struct Forward(Canceller);

impl QueryControl for Forward {
    fn cancel(&self) {
        self.0.cancel();
    }
}

/// `h` runs the statement that compiles `units` on `session`: the same events,
/// but a success with compile errors ends as `Failed`.
pub(crate) fn checked(
    inner: &Arc<Inner>,
    session: u32,
    pin: Option<Arc<Proc>>,
    units: Option<(Vec<OracleUnit>, String)>,
    mut h: QueryHandle,
) -> QueryHandle {
    let Some((units, sql)) = units else { return h };
    let (sink, out) = channel(STREAM_CAPACITY, Arc::new(Forward(h.canceller())));
    let inner = inner.clone();
    let rt = inner.rt.clone();
    rt.spawn(async move {
        // Held back: a failed statement reports no affected rows.
        let mut affected = None;
        while let Some(ev) = h.next().await {
            let ev = match ev {
                QueryEvent::Affected { .. } => {
                    affected = Some(ev);
                    continue;
                }
                QueryEvent::Finished(Outcome::Done { rows }) => {
                    let read = compile_error(&inner, session, pin.clone(), &units, &sql);
                    match tokio::time::timeout(READ_TIMEOUT, read).await {
                        Ok(Some(e)) => QueryEvent::Finished(Outcome::Failed(e)),
                        _ => {
                            if let Some(a) = affected.take() {
                                let _ = sink.send(a).await;
                            }
                            QueryEvent::Finished(Outcome::Done { rows })
                        }
                    }
                }
                ev => ev,
            };
            let last = matches!(ev, QueryEvent::Finished(_));
            // A dropped consumer has cancelled `h` through `Forward`.
            if sink.send(ev).await.is_err() || last {
                return;
            }
        }
    });
    out
}

/// The compile errors of the first of `units` that has any (a body does not compile
/// without its specification). A read that fails says nothing about the statement,
/// which succeeded: `None`.
async fn compile_error(
    inner: &Arc<Inner>,
    session: u32,
    pin: Option<Arc<Proc>>,
    units: &[OracleUnit],
    sql: &str,
) -> Option<DbError> {
    for unit in units {
        let s = unit.errors_stmt()?;
        let h = inner.clone().run_statement(
            session,
            pin.clone(),
            s.sql,
            s.params,
            QueryOptions::default(),
        );
        match rows_of(h).await {
            Ok(rows) => {
                if let Some(e) = unit.compile_error(sql, &parse_errors(&rows)) {
                    return Some(e);
                }
            }
            Err(e) => {
                locus_log::warn!(
                    crate::LOG => "could not read compile errors kind={:?} code={:?}",
                    e.kind,
                    e.code
                );
                return None;
            }
        }
    }
    None
}
