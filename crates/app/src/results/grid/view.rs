use super::*;

impl ResultGrid {
    /// Fetched rows on the page in front.
    pub fn view_rows(&self) -> usize {
        let n = self.matched();
        match self.page {
            Some((start, len)) => n.saturating_sub(start).min(len),
            None => n,
        }
    }

    /// Rows the sort / filter lets through (all fetched rows without a filter).
    pub fn matched(&self) -> usize {
        self.view
            .as_ref()
            .map(|v| v.len())
            .unwrap_or(self.rs.rows())
    }

    pub fn filter_active(&self) -> bool {
        self.filter.is_some()
    }

    /// Rows read from the server (before the filter).
    pub fn fetched(&self) -> usize {
        self.rs.rows()
    }

    /// Sort or filter changed: rebuild the display order from the start.
    pub(super) fn restart_view(&mut self) {
        self.range = None;
        self.sel_job = None;
        self.sel_task = None;
        self.sel_summary = None;
        self.editing = None;
        self.scan_pos = 0;
        self.view = if self.filter.is_some() {
            Some(Vec::new())
        } else {
            self.order.clone()
        };
    }

    /// Sets the filter text. Returns false when it is empty (filter off).
    /// The scan itself runs in `filter_step` slices.
    pub fn set_filter(&mut self, text: &str) -> bool {
        self.filter_text = text.to_string();
        let names: Vec<&str> = self.rs.columns().iter().map(|c| c.name.as_str()).collect();
        self.filter = match locus_core::grid::rowfilter::parse(text, &names) {
            locus_core::grid::rowfilter::Parsed::Empty => None,
            locus_core::grid::rowfilter::Parsed::Filter(f) => Some(f),
        };
        self.restart_view();
        self.filter.is_some()
    }

    /// Reads candidate rows for about `budget`. True when every fetched row
    /// has been looked at (rows that arrive later need another call).
    pub fn filter_step(&mut self, budget: std::time::Duration) -> bool {
        let Some(f) = self.filter.take() else {
            return true;
        };
        let t0 = std::time::Instant::now();
        let cols = self.rs.columns().len();
        let limit = match &self.order {
            Some(o) => o.len().min(self.rs.rows()),
            None => self.rs.rows(),
        };
        let mut out = self.view.take().unwrap_or_default();
        let mut pos = self.scan_pos;
        while pos < limit {
            let src = match &self.order {
                Some(o) => o[pos] as usize,
                None => pos,
            };
            let rs = &self.rs;
            let hit = f.matches(cols, |c| match rs.cell(src, c) {
                Cell::Null => None,
                Cell::Text(s) => Some(s),
                Cell::Bytes(b) => std::str::from_utf8(b).ok(),
            });
            if hit {
                out.push(src as u32);
            }
            pos += 1;
            if pos.is_multiple_of(128) && t0.elapsed() >= budget {
                break;
            }
        }
        self.scan_pos = pos;
        self.view = Some(out);
        self.filter = Some(f);
        pos >= limit
    }

    /// A stored value as a copy value (staged edits win).
    pub(super) fn copy_value(&self, src: usize, c: usize) -> locus_core::util::copyfmt::Value {
        use locus_core::util::copyfmt::Value;
        if let Some(v) = self.staged.cells.get(&(src, c)) {
            return match v {
                None => Value::Null,
                Some(s) => Value::Text(s.clone()),
            };
        }
        match self.rs.cell(src, c) {
            Cell::Null => Value::Null,
            Cell::Text(s) => Value::Text(s.to_string()),
            Cell::Bytes(b) => Value::Hex(hex(b, usize::MAX).trim_start_matches("0x").to_string()),
        }
    }

    /// Rows for "copy as": `rows` are display rows of the page in front when
    /// given, else every shown row (all pages, filter and sort applied).
    /// At most `cap` rows; the flag says some were left out.
    pub fn copy_table(
        &self,
        rows: Option<&[usize]>,
        cols: std::ops::Range<usize>,
        cap: usize,
    ) -> (locus_core::util::copyfmt::Table, bool) {
        let metas = self.rs.columns();
        let cols: Vec<usize> = cols.filter(|c| *c < metas.len()).collect();
        let srcs: Vec<usize> = match rows {
            Some(r) => r.iter().filter_map(|r| self.source_row(*r)).collect(),
            None => (0..self.matched())
                .map(|i| self.view.as_ref().map(|v| v[i] as usize).unwrap_or(i))
                .collect(),
        };
        let cut = srcs.len() > cap;
        let table = locus_core::util::copyfmt::Table {
            columns: cols.iter().map(|c| metas[*c].name.clone()).collect(),
            numeric: cols
                .iter()
                .map(|c| locus_core::util::copyfmt::is_numeric_type(&metas[*c].type_name))
                .collect(),
            rows: srcs
                .iter()
                .take(cap)
                .map(|s| cols.iter().map(|c| self.copy_value(*s, *c)).collect())
                .collect(),
        };
        (table, cut)
    }

    /// Name of the table the rows came from (first column with an origin), for INSERT.
    pub fn origin_table(&self) -> Option<String> {
        self.rs
            .columns()
            .iter()
            .find_map(|c| c.origin.as_ref().map(|o| o.table.clone()))
    }
}
