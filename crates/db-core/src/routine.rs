//! Stored code (Oracle packages, procedures, functions, triggers, types;
//! MySQL / MariaDB routines, triggers, events; PostgreSQL functions,
//! procedures, triggers; SQL Server procedures, functions, triggers): reading the source, turning the editor text into
//! the statements that save it, and Oracle compile errors. Pure: the app
//! runs the statements through the normal query path (no protocol changes).

use crate::dictionary::{Dialect, Row, Stmt};
use crate::{DbError, DbObjectKind, ErrorKind, Param};

/// Which half of an Oracle package / type is shown. Other objects have only `Spec`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Spec,
    Body,
}

/// Kinds a Source tab can open and save on this engine.
pub fn editable(d: Dialect, kind: DbObjectKind) -> bool {
    use DbObjectKind::*;
    match d {
        Dialect::Oracle => matches!(kind, Package | Procedure | Function | Trigger | Type),
        Dialect::Mysql => matches!(kind, Procedure | Function | Trigger | Event),
        Dialect::Postgres | Dialect::Mssql => matches!(kind, Function | Procedure | Trigger),
    }
}

/// The object has a separate body (Oracle package / type).
pub fn has_body(d: Dialect, kind: DbObjectKind) -> bool {
    d == Dialect::Oracle && matches!(kind, DbObjectKind::Package | DbObjectKind::Type)
}

/// `ALL_SOURCE.TYPE` / `ALL_ERRORS.TYPE` / `ALL_OBJECTS.OBJECT_TYPE` of a part.
pub fn oracle_type(kind: DbObjectKind, part: Part) -> Option<&'static str> {
    use DbObjectKind::*;
    Some(match (kind, part) {
        (Package, Part::Spec) => "PACKAGE",
        (Package, Part::Body) => "PACKAGE BODY",
        (Type, Part::Spec) => "TYPE",
        (Type, Part::Body) => "TYPE BODY",
        (Procedure, _) => "PROCEDURE",
        (Function, _) => "FUNCTION",
        (Trigger, _) => "TRIGGER",
        _ => return None,
    })
}

fn t(s: &str) -> Param {
    Param::Text(s.to_string())
}

/// Lines of source a read returns at most (a package body of 100k lines is rare).
pub const SOURCE_CAP: u32 = 200_000;

/// Oracle: the lines of one part from `ALL_SOURCE`, in order (one column: TEXT).
pub fn oracle_source_stmt(
    schema: &str,
    kind: DbObjectKind,
    name: &str,
    part: Part,
) -> Option<Stmt> {
    let ty = oracle_type(kind, part)?;
    Some(Stmt {
        sql: "SELECT TEXT FROM (SELECT TEXT FROM ALL_SOURCE WHERE OWNER = ? AND NAME = ? AND TYPE = ? ORDER BY LINE) \
              WHERE ROWNUM <= TO_NUMBER(?)"
            .into(),
        params: vec![t(schema), t(name), t(ty), t(&SOURCE_CAP.to_string())],
        optional: false,
    })
}

/// Oracle: compile errors and warnings of one part (columns: LINE, POSITION, TEXT, ATTRIBUTE).
pub fn oracle_errors_stmt(
    schema: &str,
    kind: DbObjectKind,
    name: &str,
    part: Part,
) -> Option<Stmt> {
    let ty = oracle_type(kind, part)?;
    Some(Stmt {
        sql: "SELECT LINE, POSITION, TEXT, ATTRIBUTE FROM (SELECT LINE, POSITION, TEXT, ATTRIBUTE FROM ALL_ERRORS \
              WHERE OWNER = ? AND NAME = ? AND TYPE = ? ORDER BY SEQUENCE) WHERE ROWNUM <= 500"
            .into(),
        params: vec![t(schema), t(name), t(ty)],
        optional: false,
    })
}

/// Oracle: status and last DDL time of every part (columns: OBJECT_TYPE, STATUS, LAST_DDL_TIME text).
pub fn oracle_status_stmt(schema: &str, kind: DbObjectKind, name: &str) -> Option<Stmt> {
    let spec = oracle_type(kind, Part::Spec)?;
    let body = oracle_type(kind, Part::Body).unwrap_or(spec);
    Some(Stmt {
        sql: "SELECT OBJECT_TYPE, STATUS, TO_CHAR(LAST_DDL_TIME, 'YYYY-MM-DD HH24:MI:SS') FROM ALL_OBJECTS \
              WHERE OWNER = ? AND OBJECT_NAME = ? AND OBJECT_TYPE IN (?, ?) AND ROWNUM <= 2"
            .into(),
        params: vec![t(schema), t(name), t(spec), t(body)],
        optional: false,
    })
}

/// The `ALL_SOURCE` lines as an editable `CREATE OR REPLACE` statement: the
/// unit keyword gets the prefix and the name its owner, so saving from a
/// session in another schema still writes the right object. Empty when the
/// part does not exist (a package without a body).
pub fn oracle_source_text(lines: &[Row], schema: &str) -> String {
    let mut s: String = lines
        .iter()
        .map(|r| r.first().cloned().flatten().unwrap_or_default())
        .collect();
    if s.trim().is_empty() {
        return String::new();
    }
    if !s.ends_with('\n') {
        s.push('\n');
    }
    let Some((kw_start, kw_end)) = unit_keyword(&s) else {
        return format!("CREATE OR REPLACE {s}");
    };
    let head = &s[..kw_start];
    let kw = &s[kw_start..kw_end];
    let rest = &s[kw_end..];
    format!(
        "{head}CREATE OR REPLACE {kw}{}",
        qualify_name(rest, &format!("\"{}\"", schema.replace('"', "\"\"")))
    )
}

/// Why compiling an Oracle object deserves more than the usual confirm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shared {
    /// The object belongs to another schema than the session user.
    NotOwner,
    /// Own object, but the session is the E-Business Suite `APPS` user: its objects are shared by every module.
    Privileged,
}

/// Whether replacing `owner`'s object as `session_user` changes something shared.
pub fn shared_object(session_user: &str, owner: &str) -> Option<Shared> {
    if !session_user.eq_ignore_ascii_case(owner) {
        Some(Shared::NotOwner)
    } else if session_user.eq_ignore_ascii_case("APPS") {
        Some(Shared::Privileged)
    } else {
        None
    }
}

/// Oracle: which part of a package / type the statement `text` creates
/// (`PACKAGE` -> Spec, `PACKAGE BODY` -> Body), from its own words. `None`
/// when the text is neither (or the kind has no parts).
pub fn oracle_unit_part(kind: DbObjectKind, text: &str) -> Option<Part> {
    if !has_body(Dialect::Oracle, kind) {
        return None;
    }
    let body = strip_client_syntax(text);
    let (_, i) = skip_create(&body);
    let (a, b) = unit_keyword(&body[i..])?;
    let kw = body[i + a..i + b].to_ascii_uppercase();
    Some(if kw.ends_with("BODY") {
        Part::Body
    } else {
        Part::Spec
    })
}

/// Index of the first word after `CREATE [OR REPLACE] [EDITIONABLE |
/// NONEDITIONABLE]` (blanks and comments skipped), and whether `CREATE` was there.
fn skip_create(s: &str) -> (bool, usize) {
    let mut i = skip_blank(s, 0);
    let Some(r) = strip_prefix_ci(&s[i..], "CREATE").filter(|r| !r.starts_with(is_ident)) else {
        return (false, i);
    };
    i = s.len() - r.len();
    loop {
        let j = skip_blank(s, i);
        let end = word_end(s, j);
        if !matches!(
            s[j..end].to_ascii_uppercase().as_str(),
            "OR" | "REPLACE" | "EDITIONABLE" | "NONEDITIONABLE"
        ) {
            return (true, j);
        }
        i = end;
    }
}

/// Byte range of `PACKAGE [BODY] | PROCEDURE | FUNCTION | TRIGGER | TYPE [BODY]`
/// at the start of stored Oracle source (blanks and comments skipped).
fn unit_keyword(s: &str) -> Option<(usize, usize)> {
    let i = skip_blank(s, 0);
    let words = [
        "PACKAGE BODY",
        "TYPE BODY",
        "PACKAGE",
        "PROCEDURE",
        "FUNCTION",
        "TRIGGER",
        "TYPE",
    ];
    for w in words {
        let mut j = i;
        let mut ok = true;
        for (k, part) in w.split(' ').enumerate() {
            if k > 0 {
                let after = skip_blank(s, j);
                if after == j {
                    ok = false;
                    break;
                }
                j = after;
            }
            if s.len() >= j + part.len()
                && s.is_char_boundary(j + part.len())
                && s[j..j + part.len()].eq_ignore_ascii_case(part)
                && !s[j + part.len()..].starts_with(is_ident)
            {
                j += part.len();
            } else {
                ok = false;
                break;
            }
        }
        if ok {
            return Some((i, j));
        }
    }
    None
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$' || c == '#'
}

/// Index of the next byte that is not a blank or inside a comment.
fn skip_blank(s: &str, mut i: usize) -> usize {
    let b = s.as_bytes();
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if b[i..].starts_with(b"--") {
            i = s[i..].find('\n').map_or(b.len(), |p| i + p);
        } else if b[i..].starts_with(b"/*") {
            i = s[i + 2..].find("*/").map_or(b.len(), |p| i + 2 + p + 2);
        } else {
            return i;
        }
    }
}

/// `rest` starts after the unit keyword: when its name has no owner yet,
/// writes `owner.` in front of it. `owner` is already quoted.
///
/// Oracle keeps the length of the header it stores: `"OWNER".` comes back as
/// that many blanks in front of the name. They become one blank again, or every
/// save and reload would push the name further right.
fn qualify_name(rest: &str, owner: &str) -> String {
    let i = skip_blank(rest, 0);
    let name_end = if rest[i..].starts_with('"') {
        rest[i + 1..]
            .find('"')
            .map_or(rest.len(), |p| i + 1 + p + 1)
    } else {
        word_end(rest, i)
    };
    if name_end == i || rest[name_end..].trim_start().starts_with('.') {
        return rest.to_string();
    }
    let gap = &rest[..i];
    let kept = gap.trim_end_matches([' ', '\t']);
    let blank = if kept.len() < gap.len() { " " } else { "" };
    format!("{kept}{blank}{owner}.{}", &rest[i..])
}

/// MySQL `SHOW CREATE ...` writes the bare name: put the schema in front so
/// saving targets the schema the object came from.
pub fn mysql_qualify(ddl: &str, schema: &str, kind: DbObjectKind) -> String {
    let kw = match kind {
        DbObjectKind::Procedure => "PROCEDURE",
        DbObjectKind::Function => "FUNCTION",
        DbObjectKind::Trigger => "TRIGGER",
        DbObjectKind::Event => "EVENT",
        _ => return ddl.to_string(),
    };
    let Some(at) = find_word_outside_quotes(ddl, kw) else {
        return ddl.to_string();
    };
    let after = at + kw.len();
    let rest = &ddl[after..];
    let i = rest.len() - rest.trim_start().len();
    let r = &rest[i..];
    // `"name"`: SHOW CREATE of an object made with sql_mode ANSI_QUOTES.
    let quote = r.chars().next().filter(|c| matches!(c, '`' | '"'));
    let name_end = if let Some(q) = quote {
        r[1..].find(q).map_or(r.len(), |p| p + 2)
    } else {
        r.find(|c: char| !is_ident(c)).unwrap_or(r.len())
    };
    if name_end == 0 || r[name_end..].starts_with('.') {
        return ddl.to_string();
    }
    format!(
        "{}{}`{}`.{}",
        &ddl[..after],
        &rest[..i],
        schema.replace('`', "``"),
        r
    )
}

/// First `word` (case-insensitive, whole word) outside `` `..` `` and `'..'`.
fn find_word_outside_quotes(s: &str, word: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            q @ (b'`' | b'\'' | b'"') => {
                i = s[i + 1..]
                    .find(q as char)
                    .map_or(b.len(), |p| i + 1 + p + 1);
            }
            _ => {
                if s.len() >= i + word.len()
                    && s.is_char_boundary(i + word.len())
                    && s[i..i + word.len()].eq_ignore_ascii_case(word)
                    && (i == 0 || !is_ident(s[..i].chars().next_back().unwrap_or(' ')))
                    && !s[i + word.len()..].starts_with(is_ident)
                {
                    return Some(i);
                }
                i += s[i..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    None
}

/// PostgreSQL triggers come back as `CREATE TRIGGER`: make them replaceable
/// (PostgreSQL 14+).
pub fn postgres_source(ddl: &str, kind: DbObjectKind) -> String {
    if kind == DbObjectKind::Trigger
        && let Some(rest) = strip_prefix_ci(ddl.trim_start(), "CREATE TRIGGER")
    {
        return format!("CREATE OR REPLACE TRIGGER{rest}");
    }
    ddl.to_string()
}

/// The head of a T-SQL module, `CREATE [OR ALTER] | ALTER`, `PROC[EDURE] |
/// FUNCTION | TRIGGER` and its name, as byte ranges.
struct MssqlHead {
    /// Only `CREATE`: running it again fails, the object exists.
    create: bool,
    verb: std::ops::Range<usize>,
    keyword: std::ops::Range<usize>,
    name: std::ops::Range<usize>,
    /// The parts of the name without their quotes, `[schema, name]` or `[name]`.
    parts: Vec<String>,
}

fn mssql_head(s: &str) -> Option<MssqlHead> {
    let word = |i: usize| {
        let a = skip_blank(s, i);
        let b = word_end(s, a);
        (a..b, s[a..b].to_ascii_uppercase())
    };
    let (mut verb, first) = word(0);
    let (mut keyword, mut kw) = word(verb.end);
    let mut create = first == "CREATE";
    if create && kw == "OR" {
        let (alter, w) = word(keyword.end);
        if w != "ALTER" {
            return None;
        }
        create = false;
        verb.end = alter.end;
        (keyword, kw) = word(alter.end);
    } else if !create && first != "ALTER" {
        return None;
    }
    if !matches!(kw.as_str(), "PROC" | "PROCEDURE" | "FUNCTION" | "TRIGGER") {
        return None;
    }
    let start = skip_blank(s, keyword.end);
    let (mut i, mut parts) = (start, Vec::new());
    let end = loop {
        let (part, end) = mssql_name(s, i)?;
        parts.push(part);
        let dot = skip_blank(s, end);
        if !s[dot..].starts_with('.') {
            break end;
        }
        i = skip_blank(s, dot + 1);
    };
    Some(MssqlHead {
        create,
        verb,
        keyword,
        name: start..end,
        parts,
    })
}

/// The T-SQL name at `i` (`[a]]b]`, `"a"` or a plain word) and its end.
fn mssql_name(s: &str, i: usize) -> Option<(String, usize)> {
    let close = match s[i..].chars().next()? {
        '[' => ']',
        '"' => '"',
        _ => {
            let end = s[i..]
                .find(|c: char| !is_ident(c) && c != '@')
                .map_or(s.len(), |p| i + p);
            return (end > i).then(|| (s[i..end].to_string(), end));
        }
    };
    let mut out = String::new();
    let mut it = s[i + 1..].char_indices().peekable();
    while let Some((p, c)) = it.next() {
        if c == close && it.next_if(|(_, n)| *n == close).is_none() {
            return Some((out, i + 1 + p + 1));
        }
        out.push(c);
    }
    None
}

/// The stored definition of a SQL Server module as the `ALTER` that saves it
/// (which keeps the permissions, and works before `CREATE OR ALTER` of 2016).
///
/// The server keeps the text of the first CREATE: without a schema when it had
/// none, and with the old name after `sp_rename`. Saving that would change
/// another object, so then the name is written anew.
pub fn mssql_source(ddl: &str, schema: &str, name: &str) -> String {
    let Some(h) = mssql_head(ddl) else {
        return ddl.to_string();
    };
    // A blank, or the comment somebody wrote there.
    let gap = |from: usize, to: usize| match &ddl[from..to] {
        g if g.trim().is_empty() => " ",
        g => g,
    };
    let same = matches!(&h.parts[..], [s, n] if s.eq_ignore_ascii_case(schema) && n.eq_ignore_ascii_case(name));
    let q = |s: &str| format!("[{}]", s.replace(']', "]]"));
    let full = if same {
        ddl[h.name.clone()].to_string()
    } else {
        format!("{}.{}", q(schema), q(name))
    };
    format!(
        "{}ALTER{}{}{}{full}{}",
        &ddl[..h.verb.start],
        gap(h.verb.end, h.keyword.start),
        &ddl[h.keyword.clone()],
        gap(h.keyword.end, h.name.start),
        &ddl[h.name.end..]
    )
}

/// `text` without the `GO` lines around it: those are for the client.
fn strip_go(text: &str) -> &str {
    let go = |l: &str| {
        l.trim()
            .trim_end_matches(';')
            .trim_end()
            .eq_ignore_ascii_case("GO")
    };
    let mut s = text.trim();
    while let Some(l) = s.lines().next_back().filter(|l| go(l)) {
        s = s[..s.len() - l.len()].trim_end();
    }
    while let Some(l) = s.lines().next().filter(|l| go(l)) {
        s = s[l.len()..].trim_start();
    }
    s
}

fn strip_prefix_ci<'a>(s: &'a str, p: &str) -> Option<&'a str> {
    (s.len() >= p.len() && s.is_char_boundary(p.len()) && s[..p.len()].eq_ignore_ascii_case(p))
        .then(|| &s[p.len()..])
}

/// What "Compile" / "Save to database" sends, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavePlan {
    pub statements: Vec<String>,
    /// False when the old object is dropped first (MySQL): if the CREATE then
    /// fails, the object is gone. The UI must confirm.
    pub atomic: bool,
}

/// Removes what a client script adds around one statement: a trailing `/`
/// line (SQL*Plus), a trailing `//` or `$$` delimiter and `DELIMITER` lines.
pub fn strip_client_syntax(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .filter(|l| {
            !l.trim_start()
                .to_ascii_uppercase()
                .starts_with("DELIMITER ")
        })
        .collect();
    let mut s = lines.join("\n").trim().to_string();
    loop {
        let before = s.len();
        for end in ["\n/", "//", "$$"] {
            if s.ends_with(end) && !(end == "$$" && s.matches("$$").count().is_multiple_of(2)) {
                s.truncate(s.len() - end.len());
                s = s.trim_end().to_string();
            }
        }
        if s == "/" {
            s.clear();
        }
        if s.len() == before {
            return s;
        }
    }
}

/// `CREATE` → `CREATE OR REPLACE` when it is not there yet (the DEFINER of a
/// MariaDB routine is kept after it).
fn or_replace(s: &str) -> String {
    let i = skip_blank(s, 0);
    let Some(rest) = strip_prefix_ci(&s[i..], "CREATE") else {
        return s.to_string();
    };
    let j = skip_blank(rest, 0);
    if strip_prefix_ci(&rest[j..], "OR")
        .is_some_and(|r| strip_prefix_ci(r.trim_start(), "REPLACE").is_some())
    {
        return s.to_string();
    }
    format!("{}CREATE OR REPLACE{rest}", &s[..i])
}

/// The statements that save `text` as object `schema.name` of `kind`.
/// `mariadb` picks `CREATE OR REPLACE` over DROP + CREATE on MySQL servers.
pub fn save_plan(
    d: Dialect,
    mariadb: bool,
    schema: &str,
    kind: DbObjectKind,
    name: &str,
    text: &str,
) -> SavePlan {
    if d == Dialect::Mssql {
        // None of the other engines' endings: `//` or `$$` can be code here.
        let s = strip_go(text);
        let s = match mssql_head(s) {
            Some(h) if h.create => format!("{}ALTER{}", &s[..h.verb.start], &s[h.verb.end..]),
            _ => s.to_string(),
        };
        return SavePlan {
            statements: vec![s],
            atomic: true,
        };
    }
    let body = strip_client_syntax(text);
    match d {
        Dialect::Mssql => unreachable!("returned above"),
        Dialect::Oracle => {
            let i = skip_blank(&body, 0);
            let s = if unit_keyword(&body).is_some() {
                format!("{}CREATE OR REPLACE {}", &body[..i], &body[i..])
            } else {
                or_replace(&body)
            };
            SavePlan {
                statements: vec![s],
                atomic: true,
            }
        }
        Dialect::Postgres => SavePlan {
            statements: vec![or_replace(&body)],
            atomic: true,
        },
        Dialect::Mysql => {
            let body = body.trim_end_matches(';').trim_end().to_string();
            if mariadb {
                return SavePlan {
                    statements: vec![or_replace(&body)],
                    atomic: true,
                };
            }
            let what = match kind {
                DbObjectKind::Procedure => "PROCEDURE",
                DbObjectKind::Function => "FUNCTION",
                DbObjectKind::Trigger => "TRIGGER",
                DbObjectKind::Event => "EVENT",
                _ => {
                    return SavePlan {
                        statements: vec![body],
                        atomic: true,
                    };
                }
            };
            let q = |s: &str| format!("`{}`", s.replace('`', "``"));
            SavePlan {
                statements: vec![
                    format!("DROP {what} IF EXISTS {}.{}", q(schema), q(name)),
                    body,
                ],
                atomic: false,
            }
        }
    }
}

/// One line of `ALL_ERRORS`. `line` / `col` are 1-based in the stored source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    pub line: u32,
    pub col: u32,
    pub text: String,
    pub warning: bool,
}

pub fn parse_errors(rows: &[Row]) -> Vec<CompileError> {
    let num = |r: &Row, i: usize| {
        r.get(i)
            .cloned()
            .flatten()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0)
    };
    rows.iter()
        .map(|r| CompileError {
            line: num(r, 0),
            col: num(r, 1),
            text: r
                .get(2)
                .cloned()
                .flatten()
                .unwrap_or_default()
                .trim_end()
                .to_string(),
            warning: r
                .get(3)
                .cloned()
                .flatten()
                .is_some_and(|a| a.eq_ignore_ascii_case("WARNING")),
        })
        .collect()
}

/// Oracle numbers error lines from the unit keyword (`PACKAGE`, ...), those of a
/// trigger from its body: the 0-based editor line that sits on, to add to `line - 1`.
pub fn error_line_offset(text: &str) -> u32 {
    text[..error_base(text)].matches('\n').count() as u32
}

/// Where Oracle starts to count the lines of `ALL_ERRORS`: the unit keyword, but
/// for a trigger its body (`DECLARE`, `BEGIN`, `COMPOUND TRIGGER` or `CALL`).
fn error_base(text: &str) -> usize {
    let (_, start) = skip_create(text);
    match unit_keyword(&text[start..]) {
        Some((a, b)) if text[start + a..start + b].eq_ignore_ascii_case("TRIGGER") => {
            trigger_body(text, start + b).unwrap_or(start)
        }
        _ => start,
    }
}

/// The first word of a trigger's body, looking from `i` past names, strings and comments.
fn trigger_body(s: &str, mut i: usize) -> Option<usize> {
    loop {
        i = skip_blank(s, i);
        let c = s[i..].chars().next()?;
        if c == '"' || c == '\'' {
            i += 1 + s[i + 1..].find(c)? + 1;
        } else if is_ident(c) {
            let end = word_end(s, i);
            if matches!(
                s[i..end].to_ascii_uppercase().as_str(),
                "DECLARE" | "BEGIN" | "COMPOUND" | "CALL"
            ) {
                return Some(i);
            }
            i = end;
        } else {
            i += c.len_utf8();
        }
    }
}

/// Where a position Oracle reports for the stored source is in `text`, the
/// statement that was sent (both 1-based). The lines in front of the place Oracle
/// counts from (see `error_base`), and on that line the columns, are added.
pub fn error_position(text: &str, line: u32, col: u32) -> (u32, u32) {
    let head = &text[..error_base(text)];
    let shift = match line {
        0 | 1 => head[head.rfind('\n').map_or(0, |p| p + 1)..]
            .chars()
            .count() as u32,
        _ => 0,
    };
    (line.max(1) + error_line_offset(text), col.max(1) + shift)
}

/// The stored program unit a `CREATE` or `ALTER .. COMPILE` statement compiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OracleUnit {
    /// `None`: the session's current schema.
    pub schema: Option<String>,
    /// As the dictionary holds it (upper case unless quoted).
    pub name: String,
    pub kind: DbObjectKind,
    pub part: Part,
    /// Compiled again from the stored source: errors point into that, not into the statement.
    pub stored: bool,
}

/// The units `sql` compiles, whose errors Oracle keeps in `ALL_ERRORS`: the one a
/// `CREATE` makes, or the one or two (specification, then body) of an
/// `ALTER .. COMPILE`. Empty for any other text.
pub fn oracle_units(sql: &str) -> Vec<OracleUnit> {
    match oracle_unit(sql) {
        Some(u) => vec![u],
        None => recompiled_units(sql).unwrap_or_default(),
    }
}

/// The word at `i` (after blanks and comments), upper case, and its end.
fn word_at(s: &str, i: usize) -> (String, usize) {
    let j = skip_blank(s, i);
    let end = word_end(s, j);
    (s[j..end].to_uppercase(), end)
}

/// `ALTER PACKAGE | PROCEDURE | FUNCTION | TRIGGER | TYPE [IF EXISTS] [schema.]name
/// COMPILE [DEBUG] [PACKAGE | SPECIFICATION | BODY] ...`.
fn recompiled_units(sql: &str) -> Option<Vec<OracleUnit>> {
    let (alter, i) = word_at(sql, 0);
    if alter != "ALTER" {
        return None;
    }
    let (kw, mut at) = word_at(sql, i);
    let kind = match kw.as_str() {
        "PACKAGE" => DbObjectKind::Package,
        "TYPE" => DbObjectKind::Type,
        "PROCEDURE" => DbObjectKind::Procedure,
        "FUNCTION" => DbObjectKind::Function,
        "TRIGGER" => DbObjectKind::Trigger,
        _ => return None,
    };
    let (w1, e1) = word_at(sql, at);
    let (w2, e2) = word_at(sql, e1);
    if (w1.as_str(), w2.as_str()) == ("IF", "EXISTS") {
        at = e2;
    }
    let (schema, name, end) = read_qualified(sql, at)?;
    let (compile, end) = word_at(sql, end);
    if compile != "COMPILE" {
        return None;
    }
    let (mut which, end) = word_at(sql, end);
    if which == "DEBUG" {
        which = word_at(sql, end).0;
    }
    let two = matches!(kind, DbObjectKind::Package | DbObjectKind::Type);
    let parts: &[Part] = match which.as_str() {
        "BODY" if two => &[Part::Body],
        "SPECIFICATION" if two => &[Part::Spec],
        _ if two => &[Part::Spec, Part::Body],
        _ => &[Part::Spec],
    };
    let unit = |&part: &Part| OracleUnit {
        schema: schema.clone(),
        name: name.clone(),
        kind,
        part,
        stored: true,
    };
    Some(parts.iter().map(unit).collect())
}

/// `[schema.]name` at `i` and its end.
fn read_qualified(sql: &str, i: usize) -> Option<(Option<String>, String, usize)> {
    let (first, end) = read_name(sql, skip_blank(sql, i))?;
    let dot = skip_blank(sql, end);
    if !sql[dot..].starts_with('.') {
        return Some((None, first, end));
    }
    let (name, end) = read_name(sql, skip_blank(sql, dot + 1))?;
    Some((Some(first), name, end))
}

/// The unit made by `CREATE [OR REPLACE] PACKAGE [BODY] | PROCEDURE | FUNCTION |
/// TRIGGER | TYPE [BODY] [IF NOT EXISTS] [schema.]name ...`; `None` for any other text.
fn oracle_unit(sql: &str) -> Option<OracleUnit> {
    let (created, i) = skip_create(sql);
    if !created {
        return None;
    }
    let (a, b) = unit_keyword(&sql[i..])?;
    let kw = sql[i + a..i + b].to_ascii_uppercase();
    let part = if kw.ends_with("BODY") {
        Part::Body
    } else {
        Part::Spec
    };
    let kind = if kw.starts_with("PACKAGE") {
        DbObjectKind::Package
    } else if kw.starts_with("TYPE") {
        DbObjectKind::Type
    } else if kw == "PROCEDURE" {
        DbObjectKind::Procedure
    } else if kw == "FUNCTION" {
        DbObjectKind::Function
    } else {
        DbObjectKind::Trigger
    };
    let mut at = i + b;
    let mut probe = at;
    if ["IF", "NOT", "EXISTS"].iter().all(|w| {
        let j = skip_blank(sql, probe);
        let end = word_end(sql, j);
        probe = end;
        sql[j..end].eq_ignore_ascii_case(w)
    }) {
        at = probe;
    }
    let (schema, name, _) = read_qualified(sql, at)?;
    Some(OracleUnit {
        schema,
        name,
        kind,
        part,
        stored: false,
    })
}

/// End of the identifier characters at `i`.
fn word_end(s: &str, i: usize) -> usize {
    s[i..]
        .find(|c: char| !is_ident(c))
        .map_or(s.len(), |p| i + p)
}

/// The Oracle identifier at `i` as the dictionary spells it, and its end.
fn read_name(s: &str, i: usize) -> Option<(String, usize)> {
    if let Some(r) = s[i..].strip_prefix('"') {
        let p = r.find('"')?;
        return (p > 0).then(|| (r[..p].to_string(), i + 1 + p + 1));
    }
    let end = word_end(s, i);
    (end > i).then(|| (s[i..end].to_uppercase(), end))
}

impl OracleUnit {
    /// Reads what [`oracle_errors_stmt`] reads, in the session's current schema
    /// when the statement named none.
    pub fn errors_stmt(&self) -> Option<Stmt> {
        let mut s = oracle_errors_stmt(
            self.schema.as_deref().unwrap_or_default(),
            self.kind,
            &self.name,
            self.part,
        )?;
        if self.schema.is_none() {
            s.sql = s.sql.replace(
                "OWNER = ?",
                "OWNER = SYS_CONTEXT('USERENV', 'CURRENT_SCHEMA')",
            );
            s.params.remove(0);
        }
        s.optional = true;
        Some(s)
    }

    /// `errors` of this unit, just compiled by `sql`, as the error the server
    /// itself has for it (ORA-24344). `None` when there are only warnings.
    pub fn compile_error(&self, sql: &str, errors: &[CompileError]) -> Option<DbError> {
        const SHOWN: usize = 50;
        let bad: Vec<&CompileError> = errors.iter().filter(|e| !e.warning).collect();
        if bad.is_empty() {
            return None;
        }
        let ty = oracle_type(self.kind, self.part).unwrap_or_default();
        let owner = self
            .schema
            .as_ref()
            .map(|s| format!("{s}."))
            .unwrap_or_default();
        let mut m = format!(
            "ORA-{ORA_COMPILE_ERRORS}: success with compilation error\n{ty} {owner}{}: INVALID",
            self.name
        );
        for e in bad.iter().take(SHOWN) {
            let (line, col) = if self.stored {
                (e.line, e.col)
            } else {
                error_position(sql, e.line, e.col)
            };
            m.push_str(&format!("\n{line}:{col} {}", e.text));
        }
        if bad.len() > SHOWN {
            m.push_str(&format!("\n(+{})", bad.len() - SHOWN));
        }
        Some(DbError::new(ErrorKind::Query, m).with_code(ORA_COMPILE_ERRORS))
    }
}

/// `ORA-24344: success with compilation error`.
const ORA_COMPILE_ERRORS: i64 = 24344;

/// The server rejected the CREATE only because the code has errors: the
/// object is stored (INVALID) and `ALL_ERRORS` says why.
pub fn is_compiled_with_errors(message: &str) -> bool {
    message.contains("ORA-24344") || message.to_ascii_lowercase().contains("compilation error")
}

/// Same source, ignoring line-end style and trailing blanks: "has someone
/// else changed it since it was opened".
pub fn same_source(a: &str, b: &str) -> bool {
    let norm = |s: &str| {
        s.lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    };
    norm(a) == norm(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use DbObjectKind::*;

    #[test]
    fn shared_objects_need_the_stronger_confirm() {
        assert_eq!(shared_object("ABM", "ABM"), None);
        assert_eq!(shared_object("abm", "ABM"), None);
        assert_eq!(shared_object("ABM", "APPS"), Some(Shared::NotOwner));
        assert_eq!(shared_object("APPS", "APPS"), Some(Shared::Privileged));
        assert_eq!(shared_object("APPS", "AR"), Some(Shared::NotOwner));
    }

    #[test]
    fn unit_part_from_text() {
        assert_eq!(
            oracle_unit_part(Package, "CREATE OR REPLACE PACKAGE \"A\".\"P\" AS\nEND;"),
            Some(Part::Spec)
        );
        assert_eq!(
            oracle_unit_part(
                Package,
                "-- c\ncreate or replace editionable package body p is\nend;\n/"
            ),
            Some(Part::Body)
        );
        assert_eq!(
            oracle_unit_part(Package, "PACKAGE BODY p IS END;"),
            Some(Part::Body)
        );
        assert_eq!(
            oracle_unit_part(Type, "CREATE TYPE BODY t AS END;"),
            Some(Part::Body)
        );
        assert_eq!(
            oracle_unit_part(Procedure, "CREATE PROCEDURE p IS BEGIN NULL; END;"),
            None
        );
        assert_eq!(oracle_unit_part(Package, "select 1"), None);
    }

    fn rows(lines: &[&str]) -> Vec<Row> {
        lines.iter().map(|l| vec![Some(l.to_string())]).collect()
    }

    #[test]
    fn oracle_source_becomes_create_or_replace_with_owner() {
        let spec = oracle_source_text(
            &rows(&[
                "PACKAGE wb_test_pkg AS\n",
                "  PROCEDURE a;\n",
                "END wb_test_pkg;",
            ]),
            "APPS",
        );
        assert_eq!(
            spec,
            "CREATE OR REPLACE PACKAGE \"APPS\".wb_test_pkg AS\n  PROCEDURE a;\nEND wb_test_pkg;\n"
        );
        let body = oracle_source_text(
            &rows(&["package body \"WB_TEST_PKG\" is\n", "end;\n"]),
            "APPS",
        );
        assert_eq!(
            body,
            "CREATE OR REPLACE package body \"APPS\".\"WB_TEST_PKG\" is\nend;\n"
        );
        // already qualified, and type bodies / triggers
        let q = oracle_source_text(&rows(&["PROCEDURE apps.p IS BEGIN NULL; END;\n"]), "APPS");
        assert_eq!(
            q,
            "CREATE OR REPLACE PROCEDURE apps.p IS BEGIN NULL; END;\n"
        );
        let tb = oracle_source_text(&rows(&["TYPE BODY t AS END;\n"]), "X");
        assert!(
            tb.starts_with("CREATE OR REPLACE TYPE BODY \"X\".t AS"),
            "{tb}"
        );
        let tr = oracle_source_text(&rows(&["TRIGGER t$1 BEFORE INSERT ON x\n"]), "X");
        assert!(
            tr.starts_with("CREATE OR REPLACE TRIGGER \"X\".t$1 BEFORE"),
            "{tr}"
        );
        assert_eq!(oracle_source_text(&[], "X"), "");
        // Oracle pads the stored header (seen on 11.2)
        let padded = oracle_source_text(
            &rows(&["PACKAGE BODY        WB_TEST_PKG AS\n", "END WB_TEST_PKG;"]),
            "APPS",
        );
        assert!(
            padded.starts_with("CREATE OR REPLACE PACKAGE BODY \"APPS\".WB_TEST_PKG AS\n"),
            "{padded}"
        );
    }

    /// What Oracle stores of a saved statement: the text from the unit keyword
    /// on, with the owner prefix blanked out.
    fn stored(text: &str, owner: &str) -> String {
        let prefix = format!("\"{owner}\".");
        text["CREATE OR REPLACE ".len()..].replacen(&prefix, &" ".repeat(prefix.len()), 1)
    }

    #[test]
    fn saving_and_reading_again_does_not_move_the_name() {
        for src in [
            "PACKAGE          RT_PKG AS\nEND;\n",
            "PACKAGE BODY RT_PKG AS\nEND;\n",
            "TRIGGER\tt BEFORE INSERT ON x\n",
            "PROCEDURE /* a  b */   p IS\nBEGIN NULL; END;\n",
            "PROCEDURE/* c */p IS\nBEGIN NULL; END;\n",
            "FUNCTION -- why\n\n    \"f\" RETURN NUMBER IS\nBEGIN RETURN 1; END;\n",
            "TYPE\nt AS OBJECT (a NUMBER)\n",
        ] {
            let first = oracle_source_text(&rows(&[src]), "LTUSER");
            assert_eq!(first.matches('\n').count(), src.matches('\n').count());
            let mut text = first.clone();
            for _ in 0..3 {
                text = oracle_source_text(&rows(&[&stored(&text, "LTUSER")]), "LTUSER");
            }
            // `/* c */p`: the blanked prefix itself separates the words, so one blank stays.
            let glued = src.contains("*/p") || src.contains("\nt AS");
            if glued {
                let again = oracle_source_text(&rows(&[&stored(&text, "LTUSER")]), "LTUSER");
                assert_eq!(again, text);
            } else {
                assert_eq!(text, first);
            }
        }
        let c = oracle_source_text(&rows(&["PROCEDURE /* a  b */   p IS\n"]), "X");
        assert_eq!(c, "CREATE OR REPLACE PROCEDURE /* a  b */ \"X\".p IS\n");
    }

    #[test]
    fn created_units_are_recognised() {
        let u = |sql: &str| {
            oracle_unit(sql).map(|u| (u.schema.unwrap_or_default(), u.name, u.kind, u.part))
        };
        let is = |s: &str, n: &str, k, p| Some((s.to_string(), n.to_string(), k, p));
        assert_eq!(
            u("create or replace package body Rt_Pkg as end;"),
            is("", "RT_PKG", Package, Part::Body)
        );
        assert_eq!(
            u("-- c\n/* x */ CREATE EDITIONABLE PROCEDURE hr . \"Mixed Case\"(a NUMBER) IS"),
            is("HR", "Mixed Case", Procedure, Part::Spec)
        );
        assert_eq!(
            u("CREATE FUNCTION \"low\".f$1 RETURN NUMBER IS"),
            is("low", "F$1", Function, Part::Spec)
        );
        assert_eq!(u("CREATE TYPE BODY t AS"), is("", "T", Type, Part::Body));
        assert_eq!(
            u("CREATE TRIGGER IF NOT EXISTS s.t BEFORE INSERT ON x"),
            is("S", "T", Trigger, Part::Spec)
        );
        for other in [
            "CREATE TABLE package (a NUMBER)",
            "CREATE OR REPLACE VIEW v AS SELECT 1 FROM dual",
            "PACKAGE p AS END;",
            "DROP PACKAGE p",
            "BEGIN NULL; END;",
            "CREATE PROCEDURE",
            "CREATE PROCEDURÉ é",
            "",
        ] {
            assert_eq!(u(other), None, "{other}");
        }
    }

    #[test]
    fn recompiled_units_are_recognised() {
        let u = |sql: &str| {
            oracle_units(sql)
                .into_iter()
                .map(|u| {
                    (
                        u.schema.unwrap_or_default(),
                        u.name,
                        u.kind,
                        u.part,
                        u.stored,
                    )
                })
                .collect::<Vec<_>>()
        };
        let is = |s: &str, n: &str, k, p| (s.to_string(), n.to_string(), k, p, true);
        assert_eq!(
            u("alter procedure hr.p compile"),
            [is("HR", "P", Procedure, Part::Spec)]
        );
        assert_eq!(
            u("-- c\nALTER PACKAGE \"a\".\"P k\" COMPILE DEBUG BODY REUSE SETTINGS"),
            [is("a", "P k", Package, Part::Body)]
        );
        assert_eq!(
            u("ALTER PACKAGE p COMPILE SPECIFICATION"),
            [is("", "P", Package, Part::Spec)]
        );
        for both in ["ALTER PACKAGE p COMPILE", "ALTER PACKAGE p COMPILE PACKAGE"] {
            assert_eq!(
                u(both),
                [
                    is("", "P", Package, Part::Spec),
                    is("", "P", Package, Part::Body)
                ]
            );
        }
        assert_eq!(
            u("ALTER TRIGGER IF EXISTS t COMPILE"),
            [is("", "T", Trigger, Part::Spec)]
        );
        for other in [
            "ALTER TRIGGER t DISABLE",
            "ALTER TYPE t ADD ATTRIBUTE (compile NUMBER)",
            "ALTER TABLE p ADD (compile NUMBER)",
            "ALTER PROCEDURE",
            "ALTER",
            "",
        ] {
            assert!(u(other).is_empty(), "{other}");
        }
        // The position is one in the stored source: the statement does not move it.
        let sql = "-- c\nALTER PROCEDURE p COMPILE";
        let e = CompileError {
            line: 1,
            col: 4,
            text: "PLS-1".into(),
            warning: false,
        };
        let err = oracle_units(sql)[0].compile_error(sql, &[e]).unwrap();
        assert!(
            err.message.ends_with("PROCEDURE P: INVALID\n1:4 PLS-1"),
            "{}",
            err.message
        );
    }

    #[test]
    fn compile_errors_become_one_failure() {
        let unit = oracle_unit("CREATE PROCEDURE p IS").unwrap();
        let s = unit.errors_stmt().unwrap();
        assert!(s.sql.contains("CURRENT_SCHEMA") && s.optional);
        assert_eq!(s.sql.matches('?').count(), s.params.len());
        assert_eq!(s.params, [t("P"), t("PROCEDURE")]);
        let named = oracle_unit("CREATE PROCEDURE \"a\".p IS").unwrap();
        let s = named.errors_stmt().unwrap();
        assert_eq!(s.params, [t("a"), t("P"), t("PROCEDURE")]);

        let e = |line, col, warning| CompileError {
            line,
            col,
            text: "PLS-1".into(),
            warning,
        };
        let sql = "-- c\nCREATE PROCEDURE a.p IS\nBEGIN x; END;";
        assert!(named.compile_error(sql, &[]).is_none());
        assert!(named.compile_error(sql, &[e(1, 1, true)]).is_none());
        let err = named
            .compile_error(sql, &[e(1, 1, true), e(1, 11, false), e(2, 7, false)])
            .unwrap();
        assert_eq!(err.code, Some(24344));
        assert!(is_compiled_with_errors(&err.message));
        assert_eq!(
            err.message,
            "ORA-24344: success with compilation error\nPROCEDURE a.P: INVALID\n2:18 PLS-1\n3:7 PLS-1"
        );
    }

    #[test]
    fn oracle_statements_bind_names() {
        let s = oracle_source_stmt("APPS", Package, "P", Part::Body).unwrap();
        assert!(
            !s.sql.contains("APPS") && s.sql.contains("ALL_SOURCE") && s.sql.contains("ROWNUM")
        );
        assert_eq!(s.params[2], t("PACKAGE BODY"));
        let e = oracle_errors_stmt("APPS", Package, "P", Part::Spec).unwrap();
        assert!(e.sql.contains("ALL_ERRORS") && e.params.len() == 3);
        let st = oracle_status_stmt("APPS", Procedure, "P").unwrap();
        assert_eq!(st.params[2], t("PROCEDURE"));
        assert!(oracle_source_stmt("APPS", Table, "T", Part::Spec).is_none());
    }

    #[test]
    fn kinds() {
        assert!(
            editable(Dialect::Oracle, Package)
                && editable(Dialect::Mysql, Event)
                && !editable(Dialect::Postgres, Event)
        );
        assert!(
            has_body(Dialect::Oracle, Package)
                && has_body(Dialect::Oracle, Type)
                && !has_body(Dialect::Oracle, Procedure)
        );
        assert!(!has_body(Dialect::Mysql, Procedure));
    }

    #[test]
    fn mysql_names_get_the_schema() {
        let d = "CREATE DEFINER=`root`@`%` PROCEDURE `p`(IN a INT)\nBEGIN SELECT 'PROCEDURE'; END";
        assert_eq!(
            mysql_qualify(d, "wb`test", Procedure),
            "CREATE DEFINER=`root`@`%` PROCEDURE `wb``test`.`p`(IN a INT)\nBEGIN SELECT 'PROCEDURE'; END"
        );
        // sql_mode ANSI_QUOTES
        assert_eq!(
            mysql_qualify(
                "CREATE DEFINER=\"root\"@\"%\" PROCEDURE \"p\"() SELECT 1",
                "db",
                Procedure
            ),
            "CREATE DEFINER=\"root\"@\"%\" PROCEDURE `db`.\"p\"() SELECT 1"
        );
        let already = "CREATE FUNCTION `s`.`f`() RETURNS int RETURN 1";
        assert_eq!(mysql_qualify(already, "x", Function), already);
        let tr =
            "CREATE DEFINER=`u`@`h` TRIGGER t1 BEFORE INSERT ON `t` FOR EACH ROW SET NEW.a = 1";
        assert!(mysql_qualify(tr, "db", Trigger).contains("TRIGGER `db`.t1 BEFORE"));
        let ev = "CREATE DEFINER=`u`@`h` EVENT `e` ON SCHEDULE EVERY 1 DAY DO SELECT 1";
        assert!(mysql_qualify(ev, "db", Event).contains("EVENT `db`.`e` ON"));
    }

    #[test]
    fn postgres_triggers_are_replaceable() {
        assert_eq!(
            postgres_source("CREATE TRIGGER t BEFORE INSERT ON x", Trigger),
            "CREATE OR REPLACE TRIGGER t BEFORE INSERT ON x"
        );
        let f = "CREATE OR REPLACE FUNCTION public.f()\n RETURNS integer\n LANGUAGE sql\nAS $function$select 1$function$\n";
        assert_eq!(postgres_source(f, Function), f);
    }

    #[test]
    fn sql_server_source_alters_the_object_it_was_read_from() {
        let src = |ddl: &str| mssql_source(ddl, "dbo", "p]x");
        // Without a schema, and after sp_rename.
        assert_eq!(
            src("-- by me\r\nCREATE   PROC old @a int AS SELECT 1"),
            "-- by me\r\nALTER PROC [dbo].[p]]x] @a int AS SELECT 1"
        );
        assert_eq!(
            src("CREATE PROCEDURE [sales].[p]]x]\nAS SELECT 1"),
            "ALTER PROCEDURE [dbo].[p]]x]\nAS SELECT 1"
        );
        // Its own name stays as written.
        assert_eq!(
            src("create or alter function DBO . [P]]X] () returns int as begin return 1 end"),
            "ALTER function DBO . [P]]X] () returns int as begin return 1 end"
        );
        assert_eq!(
            src("CREATE /* keep */ TRIGGER \"dbo\".\"p]x\" ON t AFTER INSERT AS RETURN"),
            "ALTER /* keep */ TRIGGER \"dbo\".\"p]x\" ON t AFTER INSERT AS RETURN"
        );
        for other in ["CREATE VIEW v AS SELECT 1", "", "CREATE", "ALTER PROC [x"] {
            assert_eq!(src(other), other);
        }
    }

    #[test]
    fn sql_server_saves_with_alter_and_without_go() {
        let plan = |text: &str| {
            let p = save_plan(Dialect::Mssql, false, "dbo", Procedure, "p", text);
            assert!(p.atomic && p.statements.len() == 1);
            p.statements[0].clone()
        };
        let body = "PROCEDURE dbo.p AS SELECT 1 -- $$";
        assert_eq!(
            plan(&format!("CREATE {body}\nGO\ngo;\n")),
            format!("ALTER {body}")
        );
        assert_eq!(
            plan(&format!("GO\n-- c\nALTER {body}")),
            format!("-- c\nALTER {body}")
        );
        let both = format!("CREATE OR ALTER {body}");
        assert_eq!(plan(&both), both);
    }

    #[test]
    fn client_syntax_is_removed() {
        assert_eq!(
            strip_client_syntax("CREATE PACKAGE p AS END;\n/\n"),
            "CREATE PACKAGE p AS END;"
        );
        assert_eq!(
            strip_client_syntax(
                "DELIMITER //\nCREATE PROCEDURE p() BEGIN SELECT 1; END//\nDELIMITER ;\n"
            ),
            "CREATE PROCEDURE p() BEGIN SELECT 1; END"
        );
        assert_eq!(
            strip_client_syntax("CREATE PROCEDURE p() BEGIN END$$"),
            "CREATE PROCEDURE p() BEGIN END"
        );
        // a PostgreSQL dollar-quoted body keeps its closing $$
        let pg = "CREATE FUNCTION f() RETURNS int AS $$ select 1 $$";
        assert_eq!(strip_client_syntax(pg), pg);
        assert_eq!(strip_client_syntax("/"), "");
    }

    #[test]
    fn save_plans() {
        let o = save_plan(
            Dialect::Oracle,
            false,
            "APPS",
            Package,
            "P",
            "PACKAGE BODY p AS END;\n/",
        );
        assert_eq!(o.statements, ["CREATE OR REPLACE PACKAGE BODY p AS END;"]);
        let o = save_plan(
            Dialect::Oracle,
            false,
            "APPS",
            Package,
            "P",
            "-- c\ncreate package p as end;",
        );
        assert_eq!(o.statements, ["-- c\nCREATE OR REPLACE package p as end;"]);
        assert!(o.atomic);
        let o = save_plan(
            Dialect::Oracle,
            false,
            "APPS",
            Package,
            "P",
            "Create Or Replace package p as end;",
        );
        assert_eq!(o.statements, ["Create Or Replace package p as end;"]);

        let m = save_plan(
            Dialect::Mysql,
            false,
            "wb",
            Procedure,
            "p",
            "CREATE DEFINER=`root`@`%` PROCEDURE `wb`.`p`() BEGIN SELECT 1; END;",
        );
        assert_eq!(
            m.statements,
            [
                "DROP PROCEDURE IF EXISTS `wb`.`p`",
                "CREATE DEFINER=`root`@`%` PROCEDURE `wb`.`p`() BEGIN SELECT 1; END"
            ]
        );
        assert!(!m.atomic);
        let mm = save_plan(
            Dialect::Mysql,
            true,
            "wb",
            Trigger,
            "t",
            "CREATE DEFINER=`root`@`%` TRIGGER `wb`.`t` BEFORE INSERT ON x FOR EACH ROW SET NEW.a = 1",
        );
        assert_eq!(
            mm.statements,
            [
                "CREATE OR REPLACE DEFINER=`root`@`%` TRIGGER `wb`.`t` BEFORE INSERT ON x FOR EACH ROW SET NEW.a = 1"
            ]
        );
        assert!(mm.atomic);

        let p = save_plan(
            Dialect::Postgres,
            false,
            "public",
            Trigger,
            "t",
            "CREATE TRIGGER t AFTER INSERT ON x FOR EACH ROW EXECUTE FUNCTION f();",
        );
        assert_eq!(
            p.statements,
            ["CREATE OR REPLACE TRIGGER t AFTER INSERT ON x FOR EACH ROW EXECUTE FUNCTION f();"]
        );
    }

    #[test]
    fn errors_and_offsets() {
        let r = vec![
            vec![
                Some("3".into()),
                Some("5".into()),
                Some("PLS-00201: identifier 'X' must be declared\n".into()),
                Some("ERROR".into()),
            ],
            vec![
                Some("1".into()),
                Some("1".into()),
                Some("PLW-05018: no AUTHID".into()),
                Some("WARNING".into()),
            ],
        ];
        let e = parse_errors(&r);
        assert_eq!(
            e[0],
            CompileError {
                line: 3,
                col: 5,
                text: "PLS-00201: identifier 'X' must be declared".into(),
                warning: false
            }
        );
        assert!(e[1].warning);
        assert_eq!(error_line_offset("CREATE OR REPLACE PACKAGE p AS"), 0);
        assert_eq!(
            error_line_offset("-- header\n\nCREATE OR REPLACE\nPACKAGE BODY p AS"),
            3
        );
        assert_eq!(error_line_offset("\n\nPACKAGE p AS"), 2);
        // A trigger's lines count from its body (seen on Oracle Free).
        let trg = "CREATE TRIGGER \"begin\" -- begin\nBEFORE INSERT ON t\nFOR EACH ROW WHEN (new.a = 'begin')\n  BEGIN\n  nope;\nEND;";
        assert_eq!(error_line_offset(trg), 3);
        assert_eq!(error_position(trg, 2, 3), (5, 3));
        assert_eq!(error_position(trg, 1, 7), (4, 9));
        assert_eq!(error_line_offset("CREATE TRIGGER t\nBEFORE INSERT"), 0);
        assert_eq!(error_position("CREATE TYPE t AS", 0, 0), (1, 8));
        assert!(is_compiled_with_errors(
            "ORA-24344: success with compilation error"
        ));
        assert!(!is_compiled_with_errors(
            "ORA-00942: table or view does not exist"
        ));
    }

    #[test]
    fn source_comparison() {
        assert!(same_source("a\r\nb  \r\n", "a\nb"));
        assert!(!same_source("a\nb", "a\nc"));
    }

    #[test]
    fn splitter_and_classifier_keep_bodies_whole() {
        let text = "CREATE OR REPLACE PACKAGE BODY p AS\n  PROCEDURE a IS BEGIN DELETE FROM t; END;\nEND p;\n/\n";
        let c = crate::classify::classify_script(text);
        assert_eq!(c.len(), 1);
        assert!(c[0].writes && c[0].kind == crate::classify::StatementKind::Ddl);
    }
}
