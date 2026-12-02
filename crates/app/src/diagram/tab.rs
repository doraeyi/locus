//! Diagram tabs (Strata v3): what a tab remembers (`DiagramState`), loading
//! the schema into `er_diagram::ErDiagram`, the view's events (line click ->
//! JOIN, right-click menu, double-click -> query), and the operations the card
//! header calls (depth, whole schema, zoom, auto arrange, Mermaid / DDL copy).
//!
//! Layout files (`%APPDATA%\Locus\diagrams\`):
//! - `<connection>__<schema>.json`: positions + camera of the whole schema
//!   (the format the first diagram version wrote; still read and written).
//! - `tab_<tab id>.json`: positions + camera of a centred / listed diagram.

mod actions;
mod loading;
mod render;
mod state;

use super::meta;
use crate::query::tab::{QueryTab, TabEvent, empty};
use er_diagram::{Density, Depth, EdgeStyle, ErDiagram, ErDiagramEvent, Scope};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use locus_core::connection::db::DbObjectKind;
use locus_core::query::status::error_title;
use rust_i18n::t;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

/// A diagram that has not loaded after this long stops with a message instead
/// of an endless "Loading".
pub const LOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// Tables on the canvas up to which their indexes and comments are read
/// (one call each).
const DETAILS_LIMIT: usize = 400;
const LOG: locus_log::Logger = locus_log::scoped!("diagram");

/// The tables whose structure is worth reading: all of them, unless there are
/// too many.
fn details_wanted(visible: Vec<String>) -> Vec<String> {
    if visible.len() > DETAILS_LIMIT {
        Vec::new()
    } else {
        visible
    }
}

/// What a diagram tab keeps in `spaces.json`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagramState {
    #[serde(default)]
    pub scope: Scope,
    /// Table keys removed from the canvas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    /// Full columns, keys only or headers only.
    #[serde(default, skip_serializing_if = "is_full")]
    pub density: Density,
    /// Cards whose chevron flipped them (table keys).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub collapsed: Vec<String>,
    /// Curves (default) or rounded orthogonal lines.
    #[serde(default, skip_serializing_if = "is_curved")]
    pub edge_style: EdgeStyle,
    /// Dashed relations guessed from column names are hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hide_inferred: bool,
    /// Card headers tinted by schema / name prefix.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub color_groups: bool,
}

fn is_full(d: &Density) -> bool {
    *d == Density::Full
}

fn is_curved(s: &EdgeStyle) -> bool {
    *s == EdgeStyle::Bezier
}

impl DiagramState {
    pub fn from_data(d: &locus_core::workspace::spaces::TabData) -> Self {
        if let Some(s) = d
            .diagram_state
            .as_ref()
            .and_then(|v| serde_json::from_value::<DiagramState>(v.clone()).ok())
        {
            return s;
        }
        // First version: `diagram_tables` held the tables whose neighbours were shown.
        let schema = d.diagram.as_ref().map(|(_, s)| s.as_str()).unwrap_or("");
        let key = |t: &String| format!("{schema}.{t}");
        let scope = match d.diagram_tables.as_deref() {
            Some([one]) => Scope::Centre {
                table: key(one),
                depth: Depth::Hops(1),
            },
            Some(list) if !list.is_empty() => Scope::Tables(list.iter().map(key).collect()),
            _ => Scope::All,
        };
        Self {
            scope,
            ..Default::default()
        }
    }
}

/// `%APPDATA%\Locus\diagrams\<connection>__<schema>.json`.
fn layout_path(conn: &str, schema: &str) -> Option<std::path::PathBuf> {
    locus_paths::data_dir().map(|d| {
        d.join("diagrams")
            .join(format!("{}__{}.json", clean(conn), clean(schema)))
    })
}

fn tab_layout_path(tab: &str) -> Option<std::path::PathBuf> {
    locus_paths::data_dir().map(|d| d.join("diagrams").join(format!("tab_{}.json", clean(tab))))
}

fn clean(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn read_layout(p: Option<std::path::PathBuf>) -> Option<er_diagram::DiagramLayout> {
    p.and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
}

/// Diagram options shared by every diagram tab (`diagrams\view.json`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagramPrefs {
    #[serde(default = "yes")]
    pub minimap: bool,
}

fn yes() -> bool {
    true
}

impl Default for DiagramPrefs {
    fn default() -> Self {
        Self { minimap: true }
    }
}

fn prefs_path() -> Option<std::path::PathBuf> {
    locus_paths::data_dir().map(|d| d.join("diagrams").join("view.json"))
}

pub fn read_prefs() -> DiagramPrefs {
    prefs_path()
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_prefs(p: &DiagramPrefs) {
    if let (Some(path), Ok(b)) = (prefs_path(), serde_json::to_vec_pretty(p)) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = locus_settings::write_atomic(&path, &b) {
            locus_log::warn!(LOG => "diagram options save failed err={e}");
        }
    }
}

/// `TableStructure` (driver) -> `TableDetail` (diagram): indexes, column
/// defaults and comments.
pub fn table_detail(st: &locus_core::connection::db::TableStructure) -> er_diagram::TableDetail {
    er_diagram::TableDetail {
        indexes: st
            .indexes
            .iter()
            .map(|i| er_diagram::Index {
                name: i.name.clone(),
                columns: i.columns.clone(),
                unique: i.unique,
                primary: i.primary,
            })
            .collect(),
        comment: None,
        columns: st
            .columns
            .iter()
            .map(|c| (c.name.clone(), c.default.clone(), c.comment.clone()))
            .collect(),
    }
}

pub fn diagram_labels() -> er_diagram::Labels {
    er_diagram::Labels {
        empty: t!("diagram.empty").to_string().into(),
        fit: t!("diagram.fit").to_string().into(),
        reset_zoom: t!("diagram.reset_zoom").to_string().into(),
        relayout: t!("diagram.relayout").to_string().into(),
        search: t!("erv3.search").to_string().into(),
        inferred: t!("erv3.inferred_tip").to_string().into(),
        fk_no_index: t!("erv3.fk_no_index").to_string().into(),
        columns: t!("erv3.p_columns").to_string().into(),
        indexes: t!("erv3.p_indexes").to_string().into(),
        rows: t!("erv3.p_rows").to_string().into(),
        open_data: t!("erv3.p_open_data").to_string().into(),
        structure: t!("erv3.p_structure").to_string().into(),
        select_star: t!("erv3.p_select").to_string().into(),
        copy_name: t!("erv3.p_copy").to_string().into(),
        choose_path: t!("erv3.choose_path").to_string().into(),
    }
}

/// `schema.name` -> `name`.
pub fn bare(key: &str) -> &str {
    key.split_once('.').map_or(key, |(_, n)| n)
}

#[cfg(test)]
mod tests {
    use super::{DiagramState, bare};
    use er_diagram::{Density, Depth, EdgeStyle, Scope};

    fn data(
        tables: Option<Vec<&str>>,
        state: Option<DiagramState>,
    ) -> locus_core::workspace::spaces::TabData {
        locus_core::workspace::spaces::TabData {
            id: "t".into(),
            title: None,
            conn_id: Some("c".into()),
            sql: String::new(),
            pinned: false,
            limit: None,
            path: None,
            modified: false,
            diagram: Some(("c".into(), "db".into())),
            diagram_tables: tables.map(|v| v.into_iter().map(String::from).collect()),
            diagram_state: state.map(|s| serde_json::to_value(s).unwrap()),
            page: None,
            obj: None,
        }
    }

    #[test]
    fn old_tab_files_become_scopes() {
        assert_eq!(DiagramState::from_data(&data(None, None)).scope, Scope::All);
        assert_eq!(
            DiagramState::from_data(&data(Some(vec!["orders"]), None)).scope,
            Scope::Centre {
                table: "db.orders".into(),
                depth: Depth::Hops(1)
            }
        );
        assert_eq!(
            DiagramState::from_data(&data(Some(vec!["a", "b"]), None)).scope,
            Scope::Tables(vec!["db.a".into(), "db.b".into()])
        );
    }

    #[test]
    fn new_state_wins_and_round_trips() {
        let st = DiagramState {
            scope: Scope::Centre {
                table: "db.x".into(),
                depth: Depth::All,
            },
            hidden: vec!["db.y".into()],
            density: Density::Keys,
            collapsed: vec!["db.x".into()],
            edge_style: EdgeStyle::Smooth,
            hide_inferred: true,
            color_groups: true,
        };
        let json = serde_json::to_string(&st).unwrap();
        assert_eq!(serde_json::from_str::<DiagramState>(&json).unwrap(), st);
        assert_eq!(
            DiagramState::from_data(&data(Some(vec!["old"]), Some(st.clone()))),
            st
        );
        // A file written by the first version has neither field.
        assert_eq!(
            serde_json::from_str::<DiagramState>("{}").unwrap(),
            DiagramState::default()
        );
        // ... and so draws curves
        assert_eq!(
            serde_json::from_str::<DiagramState>("{}")
                .unwrap()
                .edge_style,
            EdgeStyle::Bezier
        );
    }

    #[test]
    fn bare_name() {
        assert_eq!(bare("db.orders"), "orders");
        assert_eq!(bare("orders"), "orders");
    }
}

#[cfg(test)]
mod insight_tests {
    use locus_core::connection::db::{ColumnInfo, ForeignKey};

    fn c(n: &str, pk: bool) -> ColumnInfo {
        ColumnInfo {
            name: n.into(),
            type_name: "int".into(),
            nullable: !pk,
            primary_key: pk,
        }
    }

    #[test]
    fn inferred_relations_use_table_keys() {
        let tables = vec![
            ("customers".to_string(), vec![c("id", true)]),
            (
                "orders".to_string(),
                vec![c("id", true), c("customer_id", false)],
            ),
        ];
        let r = super::super::meta::inferred_relations("db", &tables, &[]);
        assert_eq!(r.len(), 1);
        assert_eq!(
            (
                r[0].from_table.as_str(),
                r[0].to_table.as_str(),
                r[0].inferred
            ),
            ("db.orders", "db.customers", true)
        );
        let declared = [ForeignKey {
            name: "fk".into(),
            table: "orders".into(),
            columns: vec!["customer_id".into()],
            ref_schema: "db".into(),
            ref_table: "customers".into(),
            ref_columns: vec!["id".into()],
        }];
        assert!(super::super::meta::inferred_relations("db", &tables, &declared).is_empty());
    }
}
