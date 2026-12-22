//! Add column (#157): a dialog on the Structure tab that builds the engine's
//! `ALTER TABLE .. ADD COLUMN` (`locus_core::query::add_column`), shows it live,
//! and sends it through the Production gate. The tab reloads when it succeeds.
use super::StructureRef;
use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg_fill};
use crate::shell::*;
use gpui_kit::base::{ElementExt as _, TestTextExt as _};
use gpui_kit::component::IndexPath;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::popover::Popover;
use locus_core::connection::db::{
    Cell, DbError, Driver as _, ErrorKind, Outcome, QueryEvent, QueryOptions,
};
use locus_core::query::add_column::{self as ac, NewColumn, Position};
use locus_core::query::column_types;
use locus_core::util::copyfmt::Dialect;
use std::cell::{Cell as StdCell, RefCell};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pos {
    End,
    First,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PickerEntry {
    label: String,
    is_udt: bool,
}

struct PickerListDelegate {
    all: Vec<PickerEntry>,
    filtered: Vec<PickerEntry>,
    query: String,
    selected_index: Option<IndexPath>,
    current_value: String,
    item_id: &'static str,
    empty_key: &'static str,
    udt_tag_key: &'static str,
}

impl PickerListDelegate {
    fn new(
        items: impl IntoIterator<Item = impl Into<String>>,
        current_value: String,
        item_id: &'static str,
        empty_key: &'static str,
    ) -> Self {
        let all: Vec<PickerEntry> = items
            .into_iter()
            .map(|s| PickerEntry {
                label: s.into(),
                is_udt: false,
            })
            .collect();
        let filtered = all.clone();
        Self {
            all,
            filtered,
            query: String::new(),
            selected_index: None,
            current_value,
            item_id,
            empty_key,
            udt_tag_key: "add_column.udt_tag",
        }
    }

    fn set_user_types(&mut self, udts: Vec<String>) {
        self.all.retain(|e| !e.is_udt);
        for u in udts {
            if !self.all.iter().any(|e| e.label == u) {
                self.all.push(PickerEntry {
                    label: u,
                    is_udt: true,
                });
            }
        }
        self.apply_filter();
    }

    fn set_current_value(&mut self, value: String) {
        self.current_value = value;
    }

    fn apply_filter(&mut self) {
        if self.query.is_empty() {
            self.filtered = self.all.clone();
        } else {
            let q = &self.query;
            self.filtered = self
                .all
                .iter()
                .filter(|e| e.label.to_ascii_lowercase().contains(q))
                .cloned()
                .collect();
        }
    }

    fn item(&self, ix: IndexPath) -> Option<&PickerEntry> {
        self.filtered.get(ix.row)
    }

    fn position_of_value(&self, value: &str) -> Option<IndexPath> {
        let needle = value.trim();
        if needle.is_empty() {
            return None;
        }
        self.filtered
            .iter()
            .position(|e| e.label.eq_ignore_ascii_case(needle))
            .map(|row| IndexPath::default().row(row))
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

    fn items_count(&self, section: usize, _cx: &App) -> usize {
        if section == 0 { self.filtered.len() } else { 0 }
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let entry = self.filtered.get(ix.row)?;
        let is_current = entry.label.eq_ignore_ascii_case(self.current_value.trim());
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        let tag_color = t.tx3;
        let tag_key = self.udt_tag_key;
        Some(
            ListItem::new((self.item_id, ix.row))
                .accessibility_label(entry.label.clone())
                .check_icon(IconName::Check)
                .confirmed(is_current)
                .rounded(px(R_SM))
                .py(px(S2))
                .px(px(S4))
                .child(
                    div()
                        .font_family(mono)
                        .text_size(px(TX_SM))
                        .truncate()
                        .child(entry.label.clone()),
                )
                .when(entry.is_udt, |item| {
                    item.suffix(move |_, _| {
                        div()
                            .text_size(px(TX_XS))
                            .text_color(tag_color)
                            .child(t!(tag_key).to_string())
                    })
                }),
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

fn sync_picker_list(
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
            .or_else(|| (!list.delegate().filtered.is_empty()).then(IndexPath::default));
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

async fn fetch_pg_user_types(driver: &locus_core::connection::driver::DriverHandle) -> Vec<String> {
    let mut h = driver.query(
        column_types::pg_user_types_sql().to_string(),
        QueryOptions::default(),
    );
    let mut out = Vec::new();
    while let Some(ev) = h.next().await {
        match ev {
            QueryEvent::Batch(b) => {
                if b.columns() < 2 {
                    continue;
                }
                for row in 0..b.rows() {
                    let (Some(schema), Some(name)) =
                        (cell_text(b.cell(row, 0)), cell_text(b.cell(row, 1)))
                    else {
                        continue;
                    };
                    let formatted =
                        column_types::format_pg_user_type(schema.as_ref(), name.as_ref(), &|n| {
                            driver.quote_identifier(n)
                        });
                    if !out.contains(&formatted) {
                        out.push(formatted);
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

async fn run_all(
    driver: &locus_core::connection::driver::DriverHandle,
    stmts: Vec<String>,
) -> Result<(), DbError> {
    for sql in stmts {
        let mut h = driver.query(sql, QueryOptions::default());
        while let Some(ev) = h.next().await {
            match ev {
                QueryEvent::Finished(Outcome::Failed(e)) => return Err(e),
                QueryEvent::Finished(Outcome::Cancelled) => {
                    return Err(DbError::new(ErrorKind::Internal, "cancelled"));
                }
                QueryEvent::Finished(_) => break,
                _ => {}
            }
        }
    }
    Ok(())
}

impl Locus {
    /// Opens the Add column dialog for the active Structure tab.
    pub(crate) fn open_add_column(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((r, cols)) = tab.read(cx).structure.as_ref().map(|s| {
            let cols = match &s.data {
                super::Load::Ready(d) => d.columns.iter().map(|c| c.name.clone()).collect(),
                _ => Vec::new(),
            };
            (s.r.clone(), cols)
        }) else {
            return;
        };
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        let dialect = crate::results::ui::dialect_of(Some(&driver));
        let quote: Rc<dyn Fn(&str) -> String> = {
            let d = driver.clone();
            Rc::new(move |n| d.quote_identifier(n))
        };
        let name_in = cx.new(|cx| InputState::new(window, cx).placeholder("new_column"));
        let default_ty = column_types::default_type(dialect);
        let type_in = cx.new(|cx| InputState::new(window, cx).default_value(default_ty));
        let type_list = cx.new(|cx| {
            ListState::new(
                PickerListDelegate::new(
                    column_types::common_types(dialect).iter().copied(),
                    default_ty.to_string(),
                    "ac-type-item",
                    "add_column.type_empty",
                ),
                window,
                cx,
            )
            .searchable(true)
        });
        let pop_open = Rc::new(StdCell::new(false));
        let picker_w = Rc::new(StdCell::new(px(258.)));
        let list_sub = Rc::new(window.subscribe(&type_list, cx, {
            let type_in = type_in.clone();
            let pop_open = pop_open.clone();
            move |list, ev: &ListEvent, window, cx| {
                if let ListEvent::Confirm(ix) = ev {
                    let chosen = list.read(cx).delegate().item(*ix).map(|e| e.label.clone());
                    if let Some(ty) = chosen {
                        type_in.update(cx, |s, cx| s.set_value(ty, window, cx));
                        pop_open.set(false);
                        type_in.read(cx).focus_handle(cx).focus(window, cx);
                        cx.refresh_windows();
                    }
                }
            }
        }));
        if dialect == Dialect::Postgres {
            let weak_list = type_list.downgrade();
            let driver = driver.clone();
            cx.spawn_in(window, async move |_, cx| {
                let udts = fetch_pg_user_types(&driver).await;
                if udts.is_empty() {
                    return;
                }
                let _ = weak_list.update(cx, |list, cx| {
                    list.delegate_mut().set_user_types(udts);
                    cx.notify();
                });
            })
            .detach();
        }
        let default_in = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("add_column.default_ph").to_string())
        });
        let comment_in = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 5));
        let has_cols = !cols.is_empty();
        let after_col = Rc::new(RefCell::new(cols.last().cloned()));
        let after_list = cx.new(|cx| {
            ListState::new(
                PickerListDelegate::new(
                    cols,
                    after_col.borrow().clone().unwrap_or_default(),
                    "ac-after-item",
                    "add_column.after_empty",
                ),
                window,
                cx,
            )
            .searchable(true)
        });
        let after_open = Rc::new(StdCell::new(false));
        let after_w = Rc::new(StdCell::new(px(528.)));
        let after_sub = Rc::new(window.subscribe(&after_list, cx, {
            let after_col = after_col.clone();
            let after_open = after_open.clone();
            move |list, ev: &ListEvent, _window, cx| {
                if let ListEvent::Confirm(ix) = ev {
                    let chosen = list.read(cx).delegate().item(*ix).map(|e| e.label.clone());
                    if let Some(col) = chosen {
                        *after_col.borrow_mut() = Some(col);
                        after_open.set(false);
                        cx.refresh_windows();
                    }
                }
            }
        }));
        let nullable = Rc::new(StdCell::new(true));
        let pos = Rc::new(StdCell::new(Pos::End));
        let first = StdCell::new(true);
        let me = cx.entity().downgrade();
        window.open_pop_dialog(cx, move |dialog, window, cx| {
            let _keep = (&list_sub, &after_sub);
            let t = crate::shell::theme::tokens(cx);
            if first.replace(false) {
                name_in.read(cx).focus_handle(cx).focus(window, cx);
            }
            let v = |s: &Entity<InputState>| s.read(cx).value().to_string();
            let spec = NewColumn {
                name: v(&name_in),
                type_sql: v(&type_in),
                nullable: nullable.get(),
                default_sql: v(&default_in),
                comment: comment_in.read(cx).value().to_string(),
                position: match pos.get() {
                    Pos::End => Position::End,
                    Pos::First => Position::First,
                    Pos::After => match after_col.borrow().as_deref().map(str::trim) {
                        Some(x) if !x.is_empty() => Position::After(x.to_string()),
                        _ => Position::End,
                    },
                },
            };
            let built = ac::statements(dialect, &r.schema, &r.table, &spec, &*quote);
            let preview = match &built {
                Ok(s) => s
                    .iter()
                    .map(|s| format!("{s};"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                Err(ac::Invalid::NoName) => t!("add_column.need_name").into_owned(),
                Err(ac::Invalid::NoType) => t!("add_column.need_type").into_owned(),
            };
            let label = |s: String| div().text_size(px(TX_SM)).text_color(t.tx2).child(s);
            let field = |l: String, id: &'static str, st: &Entity<InputState>| {
                v_flex()
                    .gap(px(S3))
                    .child(label(l))
                    .child(Input::new(st).id(id).px(px(S5)))
            };
            let type_field = v_flex()
                .gap(px(S3))
                .flex_1()
                .min_w_0()
                .child(label(t!("add_column.type").into_owned()))
                .child(
                    h_flex()
                        .id("ac-type-picker")
                        .test_support()
                        .gap(px(S2))
                        .items_center()
                        .on_prepaint({
                            let picker_w = picker_w.clone();
                            move |bounds, _, _| picker_w.set(bounds.size.width)
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&type_in).id("ac-type").px(px(S5))),
                        )
                        .child(
                            Popover::new("ac-type-pop")
                                .anchor(Anchor::TopRight)
                                .offset(px(S1))
                                .appearance(false)
                                .open(pop_open.get())
                                .track_focus(&type_list.focus_handle(cx))
                                .on_open_change({
                                    let pop_open = pop_open.clone();
                                    let type_list = type_list.clone();
                                    let type_in = type_in.clone();
                                    move |next, window, cx| {
                                        pop_open.set(*next);
                                        if *next {
                                            let cur = type_in.read(cx).value().to_string();
                                            sync_picker_list(&type_list, &cur, window, cx);
                                        }
                                        cx.refresh_windows();
                                    }
                                })
                                .trigger(
                                    btn::icon(
                                        "ac-type-drop",
                                        crate::shell::icons::icon("caret-down"),
                                    )
                                    .secondary()
                                    .when(!pop_open.get(), |b| {
                                        b.tooltip(t!("add_column.type_pick").to_string())
                                    })
                                    .accessibility_label(t!("add_column.type_pick").to_string()),
                                )
                                .content({
                                    let type_list = type_list.clone();
                                    let w = picker_w.get().max(px(220.));
                                    move |_, _, cx| {
                                        v_flex()
                                            .id("ac-type-menu")
                                            .test_support()
                                            .w(w)
                                            .popover_style(cx)
                                            .child(
                                                List::new(&type_list)
                                                    .search_placeholder(
                                                        t!("add_column.type_search").to_string(),
                                                    )
                                                    .max_h(px(240.))
                                                    .paddings(Edges::all(px(S2))),
                                            )
                                    }
                                }),
                        ),
                );
            let mut body = v_flex()
                .gap(px(S5))
                .child(
                    h_flex()
                        .id("ac-row-name")
                        .test_support()
                        .gap(px(S5))
                        .child(
                            field(t!("add_column.name").into_owned(), "ac-name", &name_in).flex_1(),
                        )
                        .child(type_field),
                )
                .child(field(
                    t!("add_column.default").into_owned(),
                    "ac-default",
                    &default_in,
                ))
                .child({
                    let n = nullable.clone();
                    // In a row so the checkbox (and its focus ring) hugs its label.
                    h_flex().child(
                        gpui_kit::component::checkbox::Checkbox::new("ac-nullable")
                            .label(t!("add_column.nullable").to_string())
                            .checked(nullable.get())
                            .on_click(move |c: &bool, _, cx| {
                                n.set(*c);
                                cx.refresh_windows();
                            }),
                    )
                });
            if ac::supports_comment(dialect) {
                body = body.child(
                    v_flex()
                        .gap(px(S3))
                        .child(label(t!("add_column.comment").into_owned()))
                        .child(
                            div()
                                .id("ac-comment")
                                .test_support()
                                .child(Textarea::new(&comment_in)),
                        ),
                );
            }
            if ac::supports_position(dialect) {
                let mut segs = Vec::new();
                for (i, (p, l)) in [
                    (Pos::End, t!("add_column.pos_end")),
                    (Pos::First, t!("add_column.pos_first")),
                    (Pos::After, t!("add_column.pos_after")),
                ]
                .into_iter()
                .enumerate()
                {
                    let cell = pos.clone();
                    segs.push(SegItem::new(
                        SharedString::from(format!("ac-pos-{i}")),
                        l.into_owned(),
                        pos.get() == p,
                        Rc::new(move |_, _, cx| {
                            cell.set(p);
                            cx.refresh_windows();
                        }),
                    ));
                }
                let mut row = v_flex()
                    .gap(px(S3))
                    .child(label(t!("add_column.position").into_owned()))
                    .child(seg_fill(segs, cx));
                if pos.get() == Pos::After {
                    let chosen = after_col.borrow().clone().unwrap_or_default();
                    let label_text = if chosen.is_empty() {
                        t!("add_column.after_none").to_string()
                    } else {
                        chosen.clone()
                    };
                    row = row.child(
                        div()
                            .w_full()
                            .on_prepaint({
                                let after_w = after_w.clone();
                                move |bounds, _, _| after_w.set(bounds.size.width)
                            })
                            .child(
                                Popover::new("ac-after-pop")
                                    .anchor(Anchor::TopLeft)
                                    .offset(px(S1))
                                    .appearance(false)
                                    .open(after_open.get() && has_cols)
                                    .track_focus(&after_list.focus_handle(cx))
                                    .trigger_style(StyleRefinement::default().w_full())
                                    .on_open_change({
                                        let after_open = after_open.clone();
                                        let after_list = after_list.clone();
                                        let after_col = after_col.clone();
                                        move |next, window, cx| {
                                            if !has_cols {
                                                after_open.set(false);
                                                return;
                                            }
                                            after_open.set(*next);
                                            if *next {
                                                let cur =
                                                    after_col.borrow().clone().unwrap_or_default();
                                                sync_picker_list(&after_list, &cur, window, cx);
                                            }
                                            cx.refresh_windows();
                                        }
                                    })
                                    .trigger(
                                        btn::secondary("ac-after")
                                            .w_full()
                                            .justify_between()
                                            .label(label_text)
                                            .dropdown_caret(true)
                                            .disabled(!has_cols)
                                            .when(!after_open.get() && has_cols, |b| {
                                                b.tooltip(t!("add_column.after_pick").to_string())
                                            })
                                            .accessibility_label(
                                                t!("add_column.after_pick").to_string(),
                                            ),
                                    )
                                    .content({
                                        let after_list = after_list.clone();
                                        let w = after_w.get().max(px(220.));
                                        move |_, _, cx| {
                                            v_flex()
                                                .id("ac-after-menu")
                                                .test_support()
                                                .w(w)
                                                .popover_style(cx)
                                                .child(
                                                    List::new(&after_list)
                                                        .search_placeholder(
                                                            t!("add_column.after_search")
                                                                .to_string(),
                                                        )
                                                        .max_h(px(240.))
                                                        .paddings(Edges::all(px(S2))),
                                                )
                                        }
                                    }),
                            ),
                    );
                }
                body = body.child(row);
            }
            body = body.child(
                v_flex().gap(px(S3)).child(label("SQL".into())).child(
                    div()
                        .id("ac-preview")
                        .test_support()
                        .px(px(S5))
                        .py(px(S4))
                        .rounded(px(R_MD))
                        .border_1()
                        .border_color(t.ln)
                        .bg(t.hv)
                        .text_size(px(12.))
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(if built.is_ok() { t.tx1 } else { t.tx4 })
                        .whitespace_normal()
                        .child(div().child(preview.clone()).test_text(preview)),
                ),
            );
            let go = built.ok();
            let (me, r, tab) = (me.clone(), r.clone(), tab.clone());
            dialog
                .title(t!("add_column.title", table = r.table.clone()).to_string())
                .w(px(W_DLG_M))
                .child(
                    body.child(
                        h_flex()
                            .gap(px(S4))
                            .items_center()
                            .child(div().flex_1())
                            .child(
                                btn::secondary("ac-cancel")
                                    .label(t!("common.cancel").to_string())
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                btn::primary("ac-ok")
                                    .label(t!("add_column.apply").to_string())
                                    .disabled(go.is_none())
                                    .on_click(move |_, window, cx| {
                                        let Some(stmts) = go.clone() else { return };
                                        window.close_dialog(cx);
                                        let (r, tab) = (r.clone(), tab.clone());
                                        let _ = me.update(cx, |this, cx| {
                                            this.gate_add_column(r, tab, stmts, window, cx)
                                        });
                                    }),
                            ),
                    ),
                )
        });
    }

    fn gate_add_column(
        &mut self,
        r: StructureRef,
        tab: Entity<QueryTab>,
        stmts: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conn) = self.conns.iter().find(|c| c.id == r.conn_id).cloned() else {
            return;
        };
        let preview = stmts.join(";\n");
        let classified = Self::classify_run(&preview);
        let go: crate::prod::Cont = Rc::new(move |wb, window, cx| {
            wb.run_add_column(r.clone(), tab.clone(), stmts.clone(), window, cx)
        });
        self.gate(
            crate::prod::Gated {
                tab: None,
                conn,
                classified,
                preview,
                go,
            },
            window,
            cx,
        );
    }

    fn run_add_column(
        &mut self,
        r: StructureRef,
        tab: Entity<QueryTab>,
        stmts: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = run_all(&driver, stmts).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.after_run(&r.conn_id, cx);
                match res {
                    Ok(()) => {
                        crate::shell::toast::show(t!("add_column.done").to_string(), cx);
                        this.load_structure(tab, true, window, cx);
                    }
                    Err(e) => crate::shell::toast::show(
                        t!("add_column.failed", msg = e.message).to_string(),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::ui_tests::{frame, in_window, locus, text_named};
    use gpui_kit::TestAppContext;
    use gpui_kit::base::test_support::texts;
    use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};
    use locus_core::connection::db::{
        BatchBuilder, ColumnMeta, Driver, ErrorKind, Outcome, QueryControl, QueryEvent,
        QueryHandle, QueryOptions, channel, finished,
    };
    use locus_core::connection::driver::DriverHandle;
    use locus_core::connection::store::{DbKind, Env, SavedConnection};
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
        Rows(Vec<(&'static [u8], &'static [u8])>),
        Fail(&'static str),
    }

    fn text_rows(rows: Vec<(&'static str, &'static str)>) -> StubReply {
        StubReply::Rows(
            rows.into_iter()
                .map(|(s, n)| (s.as_bytes(), n.as_bytes()))
                .collect(),
        )
    }

    struct StubDriver {
        kind: DbKind,
        reply: StubReply,
    }

    impl Driver for StubDriver {
        fn kind(&self) -> &'static str {
            match self.kind {
                DbKind::Mysql => "mysql",
                DbKind::Postgres => "postgres",
                DbKind::Sqlite => "sqlite",
                _ => "stub",
            }
        }

        fn quote_identifier(&self, name: &str) -> String {
            match self.kind {
                DbKind::Mysql => format!("`{}`", name.replace('`', "``")),
                _ => format!("\"{}\"", name.replace('"', "\"\"")),
            }
        }

        fn query(&self, _: String, _: QueryOptions) -> QueryHandle {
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
                    ];
                    let mut b = BatchBuilder::new(2);
                    for (schema, name) in rows {
                        b.push(Some(schema));
                        b.push(Some(name));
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

        fn kill_session(&self, _: u64) -> QueryHandle {
            finished(Outcome::Done { rows: 0 })
        }
    }

    fn conn(id: &str, kind: DbKind) -> SavedConnection {
        SavedConnection {
            kind,
            id: id.into(),
            name: id.into(),
            host: "127.0.0.1".into(),
            port: 3306,
            user: "u".into(),
            database: Some("db".into()),
            tls: Default::default(),
            allow_legacy_certs: false,
            color: None,
            icon: None,
            env: Env::Dev,
            read_only: false,
            ssh: None,
            mcp: None,
        }
    }

    #[test]
    fn fetch_pg_user_types_qualifies_non_public_schemas_quotes_reserved_and_decodes_bytes() {
        let driver = DriverHandle::from_driver(
            DbKind::Postgres,
            StubDriver {
                kind: DbKind::Postgres,
                reply: StubReply::Rows(vec![
                    (b"public", b"mood"),
                    (b"public", b"user"),
                    (b"public", b"MyEnum"),
                    (b"sales", b"mood"),
                    (b"billing", b"currency"),
                    // Non-UTF-8 bytes cause Batch::cell to yield Cell::Bytes.
                    (b"public", b"raw\xfftype"),
                ]),
            },
        );
        let got = block_on(fetch_pg_user_types(&driver));
        assert_eq!(
            got,
            vec![
                "mood",
                r#""user""#,
                r#""MyEnum""#,
                r#""sales"."mood""#,
                r#""billing"."currency""#,
                "\"raw\u{FFFD}type\"",
            ]
        );
    }

    #[test]
    fn fetch_pg_user_types_returns_empty_on_query_error() {
        let driver = DriverHandle::from_driver(
            DbKind::Postgres,
            StubDriver {
                kind: DbKind::Postgres,
                reply: StubReply::Fail("permission denied"),
            },
        );
        let got = block_on(fetch_pg_user_types(&driver));
        assert!(got.is_empty());
    }

    #[gpui_kit::test]
    fn type_picker_filters_selects_and_allows_custom_text(cx: &mut TestAppContext) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![conn("m1", DbKind::Mysql)],
            &["m1"],
            Some("m1"),
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                *l.pool.slot("m1").try_lock().unwrap() = Some(Arc::new(DriverHandle::from_driver(
                    DbKind::Mysql,
                    StubDriver {
                        kind: DbKind::Mysql,
                        reply: text_rows(vec![]),
                    },
                )));
                l.open_structure("m1".into(), "shop".into(), "items".into(), window, cx);
                let tab = l.active_tab(cx).clone();
                l.open_add_column(tab, window, cx);
            });
        });
        for _ in 0..3 {
            frame(cx, h);
        }

        // Default type is prefilled; OK disabled until column name is entered.
        in_window(cx, h, |w, cx| {
            assert_eq!(w.find("ac-type").value(), Some("VARCHAR(255)"));
            assert_eq!(w.find("ac-ok").disabled(), Some(true));
            w.input("price", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert_ne!(w.find("ac-ok").disabled(), Some(true));
            assert!(
                !text_named(
                    w,
                    "ALTER TABLE `shop`.`items` ADD COLUMN `price` VARCHAR(255) NULL;"
                )
                .is_empty(),
                "preview shows default MySQL statement"
            );
            // Open filterable type dropdown, type "dec", and press Enter to pick DECIMAL(10,2).
            w.click("ac-type-drop", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert!(w.try_find("ac-type-menu").is_some(), "dropdown opened");
            w.input("dec", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            w.press("enter", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert!(
                w.try_find("ac-type-menu").is_none(),
                "dropdown closed after picking"
            );
            assert_eq!(w.find("ac-type").value(), Some("DECIMAL(10,2)"));
            assert!(
                !text_named(
                    w,
                    "ALTER TABLE `shop`.`items` ADD COLUMN `price` DECIMAL(10,2) NULL;"
                )
                .is_empty(),
                "preview updated from picked type"
            );

            // Free text: edit the type directly to numeric(12,4).
            let ty = w.find("ac-type").bounds().center();
            w.pointer_down(ty, MouseButton::Left, cx);
            w.pointer_up(ty, MouseButton::Left, cx);
            w.press("ctrl-a", cx);
            w.input("numeric(12,4)", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert_eq!(w.find("ac-type").value(), Some("numeric(12,4)"));
            assert_ne!(w.find("ac-ok").disabled(), Some(true));
            assert!(
                !text_named(
                    w,
                    "ALTER TABLE `shop`.`items` ADD COLUMN `price` numeric(12,4) NULL;"
                )
                .is_empty(),
                "preview accepts custom free-text type"
            );

            // Pressing Escape while the dropdown is open closes only the dropdown,
            // keeping the dialog and custom text intact.
            w.click("ac-type-drop", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert!(w.try_find("ac-type-menu").is_some());
            w.press("escape", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert!(w.try_find("ac-type-menu").is_none(), "dropdown closed");
            assert!(w.try_find("ac-ok").is_some(), "dialog stays open");
            assert_eq!(w.find("ac-type").value(), Some("numeric(12,4)"));

            // Clearing the type disables OK.
            let ty = w.find("ac-type").bounds().center();
            w.pointer_down(ty, MouseButton::Left, cx);
            w.pointer_up(ty, MouseButton::Left, cx);
            w.press("ctrl-a", cx);
            w.press("backspace", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, _| {
            assert_eq!(w.find("ac-ok").disabled(), Some(true));
            let need_ty = t!("add_column.need_type");
            assert!(
                texts(w)
                    .iter()
                    .any(|t| t.visible() && t.text() == need_ty.as_ref()),
                "preview shows need_type validation"
            );
        });
    }

    #[gpui_kit::test]
    fn mysql_multiline_comment_and_after_column_picker(cx: &mut TestAppContext) {
        use locus_core::connection::db::{StructColumn, TableStructure};

        let (h, view) = locus(
            cx,
            1300.,
            vec![conn("m1", DbKind::Mysql)],
            &["m1"],
            Some("m1"),
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                *l.pool.slot("m1").try_lock().unwrap() = Some(Arc::new(DriverHandle::from_driver(
                    DbKind::Mysql,
                    StubDriver {
                        kind: DbKind::Mysql,
                        reply: text_rows(vec![]),
                    },
                )));
                l.open_structure("m1".into(), "shop".into(), "items".into(), window, cx);
                let tab = l.active_tab(cx).clone();
                let col = |name: &str| StructColumn {
                    name: name.into(),
                    type_name: "varchar(255)".into(),
                    nullable: false,
                    default: None,
                    primary_key: false,
                    auto_increment: false,
                    comment: None,
                };
                tab.update(cx, |t, _| {
                    if let Some(s) = t.structure.as_mut() {
                        s.data = crate::structure::Load::Ready(Arc::new(TableStructure {
                            columns: vec![col("id"), col("title"), col("created_at")],
                            ..Default::default()
                        }));
                    }
                });
                l.open_add_column(tab, window, cx);
            });
        });
        for _ in 0..3 {
            frame(cx, h);
        }

        // Enter column name, then enter a multi-line comment with Enter (dialog must stay open).
        in_window(cx, h, |w, cx| {
            w.input("note", cx);
            let comment = w.find("ac-comment").bounds().center();
            w.pointer_down(comment, MouseButton::Left, cx);
            w.pointer_up(comment, MouseButton::Left, cx);
            w.input("line 1", cx);
            w.press("enter", cx);
            w.input("it's line 2", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert!(
                w.try_find("ac-ok").is_some(),
                "Enter in comment does not submit dialog"
            );
            assert!(
                !text_named(
                    w,
                    "ALTER TABLE `shop`.`items` ADD COLUMN `note` VARCHAR(255) NULL COMMENT 'line 1\nit''s line 2';"
                )
                .is_empty(),
                "preview preserves newline and escapes quote in comment"
            );

            // Switch position to After column: defaults to last column (`created_at`).
            w.click("ac-pos-2", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert!(
                !text_named(w, "created_at").is_empty(),
                "ac-after defaults to last column"
            );
            assert!(
                !text_named(
                    w,
                    "ALTER TABLE `shop`.`items` ADD COLUMN `note` VARCHAR(255) NULL COMMENT 'line 1\nit''s line 2' AFTER `created_at`;"
                )
                .is_empty(),
                "preview includes AFTER created_at"
            );

            // Open the column picker, filter for `id`, and confirm.
            w.click("ac-after", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert!(w.try_find("ac-after-menu").is_some(), "after menu opened");
            w.input("id", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            w.press("enter", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, _| {
            assert!(
                w.try_find("ac-after-menu").is_none(),
                "after menu closed after picking"
            );
            assert!(
                !text_named(
                    w,
                    "ALTER TABLE `shop`.`items` ADD COLUMN `note` VARCHAR(255) NULL COMMENT 'line 1\nit''s line 2' AFTER `id`;"
                )
                .is_empty(),
                "preview updated to AFTER `id`"
            );
        });
    }

    #[gpui_kit::test]
    fn postgres_dialog_loads_user_defined_types_async(cx: &mut TestAppContext) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![conn("p1", DbKind::Postgres)],
            &["p1"],
            Some("p1"),
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                *l.pool.slot("p1").try_lock().unwrap() = Some(Arc::new(DriverHandle::from_driver(
                    DbKind::Postgres,
                    StubDriver {
                        kind: DbKind::Postgres,
                        reply: text_rows(vec![
                            ("public", "mood"),
                            ("sales", "status"),
                            ("billing", "currency"),
                        ]),
                    },
                )));
                l.open_structure("p1".into(), "sales".into(), "orders".into(), window, cx);
                let tab = l.active_tab(cx).clone();
                l.open_add_column(tab, window, cx);
            });
        });
        for _ in 0..4 {
            frame(cx, h);
        }
        in_window(cx, h, |w, cx| {
            assert_eq!(w.find("ac-type").value(), Some("varchar(255)"));
            w.input("cur", cx);
            w.click("ac-type-drop", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            assert!(w.try_find("ac-type-menu").is_some());
            w.input("currency", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| {
            w.press("enter", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, _| {
            assert_eq!(w.find("ac-type").value(), Some(r#""billing"."currency""#));
            assert!(
                !text_named(
                    w,
                    r#"ALTER TABLE "sales"."orders" ADD COLUMN "cur" "billing"."currency";"#
                )
                .is_empty(),
                "preview uses schema-qualified Postgres user-defined type"
            );
        });
    }
}
