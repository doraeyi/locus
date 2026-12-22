//! Reusable filterable data-type picker (`Input` + caret `Popover` `List`)
//! with PostgreSQL extension and user-defined types loaded asynchronously.

use crate::shell::scale::*;
use crate::shell::*;
use gpui_kit::base::{ElementExt as _, TestTextExt as _};
use gpui_kit::component::IndexPath;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::popover::Popover;
use locus_core::connection::db::{Cell, Driver as _, Outcome, QueryEvent, QueryOptions};
use locus_core::connection::driver::DriverHandle;
use locus_core::query::{alter_columns, column_types};
use locus_core::util::copyfmt::Dialect;
use std::cell::Cell as StdCell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PgTypeKind {
    Base,
    Composite,
    Domain,
    Enum,
    Range,
}

impl PgTypeKind {
    pub(crate) fn from_typtype(s: &str) -> Option<Self> {
        match s.trim() {
            "b" => Some(Self::Base),
            "c" => Some(Self::Composite),
            "d" => Some(Self::Domain),
            "e" => Some(Self::Enum),
            "r" => Some(Self::Range),
            _ => None,
        }
    }

    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Composite => "composite",
            Self::Domain => "domain",
            Self::Enum => "enum",
            Self::Range => "range",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TypeSource {
    Common,
    Extension(String),
    User(PgTypeKind),
}

impl TypeSource {
    pub(crate) fn tag(&self) -> Option<String> {
        match self {
            Self::Common => None,
            Self::Extension(name) => Some(name.clone()),
            Self::User(kind) => Some(kind.tag().to_string()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PickerEntry {
    pub(crate) label: String,
    pub(crate) source: TypeSource,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PickerSection {
    Common,
    Extensions,
    Database,
}

impl PickerSection {
    fn header_key(self) -> &'static str {
        match self {
            Self::Common => "structure.type_sec_common",
            Self::Extensions => "structure.type_sec_extensions",
            Self::Database => "structure.type_sec_database",
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Self::Common => "common",
            Self::Extensions => "extensions",
            Self::Database => "database",
        }
    }

    fn matches(self, source: &TypeSource) -> bool {
        match self {
            Self::Common => matches!(source, TypeSource::Common),
            Self::Extensions => matches!(source, TypeSource::Extension(_)),
            Self::Database => matches!(source, TypeSource::User(_)),
        }
    }
}

pub(crate) struct PickerListDelegate {
    dialect: Dialect,
    all: Vec<PickerEntry>,
    filtered_sections: Vec<(PickerSection, Vec<PickerEntry>)>,
    pub(crate) query: String,
    selected_index: Option<IndexPath>,
    current_value: String,
    item_id: &'static str,
    empty_key: &'static str,
}

impl PickerListDelegate {
    pub(crate) fn new(
        dialect: Dialect,
        items: impl IntoIterator<Item = impl Into<String>>,
        current_value: String,
        item_id: &'static str,
        empty_key: &'static str,
    ) -> Self {
        let all: Vec<PickerEntry> = items
            .into_iter()
            .map(|s| PickerEntry {
                label: s.into(),
                source: TypeSource::Common,
            })
            .collect();
        let mut del = Self {
            dialect,
            all,
            filtered_sections: Vec::new(),
            query: String::new(),
            selected_index: None,
            current_value,
            item_id,
            empty_key,
        };
        del.apply_filter();
        del
    }

    pub(crate) fn set_user_types(&mut self, udts: Vec<PickerEntry>) {
        self.all.retain(|e| matches!(e.source, TypeSource::Common));
        for u in udts {
            if !self.all.iter().any(|e| e.label == u.label) {
                self.all.push(u);
            }
        }
        self.apply_filter();
    }

    pub(crate) fn set_current_value(&mut self, value: String) {
        self.current_value = value;
    }

    pub(crate) fn has_non_common(&self) -> bool {
        self.all
            .iter()
            .any(|e| !matches!(e.source, TypeSource::Common))
    }

    fn apply_filter(&mut self) {
        self.filtered_sections.clear();
        let q = &self.query;
        for sec in [
            PickerSection::Common,
            PickerSection::Extensions,
            PickerSection::Database,
        ] {
            let items: Vec<PickerEntry> = self
                .all
                .iter()
                .filter(|e| sec.matches(&e.source))
                .filter(|e| q.is_empty() || e.label.to_ascii_lowercase().contains(q))
                .cloned()
                .collect();
            if !items.is_empty() {
                self.filtered_sections.push((sec, items));
            }
        }
    }

    pub(crate) fn item(&self, ix: IndexPath) -> Option<&PickerEntry> {
        self.filtered_sections
            .get(ix.section)
            .and_then(|(_, items)| items.get(ix.row))
    }

    pub(crate) fn first_index(&self) -> Option<IndexPath> {
        self.filtered_sections
            .first()
            .filter(|(_, items)| !items.is_empty())
            .map(|_| IndexPath::default())
    }

    fn is_entry_current(&self, entry: &PickerEntry, needle: &str) -> bool {
        let trimmed = needle.trim();
        if trimmed.is_empty() {
            return false;
        }
        alter_columns::same_column_type(self.dialect, &entry.label, trimmed)
    }

    fn position_of_value(&self, value: &str) -> Option<IndexPath> {
        let needle = value.trim();
        if needle.is_empty() {
            return None;
        }
        for (section, (_, items)) in self.filtered_sections.iter().enumerate() {
            if let Some(row) = items.iter().position(|e| self.is_entry_current(e, needle)) {
                return Some(IndexPath::default().section(section).row(row));
            }
        }
        None
    }
}

impl ListDelegate for PickerListDelegate {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.trim().to_ascii_lowercase();
        self.apply_filter();
        Task::ready(())
    }

    fn sections_count(&self, _cx: &App) -> usize {
        self.filtered_sections.len().max(1)
    }

    fn items_count(&self, section: usize, _cx: &App) -> usize {
        self.filtered_sections
            .get(section)
            .map_or(0, |(_, items)| items.len())
    }

    fn render_section_header(
        &mut self,
        section: usize,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<impl IntoElement> {
        if !self.has_non_common() {
            return None;
        }
        let (sec, _) = self.filtered_sections.get(section)?;
        let t = crate::shell::theme::tokens(cx);
        let title = t!(sec.header_key()).to_string();
        Some(
            div()
                .id(SharedString::from(format!("st-type-sec-{}", sec.slug())))
                .test_support()
                .w_full()
                .h(px(24.))
                .px(px(S4))
                .flex()
                .items_center()
                .text_size(px(TX_XS))
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.tx3)
                .child(
                    div()
                        .whitespace_nowrap()
                        .child(title.clone())
                        .test_text(title),
                ),
        )
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let entry = self
            .filtered_sections
            .get(ix.section)
            .and_then(|(_, items)| items.get(ix.row))?;
        let is_current = self.is_entry_current(entry, &self.current_value);
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        let tag_color = t.tx3;
        let tag_text = entry.source.tag();
        let item_id = SharedString::from(format!("{}-{}-{}", self.item_id, ix.section, ix.row));
        let tag_id = SharedString::from(format!("{}-tag-{}-{}", self.item_id, ix.section, ix.row));
        let label_id =
            SharedString::from(format!("{}-label-{}-{}", self.item_id, ix.section, ix.row));
        Some(
            ListItem::new(item_id)
                .accessibility_label(entry.label.clone())
                .confirmed(is_current)
                .rounded(px(R_SM))
                .py(px(S2))
                .px(px(S4))
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .items_center()
                        .gap(px(S2))
                        .child(
                            div()
                                .id(label_id)
                                .test_support()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .font_family(mono)
                                .text_size(px(TX_SM))
                                .truncate()
                                .child(entry.label.clone())
                                .test_text(entry.label.clone()),
                        )
                        .when_some(tag_text, |row, tag| {
                            row.child(
                                div()
                                    .id(tag_id)
                                    .test_support()
                                    .flex_none()
                                    .text_size(px(TX_XS))
                                    .text_color(tag_color)
                                    .child(tag.clone())
                                    .test_text(tag),
                            )
                        })
                        .child(
                            div()
                                .flex_none()
                                .w(px(14.))
                                .h(px(14.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(is_current, |slot| {
                                    slot.child(
                                        Icon::new(IconName::Check).size(px(12.)).text_color(t.tx3),
                                    )
                                }),
                        ),
                ),
        )
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let t = crate::shell::theme::tokens(cx);
        div()
            .w_full()
            .py(px(S6))
            .px(px(S4))
            .text_size(px(TX_SM))
            .text_color(t.tx3)
            .text_center()
            .child(t!(self.empty_key).to_string())
            .into_any_element()
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected_index = ix;
    }
}

pub(crate) fn sync_picker_list(
    list: &Entity<ListState<PickerListDelegate>>,
    current: &str,
    window: &mut Window,
    cx: &mut App,
) {
    list.update(cx, |list, cx| {
        list.delegate_mut().set_current_value(current.to_string());
        if !list.delegate().query.is_empty() {
            list.set_query("", window, cx);
        }
        let match_ix = list
            .delegate()
            .position_of_value(current)
            .or_else(|| list.delegate().first_index());
        list.set_selected_index(match_ix, window, cx);
        if let Some(ix) = match_ix {
            list.scroll_to_item(ix, ScrollStrategy::Center, window, cx);
        }
    });
}

fn cell_text(cell: Cell<'_>) -> Option<std::borrow::Cow<'_, str>> {
    match cell {
        Cell::Null => None,
        Cell::Text(s) => Some(std::borrow::Cow::Borrowed(s)),
        Cell::Bytes(b) => Some(String::from_utf8_lossy(b)),
    }
}

/// Queries PostgreSQL extension and user-defined types once (best effort).
pub(crate) async fn fetch_pg_user_types(driver: &DriverHandle) -> Vec<PickerEntry> {
    let mut h = driver.query(
        column_types::pg_user_types_sql().to_string(),
        QueryOptions::default(),
    );
    let mut out: Vec<PickerEntry> = Vec::new();
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Batch(b) => {
                if b.columns() < 4 {
                    continue;
                }
                for row in 0..b.rows() {
                    let (Some(schema), Some(name), Some(typtype)) = (
                        cell_text(b.cell(row, 0)),
                        cell_text(b.cell(row, 1)),
                        cell_text(b.cell(row, 2)),
                    ) else {
                        continue;
                    };
                    let kind =
                        PgTypeKind::from_typtype(typtype.as_ref()).unwrap_or(PgTypeKind::Base);
                    let ext = cell_text(b.cell(row, 3))
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                    let source = match ext {
                        Some(extname) => TypeSource::Extension(extname),
                        None => TypeSource::User(kind),
                    };
                    let formatted =
                        column_types::format_pg_user_type(schema.as_ref(), name.as_ref(), &|n| {
                            driver.quote_identifier(n)
                        });
                    if !out.iter().any(|e| e.label == formatted) {
                        out.push(PickerEntry {
                            label: formatted,
                            source,
                        });
                    }
                }
            }
            QueryEvent::Finished(Outcome::Failed(_)) | QueryEvent::Finished(Outcome::Cancelled) => {
                return Vec::new();
            }
            QueryEvent::Finished(Outcome::Done { .. }) => break,
            _ => {}
        }
    }
    out
}

/// State of a reusable editable SQL type picker (`Input` + caret `Popover` `List`).
pub(crate) struct TypePickerState {
    pub(crate) input: Entity<InputState>,
    pub(crate) list: Entity<ListState<PickerListDelegate>>,
    pub(crate) pop_open: Rc<StdCell<bool>>,
    pub(crate) picker_w: Rc<StdCell<Pixels>>,
    pub(crate) _list_sub: Rc<Subscription>,
}

impl TypePickerState {
    pub(crate) fn new(
        dialect: Dialect,
        initial: &str,
        cached_udts: Option<&[PickerEntry]>,
        item_id: &'static str,
        empty_key: &'static str,
        on_pick: Option<Rc<dyn Fn(&str, &mut Window, &mut App)>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let initial_owned = initial.to_string();
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial_owned.clone()));
        let list = cx.new(|cx| {
            let mut del = PickerListDelegate::new(
                dialect,
                column_types::common_types(dialect).iter().copied(),
                initial_owned,
                item_id,
                empty_key,
            );
            if let Some(udts) = cached_udts {
                del.set_user_types(udts.to_vec());
            }
            ListState::new(del, window, cx).searchable(true)
        });
        let pop_open = Rc::new(StdCell::new(false));
        let picker_w = Rc::new(StdCell::new(px(220.)));
        let _list_sub = Rc::new(window.subscribe(&list, cx, {
            let input = input.clone();
            let pop_open = pop_open.clone();
            let on_pick = on_pick.clone();
            move |list, ev: &ListEvent, window, cx| {
                if let ListEvent::Confirm(ix) = ev {
                    let chosen = list.read(cx).delegate().item(*ix).map(|e| e.label.clone());
                    if let Some(ty) = chosen {
                        input.update(cx, |s, cx| s.set_value(ty.clone(), window, cx));
                        pop_open.set(false);
                        input.read(cx).focus_handle(cx).focus(window, cx);
                        if let Some(cb) = &on_pick {
                            cb(&ty, window, cx);
                        }
                        cx.refresh_windows();
                    }
                }
            }
        }));
        Self {
            input,
            list,
            pop_open,
            picker_w,
            _list_sub,
        }
    }

    pub(crate) fn value(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub(crate) fn is_menu_open(&self) -> bool {
        self.pop_open.get()
    }

    pub(crate) fn close_menu(&self, window: &mut Window, cx: &mut App) {
        if self.pop_open.replace(false) {
            self.input.read(cx).focus_handle(cx).focus(window, cx);
            cx.refresh_windows();
        }
    }
}

pub(crate) struct TypePickerIds {
    pub(crate) root: &'static str,
    pub(crate) input: &'static str,
    pub(crate) pop: &'static str,
    pub(crate) drop: &'static str,
    pub(crate) menu: &'static str,
}

/// Renders an editable `Input` alongside a filterable caret `Popover` `List`.
pub(crate) fn render_type_picker(
    ids: TypePickerIds,
    state: &TypePickerState,
    compact: bool,
    tooltip: String,
    search_placeholder: String,
    cx: &App,
) -> AnyElement {
    let picker_w = state.picker_w.clone();
    let pop_open = state.pop_open.clone();
    let input = state.input.clone();
    let list = state.list.clone();

    let input_el = if compact {
        Styled::h(Input::new(&state.input), px(H_COMPACT))
            .id(ids.input)
            .px(px(S3))
            .py_0()
            .rounded(px(R_SM))
            .text_size(px(TX_SM))
    } else {
        Input::new(&state.input).id(ids.input).px(px(S5))
    };

    h_flex()
        .id(ids.root)
        .test_support()
        .w_full()
        .gap(px(S1))
        .items_center()
        .on_prepaint(move |bounds, _, _| picker_w.set(bounds.size.width))
        .child(div().flex_1().min_w_0().child(input_el))
        .child(
            Popover::new(ids.pop)
                .anchor(Anchor::TopRight)
                .offset(px(S1))
                .appearance(false)
                .open(state.pop_open.get())
                .track_focus(&list.focus_handle(cx))
                .on_open_change({
                    let pop_open = pop_open.clone();
                    let list = list.clone();
                    let input = input.clone();
                    move |next, window, cx| {
                        pop_open.set(*next);
                        if *next {
                            let cur = input.read(cx).value().to_string();
                            sync_picker_list(&list, &cur, window, cx);
                        }
                        cx.refresh_windows();
                    }
                })
                .trigger(
                    btn::icon(ids.drop, crate::shell::icons::icon("caret-down"))
                        .secondary()
                        .when(compact, |b| b.compact())
                        .when(!state.pop_open.get(), |b| b.tooltip(tooltip.clone()))
                        .accessibility_label(tooltip),
                )
                .content({
                    let list = list.clone();
                    // Extension and database types carry a schema and a source tag.
                    let min_w = if list.read(cx).delegate().has_non_common() {
                        340.
                    } else {
                        220.
                    };
                    let w = state.picker_w.get().max(px(min_w));
                    move |_, _, cx| {
                        v_flex()
                            .id(ids.menu)
                            .test_support()
                            .w(w)
                            .popover_style(cx)
                            .child(
                                List::new(&list)
                                    .search_placeholder(search_placeholder.clone())
                                    .max_h(px(240.))
                                    .paddings(Edges::all(px(S2))),
                            )
                    }
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use locus_core::connection::db::{
        BatchBuilder, ColumnMeta, DbError, ErrorKind, QueryControl, channel, finished,
    };
    use locus_core::connection::store::DbKind;
    use std::prelude::v1::test;
    use std::sync::Arc;

    fn block_on<F: std::future::Future>(fut: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("tokio runtime")
            .block_on(fut)
    }

    struct NoopCtrl;
    impl QueryControl for NoopCtrl {
        fn cancel(&self) {}
    }

    enum StubReply {
        Rows(
            Vec<(
                &'static [u8],
                &'static [u8],
                &'static [u8],
                Option<&'static [u8]>,
            )>,
        ),
        Fail(&'static str),
    }

    struct StubDriver {
        reply: StubReply,
    }

    impl locus_core::connection::db::Driver for StubDriver {
        fn kind(&self) -> &'static str {
            "postgres"
        }

        fn quote_identifier(&self, name: &str) -> String {
            format!("\"{}\"", name.replace('"', "\"\""))
        }

        fn query(&self, _: String, _: QueryOptions) -> locus_core::connection::db::QueryHandle {
            match &self.reply {
                StubReply::Fail(msg) => finished(Outcome::Failed(DbError::new(
                    ErrorKind::Query,
                    (*msg).to_string(),
                ))),
                StubReply::Rows(rows) => {
                    let (sink, handle) = channel(8, Arc::new(NoopCtrl));
                    let cols = vec![
                        ColumnMeta {
                            name: "nspname".into(),
                            type_name: "name".into(),
                            nullable: Some(false),
                            origin: None,
                        },
                        ColumnMeta {
                            name: "typname".into(),
                            type_name: "name".into(),
                            nullable: Some(false),
                            origin: None,
                        },
                        ColumnMeta {
                            name: "typtype".into(),
                            type_name: "char".into(),
                            nullable: Some(false),
                            origin: None,
                        },
                        ColumnMeta {
                            name: "extname".into(),
                            type_name: "name".into(),
                            nullable: Some(true),
                            origin: None,
                        },
                    ];
                    let mut b = BatchBuilder::new(4);
                    for (schema, name, typtype, ext) in rows {
                        b.push(Some(schema));
                        b.push(Some(name));
                        b.push(Some(typtype));
                        b.push(*ext);
                        b.end_row();
                    }
                    let count = rows.len() as u64;
                    let batch = b.finish();
                    std::thread::spawn(move || {
                        let _ = sink.blocking_send(QueryEvent::Started { session_id: 1 });
                        let _ = sink.blocking_send(QueryEvent::Columns(cols));
                        let _ = sink.blocking_send(QueryEvent::Batch(batch));
                        let _ =
                            sink.blocking_send(QueryEvent::Finished(Outcome::Done { rows: count }));
                    })
                    .join()
                    .unwrap();
                    handle
                }
            }
        }

        fn kill_session(&self, _: u64) -> locus_core::connection::db::QueryHandle {
            finished(Outcome::Done { rows: 0 })
        }
    }

    #[test]
    fn fetch_pg_user_types_qualifies_decodes_tags_extensions_and_user_kinds() {
        let driver = DriverHandle::from_driver(
            DbKind::Postgres,
            StubDriver {
                reply: StubReply::Rows(vec![
                    (b"public", b"citext", b"b", Some(b"citext")),
                    (b"public", b"hstore", b"b", Some(b"hstore")),
                    (b"public", b"mood", b"e", None),
                    (b"public", b"user", b"d", None),
                    (b"public", b"MyEnum", b"e", None),
                    (b"sales", b"mood", b"c", None),
                    (b"billing", b"currency", b"r", None),
                    (b"public", b"raw\xfftype", b"b", None),
                ]),
            },
        );
        let got = block_on(fetch_pg_user_types(&driver));
        assert_eq!(
            got,
            vec![
                PickerEntry {
                    label: "citext".into(),
                    source: TypeSource::Extension("citext".into()),
                },
                PickerEntry {
                    label: "hstore".into(),
                    source: TypeSource::Extension("hstore".into()),
                },
                PickerEntry {
                    label: "mood".into(),
                    source: TypeSource::User(PgTypeKind::Enum),
                },
                PickerEntry {
                    label: r#""user""#.into(),
                    source: TypeSource::User(PgTypeKind::Domain),
                },
                PickerEntry {
                    label: r#""MyEnum""#.into(),
                    source: TypeSource::User(PgTypeKind::Enum),
                },
                PickerEntry {
                    label: "sales.mood".into(),
                    source: TypeSource::User(PgTypeKind::Composite),
                },
                PickerEntry {
                    label: "billing.currency".into(),
                    source: TypeSource::User(PgTypeKind::Range),
                },
                PickerEntry {
                    label: "\"raw\u{FFFD}type\"".into(),
                    source: TypeSource::User(PgTypeKind::Base),
                },
            ]
        );
    }

    #[test]
    fn fetch_pg_user_types_returns_empty_on_query_error() {
        let driver = DriverHandle::from_driver(
            DbKind::Postgres,
            StubDriver {
                reply: StubReply::Fail("permission denied"),
            },
        );
        let got = block_on(fetch_pg_user_types(&driver));
        assert!(got.is_empty());
    }

    #[test]
    fn delegate_groups_filters_hides_empty_sections_and_matches_pg_equivalences() {
        let mut del = PickerListDelegate::new(
            Dialect::Postgres,
            ["varchar(255)", "text", "timestamptz"],
            "character varying(255)".into(),
            "it",
            "structure.type_empty",
        );
        assert!(!del.has_non_common());
        assert_eq!(del.filtered_sections.len(), 1);
        assert_eq!(del.filtered_sections[0].0, PickerSection::Common);

        del.set_user_types(vec![
            PickerEntry {
                label: "citext".into(),
                source: TypeSource::Extension("citext".into()),
            },
            PickerEntry {
                label: "mood".into(),
                source: TypeSource::User(PgTypeKind::Enum),
            },
            PickerEntry {
                label: r#""sales"."mood""#.into(),
                source: TypeSource::User(PgTypeKind::Composite),
            },
            PickerEntry {
                label: r#""Mood""#.into(),
                source: TypeSource::User(PgTypeKind::Domain),
            },
        ]);
        assert!(del.has_non_common());
        assert_eq!(del.filtered_sections.len(), 3);
        assert_eq!(del.filtered_sections[0].0, PickerSection::Common);
        assert_eq!(del.filtered_sections[1].0, PickerSection::Extensions);
        assert_eq!(del.filtered_sections[2].0, PickerSection::Database);

        // Tags
        assert_eq!(TypeSource::Common.tag(), None);
        assert_eq!(
            TypeSource::Extension("citext".into()).tag().as_deref(),
            Some("citext")
        );
        assert_eq!(
            TypeSource::User(PgTypeKind::Composite).tag().as_deref(),
            Some("composite")
        );

        // Check/scroll matching treats long PG spelling and redundant quotes as equal.
        assert_eq!(
            del.position_of_value("character varying(255)"),
            Some(IndexPath::default().section(0).row(0))
        );
        assert_eq!(
            del.position_of_value("sales.mood"),
            Some(IndexPath::default().section(2).row(1))
        );
        // `"Mood"` stays distinct from unquoted `mood`.
        assert_eq!(
            del.position_of_value(r#""Mood""#),
            Some(IndexPath::default().section(2).row(2))
        );
        assert_eq!(
            del.position_of_value("mood"),
            Some(IndexPath::default().section(2).row(0))
        );

        // Filtering hides empty sections (`Common` and `Database` hidden when filtering `"citext"`).
        del.query = "citext".into();
        del.apply_filter();
        assert_eq!(del.filtered_sections.len(), 1);
        assert_eq!(del.filtered_sections[0].0, PickerSection::Extensions);

        // Empty query shows all 3 sections again.
        del.query.clear();
        del.apply_filter();
        assert_eq!(del.filtered_sections.len(), 3);
    }
}
