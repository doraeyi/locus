//! User preferences, data-file safety, and product environment configuration.

pub mod datafile;
pub mod env;
mod settings;

/// Default row limit for a new tab.
pub const DEFAULT_ROW_LIMIT: u64 = 100_000;

pub use settings::*;
