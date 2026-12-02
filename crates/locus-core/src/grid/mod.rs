//! Result-grid logic: filtering, selection statistics, row limits, viewers,
//! and foreign-key navigation. May depend on `util`.

pub mod colfilter;
pub mod colfilter_store;
pub mod fknav;
pub mod rowcap;
pub mod rowfilter;
pub mod selstats;
pub mod viewer;
