//! Redis commands and data access. May depend on lower-left folders, not peers.

#![allow(
    clippy::module_inception,
    reason = "the folder is named after its main file"
)]

pub mod redis;
pub mod redis_edit;
/// Redis types exposed to the application crate.
pub mod types;
