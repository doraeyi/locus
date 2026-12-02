use super::*;

// ---- foreign-key navigation ------------------------------------------------

/// What a result grid needs to follow foreign keys: the one table its
/// columns come from, and that schema's keys (filled in when the catalog answers).
pub struct FkCtx {
    pub schema: String,
    pub table: String,
    /// Table column name of each result column.
    pub cols: Vec<String>,
    pub fks: Vec<locus_core::connection::db::ForeignKey>,
    /// Result columns that are part of a key of this table (cheap test while drawing).
    pub out_cols: Vec<bool>,
    pub driver: std::sync::Arc<locus_core::connection::driver::DriverHandle>,
    pub dialect: locus_core::util::copyfmt::Dialect,
}

/// A grid entry in the cell context menu.
#[derive(Clone, Debug)]
pub struct NavItem {
    pub label: String,
    pub sql: String,
}

/// From the grid up to its query tab.
pub enum GridUp {
    /// Open this SELECT in a new tab on the same connection and run it.
    Open(String),
    /// The numbers of the range selection changed.
    Stats,
    /// A header menu entry (filter / order).
    Col(super::super::colmenu::ColAct),
    /// The header arrow was clicked: show this menu at the point.
    ColMenu(Entity<PopupMenu>, Point<Pixels>),
}

/// Most "referencing rows" entries offered for one cell.
const MAX_REFERENCING: usize = 12;

impl ResultGrid {
    pub fn up(&self, m: GridUp, cx: &mut App) {
        if let Some(f) = &self.on_up {
            f(m, cx);
        }
    }

    pub fn set_fks(&mut self, fks: Vec<locus_core::connection::db::ForeignKey>) {
        if let Some(f) = &mut self.fk {
            f.out_cols = (0..f.cols.len())
                .map(|c| !locus_core::grid::fknav::outgoing(&fks, &f.table, &f.cols, c).is_empty())
                .collect();
            f.fks = fks;
        }
    }

    /// Key columns of the other side for the cells of display row `r`; `None` when
    /// the row is a new one or a key cell is NULL (nothing to look up).
    fn key_parts(
        &self,
        r: usize,
        link: &locus_core::grid::fknav::Link<'_>,
        names: &[String],
    ) -> Option<Vec<locus_core::grid::fknav::KeyPart>> {
        let src = self.source_row(r)?;
        let metas = self.rs.columns();
        link.indexes
            .iter()
            .zip(names)
            .map(|(idx, name)| {
                let value = self.copy_value(src, *idx);
                (value != locus_core::util::copyfmt::Value::Null).then(|| {
                    locus_core::grid::fknav::KeyPart {
                        column: name.clone(),
                        value,
                        numeric: locus_core::util::copyfmt::is_numeric_type(&metas[*idx].type_name),
                    }
                })
            })
            .collect()
    }

    /// "Open referenced row" for cell (`r`, `c`): one entry per key the column is part of.
    pub fn nav_out(&self, r: usize, c: usize) -> Vec<NavItem> {
        let Some(f) = &self.fk else { return Vec::new() };
        if !f.out_cols.get(c).copied().unwrap_or(false) {
            return Vec::new();
        }
        let q = |s: &str| locus_core::connection::db::Driver::quote_identifier(&*f.driver, s);
        locus_core::grid::fknav::outgoing(&f.fks, &f.table, &f.cols, c)
            .into_iter()
            .filter_map(|l| {
                let parts = self.key_parts(r, &l, &l.fk.ref_columns)?;
                Some(NavItem {
                    label: t!(
                        "fk.open_ref",
                        table = l.fk.ref_table.clone(),
                        cols = l.fk.ref_columns.join(", ")
                    )
                    .into_owned(),
                    sql: locus_core::grid::fknav::select_where(
                        f.dialect,
                        &q,
                        &l.fk.ref_schema,
                        &l.fk.ref_table,
                        &parts,
                    ),
                })
            })
            .collect()
    }

    /// "Show referencing rows" for cell (`r`, `c`): one entry per table that references the key.
    pub fn nav_in(&self, r: usize, c: usize) -> Vec<NavItem> {
        let Some(f) = &self.fk else { return Vec::new() };
        let q = |s: &str| locus_core::connection::db::Driver::quote_identifier(&*f.driver, s);
        locus_core::grid::fknav::incoming(&f.fks, &f.schema, &f.table, &f.cols, c)
            .into_iter()
            .take(MAX_REFERENCING)
            .filter_map(|l| {
                let parts = self.key_parts(r, &l, &l.fk.columns)?;
                Some(NavItem {
                    label: t!(
                        "fk.show_ref",
                        table = l.fk.table.clone(),
                        cols = l.fk.columns.join(", ")
                    )
                    .into_owned(),
                    sql: locus_core::grid::fknav::select_where(
                        f.dialect,
                        &q,
                        &f.schema,
                        &l.fk.table,
                        &parts,
                    ),
                })
            })
            .collect()
    }

    pub fn nav_items(&self, r: usize, c: usize) -> Vec<NavItem> {
        let mut v = self.nav_out(r, c);
        v.extend(self.nav_in(r, c));
        v
    }

    /// The SELECT of the hover link on a foreign-key cell (`None` = no link).
    pub(super) fn fk_link_cell(&self, r: usize, c: usize) -> Option<String> {
        if !self.fk.as_ref()?.out_cols.get(c).copied().unwrap_or(false) {
            return None;
        }
        self.nav_out(r, c).into_iter().next().map(|n| n.sql)
    }
}
