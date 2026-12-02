use super::*;

impl ResultGrid {
    // ---- copy --------------------------------------------------------------

    pub fn rows_count_all(&self) -> usize {
        self.view_rows() + self.staged.new_rows.len()
    }

    fn tsv_field(v: Option<String>) -> String {
        v.unwrap_or_default()
            .replace(['\t', '\n'], " ")
            .replace('\r', "")
    }

    pub fn copy_cell(&self, r: usize, c: usize) -> String {
        self.value(r, c).unwrap_or_default()
    }

    pub fn copy_rows_tsv(&self, rows: &[usize], cols: std::ops::Range<usize>) -> String {
        rows.iter()
            .map(|&r| {
                cols.clone()
                    .map(|c| Self::tsv_field(self.value(r, c)))
                    .collect::<Vec<_>>()
                    .join("\t")
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    pub fn copy_rows_csv(&self, rows: &[usize]) -> String {
        let n = self.rs.columns().len();
        let head = self
            .rs
            .columns()
            .iter()
            .map(|c| csv_field(Some(c.name.clone())))
            .collect::<Vec<_>>()
            .join(",");
        let mut out = vec![head];
        for &r in rows {
            out.push(
                (0..n)
                    .map(|c| csv_field(self.value(r, c)))
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
        out.join("\r\n")
    }

    pub fn copy_rows_insert(&self, rows: &[usize]) -> String {
        let cols = self
            .rs
            .columns()
            .iter()
            .map(|c| format!("`{}`", c.name.replace('`', "``")))
            .collect::<Vec<_>>()
            .join(", ");
        rows.iter()
            .map(|&r| {
                let vals = (0..self.rs.columns().len())
                    .map(|c| match self.source_row(r).map(|s| self.rs.cell(s, c)) {
                        Some(Cell::Bytes(b))
                            if !self
                                .staged
                                .cells
                                .contains_key(&(self.source_row(r).unwrap(), c)) =>
                        {
                            hex(b, usize::MAX)
                        }
                        _ => match self.value(r, c) {
                            None => "NULL".into(),
                            Some(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''")),
                        },
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(
                    "INSERT INTO {} ({cols}) VALUES ({vals});",
                    self.insert_table
                )
            })
            .collect::<Vec<_>>()
            .join("\r\n")
    }

    /// Full text of a cell for the value viewer (binary as complete hex).
    pub fn full_text(&self, r: usize, c: usize) -> Option<String> {
        if let Some(src) = self.source_row(r)
            && !self.staged.cells.contains_key(&(src, c))
            && let Cell::Bytes(b) = self.rs.cell(src, c)
        {
            return Some(hex(b, usize::MAX));
        }
        self.value(r, c)
    }
}
