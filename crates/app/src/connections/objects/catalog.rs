use super::*;

impl ObjectTree {
    /// Folders of a schema: what the driver supports, else tables and views.
    pub(super) fn kinds(&self, conn: &str) -> Vec<DbObjectKind> {
        let k = self
            .driver(conn)
            .and_then(|d| d.catalog().map(|c| c.supported_kinds()))
            .unwrap_or_default();
        if k.is_empty() {
            vec![DbObjectKind::Table, DbObjectKind::View]
        } else {
            k
        }
    }

    /// Engines whose catalog lists every kind (tables too) through `list_page`;
    /// SQLite has no such catalog and uses `objects()` for tables and views.
    pub(super) fn paged(&self, conn: &str) -> bool {
        self.driver(conn)
            .and_then(|d| d.catalog().map(|c| !c.supported_kinds().is_empty()))
            .unwrap_or(false)
    }

    /// Tables / views served by `objects()` (no paging) rather than `list_page`.
    pub(super) fn is_table_list(&self, conn: &str, kind: DbObjectKind) -> bool {
        matches!(kind, DbObjectKind::Table | DbObjectKind::View) && !self.paged(conn)
    }
}
