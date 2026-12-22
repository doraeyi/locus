//! Between the shell and the object tree: the query tab behind "New …", and reading the tree
//! again after DDL ran in a query tab.
use crate::shell::*;
use locus_core::query::types::routine::is_compiled_with_errors;
use locus_core::query::types::{StatementKind, classify_script};
use locus_core::workspace::history::Entry;

/// Whether a finished run may have changed what the tree lists.
fn changes_tree(sql: &str, error: Option<&str>) -> bool {
    let stmts = classify_script(sql);
    // Oracle stores a unit that does not compile: it is there, INVALID.
    let ok = error.is_none_or(is_compiled_with_errors);
    // The statements before the one that failed did run.
    (ok || stmts.len() > 1)
        && stmts.iter().any(|c| {
            c.kind == StatementKind::Ddl
                && matches!(c.keyword.as_str(), "CREATE" | "ALTER" | "DROP" | "RENAME")
        })
}

impl Locus {
    /// A new query tab on `conn_id` with `sql` in the editor. Nothing is sent.
    pub(crate) fn open_sql_draft(
        &mut self,
        conn_id: String,
        sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut data = self.blank_tab(Some(conn_id), cx);
        data.sql = sql;
        let tab = self.make_tab(&data, window, cx);
        let s = self.space_mut();
        s.add_tab(tab, cx);
        s.show_alone(&data.id, cx);
        self.sync_space_conns(self.active_space, cx);
        self.focus_editor(window, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// A run of `tab` ended: after DDL the tree reads its connection again. In an open
    /// transaction that waits for the end of it (see `flush_pending_ddl`).
    pub(crate) fn tree_after_run(
        &mut self,
        tab: &Entity<QueryTab>,
        e: &Entry,
        cx: &mut Context<Self>,
    ) {
        if !changes_tree(&e.sql, e.error.as_deref()) {
            return;
        }
        let t = tab.read(cx);
        let pending = t.tx.open.then(|| (t.id.clone(), e.conn_id.clone()));
        self.objects.update(cx, |o, cx| match pending {
            Some(p) if o.pending_ddl.contains(&p) => {}
            Some(p) => o.pending_ddl.push(p),
            None => o.refresh_after_ddl(&e.conn_id, cx),
        });
    }

    /// Refreshes the connections whose transaction with DDL ended (or whose tab is gone).
    /// Every render of the shell comes by here, and Commit / Rollback cause one.
    pub(crate) fn flush_pending_ddl(&self, cx: &mut App) {
        if self.objects.read(cx).pending_ddl.is_empty() {
            return;
        }
        let open: Vec<String> = self
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .filter(|t| t.read(cx).tx.open)
            .map(|t| t.read(cx).id.clone())
            .collect();
        self.objects.update(cx, |o, cx| {
            let (wait, done): (Vec<_>, Vec<_>) = std::mem::take(&mut o.pending_ddl)
                .into_iter()
                .partition(|(tab, _)| open.contains(tab));
            o.pending_ddl = wait;
            for (_, conn) in done {
                o.refresh_after_ddl(&conn, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::changes_tree;
    use std::prelude::v1::test;

    #[test]
    fn only_ddl_that_ran_changes_the_tree() {
        for sql in [
            "CREATE TABLE t (id int)",
            "drop view v",
            "ALTER TABLE t ADD c int",
            "RENAME TABLE a TO b",
            "INSERT INTO t VALUES (1); DROP TABLE t; SELECT 1",
            "DELIMITER $$\nCREATE PROCEDURE p() BEGIN SELECT 1; END$$\nDELIMITER ;",
        ] {
            assert!(changes_tree(sql, None), "{sql}");
        }
        for sql in [
            "SELECT 1",
            "UPDATE t SET a = 1 WHERE id = 1; COMMIT",
            "TRUNCATE TABLE t",
            "SELECT 'DROP TABLE t'",
        ] {
            assert!(!changes_tree(sql, None), "{sql}");
        }
        assert!(!changes_tree("DROP TABLE t", Some("denied")), "it failed");
        assert!(
            changes_tree(
                "CREATE PACKAGE p AS x; END;",
                Some("[24344] ORA-24344: success with compilation error")
            ),
            "stored INVALID"
        );
        assert!(
            changes_tree("DROP TABLE a; DROP TABLE b", Some("denied")),
            "the first one may have run"
        );
    }
}
