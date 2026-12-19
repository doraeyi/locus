//! Whole-row selection from the row-number gutter: click picks one row, Shift
//! picks the run from the last clicked row, Ctrl adds or removes one row. The
//! selection is kept by source row (and by index for staged new rows), so a sort
//! or a filter does not move it to other rows, and rows picked on one page stay
//! picked on the next: copy, delete and the context menu act on all of them,
//! shown or not.
use super::*;

/// A selected row: a fetched row by its source index, or a staged new row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RowId {
    Src(usize),
    New(usize),
}

/// Width of the row-number gutter (and of the header cell above it).
pub const GUTTER_W: f32 = 48.;

#[derive(Default)]
pub struct RowSel {
    pub(super) rows: BTreeSet<RowId>,
    /// Row of the last plain or Ctrl click: where a Shift click starts. Kept by
    /// id, so it still means the same row on another page or after a sort.
    pub(super) anchor: Option<RowId>,
    /// The left button went down on the gutter and is still held.
    pub(super) dragging: bool,
}

impl ResultGrid {
    pub fn row_id(&self, r: usize) -> Option<RowId> {
        match self.source_row(r) {
            Some(src) => Some(RowId::Src(src)),
            None => {
                let i = r.checked_sub(self.view_rows())?;
                (i < self.staged.new_rows.len()).then_some(RowId::New(i))
            }
        }
    }

    // A row's position in the whole display order, over every page: the fetched
    // rows the sort / filter lets through, then the staged new rows.

    fn pos_of_display(&self, r: usize) -> usize {
        let vr = self.view_rows();
        if r < vr {
            self.page.map(|(s, _)| s).unwrap_or(0) + r
        } else {
            self.matched() + (r - vr)
        }
    }

    fn pos_of(&self, id: RowId) -> Option<usize> {
        match id {
            RowId::Src(s) => match &self.view {
                Some(v) => v.iter().position(|&x| x as usize == s),
                None => (s < self.rs.rows()).then_some(s),
            },
            RowId::New(i) => (i < self.staged.new_rows.len()).then(|| self.matched() + i),
        }
    }

    fn id_at_pos(&self, p: usize) -> Option<RowId> {
        let m = self.matched();
        if p < m {
            Some(RowId::Src(match &self.view {
                Some(v) => *v.get(p)? as usize,
                None => p,
            }))
        } else {
            let i = p - m;
            (i < self.staged.new_rows.len()).then_some(RowId::New(i))
        }
    }

    pub fn row_selected(&self, r: usize) -> bool {
        self.row_id(r)
            .is_some_and(|id| self.rowsel.rows.contains(&id))
    }

    pub fn rows_selected(&self) -> usize {
        self.rowsel.rows.len()
    }

    /// Picked rows that are not on screen: on another page or hidden by the filter.
    pub fn rows_selected_hidden(&self) -> usize {
        let src = self
            .rowsel
            .rows
            .iter()
            .filter(|id| matches!(id, RowId::Src(_)))
            .count();
        if src == 0 || (self.page.is_none() && self.view.is_none()) {
            return 0;
        }
        // New rows are under every page, so only fetched rows can be off screen.
        let shown = (0..self.view_rows())
            .filter(|&r| self.row_selected(r))
            .count();
        src - shown
    }

    /// Every picked row in display order (across pages); rows hidden by the
    /// filter follow in source order, staged new rows come last.
    pub fn selected_ids(&self) -> Vec<RowId> {
        let sel = &self.rowsel.rows;
        let mut out = Vec::with_capacity(sel.len());
        let is_src = |id: &&RowId| matches!(id, RowId::Src(_));
        match &self.view {
            None => out.extend(sel.iter().filter(is_src)),
            Some(v) => {
                let want = sel.iter().filter(is_src).count();
                for &s in v {
                    if out.len() == want {
                        break;
                    }
                    let id = RowId::Src(s as usize);
                    if sel.contains(&id) {
                        out.push(id);
                    }
                }
                if out.len() < want {
                    let shown: BTreeSet<RowId> = out.iter().copied().collect();
                    out.extend(sel.iter().filter(is_src).filter(|id| !shown.contains(id)));
                }
            }
        }
        out.extend(sel.iter().filter(|id| matches!(id, RowId::New(_))));
        out
    }

    pub fn clear_row_selection(&mut self) {
        self.rowsel = RowSel::default();
    }

    /// A press on the gutter of display row `r`.
    pub fn click_row(&mut self, r: usize, shift: bool, ctrl: bool) {
        let Some(id) = self.row_id(r) else {
            return;
        };
        // Rows and a cell range are two different selections; only one is shown.
        self.range = None;
        self.sel_summary = None;
        // The anchor may be on another page, or gone (filtered out): then this is a plain click.
        let from = self.rowsel.anchor.and_then(|a| self.pos_of(a));
        match (shift, from) {
            (true, Some(a)) => {
                if !ctrl {
                    self.rowsel.rows.clear();
                }
                self.select_run(a, self.pos_of_display(r));
            }
            _ if ctrl => {
                if !self.rowsel.rows.remove(&id) {
                    self.rowsel.rows.insert(id);
                }
                self.rowsel.anchor = Some(id);
            }
            _ => {
                self.rowsel.rows.clear();
                self.rowsel.rows.insert(id);
                self.rowsel.anchor = Some(id);
            }
        }
        self.rowsel.dragging = true;
    }

    /// The pointer moved onto row `r` with the button held: the run from the anchor.
    pub fn drag_row(&mut self, r: usize) -> bool {
        if !self.rowsel.dragging {
            return false;
        }
        let Some(a) = self.rowsel.anchor.and_then(|a| self.pos_of(a)) else {
            return false;
        };
        self.rowsel.rows.clear();
        self.select_run(a, self.pos_of_display(r));
        true
    }

    pub fn end_row_drag(&mut self) {
        self.rowsel.dragging = false;
    }

    /// Picks every row between two positions of the display order, both included.
    fn select_run(&mut self, a: usize, b: usize) {
        for p in a.min(b)..=a.max(b) {
            match self.id_at_pos(p) {
                Some(id) => {
                    self.rowsel.rows.insert(id);
                }
                None => break,
            }
        }
    }

    /// True when every selected fetched row is already marked for deletion (and
    /// there is one): Delete then restores them instead.
    pub fn selection_all_deleted(&self) -> bool {
        let mut any = false;
        for id in &self.rowsel.rows {
            match id {
                RowId::Src(s) if self.staged.deleted.contains(s) => any = true,
                _ => return false,
            }
        }
        any
    }

    /// Marks the selected rows for deletion (or restores them, see
    /// `selection_all_deleted`); selected new rows are dropped. Clears the selection.
    pub fn delete_selected(&mut self) {
        let restore = self.selection_all_deleted();
        let mut new_rows = Vec::new();
        for id in std::mem::take(&mut self.rowsel.rows) {
            match id {
                RowId::Src(s) if restore => {
                    self.staged.deleted.remove(&s);
                }
                RowId::Src(s) => {
                    self.staged.deleted.insert(s);
                }
                RowId::New(i) => new_rows.push(i),
            }
        }
        // Highest first, so the earlier indexes still point at the same rows.
        for i in new_rows.into_iter().rev() {
            if i < self.staged.new_rows.len() {
                self.staged.new_rows.remove(i);
            }
        }
        self.editing = None;
        self.clear_row_selection();
    }

    /// The rows a row item of the context menu on row `r` acts on: every picked
    /// row when `r` is one of them (on other pages too), else `r` alone.
    pub fn menu_rows(&self, r: usize) -> Vec<RowId> {
        if self.row_selected(r) {
            self.selected_ids()
        } else {
            self.row_id(r).into_iter().collect()
        }
    }

    /// `picked` for `grid_menu`: how many rows a right click on row `r` acts on.
    pub fn menu_picked(&self, r: usize) -> usize {
        if self.row_selected(r) {
            self.rows_selected()
        } else {
            0
        }
    }

    /// Name of column `c` (empty past the last column).
    pub fn column_name(&self, c: usize) -> String {
        self.rs
            .columns()
            .get(c)
            .map(|x| x.name.clone())
            .unwrap_or_default()
    }

    /// Stages `v` for column `c` of every picked row (on other pages too). Rows marked for
    /// deletion are left alone. Returns how many rows the value went to.
    pub fn set_selected(&mut self, c: usize, v: Option<String>) -> usize {
        let mut n = 0;
        for id in self.selected_ids() {
            match id {
                RowId::Src(s) if self.staged.deleted.contains(&s) => {}
                RowId::Src(s) => {
                    if self.can_edit_src(s, c) {
                        self.stage_src(s, c, v.clone());
                        n += 1;
                    }
                }
                RowId::New(i) => {
                    if let Some(cell) = self.staged.new_rows.get_mut(i).and_then(|r| r.get_mut(c)) {
                        *cell = Some(v.clone());
                        n += 1;
                    }
                }
            }
        }
        n
    }

    /// TSV of every picked row (all columns), in display order.
    pub fn copy_selected_rows(&self) -> Option<String> {
        let ids = self.selected_ids();
        (!ids.is_empty()).then(|| self.copy_ids_tsv(&ids, 0..self.rs.columns().len()))
    }
}

/// A press on the gutter of display row `r`: picks the row and drops the table's own cell frame,
/// so only the row selection shows.
pub fn pick_row(
    table: &mut TableState<ResultGrid>,
    r: usize,
    shift: bool,
    ctrl: bool,
    cx: &mut Context<TableState<ResultGrid>>,
) {
    table.delegate_mut().click_row(r, shift, ctrl);
    table.clear_selection(cx);
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in gpui's own `test` attribute.
    use super::RowId;
    use crate::results::grid::ResultGrid;
    use locus_core::connection::db::{BatchBuilder, ColumnMeta};

    fn grid(rows: usize) -> ResultGrid {
        let mut g = ResultGrid::new();
        g.reset(vec![ColumnMeta {
            name: "id".into(),
            type_name: "INT".into(),
            nullable: None,
            origin: None,
        }]);
        let mut b = BatchBuilder::new(1);
        for i in 0..rows {
            b.push(Some(i.to_string().as_bytes()));
            b.end_row();
        }
        g.push(b.finish());
        g
    }

    /// The picked rows as source indexes (all tests here keep the arrival order).
    fn ids(g: &ResultGrid) -> Vec<usize> {
        g.selected_ids()
            .into_iter()
            .map(|id| match id {
                RowId::Src(s) => s,
                RowId::New(i) => 1000 + i,
            })
            .collect()
    }

    #[test]
    fn click_shift_and_ctrl() {
        let mut g = grid(10);
        g.click_row(1, false, false);
        assert_eq!(ids(&g), [1]);
        g.click_row(4, true, false);
        assert_eq!(ids(&g), [1, 2, 3, 4]);
        g.click_row(7, false, true);
        assert_eq!(ids(&g), [1, 2, 3, 4, 7]);
        g.click_row(3, false, true);
        assert_eq!(ids(&g), [1, 2, 4, 7]);
        // Shift from the last Ctrl click, without Ctrl: only that run.
        g.click_row(5, true, false);
        assert_eq!(ids(&g), [3, 4, 5]);
        g.click_row(0, false, false);
        assert_eq!(ids(&g), [0]);
    }

    #[test]
    fn drag_selects_the_run_from_the_press() {
        let mut g = grid(10);
        g.click_row(6, false, false);
        assert!(g.drag_row(3));
        assert_eq!(ids(&g), [3, 4, 5, 6]);
        g.end_row_drag();
        assert!(!g.drag_row(9));
    }

    #[test]
    fn a_row_click_clears_the_cell_range() {
        let mut g = grid(5);
        g.range = Some(((0, 0), (2, 0)));
        g.click_row(1, false, false);
        assert!(g.range.is_none());
    }

    #[test]
    fn delete_marks_then_restores() {
        let mut g = grid(5);
        g.click_row(1, false, false);
        g.click_row(3, true, false);
        g.delete_selected();
        assert_eq!(
            g.staged.deleted.iter().copied().collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(g.rows_selected(), 0);
        g.click_row(2, false, false);
        assert!(g.selection_all_deleted());
        g.delete_selected();
        assert_eq!(g.staged.deleted.iter().copied().collect::<Vec<_>>(), [1, 3]);
        // A mix of deleted and kept rows: all get deleted.
        g.click_row(0, false, false);
        g.click_row(1, false, true);
        assert!(!g.selection_all_deleted());
        g.delete_selected();
        assert_eq!(
            g.staged.deleted.iter().copied().collect::<Vec<_>>(),
            [0, 1, 3]
        );
    }

    #[test]
    fn deleting_selected_new_rows_drops_them() {
        let mut g = grid(2);
        let a = g.add_row();
        let b = g.add_row();
        let c = g.add_row();
        g.stage(c, 0, Some("keep".into()));
        g.click_row(a, false, false);
        g.click_row(b, false, true);
        g.delete_selected();
        assert_eq!(g.staged.new_rows.len(), 1);
        assert_eq!(g.value(2, 0).as_deref(), Some("keep"));
    }

    #[test]
    fn selection_follows_the_source_row() {
        let mut g = grid(3);
        g.click_row(2, false, false);
        assert_eq!(g.row_id(2), Some(RowId::Src(2)));
        g.view = Some(vec![2, 1, 0]);
        assert!(g.row_selected(0));
        assert_eq!(ids(&g), [2]);
    }

    #[test]
    fn copies_the_selected_rows() {
        let mut g = grid(4);
        g.click_row(1, false, false);
        g.click_row(3, false, true);
        assert_eq!(g.copy_selected_rows().as_deref(), Some("1\r\n3"));
        g.clear_row_selection();
        assert_eq!(g.copy_selected_rows(), None);
    }

    #[test]
    fn rows_picked_on_other_pages_are_copied_and_deleted() {
        let mut g = grid(10);
        g.page = Some((0, 4));
        g.click_row(1, false, false);
        g.page = Some((8, 4));
        g.click_row(1, false, true); // source row 9
        assert_eq!(g.rows_selected(), 2);
        assert_eq!(g.rows_selected_hidden(), 1);
        assert_eq!(g.copy_selected_rows().as_deref(), Some("1\r\n9"));
        // The menu on the row in front acts on both.
        assert_eq!(g.menu_rows(1), [RowId::Src(1), RowId::Src(9)]);
        g.delete_selected();
        assert_eq!(g.staged.deleted.iter().copied().collect::<Vec<_>>(), [1, 9]);
    }

    #[test]
    fn shift_runs_across_pages() {
        let mut g = grid(10);
        g.page = Some((0, 4));
        g.click_row(2, false, false);
        g.page = Some((4, 4));
        g.click_row(1, true, false); // source row 5
        assert_eq!(ids(&g), [2, 3, 4, 5]);
        assert_eq!(g.rows_selected_hidden(), 2);
    }

    #[test]
    fn shift_follows_the_sorted_order() {
        let mut g = grid(5);
        g.view = Some(vec![4, 3, 2, 1, 0]);
        g.click_row(0, false, false); // source row 4
        g.click_row(2, true, false); // source row 2
        assert_eq!(ids(&g), [4, 3, 2]);
        // Sorted again: the anchor is still source row 4, now at the bottom.
        g.view = Some(vec![0, 1, 2, 3, 4]);
        g.click_row(3, true, false);
        assert_eq!(ids(&g), [3, 4]);
    }

    #[test]
    fn rows_hidden_by_the_filter_stay_picked() {
        let mut g = grid(4);
        g.click_row(0, false, false);
        g.click_row(3, false, true);
        g.view = Some(vec![3]);
        assert_eq!(g.rows_selected_hidden(), 1);
        assert_eq!(g.copy_selected_rows().as_deref(), Some("3\r\n0"));
    }

    #[test]
    fn set_value_on_picked_rows() {
        let mut g = grid(5);
        g.targets = vec![crate::results::grid::EditTarget {
            schema: "s".into(),
            table: "t".into(),
            cols: vec![0],
            key: vec![0],
            key_names: vec!["id".into()],
            quoted_table: "s.t".into(),
            quoted_columns: vec!["id".into()],
        }];
        g.writable = true;
        g.click_row(1, false, false);
        g.click_row(3, true, false);
        g.toggle_delete(2);
        let n_new = g.add_row();
        g.click_row(n_new, false, true);
        // Row 2 is marked for deletion: it keeps its value.
        assert_eq!(g.set_selected(0, Some("9".into())), 3);
        assert_eq!(g.staged.cells.get(&(1, 0)), Some(&Some("9".into())));
        assert_eq!(g.staged.cells.get(&(3, 0)), Some(&Some("9".into())));
        assert!(!g.staged.cells.contains_key(&(2, 0)));
        assert_eq!(g.staged.new_rows[0][0], Some(Some("9".into())));
        // NULL works the same way; a value equal to the stored one drops the change.
        g.set_selected(0, None);
        assert_eq!(g.staged.cells.get(&(1, 0)), Some(&None));
        g.set_selected(0, Some("1".into()));
        assert!(!g.staged.cells.contains_key(&(1, 0)));
        assert_eq!(g.staged.cells.get(&(3, 0)), Some(&Some("1".into())));
    }
}
