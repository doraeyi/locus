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

/// PostgreSQL query for user-defined and extension types visible to the table's
/// designer. Returns `(schema, name, typtype, extension_name)`.
pub fn pg_user_types_sql() -> &'static str {
    concat!(
        "SELECT n.nspname::text, t.typname::text, t.typtype::text, e.extname::text ",
        "FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace ",
        "LEFT JOIN pg_depend d ON d.classid='pg_type'::regclass AND d.objid=t.oid AND d.objsubid=0 ",
        "AND d.refclassid='pg_extension'::regclass AND d.deptype='e' ",
        "LEFT JOIN pg_extension e ON e.oid=d.refobjid ",
        "LEFT JOIN pg_class c ON c.oid=t.typrelid ",
        "WHERE t.typisdefined AND t.typtype IN ('b','c','d','e','r') ",
        "AND n.nspname NOT IN ('pg_catalog','information_schema') ",
        r"AND n.nspname NOT LIKE 'pg\_toast%' AND n.nspname NOT LIKE 'pg\_temp%' ",
        "AND (t.typtype <> 'c' OR (c.relkind='c' AND e.oid IS NULL)) ",
        "AND NOT (t.typtype='b' AND t.typelem<>0 AND t.typcategory='A') ",
        // Removes index-internal storage types (e.g. gtrgm, gbtreekey*).
        "AND NOT (e.oid IS NOT NULL ",
        "AND EXISTS (SELECT 1 FROM pg_opclass o WHERE o.opckeytype=t.oid) ",
        "AND NOT EXISTS (SELECT 1 FROM pg_opclass o WHERE o.opcintype=t.oid)) ",
        "ORDER BY (e.oid IS NULL), 4, 1, 2",
    )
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

/// Formats a PostgreSQL user-defined type for SQL, quoting only the parts that
/// need it so long names stay readable in the type picker.
///
/// Types in `public` / `pg_catalog` are left unqualified, except names shared
/// with a built-in type keyword: those would resolve to the built-in type.
pub fn format_pg_user_type(schema: &str, name: &str, quote: &dyn Fn(&str) -> String) -> String {
    let part = |s: &str| {
        if is_bare_pg_name(s) {
            s.to_string()
        } else {
            quote(s)
        }
    };
    if matches!(schema, "public" | "pg_catalog") && !is_pg_col_name_keyword(name) {
        part(name)
    } else {
        format!("{}.{}", part(schema), part(name))
    }
}

/// PostgreSQL keywords that cannot name a type unquoted, plus `double`. Quoting
/// them changes the meaning: `"char"` is the internal one-byte type while
/// `char` is `char(1)`.
fn is_pg_col_name_keyword(s: &str) -> bool {
    matches!(
        s,
        "between"
            | "bigint"
            | "bit"
            | "boolean"
            | "char"
            | "character"
            | "coalesce"
            | "dec"
            | "decimal"
            | "double"
            | "exists"
            | "extract"
            | "float"
            | "greatest"
            | "grouping"
            | "inout"
            | "int"
            | "integer"
            | "interval"
            | "json_array"
            | "json_arrayagg"
            | "json_exists"
            | "json_object"
            | "json_objectagg"
            | "json_query"
            | "json_scalar"
            | "json_serialize"
            | "json_table"
            | "json_value"
            | "least"
            | "merge_action"
            | "national"
            | "nchar"
            | "none"
            | "normalize"
            | "nullif"
            | "numeric"
            | "out"
            | "overlay"
            | "position"
            | "precision"
            | "real"
            | "row"
            | "setof"
            | "smallint"
            | "substring"
            | "time"
            | "timestamp"
            | "treat"
            | "trim"
            | "values"
            | "varchar"
            | "xmlattributes"
            | "xmlconcat"
            | "xmlelement"
            | "xmlexists"
            | "xmlforest"
            | "xmlnamespaces"
            | "xmlparse"
            | "xmlpi"
            | "xmlroot"
            | "xmlserialize"
            | "xmltable"
    )
}

/// Whether `s` means the same type or schema name with and without quotes.
fn is_bare_pg_name(s: &str) -> bool {
    is_plain_pg_ident(s) && !is_pg_reserved_keyword(s) && !is_pg_col_name_keyword(s)
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn split_kw_prec(s: &str) -> (&str, Option<String>) {
    if let Some(open) = s.find('(')
        && s.ends_with(')')
    {
        let kw = s[..open].trim_end();
        let inner = s[open + 1..s.len() - 1].trim();
        return (kw, Some(format!("({inner})")));
    }
    (s.trim(), None)
}

/// Shortens PostgreSQL `format_type()` spellings to idiomatic SQL names.
///
/// Leaves bare `character`, quoted identifiers, and all other spellings
/// untouched while preserving `[]` array suffixes and `(n)` precision modifiers.
pub fn shorten_pg_type(ty: &str) -> String {
    let trimmed = ty.trim();
    if trimmed.is_empty() || trimmed.contains('"') || trimmed.contains('\'') {
        return trimmed.to_string();
    }

    let mut base = trimmed;
    let mut array_count = 0usize;
    while let Some(prefix) = base.strip_suffix("[]") {
        array_count += 1;
        base = prefix.trim_end();
    }
    let arrays = "[]".repeat(array_count);

    let collapsed = collapse_ws(base);
    let lower = collapsed.to_ascii_lowercase();

    if let Some((prefix, with_tz)) = lower
        .strip_suffix(" without time zone")
        .map(|p| (p.trim_end(), false))
        .or_else(|| {
            lower
                .strip_suffix(" with time zone")
                .map(|p| (p.trim_end(), true))
        })
    {
        let (kw, prec) = split_kw_prec(prefix);
        if kw == "timestamp" || kw == "time" {
            let short_kw = match (kw, with_tz) {
                ("timestamp", false) => "timestamp",
                ("timestamp", true) => "timestamptz",
                ("time", false) => "time",
                ("time", true) => "timetz",
                _ => unreachable!(),
            };
            return match prec {
                Some(p) => format!("{short_kw}{p}{arrays}"),
                None => format!("{short_kw}{arrays}"),
            };
        }
    }

    let (kw, prec) = split_kw_prec(&lower);
    let short = match (kw, prec) {
        ("character varying", Some(p)) => Some(format!("varchar{p}{arrays}")),
        ("character varying", None) => Some(format!("varchar{arrays}")),
        ("bit varying", Some(p)) => Some(format!("varbit{p}{arrays}")),
        ("bit varying", None) => Some(format!("varbit{arrays}")),
        ("character", Some(p)) => Some(format!("char{p}{arrays}")),
        _ => None,
    };

    short.unwrap_or_else(|| trimmed.to_string())
}

/// Canonicalizes a PostgreSQL type expression for equality comparisons:
/// shortens `format_type()` spellings, lowercases unquoted keywords/identifiers,
/// strips unnecessary quotes on plain non-reserved lowercase identifiers, and
/// preserves case/quotes on quoted mixed-case or reserved identifiers.
pub fn canonical_pg_type(ty: &str) -> String {
    let short = shorten_pg_type(ty);
    let mut out = String::with_capacity(short.len());
    let mut chars = short.trim().chars().peekable();
    let mut pending_space = false;

    while let Some(c) = chars.next() {
        if c == '"' {
            let mut ident = String::new();
            while let Some(ch) = chars.next() {
                if ch == '"' {
                    if chars.peek() == Some(&'"') {
                        ident.push(chars.next().unwrap());
                    } else {
                        break;
                    }
                } else {
                    ident.push(ch);
                }
            }
            if pending_space && !out.ends_with(['(', ',', '.', '[']) && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            if is_bare_pg_name(&ident) {
                out.push_str(&ident);
            } else {
                out.push('"');
                for ch in ident.chars() {
                    if ch == '"' {
                        out.push('"');
                    }
                    out.push(ch);
                }
                out.push('"');
            }
            continue;
        }
        if c == '\'' {
            if pending_space && !out.ends_with(['(', ',', '.', '[']) && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            out.push('\'');
            while let Some(ch) = chars.next() {
                out.push(ch);
                if ch == '\'' {
                    if chars.peek() == Some(&'\'') {
                        out.push(chars.next().unwrap());
                    } else {
                        break;
                    }
                }
            }
            continue;
        }
        if c.is_ascii_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if matches!(c, '(' | ')' | ',' | '.' | '[' | ']') {
            pending_space = false;
            out.push(c);
            continue;
        }
        if pending_space && !out.ends_with(['(', ',', '.', '[']) && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        out.push(c.to_ascii_lowercase());
    }

    out
}

/// Returns `true` when two PostgreSQL type spellings denote the same type.
pub fn same_pg_type(a: &str, b: &str) -> bool {
    canonical_pg_type(a) == canonical_pg_type(b)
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
    fn pg_user_types_query_targets_extensions_and_user_types() {
        let sql = pg_user_types_sql();
        let lower = sql.to_ascii_lowercase();
        assert!(lower.contains("n.nspname::text"));
        assert!(lower.contains("t.typname::text"));
        assert!(lower.contains("t.typtype::text"));
        assert!(lower.contains("e.extname::text"));
        assert!(lower.contains("pg_type"));
        assert!(lower.contains("pg_namespace"));
        assert!(lower.contains("pg_extension"));
        assert!(lower.contains("pg_opclass"));
        assert!(lower.contains("typtype in ('b','c','d','e','r')"));
        assert!(lower.contains("pg_catalog"));
        assert!(lower.contains("information_schema"));
        assert!(lower.contains("order by (e.oid is null), 4, 1, 2"));
    }

    #[test]
    fn shorten_pg_type_handles_aliases_precision_arrays_and_quoted_names() {
        let cases = [
            ("timestamp without time zone", "timestamp"),
            ("timestamp(6) without time zone", "timestamp(6)"),
            ("timestamp with time zone", "timestamptz"),
            ("timestamp(3) with time zone", "timestamptz(3)"),
            ("time without time zone", "time"),
            ("time(0) without time zone", "time(0)"),
            ("time with time zone", "timetz"),
            ("time(4) with time zone", "timetz(4)"),
            ("character varying", "varchar"),
            ("character varying(255)", "varchar(255)"),
            ("character(10)", "char(10)"),
            ("character", "character"),
            ("character[]", "character[]"),
            ("character(10)[]", "char(10)[]"),
            ("bit varying", "varbit"),
            ("bit varying(16)", "varbit(16)"),
            ("timestamp without time zone[]", "timestamp[]"),
            ("timestamp(6) with time zone[]", "timestamptz(6)[]"),
            ("character varying(64)[][]", "varchar(64)[][]"),
            ("bit varying(8)[]", "varbit(8)[]"),
            ("\"character varying\"", "\"character varying\""),
            ("\"sales\".\"mood\"", "\"sales\".\"mood\""),
            ("double precision", "double precision"),
            ("integer[]", "integer[]"),
        ];
        for (input, want) in cases {
            assert_eq!(shorten_pg_type(input), want, "input={input:?}");
        }
    }

    #[test]
    fn same_pg_type_matches_short_long_and_redundant_quotes_but_not_mixed_case() {
        assert!(same_pg_type("character varying(255)", "varchar(255)"));
        assert!(same_pg_type("VARCHAR(255)", "character varying(255)"));
        assert!(same_pg_type(
            "timestamp(6) with time zone[]",
            "timestamptz(6)[]"
        ));
        assert!(same_pg_type("character(5)", "char(5)"));
        assert!(same_pg_type("bit varying(12)", "varbit(12)"));
        assert!(same_pg_type("sales.mood", r#""sales"."mood""#));
        assert!(same_pg_type("SALES.MOOD", r#""sales"."mood""#));
        assert!(same_pg_type("sales.mood[]", r#""sales"."mood"[]"#));

        assert!(!same_pg_type(r#""Mood""#, "mood"));
        assert!(!same_pg_type(r#""Mood""#, "Mood"));
        assert!(!same_pg_type(r#""char""#, "char"));
        assert!(same_pg_type(r#""char""#, r#""char""#));
        assert!(!same_pg_type("character", "char(1)"));
        assert!(!same_pg_type("varchar(100)", "varchar(255)"));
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
        assert_eq!(format_pg_user_type("sales", "mood", &dquote), "sales.mood");
        assert_eq!(
            format_pg_user_type("billing", "currency", &dquote),
            "billing.currency"
        );
        assert_eq!(
            format_pg_user_type("billing", "Currency", &dquote),
            r#"billing."Currency""#
        );
        assert_eq!(
            format_pg_user_type("custom", "status", &dquote),
            "custom.status"
        );
        assert_eq!(
            format_pg_user_type("public", "time", &dquote),
            r#"public."time""#
        );
        assert_eq!(
            format_pg_user_type("values", "mood", &dquote),
            r#""values".mood"#
        );
    }
}
