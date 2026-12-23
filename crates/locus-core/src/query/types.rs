//! SQL and catalog helpers exposed to the application crate.

pub use db_core::affected::count_query;
pub use db_core::classify::{Classified, StatementKind, classify, classify_script};
pub use db_core::complete::{Fold, ObjectSlice, PrefixSlices, fold_ident, resolve_ident};
pub use db_core::dictionary::{Dialect, Fetch, Row, Stmt};
pub use db_core::format::{FormatOptions, format_sql};
pub use db_core::locate;
pub use db_core::routine;
pub use db_core::routine::{CompileError, Part};
pub use db_core::sql::{
    SqlDialect, count_wrapper, is_anonymous_block, select_body, single_table, split_statements,
    statement_at,
};
pub use db_core::tabname::{dedupe, elide, result_name};
pub use db_core::tsql::{BatchLabels, Gave, batches};
