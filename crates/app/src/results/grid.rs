//! The results grid: a `TableDelegate` over a growing `locus_core::connection::db::ResultSet`.
//! Cells are read straight from the columnar batches; nothing is converted to
//! a row-of-strings copy. Staged edits (feature 7) sit beside the result set
//! and are drawn over it; the result set itself is never changed.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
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
mod menu;
mod nav;
mod render;
mod stats;
mod view;

pub use menu::grid_menu;
pub use nav::{FkCtx, GridUp, NavItem};

/// Longest prefix of a cell drawn in the grid; the full value stays in the
/// result set (the value viewer shows all of it).
const MAX_CELL_CHARS: usize = 200;

/// What makes a result editable: one table, all of its primary-key columns.
#[derive(Clone, Debug)]
pub struct EditTarget {
    /// Result column indexes of the primary key, in key order.
    pub key: Vec<usize>,
    /// Quoted `schema.table` and quoted column names (from the driver).
    pub quoted_table: String,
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
        let edited_rows: BTreeSet<usize> = self
            .cells
            .keys()
            .map(|(r, _)| *r)
            .filter(|r| !self.deleted.contains(r))
            .collect();
        edited_rows.len() + self.new_rows.len() + self.deleted.len()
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
    /// Row order after a sort; `None` = arrival order.
    order: Option<Vec<u32>>,
    sort: Option<(usize, ColumnSort)>,
    /// Sorting is off while rows are still arriving.
    pub sortable: bool,
    pub target: Option<EditTarget>,
    /// Shown in one line above a read-only grid (`None` while undecided).
    pub read_only_reason: Option<String>,
    pub staged: Staged,
    editing: Option<(usize, usize, Entity<InputState>, Subscription)>,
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
    /// Column of the last right click (set from `TableEvent::RightClickedCell`): the delegate cannot read its own entity while the table builds the menu.
    pub right_col: usize,
    /// Foreign-key navigation: the single source table of the result and its keys.
    pub fk: Option<FkCtx>,
    /// Messages up to the query tab (open a tab, selection numbers ready).
    pub on_up: Option<Rc<dyn Fn(GridUp, &mut App)>>,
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
            order: None,
            sort: None,
            sortable: false,
            target: None,
            read_only_reason: None,
            staged: Staged::default(),
            editing: None,
            insert_table: String::new(),
            range: None,
            page: None,
            view: None,
            filter: None,
            filter_text: String::new(),
            scan_pos: 0,
            dragging: false,
            right_col: 0,
            fk: None,
            on_up: None,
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
        self.target = None;
        self.read_only_reason = None;
        self.staged = Staged::default();
        self.editing = None;
        self.fk = None;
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

    pub fn editable(&self) -> bool {
        self.target.is_some()
    }

    // ---- staging ---------------------------------------------------------

    pub fn stage(&mut self, r: usize, c: usize, v: Option<String>) {
        match self.source_row(r) {
            Some(src) => {
                let stored = cell_string(self.rs.cell(src, c));
                if stored == v {
                    self.staged.cells.remove(&(src, c));
                } else {
                    self.staged.cells.insert((src, c), v);
                }
            }
            None => {
                let vr = self.view_rows();
                if let Some(row) = self.staged.new_rows.get_mut(r - vr) {
                    row[c] = Some(v);
                }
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
                }
            }
        }
    }

    pub fn discard(&mut self) {
        self.staged = Staged::default();
        self.editing = None;
    }

    /// The statements Apply runs, in order: DELETE, UPDATE, INSERT. Values are
    /// bound parameters, never spliced into the SQL text.
    pub fn statements(&self) -> Vec<Statement> {
        let Some(t) = &self.target else {
            return Vec::new();
        };
        let key_where = |src: usize, params: &mut Vec<Param>| -> String {
            t.key
                .iter()
                .map(|&k| {
                    params.push(to_param(cell_string(self.rs.cell(src, k))));
                    format!("{} = ?", t.quoted_columns[k])
                })
                .collect::<Vec<_>>()
                .join(" AND ")
        };
        let mut out = Vec::new();
        for &src in &self.staged.deleted {
            let mut params = Vec::new();
            let w = key_where(src, &mut params);
            out.push(Statement {
                sql: format!("DELETE FROM {} WHERE {w}", t.quoted_table),
                params,
                expect_one: true,
                check: None,
            });
        }
        let mut by_row: BTreeMap<usize, Vec<(usize, Option<String>)>> = BTreeMap::new();
        for (&(src, c), v) in &self.staged.cells {
            if !self.staged.deleted.contains(&src) {
                by_row.entry(src).or_default().push((c, v.clone()));
            }
        }
        for (src, sets) in by_row {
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
            let w = key_where(src, &mut kp);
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
        if !self.editable()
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
        let input = cx.new(|cx| InputState::new(window, cx).default_value(value));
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
        self.editing = Some((r, c, input, sub));
        cx.notify();
    }

    pub fn commit_edit(&mut self, cx: &mut Context<TableState<Self>>) {
        if let Some((r, c, input, _)) = self.editing.take() {
            let v = input.read(cx).value().to_string();
            // Typing into a NULL cell and leaving it empty keeps NULL.
            let unchanged_null = v.is_empty() && self.value(r, c).is_none();
            if !unchanged_null {
                self.stage(r, c, Some(v));
            }
            cx.emit(TableEvent::ClearSelection);
            cx.notify();
        }
    }

    pub fn cancel_edit(&mut self, cx: &mut Context<TableState<Self>>) -> bool {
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
