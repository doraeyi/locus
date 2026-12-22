//! State model and helpers for the editable Columns grid inside a
//! Structure tab, backed by `locus_core::query::alter_columns`.

use super::type_picker::TypePickerState;
use crate::shell::*;
use locus_core::connection::db::{StructColumn, TableStructure};
use locus_core::query::alter_columns::{
    self, Change, Destructive, EditColumn, Invalid, MysqlCaps, MysqlFlavor, Plan, UnsupportedReason,
};
use locus_core::query::column_types;
use locus_core::util::copyfmt::Dialect;
use std::collections::HashSet;
use std::sync::Arc;

/// Which editable column field a grid cell belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ColField {
    Name,
    Type,
    Nullable,
    Default,
    Comment,
}

/// Visual state of one row relative to the loaded table structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RowMarker {
    Unchanged,
    Added,
    Modified,
    Deleted,
}

/// One working row with a stable domain id (`row_id`) that survives reordering.
#[derive(Clone, Debug)]
pub(crate) struct EditRow {
    pub(crate) id: u64,
    pub(crate) col: EditColumn,
}

/// Active inline cell editor in the Columns grid.
pub(crate) enum ActiveCellEdit {
    Text {
        row_id: u64,
        field: ColField,
        input: Entity<InputState>,
        previous: Option<String>,
        _sub: Subscription,
    },
    Type {
        row_id: u64,
        picker: TypePickerState,
        previous: String,
        _sub: Subscription,
    },
}

/// Per-tab editing state for the Columns section of a Structure tab.
pub(crate) struct ColumnsEditor {
    pub(crate) dialect: Dialect,
    pub(crate) flavor: MysqlFlavor,
    pub(crate) rename_column: bool,
    /// Snapshot of the `TableStructure` this working copy was seeded from.
    pub(crate) orig: Option<Arc<TableStructure>>,
    pub(crate) rows: Vec<EditRow>,
    pub(crate) next_row_id: u64,
    pub(crate) cached_udts: Option<Vec<super::type_picker::PickerEntry>>,
    pub(crate) udt_loading: bool,
    pub(crate) focused_cell: Option<(u64, ColField)>,
    pub(crate) editing: Option<ActiveCellEdit>,
}

impl Default for ColumnsEditor {
    fn default() -> Self {
        Self {
            dialect: Dialect::Mysql,
            flavor: MysqlFlavor::Mysql,
            rename_column: false,
            orig: None,
            rows: Vec::new(),
            next_row_id: 1,
            cached_udts: None,
            udt_loading: false,
            focused_cell: None,
            editing: None,
        }
    }
}

impl ColumnsEditor {
    /// Seeds (or resets) the working copy from `st` unless already seeded from
    /// the exact same `Arc<TableStructure>` pointer and dialect.
    pub(crate) fn ensure_seeded(&mut self, dialect: Dialect, st: &Arc<TableStructure>) {
        if let Some(cur) = &self.orig
            && Arc::ptr_eq(cur, st)
            && self.dialect == dialect
        {
            return;
        }
        self.reseed(dialect, st);
    }

    /// Updates MySQL-family capabilities (`MysqlFlavor` and `RENAME COLUMN`
    /// support) and, if no edits are pending yet, re-seeds the working copy.
    pub(crate) fn set_mysql_caps(&mut self, caps: MysqlCaps) {
        if self.flavor == caps.flavor && self.rename_column == caps.rename_column {
            return;
        }
        let dirty = self.orig.is_some() && self.has_changes();
        self.flavor = caps.flavor;
        self.rename_column = caps.rename_column;
        if !dirty && self.orig.is_some() {
            self.reset_from_orig();
        }
    }

    #[cfg(test)]
    pub(crate) fn set_flavor(&mut self, flavor: MysqlFlavor) {
        self.set_mysql_caps(MysqlCaps::from(flavor));
    }

    pub(crate) fn reseed(&mut self, dialect: Dialect, st: &Arc<TableStructure>) {
        self.dialect = dialect;
        self.orig = Some(st.clone());
        self.reset_from_orig();
    }

    /// Resets the working copy back to `self.orig` ("捨棄 / Discard").
    pub(crate) fn reset_from_orig(&mut self) {
        self.editing = None;
        self.focused_cell = None;
        let cols = self
            .orig
            .as_ref()
            .map(|o| o.columns.as_slice())
            .unwrap_or(&[]);
        let seeded = alter_columns::from_original(self.dialect, self.flavor, cols);
        self.rows = seeded
            .into_iter()
            .map(|col| {
                let id = self.alloc_id();
                EditRow { id, col }
            })
            .collect();
    }

    fn alloc_id(&mut self) -> u64 {
        let id = self.next_row_id;
        self.next_row_id += 1;
        id
    }

    pub(crate) fn edit_columns(&self) -> Vec<EditColumn> {
        self.rows.iter().map(|r| r.col.clone()).collect()
    }

    pub(crate) fn original_columns(&self) -> &[StructColumn] {
        self.orig
            .as_ref()
            .map(|o| o.columns.as_slice())
            .unwrap_or(&[])
    }

    pub(crate) fn orig_col(&self, origin: Option<&str>) -> Option<&StructColumn> {
        let name = origin?;
        self.original_columns().iter().find(|c| c.name == name)
    }

    pub(crate) fn diff(&self) -> Vec<Change> {
        let Some(orig) = &self.orig else {
            return Vec::new();
        };
        alter_columns::diff(
            self.dialect,
            self.flavor,
            &orig.columns,
            &self.edit_columns(),
        )
    }

    pub(crate) fn has_changes(&self) -> bool {
        !self.diff().is_empty()
    }

    pub(crate) fn plan(
        &self,
        schema: &str,
        table: &str,
        quote: &dyn Fn(&str) -> String,
    ) -> Result<Plan, Invalid> {
        alter_columns::plan(
            self.dialect,
            MysqlCaps {
                flavor: self.flavor,
                rename_column: self.rename_column,
            },
            schema,
            table,
            self.original_columns(),
            &self.edit_columns(),
            quote,
        )
    }

    /// Per-row change summary counts (`added`, `modified`, `deleted`) matching `row_marker`.
    pub(crate) fn summary_counts(&self, changes: &[Change]) -> (usize, usize, usize) {
        let mut added = 0;
        let mut modified = 0;
        let mut deleted = 0;
        for row in &self.rows {
            match self.row_marker(row, changes) {
                RowMarker::Added => added += 1,
                RowMarker::Modified => modified += 1,
                RowMarker::Deleted => deleted += 1,
                RowMarker::Unchanged => {}
            }
        }
        (added, modified, deleted)
    }

    pub(crate) fn row_marker(&self, row: &EditRow, changes: &[Change]) -> RowMarker {
        if row.col.deleted {
            return RowMarker::Deleted;
        }
        if row.col.origin.is_none() {
            return RowMarker::Added;
        }
        let orig_name = row.col.origin.as_deref().unwrap_or("");
        let final_name = row.col.name.trim();
        let has_change = changes.iter().any(|c| match c {
            Change::Rename { from, .. } => from == orig_name,
            Change::SetType { column, .. }
            | Change::SetNullable { column, .. }
            | Change::SetDefault { column, .. }
            | Change::SetComment { column, .. }
            | Change::Move { column, .. } => column == final_name,
            Change::Add { .. } | Change::Drop { .. } => false,
        });
        if has_change {
            RowMarker::Modified
        } else {
            RowMarker::Unchanged
        }
    }

    /// Old value to show struck-through in a changed cell, if that specific cell changed.
    pub(crate) fn changed_old_value(
        &self,
        row: &EditRow,
        field: ColField,
        changes: &[Change],
    ) -> Option<String> {
        if row.col.deleted || row.col.origin.is_none() {
            return None;
        }
        let orig_name = row.col.origin.as_deref()?;
        let final_name = row.col.name.trim();
        match field {
            ColField::Name => changes.iter().find_map(|c| match c {
                Change::Rename { from, to } if from == orig_name && to == final_name => {
                    Some(from.clone())
                }
                _ => None,
            }),
            ColField::Type => changes.iter().find_map(|c| match c {
                Change::SetType { column, from, .. } if column == final_name => Some(from.clone()),
                _ => None,
            }),
            ColField::Default => changes.iter().find_map(|c| match c {
                Change::SetDefault { column, from, .. } if column == final_name => {
                    Some(from.clone().unwrap_or_else(|| "—".into()))
                }
                _ => None,
            }),
            ColField::Comment => changes.iter().find_map(|c| match c {
                Change::SetComment { column, from, .. } if column == final_name => {
                    Some(from.clone().unwrap_or_else(|| "—".into()))
                }
                _ => None,
            }),
            ColField::Nullable => None,
        }
    }

    /// Returns a localized reason string when editing `field` on `row` is not
    /// supported for the current dialect or column kind.
    pub(crate) fn disabled_reason(
        &self,
        row: &EditRow,
        field: ColField,
        plan_unsupported: &[UnsupportedReason],
    ) -> Option<String> {
        if row.col.deleted {
            return None;
        }
        let is_existing = row.col.origin.is_some();
        let orig = self.orig_col(row.col.origin.as_deref());

        if self.dialect == Dialect::Mysql
            && is_mysql_generated(orig.and_then(|c| c.extra.as_deref()))
        {
            return Some(unsupported_text(&UnsupportedReason::GeneratedColumn));
        }

        if is_existing && self.dialect == Dialect::Sqlite {
            match field {
                ColField::Type => {
                    return Some(unsupported_text(&UnsupportedReason::NeedsRebuild {
                        what: "type".into(),
                    }));
                }
                ColField::Nullable => {
                    return Some(unsupported_text(&UnsupportedReason::NeedsRebuild {
                        what: "nullable".into(),
                    }));
                }
                ColField::Default => {
                    return Some(unsupported_text(&UnsupportedReason::NeedsRebuild {
                        what: "default".into(),
                    }));
                }
                ColField::Comment => return Some(unsupported_text(&UnsupportedReason::NoComments)),
                ColField::Name => {}
            }
        }

        if is_existing && self.dialect == Dialect::SqlServer {
            if field != ColField::Name && orig.is_some_and(|c| c.extra.is_some()) {
                return Some(unsupported_text(&UnsupportedReason::GeneratedColumn));
            }
            match field {
                ColField::Default => {
                    return Some(unsupported_text(&UnsupportedReason::SqlServerDefault));
                }
                ColField::Comment => return Some(unsupported_text(&UnsupportedReason::NoComments)),
                _ => {}
            }
        }

        // Newly added SQLite / SQL Server columns do not support comments either.
        if field == ColField::Comment
            && matches!(self.dialect, Dialect::Sqlite | Dialect::SqlServer)
        {
            return Some(unsupported_text(&UnsupportedReason::NoComments));
        }

        // Also surface any planner-reported unsupported reason for this row.
        for reason in plan_unsupported {
            let matches_field = matches!(
                (reason, field),
                (UnsupportedReason::SqlServerDefault, ColField::Default)
                    | (UnsupportedReason::NoComments, ColField::Comment)
                    | (UnsupportedReason::GeneratedColumn, _)
            ) || matches!(
                (reason, field),
                (UnsupportedReason::NeedsRebuild { what }, ColField::Type) if what == "type"
            ) || matches!(
                (reason, field),
                (UnsupportedReason::NeedsRebuild { what }, ColField::Nullable) if what == "nullable"
            ) || matches!(
                (reason, field),
                (UnsupportedReason::NeedsRebuild { what }, ColField::Default) if what == "default"
            );
            if matches_field {
                return Some(unsupported_text(reason));
            }
        }

        None
    }

    pub(crate) fn can_reorder_rows(&self) -> bool {
        self.dialect == Dialect::Mysql
    }

    pub(crate) fn can_move_row(&self, row_idx: usize, delta: isize) -> bool {
        if !self.can_reorder_rows() {
            return false;
        }
        let Some(row) = self.rows.get(row_idx) else {
            return false;
        };
        if row.col.deleted {
            return false;
        }
        let orig = self.orig_col(row.col.origin.as_deref());
        if is_mysql_generated(orig.and_then(|c| c.extra.as_deref())) {
            return false;
        }
        let target = row_idx as isize + delta;
        target >= 0 && (target as usize) < self.rows.len()
    }

    pub(crate) fn move_row(&mut self, row_id: u64, delta: isize) -> bool {
        let Some(idx) = self.rows.iter().position(|r| r.id == row_id) else {
            return false;
        };
        if !self.can_move_row(idx, delta) {
            return false;
        }
        let target = (idx as isize + delta) as usize;
        self.rows.swap(idx, target);
        true
    }

    pub(crate) fn toggle_deleted(&mut self, row_id: u64) -> bool {
        let Some(idx) = self.rows.iter().position(|r| r.id == row_id) else {
            return false;
        };
        if self.rows[idx].col.origin.is_none() {
            // Deleting an unsaved newly added row removes it directly.
            self.rows.remove(idx);
            if self.editing.as_ref().is_some_and(|e| e.row_id() == row_id) {
                self.editing = None;
            }
            if self.focused_cell.is_some_and(|(id, _)| id == row_id) {
                self.focused_cell = None;
            }
            return true;
        }
        let now_deleted = !self.rows[idx].col.deleted;
        self.rows[idx].col.deleted = now_deleted;
        if now_deleted && self.editing.as_ref().is_some_and(|e| e.row_id() == row_id) {
            self.editing = None;
        }
        true
    }

    pub(crate) fn toggle_nullable(&mut self, row_id: u64) -> bool {
        let Some(row) = self.rows.iter_mut().find(|r| r.id == row_id) else {
            return false;
        };
        if row.col.deleted {
            return false;
        }
        row.col.nullable = !row.col.nullable;
        true
    }

    pub(crate) fn append_new_row(&mut self) -> u64 {
        let id = self.alloc_id();
        self.rows.push(EditRow {
            id,
            col: EditColumn {
                origin: None,
                name: String::new(),
                type_sql: column_types::default_type(self.dialect).to_string(),
                nullable: true,
                default_sql: None,
                comment: None,
                deleted: false,
            },
        });
        self.focused_cell = Some((id, ColField::Name));
        id
    }

    /// Returns `(row_id, message)` for the first invalid non-deleted row.
    pub(crate) fn first_row_error(&self) -> Option<(u64, String)> {
        let mut seen: HashSet<String> = HashSet::new();
        for row in &self.rows {
            if row.col.deleted {
                continue;
            }
            let name = row.col.name.trim();
            if name.is_empty() {
                return Some((row.id, invalid_text(&Invalid::NoName)));
            }
            if row.col.type_sql.trim().is_empty() {
                return Some((row.id, invalid_text(&Invalid::NoType)));
            }
            if !seen.insert(name.to_ascii_lowercase()) {
                return Some((
                    row.id,
                    invalid_text(&Invalid::DuplicateName(name.to_string())),
                ));
            }
        }
        None
    }
}

impl ActiveCellEdit {
    pub(crate) fn row_id(&self) -> u64 {
        match self {
            Self::Text { row_id, .. } | Self::Type { row_id, .. } => *row_id,
        }
    }

    pub(crate) fn field(&self) -> ColField {
        match self {
            Self::Text { field, .. } => *field,
            Self::Type { .. } => ColField::Type,
        }
    }
}

pub(crate) fn is_mysql_generated(extra: Option<&str>) -> bool {
    let Some(e) = extra else {
        return false;
    };
    let stripped = e.to_ascii_lowercase().replace("default_generated", "");
    stripped.contains("generated")
}

pub(crate) fn default_quote(dialect: Dialect, name: &str) -> String {
    match dialect {
        Dialect::Mysql => format!("`{}`", name.replace('`', "``")),
        Dialect::SqlServer => format!("[{}]", name.replace(']', "]]")),
        _ => format!("\"{}\"", name.replace('"', "\"\"")),
    }
}

pub(crate) fn destructive_text(d: &Destructive) -> String {
    match d {
        Destructive::DropColumn(col) => {
            t!("structure.warn_drop_column", col = col.clone()).into_owned()
        }
        Destructive::ChangeType { column, from, to } => t!(
            "structure.warn_change_type",
            col = column.clone(),
            from = from.clone(),
            to = to.clone()
        )
        .into_owned(),
    }
}

pub(crate) fn unsupported_text(r: &UnsupportedReason) -> String {
    match r {
        UnsupportedReason::NeedsRebuild { what } => {
            t!("structure.unsup_needs_rebuild", what = what.clone()).into_owned()
        }
        UnsupportedReason::NoComments => t!("structure.unsup_no_comments").into_owned(),
        UnsupportedReason::SqlServerDefault => t!("structure.unsup_sqlserver_default").into_owned(),
        UnsupportedReason::GeneratedColumn => t!("structure.unsup_generated").into_owned(),
    }
}

pub(crate) fn invalid_text(inv: &Invalid) -> String {
    match inv {
        Invalid::NoName => t!("structure.err_no_name").into_owned(),
        Invalid::NoType => t!("structure.err_no_type").into_owned(),
        Invalid::DuplicateName(name) => {
            t!("structure.err_duplicate_name", name = name.clone()).into_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn st(cols: Vec<StructColumn>) -> Arc<TableStructure> {
        Arc::new(TableStructure {
            columns: cols,
            ..Default::default()
        })
    }

    fn col(name: &str, ty: &str) -> StructColumn {
        StructColumn {
            name: name.into(),
            type_name: ty.into(),
            nullable: true,
            default: None,
            primary_key: false,
            auto_increment: false,
            comment: None,
            extra: None,
        }
    }

    #[test]
    fn seeding_editing_discarding_and_validation() {
        let mut ed = ColumnsEditor::default();
        let table = st(vec![col("id", "int"), col("name", "varchar(50)")]);
        ed.reseed(Dialect::Mysql, &table);
        assert!(!ed.has_changes());
        assert_eq!(ed.summary_counts(&ed.diff()), (0, 0, 0));

        // Add row has empty name initially -> triggers inline validation error.
        let added_id = ed.append_new_row();
        assert!(ed.has_changes());
        assert_eq!(ed.summary_counts(&ed.diff()), (1, 0, 0));
        assert!(ed.first_row_error().is_some_and(|(id, _)| id == added_id));

        // Giving the added row a duplicate name keeps validation failing.
        ed.rows.last_mut().unwrap().col.name = "ID".into();
        assert!(ed.first_row_error().is_some_and(|(id, _)| id == added_id));

        // Valid name clears validation error.
        ed.rows.last_mut().unwrap().col.name = "email".into();
        assert!(ed.first_row_error().is_none());

        // Delete existing row -> undo restores it; delete added row -> removes it.
        let second_id = ed.rows[1].id;
        assert!(ed.toggle_deleted(second_id));
        assert_eq!(ed.summary_counts(&ed.diff()), (1, 0, 1));
        assert!(ed.toggle_deleted(second_id));
        assert_eq!(ed.summary_counts(&ed.diff()), (1, 0, 0));

        assert!(ed.toggle_deleted(added_id));
        assert!(!ed.has_changes());

        // Modify + discard resets everything.
        ed.rows[1].col.type_sql = "text".into();
        assert_eq!(ed.summary_counts(&ed.diff()), (0, 1, 0));
        ed.reset_from_orig();
        assert!(!ed.has_changes());
        assert_eq!(ed.rows.len(), 2);
    }

    #[test]
    fn dialect_pre_disable_rules() {
        let mut ed = ColumnsEditor::default();
        ed.reseed(Dialect::Sqlite, &st(vec![col("id", "INTEGER")]));
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Name, &[])
                .is_none()
        );
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Type, &[])
                .is_some()
        );
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Nullable, &[])
                .is_some()
        );
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Default, &[])
                .is_some()
        );
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Comment, &[])
                .is_some()
        );

        ed.append_new_row();
        assert!(
            ed.disabled_reason(&ed.rows[1], ColField::Type, &[])
                .is_none()
        );
        assert!(
            ed.disabled_reason(&ed.rows[1], ColField::Comment, &[])
                .is_some()
        );

        ed.reseed(Dialect::SqlServer, &st(vec![col("x", "int")]));
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Type, &[])
                .is_none()
        );
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Default, &[])
                .is_some()
        );
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Comment, &[])
                .is_some()
        );

        let gen_col = StructColumn {
            extra: Some("VIRTUAL GENERATED".into()),
            ..col("g", "varchar(20)")
        };
        ed.reseed(Dialect::Mysql, &st(vec![gen_col]));
        assert!(
            ed.disabled_reason(&ed.rows[0], ColField::Name, &[])
                .is_some()
        );
        assert!(!ed.can_move_row(0, 0));
    }

    #[test]
    fn mariadb_flavor_keeps_unquoted_expression_defaults_and_diff_empty() {
        let mut ed = ColumnsEditor::default();
        ed.set_flavor(MysqlFlavor::MariaDb);
        let mut c_str = col("label", "varchar(20)");
        c_str.default = Some("'abc'".into());
        let mut c_expr = col("token", "varchar(36)");
        c_expr.default = Some("uuid()".into());
        ed.reseed(Dialect::Mysql, &st(vec![c_str, c_expr]));
        assert_eq!(ed.rows[0].col.default_sql.as_deref(), Some("'abc'"));
        assert_eq!(ed.rows[1].col.default_sql.as_deref(), Some("uuid()"));
        assert!(!ed.has_changes());
    }

    #[test]
    fn mysql_caps_version_controls_rename_column_emission() {
        let mut expr = col("token", "varchar(36)");
        expr.nullable = false;
        expr.default = Some("uuid()".into());
        expr.extra = Some("DEFAULT_GENERATED".into());
        let table = st(vec![expr]);

        let mut ed_unknown = ColumnsEditor::default();
        ed_unknown.reseed(Dialect::Mysql, &table);
        ed_unknown.rows[0].col.name = "token_v2".into();
        let p_unknown = ed_unknown
            .plan("s", "t", &|n| default_quote(Dialect::Mysql, n))
            .unwrap();
        assert!(p_unknown.statements[0].contains("CHANGE COLUMN `token` `token_v2`"));

        let mut ed_84 = ColumnsEditor::default();
        ed_84.set_mysql_caps(MysqlCaps::from_version(Some("MySQL 8.4.3")));
        ed_84.reseed(Dialect::Mysql, &table);
        ed_84.rows[0].col.name = "token_v2".into();
        let p_84 = ed_84
            .plan("s", "t", &|n| default_quote(Dialect::Mysql, n))
            .unwrap();
        assert_eq!(
            p_84.statements,
            vec!["ALTER TABLE `s`.`t` RENAME COLUMN `token` TO `token_v2`"]
        );
    }

    #[test]
    fn postgres_short_names_and_equivalence_in_editor() {
        let table = st(vec![
            col("name", "character varying(255)"),
            col("created_at", "timestamp(6) with time zone"),
            col("mood", r#""sales"."mood""#),
            col("mixed", r#""Mood""#),
        ]);
        let mut ed = ColumnsEditor::default();
        ed.reseed(Dialect::Postgres, &table);
        assert_eq!(ed.rows[0].col.type_sql, "varchar(255)");
        assert_eq!(ed.rows[1].col.type_sql, "timestamptz(6)");
        assert!(!ed.has_changes());

        // Switching back to the long spelling or unquoted `sales.mood` stays a no-op.
        ed.rows[0].col.type_sql = "character varying(255)".into();
        ed.rows[1].col.type_sql = "timestamp(6) with time zone".into();
        ed.rows[2].col.type_sql = "sales.mood".into();
        assert!(!ed.has_changes());

        // Changing `"Mood"` to `mood` is a real change.
        ed.rows[3].col.type_sql = "mood".into();
        assert!(ed.has_changes());
        assert_eq!(ed.summary_counts(&ed.diff()), (0, 1, 0));
    }
}
