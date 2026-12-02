//! The statement that renames a table or view, per engine, as a pure function
//! (the schema tree's F2 uses it). Names are quoted with the driver's own
//! `quote_identifier`, passed in as a closure, so the tests cover each dialect
//! without a connection.
//!
//! | Engine | Table | View |
//! |---|---|---|
//! | MySQL / MariaDB | `RENAME TABLE s.a TO s.b` | the same |
//! | PostgreSQL | `ALTER TABLE s.a RENAME TO b` | `ALTER VIEW s.a RENAME TO b` |
//! | Oracle | `ALTER TABLE s.a RENAME TO b` | not offered |
//! | SQLite | `ALTER TABLE s.a RENAME TO b` | not offered |
//! | SQL Server | `EXEC sp_rename 's.a', 'b'` | the same |
//!
//! The schema is always part of the old name (and, for MySQL, of the new one,
//! which would otherwise land in the connection's current database).

use crate::util::copyfmt::Dialect;
use db_core::ObjectKind;

/// Whether the engine can rename this kind of object with one plain statement.
pub fn can_rename(d: Dialect, kind: ObjectKind) -> bool {
    match kind {
        ObjectKind::Table => true,
        ObjectKind::View => matches!(d, Dialect::Mysql | Dialect::Postgres | Dialect::SqlServer),
        // Synonyms only show in autocomplete, never in the tree.
        ObjectKind::Synonym => false,
    }
}

/// What the user typed, as the new name: trimmed, or `None` when there is
/// nothing to do (empty, or the same as the old name).
pub fn new_name(old: &str, typed: &str) -> Option<String> {
    let n = typed.trim();
    (!n.is_empty() && n != old).then(|| n.to_string())
}

/// `'text'` as a T-SQL string literal.
fn literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The rename statement, or `None` when the engine cannot do it for this kind.
/// `schema` may be empty (the name is then used unqualified).
pub fn statement(
    d: Dialect,
    kind: ObjectKind,
    schema: &str,
    old: &str,
    new: &str,
    quote: &dyn Fn(&str) -> String,
) -> Option<String> {
    if !can_rename(d, kind) {
        return None;
    }
    let qual = |name: &str| {
        if schema.is_empty() {
            quote(name)
        } else {
            format!("{}.{}", quote(schema), quote(name))
        }
    };
    Some(match d {
        Dialect::Mysql => format!("RENAME TABLE {} TO {}", qual(old), qual(new)),
        Dialect::Postgres => {
            let what = if kind == ObjectKind::View {
                "VIEW"
            } else {
                "TABLE"
            };
            format!("ALTER {what} {} RENAME TO {}", qual(old), quote(new))
        }
        Dialect::Oracle | Dialect::Sqlite => {
            format!("ALTER TABLE {} RENAME TO {}", qual(old), quote(new))
        }
        // The old name is parsed by the server, so it keeps its quoting; the new
        // one is the bare name (a bracketed @newname would be part of the name).
        Dialect::SqlServer => format!("EXEC sp_rename {}, {}", literal(&qual(old)), literal(new)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backtick(n: &str) -> String {
        format!("`{}`", n.replace('`', "``"))
    }
    fn dquote(n: &str) -> String {
        format!("\"{}\"", n.replace('"', "\"\""))
    }
    fn bracket(n: &str) -> String {
        format!("[{}]", n.replace(']', "]]"))
    }

    fn sql(d: Dialect, k: ObjectKind, s: &str, o: &str, n: &str) -> Option<String> {
        match d {
            Dialect::Mysql => statement(d, k, s, o, n, &backtick),
            Dialect::SqlServer => statement(d, k, s, o, n, &bracket),
            _ => statement(d, k, s, o, n, &dquote),
        }
    }

    use ObjectKind::{Table, View};

    #[test]
    fn mysql_and_mariadb() {
        assert_eq!(
            sql(Dialect::Mysql, Table, "shop", "a", "b").unwrap(),
            "RENAME TABLE `shop`.`a` TO `shop`.`b`"
        );
        assert_eq!(
            sql(Dialect::Mysql, View, "shop", "v", "w").unwrap(),
            "RENAME TABLE `shop`.`v` TO `shop`.`w`"
        );
        assert_eq!(
            sql(Dialect::Mysql, Table, "", "a", "b").unwrap(),
            "RENAME TABLE `a` TO `b`"
        );
    }

    #[test]
    fn postgres() {
        assert_eq!(
            sql(Dialect::Postgres, Table, "public", "a", "b").unwrap(),
            "ALTER TABLE \"public\".\"a\" RENAME TO \"b\""
        );
        assert_eq!(
            sql(Dialect::Postgres, View, "public", "v", "w").unwrap(),
            "ALTER VIEW \"public\".\"v\" RENAME TO \"w\""
        );
    }

    #[test]
    fn oracle_and_sqlite() {
        assert_eq!(
            sql(Dialect::Oracle, Table, "HR", "A", "B").unwrap(),
            "ALTER TABLE \"HR\".\"A\" RENAME TO \"B\""
        );
        assert_eq!(
            sql(Dialect::Sqlite, Table, "main", "a", "b").unwrap(),
            "ALTER TABLE \"main\".\"a\" RENAME TO \"b\""
        );
        assert_eq!(
            sql(Dialect::Sqlite, Table, "", "a", "b").unwrap(),
            "ALTER TABLE \"a\" RENAME TO \"b\""
        );
    }

    #[test]
    fn sql_server() {
        assert_eq!(
            sql(Dialect::SqlServer, Table, "dbo", "a", "b").unwrap(),
            "EXEC sp_rename '[dbo].[a]', 'b'"
        );
        assert_eq!(
            sql(Dialect::SqlServer, View, "dbo", "v", "w").unwrap(),
            "EXEC sp_rename '[dbo].[v]', 'w'"
        );
    }

    #[test]
    fn views_only_where_it_is_one_statement() {
        assert!(can_rename(Dialect::Mysql, View));
        assert!(can_rename(Dialect::Postgres, View));
        assert!(can_rename(Dialect::SqlServer, View));
        assert!(!can_rename(Dialect::Oracle, View));
        assert!(!can_rename(Dialect::Sqlite, View));
        assert_eq!(sql(Dialect::Oracle, View, "HR", "V", "W"), None);
        assert_eq!(sql(Dialect::Sqlite, View, "main", "v", "w"), None);
        for d in [
            Dialect::Mysql,
            Dialect::Postgres,
            Dialect::Oracle,
            Dialect::Sqlite,
            Dialect::SqlServer,
        ] {
            assert!(can_rename(d, Table));
        }
    }

    #[test]
    fn quotes_spaces_quotes_and_cjk() {
        assert_eq!(
            sql(Dialect::Mysql, Table, "my db", "order items", "學生 表").unwrap(),
            "RENAME TABLE `my db`.`order items` TO `my db`.`學生 表`"
        );
        assert_eq!(
            sql(Dialect::Mysql, Table, "s", "we`ird", "x`y").unwrap(),
            "RENAME TABLE `s`.`we``ird` TO `s`.`x``y`"
        );
        assert_eq!(
            sql(Dialect::Postgres, Table, "my schema", "a\"b", "c\"d e").unwrap(),
            "ALTER TABLE \"my schema\".\"a\"\"b\" RENAME TO \"c\"\"d e\""
        );
        assert_eq!(
            sql(Dialect::Oracle, Table, "HR", "訂單", "訂單 2").unwrap(),
            "ALTER TABLE \"HR\".\"訂單\" RENAME TO \"訂單 2\""
        );
        assert_eq!(
            sql(Dialect::Sqlite, Table, "main", "a b", "c\"d").unwrap(),
            "ALTER TABLE \"main\".\"a b\" RENAME TO \"c\"\"d\""
        );
    }

    #[test]
    fn sql_server_quoting_and_literals() {
        // `]` doubles inside the bracketed old name; `'` doubles in both literals.
        assert_eq!(
            sql(Dialect::SqlServer, Table, "my s", "a]b", "it's").unwrap(),
            "EXEC sp_rename '[my s].[a]]b]', 'it''s'"
        );
        assert_eq!(
            sql(Dialect::SqlServer, Table, "dbo", "o'brien", "學生").unwrap(),
            "EXEC sp_rename '[dbo].[o''brien]', '學生'"
        );
    }

    #[test]
    fn typed_name() {
        assert_eq!(new_name("a", "b").as_deref(), Some("b"));
        assert_eq!(new_name("a", "  b  ").as_deref(), Some("b"));
        assert_eq!(new_name("a", ""), None);
        assert_eq!(new_name("a", "   "), None);
        assert_eq!(new_name("a", "a"), None);
        assert_eq!(new_name("a", " a "), None);
        assert_eq!(new_name("a b", "a  b").as_deref(), Some("a  b"));
    }
}
