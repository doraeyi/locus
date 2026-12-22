//! Curated column data types per SQL dialect and PostgreSQL user-defined
//! type query helpers for the Add column dialog.

use crate::util::copyfmt::Dialect;

const MYSQL_TYPES: &[&str] = &[
    "INT",
    "BIGINT",
    "SMALLINT",
    "TINYINT",
    "TINYINT(1)",
    "VARCHAR(255)",
    "CHAR(1)",
    "TEXT",
    "MEDIUMTEXT",
    "LONGTEXT",
    "DECIMAL(10,2)",
    "DOUBLE",
    "FLOAT",
    "DATE",
    "DATETIME",
    "TIMESTAMP",
    "TIME",
    "BOOLEAN",
    "JSON",
    "BLOB",
];

const POSTGRES_TYPES: &[&str] = &[
    "integer",
    "bigint",
    "smallint",
    "text",
    "varchar(255)",
    "char(1)",
    "boolean",
    "numeric(10,2)",
    "double precision",
    "real",
    "date",
    "timestamp",
    "timestamptz",
    "time",
    "interval",
    "jsonb",
    "json",
    "uuid",
    "bytea",
    "inet",
];

const SQLITE_TYPES: &[&str] = &["INTEGER", "REAL", "TEXT", "BLOB", "NUMERIC"];

const ORACLE_TYPES: &[&str] = &[
    "NUMBER(10)",
    "NUMBER(19)",
    "NUMBER(10,2)",
    "VARCHAR2(255)",
    "NVARCHAR2(255)",
    "CHAR(1)",
    "DATE",
    "TIMESTAMP",
    "TIMESTAMP WITH TIME ZONE",
    "CLOB",
    "NCLOB",
    "BLOB",
    "RAW(16)",
    "BINARY_DOUBLE",
];

const SQL_SERVER_TYPES: &[&str] = &[
    "INT",
    "BIGINT",
    "SMALLINT",
    "TINYINT",
    "BIT",
    "NVARCHAR(255)",
    "NVARCHAR(MAX)",
    "VARCHAR(255)",
    "CHAR(1)",
    "NCHAR(1)",
    "DECIMAL(10,2)",
    "FLOAT",
    "DATE",
    "DATETIME2",
    "DATETIMEOFFSET",
    "TIME",
    "UNIQUEIDENTIFIER",
    "VARBINARY(MAX)",
];

/// Curated column types for `d`, common types first with sensible default lengths inline.
pub fn common_types(d: Dialect) -> &'static [&'static str] {
    match d {
        Dialect::Mysql => MYSQL_TYPES,
        Dialect::Postgres => POSTGRES_TYPES,
        Dialect::Oracle => ORACLE_TYPES,
        Dialect::Sqlite => SQLITE_TYPES,
        Dialect::SqlServer => SQL_SERVER_TYPES,
    }
}

/// Default type prefilled in the Add column dialog for `d`.
pub fn default_type(d: Dialect) -> &'static str {
    match d {
        Dialect::Mysql => "VARCHAR(255)",
        Dialect::Postgres => "varchar(255)",
        Dialect::Oracle => "VARCHAR2(255)",
        Dialect::Sqlite => "TEXT",
        Dialect::SqlServer => "VARCHAR(255)",
    }
}

/// PostgreSQL query for user-defined enum (`'e'`) and domain (`'d'`) types
/// outside the system catalogs.
pub fn pg_user_types_sql() -> &'static str {
    "SELECT n.nspname::text, t.typname::text \
     FROM pg_type t \
     JOIN pg_namespace n ON n.oid = t.typnamespace \
     WHERE t.typtype IN ('e', 'd') \
       AND n.nspname NOT IN ('pg_catalog', 'information_schema') \
       AND n.nspname NOT LIKE 'pg_toast%' \
     ORDER BY 1, 2"
}

fn is_plain_pg_ident(s: &str) -> bool {
    let mut bytes = s.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    if !(first.is_ascii_lowercase() || first == b'_') {
        return false;
    }
    bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn is_pg_reserved_keyword(s: &str) -> bool {
    matches!(
        s,
        "all"
            | "analyse"
            | "analyze"
            | "and"
            | "any"
            | "array"
            | "as"
            | "asc"
            | "asymmetric"
            | "authorization"
            | "binary"
            | "both"
            | "case"
            | "cast"
            | "check"
            | "collate"
            | "collation"
            | "column"
            | "concurrently"
            | "constraint"
            | "create"
            | "cross"
            | "current_catalog"
            | "current_date"
            | "current_role"
            | "current_schema"
            | "current_time"
            | "current_timestamp"
            | "current_user"
            | "default"
            | "deferrable"
            | "desc"
            | "distinct"
            | "do"
            | "else"
            | "end"
            | "except"
            | "false"
            | "fetch"
            | "for"
            | "foreign"
            | "freeze"
            | "from"
            | "full"
            | "grant"
            | "group"
            | "having"
            | "ilike"
            | "in"
            | "initially"
            | "inner"
            | "intersect"
            | "into"
            | "is"
            | "isnull"
            | "join"
            | "lateral"
            | "leading"
            | "left"
            | "like"
            | "limit"
            | "localtime"
            | "localtimestamp"
            | "natural"
            | "not"
            | "notnull"
            | "null"
            | "offset"
            | "on"
            | "only"
            | "or"
            | "order"
            | "outer"
            | "overlaps"
            | "placing"
            | "primary"
            | "references"
            | "returning"
            | "right"
            | "select"
            | "session_user"
            | "similar"
            | "some"
            | "symmetric"
            | "system_user"
            | "table"
            | "then"
            | "to"
            | "trailing"
            | "true"
            | "union"
            | "unique"
            | "user"
            | "using"
            | "variadic"
            | "verbose"
            | "when"
            | "where"
            | "window"
            | "with"
    )
}

/// Formats a PostgreSQL user-defined type for SQL `ADD COLUMN`.
///
/// Only types in `public` or `pg_catalog` with plain, non-reserved lowercase
/// names are left unquoted/unqualified (independent of session `search_path`);
/// everything else uses `quote(schema).quote(name)` (or `quote(name)` in
/// `public` / `pg_catalog`).
pub fn format_pg_user_type(schema: &str, name: &str, quote: &dyn Fn(&str) -> String) -> String {
    let in_default_path = matches!(schema, "public" | "pg_catalog");
    if in_default_path && is_plain_pg_ident(name) && !is_pg_reserved_keyword(name) {
        name.to_string()
    } else if in_default_path {
        quote(name)
    } else {
        format!("{}.{}", quote(schema), quote(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    const ALL_DIALECTS: [Dialect; 5] = [
        Dialect::Mysql,
        Dialect::Postgres,
        Dialect::Oracle,
        Dialect::Sqlite,
        Dialect::SqlServer,
    ];

    fn dquote(n: &str) -> String {
        format!("\"{}\"", n.replace('"', "\"\""))
    }

    #[test]
    fn every_dialect_has_non_empty_unique_types_and_contains_default() {
        for d in ALL_DIALECTS {
            let list = common_types(d);
            assert!(!list.is_empty(), "{d:?} list must be non-empty");

            let mut seen = HashSet::new();
            for &ty in list {
                assert!(
                    seen.insert(ty.to_ascii_lowercase()),
                    "duplicate type {ty:?} in {d:?}"
                );
            }

            let def = default_type(d);
            assert!(
                list.contains(&def),
                "default type {def:?} for {d:?} must be in common_types"
            );
        }
    }

    #[test]
    fn postgres_list_is_lowercase() {
        for &ty in common_types(Dialect::Postgres) {
            assert_eq!(ty, ty.to_ascii_lowercase(), "Postgres type {ty:?}");
        }
    }

    #[test]
    fn pg_user_types_query_targets_enums_and_domains() {
        let sql = pg_user_types_sql();
        let lower = sql.to_ascii_lowercase();
        assert!(lower.contains("n.nspname::text"));
        assert!(lower.contains("t.typname::text"));
        assert!(lower.contains("pg_type"));
        assert!(lower.contains("pg_namespace"));
        assert!(lower.contains("typtype in ('e', 'd')"));
        assert!(lower.contains("pg_catalog"));
        assert!(lower.contains("information_schema"));
        assert!(lower.contains("order by 1, 2"));
    }

    #[test]
    fn pg_user_type_qualification() {
        assert_eq!(format_pg_user_type("public", "mood", &dquote), "mood");
        assert_eq!(format_pg_user_type("pg_catalog", "int4", &dquote), "int4");
        assert_eq!(
            format_pg_user_type("public", "MyEnum", &dquote),
            r#""MyEnum""#
        );
        assert_eq!(format_pg_user_type("public", "user", &dquote), r#""user""#);
        assert_eq!(
            format_pg_user_type("public", "order", &dquote),
            r#""order""#
        );
        assert_eq!(
            format_pg_user_type("public", "group", &dquote),
            r#""group""#
        );
        assert_eq!(
            format_pg_user_type("sales", "mood", &dquote),
            r#""sales"."mood""#
        );
        assert_eq!(
            format_pg_user_type("billing", "currency", &dquote),
            r#""billing"."currency""#
        );
        assert_eq!(
            format_pg_user_type("billing", "Currency", &dquote),
            r#""billing"."Currency""#
        );
        assert_eq!(
            format_pg_user_type("custom", "status", &dquote),
            r#""custom"."status""#
        );
    }
}
