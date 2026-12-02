//! SQL autocomplete for the editor: keywords, plus schemas / tables / views /
//! columns from `Driver::catalog()`, cached per connection and loaded lazily.
//! `alias.` resolves aliases in simple FROM / JOIN clauses of the statement
//! around the cursor.
//!
//! Typing is never blocked: the provider only looks at a window of text
//! around the cursor (not the whole buffer), answers from the cache, and
//! anything missing is fetched inside the returned task (the catalog runs on
//! the driver's runtime).

use anyhow::Result;
use gpui_kit::component::input::{CompletionProvider, Rope, RopeExt as _};
use gpui_kit::*;
use locus_core::connection::db::{ColumnInfo, Driver as _, ObjectKind, SchemaObject};
use locus_core::connection::driver::DriverHandle;
use locus_core::query::joinsug::{self, Ctx, Rel};
use locus_core::query::sqlrefs::{is_word, table_refs, unquote};
use locus_core::query::types::{Fold, PrefixSlices, fold_ident, resolve_ident};
use locus_core::workspace::saved::{self, Snippet};
use lsp_types::{CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse};
use parking_lot::Mutex;
use rust_i18n::t;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// Bytes of text before / after the cursor the provider looks at.
const WINDOW_BEFORE: usize = 16 * 1024;
const WINDOW_AFTER: usize = 4 * 1024;

#[derive(Default)]
pub struct ConnCache {
    pub schemas: Option<Vec<String>>,
    pub current: Option<Option<String>>,
    pub objects: HashMap<String, Vec<SchemaObject>>,
    /// Name lists by typed prefix, for servers whose schemas are too big to read
    /// whole (Oracle EBS): see `Catalog::prefix_objects`.
    pub slices: HashMap<String, PrefixSlices>,
    pub columns: HashMap<(String, String), Vec<ColumnInfo>>,
    /// Foreign keys per schema (for JOIN suggestions).
    pub fks: HashMap<String, Vec<locus_core::connection::db::ForeignKey>>,
    /// Identifier quote character of the driver.
    pub quote: Option<char>,
}

/// Built-in plus user snippets, shared by every editor. The Saved page
/// replaces the user part when it changes.
fn snippet_store() -> &'static Mutex<Vec<Snippet>> {
    static S: std::sync::OnceLock<Mutex<Vec<Snippet>>> = std::sync::OnceLock::new();
    S.get_or_init(|| Mutex::new(saved::all_snippets(&saved::load_snippets())))
}

/// The tab stops of the snippet whose expanded text is exactly `inserted`
/// (the editor calls this for each insertion to know a snippet was accepted).
pub fn snippet_stops_for(inserted: &str) -> Option<Vec<(u32, std::ops::Range<usize>)>> {
    if inserted.len() < 2 {
        return None;
    }
    snippet_store().lock().iter().find_map(|s| {
        let (text, stops) = saved::expand_numbered(&s.body);
        (text == inserted && stops.iter().any(|(n, _)| *n > 0)).then_some(stops)
    })
}

pub fn set_user_snippets(user: &[Snippet]) {
    *snippet_store().lock() = saved::all_snippets(user);
}

/// Catalog cache of every connection, shared by all tabs. Cleared by the
/// object tree's refresh.
pub type Cache = Arc<Mutex<HashMap<String, ConnCache>>>;

/// What the provider of one tab completes against (set by the tab).
#[derive(Clone, Default)]
pub struct Target {
    pub conn_id: Option<String>,
    /// The shared connection slot; empty until the connection is opened.
    pub slot: Option<locus_core::connection::pool::Slot>,
    /// Names of the tab's client variables (`${name}`), kept from earlier runs.
    pub vars: Vec<String>,
}

pub struct SqlCompletions {
    pub cache: Cache,
    pub target: Arc<Mutex<Target>>,
}

fn item(label: String, kind: CompletionItemKind, detail: Option<String>) -> CompletionItem {
    CompletionItem {
        label,
        kind: Some(kind),
        detail,
        ..Default::default()
    }
}

/// What one completion request asks for.
#[derive(Clone)]
struct Ask {
    /// The `schema.` / `alias.` / `table.` before the word, without quotes.
    qualifier: Option<String>,
    /// The qualifier was written in quotes (so it is not folded).
    quoted: bool,
    /// The typed part of the word.
    prefix: String,
    /// The statement around the cursor.
    stmt: String,
    /// The statement up to the cursor.
    before: String,
    /// How the server folds unquoted names.
    fold: Fold,
    /// Names come by prefix instead of a whole-schema list.
    by_prefix: bool,
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '`')
}

/// The text an accepted completion replaces, as byte offsets in the text it was
/// computed from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    /// Start of the replaced range: the opening quote if there is one, else the word.
    start: usize,
    /// Start of the word (after the opening quote); the typed prefix is `word_start..cursor`.
    word_start: usize,
    /// End of the word (rest of the identifier right of the cursor).
    word_end: usize,
    /// End of the replaced range: the closing quote too, if it follows the word.
    end: usize,
    /// The identifier quote the user opened (`"` or a backtick).
    quote: Option<char>,
}

/// The word being completed around `cursor` (a char boundary in `text`): from the
/// start of the identifier to the cursor, and on to the end of the identifier if
/// the cursor is mid-word. A quote just before the word that opens a quoted name
/// (an even number of the same quote earlier on the line) belongs to the range,
/// and so does the closing quote right after it.
fn replace_span(text: &str, cursor: usize) -> Span {
    let before = &text[..cursor];
    let word_start = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| is_word(*c))
        .last()
        .map_or(cursor, |(i, _)| i);
    let word_end = cursor
        + text[cursor..]
            .char_indices()
            .find(|(_, c)| !is_word(*c))
            .map_or(text.len() - cursor, |(i, _)| i);
    let quote = before[..word_start].chars().next_back().filter(|q| {
        let line = &before[..word_start - q.len_utf8()];
        let line = line.rsplit('\n').next().unwrap_or("");
        is_quote(*q) && line.matches(*q).count() % 2 == 0
    });
    match quote {
        Some(q) => Span {
            start: word_start - q.len_utf8(),
            word_start,
            word_end,
            end: word_end + text[word_end..].starts_with(q) as usize * q.len_utf8(),
            quote,
        },
        None => Span {
            start: word_start,
            word_start,
            word_end,
            end: word_end,
            quote,
        },
    }
}

/// The text inserted for `label`: wrapped in the user's quote when `wrap` is set.
fn replacement(label: &str, wrap: Option<char>) -> String {
    match wrap {
        Some(q) => format!("{q}{label}{q}"),
        None => label.to_string(),
    }
}

/// Whether an item is a plain name that takes the quotes the user opened (not a
/// keyword, a snippet, or an FK suggestion that brings its own quotes and ON).
fn wraps_in_quote(i: &CompletionItem, fk_on: &str) -> bool {
    !matches!(
        i.kind,
        Some(CompletionItemKind::KEYWORD | CompletionItemKind::SNIPPET)
    ) && !i
        .detail
        .as_deref()
        .is_some_and(|d| d.starts_with("FK ") || d == fk_on)
        && !i.label.contains(is_quote)
}

/// What the cursor position expects when nothing is typed yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Expect {
    Any,
    /// After JOIN / FROM / UPDATE / INTO: a table.
    Tables,
    /// After ON: a column.
    Columns,
}

fn expect_of(before: &str, prefix: &str) -> Expect {
    let head = before.strip_suffix(prefix).unwrap_or(before);
    if !head.ends_with(|c: char| c.is_whitespace()) {
        return Expect::Any;
    }
    match head
        .split_whitespace()
        .next_back()
        .map(str::to_ascii_uppercase)
        .as_deref()
    {
        Some("JOIN" | "FROM" | "UPDATE" | "INTO") => Expect::Tables,
        Some("ON") => Expect::Columns,
        _ => Expect::Any,
    }
}

/// Sort key: FK suggestions, then what `expect` asks for, then the rest.
fn rank(expect: Expect, i: &CompletionItem) -> u8 {
    if i.detail
        .as_deref()
        .is_some_and(|d| d.starts_with("FK ") || d == t!("sq.fk_on").as_ref())
    {
        return 0;
    }
    match (expect, i.kind) {
        (Expect::Tables, Some(CompletionItemKind::CLASS | CompletionItemKind::INTERFACE)) => 1,
        (Expect::Columns, Some(CompletionItemKind::FIELD)) => 1,
        (_, Some(CompletionItemKind::KEYWORD)) => 3,
        _ => 2,
    }
}

impl CompletionProvider for SqlCompletions {
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        context: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let target = self.target.lock().clone();
        let driver = target
            .slot
            .as_ref()
            .and_then(|s| s.try_lock().ok().and_then(|g| g.clone()));
        // Only a window around the cursor, on char boundaries.
        let floor =
            |x: usize| text.char_index_to_offset(text.offset_to_char_index(x.min(text.len())));
        let start = floor(offset.saturating_sub(WINDOW_BEFORE));
        let end = floor(offset + WINDOW_AFTER);
        let window = text.slice(start..end).to_string();
        let cur = offset - start;
        let range = locus_core::query::types::statement_at(&window, cur);
        let stmt = range
            .clone()
            .map(|r| window[r].to_string())
            .unwrap_or_default();
        let before = &window[..cur];
        let span = replace_span(&window, cur);
        let prefix = window[span.word_start..cur].to_string();
        let rest = &window[..span.start];
        // The statement up to the cursor without the opening quote, so the position
        // logic below sees `prefix` where the user typed `"prefix`.
        let before_stmt = {
            let b = range
                .map(|r| &window[r.start.min(cur)..cur])
                .unwrap_or(before);
            match span.quote {
                Some(q) if b.len() > prefix.len() && b[..b.len() - prefix.len()].ends_with(q) => {
                    format!("{}{prefix}", &b[..b.len() - prefix.len() - q.len_utf8()])
                }
                _ => b.to_string(),
            }
        };
        // A space typed on its own opens the menu only where a table or condition is
        // expected (after JOIN / ON); a manual invoke (Ctrl+Space) always does.
        if context.trigger_kind == lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER
            && prefix.is_empty()
            && before.ends_with(|c: char| c.is_whitespace())
            && joinsug::context(&before_stmt, "").is_none()
        {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let qualifier = rest.strip_suffix('.').map(|r| {
            r.chars()
                .rev()
                .take_while(|c| is_word(*c) || is_quote(*c))
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<String>()
        });
        let quoted = qualifier
            .as_deref()
            .is_some_and(|q| q.starts_with(is_quote));
        let qualifier = qualifier.map(|q| unquote(&q));
        // What an accepted item replaces (absolute offsets in the document).
        let at = |rel: usize| text.offset_to_position(start + rel);
        let edit_range = lsp_types::Range {
            start: at(span.start),
            end: at(span.end),
        };
        // After `${`: names of the client variables (kept ones and `@set` lines of this text).
        if let Some(typed) = locus_core::query::vars::completion_prefix(before) {
            let mut names = target.vars.clone();
            for n in locus_core::query::vars::defined_names(&text.to_string()) {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
            let range = lsp_types::Range {
                start: at(cur - typed.len()),
                end: at(cur),
            };
            let items = names
                .into_iter()
                .filter(|n| n.to_lowercase().starts_with(&typed.to_lowercase()))
                .map(|n| CompletionItem {
                    label: n.clone(),
                    kind: Some(CompletionItemKind::VARIABLE),
                    detail: Some(t!("vars.title").into_owned()),
                    text_edit: Some(lsp_types::CompletionTextEdit::Edit(lsp_types::TextEdit {
                        range,
                        new_text: format!("{n}}}"),
                    })),
                    ..Default::default()
                })
                .collect();
            return Task::ready(Ok(CompletionResponse::Array(items)));
        }
        let quote = span.quote;
        // Snippets by prefix (not after `alias.` or inside quotes), replacing the typed word.
        let snippets: Vec<CompletionItem> = if qualifier.is_some() || quote.is_some() {
            Vec::new()
        } else {
            let all = snippet_store().lock().clone();
            let range = lsp_types::Range {
                start: at(span.word_start),
                end: at(span.word_end),
            };
            saved::matching(&all, &prefix)
                .into_iter()
                .map(|s| CompletionItem {
                    label: s.prefix.clone(),
                    kind: Some(CompletionItemKind::SNIPPET),
                    detail: Some(s.description.clone()),
                    text_edit: Some(lsp_types::CompletionTextEdit::Edit(lsp_types::TextEdit {
                        range,
                        new_text: saved::expand(&s.body).0,
                    })),
                    ..Default::default()
                })
                .collect()
        };
        let with_snippets = move |mut items: Vec<CompletionItem>| {
            // Foreign-key suggestions after JOIN / ON stay first: that is what was asked for.
            let fk_on = t!("sq.fk_on").into_owned();
            for i in &mut items {
                if i.text_edit.is_none() {
                    let wrap = quote.filter(|_| wraps_in_quote(i, &fk_on));
                    i.text_edit = Some(lsp_types::CompletionTextEdit::Edit(lsp_types::TextEdit {
                        range: edit_range,
                        new_text: replacement(&i.label, wrap),
                    }));
                }
            }
            let lead = items
                .iter()
                .take_while(|i| {
                    i.detail
                        .as_deref()
                        .is_some_and(|d| d.starts_with("FK ") || d == fk_on)
                })
                .count();
            let mut v: Vec<CompletionItem> = items.drain(..lead).collect();
            v.extend(snippets.iter().cloned());
            v.append(&mut items);
            v
        };
        let Some(conn) = target.conn_id else {
            return Task::ready(Ok(CompletionResponse::Array(with_snippets(Vec::new()))));
        };
        let ask = Ask {
            qualifier,
            quoted,
            prefix,
            stmt,
            before: before_stmt,
            fold: driver.as_ref().map_or(Fold::Keep, |d| d.ident_fold()),
            by_prefix: driver
                .as_ref()
                .and_then(|d| d.catalog())
                .is_some_and(|c| c.prefix_objects()),
        };
        let (items, needs) = self.answer(&conn, &ask);
        let (Some(driver), false) = (driver, needs.is_empty()) else {
            return Task::ready(Ok(CompletionResponse::Array(with_snippets(items))));
        };
        // Missing catalog pieces are fetched in the task, never on the UI thread.
        let cache = self.cache.clone();
        let me = SqlCompletions {
            cache: cache.clone(),
            target: self.target.clone(),
        };
        cx.spawn(async move |_| {
            let items = catalog::settle(&me, &conn, driver, &ask, needs).await;
            Ok(CompletionResponse::Array(with_snippets(items)))
        })
    }

    fn is_completion_trigger(&self, _offset: usize, new_text: &str, _: &mut App) -> bool {
        new_text
            .chars()
            .last()
            .is_some_and(|c| is_word(c) || c == '.' || c.is_whitespace())
    }
}

#[cfg(test)]
mod expect_tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn position_decides_what_comes_first() {
        assert_eq!(expect_of("SELECT * FROM a JOIN ", ""), Expect::Tables);
        assert_eq!(expect_of("select * from ", ""), Expect::Tables);
        assert_eq!(expect_of("UPDATE ", ""), Expect::Tables);
        assert_eq!(expect_of("INSERT INTO ", ""), Expect::Tables);
        assert_eq!(expect_of("SELECT * FROM a JOIN b ON ", ""), Expect::Columns);
        assert_eq!(expect_of("SELECT * FROM a JOIN b", "b"), Expect::Tables);
        assert_eq!(expect_of("SELECT ", ""), Expect::Any);
        assert_eq!(expect_of("SELECT * FROM a", ""), Expect::Any);
    }

    #[::core::prelude::v1::test]
    fn tables_before_schemas_before_keywords() {
        let mk = |l: &str, k| item(l.to_string(), k, None);
        let mut v = [
            mk("SELECT", CompletionItemKind::KEYWORD),
            mk("public", CompletionItemKind::MODULE),
            mk("orders", CompletionItemKind::CLASS),
            mk("v_sales", CompletionItemKind::INTERFACE),
        ];
        v.sort_by_key(|i| rank(Expect::Tables, i));
        let names: Vec<_> = v.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(names, ["orders", "v_sales", "public", "SELECT"]);
    }
}

#[cfg(test)]
mod accept_tests {
    use super::*;

    /// Accepts `label` at the `|` in `doc` the way the editor applies the item's
    /// edit: returns the new text with `|` where the cursor ends up.
    fn accept(doc: &str, label: &str) -> String {
        accept_as(doc, label, true)
    }

    fn accept_as(doc: &str, label: &str, ident: bool) -> String {
        let cursor = doc.find('|').expect("a | marks the cursor");
        let text = doc.replacen('|', "", 1);
        let s = replace_span(&text, cursor);
        let new = replacement(label, s.quote.filter(|_| ident));
        format!("{}{new}|{}", &text[..s.start], &text[s.end..])
    }

    #[::core::prelude::v1::test]
    fn replaces_the_typed_prefix_not_appends() {
        assert_eq!(
            accept("SELECT * FROM stu|", "student"),
            "SELECT * FROM student|"
        );
        assert_eq!(accept("stu|", "student"), "student|");
        assert_eq!(accept("|", "student"), "student|");
        assert_eq!(accept("SELECT |", "student"), "SELECT student|");
    }

    #[::core::prelude::v1::test]
    fn mid_word_takes_the_rest_of_the_identifier() {
        assert_eq!(accept("FROM st|ud WHERE", "student"), "FROM student| WHERE");
        assert_eq!(accept("FROM stu|dent2", "student"), "FROM student|");
    }

    #[::core::prelude::v1::test]
    fn mixed_case_prefix_is_replaced() {
        assert_eq!(accept("FROM StU|", "student"), "FROM student|");
    }

    #[::core::prelude::v1::test]
    fn quoted_identifiers_keep_their_quotes() {
        assert_eq!(accept("FROM \"boo|", "booking"), "FROM \"booking\"|");
        assert_eq!(accept("FROM \"boo|\"", "booking"), "FROM \"booking\"|");
        assert_eq!(accept("FROM \"bo|ok\"", "booking"), "FROM \"booking\"|");
        assert_eq!(accept("FROM `boo|", "booking"), "FROM `booking`|");
        assert_eq!(accept("FROM `boo|`", "booking"), "FROM `booking`|");
        assert_eq!(accept("FROM \"|", "my table"), "FROM \"my table\"|");
    }

    #[::core::prelude::v1::test]
    fn closing_quote_is_not_an_opening_one() {
        // `"a"` is complete; the cursor after it is not inside a quote.
        assert_eq!(accept("FROM \"a\" b|", "bar"), "FROM \"a\" bar|");
        assert_eq!(accept("SELECT \"a\"|", "x"), "SELECT \"a\"x|");
        // Quote count is per line.
        assert_eq!(
            accept("SELECT \"a\n\"bo|", "booking"),
            "SELECT \"a\n\"booking\"|"
        );
    }

    #[::core::prelude::v1::test]
    fn qualified_names_replace_only_the_last_part() {
        assert_eq!(accept("booking.bo|", "booking_id"), "booking.booking_id|");
        assert_eq!(
            accept("\"booking\".\"bo|", "booking_id"),
            "\"booking\".\"booking_id\"|"
        );
        assert_eq!(accept("`db`.`bo|`", "booking"), "`db`.`booking`|");
        assert_eq!(accept("s.na|", "name"), "s.name|");
        assert_eq!(accept("s.|", "name"), "s.name|");
    }

    #[::core::prelude::v1::test]
    fn keywords_and_fk_items_are_not_quoted() {
        let kw = item("GROUP BY".into(), CompletionItemKind::KEYWORD, None);
        assert!(!wraps_in_quote(&kw, "fk"));
        let fk = item(
            "\"a\" ON x".into(),
            CompletionItemKind::CLASS,
            Some("FK a".into()),
        );
        assert!(!wraps_in_quote(&fk, "fk"));
        let col = item("id".into(), CompletionItemKind::FIELD, None);
        assert!(wraps_in_quote(&col, "fk"));
        assert_eq!(accept_as("FROM \"gr|", "GROUP BY", false), "FROM GROUP BY|");
    }

    #[::core::prelude::v1::test]
    fn multibyte_text_stays_on_char_boundaries() {
        assert_eq!(
            accept("SELECT '學生' FROM 學|", "學生表"),
            "SELECT '學生' FROM 學生表|"
        );
        assert_eq!(accept("學生 FROM st|", "student"), "學生 FROM student|");
        assert_eq!(accept("FROM \"學|\"", "學生表"), "FROM \"學生表\"|");
        assert_eq!(accept("FROM 學|生", "學生表"), "FROM 學生表|");
        assert_eq!(accept("é.stu|", "student"), "é.student|");
    }

    #[::core::prelude::v1::test]
    fn end_of_document_and_blank_cursor() {
        assert_eq!(accept("SELECT\nstu|", "student"), "SELECT\nstudent|");
        assert_eq!(accept("a\n|", "SELECT"), "a\nSELECT|");
    }
}

mod catalog;
