//! Shared workspace layout types used by spaces and groups.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitAxis {
    /// Panes side by side.
    Row,
    /// Panes stacked.
    Column,
}

/// Split layout of the work area: a tree whose leaves show one tab each.
/// Leaves name what they host by kind, so a pane can later show something
/// other than a query (the relationship diagram).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LayoutData {
    Tab {
        tab: String,
    },
    Split {
        axis: SplitAxis,
        children: Vec<LayoutData>,
        sizes: Vec<f32>,
    },
}
