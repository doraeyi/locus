//! "Compare structure" in the object tree: what differs between the tables of
//! two schemas, possibly on two connections (local copy vs Production, before
//! vs after a migration). Only names and column facts the catalog already reads
//! (`Catalog::schema_columns`) are compared: tables, columns, type, NULL and
//! primary key. Column order, indexes, foreign keys and defaults are not.
//!
//! Names match without regard to case (MySQL on Windows folds them, Postgres
//! does not); types match without regard to case and spacing. Two engines name
//! the same type differently (`INTEGER` vs `int`), and that shows as a change.

use crate::connection::db::ColumnInfo;
use rust_i18n::t;
use std::collections::BTreeMap;

/// The differences between schema A (the base the user picked first) and B.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaDiff {
    /// Tables only A has, sorted by name.
    pub only_a: Vec<String>,
    /// Tables only B has, sorted by name.
    pub only_b: Vec<String>,
    /// Tables both have whose columns differ, sorted by name.
    pub changed: Vec<TableDiff>,
    /// Tables both have with the same columns.
    pub same: usize,
}

/// One table both schemas have, with the columns that differ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableDiff {
    /// The name as A spells it.
    pub table: String,
    pub only_a: Vec<ColumnInfo>,
    pub only_b: Vec<ColumnInfo>,
    /// Columns both have, as (A, B), where type, NULL or primary key differ.
    pub changed: Vec<(ColumnInfo, ColumnInfo)>,
}

/// What a line of the report is about, for its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Heading,
    Table,
    OnlyA,
    OnlyB,
    Changed,
    Note,
}

/// One line of the report: `indent` levels of two spaces, then `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub kind: LineKind,
    pub indent: usize,
    pub text: String,
}

/// Lower case with runs of whitespace as one space: `VARCHAR( 255 )` and
/// `varchar(255)` are not the same text but are the same type.
fn norm_type(t: &str) -> String {
    let lower = t.to_lowercase();
    let mut out = String::with_capacity(lower.len());
    for w in lower.split_whitespace() {
        let glue = !out.is_empty()
            && !out.ends_with('(')
            && !out.ends_with(',')
            && !w.starts_with('(')
            && !w.starts_with(')')
            && !w.starts_with(',');
        if glue {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

fn by_name<T>(items: impl IntoIterator<Item = (String, T)>) -> BTreeMap<String, (String, T)> {
    items
        .into_iter()
        .map(|(n, v)| (n.to_lowercase(), (n, v)))
        .collect()
}

fn column_differs(a: &ColumnInfo, b: &ColumnInfo) -> bool {
    norm_type(&a.type_name) != norm_type(&b.type_name)
        || a.nullable != b.nullable
        || a.primary_key != b.primary_key
}

fn compare_table(table: &str, a: &[ColumnInfo], b: &[ColumnInfo]) -> Option<TableDiff> {
    let ca = by_name(a.iter().map(|c| (c.name.clone(), c)));
    let cb = by_name(b.iter().map(|c| (c.name.clone(), c)));
    // Columns in A's order (the order the table was written in), then B's extras in B's order.
    let only_a: Vec<ColumnInfo> = a
        .iter()
        .filter(|c| !cb.contains_key(&c.name.to_lowercase()))
        .cloned()
        .collect();
    let only_b: Vec<ColumnInfo> = b
        .iter()
        .filter(|c| !ca.contains_key(&c.name.to_lowercase()))
        .cloned()
        .collect();
    let changed: Vec<(ColumnInfo, ColumnInfo)> = a
        .iter()
        .filter_map(|x| {
            let (_, y) = cb.get(&x.name.to_lowercase())?;
            column_differs(x, y).then(|| (x.clone(), (*y).clone()))
        })
        .collect();
    (!only_a.is_empty() || !only_b.is_empty() || !changed.is_empty()).then(|| TableDiff {
        table: table.to_string(),
        only_a,
        only_b,
        changed,
    })
}

/// Compares the tables of A with those of B (`SchemaColumns::tables` of each side).
pub fn compare(a: &[(String, Vec<ColumnInfo>)], b: &[(String, Vec<ColumnInfo>)]) -> SchemaDiff {
    let ta = by_name(a.iter().map(|(n, c)| (n.clone(), c)));
    let tb = by_name(b.iter().map(|(n, c)| (n.clone(), c)));
    let mut d = SchemaDiff::default();
    for (key, (name, cols)) in &ta {
        match tb.get(key) {
            None => d.only_a.push(name.clone()),
            Some((_, other)) => match compare_table(name, cols, other) {
                Some(t) => d.changed.push(t),
                None => d.same += 1,
            },
        }
    }
    d.only_b = tb
        .iter()
        .filter(|(k, _)| !ta.contains_key(*k))
        .map(|(_, (n, _))| n.clone())
        .collect();
    d
}

fn yes_no(v: bool) -> String {
    if v {
        t!("schema_compare.yes")
    } else {
        t!("schema_compare.no")
    }
    .into_owned()
}

fn column_text(c: &ColumnInfo) -> String {
    format!("{} {}", c.name, c.type_name)
}

impl SchemaDiff {
    /// Nothing differs.
    pub fn is_empty(&self) -> bool {
        self.only_a.is_empty() && self.only_b.is_empty() && self.changed.is_empty()
    }

    /// The report the dialog shows and "Copy as text" copies. `truncated` is
    /// true when a side had more columns than the catalog read allows.
    pub fn report(&self, truncated: bool) -> Vec<Line> {
        let line = |kind, indent, text: String| Line { kind, indent, text };
        let mut out = Vec::new();
        if truncated {
            out.push(line(
                LineKind::Note,
                0,
                t!("schema_compare.truncated").into_owned(),
            ));
        }
        if self.is_empty() {
            out.push(line(
                LineKind::Note,
                0,
                t!("schema_compare.identical", n = self.same.to_string()).into_owned(),
            ));
            return out;
        }
        let mut tables = |key: &str, names: &[String], kind| {
            if names.is_empty() {
                return;
            }
            let n = names.len().to_string();
            out.push(line(LineKind::Heading, 0, t!(key, n = n).into_owned()));
            out.extend(names.iter().map(|t| line(kind, 1, t.clone())));
        };
        tables(
            "schema_compare.only_a_tables",
            &self.only_a,
            LineKind::OnlyA,
        );
        tables(
            "schema_compare.only_b_tables",
            &self.only_b,
            LineKind::OnlyB,
        );
        if !self.changed.is_empty() {
            let n = self.changed.len().to_string();
            out.push(line(
                LineKind::Heading,
                0,
                t!("schema_compare.changed_tables", n = n).into_owned(),
            ));
        }
        for td in &self.changed {
            out.push(line(LineKind::Table, 1, td.table.clone()));
            for c in &td.only_a {
                let col = column_text(c);
                let text = t!("schema_compare.only_a_col", col = col).into_owned();
                out.push(line(LineKind::OnlyA, 2, text));
            }
            for c in &td.only_b {
                let col = column_text(c);
                let text = t!("schema_compare.only_b_col", col = col).into_owned();
                out.push(line(LineKind::OnlyB, 2, text));
            }
            for (x, y) in &td.changed {
                let col = x.name.clone();
                if norm_type(&x.type_name) != norm_type(&y.type_name) {
                    let (a, b) = (x.type_name.clone(), y.type_name.clone());
                    let text = t!("schema_compare.type", col = col, a = a, b = b).into_owned();
                    out.push(line(LineKind::Changed, 2, text));
                }
                if x.nullable != y.nullable {
                    let (a, b) = (yes_no(x.nullable), yes_no(y.nullable));
                    let text = t!("schema_compare.nullable", col = col, a = a, b = b).into_owned();
                    out.push(line(LineKind::Changed, 2, text));
                }
                if x.primary_key != y.primary_key {
                    let (a, b) = (yes_no(x.primary_key), yes_no(y.primary_key));
                    let text = t!("schema_compare.pk", col = col, a = a, b = b).into_owned();
                    out.push(line(LineKind::Changed, 2, text));
                }
            }
        }
        if self.same > 0 {
            out.push(line(
                LineKind::Note,
                0,
                t!("schema_compare.same", n = self.same.to_string()).into_owned(),
            ));
        }
        out
    }
}

/// The report as plain text, for the clipboard: two spaces per indent level.
pub fn report_text(lines: &[Line]) -> String {
    lines
        .iter()
        .map(|l| format!("{}{}", "  ".repeat(l.indent), l.text))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, ty: &str) -> ColumnInfo {
        ColumnInfo {
            name: name.into(),
            type_name: ty.into(),
            nullable: true,
            primary_key: false,
        }
    }

    fn pk(name: &str, ty: &str) -> ColumnInfo {
        ColumnInfo {
            nullable: false,
            primary_key: true,
            ..col(name, ty)
        }
    }

    fn table(name: &str, cols: Vec<ColumnInfo>) -> (String, Vec<ColumnInfo>) {
        (name.into(), cols)
    }

    #[test]
    fn same_tables_compare_equal() {
        let a = vec![table(
            "users",
            vec![pk("id", "int"), col("email", "varchar(255)")],
        )];
        let d = compare(&a, &a.clone());
        assert!(d.is_empty());
        assert_eq!(d.same, 1);
    }

    #[test]
    fn tables_only_one_side_has() {
        let a = vec![table("users", vec![]), table("sessions", vec![])];
        let b = vec![table("users", vec![]), table("audit_log", vec![])];
        let d = compare(&a, &b);
        assert_eq!(d.only_a, vec!["sessions"]);
        assert_eq!(d.only_b, vec!["audit_log"]);
        assert_eq!(d.same, 1);
    }

    #[test]
    fn names_match_without_case() {
        let a = vec![table("Users", vec![col("Email", "VARCHAR( 255 )")])];
        let b = vec![table("users", vec![col("email", "varchar(255)")])];
        let d = compare(&a, &b);
        assert!(d.is_empty(), "{d:?}");
    }

    #[test]
    fn added_removed_and_changed_columns() {
        let a = vec![table(
            "users",
            vec![
                pk("id", "int"),
                col("email", "varchar(255)"),
                col("nickname", "varchar(50)"),
            ],
        )];
        let b = vec![table(
            "users",
            vec![
                pk("id", "bigint"),
                ColumnInfo {
                    nullable: false,
                    ..col("email", "varchar(255)")
                },
                col("avatar", "text"),
            ],
        )];
        let d = compare(&a, &b);
        assert_eq!(d.same, 0);
        let t = &d.changed[0];
        assert_eq!(t.table, "users");
        assert_eq!(t.only_a, vec![col("nickname", "varchar(50)")]);
        assert_eq!(t.only_b, vec![col("avatar", "text")]);
        let names: Vec<&str> = t.changed.iter().map(|(x, _)| x.name.as_str()).collect();
        assert_eq!(names, vec!["id", "email"]);
    }

    #[test]
    fn type_spacing_is_not_a_change() {
        assert_eq!(norm_type("DECIMAL(10, 2)"), "decimal(10,2)");
        assert_eq!(norm_type("double  precision"), "double precision");
        assert_eq!(norm_type("varchar( 20 )"), "varchar(20)");
    }

    #[test]
    fn report_lists_every_difference() {
        let a = vec![
            table("users", vec![pk("id", "int"), col("nickname", "text")]),
            table("old", vec![]),
            table("same", vec![]),
        ];
        let b = vec![
            table("users", vec![pk("id", "bigint"), col("avatar", "text")]),
            table("same", vec![]),
        ];
        let text = report_text(&compare(&a, &b).report(false));
        assert_eq!(
            text,
            "Tables only in A (1)\n  old\n\
             Tables with different columns (1)\n  users\n    \
             Only in A: nickname text\n    Only in B: avatar text\n    \
             id: type int → bigint\n\
             1 table(s) are the same."
        );
    }

    #[test]
    fn report_of_equal_schemas_says_so() {
        let a = vec![table("t", vec![])];
        let lines = compare(&a, &a.clone()).report(true);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].kind, LineKind::Note);
        assert!(lines[1].text.contains('1'), "{:?}", lines[1]);
    }
}
