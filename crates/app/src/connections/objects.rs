//! "Database objects" sidebar view: per connected connection of the Space, a
//! lazy tree schema -> tables / views -> columns through `Driver::catalog()`.
//! A level is loaded when it is first expanded. The tree is flattened into
//! rows and drawn with `uniform_list`, so only visible rows are laid out
//! (a schema with thousands of tables scrolls without extra work per frame).

mod catalog;
mod load;
mod render;
mod render_extra;
mod selection;

use locus_core::connection::db::{
    ColumnInfo, DbObjectKind, Driver as _, InfoItem, ObjectEntry, ObjectKind, Principal,
    SchemaObject,
};

type LKey = (String, String, DbObjectKind);

/// Paging state of one folder: rows asked for, matches on the server (when counted).
#[derive(Clone, Copy)]
struct Page {
    cap: u32,
    total: Option<u64>,
    busy: bool,
}
use crate::ui::menu::{ContextMenuExt as _, PopupMenu};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use locus_core::connection::driver::DriverHandle;
use rust_i18n::t;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

const LOG: locus_log::Logger = locus_log::scoped!("catalog");

enum Load<T> {
    Loading,
    Loaded(T),
    Failed(String),
}

/// What a double-click on a table asks the shell for.
pub enum ObjectsEvent {
    /// Open a table as a table view (grid, WHERE field and sort; no editor).
    OpenTable {
        conn_id: String,
        schema: String,
        table: String,
    },
    /// Expanding a connection that is not open yet: the shell connects.
    Connect(String),
    /// Whole-schema diagram of the schema a connection is on (connection row).
    OpenConnDiagram(String),
    /// "Diagram" on a schema.
    OpenDiagram { conn_id: String, schema: String },
    /// "Compare structure with …" on a schema: `a` is the base picked first
    /// ("Set as comparison base"), `b` the schema right-clicked now. Both are (connection id, schema).
    CompareSchemas {
        a: (String, String),
        b: (String, String),
    },
    /// "Export table…" on a table or view.
    ExportTable {
        conn_id: String,
        schema: String,
        table: String,
    },
    /// "Show relations" on a table.
    ShowRelations {
        conn_id: String,
        schema: String,
        table: String,
    },
    /// "Open in new window" on a table or view: its table view alone in a pop-out window.
    OpenTableWindow {
        conn_id: String,
        schema: String,
        table: String,
    },
    /// "Show relations in new window": the diagram of a table alone in a pop-out window.
    ShowRelationsWindow {
        conn_id: String,
        schema: String,
        table: String,
    },
    /// "View DDL": open the object's CREATE text in a read-only tab.
    ShowDdl {
        conn_id: String,
        schema: String,
        kind: DbObjectKind,
        name: String,
    },
    /// Double-click / "Edit source" on a package, procedure, function, trigger,
    /// type or event: the Source tab (`crate::routines`).
    OpenSource {
        conn_id: String,
        schema: String,
        kind: DbObjectKind,
        name: String,
    },
    /// "Structure" on a table or view (context menu, hover button).
    ShowStructure {
        conn_id: String,
        schema: String,
        table: String,
    },
    /// "Import data…" on a table, or "Import into new table…" on a schema (`table: None`).
    ImportInto {
        conn_id: String,
        schema: String,
        table: Option<String>,
    },
    /// F2 / "Rename…" committed: the shell builds the statement and runs it through the gate.
    /// It answers with `rename_succeeded` or `rename_failed`.
    Rename(RenameReq),
}

/// One rename the user committed in the tree.
#[derive(Clone, Debug)]
pub struct RenameReq {
    pub conn_id: String,
    pub schema: String,
    pub kind: ObjectKind,
    pub old: String,
    pub new: String,
}

/// The table or view row that is selected (kept by name, so it survives a rebuild).
#[derive(Clone, PartialEq, Eq)]
struct Sel {
    conn: String,
    schema: String,
    name: String,
    kind: ObjectKind,
}

/// A row's name being edited in place.
struct RenameEdit {
    sel: Sel,
    input: Entity<InputState>,
    /// The statement is on its way (gate answered): a blur or a second Enter does nothing.
    running: bool,
    _sub: Subscription,
}

#[derive(Clone)]
enum Row {
    Conn {
        id: String,
        name: String,
        connected: bool,
        open: bool,
    },
    Schema {
        conn: String,
        schema: String,
        open: bool,
    },
    Object {
        conn: String,
        schema: String,
        obj: SchemaObject,
        open: bool,
    },
    /// A category of a schema (Tables, Views, Indexes, ...), with its count once loaded.
    Folder {
        conn: String,
        schema: String,
        kind: DbObjectKind,
        open: bool,
        count: Option<usize>,
        of: Option<u64>,
    },
    /// "First N of M" at the end of a truncated folder, with the load-more button.
    More {
        conn: String,
        schema: String,
        kind: DbObjectKind,
        shown: usize,
        total: Option<u64>,
        busy: bool,
    },
    /// An object that is not a table or view (index, routine, trigger, ...).
    Entry {
        conn: String,
        schema: String,
        kind: DbObjectKind,
        entry: ObjectEntry,
    },
    /// Connection-level folders: users / roles, and server info.
    ConnFolder {
        conn: String,
        info: bool,
        open: bool,
    },
    Principal(Principal),
    Info(InfoItem),
    Column(ColumnInfo),
    Loading,
    Error(String),
    Note(String),
}

pub struct ObjectTree {
    /// (id, name, open driver) of the Space's connections, set by the shell.
    conns: Vec<(String, String, Option<Arc<DriverHandle>>)>,
    expanded: HashSet<String>,
    schemas: HashMap<String, Load<Vec<String>>>,
    objects: HashMap<(String, String), Load<Vec<SchemaObject>>>,
    columns: HashMap<(String, String, String), Load<Vec<ColumnInfo>>>,
    lists: HashMap<LKey, Load<Vec<ObjectEntry>>>,
    pages: HashMap<LKey, Page>,
    /// Server-side name filter results per folder: (filter text, rows).
    found: HashMap<LKey, (String, Load<Vec<ObjectEntry>>)>,
    principals: HashMap<String, Load<Vec<Principal>>>,
    infos: HashMap<String, Load<Vec<InfoItem>>>,
    rows: Vec<(usize, Row)>,
    scroll: UniformListScrollHandle,
    /// Search box of the Schema panel: only loaded rows that match (and their parents) are listed.
    filter: String,
    /// Keyboard focus of the tree (key context `ObjectTree`).
    focus: FocusHandle,
    selected: Option<Sel>,
    edit: Option<RenameEdit>,
    /// Scroll the selected row into view once the rows are rebuilt (after a rename).
    reveal: bool,
    /// (connection id, schema) picked with "Set as comparison base", for "Compare structure with …".
    compare_base: Option<(String, String)>,
    _tasks: Vec<Task<()>>,
}

impl EventEmitter<ObjectsEvent> for ObjectTree {}

fn key(parts: &[&str]) -> String {
    parts.join("\u{1f}")
}

// ---- category folders (extended catalog API) ------------------------------------

fn folder_key(conn: &str, schema: &str, kind: DbObjectKind) -> String {
    key(&[conn, schema, &format!("#{kind:?}")])
}

fn same_kind(o: &SchemaObject, kind: DbObjectKind) -> bool {
    match kind {
        DbObjectKind::Table => o.kind == ObjectKind::Table,
        DbObjectKind::View => o.kind == ObjectKind::View,
        _ => false,
    }
}

/// Translated folder name of a kind (`DbObjectKind::label` is English only).
pub fn kind_label(kind: DbObjectKind) -> String {
    let k = match kind {
        DbObjectKind::Table => "tables",
        DbObjectKind::View => "views",
        DbObjectKind::MaterializedView => "materialized_views",
        DbObjectKind::Index => "indexes",
        DbObjectKind::Sequence => "sequences",
        DbObjectKind::Procedure => "procedures",
        DbObjectKind::Function => "functions",
        DbObjectKind::Package => "packages",
        DbObjectKind::Trigger => "triggers",
        DbObjectKind::Event => "events",
        DbObjectKind::Synonym => "synonyms",
        DbObjectKind::Type => return t!("routines.kind_types").into_owned(),
        _ => return kind.label().to_string(),
    };
    let key = format!("objects.kinds.{k}");
    t!(&key).into_owned()
}

/// Tree node icon size and the gap between a row's icon and its text (every row kind).
const NODE_ICON: f32 = 14.0;
const ROW_GAP: f32 = 4.0;

const TREE_CAP: u32 = 1000;
/// Rows a folder can grow to with "load more"; beyond that the filter finds the rest.
const MAX_CAP: u32 = 50_000;
/// Rows a server-side name search returns.
const FILTER_CAP: u32 = 200;

/// Kinds that open in a Source tab (the shell falls back to View DDL
/// when the engine cannot save that kind).
fn is_routine(kind: DbObjectKind) -> bool {
    matches!(
        kind,
        DbObjectKind::Package
            | DbObjectKind::Procedure
            | DbObjectKind::Function
            | DbObjectKind::Trigger
            | DbObjectKind::Type
            | DbObjectKind::Event
    )
}

// ---- Schema panel support (v3 shell) ------------------------------------------------

/// Schemas of one connection, as the sidebar's expanded connection row shows them.
pub enum SchemaList {
    NotLoaded,
    Loading,
    Loaded,
    Failed,
}

fn row_label(r: &Row) -> Option<String> {
    Some(match r {
        Row::Conn { name, .. } => name.clone(),
        Row::Schema { schema, .. } => schema.clone(),
        Row::Object { obj, .. } => obj.name.clone(),
        Row::Entry { entry, .. } => entry.name.clone(),
        Row::Column(c) => c.name.clone(),
        Row::Principal(p) => p.name.clone(),
        Row::Info(i) => format!("{} {}", i.name, i.value),
        _ => return None,
    })
}

/// Keeps rows whose label contains `q`, with every ancestor of a kept row.
fn filter_rows(rows: Vec<(usize, Row)>, q: &str) -> Vec<(usize, Row)> {
    let mut out = Vec::new();
    // Ancestors not emitted yet: (depth, row).
    let mut stack: Vec<(usize, Row, bool)> = Vec::new();
    for (d, r) in rows {
        while stack.last().is_some_and(|(sd, _, _)| *sd >= d) {
            stack.pop();
        }
        let hit = row_label(&r).is_some_and(|l| l.to_lowercase().contains(q));
        if hit {
            for (sd, sr, done) in stack.iter_mut() {
                if !*done {
                    out.push((*sd, sr.clone()));
                    *done = true;
                }
            }
            out.push((d, r.clone()));
        }
        stack.push((d, r, hit));
    }
    if out.is_empty() {
        out.push((0, Row::Note(t!("shell.no_match").into_owned())));
    }
    out
}

// ---- selection and rename in place (F2) ---------------------------------------------
