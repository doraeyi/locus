//! Release discovery and installation. May depend on folders to the left.

#![allow(
    clippy::module_inception,
    reason = "the folder is named after its main file"
)]

pub mod update;
pub mod update_install;
