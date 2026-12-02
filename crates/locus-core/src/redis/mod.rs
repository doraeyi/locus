//! Redis commands and data access. May depend on lower-left folders, not peers.

#![allow(clippy::module_inception)]

pub mod redis;
pub mod redis_edit;
/// Redis types exposed to the application crate.
pub mod types;
