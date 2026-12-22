//! SQL Server's data-dictionary SQL for [`crate::dictionary`] and
//! [`crate::struct_sql`]: the `sys` catalog views of the current database, for
//! SQL Server 2012 and later (so lists are joined with `FOR XML PATH`, not
//! `STRING_AGG`). Names are bound, everything is a SELECT, and only the row
//! cap, a `u32`, is part of the text.
//!
//! The server lists only what the account may see. `sys.sql_modules` text is
//! NULL for an encrypted object and without VIEW DEFINITION.

use crate::DbObjectKind;
use crate::Param;
use crate::dictionary::{Stmt, stmt};
use crate::struct_sql::StructStmts;

fn t(s: &str) -> Param {
    Param::Text(s.to_string())
}

/// `sys.objects.type` of the kinds with a stored definition.
fn module_types(kind: DbObjectKind) -> Option<&'static str> {
    Some(match kind {
        DbObjectKind::View => "'V'",
        DbObjectKind::Procedure => "'P', 'PC'",
        DbObjectKind::Function => "'FN', 'IF', 'TF', 'FS', 'FT'",
        DbObjectKind::Trigger => "'TR', 'TA'",
        _ => return None,
    })
}

/// A built-in type with its length or precision, as in a column definition.
/// `name` is the SQL for the type's name, `a` the alias of a row with
/// `max_length`, `precision` and `scale`.
fn sized(name: &str, a: &str) -> String {
    format!(
        "CASE WHEN {name} IN ('varchar', 'char', 'varbinary', 'binary') \
              THEN {name} + '(' + CASE {a}.max_length WHEN -1 THEN 'max' ELSE CAST({a}.max_length AS varchar(10)) END + ')' \
              WHEN {name} IN ('nvarchar', 'nchar') \
              THEN {name} + '(' + CASE {a}.max_length WHEN -1 THEN 'max' ELSE CAST({a}.max_length / 2 AS varchar(10)) END + ')' \
              WHEN {name} IN ('decimal', 'numeric') \
              THEN {name} + '(' + CAST({a}.precision AS varchar(10)) + ',' + CAST({a}.scale AS varchar(10)) + ')' \
              WHEN {name} IN ('datetime2', 'datetimeoffset', 'time') AND {a}.scale <> 7 \
              THEN {name} + '(' + CAST({a}.scale AS varchar(10)) + ')' \
              ELSE {name} END"
    )
}

/// The type of a column or parameter `a` joined to `sys.types ty`.
fn type_of(a: &str) -> String {
    format!(
        "CASE WHEN ty.is_user_defined = 1 THEN QUOTENAME(SCHEMA_NAME(ty.schema_id)) + '.' + QUOTENAME(ty.name) \
         ELSE {} END",
        sized("ty.name", a)
    )
}

/// The rows of `query` (one text column `line` that starts with `sep`) as one text.
fn joined(query: &str, sep_len: usize) -> String {
    format!("STUFF(({query} FOR XML PATH(''), TYPE).value('.', 'nvarchar(max)'), 1, {sep_len}, '')")
}

/// Columns of index `i`, in key order; `quoted` as they stand in a statement.
fn index_columns(quoted: bool, included: bool) -> String {
    let name = if quoted {
        "QUOTENAME(ic_c.name)"
    } else {
        "ic_c.name"
    };
    let (dir, filter, order) = if included {
        ("", "ic.is_included_column = 1", "ic.index_column_id")
    } else {
        (
            " + CASE ic.is_descending_key WHEN 1 THEN ' DESC' ELSE '' END",
            "ic.key_ordinal > 0",
            "ic.key_ordinal",
        )
    };
    joined(
        &format!(
            "SELECT ', ' + {name}{dir} FROM sys.index_columns ic \
             JOIN sys.columns ic_c ON ic_c.object_id = ic.object_id AND ic_c.column_id = ic.column_id \
             WHERE ic.object_id = i.object_id AND ic.index_id = i.index_id AND {filter} ORDER BY {order}"
        ),
        2,
    )
}

/// Objects of one kind (columns: name, parent, detail), with the name column a
/// filter applies to. Binds: schema, then `table` when given.
///
/// Subqueries sit in an APPLY, never in the select list: the caller turns the
/// text from the first ` FROM ` on into a count.
pub(crate) fn list(
    schema: &str,
    table: Option<&str>,
    kind: DbObjectKind,
    cap: u32,
) -> Option<(String, Vec<Param>, &'static str)> {
    use DbObjectKind::*;
    let mut p = vec![t(schema)];
    let of_table = match table {
        Some(x) => {
            p.push(t(x));
            " AND tb.name = ?"
        }
        None => "",
    };
    let (sql, name) = match kind {
        Table | View | Procedure => {
            let ty = match kind {
                Table => "'U'",
                _ => module_types(kind)?,
            };
            (
                format!(
                    "SELECT TOP {cap} o.name, NULL, NULL FROM sys.objects o \
                     WHERE o.schema_id = SCHEMA_ID(?) AND o.type IN ({ty}) AND o.is_ms_shipped = 0 ORDER BY o.name"
                ),
                "o.name",
            )
        }
        Function => (
            format!(
                "SELECT TOP {cap} o.name, NULL, CASE WHEN o.type IN ('IF', 'TF', 'FT') THEN 'table' ELSE {} END \
                 FROM sys.objects o LEFT JOIN sys.parameters r ON r.object_id = o.object_id AND r.parameter_id = 0 \
                 LEFT JOIN sys.types ty ON ty.user_type_id = r.user_type_id \
                 WHERE o.schema_id = SCHEMA_ID(?) AND o.type IN ({}) AND o.is_ms_shipped = 0 ORDER BY o.name",
                type_of("r"),
                module_types(kind)?
            ),
            "o.name",
        ),
        Index => (
            format!(
                "SELECT TOP {cap} i.name, tb.name, CASE i.is_unique WHEN 1 THEN 'UNIQUE ' ELSE '' END + \
                        COALESCE('(' + k.cols + ')', LOWER(i.type_desc)) \
                 FROM sys.indexes i JOIN sys.objects tb ON tb.object_id = i.object_id \
                 CROSS APPLY (SELECT {} AS cols) k \
                 WHERE tb.schema_id = SCHEMA_ID(?){of_table} AND i.type > 0 AND i.is_hypothetical = 0 \
                   AND tb.type IN ('U', 'V') AND tb.is_ms_shipped = 0 ORDER BY tb.name, i.name",
                index_columns(false, false)
            ),
            "i.name",
        ),
        Trigger => (
            format!(
                "SELECT TOP {cap} tr.name, tb.name, CASE tr.is_instead_of_trigger WHEN 1 THEN 'INSTEAD OF ' ELSE 'AFTER ' END + \
                        COALESCE(e.events, '') + CASE tr.is_disabled WHEN 1 THEN ' (disabled)' ELSE '' END \
                 FROM sys.triggers tr JOIN sys.objects tb ON tb.object_id = tr.parent_id \
                 CROSS APPLY (SELECT {} AS events) e \
                 WHERE tb.schema_id = SCHEMA_ID(?){of_table} AND tr.parent_class = 1 AND tr.is_ms_shipped = 0 ORDER BY tr.name",
                joined(
                    "SELECT ' OR ' + te.type_desc FROM sys.trigger_events te WHERE te.object_id = tr.object_id ORDER BY te.type",
                    4
                )
            ),
            "tr.name",
        ),
        Sequence => (
            format!(
                "SELECT TOP {cap} o.name, NULL, NULL FROM sys.sequences o WHERE o.schema_id = SCHEMA_ID(?) ORDER BY o.name"
            ),
            "o.name",
        ),
        Synonym => (
            format!(
                "SELECT TOP {cap} o.name, NULL, o.base_object_name FROM sys.synonyms o \
                 WHERE o.schema_id = SCHEMA_ID(?) ORDER BY o.name"
            ),
            "o.name",
        ),
        Type => (
            format!(
                "SELECT TOP {cap} t.name, NULL, CASE WHEN t.is_table_type = 1 THEN 'table' WHEN t.is_assembly_type = 1 THEN 'CLR' \
                        ELSE {} END \
                 FROM sys.types t WHERE t.schema_id = SCHEMA_ID(?) AND t.is_user_defined = 1 ORDER BY t.name",
                sized("TYPE_NAME(t.system_type_id)", "t")
            ),
            "t.name",
        ),
        _ => return None,
    };
    Some((sql, p, name))
}

/// Parameters of a routine (columns: position, name, mode, type); 0 is what a
/// scalar function returns.
pub(crate) fn routine_params(
    schema: &str,
    kind: DbObjectKind,
    name: &str,
    cap: u32,
) -> Option<Stmt> {
    let types = module_types(kind)?;
    Some(stmt(
        format!(
            "SELECT TOP {cap} CAST(r.parameter_id AS varchar(10)), NULLIF(r.name, ''), \
                    CASE r.is_output WHEN 1 THEN 'OUT' ELSE 'IN' END, {} \
             FROM sys.parameters r JOIN sys.objects o ON o.object_id = r.object_id \
             JOIN sys.types ty ON ty.user_type_id = r.user_type_id \
             WHERE o.schema_id = SCHEMA_ID(?) AND o.name = ? AND o.type IN ({types}) ORDER BY r.parameter_id",
            type_of("r")
        ),
        vec![t(schema), t(name)],
    ))
}

/// The lines between the parentheses of CREATE TABLE for object `o`: columns,
/// keys, checks and foreign keys. A table type takes no constraint names
/// (`named` false).
fn table_body(named: bool) -> String {
    let constraint = |name: &str| {
        if named {
            format!("'CONSTRAINT ' + QUOTENAME({name}) + ' ' + ")
        } else {
            String::new()
        }
    };
    let columns = format!(
        "SELECT 1 AS grp, c.column_id AS ord, CAST(QUOTENAME(c.name) + ' ' AS nvarchar(max)) + \
                CASE WHEN cc.definition IS NOT NULL \
                     THEN 'AS ' + cc.definition + CASE cc.is_persisted WHEN 1 THEN ' PERSISTED' ELSE '' END + \
                          CASE WHEN cc.is_persisted = 1 AND c.is_nullable = 0 THEN ' NOT NULL' ELSE '' END \
                     ELSE {ty} + \
                          CASE WHEN ty.is_user_defined = 0 AND c.collation_name <> CAST(DATABASEPROPERTYEX(DB_NAME(), 'Collation') AS nvarchar(128)) \
                               THEN ' COLLATE ' + c.collation_name ELSE '' END + \
                          CASE WHEN idc.object_id IS NOT NULL \
                               THEN ' IDENTITY(' + CAST(idc.seed_value AS nvarchar(40)) + ',' + CAST(idc.increment_value AS nvarchar(40)) + ')' ELSE '' END + \
                          CASE c.is_rowguidcol WHEN 1 THEN ' ROWGUIDCOL' ELSE '' END + \
                          CASE c.is_nullable WHEN 1 THEN ' NULL' ELSE ' NOT NULL' END + \
                          CASE WHEN dc.definition IS NOT NULL THEN ' ' + {dcn}'DEFAULT ' + dc.definition ELSE '' END \
                END AS line \
         FROM sys.columns c JOIN sys.types ty ON ty.user_type_id = c.user_type_id \
         LEFT JOIN sys.computed_columns cc ON cc.object_id = c.object_id AND cc.column_id = c.column_id \
         LEFT JOIN sys.identity_columns idc ON idc.object_id = c.object_id AND idc.column_id = c.column_id \
         LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id \
         WHERE c.object_id = o.object_id",
        ty = type_of("c"),
        dcn = constraint("dc.name"),
    );
    let keys = format!(
        "SELECT 2, i.index_id, CAST({}'' AS nvarchar(max)) + CASE i.is_primary_key WHEN 1 THEN 'PRIMARY KEY ' ELSE 'UNIQUE ' END + \
                i.type_desc + ' (' + {} + ')' \
         FROM sys.indexes i WHERE i.object_id = o.object_id AND (i.is_primary_key = 1 OR i.is_unique_constraint = 1)",
        constraint("i.name"),
        index_columns(true, false)
    );
    let checks = format!(
        "SELECT 3, ck.object_id, CAST({}'CHECK ' AS nvarchar(max)) + ck.definition \
         FROM sys.check_constraints ck WHERE ck.parent_object_id = o.object_id",
        constraint("ck.name")
    );
    let fk_cols = |side: &str| {
        joined(
            &format!(
                "SELECT ', ' + QUOTENAME(fc.name) FROM sys.foreign_key_columns k \
                 JOIN sys.columns fc ON fc.object_id = k.{side}_object_id AND fc.column_id = k.{side}_column_id \
                 WHERE k.constraint_object_id = fk.object_id ORDER BY k.constraint_column_id"
            ),
            2,
        )
    };
    let fks = format!(
        "SELECT 4, fk.object_id, CAST({}'FOREIGN KEY (' AS nvarchar(max)) + {} + ') REFERENCES ' + \
                QUOTENAME(OBJECT_SCHEMA_NAME(fk.referenced_object_id)) + '.' + QUOTENAME(OBJECT_NAME(fk.referenced_object_id)) + \
                ' (' + {} + ')' + \
                CASE fk.delete_referential_action WHEN 0 THEN '' ELSE ' ON DELETE ' + REPLACE(fk.delete_referential_action_desc, '_', ' ') END + \
                CASE fk.update_referential_action WHEN 0 THEN '' ELSE ' ON UPDATE ' + REPLACE(fk.update_referential_action_desc, '_', ' ') END \
         FROM sys.foreign_keys fk WHERE fk.parent_object_id = o.object_id",
        constraint("fk.name"),
        fk_cols("parent"),
        fk_cols("referenced")
    );
    joined(
        &format!(
            "SELECT ',' + NCHAR(10) + '    ' + x.line \
             FROM ({columns} UNION ALL {keys} UNION ALL {checks} UNION ALL {fks}) x ORDER BY x.grp, x.ord"
        ),
        2,
    )
}

/// The CREATE text of an object (one row, one column).
pub(crate) fn ddl(schema: &str, kind: DbObjectKind, name: &str) -> Option<Stmt> {
    use DbObjectKind::*;
    let qualified = "QUOTENAME(SCHEMA_NAME(o.schema_id)) + '.' + QUOTENAME(o.name)";
    let sql = match kind {
        Table => format!(
            "SELECT CAST('CREATE TABLE ' AS nvarchar(max)) + {qualified} + ' (' + NCHAR(10) + {} + NCHAR(10) + ');' + \
                    COALESCE({}, '') \
             FROM sys.tables o WHERE o.schema_id = SCHEMA_ID(?) AND o.name = ?",
            table_body(true),
            // Indexes that are no constraint come as statements of their own.
            joined(
                &format!(
                    "SELECT NCHAR(10) + NCHAR(10) + 'CREATE ' + CASE i.is_unique WHEN 1 THEN 'UNIQUE ' ELSE '' END + i.type_desc + \
                            ' INDEX ' + QUOTENAME(i.name) + ' ON ' + {qualified} + \
                            COALESCE(' (' + {} + ')', '') + COALESCE(CASE i.type WHEN 6 THEN ' (' ELSE ' INCLUDE (' END + \
                            CASE WHEN i.type <> 5 THEN {} END + ')', '') + \
                            COALESCE(' WHERE ' + i.filter_definition, '') + ';' \
                     FROM sys.indexes i WHERE i.object_id = o.object_id AND i.type IN (1, 2, 5, 6) AND i.is_hypothetical = 0 \
                       AND i.is_primary_key = 0 AND i.is_unique_constraint = 0 ORDER BY i.index_id",
                    index_columns(true, false),
                    index_columns(true, true)
                ),
                0
            )
        ),
        View | Procedure | Function | Trigger => format!(
            "SELECT OBJECT_DEFINITION(o.object_id) FROM sys.objects o \
             WHERE o.schema_id = SCHEMA_ID(?) AND o.name = ? AND o.type IN ({})",
            module_types(kind)?
        ),
        Sequence => format!(
            "SELECT 'CREATE SEQUENCE ' + {qualified} + ' AS ' + {} + ' START WITH ' + CAST(o.start_value AS nvarchar(40)) + \
                    ' INCREMENT BY ' + CAST(o.increment AS nvarchar(40)) + ' MINVALUE ' + CAST(o.minimum_value AS nvarchar(40)) + \
                    ' MAXVALUE ' + CAST(o.maximum_value AS nvarchar(40)) + CASE o.is_cycling WHEN 1 THEN ' CYCLE' ELSE ' NO CYCLE' END + \
                    CASE WHEN o.is_cached = 0 THEN ' NO CACHE' WHEN o.cache_size IS NULL THEN ' CACHE' \
                         ELSE ' CACHE ' + CAST(o.cache_size AS nvarchar(20)) END + ';' \
             FROM sys.sequences o JOIN sys.types ty ON ty.user_type_id = o.user_type_id \
             WHERE o.schema_id = SCHEMA_ID(?) AND o.name = ?",
            // `sys.sequences` has no max_length: only integers and decimals can be here.
            "CASE WHEN ty.is_user_defined = 1 THEN QUOTENAME(SCHEMA_NAME(ty.schema_id)) + '.' + QUOTENAME(ty.name) \
             WHEN ty.name IN ('decimal', 'numeric') THEN ty.name + '(' + CAST(o.precision AS varchar(10)) + ',0)' ELSE ty.name END"
        ),
        Synonym => format!(
            "SELECT 'CREATE SYNONYM ' + {qualified} + ' FOR ' + o.base_object_name + ';' FROM sys.synonyms o \
             WHERE o.schema_id = SCHEMA_ID(?) AND o.name = ?"
        ),
        Type => format!(
            "SELECT CASE WHEN o.is_table_type = 1 \
                         THEN CAST('CREATE TYPE ' AS nvarchar(max)) + {qualified} + ' AS TABLE (' + NCHAR(10) + {} + NCHAR(10) + ');' \
                         WHEN o.is_assembly_type = 0 \
                         THEN 'CREATE TYPE ' + {qualified} + ' FROM ' + {} + CASE o.is_nullable WHEN 1 THEN ' NULL' ELSE ' NOT NULL' END + ';' \
                    END \
             FROM (SELECT b.*, tt.type_table_object_id AS object_id FROM sys.types b \
                   LEFT JOIN sys.table_types tt ON tt.user_type_id = b.user_type_id WHERE b.is_user_defined = 1) o \
             WHERE o.schema_id = SCHEMA_ID(?) AND o.name = ?",
            table_body(false),
            sized("TYPE_NAME(o.system_type_id)", "o")
        ),
        _ => return None,
    };
    Some(stmt(sql, vec![t(schema), t(name)]))
}

/// Users, then roles, of the current database (columns: name, detail).
pub(crate) fn principals(cap: u32) -> Vec<(&'static str, Stmt)> {
    vec![
        (
            "user",
            stmt(
                format!(
                    "SELECT TOP {cap} name, LOWER(REPLACE(type_desc, '_', ' ')) FROM sys.database_principals \
                     WHERE type NOT IN ('R', 'A') AND name NOT IN ('sys', 'INFORMATION_SCHEMA') ORDER BY name"
                ),
                vec![],
            ),
        ),
        (
            "role",
            stmt(
                format!(
                    "SELECT TOP {cap} name, CASE is_fixed_role WHEN 1 THEN 'fixed' END FROM sys.database_principals \
                     WHERE type = 'R' ORDER BY is_fixed_role, name"
                ),
                vec![],
            ),
        ),
    ]
}

/// Groups of (name, value) rows for "Server info".
pub(crate) fn server_info(cap: u32) -> Vec<(&'static str, Stmt)> {
    let prop = |label: &str, name: &str| {
        format!("SELECT '{label}', CAST(SERVERPROPERTY('{name}') AS nvarchar(256))")
    };
    let session =
        |name: &str| format!("SELECT '{name}', CAST(SESSIONPROPERTY('{name}') AS nvarchar(20))");
    vec![
        (
            "server",
            stmt(
                [
                    prop("version", "ProductVersion"),
                    prop("level", "ProductLevel"),
                    prop("edition", "Edition"),
                    prop("server name", "ServerName"),
                    "SELECT 'database', DB_NAME()".into(),
                    "SELECT 'user', USER_NAME()".into(),
                    "SELECT 'compatibility level', CAST(compatibility_level AS nvarchar(10)) FROM sys.databases WHERE database_id = DB_ID()".into(),
                ]
                .join(" UNION ALL "),
                vec![],
            ),
        ),
        (
            "charset",
            stmt(
                format!(
                    "{} UNION ALL SELECT 'database collation', CAST(DATABASEPROPERTYEX(DB_NAME(), 'Collation') AS nvarchar(256))",
                    prop("server collation", "Collation")
                ),
                vec![],
            ),
        ),
        (
            "session variable",
            stmt(
                [
                    "ANSI_NULLS",
                    "ANSI_PADDING",
                    "ANSI_WARNINGS",
                    "ARITHABORT",
                    "CONCAT_NULL_YIELDS_NULL",
                    "NUMERIC_ROUNDABORT",
                    "QUOTED_IDENTIFIER",
                ]
                .map(session)
                .into_iter()
                .chain([
                    "SELECT 'LANGUAGE', @@LANGUAGE".to_string(),
                    "SELECT 'LOCK_TIMEOUT', CAST(@@LOCK_TIMEOUT AS nvarchar(20))".to_string(),
                ])
                .collect::<Vec<_>>()
                .join(" UNION ALL "),
                vec![],
            ),
        ),
        (
            "storage",
            Stmt {
                optional: true,
                ..stmt(
                    format!(
                        "SELECT TOP {cap} name, LOWER(type_desc) + ', ' + CAST(CAST(size AS bigint) * 8 / 1024 AS nvarchar(20)) + ' MB' \
                         FROM sys.database_files ORDER BY file_id"
                    ),
                    vec![],
                )
            },
        ),
    ]
}

/// The reads behind the Structure tab (row layouts: see [`crate::struct_sql`]).
pub(crate) fn structure(schema: &str, table: &str, cap: u32) -> StructStmts {
    let st = || vec![t(schema), t(table)];
    let object = "o.schema_id = SCHEMA_ID(?) AND o.name = ? AND o.type IN ('U', 'V')";
    let fk = |side: &str| {
        stmt(
            format!(
                "SELECT TOP {cap} fk.name, SCHEMA_NAME(p.schema_id), p.name, pc.name, SCHEMA_NAME(r.schema_id), r.name, rc.name, \
                        REPLACE(fk.delete_referential_action_desc, '_', ' '), REPLACE(fk.update_referential_action_desc, '_', ' '), \
                        CAST(k.constraint_column_id AS varchar(10)) \
                 FROM sys.foreign_keys fk JOIN sys.foreign_key_columns k ON k.constraint_object_id = fk.object_id \
                 JOIN sys.tables p ON p.object_id = fk.parent_object_id \
                 JOIN sys.columns pc ON pc.object_id = k.parent_object_id AND pc.column_id = k.parent_column_id \
                 JOIN sys.tables r ON r.object_id = fk.referenced_object_id \
                 JOIN sys.columns rc ON rc.object_id = k.referenced_object_id AND rc.column_id = k.referenced_column_id \
                 WHERE {side}.schema_id = SCHEMA_ID(?) AND {side}.name = ? \
                 ORDER BY p.name, fk.name, k.constraint_column_id"
            ),
            st(),
        )
    };
    StructStmts {
        columns: stmt(
            format!(
                "SELECT TOP {cap} c.name, {}, CASE c.is_nullable WHEN 1 THEN 'Y' ELSE 'N' END, dc.definition, \
                        CASE WHEN EXISTS (SELECT 1 FROM sys.indexes i JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
                                          WHERE i.object_id = c.object_id AND i.is_primary_key = 1 AND ic.column_id = c.column_id) THEN 'Y' ELSE 'N' END, \
                        CASE c.is_identity WHEN 1 THEN 'Y' ELSE 'N' END, CAST(ep.value AS nvarchar(4000)), CAST(c.column_id AS varchar(10)), \
                        'AS ' + cc.definition + CASE cc.is_persisted WHEN 1 THEN ' PERSISTED' ELSE '' END \
                 FROM sys.objects o JOIN sys.columns c ON c.object_id = o.object_id JOIN sys.types ty ON ty.user_type_id = c.user_type_id \
                 LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id \
                 LEFT JOIN sys.computed_columns cc ON cc.object_id = c.object_id AND cc.column_id = c.column_id \
                 LEFT JOIN sys.extended_properties ep ON ep.class = 1 AND ep.major_id = c.object_id AND ep.minor_id = c.column_id \
                                                     AND ep.name = 'MS_Description' \
                 WHERE {object} ORDER BY c.column_id",
                type_of("c")
            ),
            st(),
        ),
        auto: None,
        // The columns of a columnstore index have no key position.
        indexes: stmt(
            format!(
                "SELECT TOP {cap} i.name, c.name, CASE i.is_unique WHEN 1 THEN 'Y' ELSE 'N' END, CASE i.is_primary_key WHEN 1 THEN 'Y' ELSE 'N' END, \
                        i.type_desc, CAST(CASE ic.key_ordinal WHEN 0 THEN ic.index_column_id ELSE ic.key_ordinal END AS varchar(10)) \
                 FROM sys.objects o JOIN sys.indexes i ON i.object_id = o.object_id \
                 JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id \
                 JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id \
                 WHERE {object} AND i.type > 0 AND i.is_hypothetical = 0 AND (ic.key_ordinal > 0 OR i.type IN (5, 6)) \
                 ORDER BY i.name, ic.key_ordinal"
            ),
            st(),
        ),
        fks_out: fk("p"),
        fks_in: fk("r"),
        checks: vec![stmt(
            format!(
                "SELECT TOP {cap} ck.name, ck.definition FROM sys.objects o JOIN sys.check_constraints ck ON ck.parent_object_id = o.object_id \
                 WHERE {object} ORDER BY ck.name"
            ),
            st(),
        )],
    }
}
