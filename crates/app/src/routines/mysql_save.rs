//! Saving a MySQL routine, trigger or event. MySQL has no CREATE OR REPLACE for
//! them: the old object is dropped before the new one is created. The original is
//! read right before the DROP and created again when the new text is rejected.
use super::{SourceRef, rows_of, run_text};
use crate::shell::*;
use locus_core::connection::db::{DbObjectKind, Driver, Param, QueryOptions};
use locus_core::connection::driver::DriverHandle;
use locus_core::query::types::routine;

/// The object as the server had it right before the DROP.
struct Original {
    /// Its CREATE statement, name qualified with the schema.
    ddl: String,
    sql_mode: String,
    /// `SET` statements a session needs to read the text the way it was written.
    parse_env: Vec<String>,
    /// The rest of the environment the server stores with the object.
    stored_env: Vec<String>,
    /// Trigger: the one that fires right after it (`SHOW CREATE` leaves the order out).
    next_trigger: Option<String>,
}

/// What a failed save left on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Kept {
    /// Nothing was changed.
    Untouched,
    /// Nothing was sent: the current definition could not be read.
    Unreadable,
    /// Nothing was sent: this login could not create the original again.
    NotRestorable,
    /// The original was dropped and created again.
    Restored,
    /// The original was dropped and could not be created again. `text` is its definition.
    Lost { text: String, why: String },
}

#[derive(Debug)]
pub(super) struct Failed {
    pub err: DbError,
    pub kept: Kept,
}

impl From<DbError> for Failed {
    fn from(err: DbError) -> Self {
        Failed {
            err,
            kept: Kept::Untouched,
        }
    }
}

fn keyword(kind: DbObjectKind) -> &'static str {
    match kind {
        DbObjectKind::Procedure => "PROCEDURE",
        DbObjectKind::Function => "FUNCTION",
        DbObjectKind::Trigger => "TRIGGER",
        _ => "EVENT",
    }
}

fn ident(s: &str) -> String {
    format!("`{}`", s.replace('`', "``"))
}

fn full_name(r: &SourceRef) -> String {
    format!("{}.{}", ident(&r.schema), ident(&r.name))
}

/// "It does not exist" for a routine, trigger or event.
fn is_missing(e: &DbError) -> bool {
    matches!(e.code, Some(1305 | 1360 | 1539))
}

/// The current definition; `None` when the object does not exist.
async fn read_original(d: &dyn Driver, r: &SourceRef) -> Result<Option<Original>, DbError> {
    let sql = format!("SHOW CREATE {} {}", keyword(r.kind), full_name(r));
    let rows = match rows_of(d.query(sql, QueryOptions::default())).await {
        Ok(rows) => rows,
        Err(e) if is_missing(&e) => return Ok(None),
        Err(e) => return Err(e),
    };
    let event = r.kind == DbObjectKind::Event;
    let cell = |i: usize| rows.first().and_then(|r| r.get(i).cloned()).flatten();
    // Name, sql_mode, [time_zone,] CREATE text, character_set_client, collation_connection, ...
    let at = if event { 3 } else { 2 };
    // NULL: the login may see the object but not its body.
    let ddl = cell(at)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| DbError::new(ErrorKind::Query, "the server does not show its text"))?;
    let set = |what: &str, v: &str| format!("SET SESSION {what} = '{}'", v.replace('\'', "''"));
    let sql_mode = cell(1).unwrap_or_default();
    let mut parse_env = vec![set("sql_mode", &sql_mode)];
    if event && let Some(tz) = cell(2) {
        parse_env.push(set("time_zone", &tz));
    }
    let stored_env = cell(at + 2)
        .map(|c| set("collation_connection", &c))
        .into_iter()
        .collect();
    let next_trigger = if r.kind == DbObjectKind::Trigger {
        next_trigger(d, r).await?
    } else {
        None
    };
    Ok(Some(Original {
        ddl: routine::mysql_qualify(&ddl, &r.schema, r.kind),
        sql_mode,
        parse_env,
        stored_env,
        next_trigger,
    }))
}

async fn next_trigger(d: &dyn Driver, r: &SourceRef) -> Result<Option<String>, DbError> {
    let sql = "SELECT n.TRIGGER_NAME FROM information_schema.TRIGGERS t \
               JOIN information_schema.TRIGGERS n ON n.EVENT_OBJECT_SCHEMA = t.EVENT_OBJECT_SCHEMA \
               AND n.EVENT_OBJECT_TABLE = t.EVENT_OBJECT_TABLE AND n.ACTION_TIMING = t.ACTION_TIMING \
               AND n.EVENT_MANIPULATION = t.EVENT_MANIPULATION AND n.ACTION_ORDER = t.ACTION_ORDER + 1 \
               WHERE t.TRIGGER_SCHEMA = ? AND t.TRIGGER_NAME = ?";
    let params = vec![Param::Text(r.schema.clone()), Param::Text(r.name.clone())];
    let rows = rows_of(d.execute(sql.into(), params, QueryOptions::default())).await?;
    Ok(rows
        .into_iter()
        .next()
        .and_then(|r| r.into_iter().next())
        .flatten())
}

/// Byte ranges of the bare words of `s` (quoted text and comments skipped).
fn words(s: &str) -> impl Iterator<Item = std::ops::Range<usize>> + '_ {
    let b = s.as_bytes();
    let find = |from: usize, end: &str| {
        s[from..]
            .find(end)
            .map_or(b.len(), |p| from + p + end.len())
    };
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < b.len() {
            let start = i;
            match b[i] {
                q @ (b'`' | b'\'' | b'"') => i = find(i + 1, (q as char).encode_utf8(&mut [0; 4])),
                b'#' => i = find(i, "\n"),
                b'-' if b[i..].starts_with(b"-- ") => i = find(i, "\n"),
                b'/' if b[i..].starts_with(b"/*") => i = find(i + 2, "*/"),
                c if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80 => {
                    while i < b.len()
                        && (b[i].is_ascii_alphanumeric() || matches!(b[i], b'_' | b'$' | 0x80..))
                    {
                        i += 1;
                    }
                    return Some(start..i);
                }
                _ => i += 1,
            }
        }
        None
    })
}

/// Keeps a trigger in front of `next`, unless the text places it itself.
fn keep_trigger_order(ddl: &str, next: Option<&str>) -> String {
    let Some(next) = next else {
        return ddl.to_string();
    };
    let w: Vec<_> = words(ddl).collect();
    let is = |r: &std::ops::Range<usize>, s: &str| ddl[r.clone()].eq_ignore_ascii_case(s);
    let Some(i) = w
        .windows(3)
        .position(|w| is(&w[0], "FOR") && is(&w[1], "EACH") && is(&w[2], "ROW"))
    else {
        return ddl.to_string();
    };
    if w.get(i + 3)
        .is_some_and(|w| is(w, "FOLLOWS") || is(w, "PRECEDES"))
    {
        return ddl.to_string();
    }
    let at = w[i + 2].end;
    format!("{} PRECEDES {}{}", &ddl[..at], ident(next), &ddl[at..])
}

/// The original as `CREATE ... IF NOT EXISTS`: while the object exists it changes
/// nothing, but the server still checks that this login may create it (its DEFINER).
fn dry_run(ddl: &str, kind: DbObjectKind) -> Option<String> {
    let at = words(ddl)
        .find(|w| ddl[w.clone()].eq_ignore_ascii_case(keyword(kind)))?
        .end;
    Some(format!("{} IF NOT EXISTS{}", &ddl[..at], &ddl[at..]))
}

/// Runs a DROP + CREATE plan.
pub(super) async fn save(
    driver: &DriverHandle,
    r: &SourceRef,
    drop_sql: String,
    create_sql: String,
) -> Result<(), Failed> {
    // One pinned connection: the session settings below must not reach other tabs.
    let session = driver.session().await?;
    let session = &*session;
    let original = read_original(session, r).await.map_err(|err| Failed {
        err,
        kept: Kept::Unreadable,
    })?;
    // A name without a schema in the new text means the one the object is in.
    run_text(session, format!("USE {}", ident(&r.schema))).await?;
    // Nothing to replace. No DROP: if the object does exist, the CREATE says so.
    let Some(original) = original else {
        return Ok(run_text(session, create_sql).await?);
    };
    // The new text is read with the sql_mode of the old one, as it was shown.
    for s in &original.parse_env {
        run_text(session, s.clone()).await?;
    }
    if let Some(sql) = dry_run(&original.ddl, r.kind)
        && let Err(err) = run_text(session, sql).await
    {
        // Before MySQL 8.0.29 routines and triggers have no IF NOT EXISTS.
        let old_server = err.code == Some(1064) && err.message.contains("NOT EXISTS");
        if !old_server {
            return Err(Failed {
                err,
                kept: Kept::NotRestorable,
            });
        }
    }
    let create_sql = keep_trigger_order(&create_sql, original.next_trigger.as_deref());
    let res = match run_text(session, drop_sql.clone()).await {
        Ok(()) => run_text(session, create_sql).await,
        e => e,
    };
    match res {
        Ok(()) => Ok(()),
        Err(err) => Err(Failed {
            err,
            kept: put_back(driver, r, &original, &drop_sql).await,
        }),
    }
}

/// Creates the original again, on a new connection (the first one may be the reason
/// the save failed).
async fn put_back(driver: &DriverHandle, r: &SourceRef, o: &Original, drop_sql: &str) -> Kept {
    let attempt = async || -> Result<Kept, DbError> {
        let session = driver.session().await?;
        let session = &*session;
        match read_original(session, r).await? {
            // The DROP was refused.
            Some(now) if now.ddl == o.ddl => return Ok(Kept::Untouched),
            // A text of several statements: the CREATE went through, a later one failed.
            Some(_) => run_text(session, drop_sql.to_string()).await?,
            None => {}
        }
        for s in o.parse_env.iter().chain(&o.stored_env) {
            run_text(session, s.clone()).await?;
        }
        let sql = keep_trigger_order(&o.ddl, o.next_trigger.as_deref());
        run_text(session, sql).await?;
        Ok(Kept::Restored)
    };
    let mut res = attempt().await;
    if res.is_err() {
        // A pooled connection can be dead too; the second one is new.
        res = attempt().await;
    }
    res.unwrap_or_else(|e| Kept::Lost {
        text: format!("-- sql_mode: {}\n{}\n", o.sql_mode, o.ddl),
        why: e.message,
    })
}

#[cfg(test)]
#[path = "mysql_save_tests.rs"]
pub(super) mod tests;
