//! "Open the object under the cursor" (F4): the name in the text, and what it stands for
//! on an Oracle server.

use crate::dictionary::{Fetch, Row, Stmt};
use crate::{DbError, DbObjectKind, Param};

/// Synonyms may point at synonyms; a longer chain is a loop.
const MAX_SYNONYMS: usize = 8;

/// A dotted name as Oracle reads it: unquoted parts in upper case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectName {
    pub parts: Vec<String>,
    /// `name@link`: the object is in another database.
    pub remote: bool,
}

/// An object on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Located {
    pub schema: String,
    pub kind: DbObjectKind,
    pub name: String,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$' | '#')
}

/// Length of the identifier `s` starts with, quotes included.
fn ident_len(s: &str) -> Option<usize> {
    if let Some(rest) = s.strip_prefix('"') {
        return rest.find('"').filter(|n| *n > 0).map(|n| n + 2);
    }
    if !s.starts_with(char::is_alphabetic) {
        return None;
    }
    Some(s.find(|c| !is_word(c)).unwrap_or(s.len()))
}

/// The dotted name that the byte offset `cursor` is in or right behind.
pub fn name_at(sql: &str, cursor: usize) -> Option<ObjectName> {
    let mut cursor = cursor.min(sql.len());
    while !sql.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let start = sql[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let end = sql[cursor..].find('\n').map_or(sql.len(), |i| cursor + i);
    let line = &sql[start..end];
    let cursor = cursor - start;
    let mut at = 0;
    while at <= cursor {
        let c = line[at..].chars().next()?;
        let Some(mut len) = ident_len(&line[at..]) else {
            // A number with letters behind it is no name.
            at += match line[at..].find(|c| !is_word(c)) {
                Some(0) => c.len_utf8(),
                Some(n) => n,
                None => return None,
            };
            continue;
        };
        let from = at;
        let mut parts = Vec::new();
        loop {
            let word = &line[at..at + len];
            parts.push(match word.strip_prefix('"') {
                Some(w) => w.trim_end_matches('"').to_string(),
                None => word.to_uppercase(),
            });
            at += len;
            match line[at..].strip_prefix('.').and_then(ident_len) {
                Some(n) => {
                    at += 1;
                    len = n;
                }
                None => break,
            }
        }
        if (from..=at).contains(&cursor) {
            return Some(ObjectName {
                parts,
                remote: line[at..].starts_with('@'),
            });
        }
    }
    None
}

/// `owner`: `None` = the session's current schema.
fn objects_stmt(owner: Option<&str>, name: &str) -> Stmt {
    let (who, mut params) = match owner {
        Some(o) => ("?", vec![Param::Text(o.into())]),
        None => ("SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA')", Vec::new()),
    };
    params.push(Param::Text(name.into()));
    crate::dictionary::stmt(
        // A materialized view is listed as a table too; a trigger may share a table's name.
        format!(
            "SELECT OWNER, OBJECT_NAME, OBJECT_TYPE FROM ALL_OBJECTS \
             WHERE OWNER = {who} AND OBJECT_NAME = ? AND OBJECT_TYPE IN ('PACKAGE', \
             'PROCEDURE', 'FUNCTION', 'TYPE', 'TRIGGER', 'TABLE', 'VIEW', 'MATERIALIZED VIEW', \
             'SEQUENCE', 'SYNONYM') \
             ORDER BY DECODE(OBJECT_TYPE, 'MATERIALIZED VIEW', 0, 'TRIGGER', 2, 1)"
        ),
        params,
    )
}

fn synonym_stmt(owner: &str, name: &str) -> Stmt {
    crate::dictionary::stmt(
        "SELECT TABLE_OWNER, TABLE_NAME, DB_LINK FROM ALL_SYNONYMS \
         WHERE OWNER = ? AND SYNONYM_NAME = ?",
        vec![Param::Text(owner.into()), Param::Text(name.into())],
    )
}

fn kind_of(object_type: &str) -> Option<DbObjectKind> {
    Some(match object_type {
        "PACKAGE" => DbObjectKind::Package,
        "PROCEDURE" => DbObjectKind::Procedure,
        "FUNCTION" => DbObjectKind::Function,
        "TYPE" => DbObjectKind::Type,
        "TRIGGER" => DbObjectKind::Trigger,
        "TABLE" => DbObjectKind::Table,
        "VIEW" => DbObjectKind::View,
        "MATERIALIZED VIEW" => DbObjectKind::MaterializedView,
        "SEQUENCE" => DbObjectKind::Sequence,
        _ => return None,
    })
}

fn text(row: &Row, i: usize) -> Option<String> {
    row.get(i).cloned().flatten()
}

/// The object `owner.name`, through its synonyms.
async fn find(fetch: &Fetch, owner: Option<&str>, name: &str) -> Result<Option<Located>, DbError> {
    let (mut owner, mut name) = (owner.map(String::from), name.to_string());
    for _ in 0..MAX_SYNONYMS {
        let rows = fetch(objects_stmt(owner.as_deref(), &name)).await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let (Some(schema), Some(object), Some(ty)) = (text(row, 0), text(row, 1), text(row, 2))
        else {
            return Ok(None);
        };
        if let Some(kind) = kind_of(&ty) {
            return Ok(Some(Located {
                schema,
                kind,
                name: object,
            }));
        }
        let to = fetch(synonym_stmt(&schema, &object)).await?;
        match to.first().map(|r| (text(r, 0), text(r, 1), text(r, 2))) {
            Some((Some(o), Some(n), None)) => (owner, name) = (Some(o), n),
            // Over a database link, or not visible.
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// What `name` means to an Oracle session, in Oracle's own order: an object (or synonym) of
/// the current schema, a public synonym, then `schema.object`. A name that goes on behind
/// the object (`package.procedure`) gives the object.
pub async fn oracle(fetch: Fetch, name: ObjectName) -> Result<Option<Located>, DbError> {
    let Some(first) = name.parts.first().filter(|_| !name.remote) else {
        return Ok(None);
    };
    for owner in [None, Some("PUBLIC")] {
        if let Some(o) = find(&fetch, owner, first).await? {
            return Ok(Some(o));
        }
    }
    match name.parts.get(1) {
        Some(second) => find(&fetch, Some(first), second).await,
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn at(marked: &str) -> Option<Vec<String>> {
        let cursor = marked.find('|').unwrap();
        name_at(&marked.replacen('|', "", 1), cursor).map(|n| n.parts)
    }

    #[test]
    fn the_name_around_the_cursor() {
        let one = |s: &str| Some(vec![s.to_string()]);
        let two = |a: &str, b: &str| Some(vec![a.to_string(), b.to_string()]);
        assert_eq!(at("|emp_pkg"), one("EMP_PKG"));
        assert_eq!(at("emp|_pkg"), one("EMP_PKG"));
        assert_eq!(at("emp_pkg|"), one("EMP_PKG"));
        assert_eq!(at("begin\n  emp_pkg|;\nend;"), one("EMP_PKG"));
        assert_eq!(at("x := a$b#1|(2);"), one("A$B#1"));
        assert_eq!(at("hr.emp_pkg.ra|ise(1)"), at("h|r.emp_pkg.raise"));
        assert_eq!(at("call hr|.emp_pkg"), two("HR", "EMP_PKG"));
        assert_eq!(at("\"Hr\".\"My Pkg|\""), two("Hr", "My Pkg"));
        assert_eq!(at("員工_pkg|"), one("員工_PKG"));
        assert_eq!(at("a, b|"), one("B"));
        for none in ["|", "a  |  b", "12ab|", "( |)", "1 + |2", "a\n|\nb", "\"|"] {
            assert_eq!(at(none), None, "{none}");
        }
        assert!(name_at("p@link", 1).unwrap().remote);
        assert!(name_at("員", 1).is_some(), "an offset inside a character");
    }

    /// `(owner, name, type, synonym target)`; the session's schema is `ME`.
    type Object = (
        &'static str,
        &'static str,
        &'static str,
        Option<(&'static str, &'static str, Option<&'static str>)>,
    );

    fn server(objects: &'static [Object]) -> Fetch {
        Arc::new(move |s: Stmt| {
            let p: Vec<String> = s
                .params
                .iter()
                .map(|p| match p {
                    Param::Text(t) => t.clone(),
                    _ => panic!("text only"),
                })
                .collect();
            let (owner, name) = match p.as_slice() {
                [n] => ("ME", n.as_str()),
                [o, n] => (o.as_str(), n.as_str()),
                _ => panic!("{p:?}"),
            };
            let text = |s: &str| Some(s.to_string());
            let rows = objects
                .iter()
                .filter(|o| o.0 == owner && o.1 == name)
                .map(
                    |(o, n, ty, to)| match (s.sql.contains("ALL_SYNONYMS"), to) {
                        (true, Some((to, tn, link))) => {
                            vec![text(to), text(tn), link.and_then(text)]
                        }
                        _ => vec![text(o), text(n), text(ty)],
                    },
                )
                .collect();
            Box::pin(async move { Ok(rows) })
        })
    }

    /// The answers of `server` are there at once.
    fn now<T>(f: impl Future<Output = T>) -> T {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match std::pin::pin!(f).poll(&mut cx) {
            std::task::Poll::Ready(v) => v,
            std::task::Poll::Pending => panic!("pending"),
        }
    }

    #[test]
    fn names_mean_what_oracle_takes_them_for() {
        const OBJECTS: &[Object] = &[
            ("ME", "EMP_PKG", "PACKAGE", None),
            ("ME", "PAY", "SYNONYM", Some(("HR", "PAY_PKG", None))),
            ("ME", "FAR", "SYNONYM", Some(("HR", "FAR", Some("LINK")))),
            ("ME", "LOOP", "SYNONYM", Some(("ME", "LOOP", None))),
            ("ME", "GONE", "SYNONYM", Some(("HR", "GONE", None))),
            ("HR", "PAY_PKG", "PACKAGE", None),
            ("HR", "EMP_PKG", "PACKAGE", None),
            ("SYS", "DBMS_OUTPUT", "PACKAGE", None),
            (
                "PUBLIC",
                "DBMS_OUTPUT",
                "SYNONYM",
                Some(("SYS", "DBMS_OUTPUT", None)),
            ),
        ];
        let find = |sql: &str| {
            now(oracle(server(OBJECTS), name_at(sql, 0).unwrap()))
                .unwrap()
                .map(|o| format!("{}.{}", o.schema, o.name))
        };
        for (sql, want) in [
            ("emp_pkg", Some("ME.EMP_PKG")),
            ("emp_pkg.raise_salary", Some("ME.EMP_PKG")),
            ("me.emp_pkg.raise_salary", Some("ME.EMP_PKG")),
            ("hr.emp_pkg", Some("HR.EMP_PKG")),
            ("pay.run", Some("HR.PAY_PKG")),
            ("dbms_output.put_line", Some("SYS.DBMS_OUTPUT")),
            ("nothing", None),
            ("e.salary", None),
            ("far", None),
            ("loop", None),
            ("gone", None),
            ("emp_pkg@link", None),
        ] {
            assert_eq!(find(sql).as_deref(), want, "{sql}");
        }
    }
}
