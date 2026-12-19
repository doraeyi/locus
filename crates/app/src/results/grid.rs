//! The results grid: a `TableDelegate` over a growing `locus_core::connection::db::ResultSet`.
//! Cells are read straight from the columnar batches; nothing is converted to
//! a row-of-strings copy. Staged edits (feature 7) sit beside the result set
//! and are drawn over it; the result set itself is never changed.

use crate::ui::menu::PopupMenu;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::table::{Column, ColumnSort, TableDelegate, TableEvent, TableState};
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use locus_core::connection::db::{Batch, BatchBuilder, Cell, ColumnMeta, Param, ResultSet};
use locus_core::query::apply::Statement;
use rust_i18n::t;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

mod copy;
mod export;
#[cfg(test)]
mod joinui;
mod menu;
mod nav;
mod render;
mod rowsel;
mod sortcmp;
mod stats;
#[cfg(test)]
mod ui_inspect_tests;
mod valuepop;
mod view;

pub use menu::{MenuEdit, grid_menu, header_menu};
pub use nav::{FkCtx, GridUp, NavItem};
pub use rowsel::GUTTER_W;
use rowsel::{RowId, RowSel};
use valuepop::{CellEdit, EditInput};

/// Longest prefix of a cell drawn in the grid; the full value stays in the
/// result set (the value viewer shows all of it).
const MAX_CELL_CHARS: usize = 200;

/// What makes columns of a result editable: one table and all of its primary-key columns.
/// A single-table result has one target owning every column; a joined result has one per
/// table whose key is in the result.
#[derive(Clone, Debug)]
pub struct EditTarget {
    /// The table as the server names it (unquoted), for the source link.
    pub schema: String,
    pub table: String,
    /// Result columns that belong to this table.
    pub cols: Vec<usize>,
    /// Result column indexes of the primary key, in key order.
    pub key: Vec<usize>,
    /// Table column names of the key, in the same order as `key`.
    pub key_names: Vec<String>,
    /// Quoted `schema.table` (from the driver).
    pub quoted_table: String,
    /// Quoted table column name of each result column (empty for other tables' columns).
    pub quoted_columns: Vec<String>,
}

/// Edits waiting for Apply. Rows are source rows (arrival order), so sorting
/// does not move an edit to another row.
#[derive(Clone, Debug, Default)]
pub struct Staged {
    /// `(source row, column) -> new value` (`None` = NULL).
    pub cells: BTreeMap<(usize, usize), Option<String>>,
    /// New rows; a `None` entry in the outer option = column left to its default.
    pub new_rows: Vec<Vec<Option<Option<String>>>>,
    pub deleted: BTreeSet<usize>,
}

impl Staged {
    pub fn count(&self) -> usize {
        let (edited, deleted, added) = self.counts();
        edited + deleted + added
    }

    /// Rows edited, deleted and added, for the bar above the grid.
    pub fn counts(&self) -> (usize, usize, usize) {
        let edited = self
            .cells
            .keys()
            .map(|(r, _)| *r)
            .filter(|r| !self.deleted.contains(r))
            .collect::<BTreeSet<_>>()
            .len();
        (edited, self.deleted.len(), self.new_rows.len())
    }
}

pub fn param_text(p: &Param) -> String {
    match p {
        Param::Null => "NULL".into(),
        Param::Text(s) => format!("'{}'", s.replace('\'', "''")),
        Param::Bytes(b) => hex(b, usize::MAX),
    }
}

pub struct ResultGrid {
    pub rs: ResultSet,
    widths: Vec<f32>,
    widths_from_data: bool,
    /// Width of the table, the row-number gutter included, as last painted (0 before the first frame).
    table_w: f32,
    /// Row order after a sort; `None` = arrival order.
    order: Option<Vec<u32>>,
    sort: Option<(usize, ColumnSort)>,
    /// Sorting is off while rows are still arriving.
    pub sortable: bool,
    /// Tables whose columns can be edited (empty = none).
    pub targets: Vec<EditTarget>,
    /// The connection takes writes: `targets` may be used for edits, not only for links.
    pub writable: bool,
    /// The result combines several tables: rows cannot be added or deleted, and each
    /// column is edited through its own table's key.
    pub joined: bool,
    /// Joined result: why each column is read-only (`None` = the column is editable).
    pub col_reasons: Vec<Option<String>>,
    /// Joined result: identifier quoting and dialect for the source links.
    pub src_ctx: Option<(
        Rc<dyn Fn(&str) -> String>,
        locus_core::util::copyfmt::Dialect,
    )>,
    /// Shown in one line above a read-only grid (`None` while undecided).
    pub read_only_reason: Option<String>,
    pub staged: Staged,
    /// The cell being edited, or the popup showing a multi-line value (`valuepop.rs`).
    editing: Option<CellEdit>,
    /// The open editor sets its column on every picked row, not just its own cell.
    edit_rows: bool,
    /// Text of the source table for "copy as INSERT" when not editable.
    pub insert_table: String,
    /// Range selection (anchor, end) in display rows / columns.
    pub range: Option<((usize, usize), (usize, usize))>,
    /// Page shown: (first row, page size) over the fetched rows; `None` = all.
    pub page: Option<(usize, usize)>,
    /// Source rows in display order while a sort or a filter is on; `None` = arrival order.
    view: Option<Vec<u32>>,
    /// The row filter (`None` = off), its text, and how far into the candidates it has read.
    filter: Option<locus_core::grid::rowfilter::Filter>,
    pub filter_text: String,
    scan_pos: usize,
    dragging: bool,
    /// Whole rows picked in the row-number gutter (`rowsel.rs`).
    rowsel: RowSel,
    /// Column of the last right click (set from `TableEvent::RightClickedCell`): the delegate cannot read its own entity while the table builds the menu.
    pub right_col: usize,
    /// Foreign-key navigation: one entry per source table of the result (one for a plain
    /// table, one per table of a join) and that schema's keys.
    pub fk: Vec<FkCtx>,
    /// Messages up to the query tab (open a tab, selection numbers ready).
    pub on_up: Option<Rc<dyn Fn(GridUp, &mut App)>>,
    /// Table view: a header sort is an ORDER BY the server runs (column, descending; `None` = off),
    /// sent here instead of reordering the loaded rows. Kept across `reset`.
    pub on_sort: Option<Rc<dyn Fn(Option<(String, bool)>, &mut Window, &mut App)>>,
    sel_job: Option<SelJob>,
    sel_task: Option<Task<()>>,
    /// Numbers of the finished range selection (two or more cells).
    pub sel_summary: Option<locus_core::grid::selstats::Summary>,
    /// Server-side filters and orders of this result (header menu); None = the menu is off (not a plain SELECT).
    pub colview: Option<locus_core::grid::colfilter::ColView>,
    /// Filters saved for this query (enables Reset default filter).
    pub colsaved: bool,
}

struct SelJob {
    r1: usize,
    c0: usize,
    c1: usize,
    next: usize,
    acc: locus_core::grid::selstats::Stats,
}

/// Wait after the last change of the selection before counting (a drag moves it every frame).
const STATS_DELAY: std::time::Duration = std::time::Duration::from_millis(40);

impl ResultGrid {
    pub fn new() -> Self {
        Self {
            rs: ResultSet::new(Vec::new()),
            widths: Vec::new(),
            widths_from_data: false,
            table_w: 0.,
            order: None,
            sort: None,
            sortable: false,
            targets: Vec::new(),
            writable: false,
            joined: false,
            col_reasons: Vec::new(),
            src_ctx: None,
            read_only_reason: None,
            staged: Staged::default(),
            editing: None,
            edit_rows: false,
            insert_table: String::new(),
            range: None,
            page: None,
            view: None,
            filter: None,
            filter_text: String::new(),
            scan_pos: 0,
            dragging: false,
            rowsel: RowSel::default(),
            right_col: 0,
            fk: Vec::new(),
            on_up: None,
            on_sort: None,
            sel_job: None,
            sel_task: None,
            sel_summary: None,
            colview: None,
            colsaved: false,
        }
    }

    pub fn reset(&mut self, columns: Vec<ColumnMeta>) {
        // Header shows name and type: size for both (type text is smaller).
        self.widths = columns
            .iter()
            .map(|c| width_for(c.name.chars().count() + c.type_name.chars().count() * 3 / 4 + 4))
            .collect();
        self.insert_table = columns
            .iter()
            .find_map(|c| {
                c.origin
                    .as_ref()
                    .map(|o| format!("`{}`", o.table.replace('`', "``")))
            })
            .unwrap_or_else(|| "`table`".into());
        self.rs = ResultSet::new(columns);
        self.widths_from_data = false;
        self.order = None;
        self.view = None;
        self.filter = None;
        self.filter_text.clear();
        self.scan_pos = 0;
        self.sort = None;
        self.sortable = false;
        self.targets.clear();
        self.writable = false;
        self.joined = false;
        self.col_reasons.clear();
        self.src_ctx = None;
        self.read_only_reason = None;
        self.staged = Staged::default();
        self.editing = None;
        self.fk.clear();
        self.rowsel = RowSel::default();
        self.sel_job = None;
        self.sel_task = None;
        self.sel_summary = None;
    }

    /// Appends a batch. Returns true when the column layout changed (first
    /// batch: widths are fitted to the data) and the table needs a refresh.
    pub fn push(&mut self, batch: Batch) -> bool {
        let mut relayout = false;
        if !self.widths_from_data && batch.rows() > 0 {
            for (c, w) in self.widths.iter_mut().enumerate() {
                let mut chars = 0usize;
                for r in 0..batch.rows().min(200) {
                    chars = chars.max(match batch.cell(r, c) {
                        Cell::Null => 4,
                        Cell::Text(s) => s.chars().take(60).count(),
                        Cell::Bytes(b) => (b.len() * 2 + 12).min(60),
                    });
                }
                *w = w.max(width_for(chars + 1));
            }
            self.widths_from_data = true;
            relayout = true;
        }
        self.rs.push(batch);
        relayout
    }

    /// User-resized widths, kept across refreshes (and the end of the query).
    pub fn set_widths(&mut self, w: &[Pixels]) {
        for (i, p) in w.iter().enumerate() {
            if let Some(x) = self.widths.get_mut(i) {
                *x = f32::from(*p);
            }
        }
        self.widths_from_data = true;
    }

    /// Source row of display row `r`; `None` for a new (staged) row.
    pub fn source_row(&self, r: usize) -> Option<usize> {
        if r >= self.view_rows() {
            return None;
        }
        let abs = self.page.map(|(s, _)| s).unwrap_or(0) + r;
        Some(match &self.view {
            Some(v) => v.get(abs).map(|x| *x as usize).unwrap_or(abs),
            None => abs,
        })
    }

    /// Value as shown now: staged edit over the stored one. `None` = NULL.
    pub fn value(&self, r: usize, c: usize) -> Option<String> {
        match self.source_row(r) {
            Some(src) => {
                if let Some(v) = self.staged.cells.get(&(src, c)) {
                    return v.clone();
                }
                cell_string(self.rs.cell(src, c))
            }
            None => self
                .staged
                .new_rows
                .get(r - self.view_rows())
                .and_then(|row| row[c].clone().flatten()),
        }
    }

    fn is_binary(&self, r: usize, c: usize) -> bool {
        self.source_row(r)
            .is_some_and(|src| matches!(self.rs.cell(src, c), Cell::Bytes(_)))
    }

    /// Some column can be edited.
    pub fn editable(&self) -> bool {
        self.writable && !self.targets.is_empty()
    }

    /// Rows can be added and deleted: one plain table (a joined result is ambiguous).
    pub fn rows_editable(&self) -> bool {
        self.editable() && !self.joined
    }

    /// The table that column `c` belongs to (among those that have a key in the result).
    pub fn target_of(&self, c: usize) -> Option<&EditTarget> {
        self.targets.iter().find(|t| t.cols.contains(&c))
    }

    /// Cell (`r`, `c`) can be edited. In a joined result the column must belong to a table
    /// with its key in the result, and the row must carry that key (the missing side of an
    /// outer join has none).
    pub fn can_edit(&self, r: usize, c: usize) -> bool {
        match self.source_row(r) {
            Some(src) => self.can_edit_src(src, c),
            None => self.writable && !self.joined && self.target_of(c).is_some(),
        }
    }

    /// `can_edit` for fetched row `src`, on any page.
    pub fn can_edit_src(&self, src: usize, c: usize) -> bool {
        if !self.writable || c >= self.rs.columns().len() {
            return false;
        }
        let Some(t) = self.target_of(c) else {
            return false;
        };
        !self.joined || t.key.iter().all(|&k| self.rs.cell(src, k) != Cell::Null)
    }

    /// Why column `c` of an editable joined result is read-only (`None` = editable).
    pub fn column_reason(&self, c: usize) -> Option<&str> {
        if !self.joined || !self.editable() {
            return None;
        }
        self.col_reasons.get(c)?.as_deref()
    }

    /// Source rows that show the same row of column `c`'s table as `src` does (itself
    /// included): a one-to-many join repeats a row. A plain table has only `src`.
    fn linked_rows(&self, src: usize, c: usize) -> Vec<usize> {
        let Some(t) = self.target_of(c).filter(|_| self.joined) else {
            return vec![src];
        };
        (0..self.rs.rows())
            .filter(|&i| {
                i == src
                    || t.key
                        .iter()
                        .all(|&k| self.rs.cell(i, k) == self.rs.cell(src, k))
            })
            .collect()
    }

    // ---- staging ---------------------------------------------------------

    pub fn stage(&mut self, r: usize, c: usize, v: Option<String>) {
        match self.source_row(r) {
            Some(src) => self.stage_src(src, c, v),
            None => {
                let vr = self.view_rows();
                if let Some(row) = self.staged.new_rows.get_mut(r - vr) {
                    row[c] = Some(v);
                }
            }
        }
    }

    /// Stages `v` for column `c` of fetched row `src` (a value equal to the stored one
    /// drops the change instead).
    pub fn stage_src(&mut self, src: usize, c: usize, v: Option<String>) {
        if self.joined && !self.can_edit_src(src, c) {
            return;
        }
        // A row that a join repeats shows the same new value everywhere.
        for src in self.linked_rows(src, c) {
            let stored = cell_string(self.rs.cell(src, c));
            if stored == v {
                self.staged.cells.remove(&(src, c));
            } else {
                self.staged.cells.insert((src, c), v.clone());
            }
        }
    }

    pub fn add_row(&mut self) -> usize {
        self.staged
            .new_rows
            .push(vec![None; self.rs.columns().len()]);
        self.view_rows() + self.staged.new_rows.len() - 1
    }

    pub fn toggle_delete(&mut self, r: usize) {
        if self.joined {
            return;
        }
        match self.source_row(r) {
            Some(src) => {
                if !self.staged.deleted.remove(&src) {
                    self.staged.deleted.insert(src);
                }
            }
            None => {
                let i = r - self.view_rows();
                if i < self.staged.new_rows.len() {
                    self.staged.new_rows.remove(i);
                    // New rows after it moved up one: their selection would point at the wrong rows.
                    self.clear_row_selection();
                }
            }
        }
    }

    pub fn discard(&mut self) {
        self.staged = Staged::default();
        self.editing = None;
        self.clear_row_selection();
    }

    /// The statements Apply runs, in order: DELETE, UPDATE, INSERT. Values are
    /// bound parameters, never spliced into the SQL text. A joined result only
    /// sends UPDATE statements: each changed row of each table gets one keyed by that
    /// table's primary key, however many result rows repeat it.
    pub fn statements(&self) -> Vec<Statement> {
        if !self.editable() {
            return Vec::new();
        }
        let key_values = |t: &EditTarget, src: usize| -> Vec<Option<String>> {
            t.key
                .iter()
                .map(|&k| cell_string(self.rs.cell(src, k)))
                .collect()
        };
        let key_where = |t: &EditTarget, values: &[Option<String>], params: &mut Vec<Param>| {
            t.key
                .iter()
                .zip(values)
                .map(|(&k, v)| {
                    params.push(to_param(v.clone()));
                    format!("{} = ?", t.quoted_columns[k])
                })
                .collect::<Vec<_>>()
                .join(" AND ")
        };
        let mut out = Vec::new();
        if !self.joined {
            let t = &self.targets[0];
            for &src in &self.staged.deleted {
                let mut params = Vec::new();
                let w = key_where(t, &key_values(t, src), &mut params);
                out.push(Statement {
                    sql: format!("DELETE FROM {} WHERE {w}", t.quoted_table),
                    params,
                    expect_one: true,
                    check: None,
                });
            }
        }
        // One group per (table, key): `(table, key values) -> (column, new value)` in order.
        type Group = (usize, Vec<Option<String>>, Vec<(usize, Option<String>)>);
        let mut groups: Vec<Group> = Vec::new();
        for (&(src, c), v) in &self.staged.cells {
            if !self.joined && self.staged.deleted.contains(&src) {
                continue;
            }
            let Some(ti) = self.targets.iter().position(|t| t.cols.contains(&c)) else {
                continue;
            };
            let key = key_values(&self.targets[ti], src);
            let at = match groups.iter().position(|g| g.0 == ti && g.1 == key) {
                Some(i) => i,
                None => {
                    groups.push((ti, key, Vec::new()));
                    groups.len() - 1
                }
            };
            let sets = &mut groups[at].2;
            match sets.iter_mut().find(|s| s.0 == c) {
                Some(s) => s.1 = v.clone(),
                None => sets.push((c, v.clone())),
            }
        }
        for (ti, key, sets) in groups {
            let t = &self.targets[ti];
            let mut params = Vec::new();
            let set = sets
                .into_iter()
                .map(|(c, v)| {
                    params.push(to_param(v));
                    format!("{} = ?", t.quoted_columns[c])
                })
                .collect::<Vec<_>>()
                .join(", ");
            let mut kp = Vec::new();
            let w = key_where(t, &key, &mut kp);
            params.extend(kp.iter().cloned());
            let check = Some((
                format!("SELECT COUNT(*) FROM {} WHERE {w}", t.quoted_table),
                kp,
            ));
            out.push(Statement {
                sql: format!("UPDATE {} SET {set} WHERE {w}", t.quoted_table),
                params,
                expect_one: true,
                check,
            });
        }
        if self.joined {
            return out;
        }
        let t = &self.targets[0];
        for row in &self.staged.new_rows {
            let mut cols = Vec::new();
            let mut params = Vec::new();
            for (c, v) in row.iter().enumerate() {
                if let Some(v) = v {
                    cols.push(t.quoted_columns[c].clone());
                    params.push(to_param(v.clone()));
                }
            }
            let sql = if cols.is_empty() {
                format!("INSERT INTO {} () VALUES ()", t.quoted_table)
            } else {
                let q = vec!["?"; cols.len()].join(", ");
                format!(
                    "INSERT INTO {} ({}) VALUES ({q})",
                    t.quoted_table,
                    cols.join(", ")
                )
            };
            out.push(Statement {
                sql,
                params,
                expect_one: true,
                check: None,
            });
        }
        out
    }

    // ---- in-place editing --------------------------------------------------

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn start_edit(
        &mut self,
        r: usize,
        c: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        // A plain edit is always one cell, whatever an earlier editor was.
        self.edit_rows = false;
        if !self.can_edit(r, c)
            || r >= self.rows_count_all()
            || c >= self.rs.columns().len()
            || self.is_binary(r, c)
        {
            return;
        }
        if self
            .source_row(r)
            .is_some_and(|s| self.staged.deleted.contains(&s))
        {
            return;
        }
        let value = self.value(r, c).unwrap_or_default();
        // The one-line editor drops line breaks, so a value with some is edited in the popup's
        // multi-line editor, where it stays as it is.
        if valuepop::has_break(&value) {
            self.start_text_edit(r, c, value, window, cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
        // What the editor holds now: the value as it can be shown. Leaving it unchanged stages nothing.
        let initial = input.read(cx).value().to_string();
        let sub = cx.subscribe_in(
            &input,
            window,
            |table, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => {
                    table.delegate_mut().commit_edit(cx);
                    table.focus_handle(cx).focus(window, cx);
                }
                InputEvent::Blur => table.delegate_mut().commit_edit(cx),
                _ => {}
            },
        );
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.editing = Some(CellEdit {
            r,
            c,
            input: EditInput::Line(input),
            initial,
            width: 0.,
            icon: Rc::default(),
            _sub: Some(sub),
        });
        cx.notify();
    }

    /// Ends the edit. Only text that differs from what the editor started with is staged:
    /// leaving a cell as it was (Esc, a click elsewhere, Enter without typing) never marks it modified.
    pub fn commit_edit(&mut self, cx: &mut Context<TableState<Self>>) {
        self.finish_edit(false, cx);
    }

    /// Ends the edit; `force` (Enter in a picked-rows editor) also applies text left as it
    /// was, so the value of one row can be given to all the picked rows.
    fn finish_edit(&mut self, force: bool, cx: &mut Context<TableState<Self>>) {
        let all = std::mem::take(&mut self.edit_rows);
        if all && let Some(edit) = self.editing.take() {
            let v = edit.changed(cx).or_else(|| match &edit.input {
                EditInput::Line(i) if force => Some(i.read(cx).value().to_string()),
                _ => None,
            });
            if let Some(v) = v {
                let keep_null = v.is_empty() && self.value(edit.r, edit.c).is_none();
                if !keep_null {
                    self.set_selected(edit.c, Some(v));
                }
            }
            cx.emit(TableEvent::ClearSelection);
            cx.notify();
            return;
        }
        if let Some(edit) = self.editing.take() {
            if let Some(v) = edit.changed(cx) {
                let (r, c) = (edit.r, edit.c);
                // Typing into a NULL cell and leaving it empty keeps NULL.
                let unchanged_null = v.is_empty() && self.value(r, c).is_none();
                if !unchanged_null {
                    let v = match self.value(r, c) {
                        Some(old) => valuepop::keep_line_endings(&old, &v),
                        None => v,
                    };
                    self.stage(r, c, Some(v));
                }
            }
            cx.emit(TableEvent::ClearSelection);
            cx.notify();
        }
    }

    /// Opens the editor on (`r`, `c`) to set column `c` of every picked row at once:
    /// Enter applies the text to all of them (even unchanged), Esc leaves them as they are.
    pub fn start_edit_rows(
        &mut self,
        r: usize,
        c: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        self.start_edit(r, c, window, cx);
        let Some(edit) = self.editing.as_mut() else {
            return;
        };
        self.edit_rows = true;
        if let EditInput::Line(input) = &edit.input {
            edit._sub = Some(cx.subscribe_in(
                input,
                window,
                |table, _, ev: &InputEvent, window, cx| match ev {
                    InputEvent::PressEnter { .. } => {
                        table.delegate_mut().finish_edit(true, cx);
                        table.focus_handle(cx).focus(window, cx);
                    }
                    InputEvent::Blur => table.delegate_mut().commit_edit(cx),
                    _ => {}
                },
            ));
        }
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<TableState<Self>>) -> bool {
        self.edit_rows = false;
        let was = self.editing.take().is_some();
        if was {
            cx.notify();
        }
        was
    }
}

fn to_param(v: Option<String>) -> Param {
    match v {
        None => Param::Null,
        Some(s) => Param::Text(s),
    }
}

fn csv_field(v: Option<String>) -> String {
    match v {
        None => String::new(),
        Some(s) if s.contains([',', '"', '\n', '\r']) => format!("\"{}\"", s.replace('"', "\"\"")),
        Some(s) => s,
    }
}

pub fn cell_string(cell: Cell<'_>) -> Option<String> {
    match cell {
        Cell::Null => None,
        Cell::Text(s) => Some(s.to_string()),
        Cell::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
    }
}

pub fn hex(b: &[u8], max: usize) -> String {
    locus_core::util::hexfmt::prefixed(b, max)
}

/// The first `keep` rows of `batch` as a new batch (row limit).
pub fn truncate_batch(batch: &Batch, keep: usize) -> Batch {
    let mut b = BatchBuilder::new(batch.columns());
    for r in 0..keep.min(batch.rows()) {
        for c in 0..batch.columns() {
            b.push(match batch.cell(r, c) {
                Cell::Null => None,
                Cell::Text(s) => Some(s.as_bytes()),
                Cell::Bytes(x) => Some(x),
            });
        }
        b.end_row();
    }
    b.finish()
}

fn width_for(chars: usize) -> f32 {
    (chars as f32 * 8.0 + 20.0).clamp(64.0, 360.0)
}

pub enum Display {
    Null,
    Text(SharedString),
    /// Hex prefix and byte length.
    Binary(SharedString, usize),
}

pub fn cell_display(cell: Cell<'_>) -> Display {
    match cell {
        Cell::Null => Display::Null,
        Cell::Text(s) => Display::Text(short(s)),
        Cell::Bytes(b) => Display::Binary(hex(b, 16).into(), b.len()),
    }
}

fn short(s: &str) -> SharedString {
    let line = s.split(['\n', '\r']).next().unwrap_or("");
    let mut out = match line.char_indices().nth(MAX_CELL_CHARS) {
        Some((i, _)) => format!("{}…", &line[..i]),
        None => line.to_string(),
    };
    if line.len() < s.len() && !out.ends_with('…') {
        out.push('…');
    }
    out.into()
}

fn null_badge(cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .px_1()
        .rounded_sm()
        .bg(theme.muted)
        .text_xs()
        .italic()
        .text_color(theme.muted_foreground)
        .child(t!("grid.null").to_string())
        .into_any_element()
}

/// A read-only dialog with the whole value (Text / JSON / Hex / Image views).
pub fn open_viewer(g: &ResultGrid, r: usize, c: usize, window: &mut Window, cx: &mut App) {
    let Some(col) = g.rs.columns().get(c) else {
        return;
    };
    let title = t!("viewer.title", column = col.name.clone()).into_owned();
    let bytes = match g.source_row(r).map(|src| (src, g.rs.cell(src, c))) {
        Some((src, Cell::Bytes(b))) if !g.staged.cells.contains_key(&(src, c)) => Some(b.to_vec()),
        _ => None,
    };
    let (text, is_null) = match (&bytes, g.value(r, c)) {
        (Some(b), _) => (String::from_utf8_lossy(b).into_owned(), false),
        (None, Some(s)) => (s, false),
        (None, None) => (String::new(), true),
    };
    crate::viewer::open(
        crate::viewer::ViewerInput {
            title,
            is_null,
            bytes,
            text,
            type_name: col.type_name.clone(),
        },
        window,
        cx,
    );
}

impl ResultGrid {
    /// Normalised range: rows and columns, inclusive.
    pub fn range_bounds(
        &self,
    ) -> Option<(
        std::ops::RangeInclusive<usize>,
        std::ops::RangeInclusive<usize>,
    )> {
        let ((r0, c0), (r1, c1)) = self.range?;
        Some((r0.min(r1)..=r0.max(r1), c0.min(c1)..=c0.max(c1)))
    }

    fn in_range(&self, r: usize, c: usize) -> bool {
        match self.range_bounds() {
            // A single cell is the table's own selection; only ranges are tinted.
            Some((rs, cs)) => {
                (rs.start() != rs.end() || cs.start() != cs.end())
                    && rs.contains(&r)
                    && cs.contains(&c)
            }
            None => false,
        }
    }

    /// TSV of the range selection, if it covers more than one cell.
    pub fn copy_range(&self) -> Option<String> {
        let (rs, cs) = self.range_bounds()?;
        if rs.start() == rs.end() && cs.start() == cs.end() {
            return None;
        }
        let rows: Vec<usize> = rs.collect();
        Some(self.copy_rows_tsv(&rows, *cs.start()..*cs.end() + 1))
    }

    /// Shift+arrow: moves the range end, starting from `from` when there is none.
    pub fn extend_range(&mut self, from: (usize, usize), dr: isize, dc: isize) -> (usize, usize) {
        let (a, e) = self.range.unwrap_or((from, from));
        let rows = self.rows_count_all().max(1) as isize;
        let cols = self.rs.columns().len().max(1) as isize;
        let end = (
            (e.0 as isize + dr).clamp(0, rows - 1) as usize,
            (e.1 as isize + dc).clamp(0, cols - 1) as usize,
        );
        self.range = Some((a, end));
        end
    }
}

impl ResultGrid {
    /// Table view: shows `order` (the view's ORDER BY) as the header's sort arrow.
    pub fn show_server_order(&mut self, order: Option<&(String, bool)>) {
        self.order = None;
        self.sort = order.and_then(|(name, desc)| {
            let c = self.rs.columns().iter().position(|c| &c.name == name)?;
            Some((
                c,
                if *desc {
                    ColumnSort::Descending
                } else {
                    ColumnSort::Ascending
                },
            ))
        });
    }

    #[cfg(test)]
    pub fn sort_state(&self) -> (Option<(usize, ColumnSort)>, bool) {
        (self.sort, self.order.is_some())
    }
}

#[cfg(test)]
mod join_tests {
    // Not `super::*`: that brings in gpui's own `test` attribute.
    use super::{EditTarget, ResultGrid};
    use locus_core::connection::db::{BatchBuilder, ColumnMeta, Param};

    fn meta(name: &str) -> ColumnMeta {
        ColumnMeta {
            name: name.into(),
            type_name: "INT".into(),
            nullable: None,
            origin: None,
        }
    }

    fn target(table: &str, cols: &[usize], key: usize, names: &[&str]) -> EditTarget {
        let mut quoted_columns = vec![String::new(); 4];
        for (&c, n) in cols.iter().zip(names) {
            quoted_columns[c] = format!("`{n}`");
        }
        EditTarget {
            schema: "shop".into(),
            table: table.into(),
            cols: cols.to_vec(),
            key: vec![key],
            key_names: vec!["id".into()],
            quoted_table: format!("`shop`.`{table}`"),
            quoted_columns,
        }
    }

    /// `SELECT o.id, o.total, c.id, c.name FROM orders o JOIN customers c ...`: orders 1 and 2
    /// belong to customer 7, order 3 to customer 8 (the second has no row on the right).
    fn joined() -> ResultGrid {
        let mut g = ResultGrid::new();
        g.reset(["id", "total", "cid", "name"].map(meta).to_vec());
        let rows: [[Option<&str>; 4]; 4] = [
            [Some("1"), Some("10"), Some("7"), Some("Ann")],
            [Some("2"), Some("20"), Some("7"), Some("Ann")],
            [Some("3"), Some("30"), Some("8"), Some("Bob")],
            [Some("4"), Some("40"), None, None],
        ];
        let mut b = BatchBuilder::new(4);
        for row in rows {
            for v in row {
                b.push(v.map(str::as_bytes));
            }
            b.end_row();
        }
        g.push(b.finish());
        g.targets = vec![
            target("orders", &[0, 1], 0, &["id", "total"]),
            target("customers", &[2, 3], 2, &["id", "name"]),
        ];
        g.writable = true;
        g.joined = true;
        g
    }

    fn text(p: &Param) -> &str {
        match p {
            Param::Text(s) => s,
            _ => "<not text>",
        }
    }

    #[test]
    fn an_edit_across_two_tables_updates_each_through_its_own_key() {
        let mut g = joined();
        g.stage(2, 1, Some("35".into()));
        g.stage(2, 3, Some("Bobby".into()));
        let s = g.statements();
        assert_eq!(s.len(), 2);
        assert_eq!(
            s[0].sql,
            "UPDATE `shop`.`orders` SET `total` = ? WHERE `id` = ?"
        );
        assert_eq!(
            s[0].params.iter().map(text).collect::<Vec<_>>(),
            ["35", "3"]
        );
        assert_eq!(
            s[1].sql,
            "UPDATE `shop`.`customers` SET `name` = ? WHERE `id` = ?"
        );
        assert_eq!(
            s[1].params.iter().map(text).collect::<Vec<_>>(),
            ["Bobby", "8"]
        );
        assert!(s.iter().all(|s| s.expect_one && s.check.is_some()));
    }

    #[test]
    fn columns_of_one_row_in_one_table_share_one_statement() {
        let mut g = joined();
        g.stage(2, 0, Some("30".into()));
        g.stage(2, 1, Some("31".into()));
        g.stage(2, 3, Some("Bobby".into()));
        let s = g.statements();
        assert_eq!(s.len(), 2);
        assert_eq!(
            s[0].sql,
            "UPDATE `shop`.`orders` SET `id` = ?, `total` = ? WHERE `id` = ?"
        );
        assert_eq!(
            s[0].params.iter().map(text).collect::<Vec<_>>(),
            ["30", "31", "3"]
        );
    }

    #[test]
    fn a_row_a_join_repeats_is_changed_once_and_shown_everywhere() {
        let mut g = joined();
        // Customer 7 is on rows 0 and 1: editing the name on row 1 shows on both.
        g.stage(1, 3, Some("Anne".into()));
        assert_eq!(g.value(0, 3).as_deref(), Some("Anne"));
        assert_eq!(g.value(1, 3).as_deref(), Some("Anne"));
        assert_eq!(g.value(2, 3).as_deref(), Some("Bob"));
        let s = g.statements();
        assert_eq!(s.len(), 1);
        assert_eq!(
            s[0].params.iter().map(text).collect::<Vec<_>>(),
            ["Anne", "7"]
        );
        // Typing the stored value back drops the edit on every repeat.
        g.stage(0, 3, Some("Ann".into()));
        assert!(g.statements().is_empty());
    }

    #[test]
    fn rows_cannot_be_added_or_deleted_in_a_join() {
        let mut g = joined();
        assert!(g.editable());
        assert!(!g.rows_editable());
        g.toggle_delete(0);
        g.add_row();
        g.stage(0, 1, Some("11".into()));
        let s = g.statements();
        // The delete and the insert are not sent; the cell edit is.
        assert_eq!(s.len(), 1);
        assert!(s[0].sql.starts_with("UPDATE"));
    }

    #[test]
    fn a_column_without_a_key_in_the_result_or_a_missing_row_is_read_only() {
        let mut g = joined();
        // Only orders has its key in the result.
        g.targets.truncate(1);
        assert!(g.can_edit(0, 1));
        assert!(!g.can_edit(0, 3));
        g.stage(0, 3, Some("x".into()));
        assert!(g.statements().is_empty());
        // The missing side of an outer join (row 3 has no customer): no key, no edit.
        let mut g = joined();
        assert!(g.can_edit(3, 1));
        assert!(!g.can_edit(3, 3));
        g.stage(3, 3, Some("x".into()));
        assert!(g.statements().is_empty());
    }

    #[test]
    fn a_read_only_connection_keeps_the_keys_but_edits_nothing() {
        let mut g = joined();
        g.writable = false;
        assert!(!g.editable());
        assert!(!g.can_edit(0, 1));
        assert!(g.statements().is_empty());
        assert!(g.target_of(3).is_some());
    }

    #[test]
    fn a_single_table_result_still_deletes_updates_and_inserts() {
        let mut g = ResultGrid::new();
        g.reset(["id", "name"].map(meta).to_vec());
        let mut b = BatchBuilder::new(2);
        for (i, n) in [("1", "a"), ("2", "b")] {
            b.push(Some(i.as_bytes()));
            b.push(Some(n.as_bytes()));
            b.end_row();
        }
        g.push(b.finish());
        g.targets = vec![EditTarget {
            schema: "s".into(),
            table: "t".into(),
            cols: vec![0, 1],
            key: vec![0],
            key_names: vec!["id".into()],
            quoted_table: "`s`.`t`".into(),
            quoted_columns: vec!["`id`".into(), "`name`".into()],
        }];
        g.writable = true;
        assert!(g.rows_editable());
        g.toggle_delete(0);
        g.stage(1, 1, Some("z".into()));
        let r = g.add_row();
        g.stage(r, 1, Some("n".into()));
        let sql: Vec<_> = g.statements().into_iter().map(|s| s.sql).collect();
        assert_eq!(
            sql,
            [
                "DELETE FROM `s`.`t` WHERE `id` = ?",
                "UPDATE `s`.`t` SET `name` = ? WHERE `id` = ?",
                "INSERT INTO `s`.`t` (`name`) VALUES (?)",
            ]
        );
    }
}
