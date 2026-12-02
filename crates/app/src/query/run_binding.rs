//! Parameter values of a tab and the statement as written, for the next run and its History entry.

#[derive(Default)]
pub struct RunBinding {
    /// Parameter values of the last Run dialog by name (remembered per tab).
    pub values: std::collections::HashMap<String, locus_core::query::params::ParamValue>,
    /// Client-side variables of the tab (`@set name = value`, `${name}`), kept between runs.
    /// Text substitution, not bound values: see `locus_core::query::vars`.
    pub vars: locus_core::query::vars::Vars,
    /// `@echo` lines of the next run (set with `bound`, shown in its Messages tab).
    pub echoes: Vec<String>,
    /// Bound values for the next `run_sql` (set by the parameter flow, taken there).
    pub bound: Vec<locus_core::connection::db::Param>,
    /// Statement as written plus its values, for the History entry of the next run (set with `bound`).
    pub hist_written: Option<(String, Vec<locus_core::workspace::history::HistParam>)>,
    pub(crate) run_written: Option<(String, Vec<locus_core::workspace::history::HistParam>)>,
}
