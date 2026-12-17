use super::*;

/// What a result grid needs to follow foreign keys from one source table: that
/// table, and its schema's keys (filled in when the catalog answers). A plain result
/// has one; a joined result has one per table.
pub struct FkCtx {
    pub schema: String,
    pub table: String,
    /// Table column name of each result column (empty for a column of another table).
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

/// The hover link on a cell: the SELECT it opens and its tooltip.
pub(super) struct CellLink {
    pub sql: String,
    pub tip: String,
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

    /// The keys of `ctx`'s schema arrived (`ctx` indexes `fk`).
    pub fn set_fks(&mut self, ctx: usize, fks: Vec<locus_core::connection::db::ForeignKey>) {
        if let Some(f) = self.fk.get_mut(ctx) {
            f.out_cols = (0..f.cols.len())
                .map(|c| {
                    !f.cols[c].is_empty()
                        && !locus_core::grid::fknav::outgoing(&fks, &f.table, &f.cols, c).is_empty()
                })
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
        let mut items = Vec::new();
        for f in &self.fk {
            if !f.out_cols.get(c).copied().unwrap_or(false) {
                continue;
            }
            let q = |s: &str| locus_core::connection::db::Driver::quote_identifier(&*f.driver, s);
            items.extend(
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
                    }),
            );
        }
        items
    }

    /// "Show referencing rows" for cell (`r`, `c`): one entry per table that references the key.
    pub fn nav_in(&self, r: usize, c: usize) -> Vec<NavItem> {
        let mut items = Vec::new();
        for f in &self.fk {
            if f.cols.get(c).is_none_or(|n| n.is_empty()) {
                continue;
            }
            let q = |s: &str| locus_core::connection::db::Driver::quote_identifier(&*f.driver, s);
            items.extend(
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
                    }),
            );
        }
        items
    }

    pub fn nav_items(&self, r: usize, c: usize) -> Vec<NavItem> {
        let mut v = self.nav_out(r, c);
        v.extend(self.nav_in(r, c));
        v
    }

    /// The hover link of cell (`r`, `c`): a foreign key opens the referenced row; in a joined
    /// result any other column of a table with its key in the result opens that table's row.
    /// `None` = no link.
    pub(super) fn link_cell(&self, r: usize, c: usize) -> Option<CellLink> {
        if let Some(n) = self.nav_out(r, c).into_iter().next() {
            return Some(CellLink {
                sql: n.sql,
                tip: t!("fk.open_hint").to_string(),
            });
        }
        self.source_link(r, c)
    }

    /// Joined result: `SELECT * FROM <table of column c> WHERE <its key> = <this row's key>`.
    /// `None` when the column's table has no key in the result or this row's key is NULL
    /// (the missing side of an outer join).
    fn source_link(&self, r: usize, c: usize) -> Option<CellLink> {
        if !self.joined {
            return None;
        }
        let (quote, dialect) = self.src_ctx.as_ref()?;
        let t = self.target_of(c)?;
        let src = self.source_row(r)?;
        let metas = self.rs.columns();
        let parts = t
            .key
            .iter()
            .zip(&t.key_names)
            .map(|(&k, name)| {
                let value = self.copy_value(src, k);
                (value != locus_core::util::copyfmt::Value::Null).then(|| {
                    locus_core::grid::fknav::KeyPart {
                        column: name.clone(),
                        value,
                        numeric: locus_core::util::copyfmt::is_numeric_type(&metas[k].type_name),
                    }
                })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(CellLink {
            sql: locus_core::grid::fknav::select_where(
                *dialect, &**quote, &t.schema, &t.table, &parts,
            ),
            tip: t!("fk.open_source", table = t.table.clone()).to_string(),
        })
    }
}
