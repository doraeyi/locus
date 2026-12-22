//! Diffs original vs edited table columns and plans per-dialect `ALTER TABLE`
//! statements for the editable Structure designer.
//!
//! | Engine | Statements | Reorder (`FIRST`/`AFTER`) | `transactional` |
//! |---|---|---|---|
//! | MySQL / MariaDB | single `ALTER TABLE` with comma clauses | supported | `false` |
//! | PostgreSQL | separate `RENAME` / `ALTER COLUMN` / `DROP` / `ADD` / `COMMENT ON` | ignored | `true` |
//! | SQL Server | `EXEC sp_rename` / `ALTER COLUMN` / `DROP` / `ADD` / `DECLARE` .. `EXEC` for a default / `sp_addextendedproperty` for a comment | ignored | `true` |
//! | Oracle | `RENAME` / `MODIFY` / `DROP` / `ADD` / `COMMENT ON` | ignored | `false` |
//! | SQLite | `ADD` / `RENAME` / `DROP` (type/null/default/comment unsupported) | ignored | `true` |

use super::add_column::{self as ac, NewColumn, Position};
use crate::util::copyfmt::{Dialect, is_numeric_type};
use db_core::structure::StructColumn;
use std::collections::{HashMap, HashSet};

/// A mutable working copy of one table column row in the Structure designer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditColumn {
    /// Original column name; `None` for a newly added column.
    pub origin: Option<String>,
    pub name: String,
    pub type_sql: String,
    pub nullable: bool,
    pub default_sql: Option<String>,
    pub comment: Option<String>,
    pub deleted: bool,
}

/// MySQL-family server flavour; MariaDB quotes string defaults in
/// `information_schema.COLUMNS.COLUMN_DEFAULT` (`'abc'`) and leaves expression
/// defaults unquoted without `DEFAULT_GENERATED`, whereas MySQL 8 returns
/// string defaults unquoted (`abc`) and sets `DEFAULT_GENERATED` in `EXTRA`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MysqlFlavor {
    #[default]
    Mysql,
    MariaDb,
}

impl MysqlFlavor {
    /// Detects the flavour from a server version string (e.g.
    /// `"11.8.5-MariaDB-ubu2404"` or `"MariaDB 11.8.5"`).
    pub fn from_version(version: Option<&str>) -> Self {
        if version.is_some_and(|v| v.to_ascii_lowercase().contains("mariadb")) {
            Self::MariaDb
        } else {
            Self::Mysql
        }
    }
}

/// Parses `(major, minor)` from version strings like `"8.4.3"`, `"MySQL 8.4.3"`,
/// `"11.8.5-MariaDB-ubu2404"`, or `"MariaDB 11.8.5"`.
fn parse_mysql_major_minor(version: &str) -> Option<(u32, u32)> {
    let start = version.find(|c: char| c.is_ascii_digit())?;
    let token = version[start..]
        .split(['-', ' ', '+', ','])
        .next()
        .unwrap_or("");
    let mut parts = token.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    Some((major, minor))
}

/// Returns `true` only when `version` is known to be MySQL 8.0+ or MariaDB 10.5+,
/// where `ALTER TABLE ... RENAME COLUMN old TO new` is supported. Unknown or
/// older versions return `false` so planning falls back safely to `CHANGE COLUMN`.
pub fn supports_mysql_rename_column(version: Option<&str>) -> bool {
    let Some(v) = version else {
        return false;
    };
    let Some((major, minor)) = parse_mysql_major_minor(v) else {
        return false;
    };
    match MysqlFlavor::from_version(Some(v)) {
        MysqlFlavor::MariaDb => major > 10 || (major == 10 && minor >= 5),
        MysqlFlavor::Mysql => major >= 8,
    }
}

/// MySQL-family capabilities for planning DDL statements.
///
/// Defaults `rename_column` to `false` so unknown server versions safely emit
/// `CHANGE COLUMN` instead of `RENAME COLUMN`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MysqlCaps {
    pub flavor: MysqlFlavor,
    pub rename_column: bool,
}

impl MysqlCaps {
    /// Derives flavour and `RENAME COLUMN` capability from a server version string.
    pub fn from_version(version: Option<&str>) -> Self {
        Self {
            flavor: MysqlFlavor::from_version(version),
            rename_column: supports_mysql_rename_column(version),
        }
    }
}

impl From<MysqlFlavor> for MysqlCaps {
    fn from(flavor: MysqlFlavor) -> Self {
        Self {
            flavor,
            rename_column: false,
        }
    }
}

/// Converts existing [`StructColumn`] rows into editable [`EditColumn`] rows,
/// normalizing default values into SQL-literal form for the given dialect.
pub fn from_original(d: Dialect, flavor: MysqlFlavor, cols: &[StructColumn]) -> Vec<EditColumn> {
    cols.iter()
        .map(|c| EditColumn {
            origin: Some(c.name.clone()),
            name: c.name.clone(),
            type_sql: display_type_for_dialect(d, &c.type_name),
            nullable: c.nullable,
            default_sql: seed_default(
                d,
                flavor,
                &c.type_name,
                c.default.as_deref(),
                c.extra.as_deref(),
            ),
            comment: c.comment.clone(),
            deleted: false,
        })
        .collect()
}

fn display_type_for_dialect(d: Dialect, ty: &str) -> String {
    if d == Dialect::Postgres {
        super::column_types::shorten_pg_type(ty)
    } else {
        ty.to_string()
    }
}

/// Compares two column type expressions under dialect `d`'s equivalence rules.
pub fn same_column_type(d: Dialect, a: &str, b: &str) -> bool {
    if d == Dialect::Postgres {
        super::column_types::same_pg_type(a, b)
    } else {
        same_sql(a, b)
    }
}

/// Validation failure on edited columns before generating SQL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Invalid {
    NoName,
    NoType,
    DuplicateName(String),
}

/// Potentially data-losing structural change reported so the UI can localize warnings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destructive {
    DropColumn(String),
    ChangeType {
        column: String,
        from: String,
        to: String,
    },
}

/// Reason a requested column edit cannot be emitted directly by the planner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnsupportedReason {
    NeedsRebuild { what: String },
    NoComments,
    GeneratedColumn,
}

/// A structural change that the target SQL dialect cannot apply directly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsupported {
    pub column: String,
    pub reason: UnsupportedReason,
}

/// Planned DDL execution for a set of column edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub statements: Vec<String>,
    /// Whether the caller may wrap `statements` in `BEGIN` / `COMMIT`.
    pub transactional: bool,
    /// Structured destructive changes (dropped columns, type changes).
    pub destructive: Vec<Destructive>,
    /// Edits that cannot be expressed in this dialect without a manual migration.
    pub unsupported: Vec<Unsupported>,
}

/// One column-level change produced by [`diff`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Add {
        column: EditColumn,
        position: Position,
    },
    Drop {
        name: String,
    },
    Rename {
        from: String,
        to: String,
    },
    SetType {
        column: String,
        from: String,
        to: String,
    },
    SetNullable {
        column: String,
        nullable: bool,
    },
    SetDefault {
        column: String,
        from: Option<String>,
        to: Option<String>,
    },
    SetComment {
        column: String,
        from: Option<String>,
        to: Option<String>,
    },
    Move {
        column: String,
        position: Position,
    },
}

fn opt_trimmed(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Normalizes SQL fragments (types and defaults) outside single-quoted string
/// literals so casing and incidental spacing differences do not look like edits.
fn norm_sql_outside_quotes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_quote = false;
    let mut chars = s.trim().chars().peekable();
    let mut pending_space = false;

    while let Some(c) = chars.next() {
        if in_quote {
            out.push(c);
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    out.push(chars.next().unwrap());
                } else {
                    in_quote = false;
                }
            }
            continue;
        }
        if c == '\'' {
            if pending_space && !out.ends_with(['(', ',']) && !out.is_empty() {
                out.push(' ');
            }
            pending_space = false;
            in_quote = true;
            out.push(c);
            continue;
        }
        if c.is_ascii_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if matches!(c, '(' | ')' | ',') {
            pending_space = false;
            out.push(c);
            continue;
        }
        if pending_space && !out.ends_with(['(', ',']) && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn same_sql(a: &str, b: &str) -> bool {
    norm_sql_outside_quotes(a) == norm_sql_outside_quotes(b)
}

fn same_opt_sql(a: Option<&str>, b: Option<&str>) -> bool {
    match (opt_trimmed(a), opt_trimmed(b)) {
        (None, None) => true,
        (Some(x), Some(y)) => same_sql(&x, &y),
        _ => false,
    }
}

fn same_comment(a: Option<&str>, b: Option<&str>) -> bool {
    opt_trimmed(a) == opt_trimmed(b)
}

/// Computes the longest increasing subsequence of indices into `0..n`, returning
/// the subset of `seq` values that stay in relative order.
fn lis_values(seq: &[usize]) -> HashSet<usize> {
    if seq.is_empty() {
        return HashSet::new();
    }
    let n = seq.len();
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![None; n];
    let mut tail_idx: Vec<usize> = Vec::new();

    for (i, &x) in seq.iter().enumerate() {
        let pos = tails.partition_point(|&v| v < x);
        if pos == tails.len() {
            tails.push(x);
            tail_idx.push(i);
        } else {
            tails[pos] = x;
            tail_idx[pos] = i;
        }
        if pos > 0 {
            prev[i] = Some(tail_idx[pos - 1]);
        }
    }

    let mut keep = HashSet::new();
    let mut cur = tail_idx.last().copied();
    while let Some(i) = cur {
        keep.insert(seq[i]);
        cur = prev[i];
    }
    keep
}

/// Position plan for each moved existing column and each added column in target
/// left-to-right order.
enum TargetItem<'a> {
    Existing {
        orig: &'a StructColumn,
        edit: &'a EditColumn,
        orig_idx: usize,
    },
    Added(&'a EditColumn),
}

struct TargetPlacement<'a> {
    adds: Vec<(&'a EditColumn, Position)>,
    moves: HashMap<String, Position>,
    /// Ordered sequence of non-drop target operations for MySQL (existing moves
    /// and adds interleaved in target order, with stayed-in-place edits first).
    mysql_ops: Vec<MysqlTargetOp<'a>>,
}

enum MysqlTargetOp<'a> {
    ModifyInPlace(&'a StructColumn, &'a EditColumn),
    Move(&'a StructColumn, &'a EditColumn, Position),
    Add(&'a EditColumn, Position),
}

fn compute_placements<'a>(
    original: &'a [StructColumn],
    edited: &'a [EditColumn],
) -> (Vec<&'a StructColumn>, TargetPlacement<'a>) {
    let orig_by_name: HashMap<&str, (usize, &'a StructColumn)> = original
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.as_str(), (i, c)))
        .collect();

    let mut seen_origins: HashSet<&str> = HashSet::new();
    let mut dropped_names: HashSet<&str> = HashSet::new();
    let mut target_items: Vec<TargetItem<'a>> = Vec::new();

    for edit in edited {
        match edit.origin.as_deref() {
            Some(orig_name) => {
                if let Some(&(orig_idx, orig)) = orig_by_name.get(orig_name) {
                    seen_origins.insert(orig_name);
                    if edit.deleted {
                        dropped_names.insert(orig_name);
                    } else {
                        target_items.push(TargetItem::Existing {
                            orig,
                            edit,
                            orig_idx,
                        });
                    }
                } else if !edit.deleted {
                    target_items.push(TargetItem::Added(edit));
                }
            }
            None => {
                if !edit.deleted {
                    target_items.push(TargetItem::Added(edit));
                }
            }
        }
    }

    for orig in original {
        if !seen_origins.contains(orig.name.as_str()) {
            dropped_names.insert(orig.name.as_str());
        }
    }

    let drops: Vec<&'a StructColumn> = original
        .iter()
        .filter(|c| dropped_names.contains(c.name.as_str()))
        .collect();

    let surviving_seq: Vec<usize> = target_items
        .iter()
        .filter_map(|t| match t {
            TargetItem::Existing { orig_idx, .. } => Some(*orig_idx),
            TargetItem::Added(_) => None,
        })
        .collect();
    let anchored = lis_values(&surviving_seq);

    // Simulate the live column sequence after drops and in-place renames so
    // `FIRST`, `AFTER x`, and trailing `End` positions match MySQL execution.
    let mut live: Vec<String> = Vec::new();
    let mut mysql_ops: Vec<MysqlTargetOp<'a>> = Vec::new();

    // First collect surviving columns in original order (with their target names)
    // to represent the list after DROP + in-place CHANGE/MODIFY.
    let new_name_by_orig_idx: HashMap<usize, String> = target_items
        .iter()
        .filter_map(|t| match t {
            TargetItem::Existing { edit, orig_idx, .. } => {
                Some((*orig_idx, edit.name.trim().to_string()))
            }
            TargetItem::Added(_) => None,
        })
        .collect();
    for (idx, orig) in original.iter().enumerate() {
        if !dropped_names.contains(orig.name.as_str()) {
            live.push(
                new_name_by_orig_idx
                    .get(&idx)
                    .cloned()
                    .unwrap_or_else(|| orig.name.clone()),
            );
        }
    }

    // In-place modifications/renames that stay in the LIS run before moves/adds.
    for item in &target_items {
        if let TargetItem::Existing {
            orig,
            edit,
            orig_idx,
        } = item
            && anchored.contains(orig_idx)
        {
            mysql_ops.push(MysqlTargetOp::ModifyInPlace(orig, edit));
        }
    }

    let mut adds = Vec::new();
    let mut moves = HashMap::new();

    for (ti, item) in target_items.iter().enumerate() {
        let prev_name = if ti == 0 {
            None
        } else {
            Some(match &target_items[ti - 1] {
                TargetItem::Existing { edit, .. } | TargetItem::Added(edit) => {
                    edit.name.trim().to_string()
                }
            })
        };

        match item {
            TargetItem::Existing {
                orig,
                edit,
                orig_idx,
            } => {
                if anchored.contains(orig_idx) {
                    continue;
                }
                let name = edit.name.trim().to_string();
                let pos = match &prev_name {
                    None => Position::First,
                    Some(prev) => Position::After(prev.clone()),
                };
                if let Some(cur_pos) = live.iter().position(|n| n == &name) {
                    live.remove(cur_pos);
                }
                let insert_at = match &prev_name {
                    None => 0,
                    Some(prev) => live
                        .iter()
                        .position(|n| n == prev)
                        .map_or(live.len(), |i| i + 1),
                };
                live.insert(insert_at, name.clone());
                moves.insert(name, pos.clone());
                mysql_ops.push(MysqlTargetOp::Move(orig, edit, pos));
            }
            TargetItem::Added(edit) => {
                let name = edit.name.trim().to_string();
                let trailing_only_adds = target_items[ti + 1..]
                    .iter()
                    .all(|later| matches!(later, TargetItem::Added(_)));
                let prev_is_live_end = prev_name
                    .as_ref()
                    .is_some_and(|p| live.last().is_some_and(|l| l == p));
                let pos = if (prev_name.is_none() && live.is_empty())
                    || (trailing_only_adds && prev_is_live_end)
                {
                    Position::End
                } else {
                    match &prev_name {
                        None => Position::First,
                        Some(prev) => Position::After(prev.clone()),
                    }
                };
                let insert_at = match &pos {
                    Position::End => live.len(),
                    Position::First => 0,
                    Position::After(prev) => live
                        .iter()
                        .position(|n| n == prev)
                        .map_or(live.len(), |i| i + 1),
                };
                live.insert(insert_at, name);
                adds.push((*edit, pos.clone()));
                mysql_ops.push(MysqlTargetOp::Add(edit, pos));
            }
        }
    }

    (
        drops,
        TargetPlacement {
            adds,
            moves,
            mysql_ops,
        },
    )
}

fn is_single_quoted(s: &str) -> bool {
    let mut chars = s.chars();
    if chars.next() != Some('\'') {
        return false;
    }
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
            continue;
        }
        if c == '\'' {
            if chars.as_str().starts_with('\'') {
                chars.next();
            } else {
                return chars.as_str().is_empty();
            }
        }
    }
    false
}

fn is_sql_number(s: &str) -> bool {
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    if body.is_empty() {
        return false;
    }
    let mantissa = match body.split_once(['e', 'E']) {
        Some((m, e)) => {
            let e = e.strip_prefix(['+', '-']).unwrap_or(e);
            if e.is_empty() || !e.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            m
        }
        None => body,
    };
    if mantissa.is_empty() {
        return false;
    }
    let mut dots = 0usize;
    let mut has_digit = false;
    for b in mantissa.bytes() {
        if b.is_ascii_digit() {
            has_digit = true;
        } else if b == b'.' {
            dots += 1;
            if dots > 1 {
                return false;
            }
        } else {
            return false;
        }
    }
    has_digit
}

fn is_parenthesized_expr(s: &str) -> bool {
    if !s.starts_with('(') || !s.ends_with(')') {
        return false;
    }
    let mut depth = 0usize;
    let mut in_quote = false;
    let mut chars = s.char_indices().peekable();
    while let Some((i, ch)) = chars.next() {
        if in_quote {
            if ch == '\\' {
                chars.next();
            } else if ch == '\'' {
                if chars.peek().is_some_and(|&(_, next)| next == '\'') {
                    chars.next();
                } else {
                    in_quote = false;
                }
            }
            continue;
        }
        match ch {
            '\'' => in_quote = true,
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return i + 1 == s.len();
                }
            }
            _ => {}
        }
    }
    false
}

fn is_mysql_temporal_keyword(s: &str) -> bool {
    let head = if let Some((prefix, args)) = s.split_once('(')
        && let Some(inner) = args.strip_suffix(')')
        && inner.trim().bytes().all(|b| b.is_ascii_digit())
    {
        prefix.trim_end()
    } else {
        s
    };
    head.eq_ignore_ascii_case("CURRENT_TIMESTAMP")
        || head.eq_ignore_ascii_case("LOCALTIME")
        || head.eq_ignore_ascii_case("LOCALTIMESTAMP")
        || head.eq_ignore_ascii_case("CURRENT_DATE")
        || head.eq_ignore_ascii_case("CURRENT_TIME")
}

fn has_mysql_default_generated(extra: Option<&str>) -> bool {
    extra.is_some_and(|e| {
        e.split_whitespace()
            .any(|tok| tok.eq_ignore_ascii_case("DEFAULT_GENERATED"))
    })
}

/// Converts a server-reported default (`StructColumn.default`) into SQL-literal
/// form when seeding/diffing. MySQL 8 `information_schema.COLUMN_DEFAULT` returns
/// string defaults unquoted (`abc`) and expression defaults (`EXTRA` contains
/// `DEFAULT_GENERATED`) without their outer parentheses (`uuid()`), whereas
/// MariaDB quotes string defaults (`'abc'`) so any unquoted value is already an
/// expression, number, or `NULL`.
fn seed_default(
    d: Dialect,
    flavor: MysqlFlavor,
    type_name: &str,
    raw: Option<&str>,
    extra: Option<&str>,
) -> Option<String> {
    let s = opt_trimmed(raw)?;
    if d != Dialect::Mysql || flavor == MysqlFlavor::MariaDb {
        return Some(s);
    }
    if s.eq_ignore_ascii_case("NULL") || is_single_quoted(&s) || is_mysql_temporal_keyword(&s) {
        return Some(s);
    }
    if has_mysql_default_generated(extra) {
        if is_parenthesized_expr(&s) {
            Some(s)
        } else {
            Some(format!("({s})"))
        }
    } else if is_numeric_type(type_name) && is_sql_number(&s) {
        Some(s)
    } else {
        Some(ac::literal(&s))
    }
}

fn is_mysql_generated_extra(extra: Option<&str>) -> bool {
    let Some(e) = extra else {
        return false;
    };
    // MySQL 8 marks expression defaults with `DEFAULT_GENERATED`; only `VIRTUAL` /
    // `STORED` / `PERSISTENT GENERATED` columns are generated columns.
    let stripped = e.to_ascii_lowercase().replace("default_generated", "");
    stripped.contains("generated")
}

fn mysql_on_update_clause(extra: Option<&str>) -> Option<String> {
    let e = extra?.trim();
    let lower = e.to_ascii_lowercase();
    let idx = lower.find("on update ")?;
    let rest = e[idx + "on update ".len()..].trim_start();
    if rest.is_empty() {
        return None;
    }
    let mut end = 0usize;
    let mut depth = 0usize;
    for (i, ch) in rest.char_indices() {
        match ch {
            '(' => {
                depth += 1;
                end = i + 1;
            }
            ')' => {
                depth = depth.saturating_sub(1);
                end = i + 1;
                if depth == 0 {
                    break;
                }
            }
            c if depth == 0 && c.is_ascii_whitespace() => break,
            c => end = i + c.len_utf8(),
        }
    }
    let expr = rest[..end].trim();
    if expr.is_empty() {
        None
    } else {
        Some(format!("ON UPDATE {expr}"))
    }
}

#[derive(Default)]
struct ColumnDelta {
    rename_from: Option<String>,
    type_change: Option<(String, String)>,
    nullable_change: Option<bool>,
    default_change: Option<(Option<String>, Option<String>)>,
    comment_change: Option<(Option<String>, Option<String>)>,
}

impl ColumnDelta {
    fn between(d: Dialect, flavor: MysqlFlavor, orig: &StructColumn, edit: &EditColumn) -> Self {
        let new_name = edit.name.trim();
        let rename_from = (new_name != orig.name).then(|| orig.name.clone());

        let new_ty = edit.type_sql.trim();
        let type_change = (!same_column_type(d, &orig.type_name, new_ty)).then(|| {
            (
                display_type_for_dialect(d, &orig.type_name),
                new_ty.to_string(),
            )
        });

        let nullable_change = (edit.nullable != orig.nullable).then_some(edit.nullable);

        let orig_def = seed_default(
            d,
            flavor,
            &orig.type_name,
            orig.default.as_deref(),
            orig.extra.as_deref(),
        );
        let new_def = opt_trimmed(edit.default_sql.as_deref());
        let default_change =
            (!same_opt_sql(orig_def.as_deref(), new_def.as_deref())).then_some((orig_def, new_def));

        let orig_cmt = opt_trimmed(orig.comment.as_deref());
        let new_cmt = opt_trimmed(edit.comment.as_deref());
        let comment_change =
            (!same_comment(orig_cmt.as_deref(), new_cmt.as_deref())).then_some((orig_cmt, new_cmt));

        Self {
            rename_from,
            type_change,
            nullable_change,
            default_change,
            comment_change,
        }
    }

    fn has_definition_change(&self) -> bool {
        self.rename_from.is_some()
            || self.type_change.is_some()
            || self.nullable_change.is_some()
            || self.default_change.is_some()
            || self.comment_change.is_some()
    }

    fn is_rename_only(&self) -> bool {
        self.rename_from.is_some()
            && self.type_change.is_none()
            && self.nullable_change.is_none()
            && self.default_change.is_none()
            && self.comment_change.is_none()
    }
}

/// Computes the column changes between `original` and `edited` for dialect `d`.
pub fn diff(
    d: Dialect,
    flavor: MysqlFlavor,
    original: &[StructColumn],
    edited: &[EditColumn],
) -> Vec<Change> {
    let (drops, placements) = compute_placements(original, edited);
    let mut changes = Vec::new();

    for d in drops {
        changes.push(Change::Drop {
            name: d.name.clone(),
        });
    }

    let orig_by_name: HashMap<&str, &StructColumn> =
        original.iter().map(|c| (c.name.as_str(), c)).collect();

    for edit in edited {
        if edit.deleted {
            continue;
        }
        let Some(orig_name) = edit.origin.as_deref() else {
            continue;
        };
        let Some(&orig) = orig_by_name.get(orig_name) else {
            continue;
        };
        let col_name = edit.name.trim().to_string();
        let delta = ColumnDelta::between(d, flavor, orig, edit);
        if let Some(from) = delta.rename_from {
            changes.push(Change::Rename {
                from,
                to: col_name.clone(),
            });
        }
        if let Some((from, to)) = delta.type_change {
            changes.push(Change::SetType {
                column: col_name.clone(),
                from,
                to,
            });
        }
        if let Some(nullable) = delta.nullable_change {
            changes.push(Change::SetNullable {
                column: col_name.clone(),
                nullable,
            });
        }
        if let Some((from, to)) = delta.default_change {
            changes.push(Change::SetDefault {
                column: col_name.clone(),
                from,
                to,
            });
        }
        if let Some((from, to)) = delta.comment_change {
            changes.push(Change::SetComment {
                column: col_name.clone(),
                from,
                to,
            });
        }
        if d == Dialect::Mysql
            && let Some(pos) = placements.moves.get(&col_name)
        {
            changes.push(Change::Move {
                column: col_name,
                position: pos.clone(),
            });
        }
    }

    for (edit, pos) in placements.adds {
        changes.push(Change::Add {
            column: edit.clone(),
            position: if d == Dialect::Mysql {
                pos
            } else {
                Position::End
            },
        });
    }

    changes
}

fn validate(edited: &[EditColumn]) -> Result<(), Invalid> {
    let mut seen = HashSet::new();
    for row in edited {
        if row.deleted {
            continue;
        }
        let name = row.name.trim();
        if name.is_empty() {
            return Err(Invalid::NoName);
        }
        if row.type_sql.trim().is_empty() {
            return Err(Invalid::NoType);
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(Invalid::DuplicateName(name.to_string()));
        }
    }
    Ok(())
}

fn to_new_column(edit: &EditColumn, position: Position) -> NewColumn {
    NewColumn {
        name: edit.name.trim().to_string(),
        type_sql: edit.type_sql.trim().to_string(),
        nullable: edit.nullable,
        default_sql: opt_trimmed(edit.default_sql.as_deref()).unwrap_or_default(),
        comment: opt_trimmed(edit.comment.as_deref()).unwrap_or_default(),
        position,
    }
}

fn mysql_col_def(
    orig: &StructColumn,
    edit: &EditColumn,
    position: Option<&Position>,
    quote: &dyn Fn(&str) -> String,
) -> String {
    let mut def = edit.type_sql.trim().to_string();
    if let Some(d) = opt_trimmed(edit.default_sql.as_deref()) {
        def.push_str(&format!(" DEFAULT {d}"));
    }
    if edit.nullable {
        def.push_str(" NULL");
    } else {
        def.push_str(" NOT NULL");
    }
    if let Some(on_update) = mysql_on_update_clause(orig.extra.as_deref()) {
        def.push(' ');
        def.push_str(&on_update);
    }
    if orig.auto_increment {
        def.push_str(" AUTO_INCREMENT");
    }
    if let Some(c) = opt_trimmed(edit.comment.as_deref()) {
        def.push_str(&format!(" COMMENT {}", ac::literal(&c)));
    }
    if let Some(pos) = position {
        match pos {
            Position::End => {}
            Position::First => def.push_str(" FIRST"),
            Position::After(x) => def.push_str(&format!(" AFTER {}", quote(x))),
        }
    }
    def
}

struct RenameTask {
    key: usize,
    from: String,
    to: String,
}

struct RenameStep {
    from: String,
    to: String,
}

/// Orders renames so that any target name currently occupied by another renamed
/// column is freed first, breaking cycles (`a <-> b`, etc.) via a fresh
/// `__locus_tmp_<n>` identifier.
fn order_renames(
    mut tasks: Vec<RenameTask>,
    existing_and_target_names: &HashSet<String>,
) -> Vec<RenameStep> {
    let mut used: HashSet<String> = existing_and_target_names
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();
    let mut steps = Vec::new();
    let mut tmp_counter = 0usize;

    while !tasks.is_empty() {
        let ready_pos = tasks.iter().position(|t| {
            !tasks
                .iter()
                .any(|other| other.key != t.key && other.from.eq_ignore_ascii_case(&t.to))
        });

        if let Some(idx) = ready_pos {
            let task = tasks.remove(idx);
            steps.push(RenameStep {
                from: task.from,
                to: task.to,
            });
            continue;
        }

        let tmp = loop {
            let cand = format!("__locus_tmp_{tmp_counter}");
            tmp_counter += 1;
            if used.insert(cand.to_ascii_lowercase()) {
                break cand;
            }
        };
        let orig_from = std::mem::replace(&mut tasks[0].from, tmp.clone());
        steps.push(RenameStep {
            from: orig_from,
            to: tmp,
        });
    }

    steps
}

fn collect_used_names(original: &[StructColumn], edited: &[EditColumn]) -> HashSet<String> {
    let mut names = HashSet::new();
    for c in original {
        names.insert(c.name.clone());
    }
    for e in edited {
        if !e.deleted {
            names.insert(e.name.trim().to_string());
        }
    }
    names
}

#[derive(PartialEq, Eq)]
enum TypeDim {
    Nums(Vec<u64>),
    Max,
}

fn parse_base_and_dim(ty: &str) -> Option<(String, TypeDim)> {
    let norm = norm_sql_outside_quotes(ty);
    let open = norm.find('(')?;
    let close = norm.rfind(')')?;
    if !norm[close + 1..].trim().is_empty() {
        return None;
    }
    let mut base = norm[..open].trim().to_string();
    if base == "character varying" || base == "char varying" {
        base = "varchar".to_string();
    }
    let inner = norm[open + 1..close].trim();
    if inner == "max" {
        return Some((base, TypeDim::Max));
    }
    let mut nums = Vec::new();
    for part in inner.split(',') {
        let n: u64 = part.trim().parse().ok()?;
        nums.push(n);
    }
    if nums.is_empty() || nums.len() > 2 {
        return None;
    }
    Some((base, TypeDim::Nums(nums)))
}

fn is_pure_type_widening(from: &str, to: &str) -> bool {
    let (Some((b1, d1)), Some((b2, d2))) = (parse_base_and_dim(from), parse_base_and_dim(to))
    else {
        return false;
    };
    if b1 != b2 {
        return false;
    }
    match (d1, d2) {
        (_, TypeDim::Max) => true,
        (TypeDim::Max, TypeDim::Nums(_)) => false,
        (TypeDim::Nums(a), TypeDim::Nums(b)) => match (a.as_slice(), b.as_slice()) {
            ([n1], [n2]) => n2 >= n1,
            ([p1, s1], [p2, s2]) => p2 >= p1 && s2 >= s1 && p2 - s2 >= p1 - s1,
            _ => false,
        },
    }
}

fn record_destructive(
    d: Dialect,
    flavor: MysqlFlavor,
    drops: &[&StructColumn],
    edited: &[EditColumn],
    orig_by_name: &HashMap<&str, &StructColumn>,
    destructive: &mut Vec<Destructive>,
) {
    for drop_col in drops {
        destructive.push(Destructive::DropColumn(drop_col.name.clone()));
    }
    for edit in edited {
        if edit.deleted {
            continue;
        }
        let Some(orig) = edit
            .origin
            .as_deref()
            .and_then(|n| orig_by_name.get(n).copied())
        else {
            continue;
        };
        let delta = ColumnDelta::between(d, flavor, orig, edit);
        if let Some((from, to)) = delta.type_change
            && !is_pure_type_widening(&from, &to)
        {
            destructive.push(Destructive::ChangeType {
                column: edit.name.trim().to_string(),
                from,
                to,
            });
        }
    }
}

enum ScheduledMysqlOp<'a> {
    Modify {
        key: usize,
        orig: &'a StructColumn,
        edit: &'a EditColumn,
        rename_from: Option<String>,
        rename_only: bool,
    },
    Move {
        key: usize,
        orig: &'a StructColumn,
        edit: &'a EditColumn,
        pos: Position,
        rename_from: Option<String>,
    },
    Add {
        edit: &'a EditColumn,
        pos: Position,
    },
}

impl<'a> ScheduledMysqlOp<'a> {
    fn pending_rename(&self) -> Option<(usize, &str, &str)> {
        match self {
            Self::Modify {
                key,
                edit,
                rename_from: Some(from),
                ..
            }
            | Self::Move {
                key,
                edit,
                rename_from: Some(from),
                ..
            } => Some((*key, from.as_str(), edit.name.trim())),
            _ => None,
        }
    }
}

fn mysql_after_ready(op: &ScheduledMysqlOp<'_>, remaining_renames: &[(usize, &str, &str)]) -> bool {
    match op {
        ScheduledMysqlOp::Modify { .. } => true,
        ScheduledMysqlOp::Move { key, pos, .. } => match pos {
            Position::After(target) => !remaining_renames
                .iter()
                .any(|&(rk, _, other_to)| rk != *key && other_to.eq_ignore_ascii_case(target)),
            _ => true,
        },
        ScheduledMysqlOp::Add { pos, .. } => match pos {
            Position::After(target) => !remaining_renames
                .iter()
                .any(|&(_, _, other_to)| other_to.eq_ignore_ascii_case(target)),
            _ => true,
        },
    }
}

fn mysql_op_ready(op: &ScheduledMysqlOp<'_>, remaining_renames: &[(usize, &str, &str)]) -> bool {
    match op {
        ScheduledMysqlOp::Modify {
            key,
            edit,
            rename_from,
            ..
        } => rename_from.as_ref().is_none_or(|_| {
            let to = edit.name.trim();
            !remaining_renames
                .iter()
                .any(|&(rk, rfrom, _)| rk != *key && rfrom.eq_ignore_ascii_case(to))
        }),
        ScheduledMysqlOp::Move {
            key,
            edit,
            rename_from,
            ..
        } => {
            let to = edit.name.trim();
            let to_free = rename_from.as_ref().is_none_or(|_| {
                !remaining_renames
                    .iter()
                    .any(|&(rk, rfrom, _)| rk != *key && rfrom.eq_ignore_ascii_case(to))
            });
            to_free && mysql_after_ready(op, remaining_renames)
        }
        ScheduledMysqlOp::Add { edit, .. } => {
            let name = edit.name.trim();
            let name_free = !remaining_renames
                .iter()
                .any(|&(_, rfrom, _)| rfrom.eq_ignore_ascii_case(name));
            name_free && mysql_after_ready(op, remaining_renames)
        }
    }
}

fn plan_mysql(
    caps: MysqlCaps,
    qual: &str,
    drops: &[&StructColumn],
    ops: &[MysqlTargetOp<'_>],
    quote: &dyn Fn(&str) -> String,
    unsupported: &mut Vec<Unsupported>,
) -> Vec<String> {
    let mut clauses = Vec::new();
    for d in drops {
        clauses.push(format!("DROP COLUMN {}", quote(&d.name)));
    }

    // Filter out generated-column definition/position changes. Rename cycles
    // (`a <-> b`, etc.) execute directly in a single MySQL / MariaDB `ALTER TABLE`.
    let mut modify_ops = Vec::new();
    let mut move_add_ops = Vec::new();
    let mut next_key = 0usize;

    for op in ops {
        match op {
            MysqlTargetOp::ModifyInPlace(orig, edit) => {
                let delta = ColumnDelta::between(Dialect::Mysql, caps.flavor, orig, edit);
                if !delta.has_definition_change() {
                    continue;
                }
                if is_mysql_generated_extra(orig.extra.as_deref()) {
                    unsupported.push(Unsupported {
                        column: edit.name.trim().to_string(),
                        reason: UnsupportedReason::GeneratedColumn,
                    });
                    continue;
                }
                let key = next_key;
                next_key += 1;
                let rename_only = caps.rename_column && delta.is_rename_only();
                modify_ops.push(ScheduledMysqlOp::Modify {
                    key,
                    orig,
                    edit,
                    rename_from: delta.rename_from,
                    rename_only,
                });
            }
            MysqlTargetOp::Move(orig, edit, pos) => {
                if is_mysql_generated_extra(orig.extra.as_deref()) {
                    unsupported.push(Unsupported {
                        column: edit.name.trim().to_string(),
                        reason: UnsupportedReason::GeneratedColumn,
                    });
                    continue;
                }
                let delta = ColumnDelta::between(Dialect::Mysql, caps.flavor, orig, edit);
                let key = next_key;
                next_key += 1;
                move_add_ops.push(ScheduledMysqlOp::Move {
                    key,
                    orig,
                    edit,
                    pos: pos.clone(),
                    rename_from: delta.rename_from,
                });
            }
            MysqlTargetOp::Add(edit, pos) => {
                move_add_ops.push(ScheduledMysqlOp::Add {
                    edit,
                    pos: pos.clone(),
                });
            }
        }
    }

    let emit_op = |op: ScheduledMysqlOp<'_>, out: &mut Vec<String>| match op {
        ScheduledMysqlOp::Modify {
            orig,
            edit,
            rename_from,
            rename_only,
            ..
        } => {
            if let Some(from) = rename_from {
                if rename_only {
                    out.push(format!(
                        "RENAME COLUMN {} TO {}",
                        quote(&from),
                        quote(edit.name.trim())
                    ));
                } else {
                    let def = mysql_col_def(orig, edit, None, quote);
                    out.push(format!(
                        "CHANGE COLUMN {} {} {def}",
                        quote(&from),
                        quote(edit.name.trim())
                    ));
                }
            } else {
                let def = mysql_col_def(orig, edit, None, quote);
                out.push(format!("MODIFY COLUMN {} {def}", quote(edit.name.trim())));
            }
        }
        ScheduledMysqlOp::Move {
            orig,
            edit,
            pos,
            rename_from,
            ..
        } => {
            let def = mysql_col_def(orig, edit, Some(&pos), quote);
            if let Some(from) = rename_from {
                out.push(format!(
                    "CHANGE COLUMN {} {} {def}",
                    quote(&from),
                    quote(edit.name.trim())
                ));
            } else {
                out.push(format!("MODIFY COLUMN {} {def}", quote(edit.name.trim())));
            }
        }
        ScheduledMysqlOp::Add { edit, pos } => {
            let nc = to_new_column(edit, pos);
            out.push(ac::mysql_add_clause(&nc, quote));
        }
    };

    while !modify_ops.is_empty() || !move_add_ops.is_empty() {
        let remaining_renames: Vec<(usize, &str, &str)> = modify_ops
            .iter()
            .chain(move_add_ops.iter())
            .filter_map(ScheduledMysqlOp::pending_rename)
            .collect();

        if let Some(idx) = modify_ops
            .iter()
            .position(|op| mysql_op_ready(op, &remaining_renames))
        {
            let op = modify_ops.remove(idx);
            emit_op(op, &mut clauses);
        } else if let Some(idx) = move_add_ops
            .iter()
            .position(|op| mysql_op_ready(op, &remaining_renames))
        {
            let op = move_add_ops.remove(idx);
            emit_op(op, &mut clauses);
        } else if let Some(idx) = modify_ops
            .iter()
            .position(|op| op.pending_rename().is_some())
        {
            // Break a rename cycle (`a <-> b`) cleanly in one ALTER TABLE.
            let op = modify_ops.remove(idx);
            emit_op(op, &mut clauses);
        } else if let Some(idx) = move_add_ops.iter().position(|op| {
            op.pending_rename().is_some() && mysql_after_ready(op, &remaining_renames)
        }) {
            let op = move_add_ops.remove(idx);
            emit_op(op, &mut clauses);
        } else if let Some(idx) = move_add_ops
            .iter()
            .position(|op| op.pending_rename().is_some())
        {
            let op = move_add_ops.remove(idx);
            emit_op(op, &mut clauses);
        } else if !modify_ops.is_empty() {
            let op = modify_ops.remove(0);
            emit_op(op, &mut clauses);
        } else if !move_add_ops.is_empty() {
            let op = move_add_ops.remove(0);
            emit_op(op, &mut clauses);
        }
    }

    if clauses.is_empty() {
        Vec::new()
    } else {
        vec![format!("ALTER TABLE {qual} {}", clauses.join(", "))]
    }
}

fn collect_ordered_renames<'a>(
    d: Dialect,
    edited: &'a [EditColumn],
    orig_by_name: &HashMap<&str, &'a StructColumn>,
    used_names: &HashSet<String>,
) -> Vec<RenameStep> {
    let mut tasks = Vec::new();
    for (idx, edit) in edited.iter().enumerate() {
        if edit.deleted {
            continue;
        }
        let Some(orig) = edit
            .origin
            .as_deref()
            .and_then(|n| orig_by_name.get(n).copied())
        else {
            continue;
        };
        let delta = ColumnDelta::between(d, MysqlFlavor::Mysql, orig, edit);
        if let Some(from) = delta.rename_from {
            tasks.push(RenameTask {
                key: idx,
                from,
                to: edit.name.trim().to_string(),
            });
        }
    }
    order_renames(tasks, used_names)
}

fn plan_postgres(
    schema: &str,
    table: &str,
    qual: &str,
    drops: &[&StructColumn],
    edited: &[EditColumn],
    orig_by_name: &HashMap<&str, &StructColumn>,
    adds: &[(&EditColumn, Position)],
    used_names: &HashSet<String>,
    quote: &dyn Fn(&str) -> String,
) -> Vec<String> {
    let mut stmts = Vec::new();
    for d in drops {
        stmts.push(format!("ALTER TABLE {qual} DROP COLUMN {}", quote(&d.name)));
    }
    for step in collect_ordered_renames(Dialect::Postgres, edited, orig_by_name, used_names) {
        stmts.push(format!(
            "ALTER TABLE {qual} RENAME COLUMN {} TO {}",
            quote(&step.from),
            quote(&step.to)
        ));
    }
    for edit in edited {
        if edit.deleted {
            continue;
        }
        let Some(orig) = edit
            .origin
            .as_deref()
            .and_then(|n| orig_by_name.get(n).copied())
        else {
            continue;
        };
        let col_name = edit.name.trim();
        let qcol = quote(col_name);
        let delta = ColumnDelta::between(Dialect::Postgres, MysqlFlavor::Mysql, orig, edit);
        if let Some((_, to)) = delta.type_change {
            stmts.push(format!("ALTER TABLE {qual} ALTER COLUMN {qcol} TYPE {to}"));
        }
        if let Some(nullable) = delta.nullable_change {
            let op = if nullable {
                "DROP NOT NULL"
            } else {
                "SET NOT NULL"
            };
            stmts.push(format!("ALTER TABLE {qual} ALTER COLUMN {qcol} {op}"));
        }
        if let Some((_, to_def)) = delta.default_change {
            match to_def {
                Some(d) => stmts.push(format!(
                    "ALTER TABLE {qual} ALTER COLUMN {qcol} SET DEFAULT {d}"
                )),
                None => stmts.push(format!(
                    "ALTER TABLE {qual} ALTER COLUMN {qcol} DROP DEFAULT"
                )),
            }
        }
        if let Some((_, to_cmt)) = delta.comment_change {
            match to_cmt {
                Some(c) => stmts.push(format!(
                    "COMMENT ON COLUMN {qual}.{qcol} IS {}",
                    ac::literal(&c)
                )),
                None => stmts.push(format!("COMMENT ON COLUMN {qual}.{qcol} IS NULL")),
            }
        }
    }
    for (edit, _) in adds {
        let nc = to_new_column(edit, Position::End);
        if let Ok(s) = ac::statements(Dialect::Postgres, schema, table, &nc, quote) {
            stmts.extend(s);
        }
    }
    stmts
}

fn plan_oracle(
    schema: &str,
    table: &str,
    qual: &str,
    drops: &[&StructColumn],
    edited: &[EditColumn],
    orig_by_name: &HashMap<&str, &StructColumn>,
    adds: &[(&EditColumn, Position)],
    used_names: &HashSet<String>,
    quote: &dyn Fn(&str) -> String,
) -> Vec<String> {
    let mut stmts = Vec::new();
    for d in drops {
        stmts.push(format!("ALTER TABLE {qual} DROP COLUMN {}", quote(&d.name)));
    }
    for step in collect_ordered_renames(Dialect::Oracle, edited, orig_by_name, used_names) {
        stmts.push(format!(
            "ALTER TABLE {qual} RENAME COLUMN {} TO {}",
            quote(&step.from),
            quote(&step.to)
        ));
    }
    for edit in edited {
        if edit.deleted {
            continue;
        }
        let Some(orig) = edit
            .origin
            .as_deref()
            .and_then(|n| orig_by_name.get(n).copied())
        else {
            continue;
        };
        let col_name = edit.name.trim();
        let qcol = quote(col_name);
        let delta = ColumnDelta::between(Dialect::Oracle, MysqlFlavor::Mysql, orig, edit);
        if delta.type_change.is_some()
            || delta.default_change.is_some()
            || delta.nullable_change.is_some()
        {
            let mut parts = vec![qcol.clone()];
            if let Some((_, to)) = &delta.type_change {
                parts.push(to.clone());
            }
            if let Some((_, to_def)) = &delta.default_change {
                match to_def {
                    Some(d) => parts.push(format!("DEFAULT {d}")),
                    None => parts.push("DEFAULT NULL".to_string()),
                }
            }
            // Oracle errors (`ORA-01451`) if `MODIFY (x NULL)` is emitted when already nullable.
            if let Some(nullable) = delta.nullable_change {
                parts.push(if nullable { "NULL" } else { "NOT NULL" }.to_string());
            }
            stmts.push(format!("ALTER TABLE {qual} MODIFY ({})", parts.join(" ")));
        }
        if let Some((_, to_cmt)) = delta.comment_change {
            let text = to_cmt.unwrap_or_default();
            stmts.push(format!(
                "COMMENT ON COLUMN {qual}.{qcol} IS {}",
                ac::literal(&text)
            ));
        }
    }
    for (edit, _) in adds {
        let nc = to_new_column(edit, Position::End);
        if let Ok(s) = ac::statements(Dialect::Oracle, schema, table, &nc, quote) {
            stmts.extend(s);
        }
    }
    stmts
}

/// Drops the default of `column`, a constraint of its own that often has a generated
/// name; `DROP COLUMN` and a change of type are refused while it is there. `then` runs
/// after it, and `default` puts one back under the same name.
/// One batch without `;`, so that an editor does not cut it off from its variables,
/// which are numbered with `i` to let several batches run as one script.
fn mssql_replace_default(
    i: usize,
    qual: &str,
    column: &str,
    then: Option<&str>,
    default: Option<(&str, &str)>,
) -> String {
    let lit = ac::mssql_literal;
    let mut sql = format!(
        "DECLARE @df{i} sysname = (SELECT dc.name FROM sys.default_constraints dc \
         JOIN sys.columns c ON c.default_object_id = dc.object_id \
         WHERE dc.parent_object_id = OBJECT_ID({}) AND c.name = {})\n\
         DECLARE @sql{i} nvarchar(max) = {} + QUOTENAME(@df{i})\n\
         EXEC(@sql{i})",
        lit(qual),
        lit(column),
        lit(&format!("ALTER TABLE {qual} DROP CONSTRAINT ")),
    );
    if let Some(then) = then {
        sql.push_str(&format!("\n{then}"));
    }
    if let Some((expr, qcol)) = default {
        sql.push_str(&format!(
            "\nSET @sql{i} = {} + QUOTENAME(@df{i}) + {}\nEXEC(@sql{i})",
            lit(&format!("ALTER TABLE {qual} ADD CONSTRAINT ")),
            lit(&format!(" DEFAULT {expr} FOR {qcol}")),
        ));
    }
    sql
}

fn plan_sql_server(
    schema: &str,
    table: &str,
    qual: &str,
    drops: &[&StructColumn],
    edited: &[EditColumn],
    orig_by_name: &HashMap<&str, &StructColumn>,
    adds: &[(&EditColumn, Position)],
    used_names: &HashSet<String>,
    quote: &dyn Fn(&str) -> String,
    unsupported: &mut Vec<Unsupported>,
) -> Vec<String> {
    let mut stmts = Vec::new();
    let mut batches = 0;
    for d in drops {
        if d.default.is_some() {
            stmts.push(mssql_replace_default(batches, qual, &d.name, None, None));
            batches += 1;
        }
        stmts.push(format!("ALTER TABLE {qual} DROP COLUMN {}", quote(&d.name)));
    }
    for step in collect_ordered_renames(Dialect::SqlServer, edited, orig_by_name, used_names) {
        let target = format!("{qual}.{}", quote(&step.from));
        stmts.push(format!(
            "EXEC sp_rename {}, {}, 'COLUMN'",
            ac::mssql_literal(&target),
            ac::mssql_literal(&step.to)
        ));
    }
    for edit in edited {
        if edit.deleted {
            continue;
        }
        let Some(orig) = edit
            .origin
            .as_deref()
            .and_then(|n| orig_by_name.get(n).copied())
        else {
            continue;
        };
        let col_name = edit.name.trim();
        let qcol = quote(col_name);
        let delta = ColumnDelta::between(Dialect::SqlServer, MysqlFlavor::Mysql, orig, edit);
        // `extra` is the expression of a computed column.
        if orig.extra.is_some()
            && (delta.type_change.is_some()
                || delta.nullable_change.is_some()
                || delta.default_change.is_some())
        {
            unsupported.push(Unsupported {
                column: col_name.to_string(),
                reason: UnsupportedReason::GeneratedColumn,
            });
            continue;
        }
        let alter = (delta.type_change.is_some() || delta.nullable_change.is_some()).then(|| {
            let null_kw = if edit.nullable { "NULL" } else { "NOT NULL" };
            format!(
                "ALTER TABLE {qual} ALTER COLUMN {qcol} {} {null_kw}",
                edit.type_sql.trim()
            )
        });
        let new_default = opt_trimmed(edit.default_sql.as_deref());
        if orig.default.is_some() && (delta.default_change.is_some() || delta.type_change.is_some())
        {
            stmts.push(mssql_replace_default(
                batches,
                qual,
                col_name,
                alter.as_deref(),
                new_default.as_deref().map(|d| (d, qcol.as_str())),
            ));
            batches += 1;
        } else {
            stmts.extend(alter);
            if let (Some(_), Some(d)) = (&delta.default_change, &new_default) {
                stmts.push(format!("ALTER TABLE {qual} ADD DEFAULT {d} FOR {qcol}"));
            }
        }
        if let Some((from, to)) = &delta.comment_change {
            let proc = match (from, to) {
                (None, _) => "sp_addextendedproperty",
                (Some(_), Some(_)) => "sp_updateextendedproperty",
                (Some(_), None) => "sp_dropextendedproperty",
            };
            stmts.push(ac::mssql_comment(
                proc,
                schema,
                table,
                col_name,
                to.as_deref(),
            ));
        }
    }
    for (edit, _) in adds {
        let nc = to_new_column(edit, Position::End);
        if let Ok(s) = ac::statements(Dialect::SqlServer, schema, table, &nc, quote) {
            stmts.extend(s);
        }
    }
    stmts
}

fn plan_sqlite(
    schema: &str,
    table: &str,
    qual: &str,
    drops: &[&StructColumn],
    edited: &[EditColumn],
    orig_by_name: &HashMap<&str, &StructColumn>,
    adds: &[(&EditColumn, Position)],
    used_names: &HashSet<String>,
    quote: &dyn Fn(&str) -> String,
    unsupported: &mut Vec<Unsupported>,
) -> Vec<String> {
    let mut stmts = Vec::new();
    for d in drops {
        stmts.push(format!("ALTER TABLE {qual} DROP COLUMN {}", quote(&d.name)));
    }
    for step in collect_ordered_renames(Dialect::Sqlite, edited, orig_by_name, used_names) {
        stmts.push(format!(
            "ALTER TABLE {qual} RENAME COLUMN {} TO {}",
            quote(&step.from),
            quote(&step.to)
        ));
    }
    for edit in edited {
        if edit.deleted {
            continue;
        }
        let Some(orig) = edit
            .origin
            .as_deref()
            .and_then(|n| orig_by_name.get(n).copied())
        else {
            continue;
        };
        let col_name = edit.name.trim();
        let delta = ColumnDelta::between(Dialect::Sqlite, MysqlFlavor::Mysql, orig, edit);
        if delta.type_change.is_some() {
            unsupported.push(Unsupported {
                column: col_name.to_string(),
                reason: UnsupportedReason::NeedsRebuild {
                    what: "type".into(),
                },
            });
        }
        if delta.nullable_change.is_some() {
            unsupported.push(Unsupported {
                column: col_name.to_string(),
                reason: UnsupportedReason::NeedsRebuild {
                    what: "nullable".into(),
                },
            });
        }
        if delta.default_change.is_some() {
            unsupported.push(Unsupported {
                column: col_name.to_string(),
                reason: UnsupportedReason::NeedsRebuild {
                    what: "default".into(),
                },
            });
        }
        if delta.comment_change.is_some() {
            unsupported.push(Unsupported {
                column: col_name.to_string(),
                reason: UnsupportedReason::NoComments,
            });
        }
    }
    for (edit, _) in adds {
        let nc = to_new_column(edit, Position::End);
        if let Ok(s) = ac::statements(Dialect::Sqlite, schema, table, &nc, quote) {
            stmts.extend(s);
        }
    }
    stmts
}

/// Validates `edited` against `original` and plans the dialect-specific DDL
/// statements, transactionality, destructive hints, and unsupported changes.
pub fn plan(
    d: Dialect,
    mysql: impl Into<MysqlCaps>,
    schema: &str,
    table: &str,
    original: &[StructColumn],
    edited: &[EditColumn],
    quote: &dyn Fn(&str) -> String,
) -> Result<Plan, Invalid> {
    validate(edited)?;

    let caps = mysql.into();
    let (drops, placements) = compute_placements(original, edited);
    let orig_by_name: HashMap<&str, &StructColumn> =
        original.iter().map(|c| (c.name.as_str(), c)).collect();
    let used_names = collect_used_names(original, edited);
    let qual = ac::qualify(schema, table, quote);

    let mut destructive = Vec::new();
    record_destructive(
        d,
        caps.flavor,
        &drops,
        edited,
        &orig_by_name,
        &mut destructive,
    );

    let mut unsupported = Vec::new();
    let (statements, transactional) = match d {
        Dialect::Mysql => (
            plan_mysql(
                caps,
                &qual,
                &drops,
                &placements.mysql_ops,
                quote,
                &mut unsupported,
            ),
            false,
        ),
        Dialect::Postgres => (
            plan_postgres(
                schema,
                table,
                &qual,
                &drops,
                edited,
                &orig_by_name,
                &placements.adds,
                &used_names,
                quote,
            ),
            true,
        ),
        Dialect::Oracle => (
            plan_oracle(
                schema,
                table,
                &qual,
                &drops,
                edited,
                &orig_by_name,
                &placements.adds,
                &used_names,
                quote,
            ),
            false,
        ),
        Dialect::SqlServer => (
            plan_sql_server(
                schema,
                table,
                &qual,
                &drops,
                edited,
                &orig_by_name,
                &placements.adds,
                &used_names,
                quote,
                &mut unsupported,
            ),
            true,
        ),
        Dialect::Sqlite => (
            plan_sqlite(
                schema,
                table,
                &qual,
                &drops,
                edited,
                &orig_by_name,
                &placements.adds,
                &used_names,
                quote,
                &mut unsupported,
            ),
            true,
        ),
    };

    Ok(Plan {
        statements,
        transactional,
        destructive,
        unsupported,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn backtick(n: &str) -> String {
        format!("`{}`", n.replace('`', "``"))
    }
    fn dquote(n: &str) -> String {
        format!("\"{}\"", n.replace('"', "\"\""))
    }
    fn bracket(n: &str) -> String {
        format!("[{}]", n.replace(']', "]]"))
    }

    fn quote_for(d: Dialect) -> &'static dyn Fn(&str) -> String {
        match d {
            Dialect::Mysql => &backtick,
            Dialect::SqlServer => &bracket,
            _ => &dquote,
        }
    }

    fn orig(name: &str, ty: &str) -> StructColumn {
        StructColumn {
            name: name.into(),
            type_name: ty.into(),
            nullable: true,
            default: None,
            primary_key: false,
            auto_increment: false,
            comment: None,
            extra: None,
        }
    }

    fn new_edit(name: &str, ty: &str) -> EditColumn {
        EditColumn {
            origin: None,
            name: name.into(),
            type_sql: ty.into(),
            nullable: true,
            default_sql: None,
            comment: None,
            deleted: false,
        }
    }

    #[test]
    fn noop_diff_and_case_whitespace_normalization() {
        let cols = vec![
            StructColumn {
                nullable: false,
                default: Some("CURRENT_TIMESTAMP".into()),
                comment: Some("created".into()),
                ..orig("created_at", "varchar(255)")
            },
            orig("title", "character varying(255)"),
            orig("status", "enum('Active', 'Draft')"),
        ];
        for d in [
            Dialect::Mysql,
            Dialect::Postgres,
            Dialect::Oracle,
            Dialect::Sqlite,
            Dialect::SqlServer,
        ] {
            let mut edited = from_original(d, MysqlFlavor::Mysql, &cols);
            edited[0].type_sql = "  VARCHAR ( 255 ) ".into();
            edited[0].default_sql = Some(" current_timestamp ".into());
            edited[0].comment = Some(" created ".into());
            edited[2].type_sql = "ENUM('Active','Draft')".into();

            assert!(
                diff(d, MysqlFlavor::Mysql, &cols, &edited).is_empty(),
                "{d:?}"
            );
            let p = plan(
                d,
                MysqlFlavor::Mysql,
                "s",
                "t",
                &cols,
                &edited,
                quote_for(d),
            )
            .unwrap();
            assert!(p.statements.is_empty(), "{d:?}: {:?}", p.statements);
            assert!(p.destructive.is_empty());
            assert!(p.unsupported.is_empty());
        }

        // Changing case inside a quoted ENUM literal IS a real type change.
        let mut edited = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        edited[2].type_sql = "enum('active', 'Draft')".into();
        assert_eq!(
            diff(Dialect::Mysql, MysqlFlavor::Mysql, &cols, &edited),
            vec![Change::SetType {
                column: "status".into(),
                from: "enum('Active', 'Draft')".into(),
                to: "enum('active', 'Draft')".into(),
            }]
        );
    }

    #[test]
    fn validation_empty_name() {
        let cols = vec![orig("id", "int")];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "   ".into();
        assert_eq!(
            plan(
                Dialect::Mysql,
                MysqlFlavor::Mysql,
                "s",
                "t",
                &cols,
                &e,
                &backtick
            ),
            Err(Invalid::NoName)
        );
    }

    #[test]
    fn validation_empty_type() {
        let cols = vec![orig("id", "int")];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].type_sql = "  ".into();
        assert_eq!(
            plan(
                Dialect::Mysql,
                MysqlFlavor::Mysql,
                "s",
                "t",
                &cols,
                &e,
                &backtick
            ),
            Err(Invalid::NoType)
        );
    }

    #[test]
    fn validation_duplicate_name_case_insensitive() {
        let cols = vec![orig("id", "int"), orig("other", "text")];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[1].name = "ID".into();
        assert_eq!(
            plan(
                Dialect::Mysql,
                MysqlFlavor::Mysql,
                "s",
                "t",
                &cols,
                &e,
                &backtick
            ),
            Err(Invalid::DuplicateName("ID".into()))
        );
    }

    #[test]
    fn validation_deleted_row_ignored_and_name_reusable() {
        let cols = vec![orig("id", "int"), orig("old_name", "text")];
        let mut e = from_original(Dialect::Postgres, MysqlFlavor::Mysql, &cols);
        e[1].deleted = true;
        e[1].name = String::new();
        e[1].type_sql = String::new();
        e.push(new_edit("old_name", "varchar(64)"));

        let p = plan(
            Dialect::Postgres,
            MysqlFlavor::Mysql,
            "public",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                r#"ALTER TABLE "public"."t" DROP COLUMN "old_name""#,
                r#"ALTER TABLE "public"."t" ADD COLUMN "old_name" varchar(64)"#,
            ]
        );
    }

    #[test]
    fn from_original_mysql_default_seeding_and_noop_diff() {
        let col = |name: &str, ty: &str, def: &str, extra: Option<&str>| StructColumn {
            default: Some(def.into()),
            extra: extra.map(str::to_string),
            ..orig(name, ty)
        };
        let cols = vec![
            col("str_unquoted", "varchar(50)", "abc", None),
            col("str_mariadb", "varchar(50)", "'abc'", None),
            col("str_func_lookalike", "varchar(50)", "f(x)", None),
            col("str_paren_lookalike", "varchar(50)", "(none)", None),
            col("str_zero", "varchar(10)", "0", None),
            col("num_int", "int", "0", None),
            col("num_dec", "decimal(10,2)", "-12.50", None),
            col("dt_kw", "datetime", "CURRENT_TIMESTAMP", None),
            col(
                "dt_prec",
                "datetime(3)",
                "CURRENT_TIMESTAMP(3)",
                Some("DEFAULT_GENERATED"),
            ),
            col(
                "expr_bare",
                "varchar(36)",
                "uuid()",
                Some("DEFAULT_GENERATED"),
            ),
            col(
                "expr_infix",
                "datetime",
                "now() + interval 1 day",
                Some("DEFAULT_GENERATED"),
            ),
            col(
                "expr_paren",
                "varchar(36)",
                "(uuid())",
                Some("DEFAULT_GENERATED"),
            ),
            col("null_kw", "varchar(10)", "NULL", None),
        ];
        let edited = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        let seeded: Vec<_> = edited.iter().map(|e| e.default_sql.as_deref()).collect();
        assert_eq!(
            seeded,
            vec![
                Some("'abc'"),
                Some("'abc'"),
                Some("'f(x)'"),
                Some("'(none)'"),
                Some("'0'"),
                Some("0"),
                Some("-12.50"),
                Some("CURRENT_TIMESTAMP"),
                Some("CURRENT_TIMESTAMP(3)"),
                Some("(uuid())"),
                Some("(now() + interval 1 day)"),
                Some("(uuid())"),
                Some("NULL"),
            ]
        );
        assert!(diff(Dialect::Mysql, MysqlFlavor::Mysql, &cols, &edited).is_empty());
        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &edited,
            &backtick,
        )
        .unwrap();
        assert!(p.statements.is_empty());
    }

    #[test]
    fn mariadb_flavor_detection_and_expression_defaults() {
        assert_eq!(MysqlFlavor::from_version(None), MysqlFlavor::Mysql);
        assert_eq!(
            MysqlFlavor::from_version(Some("8.4.13")),
            MysqlFlavor::Mysql
        );
        assert_eq!(
            MysqlFlavor::from_version(Some("11.8.10-MariaDB-ubu2404")),
            MysqlFlavor::MariaDb
        );
        assert_eq!(
            MysqlFlavor::from_version(Some("MariaDB 11.8.5")),
            MysqlFlavor::MariaDb
        );

        let col = |name: &str, ty: &str, def: &str, extra: Option<&str>| StructColumn {
            nullable: false,
            default: Some(def.into()),
            extra: extra.map(str::to_string),
            ..orig(name, ty)
        };
        let cols = vec![
            col("str_col", "varchar(50)", "'abc'", None),
            col("str_func_lit", "varchar(50)", "'uuid()'", None),
            col("expr_uuid", "varchar(36)", "uuid()", None),
            col("num_int", "int(11)", "0", None),
            col("ts", "datetime", "current_timestamp()", None),
            col(
                "upd",
                "datetime",
                "current_timestamp()",
                Some("on update current_timestamp()"),
            ),
        ];

        let mut edited = from_original(Dialect::Mysql, MysqlFlavor::MariaDb, &cols);
        let seeded: Vec<_> = edited.iter().map(|e| e.default_sql.as_deref()).collect();
        assert_eq!(
            seeded,
            vec![
                Some("'abc'"),
                Some("'uuid()'"),
                Some("uuid()"),
                Some("0"),
                Some("current_timestamp()"),
                Some("current_timestamp()"),
            ]
        );
        assert!(diff(Dialect::Mysql, MysqlFlavor::MariaDb, &cols, &edited).is_empty());
        let p_noop = plan(
            Dialect::Mysql,
            MysqlFlavor::MariaDb,
            "s",
            "t",
            &cols,
            &edited,
            &backtick,
        )
        .unwrap();
        assert!(p_noop.statements.is_empty());

        edited[2].name = "expr_uuid2".into();
        edited[4].name = "ts2".into();
        edited[5].name = "upd2".into();
        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::MariaDb,
            "s",
            "t",
            &cols,
            &edited,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![concat!(
                "ALTER TABLE `s`.`t` ",
                "CHANGE COLUMN `expr_uuid` `expr_uuid2` varchar(36) DEFAULT uuid() NOT NULL, ",
                "CHANGE COLUMN `ts` `ts2` datetime DEFAULT current_timestamp() NOT NULL, ",
                "CHANGE COLUMN `upd` `upd2` datetime DEFAULT current_timestamp() NOT NULL ON UPDATE current_timestamp()",
            )]
        );
    }

    #[test]
    fn mysql_rename_expression_defaults_parenthesize_only_non_temporal() {
        let cols = vec![
            StructColumn {
                nullable: false,
                default: Some("uuid()".into()),
                extra: Some("DEFAULT_GENERATED".into()),
                ..orig("uid", "varchar(36)")
            },
            StructColumn {
                nullable: false,
                default: Some("CURRENT_TIMESTAMP(3)".into()),
                extra: Some("DEFAULT_GENERATED".into()),
                ..orig("ts", "datetime(3)")
            },
            StructColumn {
                default: Some("f(x)".into()),
                ..orig("label", "varchar(32)")
            },
        ];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "uid2".into();
        e[1].name = "ts2".into();
        e[2].name = "label2".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![concat!(
                "ALTER TABLE `s`.`t` ",
                "CHANGE COLUMN `uid` `uid2` varchar(36) DEFAULT (uuid()) NOT NULL, ",
                "CHANGE COLUMN `ts` `ts2` datetime(3) DEFAULT CURRENT_TIMESTAMP(3) NOT NULL, ",
                "CHANGE COLUMN `label` `label2` varchar(32) DEFAULT 'f(x)' NULL",
            )]
        );
    }

    #[test]
    fn mysql_rename_varchar_with_unquoted_default_quotes_literal() {
        let cols = vec![StructColumn {
            default: Some("abc".into()),
            ..orig("note", "varchar(50)")
        }];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "memo".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec!["ALTER TABLE `s`.`t` CHANGE COLUMN `note` `memo` varchar(50) DEFAULT 'abc' NULL"]
        );
    }

    #[test]
    fn mysql_rename_mariadb_quoted_default_stays_single_quoted() {
        let cols = vec![StructColumn {
            default: Some("'abc'".into()),
            ..orig("note", "varchar(50)")
        }];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::MariaDb, &cols);
        e[0].name = "memo".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::MariaDb,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec!["ALTER TABLE `s`.`t` CHANGE COLUMN `note` `memo` varchar(50) DEFAULT 'abc' NULL"]
        );
    }

    #[test]
    fn mysql_rename_int_default_zero_stays_unquoted() {
        let cols = vec![StructColumn {
            nullable: false,
            default: Some("0".into()),
            ..orig("qty", "int")
        }];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "count".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec!["ALTER TABLE `s`.`t` CHANGE COLUMN `qty` `count` int DEFAULT 0 NOT NULL"]
        );
    }

    #[test]
    fn mysql_rename_datetime_current_timestamp_stays_unquoted() {
        let cols = vec![StructColumn {
            nullable: false,
            default: Some("CURRENT_TIMESTAMP".into()),
            ..orig("created_at", "datetime")
        }];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "inserted_at".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE `s`.`t` CHANGE COLUMN `created_at` `inserted_at` datetime DEFAULT CURRENT_TIMESTAMP NOT NULL"
            ]
        );
    }

    #[test]
    fn mysql_extra_on_update_preserved_and_default_generated_allowed() {
        let cols = vec![
            StructColumn {
                nullable: false,
                default: Some("CURRENT_TIMESTAMP(6)".into()),
                extra: Some("DEFAULT_GENERATED on update CURRENT_TIMESTAMP(6)".into()),
                ..orig("updated_at", "datetime(6)")
            },
            StructColumn {
                nullable: false,
                default: Some("(uuid())".into()),
                extra: Some("DEFAULT_GENERATED".into()),
                ..orig("uid", "varchar(36)")
            },
        ];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "modified_at".into();
        e[1].comment = Some("id".into());

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert!(p.unsupported.is_empty());
        assert_eq!(
            p.statements,
            vec![concat!(
                "ALTER TABLE `s`.`t` ",
                "CHANGE COLUMN `updated_at` `modified_at` datetime(6) DEFAULT CURRENT_TIMESTAMP(6) NOT NULL ON UPDATE CURRENT_TIMESTAMP(6), ",
                "MODIFY COLUMN `uid` varchar(36) DEFAULT (uuid()) NOT NULL COMMENT 'id'",
            )]
        );
    }

    #[test]
    fn mysql_generated_column_unsupported_when_edited_but_allowed_untouched_or_dropped() {
        let cols = vec![
            StructColumn {
                extra: Some("VIRTUAL GENERATED".into()),
                ..orig("full_name", "varchar(100)")
            },
            StructColumn {
                extra: Some("STORED GENERATED".into()),
                ..orig("total", "int")
            },
            StructColumn {
                extra: Some("VIRTUAL GENERATED".into()),
                ..orig("drop_gen", "int")
            },
        ];

        // Untouched generated column emits nothing and no unsupported warning.
        let untouched = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        let p_noop = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &untouched,
            &backtick,
        )
        .unwrap();
        assert!(p_noop.statements.is_empty());
        assert!(p_noop.unsupported.is_empty());

        // Edit definition on virtual/stored generated, drop the 3rd generated column.
        let mut e = untouched;
        e[0].type_sql = "varchar(200)".into();
        e[1].name = "total_v2".into();
        e[2].deleted = true;
        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec!["ALTER TABLE `s`.`t` DROP COLUMN `drop_gen`"]
        );
        assert_eq!(
            p.unsupported,
            vec![
                Unsupported {
                    column: "full_name".into(),
                    reason: UnsupportedReason::GeneratedColumn,
                },
                Unsupported {
                    column: "total_v2".into(),
                    reason: UnsupportedReason::GeneratedColumn,
                },
            ]
        );
    }

    #[test]
    fn mysql_drop_column() {
        let cols = vec![orig("id", "int"), orig("legacy", "text")];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[1].deleted = true;

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "shop",
            "items",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert!(!p.transactional);
        assert_eq!(
            p.statements,
            vec!["ALTER TABLE `shop`.`items` DROP COLUMN `legacy`"]
        );
        assert_eq!(
            p.destructive,
            vec![Destructive::DropColumn("legacy".into())]
        );
    }

    #[test]
    fn mysql_rename_only_preserves_attributes() {
        let cols = vec![StructColumn {
            comment: Some("keep me".into()),
            ..orig("title", "varchar(100)")
        }];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "heading".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "shop",
            "items",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE `shop`.`items` CHANGE COLUMN `title` `heading` varchar(100) NULL COMMENT 'keep me'"
            ]
        );
    }

    #[test]
    fn mysql_auto_increment_preserved_on_modify() {
        let cols = vec![StructColumn {
            nullable: false,
            auto_increment: true,
            primary_key: true,
            ..orig("id", "int")
        }];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].type_sql = "bigint unsigned".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "shop",
            "items",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE `shop`.`items` MODIFY COLUMN `id` bigint unsigned NOT NULL AUTO_INCREMENT"
            ]
        );
    }

    #[test]
    fn mysql_nullable_default_and_comment_edits() {
        let cols = vec![StructColumn {
            nullable: true,
            default: Some("old".into()),
            comment: Some("c1".into()),
            ..orig("tag", "varchar(20)")
        }];

        // Set NOT NULL, change default, clear comment.
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].nullable = false;
        e[0].default_sql = Some("'new'".into());
        e[0].comment = None;
        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec!["ALTER TABLE `t` MODIFY COLUMN `tag` varchar(20) DEFAULT 'new' NOT NULL"]
        );

        // Drop default and set escaped comment.
        let mut e2 = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e2[0].default_sql = None;
        e2[0].comment = Some("it's updated".into());
        let p2 = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e2,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p2.statements,
            vec!["ALTER TABLE `t` MODIFY COLUMN `tag` varchar(20) NULL COMMENT 'it''s updated'"]
        );
    }

    #[test]
    fn mysql_add_positions_first_after_and_end() {
        let cols = vec![orig("a", "int"), orig("b", "int")];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e.insert(0, new_edit("first_col", "int"));
        e.insert(2, new_edit("mid_col", "int"));
        e.push(new_edit("end_col", "int"));
        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE `t` ADD COLUMN `first_col` int NULL FIRST, ADD COLUMN `mid_col` int NULL AFTER `a`, ADD COLUMN `end_col` int NULL"
            ]
        );
    }

    #[test]
    fn mysql_move_column_after_renamed_column() {
        let cols = vec![orig("a", "int"), orig("c", "int"), orig("b", "int")];
        // Rename `a` -> `a_renamed`, reorder to `[a_renamed, b, c]`.
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "a_renamed".into();
        let b = e.remove(2);
        e.insert(1, b);

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE `t` CHANGE COLUMN `a` `a_renamed` int NULL, MODIFY COLUMN `b` int NULL AFTER `a_renamed`"
            ]
        );
    }

    #[test]
    fn mysql_add_column_after_renamed_column() {
        let cols = vec![orig("a", "int"), orig("b", "int")];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "a_renamed".into();
        e.insert(1, new_edit("added", "varchar(32)"));

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE `t` CHANGE COLUMN `a` `a_renamed` int NULL, ADD COLUMN `added` varchar(32) NULL AFTER `a_renamed`"
            ]
        );
    }

    #[test]
    fn mysql_combined_operations_exact_sql() {
        let cols = vec![
            StructColumn {
                comment: Some("keep me".into()),
                ..orig("title", "varchar(100)")
            },
            StructColumn {
                default: Some("0".into()),
                ..orig("qty", "int")
            },
            orig("legacy", "text"),
        ];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].comment = None;
        e[1].name = "amount".into();
        e[1].type_sql = "decimal(10,2)".into();
        e[1].nullable = false;
        e[1].default_sql = None;
        e[1].comment = Some("it's money".into());
        e[2].deleted = true;
        let amount = e.remove(1);
        e.insert(0, amount);
        e.insert(1, new_edit("pre", "tinyint(1)"));
        e.push(new_edit("tail", "json"));

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "shop",
            "items",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert!(!p.transactional);
        assert_eq!(
            p.statements,
            vec![concat!(
                "ALTER TABLE `shop`.`items` ",
                "DROP COLUMN `legacy`, ",
                "MODIFY COLUMN `title` varchar(100) NULL, ",
                "CHANGE COLUMN `qty` `amount` decimal(10,2) NOT NULL COMMENT 'it''s money' FIRST, ",
                "ADD COLUMN `pre` tinyint(1) NULL AFTER `amount`, ",
                "ADD COLUMN `tail` json NULL",
            )]
        );
    }

    #[test]
    fn mysql_rename_chain_ordered_topologically() {
        let cols = vec![orig("a", "int"), orig("b", "int")];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "b".into();
        e[1].name = "c".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert!(p.unsupported.is_empty());
        assert_eq!(
            p.statements,
            vec!["ALTER TABLE `t` CHANGE COLUMN `b` `c` int NULL, CHANGE COLUMN `a` `b` int NULL"]
        );
    }

    #[test]
    fn mysql_rename_swap_and_cycle_single_alter() {
        let cols = vec![orig("a", "int"), orig("b", "varchar(20)")];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "b".into();
        e[1].name = "a".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert!(p.unsupported.is_empty());
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE `t` CHANGE COLUMN `a` `b` int NULL, CHANGE COLUMN `b` `a` varchar(20) NULL"
            ]
        );

        // Swap plus ADD at END (ADD at END has no AFTER dependency so it is ready immediately).
        let mut e_add = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e_add[0].name = "b".into();
        e_add[1].name = "a".into();
        e_add.push(new_edit("c", "int"));
        let p_add = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e_add,
            &backtick,
        )
        .unwrap();
        assert!(p_add.unsupported.is_empty());
        assert_eq!(
            p_add.statements,
            vec![
                "ALTER TABLE `t` ADD COLUMN `c` int NULL, CHANGE COLUMN `a` `b` int NULL, CHANGE COLUMN `b` `a` varchar(20) NULL"
            ]
        );

        // Swap plus ADD AFTER a (must emit swap BEFORE ADD AFTER a).
        let cols_z = vec![orig("a", "int"), orig("b", "varchar(20)"), orig("z", "int")];
        let mut e_after = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols_z);
        e_after[0].name = "b".into();
        e_after[1].name = "a".into();
        e_after.insert(2, new_edit("c", "int"));
        let p_after = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols_z,
            &e_after,
            &backtick,
        )
        .unwrap();
        assert!(p_after.unsupported.is_empty());
        assert_eq!(
            p_after.statements,
            vec![
                "ALTER TABLE `t` CHANGE COLUMN `a` `b` int NULL, CHANGE COLUMN `b` `a` varchar(20) NULL, ADD COLUMN `c` int NULL AFTER `a`"
            ]
        );

        // 3-way cycle + Move/Add AFTER swapped column.
        let cols3 = vec![orig("a", "int"), orig("b", "int"), orig("c", "int")];
        let mut e3 = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols3);
        e3[0].name = "b".into();
        e3[1].name = "c".into();
        e3[2].name = "a".into();
        e3.insert(1, new_edit("x", "int"));
        let p3 = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols3,
            &e3,
            &backtick,
        )
        .unwrap();
        assert!(p3.unsupported.is_empty());
        assert_eq!(
            p3.statements,
            vec![
                "ALTER TABLE `t` CHANGE COLUMN `a` `b` int NULL, CHANGE COLUMN `c` `a` int NULL, CHANGE COLUMN `b` `c` int NULL, ADD COLUMN `x` int NULL AFTER `b`"
            ]
        );
    }

    #[test]
    fn mysql_swap_moved_past_anchored_columns() {
        let cols = vec![
            orig("a", "int"),
            orig("b", "int"),
            orig("c", "int"),
            orig("d", "int"),
            orig("e", "int"),
        ];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        let a = e.remove(0);
        let b = e.remove(0);
        e.push(a);
        e.push(b);
        e[3].name = "b".into();
        e[4].name = "a".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert!(p.unsupported.is_empty());
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE `t` CHANGE COLUMN `a` `b` int NULL AFTER `e`, CHANGE COLUMN `b` `a` int NULL AFTER `b`"
            ]
        );
    }

    #[test]
    fn postgres_rename_before_alter_and_transactional() {
        let cols = vec![orig("a", "integer")];
        let mut e = from_original(Dialect::Postgres, MysqlFlavor::Mysql, &cols);
        e[0].name = "a_new".into();
        e[0].type_sql = "bigint".into();
        e[0].nullable = false;
        e[0].default_sql = Some("0".into());
        e[0].comment = Some("cnt".into());

        let p = plan(
            Dialect::Postgres,
            MysqlFlavor::Mysql,
            "public",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert!(p.transactional);
        assert!(p.unsupported.is_empty());
        assert_eq!(
            p.statements,
            vec![
                r#"ALTER TABLE "public"."t" RENAME COLUMN "a" TO "a_new""#,
                r#"ALTER TABLE "public"."t" ALTER COLUMN "a_new" TYPE bigint"#,
                r#"ALTER TABLE "public"."t" ALTER COLUMN "a_new" SET NOT NULL"#,
                r#"ALTER TABLE "public"."t" ALTER COLUMN "a_new" SET DEFAULT 0"#,
                r#"COMMENT ON COLUMN "public"."t"."a_new" IS 'cnt'"#,
            ]
        );
    }

    #[test]
    fn postgres_all_alter_clauses_drop_and_add() {
        let cols = vec![
            StructColumn {
                nullable: false,
                default: Some("0".into()),
                comment: Some("old".into()),
                ..orig("b", "integer")
            },
            orig("gone", "text"),
        ];
        let mut e = from_original(Dialect::Postgres, MysqlFlavor::Mysql, &cols);
        e[0].nullable = true;
        e[0].default_sql = None;
        e[0].comment = None;
        e[1].deleted = true;
        let mut added = new_edit("extra", "jsonb");
        added.comment = Some("doc".into());
        e.push(added);

        let p = plan(
            Dialect::Postgres,
            MysqlFlavor::Mysql,
            "public",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                r#"ALTER TABLE "public"."t" DROP COLUMN "gone""#,
                r#"ALTER TABLE "public"."t" ALTER COLUMN "b" DROP NOT NULL"#,
                r#"ALTER TABLE "public"."t" ALTER COLUMN "b" DROP DEFAULT"#,
                r#"COMMENT ON COLUMN "public"."t"."b" IS NULL"#,
                r#"ALTER TABLE "public"."t" ADD COLUMN "extra" jsonb"#,
                r#"COMMENT ON COLUMN "public"."t"."extra" IS 'doc'"#,
            ]
        );
    }

    #[test]
    fn postgres_rename_chain_ordered_topologically() {
        let cols = vec![orig("a", "int"), orig("b", "int")];
        let mut e = from_original(Dialect::Postgres, MysqlFlavor::Mysql, &cols);
        e[0].name = "b".into();
        e[1].name = "c".into();

        let p = plan(
            Dialect::Postgres,
            MysqlFlavor::Mysql,
            "public",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                r#"ALTER TABLE "public"."t" RENAME COLUMN "b" TO "c""#,
                r#"ALTER TABLE "public"."t" RENAME COLUMN "a" TO "b""#,
            ]
        );
    }

    #[test]
    fn postgres_rename_swap_uses_temp_name_and_post_rename_alters() {
        let cols = vec![orig("a", "int"), orig("b", "int")];
        let mut e = from_original(Dialect::Postgres, MysqlFlavor::Mysql, &cols);
        e[0].name = "b".into();
        e[0].type_sql = "bigint".into();
        e[1].name = "a".into();

        let p = plan(
            Dialect::Postgres,
            MysqlFlavor::Mysql,
            "public",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p.statements,
            vec![
                r#"ALTER TABLE "public"."t" RENAME COLUMN "a" TO "__locus_tmp_0""#,
                r#"ALTER TABLE "public"."t" RENAME COLUMN "b" TO "a""#,
                r#"ALTER TABLE "public"."t" RENAME COLUMN "__locus_tmp_0" TO "b""#,
                r#"ALTER TABLE "public"."t" ALTER COLUMN "b" TYPE bigint"#,
            ]
        );
    }

    #[test]
    fn oracle_nullable_omitted_when_unchanged() {
        let cols = vec![orig("A", "VARCHAR2(50)")];
        let mut e = from_original(Dialect::Oracle, MysqlFlavor::Mysql, &cols);
        e[0].type_sql = "VARCHAR2(100)".into();

        let p = plan(
            Dialect::Oracle,
            MysqlFlavor::Mysql,
            "HR",
            "T",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert!(!p.transactional);
        assert_eq!(
            p.statements,
            vec![r#"ALTER TABLE "HR"."T" MODIFY ("A" VARCHAR2(100))"#]
        );
    }

    #[test]
    fn oracle_rename_modify_default_null_comment_drop_add() {
        let cols = vec![
            StructColumn {
                nullable: false,
                default: Some("1".into()),
                comment: Some("keep".into()),
                ..orig("B", "NUMBER(10)")
            },
            orig("C", "DATE"),
        ];
        let mut e = from_original(Dialect::Oracle, MysqlFlavor::Mysql, &cols);
        e[0].name = "B2".into();
        e[0].nullable = true;
        e[0].default_sql = None;
        e[0].comment = None;
        e[1].deleted = true;
        let mut d = new_edit("D", "NUMBER(1)");
        d.nullable = false;
        d.default_sql = Some("0".into());
        d.comment = Some("flag".into());
        e.push(d);

        let p = plan(
            Dialect::Oracle,
            MysqlFlavor::Mysql,
            "HR",
            "T",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert!(!p.transactional);
        assert_eq!(
            p.statements,
            vec![
                r#"ALTER TABLE "HR"."T" DROP COLUMN "C""#,
                r#"ALTER TABLE "HR"."T" RENAME COLUMN "B" TO "B2""#,
                r#"ALTER TABLE "HR"."T" MODIFY ("B2" DEFAULT NULL NULL)"#,
                r#"COMMENT ON COLUMN "HR"."T"."B2" IS ''"#,
                r#"ALTER TABLE "HR"."T" ADD ("D" NUMBER(1) DEFAULT 0 NOT NULL)"#,
                r#"COMMENT ON COLUMN "HR"."T"."D" IS 'flag'"#,
            ]
        );
    }

    #[test]
    fn oracle_rename_chain_and_swap() {
        let cols = vec![orig("A", "NUMBER"), orig("B", "NUMBER")];
        let mut chain = from_original(Dialect::Oracle, MysqlFlavor::Mysql, &cols);
        chain[0].name = "B".into();
        chain[1].name = "C".into();
        let p_chain = plan(
            Dialect::Oracle,
            MysqlFlavor::Mysql,
            "HR",
            "T",
            &cols,
            &chain,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p_chain.statements,
            vec![
                r#"ALTER TABLE "HR"."T" RENAME COLUMN "B" TO "C""#,
                r#"ALTER TABLE "HR"."T" RENAME COLUMN "A" TO "B""#,
            ]
        );

        let mut swap = from_original(Dialect::Oracle, MysqlFlavor::Mysql, &cols);
        swap[0].name = "B".into();
        swap[1].name = "A".into();
        let p_swap = plan(
            Dialect::Oracle,
            MysqlFlavor::Mysql,
            "HR",
            "T",
            &cols,
            &swap,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p_swap.statements,
            vec![
                r#"ALTER TABLE "HR"."T" RENAME COLUMN "A" TO "__locus_tmp_0""#,
                r#"ALTER TABLE "HR"."T" RENAME COLUMN "B" TO "A""#,
                r#"ALTER TABLE "HR"."T" RENAME COLUMN "__locus_tmp_0" TO "B""#,
            ]
        );
    }

    #[test]
    fn sql_server_rename_alter_drop_add() {
        let cols = vec![orig("old_col", "varchar(50)"), orig("drop_me", "int")];
        let mut e = from_original(Dialect::SqlServer, MysqlFlavor::Mysql, &cols);
        e[0].name = "new_col".into();
        e[0].type_sql = "nvarchar(100)".into();
        e[0].nullable = false;
        e[1].deleted = true;
        e.push(new_edit("added", "uniqueidentifier"));

        let p = plan(
            Dialect::SqlServer,
            MysqlFlavor::Mysql,
            "dbo",
            "items",
            &cols,
            &e,
            &bracket,
        )
        .unwrap();
        assert!(p.transactional);
        assert!(p.unsupported.is_empty());
        assert_eq!(
            p.statements,
            vec![
                "ALTER TABLE [dbo].[items] DROP COLUMN [drop_me]",
                "EXEC sp_rename N'[dbo].[items].[old_col]', N'new_col', 'COLUMN'",
                "ALTER TABLE [dbo].[items] ALTER COLUMN [new_col] nvarchar(100) NOT NULL",
                "ALTER TABLE [dbo].[items] ADD [added] uniqueidentifier",
            ]
        );
    }

    #[test]
    fn sql_server_drops_the_default_with_its_column_and_keeps_computed_ones() {
        let mut old = orig("it's", "int");
        old.default = Some("0".into());
        let mut sum = orig("sum", "int");
        sum.extra = Some("AS ([a]+[b])".into());
        let cols = vec![old, sum];
        let run = |e: &[EditColumn]| {
            let flavor = MysqlFlavor::Mysql;
            plan(Dialect::SqlServer, flavor, "dbo", "t", &cols, e, &bracket).unwrap()
        };
        let mut e = from_original(Dialect::SqlServer, MysqlFlavor::Mysql, &cols);
        e[0].deleted = true;
        e[1].name = "total".into();
        let p = run(&e);
        assert!(p.unsupported.is_empty());
        assert_eq!(p.statements.len(), 3, "{:#?}", p.statements);
        assert!(p.statements[0].contains("N'ALTER TABLE [dbo].[t] DROP CONSTRAINT '"));
        assert!(!p.statements[0].contains(';'));
        assert!(p.statements[0].contains("c.name = N'it''s'"));
        assert_eq!(p.statements[1], "ALTER TABLE [dbo].[t] DROP COLUMN [it's]");

        let mut e = from_original(Dialect::SqlServer, MysqlFlavor::Mysql, &cols);
        e[1].type_sql = "bigint".into();
        let p = run(&e);
        assert!(p.statements.is_empty());
        assert_eq!(p.unsupported[0].reason, UnsupportedReason::GeneratedColumn);
    }

    #[test]
    fn sql_server_changes_defaults_and_comments() {
        let run = |c: &StructColumn, f: &dyn Fn(&mut EditColumn)| {
            let cols = [c.clone()];
            let mut e = from_original(Dialect::SqlServer, MysqlFlavor::Mysql, &cols);
            f(&mut e[0]);
            let flavor = MysqlFlavor::Mysql;
            let p = plan(Dialect::SqlServer, flavor, "dbo", "t", &cols, &e, &bracket).unwrap();
            assert!(p.unsupported.is_empty());
            p.statements
        };
        let plain = orig("flag", "int");
        let mut full = orig("flag", "int");
        full.default = Some("0".into());
        full.comment = Some("old".into());

        // None yet: a plain ADD, after the change of type.
        let s = run(&plain, &|e| {
            e.default_sql = Some("1".into());
            e.type_sql = "bigint".into();
            e.comment = Some("it's on".into());
        });
        assert_eq!(s.len(), 3, "{s:#?}");
        assert_eq!(
            s[0],
            "ALTER TABLE [dbo].[t] ALTER COLUMN [flag] bigint NULL"
        );
        assert_eq!(s[1], "ALTER TABLE [dbo].[t] ADD DEFAULT 1 FOR [flag]");
        assert!(s[2].starts_with("EXEC sys.sp_addextendedproperty "));
        assert!(s[2].contains("@value = N'it''s on'") && s[2].contains("@level2name = N'flag'"));

        // One that is there is replaced under its name; the new column name is used.
        let s = run(&full, &|e| {
            e.name = "on".into();
            e.default_sql = Some("'a'".into());
            e.comment = Some("new".into());
        });
        assert_eq!(s.len(), 3, "{s:#?}");
        assert!(s[0].starts_with("EXEC sp_rename "));
        assert!(s[1].contains("c.name = N'on'") && s[1].contains("DROP CONSTRAINT"));
        assert!(s[1].ends_with(
            "SET @sql0 = N'ALTER TABLE [dbo].[t] ADD CONSTRAINT ' + QUOTENAME(@df0) + N' DEFAULT ''a'' FOR [on]'\nEXEC(@sql0)"
        ));
        assert!(s[2].starts_with("EXEC sys.sp_updateextendedproperty "));

        // Taken away.
        let s = run(&full, &|e| {
            e.default_sql = None;
            e.comment = Some(" ".into());
        });
        assert_eq!(s.len(), 2, "{s:#?}");
        assert!(s[0].contains("DROP CONSTRAINT") && !s[0].contains("ADD CONSTRAINT"));
        assert!(s[1].starts_with("EXEC sys.sp_dropextendedproperty ") && !s[1].contains("@value"));

        // A change of type alone keeps the default: off, ALTER, back on.
        let s = run(&full, &|e| e.type_sql = "bigint".into());
        assert_eq!(s.len(), 1, "{s:#?}");
        let at = |x: &str| s[0].find(x).unwrap();
        assert!(at("DROP CONSTRAINT") < at("ALTER COLUMN"));
        assert!(at("ALTER COLUMN") < at("DEFAULT 0 FOR [flag]"));
    }

    #[test]
    fn sql_server_rename_chain_and_swap() {
        let cols = vec![orig("a", "int"), orig("b", "int")];
        let mut chain = from_original(Dialect::SqlServer, MysqlFlavor::Mysql, &cols);
        chain[0].name = "b".into();
        chain[1].name = "c".into();
        let p_chain = plan(
            Dialect::SqlServer,
            MysqlFlavor::Mysql,
            "dbo",
            "t",
            &cols,
            &chain,
            &bracket,
        )
        .unwrap();
        assert_eq!(
            p_chain.statements,
            vec![
                "EXEC sp_rename N'[dbo].[t].[b]', N'c', 'COLUMN'",
                "EXEC sp_rename N'[dbo].[t].[a]', N'b', 'COLUMN'",
            ]
        );

        let mut swap = from_original(Dialect::SqlServer, MysqlFlavor::Mysql, &cols);
        swap[0].name = "b".into();
        swap[1].name = "a".into();
        let p_swap = plan(
            Dialect::SqlServer,
            MysqlFlavor::Mysql,
            "dbo",
            "t",
            &cols,
            &swap,
            &bracket,
        )
        .unwrap();
        assert_eq!(
            p_swap.statements,
            vec![
                "EXEC sp_rename N'[dbo].[t].[a]', N'__locus_tmp_0', 'COLUMN'",
                "EXEC sp_rename N'[dbo].[t].[b]', N'a', 'COLUMN'",
                "EXEC sp_rename N'[dbo].[t].[__locus_tmp_0]', N'b', 'COLUMN'",
            ]
        );
    }

    #[test]
    fn sqlite_add_rename_drop() {
        let cols = vec![orig("a", "TEXT"), orig("c", "REAL")];
        let mut e = from_original(Dialect::Sqlite, MysqlFlavor::Mysql, &cols);
        e[0].name = "a_new".into();
        e[1].deleted = true;
        e.push(new_edit("d", "BLOB"));

        let p = plan(
            Dialect::Sqlite,
            MysqlFlavor::Mysql,
            "main",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert!(p.transactional);
        assert!(p.unsupported.is_empty());
        assert_eq!(
            p.statements,
            vec![
                r#"ALTER TABLE "main"."t" DROP COLUMN "c""#,
                r#"ALTER TABLE "main"."t" RENAME COLUMN "a" TO "a_new""#,
                r#"ALTER TABLE "main"."t" ADD COLUMN "d" BLOB"#,
            ]
        );
    }

    #[test]
    fn sqlite_unsupported_rebuild_and_comments() {
        let cols = vec![orig("a", "TEXT"), orig("b", "INTEGER")];
        let mut e = from_original(Dialect::Sqlite, MysqlFlavor::Mysql, &cols);
        e[0].type_sql = "INTEGER".into();
        e[0].comment = Some("note".into());
        e[1].nullable = false;
        e[1].default_sql = Some("0".into());

        let p = plan(
            Dialect::Sqlite,
            MysqlFlavor::Mysql,
            "main",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert!(p.statements.is_empty());
        assert_eq!(
            p.unsupported,
            vec![
                Unsupported {
                    column: "a".into(),
                    reason: UnsupportedReason::NeedsRebuild {
                        what: "type".into()
                    },
                },
                Unsupported {
                    column: "a".into(),
                    reason: UnsupportedReason::NoComments,
                },
                Unsupported {
                    column: "b".into(),
                    reason: UnsupportedReason::NeedsRebuild {
                        what: "nullable".into()
                    },
                },
                Unsupported {
                    column: "b".into(),
                    reason: UnsupportedReason::NeedsRebuild {
                        what: "default".into()
                    },
                },
            ]
        );
    }

    #[test]
    fn sqlite_rename_chain_and_swap() {
        let cols = vec![orig("a", "TEXT"), orig("b", "TEXT")];
        let mut chain = from_original(Dialect::Sqlite, MysqlFlavor::Mysql, &cols);
        chain[0].name = "b".into();
        chain[1].name = "c".into();
        let p_chain = plan(
            Dialect::Sqlite,
            MysqlFlavor::Mysql,
            "main",
            "t",
            &cols,
            &chain,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p_chain.statements,
            vec![
                r#"ALTER TABLE "main"."t" RENAME COLUMN "b" TO "c""#,
                r#"ALTER TABLE "main"."t" RENAME COLUMN "a" TO "b""#,
            ]
        );

        let mut swap = from_original(Dialect::Sqlite, MysqlFlavor::Mysql, &cols);
        swap[0].name = "b".into();
        swap[1].name = "a".into();
        let p_swap = plan(
            Dialect::Sqlite,
            MysqlFlavor::Mysql,
            "main",
            "t",
            &cols,
            &swap,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p_swap.statements,
            vec![
                r#"ALTER TABLE "main"."t" RENAME COLUMN "a" TO "__locus_tmp_0""#,
                r#"ALTER TABLE "main"."t" RENAME COLUMN "b" TO "a""#,
                r#"ALTER TABLE "main"."t" RENAME COLUMN "__locus_tmp_0" TO "b""#,
            ]
        );
    }

    #[test]
    fn structured_destructive_warnings() {
        let cols = vec![orig("drop_me", "text"), orig("size", "bigint")];
        let mut e = from_original(Dialect::Postgres, MysqlFlavor::Mysql, &cols);
        e[0].deleted = true;
        e[1].name = "size_i32".into();
        e[1].type_sql = "integer".into();

        let p = plan(
            Dialect::Postgres,
            MysqlFlavor::Mysql,
            "public",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p.destructive,
            vec![
                Destructive::DropColumn("drop_me".into()),
                Destructive::ChangeType {
                    column: "size_i32".into(),
                    from: "bigint".into(),
                    to: "integer".into(),
                },
            ]
        );
    }

    #[test]
    fn pure_type_widening_does_not_flag_destructive() {
        let cols = vec![
            orig("widen_vc", "varchar(100)"),
            orig("alias_vc", "character varying(100)"),
            orig("widen_dec", "decimal(10,2)"),
            orig("narrow_vc", "varchar(255)"),
            orig("shift_dec", "decimal(10,2)"),
            orig("change_base", "varchar(100)"),
        ];
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].type_sql = "VARCHAR(255)".into();
        e[1].type_sql = "VARCHAR(255)".into();
        e[2].type_sql = "DECIMAL(12,2)".into();
        e[3].type_sql = "varchar(100)".into();
        e[4].type_sql = "decimal(10,4)".into();
        e[5].type_sql = "text".into();

        let p = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p.destructive,
            vec![
                Destructive::ChangeType {
                    column: "narrow_vc".into(),
                    from: "varchar(255)".into(),
                    to: "varchar(100)".into(),
                },
                Destructive::ChangeType {
                    column: "shift_dec".into(),
                    from: "decimal(10,2)".into(),
                    to: "decimal(10,4)".into(),
                },
                Destructive::ChangeType {
                    column: "change_base".into(),
                    from: "varchar(100)".into(),
                    to: "text".into(),
                },
            ]
        );
    }

    #[test]
    fn mysql_caps_detects_rename_column_support_by_version() {
        assert!(!supports_mysql_rename_column(None));
        assert!(!supports_mysql_rename_column(Some("")));
        assert!(!supports_mysql_rename_column(Some("unknown")));
        assert!(!supports_mysql_rename_column(Some("5.7.44")));
        assert!(!supports_mysql_rename_column(Some("MySQL 5.7.44")));
        assert!(!supports_mysql_rename_column(Some("10.4.32-MariaDB")));
        assert!(!supports_mysql_rename_column(Some("MariaDB 10.4.32")));

        assert!(supports_mysql_rename_column(Some("8.0.0")));
        assert!(supports_mysql_rename_column(Some("8.4.3")));
        assert!(supports_mysql_rename_column(Some("MySQL 8.4.3")));
        assert!(supports_mysql_rename_column(Some("10.5.0-MariaDB")));
        assert!(supports_mysql_rename_column(Some("11.8.5-MariaDB-ubu2404")));
        assert!(supports_mysql_rename_column(Some("MariaDB 11.8.5")));

        let caps = MysqlCaps::from_version(Some("11.8.5-MariaDB-ubu2404"));
        assert_eq!(caps.flavor, MysqlFlavor::MariaDb);
        assert!(caps.rename_column);
        assert!(!MysqlCaps::from(MysqlFlavor::Mysql).rename_column);
    }

    #[test]
    fn mysql_8_and_mariadb_10_5_use_rename_column_for_pure_renames() {
        let cols = vec![StructColumn {
            name: "token".into(),
            type_name: "varchar(36)".into(),
            nullable: false,
            default: Some("uuid()".into()),
            primary_key: false,
            auto_increment: false,
            comment: None,
            extra: Some("DEFAULT_GENERATED".into()),
        }];

        // Unknown / older MySQL 5.7 falls back to CHANGE COLUMN.
        let mut e = from_original(Dialect::Mysql, MysqlFlavor::Mysql, &cols);
        e[0].name = "token_v2".into();
        let p_unknown = plan(
            Dialect::Mysql,
            MysqlFlavor::Mysql,
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p_unknown.statements,
            vec![
                "ALTER TABLE `s`.`t` CHANGE COLUMN `token` `token_v2` varchar(36) DEFAULT (uuid()) NOT NULL"
            ]
        );
        let p_57 = plan(
            Dialect::Mysql,
            MysqlCaps::from_version(Some("5.7.44")),
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert!(p_57.statements[0].contains("CHANGE COLUMN `token` `token_v2`"));

        // MySQL 8.4 pure rename uses RENAME COLUMN without re-emitting DEFAULT (uuid()).
        let p_84 = plan(
            Dialect::Mysql,
            MysqlCaps::from_version(Some("8.4.3")),
            "s",
            "t",
            &cols,
            &e,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p_84.statements,
            vec!["ALTER TABLE `s`.`t` RENAME COLUMN `token` TO `token_v2`"]
        );

        // MariaDB 11.8 pure rename also uses RENAME COLUMN.
        let cols_maria = vec![StructColumn {
            default: Some("uuid()".into()),
            extra: None,
            ..cols[0].clone()
        }];
        let mut e_maria = from_original(Dialect::Mysql, MysqlFlavor::MariaDb, &cols_maria);
        e_maria[0].name = "token_v2".into();
        let p_maria = plan(
            Dialect::Mysql,
            MysqlCaps::from_version(Some("11.8.5-MariaDB-ubu2404")),
            "s",
            "t",
            &cols_maria,
            &e_maria,
            &backtick,
        )
        .unwrap();
        assert_eq!(
            p_maria.statements,
            vec!["ALTER TABLE `s`.`t` RENAME COLUMN `token` TO `token_v2`"]
        );
    }

    #[test]
    fn mysql_8_rename_with_definition_or_position_change_still_uses_change_column() {
        let cols = vec![orig("a", "int"), orig("b", "varchar(50)")];
        let caps = MysqlCaps::from_version(Some("8.4.3"));

        // Rename + type change -> CHANGE COLUMN
        let mut e_type = from_original(Dialect::Mysql, caps.flavor, &cols);
        e_type[1].name = "b2".into();
        e_type[1].type_sql = "varchar(80)".into();
        let p_type = plan(Dialect::Mysql, caps, "s", "t", &cols, &e_type, &backtick).unwrap();
        assert_eq!(
            p_type.statements,
            vec!["ALTER TABLE `s`.`t` CHANGE COLUMN `b` `b2` varchar(80) NULL"]
        );

        // Rename + comment change -> CHANGE COLUMN
        let mut e_cmt = from_original(Dialect::Mysql, caps.flavor, &cols);
        e_cmt[0].name = "a2".into();
        e_cmt[0].comment = Some("hi".into());
        let p_cmt = plan(Dialect::Mysql, caps, "s", "t", &cols, &e_cmt, &backtick).unwrap();
        assert_eq!(
            p_cmt.statements,
            vec!["ALTER TABLE `s`.`t` CHANGE COLUMN `a` `a2` int NULL COMMENT 'hi'"]
        );

        // Rename + reorder (FIRST) -> CHANGE COLUMN ... FIRST
        let mut e_move = from_original(Dialect::Mysql, caps.flavor, &cols);
        let mut b = e_move.remove(1);
        b.name = "b2".into();
        e_move.insert(0, b);
        let p_move = plan(Dialect::Mysql, caps, "s", "t", &cols, &e_move, &backtick).unwrap();
        assert_eq!(
            p_move.statements,
            vec!["ALTER TABLE `s`.`t` CHANGE COLUMN `b` `b2` varchar(50) NULL FIRST"]
        );
    }

    #[test]
    fn postgres_short_names_and_equivalence_diff_and_plan() {
        let cols = vec![
            StructColumn {
                default: Some("'hi'::character varying".into()),
                ..orig("vc", "character varying(255)")
            },
            orig("ts", "timestamp(6) with time zone"),
            orig("ch", "character(4)"),
            orig("bare", "character"),
            orig("vb", "bit varying(8)[]"),
            orig("m", r#""sales"."mood""#),
            orig("qm", r#""Mood""#),
        ];

        let mut e = from_original(Dialect::Postgres, MysqlFlavor::Mysql, &cols);
        assert_eq!(e[0].type_sql, "varchar(255)");
        assert_eq!(e[0].default_sql.as_deref(), Some("'hi'::character varying"));
        assert_eq!(e[1].type_sql, "timestamptz(6)");
        assert_eq!(e[2].type_sql, "char(4)");
        assert_eq!(e[3].type_sql, "character");
        assert_eq!(e[4].type_sql, "varbit(8)[]");
        assert_eq!(e[5].type_sql, r#""sales"."mood""#);
        assert_eq!(e[6].type_sql, r#""Mood""#);

        // Unmodified seeded rows produce no diff or plan.
        assert!(diff(Dialect::Postgres, MysqlFlavor::Mysql, &cols, &e).is_empty());

        // Switching to long spellings or redundant-quote removal is also a no-op.
        e[0].type_sql = "character varying(255)".into();
        e[1].type_sql = "TIMESTAMP(6) WITH TIME ZONE".into();
        e[2].type_sql = "character(4)".into();
        e[4].type_sql = "bit varying(8)[]".into();
        e[5].type_sql = "sales.mood".into();
        let p_noop = plan(
            Dialect::Postgres,
            MysqlFlavor::Mysql,
            "public",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert!(p_noop.statements.is_empty(), "{:?}", p_noop.statements);

        // Quoted mixed-case `"Mood"` vs unquoted `mood` IS a real type change.
        e[6].type_sql = "mood".into();
        // Real type change using a long spelling keeps what the user typed.
        e[3].type_sql = "character varying(120)".into();
        let p_real = plan(
            Dialect::Postgres,
            MysqlFlavor::Mysql,
            "public",
            "t",
            &cols,
            &e,
            &dquote,
        )
        .unwrap();
        assert_eq!(
            p_real.statements,
            vec![
                r#"ALTER TABLE "public"."t" ALTER COLUMN "bare" TYPE character varying(120)"#,
                r#"ALTER TABLE "public"."t" ALTER COLUMN "qm" TYPE mood"#,
            ]
        );
    }
}
