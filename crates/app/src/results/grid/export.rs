use super::*;

impl ResultGrid {
    /// Source rows in display order (filter and sort applied); `None` = all in fetch order.
    pub fn export_view(&self) -> Option<&[u32]> {
        self.view.as_deref()
    }

    /// Text of source row `src` over every fetched row (not just the page), for export.
    pub fn export_text(&self, src: usize, c: usize) -> Option<String> {
        if let Some(v) = self.staged.cells.get(&(src, c)) {
            return v.clone();
        }
        match self.rs.cell(src, c) {
            Cell::Bytes(b) => Some(hex(b, usize::MAX)),
            other => cell_string(other),
        }
    }
}

impl ResultGrid {
    /// A double-click on a read-only cell opens the viewer only for values that do not fit
    /// a cell (long text, several lines, binary); a short value has nothing more to show.
    pub fn wants_viewer(&self, r: usize, c: usize) -> bool {
        if self.is_binary(r, c) {
            return true;
        }
        self.full_text(r, c)
            .is_some_and(|s| s.chars().count() > 80 || s.contains('\n'))
    }
}
