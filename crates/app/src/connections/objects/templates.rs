//! The CREATE text behind "New …" on a folder of stored code. Only text: the new query tab
//! shows it and nothing is sent.
use locus_core::connection::db::DbObjectKind;
use locus_core::query::types::Dialect;
use locus_core::query::types::routine;

/// A runnable skeleton of `kind` in `schema`, or `None` when the engine has no Source tab for it.
pub(super) fn create_template(d: Dialect, kind: DbObjectKind, schema: &str) -> Option<String> {
    if !routine::editable(d, kind) {
        return None;
    }
    match d {
        Dialect::Mysql => mysql(kind, schema),
        Dialect::Postgres => postgres(kind, schema),
        Dialect::Oracle => oracle(kind, schema),
        Dialect::Mssql => mssql(kind, schema),
    }
}

/// The body holds `;`, so the statement ends at `$$` instead.
fn mysql(kind: DbObjectKind, schema: &str) -> Option<String> {
    let s = format!("`{}`", schema.replace('`', "``"));
    let body = match kind {
        DbObjectKind::Procedure => format!(
            "CREATE PROCEDURE {s}.`new_procedure`(IN p_id INT)
BEGIN
    SELECT p_id;
END"
        ),
        DbObjectKind::Function => format!(
            "CREATE FUNCTION {s}.`new_function`(p_value INT)
RETURNS INT
DETERMINISTIC
BEGIN
    RETURN p_value;
END"
        ),
        DbObjectKind::Trigger => format!(
            "CREATE TRIGGER {s}.`new_trigger`
BEFORE INSERT ON {s}.`table_name`
FOR EACH ROW
BEGIN
    SET NEW.column_name = UPPER(NEW.column_name);
END"
        ),
        DbObjectKind::Event => format!(
            "CREATE EVENT {s}.`new_event`
ON SCHEDULE EVERY 1 DAY
DISABLE
DO
BEGIN
    DELETE FROM {s}.`table_name` WHERE created_at < NOW() - INTERVAL 30 DAY;
END"
        ),
        _ => return None,
    };
    Some(format!("DELIMITER $$\n{body}$$\nDELIMITER ;\n"))
}

fn postgres(kind: DbObjectKind, schema: &str) -> Option<String> {
    let s = format!("\"{}\"", schema.replace('"', "\"\""));
    Some(match kind {
        DbObjectKind::Function => format!(
            "CREATE OR REPLACE FUNCTION {s}.new_function(p_value integer)
RETURNS integer
LANGUAGE plpgsql
AS $$
BEGIN
    RETURN p_value;
END;
$$;
"
        ),
        DbObjectKind::Procedure => format!(
            "CREATE OR REPLACE PROCEDURE {s}.new_procedure(p_id integer)
LANGUAGE plpgsql
AS $$
BEGIN
    RAISE NOTICE 'id: %', p_id;
END;
$$;
"
        ),
        DbObjectKind::Trigger => format!(
            "CREATE OR REPLACE FUNCTION {s}.new_trigger_fn()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    RETURN NEW;
END;
$$;

CREATE TRIGGER new_trigger
BEFORE INSERT ON {s}.table_name
FOR EACH ROW
EXECUTE FUNCTION {s}.new_trigger_fn();
"
        ),
        _ => return None,
    })
}

/// Each unit ends at a line holding only `/`.
fn oracle(kind: DbObjectKind, schema: &str) -> Option<String> {
    let s = format!("\"{}\"", schema.replace('"', "\"\""));
    Some(match kind {
        DbObjectKind::Procedure => format!(
            "CREATE OR REPLACE PROCEDURE {s}.NEW_PROCEDURE(P_ID IN NUMBER)
AS
BEGIN
    DBMS_OUTPUT.PUT_LINE(P_ID);
END NEW_PROCEDURE;
/
"
        ),
        DbObjectKind::Function => format!(
            "CREATE OR REPLACE FUNCTION {s}.NEW_FUNCTION(P_VALUE IN NUMBER)
RETURN NUMBER
AS
BEGIN
    RETURN P_VALUE;
END NEW_FUNCTION;
/
"
        ),
        DbObjectKind::Trigger => format!(
            "CREATE OR REPLACE TRIGGER {s}.NEW_TRIGGER
BEFORE INSERT ON {s}.TABLE_NAME
FOR EACH ROW
BEGIN
    :NEW.COLUMN_NAME := UPPER(:NEW.COLUMN_NAME);
END;
/
"
        ),
        DbObjectKind::Package => format!(
            "CREATE OR REPLACE PACKAGE {s}.NEW_PACKAGE
AS
    PROCEDURE DO_SOMETHING(P_ID IN NUMBER);
END NEW_PACKAGE;
/

CREATE OR REPLACE PACKAGE BODY {s}.NEW_PACKAGE
AS
    PROCEDURE DO_SOMETHING(P_ID IN NUMBER)
    AS
    BEGIN
        DBMS_OUTPUT.PUT_LINE(P_ID);
    END DO_SOMETHING;
END NEW_PACKAGE;
/
"
        ),
        DbObjectKind::Type => format!(
            "CREATE OR REPLACE TYPE {s}.NEW_TYPE AS OBJECT (
    ID NUMBER,
    MEMBER FUNCTION LABEL RETURN VARCHAR2
);
/

CREATE OR REPLACE TYPE BODY {s}.NEW_TYPE
AS
    MEMBER FUNCTION LABEL RETURN VARCHAR2
    AS
    BEGIN
        RETURN 'ID ' || ID;
    END LABEL;
END;
/
"
        ),
        _ => return None,
    })
}

/// Each has to be alone in its batch; `GO` ends that.
fn mssql(kind: DbObjectKind, schema: &str) -> Option<String> {
    let s = format!("[{}]", schema.replace(']', "]]"));
    let body = match kind {
        DbObjectKind::Procedure => format!(
            "CREATE PROCEDURE {s}.[new_procedure]
    @id int
AS
BEGIN
    SET NOCOUNT ON;
    SELECT @id AS id;
END"
        ),
        DbObjectKind::Function => format!(
            "CREATE FUNCTION {s}.[new_function](@value int)
RETURNS int
AS
BEGIN
    RETURN @value;
END"
        ),
        DbObjectKind::Trigger => format!(
            "CREATE TRIGGER {s}.[new_trigger]
ON {s}.[table_name]
AFTER INSERT
AS
BEGIN
    SET NOCOUNT ON;
    SELECT COUNT(*) FROM inserted;
END"
        ),
        _ => return None,
    };
    Some(format!("{body}\nGO\n"))
}

#[cfg(test)]
mod tests {
    use super::create_template;
    use locus_core::connection::db::DbObjectKind as K;
    use locus_core::connection::store::DbKind;
    use locus_core::query::params::{ParamOpts, detect_with};
    use locus_core::query::types::Dialect;
    use locus_core::query::types::{StatementKind, classify_script, routine, split_statements};

    const KINDS: [K; 13] = [
        K::Table,
        K::View,
        K::MaterializedView,
        K::Index,
        K::Sequence,
        K::Procedure,
        K::Function,
        K::Package,
        K::Trigger,
        K::Event,
        K::Synonym,
        K::Type,
        K::Extension,
    ];

    fn parts(sql: &str) -> Vec<&str> {
        split_statements(sql).into_iter().map(|r| &sql[r]).collect()
    }

    #[test]
    fn every_editable_kind_has_a_template_that_runs_as_whole_statements() {
        for (d, db) in [
            (Dialect::Mysql, DbKind::Mysql),
            (Dialect::Postgres, DbKind::Postgres),
            (Dialect::Oracle, DbKind::Oracle),
            (Dialect::Mssql, DbKind::SqlServer),
        ] {
            for kind in KINDS {
                let sql = create_template(d, kind, "app");
                assert_eq!(sql.is_some(), routine::editable(d, kind), "{db:?} {kind:?}");
                let Some(sql) = sql else { continue };
                let two =
                    routine::has_body(d, kind) || (d == Dialect::Postgres && kind == K::Trigger);
                let p = parts(&sql);
                assert_eq!(p.len(), if two { 2 } else { 1 }, "{db:?} {kind:?}: {p:#?}");
                for s in &p {
                    assert!(!s.contains("DELIMITER"), "{db:?} {kind:?}: {s}");
                    assert!(s.starts_with("CREATE "), "{db:?} {kind:?}: {s}");
                    assert!(s.contains("app"), "in the schema: {s}");
                }
                assert!(
                    classify_script(&sql)
                        .iter()
                        .any(|c| c.kind == StatementKind::Ddl),
                    "{db:?} {kind:?} is DDL"
                );
                // Running it does not ask for parameter values (`:NEW`, `$$`).
                let ph = detect_with(&sql, db, &ParamOpts::default());
                assert!(
                    ph.is_empty(),
                    "{db:?} {kind:?}: placeholders in the template"
                );
            }
        }
    }

    #[test]
    fn the_schema_is_quoted_for_the_engine() {
        let my = create_template(Dialect::Mysql, K::Procedure, "a`b").unwrap();
        assert!(
            my.contains("CREATE PROCEDURE `a``b`.`new_procedure`"),
            "{my}"
        );
        assert!(my.starts_with("DELIMITER $$\n") && my.ends_with("END$$\nDELIMITER ;\n"));
        let pg = create_template(Dialect::Postgres, K::Function, "a\"b").unwrap();
        assert!(pg.contains("FUNCTION \"a\"\"b\".new_function"), "{pg}");
        let ms = create_template(Dialect::Mssql, K::Trigger, "a]b").unwrap();
        assert!(ms.contains("ON [a]]b].[table_name]"), "{ms}");
        let ora = create_template(Dialect::Oracle, K::Package, "HR").unwrap();
        assert_eq!(ora.lines().filter(|l| *l == "/").count(), 2);
        assert!(ora.contains("PACKAGE BODY \"HR\".NEW_PACKAGE"));
    }
}
