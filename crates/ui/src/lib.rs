//! The Locus UI library: design tokens (`theme`), the size scale (`scale`), app glyphs
//! (`icons`), bar labels (`bartext`) and the controls drawn with them.
//!
//! It knows nothing about databases, and it shows no text of its own: the app passes
//! every label in.

#![warn(missing_docs)]

pub mod bartext;
pub mod btn;
mod colors;
pub mod icons;
pub mod input;
pub mod kbd;
pub mod menu;
pub mod motion;
pub mod scale;
pub mod seg;
pub mod spinner;
pub mod theme;
pub mod toast;
pub mod toggle;
pub mod tooltip;
