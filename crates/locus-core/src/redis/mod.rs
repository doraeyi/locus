//! Redis command, console, namespace, reply, and editing logic.
//! May depend on lower-left folders, not other peer folders.

#![allow(clippy::module_inception)]

pub mod redis;
pub mod redis_edit;
/// Redis values and reply types used by the application crate.
pub mod types;
