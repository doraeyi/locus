//! Shared workspace layout types used by spaces and groups.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitAxis {
    Row,
    Column,
}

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
