//! The statements that add one column to a table, per engine, as a pure
//! function (the Structure tab's Add column dialog uses it). Names are quoted
//! with the driver's own `quote_identifier`, passed in as a closure.
//!
//! | Engine | Statement | Comment | Position |
//! |---|---|---|---|
//! | MySQL / MariaDB | `ALTER TABLE s.t ADD COLUMN c type ...` | inline `COMMENT '..'` | `FIRST` / `AFTER x` |
//! | PostgreSQL | `ALTER TABLE s.t ADD COLUMN c type ...` | `COMMENT ON COLUMN` (2nd statement) | not offered |
//! | Oracle | `ALTER TABLE s.t ADD (c type ...)` | `COMMENT ON COLUMN` (2nd statement) | not offered |
//! | SQLite | `ALTER TABLE s.t ADD COLUMN c type ...` | not offered | not offered |
//! | SQL Server | `ALTER TABLE s.t ADD c type ...` | `sp_addextendedproperty` (2nd statement) | not offered |
//!
//! The type and the default are written as typed: they are SQL (`varchar(64)`,
//! `CURRENT_TIMESTAMP`, `'n/a'`), not values.

use crate::util::copyfmt::Dialect;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Position {
    #[default]
    End,
    First,
    After(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewColumn {
    pub name: String,
    pub type_sql: String,
    pub nullable: bool,
    /// Default expression as SQL; empty = none.
    pub default_sql: String,
    /// Empty = none.
    pub comment: String,
    pub position: Position,
}

/// What the dialog may offer for this engine.
pub fn supports_comment(d: Dialect) -> bool {
    d != Dialect::Sqlite
}

pub fn supports_position(d: Dialect) -> bool {
    d == Dialect::Mysql
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    NoName,
    NoType,
}

pub(crate) fn literal(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// SQL Server: a literal that keeps every character, whatever the database's collation.
pub(crate) fn mssql_literal(s: &str) -> String {
    format!("N{}", literal(s))
}

/// SQL Server: the call of `proc` (`sp_addextendedproperty`, `sp_updateextendedproperty`,
/// `sp_dropextendedproperty`) for the description of a column, where SSMS keeps it too.
pub(crate) fn mssql_comment(
    proc: &str,
    schema: &str,
    table: &str,
    column: &str,
    text: Option<&str>,
) -> String {
    let schema = if schema.is_empty() { "dbo" } else { schema };
    let value = text
        .map(|t| format!(" @value = {},", mssql_literal(t)))
        .unwrap_or_default();
    format!(
        "EXEC sys.{proc} @name = N'MS_Description',{value} @level0type = N'SCHEMA', @level0name = {}, \
         @level1type = N'TABLE', @level1name = {}, @level2type = N'COLUMN', @level2name = {}",
        mssql_literal(schema),
        mssql_literal(table),
        mssql_literal(column)
    )
}

pub(crate) fn qualify(schema: &str, table: &str, quote: &dyn Fn(&str) -> String) -> String {
    if schema.is_empty() {
        quote(table)
    } else {
        format!("{}.{}", quote(schema), quote(table))
    }
}

pub(crate) fn mysql_add_clause(c: &NewColumn, quote: &dyn Fn(&str) -> String) -> String {
    let name = c.name.trim();
    let ty = c.type_sql.trim();
    let mut def = format!("{} {ty}", quote(name));
    let default = c.default_sql.trim();
    if !default.is_empty() {
        def.push_str(&format!(" DEFAULT {default}"));
    }
    if !c.nullable {
        def.push_str(" NOT NULL");
    } else {
        def.push_str(" NULL");
    }
    let comment = c.comment.trim();
    if !comment.is_empty() {
        def.push_str(&format!(" COMMENT {}", literal(comment)));
    }
    match &c.position {
        Position::End => {}
        Position::First => def.push_str(" FIRST"),
        Position::After(x) => def.push_str(&format!(" AFTER {}", quote(x))),
    }
    format!("ADD COLUMN {def}")
}

/// The statements to run in order (one, or two when a separate `COMMENT ON`
/// is needed). `schema` may be empty. Options the engine cannot take are left out.
pub fn statements(
    d: Dialect,
    schema: &str,
    table: &str,
    c: &NewColumn,
    quote: &dyn Fn(&str) -> String,
) -> Result<Vec<String>, Invalid> {
    let name = c.name.trim();
    let ty = c.type_sql.trim();
    if name.is_empty() {
        return Err(Invalid::NoName);
    }
    if ty.is_empty() {
        return Err(Invalid::NoType);
    }
    let qual = qualify(schema, table, quote);
    let mut out = Vec::new();
    match d {
        Dialect::Mysql => {
            out.push(format!("ALTER TABLE {qual} {}", mysql_add_clause(c, quote)));
        }
        Dialect::Postgres | Dialect::Sqlite | Dialect::Oracle | Dialect::SqlServer => {
            let mut def = format!("{} {ty}", quote(name));
            let default = c.default_sql.trim();
            // Oracle wants DEFAULT before the NULL constraint; the others take either order.
            if !default.is_empty() {
                def.push_str(&format!(" DEFAULT {default}"));
            }
            if !c.nullable {
                def.push_str(" NOT NULL");
            }
            match d {
                Dialect::Postgres | Dialect::Sqlite => {
                    out.push(format!("ALTER TABLE {qual} ADD COLUMN {def}"))
                }
                Dialect::Oracle => out.push(format!("ALTER TABLE {qual} ADD ({def})")),
                Dialect::SqlServer => out.push(format!("ALTER TABLE {qual} ADD {def}")),
                Dialect::Mysql => unreachable!(),
            }
        }
    }
    let comment = c.comment.trim();
    if matches!(d, Dialect::Postgres | Dialect::Oracle) && !comment.is_empty() {
        out.push(format!(
            "COMMENT ON COLUMN {qual}.{} IS {}",
            quote(name),
            literal(comment)
        ));
    }
    if d == Dialect::SqlServer && !comment.is_empty() {
        out.push(mssql_comment(
            "sp_addextendedproperty",
            schema,
            table,
            name,
            Some(comment),
        ));
    }
    Ok(out)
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
    fn col(name: &str, ty: &str) -> NewColumn {
        NewColumn {
            name: name.into(),
            type_sql: ty.into(),
            nullable: true,
            default_sql: String::new(),
            comment: String::new(),
            position: Position::End,
        }
    }

    #[test]
    fn mysql_full() {
        let c = NewColumn {
            nullable: false,
            default_sql: "0".into(),
            comment: "it's new".into(),
            position: Position::After("id".into()),
            ..col("qty", "int")
        };
        assert_eq!(
            statements(Dialect::Mysql, "shop", "items", &c, &backtick).unwrap(),
            vec![
                "ALTER TABLE `shop`.`items` ADD COLUMN `qty` int DEFAULT 0 NOT NULL COMMENT 'it''s new' AFTER `id`"
            ]
        );
        let c = NewColumn {
            position: Position::First,
            ..col("a", "text")
        };
        assert_eq!(
            statements(Dialect::Mysql, "", "t", &c, &backtick).unwrap(),
            vec!["ALTER TABLE `t` ADD COLUMN `a` text NULL FIRST"]
        );
    }

    #[test]
    fn postgres_comment_is_a_second_statement() {
        let c = NewColumn {
            comment: "note".into(),
            position: Position::First,
            ..col("a", "text")
        };
        assert_eq!(
            statements(Dialect::Postgres, "public", "t", &c, &dquote).unwrap(),
            vec![
                r#"ALTER TABLE "public"."t" ADD COLUMN "a" text"#,
                r#"COMMENT ON COLUMN "public"."t"."a" IS 'note'"#,
            ]
        );
    }

    #[test]
    fn sqlite_drops_comment_and_position() {
        let c = NewColumn {
            nullable: false,
            default_sql: "''".into(),
            comment: "x".into(),
            position: Position::First,
            ..col("a", "TEXT")
        };
        assert_eq!(
            statements(Dialect::Sqlite, "main", "t", &c, &dquote).unwrap(),
            vec![r#"ALTER TABLE "main"."t" ADD COLUMN "a" TEXT DEFAULT '' NOT NULL"#]
        );
    }

    #[test]
    fn oracle_and_sql_server() {
        assert_eq!(
            statements(Dialect::Oracle, "HR", "T", &col("A", "NUMBER"), &dquote).unwrap(),
            vec![r#"ALTER TABLE "HR"."T" ADD ("A" NUMBER)"#]
        );
        assert_eq!(
            statements(Dialect::SqlServer, "dbo", "t", &col("a", "int"), &dquote).unwrap(),
            vec![r#"ALTER TABLE "dbo"."t" ADD "a" int"#]
        );
        let c = NewColumn {
            comment: "it's".into(),
            ..col("a", "int")
        };
        assert_eq!(
            statements(Dialect::SqlServer, "", "t", &c, &dquote).unwrap()[1],
            "EXEC sys.sp_addextendedproperty @name = N'MS_Description', @value = N'it''s', \
             @level0type = N'SCHEMA', @level0name = N'dbo', @level1type = N'TABLE', @level1name = N't', \
             @level2type = N'COLUMN', @level2name = N'a'"
        );
    }

    #[test]
    fn needs_name_and_type() {
        assert_eq!(
            statements(Dialect::Mysql, "", "t", &col(" ", "int"), &backtick),
            Err(Invalid::NoName)
        );
        assert_eq!(
            statements(Dialect::Mysql, "", "t", &col("a", ""), &backtick),
            Err(Invalid::NoType)
        );
    }

    #[test]
    fn comment_with_newlines_and_quotes_is_escaped() {
        let c = NewColumn {
            comment: "line 1\nit's line 2".into(),
            ..col("note", "text")
        };
        assert_eq!(
            statements(Dialect::Mysql, "shop", "items", &c, &backtick).unwrap(),
            vec![
                "ALTER TABLE `shop`.`items` ADD COLUMN `note` text NULL COMMENT 'line 1\nit''s line 2'"
            ]
        );
        assert_eq!(
            statements(Dialect::Postgres, "public", "t", &c, &dquote).unwrap(),
            vec![
                r#"ALTER TABLE "public"."t" ADD COLUMN "note" text"#,
                "COMMENT ON COLUMN \"public\".\"t\".\"note\" IS 'line 1\nit''s line 2'",
            ]
        );
        assert_eq!(
            statements(Dialect::Oracle, "HR", "T", &c, &dquote).unwrap(),
            vec![
                r#"ALTER TABLE "HR"."T" ADD ("note" text)"#,
                "COMMENT ON COLUMN \"HR\".\"T\".\"note\" IS 'line 1\nit''s line 2'",
            ]
        );
    }
}
