//! Drawing of a Structure tab: the section switch, the tables of each
//! section, the DDL editor, and the card header / footer.
use super::columns_editor::{self, ActiveCellEdit, ColField, EditRow, RowMarker};
use super::type_picker::{self, TypePickerIds, TypePickerState, render_type_picker};
use super::*;
use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Editor;
use locus_core::connection::db::{StructForeignKey, TableStructure};
use locus_core::query::alter_columns::UnsupportedReason;
use locus_core::util::copyfmt::Dialect;
use std::collections::HashMap;
use std::rc::Rc;

const SECTIONS: [(Section, &str); 6] = [
    (Section::Columns, "structure.columns"),
    (Section::Indexes, "structure.indexes"),
    (Section::ForeignKeys, "structure.foreign_keys"),
    (Section::Triggers, "structure.triggers"),
    (Section::Checks, "structure.checks"),
    (Section::Ddl, "structure.ddl"),
];

fn count(st: &TableStructure, s: Section) -> Option<usize> {
    Some(match s {
        Section::Columns => st.columns.len(),
        Section::Indexes => st.indexes.len(),
        Section::ForeignKeys => st.foreign_keys.len() + st.referenced_by.len(),
        Section::Triggers => st.triggers.len(),
        Section::Checks => st.checks.len(),
        Section::Ddl => return None,
    })
}

/// One table cell: fixed width, or the rest of the row when `w` is `None`.
fn cell(text: impl Into<SharedString>, w: Option<f32>, color: Hsla, mono: bool) -> Div {
    let d = div()
        .min_w_0()
        .truncate()
        .px(px(S3))
        .text_color(color)
        .child(text.into());
    let d = if mono { d.font_family("monospace") } else { d };
    match w {
        Some(w) => d.w(px(w)).flex_none(),
        None => d.flex_1(),
    }
}

/// Width that fits the header and the longest value (estimated from
/// character count), capped so one huge value cannot take the whole table.
fn fit<S: AsRef<str>>(header: &str, vals: impl IntoIterator<Item = S>, max: f32) -> f32 {
    let w = |s: &str| -> f32 {
        s.chars()
            .map(|c| if (c as u32) > 0x2E80 { 12.5 } else { 7.3 })
            .sum::<f32>()
    };
    let longest = vals
        .into_iter()
        .map(|s| w(s.as_ref()))
        .fold(w(header), f32::max);
    (longest + S3 * 2. + 6.).clamp(44., max)
}

type Cols = [(String, Option<f32>)];

/// Widths of a structure table: the frozen name column and the narrowest the
/// rest may get before the table scrolls sideways (fixed columns plus a
/// readable width for the flexible last one).
#[derive(Clone)]
struct Tbl {
    first_w: f32,
    tail_w: Option<f32>,
    rest_min: f32,
    h: ScrollHandle,
    ln: Hsla,
}

impl Tbl {
    fn new(cols: &Cols, h: ScrollHandle, cx: &App) -> Self {
        Self::with_tail(cols, None, h, cx)
    }

    fn with_tail(cols: &Cols, tail_w: Option<f32>, h: ScrollHandle, cx: &App) -> Self {
        let first_w = cols.first().and_then(|c| c.1).unwrap_or(200.);
        let end = if tail_w.is_some() {
            cols.len().saturating_sub(1)
        } else {
            cols.len()
        };
        let rest_min = cols[..end]
            .iter()
            .skip(1)
            .map(|(_, w)| w.unwrap_or(100.))
            .sum::<f32>();
        Self {
            first_w,
            tail_w,
            rest_min,
            h,
            ln: crate::shell::theme::tokens(cx).ln,
        }
    }

    /// The scrolled part of a row, moved left by the sideways offset.
    fn rest(&self, cells: Vec<AnyElement>) -> Div {
        div().flex_1().min_w_0().h_full().overflow_hidden().child(
            h_flex()
                .relative()
                .left(self.h.offset().x)
                .h_full()
                .w_full()
                .min_w(px(self.rest_min))
                .items_center()
                .children(cells),
        )
    }

    fn split<E: ParentElement>(&self, base: E, mut cells: Vec<AnyElement>) -> E {
        let tail = self.tail_w.and_then(|tw| {
            let el = cells.pop()?;
            Some((tw, el))
        });
        let rest = cells.split_off(1.min(cells.len()));
        let first = cells
            .into_iter()
            .next()
            .unwrap_or_else(|| div().into_any_element());
        let out = base
            .child(
                div()
                    .flex_none()
                    .w(px(self.first_w))
                    .h_full()
                    .flex()
                    .items_center()
                    .border_r_1()
                    .border_color(self.ln)
                    .child(div().size_full().flex().items_center().child(first)),
            )
            .child(self.rest(rest));
        match tail {
            Some((tw, el)) => out.child(
                div()
                    .flex_none()
                    .w(px(tw))
                    .h_full()
                    .flex()
                    .items_center()
                    .border_l_1()
                    .border_color(self.ln)
                    .child(el),
            ),
            None => out,
        }
    }

    fn head(&self, cols: &Cols, cx: &App) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let base = h_flex()
            .flex_none()
            .h(px(H_ROW))
            .items_center()
            .border_b_1()
            .border_color(t.ln)
            .bg(t.hv)
            .text_size(px(TX_SM))
            .font_weight(FontWeight::MEDIUM);
        let all_sized = cols.iter().all(|(_, w)| w.is_some());
        let cells = cols
            .iter()
            .enumerate()
            .map(|(i, (label, w))| {
                let w = if all_sized && i + 1 == cols.len() {
                    None
                } else {
                    *w
                };
                cell(label.clone(), w, t.tx2, false).into_any_element()
            })
            .collect();
        self.split(base, cells).into_any_element()
    }

    fn row(&self, id: impl Into<ElementId>, cx: &App) -> Row {
        let t = crate::shell::theme::tokens(cx);
        Row {
            base: h_flex()
                .id(id)
                .flex_none()
                .h(px(H_ROW + 1.))
                .items_center()
                .border_b_1()
                .border_color(t.ln)
                .text_size(px(TX_SM))
                .text_color(t.tx1),
            cells: Vec::new(),
            tbl: self.clone(),
        }
    }

    /// The framed table: rows scroll up and down inside the frame, and the
    /// sideways scrollbar sits along its bottom edge, under the scrolled part.
    fn frame(&self, id: &'static str, rows: Vec<AnyElement>, cx: &App) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let h = self.h.clone();
        let wheel = move |ev: &ScrollEvent, window: &mut Window, _: &mut App| {
            let d = ev.delta.pixel_delta(px(20.));
            let dx = if ev.modifiers.shift && d.x == px(0.) {
                d.y
            } else {
                d.x
            };
            if dx == px(0.) {
                return;
            }
            let mut o = h.offset();
            let max = h.max_offset().x;
            o.x = (o.x + dx).clamp(-max, px(0.));
            h.set_offset(o);
            window.refresh();
        };
        v_flex()
            .size_full()
            .rounded(px(6.))
            .border_1()
            .border_color(t.ln)
            .overflow_hidden()
            .on_scroll(wheel)
            .child(
                div()
                    .id(id)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(v_flex().w_full().children(rows)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .h(px(10.))
                    .child(div().flex_none().w(px(self.first_w)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .relative()
                            .child(
                                div()
                                    .id(SharedString::from(format!("{id}-x")))
                                    .size_full()
                                    .overflow_x_scroll()
                                    .track_scroll(&self.h)
                                    .child(div().h(px(1.)).w(px(self.rest_min))),
                            )
                            .child(div().absolute().inset_0().child(
                                gpui_kit::component::scroll::Scrollbar::horizontal(&self.h),
                            )),
                    )
                    .when_some(self.tail_w, |r, tw| r.child(div().flex_none().w(px(tw)))),
            )
            .into_any_element()
    }
}

/// A body row being built: cells first, then hover / click like a `div`.
struct Row {
    base: Stateful<Div>,
    cells: Vec<AnyElement>,
    tbl: Tbl,
}

impl Row {
    fn child(mut self, c: impl IntoElement) -> Self {
        self.cells.push(c.into_any_element());
        self
    }

    fn cursor_pointer(mut self) -> Self {
        self.base = self.base.cursor_pointer();
        self
    }

    fn hover(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.base = self.base.hover(f);
        self
    }

    fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.base = self.base.on_click(f);
        self
    }

    fn into_any_element(self) -> AnyElement {
        self.tbl.split(self.base, self.cells).into_any_element()
    }

    fn into_observed_element(self) -> AnyElement {
        self.tbl
            .split(self.base, self.cells)
            .test_support()
            .into_any_element()
    }
}

fn flag(on: bool, cx: &App) -> String {
    let _ = cx;
    if on { "✓".into() } else { String::new() }
}

fn bar_strike(
    text: impl Into<SharedString>,
    size: f32,
    mono: bool,
    color: Hsla,
    cx: &App,
) -> gpui_kit::base::ObservedTextElement<Div> {
    let text = text.into();
    let d = div()
        .text_size(px(size))
        .line_height(px(crate::shell::bartext::LH_BAR))
        .whitespace_nowrap()
        .line_through()
        .text_color(color);
    let d = if mono {
        d.font_family(cx.theme().mono_font_family.clone())
    } else {
        d
    };
    d.child(text.clone()).test_text(text)
}

fn bar_cell_label(
    text: impl Into<SharedString>,
    size: f32,
    mono: bool,
    color: Hsla,
    cx: &App,
) -> crate::shell::bartext::BarText {
    let text = text.into();
    if mono {
        bar_mono(text, size, cx).text_color(color)
    } else {
        bar_text(text, size, cx).text_color(color)
    }
}

impl QueryTab {
    fn hscroll(&self) -> ScrollHandle {
        self.structure
            .as_ref()
            .map(|s| s.hscroll.clone())
            .unwrap_or_default()
    }

    fn structure_empty(&self, text: String, cx: &App) -> AnyElement {
        crate::query::tab::empty(text, cx)
    }

    pub(crate) fn sync_structure_dirty(&mut self, cx: &mut Context<Self>) {
        let dirty = self.has_structure_changes();
        if self.doc.modified != dirty {
            self.doc.modified = dirty;
            cx.emit(TabEvent::Changed);
        }
    }

    pub(crate) fn structure_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.cancel_structure_cell_edit(window, cx)
    }

    fn focus_structure_cell(
        &mut self,
        row_id: u64,
        field: ColField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing_other = self
            .structure
            .as_ref()
            .and_then(|s| s.editor.editing.as_ref())
            .is_some_and(|e| e.row_id() != row_id || e.field() != field);
        if editing_other {
            self.commit_structure_cell_edit(false, window, cx);
        }
        let Some(s) = self.structure.as_mut() else {
            return;
        };
        s.editor.focused_cell = Some((row_id, field));
        s.grid_focus.focus(window, cx);
        cx.notify();
    }

    fn commit_structure_cell_edit(
        &mut self,
        refocus_grid: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.structure.as_mut() else {
            return;
        };
        let Some(active) = s.editor.editing.take() else {
            return;
        };
        let grid_focus = s.grid_focus.clone();
        match active {
            ActiveCellEdit::Text {
                row_id,
                field,
                input,
                ..
            } => {
                let raw = input.read(cx).value().to_string();
                if let Some(row) = s.editor.rows.iter_mut().find(|r| r.id == row_id) {
                    match field {
                        ColField::Name => row.col.name = raw.trim().to_string(),
                        ColField::Default => {
                            let t = raw.trim();
                            row.col.default_sql = (!t.is_empty()).then(|| t.to_string());
                        }
                        ColField::Comment => {
                            let t = raw.trim();
                            row.col.comment = (!t.is_empty()).then(|| t.to_string());
                        }
                        ColField::Type | ColField::Nullable => {}
                    }
                }
            }
            ActiveCellEdit::Type { row_id, picker, .. } => {
                let raw = picker.value(cx);
                if let Some(row) = s.editor.rows.iter_mut().find(|r| r.id == row_id) {
                    row.col.type_sql = raw.trim().to_string();
                }
            }
        }
        self.sync_structure_dirty(cx);
        if refocus_grid {
            grid_focus.focus(window, cx);
        }
        cx.notify();
    }

    fn cancel_structure_cell_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(s) = self.structure.as_mut() else {
            return false;
        };
        if let Some(ActiveCellEdit::Type { picker, .. }) = &s.editor.editing
            && picker.is_menu_open()
        {
            picker.close_menu(window, cx);
            return true;
        }
        let Some(active) = s.editor.editing.take() else {
            return false;
        };
        let grid_focus = s.grid_focus.clone();
        match active {
            ActiveCellEdit::Text {
                row_id,
                field,
                previous,
                ..
            } => {
                if let Some(row) = s.editor.rows.iter_mut().find(|r| r.id == row_id) {
                    match field {
                        ColField::Name => row.col.name = previous.unwrap_or_default(),
                        ColField::Default => row.col.default_sql = previous,
                        ColField::Comment => row.col.comment = previous,
                        ColField::Type | ColField::Nullable => {}
                    }
                }
            }
            ActiveCellEdit::Type {
                row_id, previous, ..
            } => {
                if let Some(row) = s.editor.rows.iter_mut().find(|r| r.id == row_id) {
                    row.col.type_sql = previous;
                }
            }
        }
        self.sync_structure_dirty(cx);
        grid_focus.focus(window, cx);
        cx.notify();
        true
    }

    pub(crate) fn start_structure_cell_edit(
        &mut self,
        row_id: u64,
        field: ColField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_structure_cell_edit(false, window, cx);
        let Some((dialect, row, disabled, cached_udts, need_udts)) =
            self.structure.as_ref().and_then(|s| {
                let row = s.editor.rows.iter().find(|r| r.id == row_id)?.clone();
                let disabled =
                    row.col.deleted || s.editor.disabled_reason(&row, field, &[]).is_some();
                let need_udts = s.editor.dialect == Dialect::Postgres
                    && s.editor.cached_udts.is_none()
                    && !s.editor.udt_loading;
                Some((
                    s.editor.dialect,
                    row,
                    disabled,
                    s.editor.cached_udts.clone(),
                    need_udts,
                ))
            })
        else {
            return;
        };
        if disabled {
            return;
        }
        if field == ColField::Nullable {
            if let Some(s) = self.structure.as_mut() {
                s.editor.toggle_nullable(row_id);
            }
            self.sync_structure_dirty(cx);
            cx.notify();
            return;
        }

        if field == ColField::Type {
            if need_udts && let Some(driver) = self.driver.clone() {
                if let Some(s) = self.structure.as_mut() {
                    s.editor.udt_loading = true;
                }
                cx.spawn_in(window, async move |this, cx| {
                    let udts = type_picker::fetch_pg_user_types(&driver).await;
                    let _ = this.update(cx, |tab, cx| {
                        let picker_list = tab.structure.as_mut().and_then(|s| {
                            s.editor.udt_loading = false;
                            s.editor.cached_udts = Some(udts.clone());
                            match &s.editor.editing {
                                Some(ActiveCellEdit::Type { picker, .. }) => {
                                    Some(picker.list.clone())
                                }
                                _ => None,
                            }
                        });
                        if let Some(list) = picker_list
                            && !udts.is_empty()
                        {
                            let udts = udts;
                            list.update(cx, |l, cx| {
                                l.delegate_mut().set_user_types(udts);
                                cx.notify();
                            });
                        }
                        cx.notify();
                    });
                })
                .detach();
            }

            let previous = row.col.type_sql.clone();
            let weak_tab = cx.entity().downgrade();
            let on_pick: Rc<dyn Fn(&str, &mut Window, &mut App)> = Rc::new(move |ty, _, cx| {
                let _ = weak_tab.update(cx, |tab, cx| {
                    if let Some(s) = tab.structure.as_mut()
                        && let Some(r) = s.editor.rows.iter_mut().find(|r| r.id == row_id)
                    {
                        r.col.type_sql = ty.to_string();
                    }
                    tab.sync_structure_dirty(cx);
                    cx.notify();
                });
            });
            let picker = TypePickerState::new(
                dialect,
                &previous,
                cached_udts.as_deref(),
                "st-col-type-item",
                "structure.type_empty",
                Some(on_pick),
                window,
                cx,
            );
            let picker_focus_input = picker.input.clone();
            let pop_open = picker.pop_open.clone();
            let picker_list = picker.list.clone();
            let sub = cx.subscribe_in(&picker.input, window, {
                let pop_open = pop_open.clone();
                let picker_list = picker_list.clone();
                move |this, input, ev: &InputEvent, window, cx| match ev {
                    InputEvent::Change => {
                        let val = input.read(cx).value().to_string();
                        if let Some(s) = this.structure.as_mut()
                            && let Some(r) = s.editor.rows.iter_mut().find(|r| r.id == row_id)
                        {
                            r.col.type_sql = val;
                        }
                        this.sync_structure_dirty(cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        if !pop_open.get() {
                            this.commit_structure_cell_edit(true, window, cx);
                        }
                    }
                    InputEvent::Blur => {
                        if pop_open.get() {
                            return;
                        }
                        let pop_open = pop_open.clone();
                        let input_h = input.read(cx).focus_handle(cx);
                        let list_h = picker_list.focus_handle(cx);
                        cx.spawn_in(window, async move |this, cx| {
                            let _ = this.update_in(cx, |this, window, cx| {
                                let still_inside = pop_open.get()
                                    || input_h.contains_focused(window, cx)
                                    || list_h.contains_focused(window, cx);
                                if !still_inside {
                                    this.commit_structure_cell_edit(false, window, cx);
                                }
                            });
                        })
                        .detach();
                    }
                    _ => {}
                }
            });
            picker_focus_input.update(cx, |st, cx| {
                st.focus(window, cx);
                st.select_all(window, cx);
            });
            if let Some(s) = self.structure.as_mut() {
                s.editor.focused_cell = Some((row_id, field));
                s.editor.editing = Some(ActiveCellEdit::Type {
                    row_id,
                    picker,
                    previous,
                    _sub: sub,
                });
            }
            cx.notify();
            return;
        }

        let (initial, previous) = match field {
            ColField::Name => (row.col.name.clone(), Some(row.col.name.clone())),
            ColField::Default => (
                row.col.default_sql.clone().unwrap_or_default(),
                row.col.default_sql.clone(),
            ),
            ColField::Comment => (
                row.col.comment.clone().unwrap_or_default(),
                row.col.comment.clone(),
            ),
            ColField::Type | ColField::Nullable => unreachable!(),
        };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(initial));
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.commit_structure_cell_edit(true, window, cx),
                InputEvent::Blur => this.commit_structure_cell_edit(false, window, cx),
                _ => {}
            },
        );
        input.update(cx, |st, cx| {
            st.focus(window, cx);
            st.select_all(window, cx);
        });
        if let Some(s) = self.structure.as_mut() {
            s.editor.focused_cell = Some((row_id, field));
            s.editor.editing = Some(ActiveCellEdit::Text {
                row_id,
                field,
                input,
                previous,
                _sub: sub,
            });
        }
        cx.notify();
    }

    pub(crate) fn render_structure(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let Some(s) = self.structure.as_ref() else {
            return div().into_any_element();
        };
        let section = s.section;
        let weak = cx.entity().downgrade();
        let ready = if let Load::Ready(d) = &s.data {
            Some(d.clone())
        } else {
            None
        };
        let items: Vec<SegItem> = SECTIONS
            .iter()
            .map(|(sec, key)| {
                let mut label = t!(*key).into_owned();
                if let Some(n) = ready.as_ref().and_then(|d| count(d, *sec)) {
                    label = format!("{label} {n}");
                }
                let weak = weak.clone();
                let sec = *sec;
                SegItem::new(
                    SharedString::from(format!("st-{key}")),
                    label,
                    sec == section,
                    Rc::new(move |_, _, cx| {
                        let _ = weak.update(cx, |tab, cx| {
                            if let Some(s) = tab.structure.as_mut() {
                                s.section = sec;
                                s.hscroll.set_offset(point(px(0.), px(0.)));
                                super::remember_section(&s.r, sec);
                            }
                            cx.notify();
                        });
                    }),
                )
            })
            .collect();
        let body = match (&s.data, section) {
            (Load::Loading, _) => self.structure_empty(t!("structure.loading").into_owned(), cx),
            (Load::Failed(e), _) => {
                self.structure_empty(t!("structure.failed", msg = e.clone()).into_owned(), cx)
            }
            (Load::Ready(d), Section::Ddl) => self.render_ddl(d, cx),
            (Load::Ready(d), sec) => {
                let d = d.clone();
                match sec {
                    Section::Columns => self.sec_columns(&d, window, cx),
                    Section::Indexes => self.sec_indexes(&d, cx),
                    Section::ForeignKeys => self.sec_fks(&d, cx),
                    Section::Triggers => self.sec_triggers(&d, cx),
                    _ => self.sec_checks(&d, cx),
                }
            }
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .px(px(S5))
                    .py(px(S3))
                    .border_b_1()
                    .border_color(t.ln)
                    .child(seg(items, cx)),
            )
            .child(
                // Same left/right inset as the section switcher above, so the
                // table lines up with the tabs instead of running past them.
                div().flex_1().min_h_0().px(px(S5)).py(px(S3)).child(body),
            )
            .into_any_element()
    }

    fn sec_columns(
        &mut self,
        d: &Arc<TableStructure>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dialect = self
            .structure
            .as_ref()
            .map(|s| s.editor.dialect)
            .unwrap_or(Dialect::Mysql);
        if let Some(s) = self.structure.as_mut() {
            s.editor.ensure_seeded(dialect, d);
        }
        let Some(s) = self.structure.as_ref() else {
            return div().into_any_element();
        };
        let t = crate::shell::theme::tokens(cx);
        let grid_focus = s.grid_focus.clone();
        let hscroll = s.hscroll.clone();
        let changes = s.editor.diff();
        let (added_n, modified_n, deleted_n) = s.editor.summary_counts(&changes);
        let pending_total = added_n + modified_n + deleted_n;
        let driver = self.driver.clone();
        let quote_fn = |n: &str| {
            driver
                .as_ref()
                .map(|drv| drv.quote_identifier(n))
                .unwrap_or_else(|| columns_editor::default_quote(dialect, n))
        };
        let plan_res = s.editor.plan(&s.r.schema, &s.r.table, &quote_fn);
        let mut unsup_by_col: HashMap<String, Vec<UnsupportedReason>> = HashMap::new();
        if let Ok(plan) = &plan_res {
            for u in &plan.unsupported {
                unsup_by_col
                    .entry(u.column.clone())
                    .or_default()
                    .push(u.reason.clone());
            }
        }
        let row_err = s.editor.first_row_error();

        let h = [
            t!("structure.col_name").into_owned(),
            t!("structure.col_type").into_owned(),
            t!("structure.col_nullable").into_owned(),
            t!("structure.col_default").into_owned(),
            t!("structure.col_pk").into_owned(),
            t!("structure.col_auto").into_owned(),
            t!("structure.col_comment").into_owned(),
            t!("structure.col_actions").into_owned(),
        ];
        let rows_snapshot: Vec<EditRow> = s.editor.rows.clone();
        let w: [Option<f32>; 8] = [
            Some(
                fit(
                    &h[0],
                    rows_snapshot.iter().map(|r| r.col.name.as_str()),
                    260.,
                )
                .clamp(130., 260.),
            ),
            Some(
                fit(
                    &h[1],
                    rows_snapshot.iter().map(|r| r.col.type_sql.as_str()),
                    260.,
                )
                .clamp(160., 260.),
            ),
            Some(fit(&h[2], ["✓"], 120.).max(64.)),
            Some(
                fit(
                    &h[3],
                    rows_snapshot
                        .iter()
                        .map(|r| r.col.default_sql.as_deref().unwrap_or("")),
                    240.,
                )
                .clamp(110., 240.),
            ),
            Some(fit(&h[4], ["✓"], 120.)),
            Some(fit(&h[5], ["✓"], 120.)),
            None,
            Some(80.),
        ];
        let cols: Vec<_> = h.into_iter().zip(w).collect();
        let tb = Tbl::with_tail(&cols, Some(80.), hscroll, cx);
        let mut table_rows = vec![tb.head(&cols, cx)];

        let row_count = rows_snapshot.len();
        let can_reorder = s.editor.can_reorder_rows();
        let focused_cell = s.editor.focused_cell;

        for (idx, row) in rows_snapshot.iter().enumerate() {
            let row_id = row.id;
            let marker = s.editor.row_marker(row, &changes);
            let bar_color = match marker {
                RowMarker::Added => Some(t.grn),
                RowMarker::Modified => Some(t.yel),
                RowMarker::Deleted => Some(t.red),
                RowMarker::Unchanged => None,
            };
            let orig = s.editor.orig_col(row.col.origin.as_deref());
            let is_pk = orig.is_some_and(|o| o.primary_key);
            let is_auto = orig.is_some_and(|o| o.auto_increment);
            let row_unsup = unsup_by_col
                .get(row.col.name.trim())
                .map(Vec::as_slice)
                .unwrap_or(&[]);

            let render_editable_cell = |field: ColField,
                                        width: Option<f32>,
                                        text: String,
                                        mono: bool,
                                        id_prefix: &'static str,
                                        default_color: Hsla|
             -> AnyElement {
                let disabled_tip = s.editor.disabled_reason(row, field, row_unsup);
                let is_disabled = disabled_tip.is_some() || row.col.deleted;
                let old_val = s.editor.changed_old_value(row, field, &changes);
                let is_changed = old_val.is_some();
                let is_focused = focused_cell == Some((row_id, field));

                let is_editing_this = s
                    .editor
                    .editing
                    .as_ref()
                    .is_some_and(|e| e.row_id() == row_id && e.field() == field);

                let cell_id = SharedString::from(format!("{id_prefix}-{row_id}"));
                let mut d = div()
                    .id(cell_id)
                    .h_full()
                    .min_w_0()
                    .px(px(S3))
                    .flex()
                    .items_center();
                d = match width {
                    Some(px_w) => d.w(px(px_w)).flex_none(),
                    None => d.flex_1(),
                };
                if is_changed && !is_editing_this {
                    d = d.bg(t.yel.opacity(0.10));
                }
                if is_focused && !is_editing_this {
                    d = d.border_1().border_color(t.focus).rounded(px(R_XS));
                }
                let mut cell_tip = None;
                if !is_disabled && !is_editing_this {
                    d = d.cursor_pointer().on_click(cx.listener(
                        move |tab, ev: &ClickEvent, window, cx| {
                            tab.focus_structure_cell(row_id, field, window, cx);
                            if ev.click_count() >= 2 {
                                tab.start_structure_cell_edit(row_id, field, window, cx);
                            }
                        },
                    ));
                } else if !is_editing_this && let Some(ref reason) = disabled_tip {
                    cell_tip = Some(reason.clone());
                }

                if is_editing_this {
                    let editor_el = match s.editor.editing.as_ref() {
                        Some(ActiveCellEdit::Text { input, .. }) => {
                            Styled::h(Input::new(input), px(H_COMPACT))
                                .id("st-col-edit-input")
                                .px(px(S3))
                                .py_0()
                                .rounded(px(R_SM))
                                .text_size(px(TX_SM))
                                .w_full()
                                .into_any_element()
                        }
                        Some(ActiveCellEdit::Type { picker, .. }) => render_type_picker(
                            TypePickerIds {
                                root: "st-col-type-picker",
                                input: "st-col-type-input",
                                pop: "st-col-type-pop",
                                drop: "st-col-type-drop",
                                menu: "st-col-type-menu",
                            },
                            picker,
                            true,
                            t!("structure.type_pick").into_owned(),
                            t!("structure.type_search").into_owned(),
                            cx,
                        ),
                        None => div().into_any_element(),
                    };
                    return d.child(editor_el).test_support().into_any_element();
                }

                let inner: AnyElement = if row.col.deleted {
                    if text.is_empty() {
                        div().into_any_element()
                    } else {
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .child(bar_strike(text, TX_SM, mono, t.tx3, cx))
                            .into_any_element()
                    }
                } else if let Some(old) = old_val {
                    if cell_tip.is_none() {
                        cell_tip = Some(old.clone());
                    }
                    let new_disp = if text.is_empty() {
                        "—".to_string()
                    } else {
                        text
                    };
                    h_flex()
                        .min_w_0()
                        .w_full()
                        .gap(px(S2))
                        .items_center()
                        .overflow_hidden()
                        .child(
                            bar_strike(old, TX_XS, mono, t.tx4, cx)
                                .min_w_0()
                                .flex_shrink(10.)
                                .truncate(),
                        )
                        .child(
                            bar_cell_label(new_disp, TX_SM, mono, t.yel_text, cx)
                                .min_w_0()
                                .flex_shrink(0.1)
                                .truncate(),
                        )
                        .into_any_element()
                } else if text.is_empty() {
                    div().into_any_element()
                } else {
                    let color = if disabled_tip.is_some() {
                        t.tx3
                    } else {
                        default_color
                    };
                    let mut lbl = bar_cell_label(text, TX_SM, mono, color, cx)
                        .min_w_0()
                        .truncate();
                    if field == ColField::Name && is_pk {
                        lbl = lbl.font_weight(FontWeight::SEMIBOLD);
                    }
                    lbl.into_any_element()
                };

                if let Some(tip_text) = cell_tip {
                    d = d.tooltip(crate::shell::style::tip(tip_text));
                }

                d.child(inner).test_support().into_any_element()
            };

            let name_inner = render_editable_cell(
                ColField::Name,
                None,
                row.col.name.clone(),
                false,
                "st-col-name",
                t.tx1,
            );
            let name_cell = h_flex()
                .w(px(w[0].unwrap()))
                .flex_none()
                .h_full()
                .items_center()
                .child(
                    div()
                        .flex_none()
                        .w(px(3.))
                        .h_full()
                        .when_some(bar_color, |b, c| b.bg(c)),
                )
                .child(div().flex_1().min_w_0().h_full().child(name_inner));

            let type_cell = render_editable_cell(
                ColField::Type,
                w[1],
                row.col.type_sql.clone(),
                true,
                "st-col-type",
                t.tx2,
            );

            let null_tip = s.editor.disabled_reason(row, ColField::Nullable, row_unsup);
            let null_disabled = null_tip.is_some() || row.col.deleted;
            let null_changed = row.col.origin.is_some()
                && orig.is_some_and(|o| o.nullable != row.col.nullable)
                && !row.col.deleted;
            let null_cell = h_flex()
                .id(SharedString::from(format!("st-col-null-cell-{row_id}")))
                .w(px(w[2].unwrap()))
                .flex_none()
                .h_full()
                .items_center()
                .justify_center()
                .when(null_changed, |d| d.bg(t.yel.opacity(0.10)))
                .when_some(null_tip, |d, reason| {
                    d.tooltip(crate::shell::style::tip(reason))
                })
                .child(
                    Checkbox::new(SharedString::from(format!("st-col-null-{row_id}")))
                        .checked(row.col.nullable)
                        .disabled(null_disabled)
                        .on_click(cx.listener(move |tab, _: &bool, _, cx| {
                            if null_disabled {
                                return;
                            }
                            if let Some(s) = tab.structure.as_mut() {
                                s.editor.toggle_nullable(row_id);
                            }
                            tab.sync_structure_dirty(cx);
                            cx.notify();
                        })),
                );

            let def_cell = render_editable_cell(
                ColField::Default,
                w[3],
                row.col.default_sql.clone().unwrap_or_default(),
                true,
                "st-col-def",
                t.tx2,
            );
            let pk_cell = cell(flag(is_pk, cx), w[4], t.tx2, false);
            let auto_cell = cell(flag(is_auto, cx), w[5], t.tx2, false);
            let cmt_cell = render_editable_cell(
                ColField::Comment,
                w[6],
                row.col.comment.clone().unwrap_or_default(),
                false,
                "st-col-cmt",
                t.tx3,
            );

            let col_name_copy = row.col.name.clone();
            let can_up = s.editor.can_move_row(idx, -1);
            let can_down = s.editor.can_move_row(idx, 1);
            let row_deleted = row.col.deleted;
            let weak_tab = cx.entity().downgrade();
            let action_cell = h_flex()
                .w(px(w[7].unwrap()))
                .flex_none()
                .h_full()
                .px(px(S2))
                .items_center()
                .justify_end()
                .child(if row_deleted {
                    btn::ghost(SharedString::from(format!("st-col-undo-{row_id}")))
                        .compact()
                        .icon(crate::shell::icons::icon("undo"))
                        .label(t!("structure.undo_delete").to_string())
                        .on_click(cx.listener(move |tab, _, _, cx| {
                            if let Some(s) = tab.structure.as_mut() {
                                s.editor.toggle_deleted(row_id);
                            }
                            tab.sync_structure_dirty(cx);
                            cx.notify();
                        }))
                        .into_any_element()
                } else {
                    btn::icon(
                        SharedString::from(format!("st-col-menu-{row_id}")),
                        crate::shell::icons::icon("more"),
                    )
                    .compact()
                    .tooltip(t!("structure.row_menu_tip").to_string())
                    .dropdown_menu(move |mut menu, _, _| {
                        if can_reorder {
                            let w_up = weak_tab.clone();
                            let w_down = weak_tab.clone();
                            menu = menu
                                .item(
                                    crate::ui::menu::item(
                                        t!("structure.menu_move_up").into_owned(),
                                        Some("chevron-up"),
                                        move |_, cx| {
                                            let _ = w_up.update(cx, |tab, cx| {
                                                if let Some(s) = tab.structure.as_mut() {
                                                    s.editor.move_row(row_id, -1);
                                                }
                                                tab.sync_structure_dirty(cx);
                                                cx.notify();
                                            });
                                        },
                                    )
                                    .disabled(!can_up),
                                )
                                .item(
                                    crate::ui::menu::item(
                                        t!("structure.menu_move_down").into_owned(),
                                        Some("chevron-down"),
                                        move |_, cx| {
                                            let _ = w_down.update(cx, |tab, cx| {
                                                if let Some(s) = tab.structure.as_mut() {
                                                    s.editor.move_row(row_id, 1);
                                                }
                                                tab.sync_structure_dirty(cx);
                                                cx.notify();
                                            });
                                        },
                                    )
                                    .disabled(!can_down),
                                )
                                .separator();
                        }
                        let name_copy = col_name_copy.clone();
                        let w_del = weak_tab.clone();
                        menu.item(crate::ui::menu::item(
                            t!("structure.menu_copy_name").into_owned(),
                            Some("copy"),
                            move |_, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(name_copy.clone()));
                                crate::shell::toast::show(
                                    t!("structure.name_copied").to_string(),
                                    cx,
                                );
                            },
                        ))
                        .separator()
                        .item(crate::ui::menu::danger(
                            t!("structure.menu_delete").into_owned(),
                            Some("trash"),
                            move |_, cx| {
                                let _ = w_del.update(cx, |tab, cx| {
                                    if let Some(s) = tab.structure.as_mut() {
                                        s.editor.toggle_deleted(row_id);
                                    }
                                    tab.sync_structure_dirty(cx);
                                    cx.notify();
                                });
                            },
                        ))
                    })
                    .into_any_element()
                });

            let mut row_el = tb
                .row(SharedString::from(format!("st-col-row-{row_id}")), cx)
                .child(name_cell)
                .child(type_cell)
                .child(null_cell.test_support())
                .child(def_cell)
                .child(pk_cell)
                .child(auto_cell)
                .child(cmt_cell)
                .child(action_cell);
            if row_deleted {
                row_el.base = row_el.base.bg(t.red.opacity(0.05));
            } else if idx + 1 == row_count {
                let _ = idx;
            }
            table_rows.push(row_el.into_observed_element());

            if let Some((err_id, err_msg)) = &row_err
                && *err_id == row_id
            {
                table_rows.push(
                    h_flex()
                        .id(SharedString::from(format!("st-col-err-{row_id}")))
                        .test_support()
                        .flex_none()
                        .h(px(22.))
                        .px(px(S4))
                        .gap(px(S2))
                        .items_center()
                        .bg(t.red.opacity(0.08))
                        .border_b_1()
                        .border_color(t.ln)
                        .child(
                            crate::shell::icons::icon("warn")
                                .size(px(12.))
                                .text_color(t.red_text),
                        )
                        .child(bar_text(err_msg.clone(), TX_XS, cx).text_color(t.red_text))
                        .into_any_element(),
                );
            }
        }

        table_rows.push(
            h_flex()
                .id("st-add-row")
                .test_support()
                .flex_none()
                .h(px(H_ROW))
                .px(px(S4))
                .gap(px(S2))
                .items_center()
                .cursor_pointer()
                .hover(|h| h.bg(t.hv))
                .child(
                    crate::shell::icons::icon("plus")
                        .size(px(14.))
                        .text_color(t.acc_text),
                )
                .child(
                    bar_text(t!("structure.add_column").into_owned(), TX_SM, cx)
                        .text_color(t.acc_text),
                )
                .on_click(cx.listener(|tab, _, window, cx| {
                    tab.commit_structure_cell_edit(false, window, cx);
                    let new_id = tab.structure.as_mut().map(|s| s.editor.append_new_row());
                    tab.sync_structure_dirty(cx);
                    if let Some(id) = new_id {
                        tab.start_structure_cell_edit(id, ColField::Name, window, cx);
                    }
                    cx.notify();
                }))
                .into_any_element(),
        );

        let show_pending = !changes.is_empty() || row_err.is_some();
        let can_view_sql = plan_res.is_ok();
        let can_apply = plan_res.as_ref().is_ok_and(|p| !p.statements.is_empty());

        let pending_bar = show_pending.then(|| {
            let pill = |id: &'static str, text: String, fg: Hsla, bg: Hsla| {
                h_flex()
                    .id(id)
                    .test_support()
                    .h(px(H_BADGE))
                    .px(px(S3))
                    .rounded(px(R_XS))
                    .bg(bg)
                    .items_center()
                    .child(bar_text(text, TX_XS, cx).text_color(fg))
            };
            h_flex()
                .id("st-pending-bar")
                .test_support()
                .flex_none()
                .h(px(36.))
                .px(px(S5))
                .mb(px(S3))
                .gap(px(S3))
                .items_center()
                .rounded(px(R_MD))
                .border_1()
                .border_color(t.ln)
                .bg(t.hv)
                .child(
                    bar_text(
                        t!("structure.pending_count", n = pending_total.to_string()).into_owned(),
                        TX_SM,
                        cx,
                    )
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.tx1),
                )
                .when(added_n > 0, |b| {
                    b.child(pill(
                        "st-pill-added",
                        t!("structure.pill_added", n = added_n.to_string()).into_owned(),
                        t.grn_text,
                        t.grn.opacity(0.14),
                    ))
                })
                .when(modified_n > 0, |b| {
                    b.child(pill(
                        "st-pill-modified",
                        t!("structure.pill_modified", n = modified_n.to_string()).into_owned(),
                        t.yel_text,
                        t.yel.opacity(0.14),
                    ))
                })
                .when(deleted_n > 0, |b| {
                    b.child(pill(
                        "st-pill-deleted",
                        t!("structure.pill_deleted", n = deleted_n.to_string()).into_owned(),
                        t.red_text,
                        t.red.opacity(0.14),
                    ))
                })
                .child(div().flex_1())
                .child(
                    btn::ghost("st-discard")
                        .compact()
                        .label(t!("structure.discard").to_string())
                        .on_click(cx.listener(|tab, _, window, cx| {
                            if let Some(s) = tab.structure.as_mut() {
                                s.editor.reset_from_orig();
                                s.grid_focus.focus(window, cx);
                            }
                            tab.sync_structure_dirty(cx);
                            cx.notify();
                        })),
                )
                .child(
                    btn::secondary("st-view-sql")
                        .compact()
                        .label(t!("structure.view_sql").to_string())
                        .disabled(!can_view_sql)
                        .on_click(cx.listener(|tab, _, window, cx| {
                            tab.commit_structure_cell_edit(false, window, cx);
                            cx.emit(TabEvent::ApplyStructure { read_only: true });
                        })),
                )
                .child(
                    btn::primary("st-apply")
                        .compact()
                        .label(t!("structure.apply").to_string())
                        .disabled(!can_apply)
                        .on_click(cx.listener(|tab, _, window, cx| {
                            tab.commit_structure_cell_edit(false, window, cx);
                            cx.emit(TabEvent::ApplyStructure { read_only: false });
                        })),
                )
        });

        v_flex()
            .id("st-columns-root")
            .size_full()
            .track_focus(&grid_focus)
            .capture_key_down(cx.listener(|tab, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" && tab.cancel_structure_cell_edit(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|tab, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "enter"
                    && let Some(s) = tab.structure.as_ref()
                    && s.editor.editing.is_none()
                    && let Some((row_id, field)) = s.editor.focused_cell
                {
                    tab.start_structure_cell_edit(row_id, field, window, cx);
                    cx.stop_propagation();
                }
            }))
            .children(pending_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(tb.frame("st-columns", table_rows, cx)),
            )
            .into_any_element()
    }

    fn sec_indexes(&self, d: &TableStructure, cx: &App) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        if d.indexes.is_empty() {
            return self.structure_empty(t!("structure.empty_indexes").into_owned(), cx);
        }
        let h = [
            t!("structure.col_name").into_owned(),
            t!("structure.col_columns").into_owned(),
            t!("structure.col_unique").into_owned(),
            t!("structure.col_pk").into_owned(),
            t!("structure.col_type").into_owned(),
        ];
        let xs = &d.indexes;
        let w = [
            fit(&h[0], xs.iter().map(|x| x.name.as_str()), 300.),
            fit(&h[1], xs.iter().map(|x| x.columns.join(", ")), 400.),
            fit(&h[2], ["✓"], 120.),
            fit(&h[3], ["✓"], 120.),
            fit(&h[4], xs.iter().map(|x| x.kind.as_str()), 200.),
        ];
        let cols: Vec<_> = h.into_iter().zip(w.map(Some)).collect();
        let tb = Tbl::new(&cols, self.hscroll(), cx);
        let mut rows = vec![tb.head(&cols, cx)];
        for (i, x) in d.indexes.iter().enumerate() {
            rows.push(
                tb.row(("st-idx", i), cx)
                    .child(cell(x.name.clone(), Some(w[0]), t.tx1, false))
                    .child(cell(x.columns.join(", "), Some(w[1]), t.tx2, true))
                    .child(cell(flag(x.unique, cx), Some(w[2]), t.tx2, false))
                    .child(cell(flag(x.primary, cx), Some(w[3]), t.tx2, false))
                    .child(cell(x.kind.clone(), None, t.tx3, false))
                    .into_any_element(),
            );
        }
        tb.frame("st-indexes", rows, cx)
    }

    fn fk_rows(
        &self,
        tb: &Tbl,
        w: [f32; 5],
        list: &[StructForeignKey],
        incoming: bool,
        base: usize,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let t = crate::shell::theme::tokens(cx);
        let Some(conn_id) = self.structure.as_ref().map(|s| s.r.conn_id.clone()) else {
            return Vec::new();
        };
        list.iter()
            .enumerate()
            .map(|(i, k)| {
                // The table to open on click: the other end of the key.
                let (schema, table) = if incoming {
                    (k.schema.clone(), k.table.clone())
                } else {
                    (k.ref_schema.clone(), k.ref_table.clone())
                };
                let (local, remote) = if incoming {
                    (
                        format!("{}.{}({})", k.schema, k.table, k.columns.join(", ")),
                        k.ref_columns.join(", "),
                    )
                } else {
                    (
                        k.columns.join(", "),
                        format!(
                            "{}.{}({})",
                            k.ref_schema,
                            k.ref_table,
                            k.ref_columns.join(", ")
                        ),
                    )
                };
                let conn = conn_id.clone();
                tb.row(("st-fk", base + i), cx)
                    .cursor_pointer()
                    .hover(|h| h.bg(t.hv))
                    .child(cell(k.name.clone(), Some(w[0]), t.tx1, false))
                    .child(cell(local, Some(w[1]), t.tx2, true))
                    .child(cell(remote, Some(w[2]), t.acc_text, true))
                    .child(cell(k.on_delete.clone(), Some(w[3]), t.tx2, false))
                    .child(cell(k.on_update.clone(), None, t.tx2, false))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(TabEvent::ShowStructure {
                            conn_id: conn.clone(),
                            schema: schema.clone(),
                            table: table.clone(),
                        });
                    }))
                    .into_any_element()
            })
            .collect()
    }

    fn sec_fks(&self, d: &TableStructure, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        if d.foreign_keys.is_empty() && d.referenced_by.is_empty() {
            return self.structure_empty(t!("structure.empty_fks").into_owned(), cx);
        }
        let h = [
            t!("structure.col_name").into_owned(),
            t!("structure.col_columns").into_owned(),
            t!("structure.col_references").into_owned(),
            t!("structure.col_on_delete").into_owned(),
            t!("structure.col_on_update").into_owned(),
        ];
        // Both lists share the columns, so fit them to either end's text.
        let all = || d.foreign_keys.iter().chain(d.referenced_by.iter());
        let ends = |k: &StructForeignKey| {
            [
                k.columns.join(", "),
                format!("{}.{}({})", k.schema, k.table, k.columns.join(", ")),
                k.ref_columns.join(", "),
                format!(
                    "{}.{}({})",
                    k.ref_schema,
                    k.ref_table,
                    k.ref_columns.join(", ")
                ),
            ]
        };
        let end_w = fit(&t!("structure.col_from"), all().flat_map(ends), 420.);
        let w = [
            fit(&h[0], all().map(|k| k.name.as_str()), 300.),
            end_w,
            end_w,
            fit(&h[3], all().map(|k| k.on_delete.as_str()), 160.),
            fit(&h[4], all().map(|k| k.on_update.as_str()), 160.),
        ];
        let cols: Vec<_> = h.into_iter().zip(w.map(Some)).collect();
        let tb = Tbl::new(&cols, self.hscroll(), cx);
        let title = |text: String| {
            div()
                .flex_none()
                .h(px(H_ROW))
                .px(px(S5))
                .flex()
                .items_center()
                .text_size(px(TX_SM))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.tx2)
                .child(text)
        };
        let mut rows: Vec<AnyElement> = Vec::new();
        rows.push(
            title(
                t!(
                    "structure.fk_outgoing",
                    n = d.foreign_keys.len().to_string()
                )
                .into_owned(),
            )
            .into_any_element(),
        );
        rows.push(tb.head(&cols, cx));
        rows.extend(self.fk_rows(&tb, w, &d.foreign_keys, false, 0, cx));
        rows.push(
            title(
                t!(
                    "structure.fk_incoming",
                    n = d.referenced_by.len().to_string()
                )
                .into_owned(),
            )
            .into_any_element(),
        );
        let mut incoming_cols = cols.clone();
        incoming_cols[1].0 = t!("structure.col_from").into_owned();
        incoming_cols[2].0 = t!("structure.col_columns").into_owned();
        rows.push(tb.head(&incoming_cols, cx));
        rows.extend(self.fk_rows(&tb, w, &d.referenced_by, true, 10_000, cx));
        tb.frame("st-fks", rows, cx)
    }

    fn sec_triggers(&self, d: &TableStructure, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        if d.triggers.is_empty() {
            return self.structure_empty(t!("structure.empty_triggers").into_owned(), cx);
        }
        let Some(r) = self.structure.as_ref().map(|s| s.r.clone()) else {
            return div().into_any_element();
        };
        let h = [
            t!("structure.col_name").into_owned(),
            t!("structure.col_event").into_owned(),
        ];
        let xs = &d.triggers;
        let w = [
            fit(&h[0], xs.iter().map(|x| x.name.as_str()), 320.),
            fit(
                &h[1],
                xs.iter().map(|x| x.detail.as_deref().unwrap_or("")),
                400.,
            ),
        ];
        let cols: Vec<_> = h.into_iter().zip(w.map(Some)).collect();
        let tb = Tbl::new(&cols, self.hscroll(), cx);
        let mut rows = vec![tb.head(&cols, cx)];
        for (i, x) in d.triggers.iter().enumerate() {
            let (conn, schema, name) = (r.conn_id.clone(), r.schema.clone(), x.name.clone());
            rows.push(
                tb.row(("st-trg", i), cx)
                    .cursor_pointer()
                    .hover(|h| h.bg(t.hv))
                    .child(cell(x.name.clone(), Some(w[0]), t.acc_text, false))
                    .child(cell(
                        x.detail.clone().unwrap_or_default(),
                        None,
                        t.tx2,
                        false,
                    ))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(TabEvent::OpenTrigger {
                            conn_id: conn.clone(),
                            schema: schema.clone(),
                            name: name.clone(),
                        });
                    }))
                    .into_any_element(),
            );
        }
        tb.frame("st-triggers", rows, cx)
    }

    fn sec_checks(&self, d: &TableStructure, cx: &App) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        if d.checks.is_empty() {
            return self.structure_empty(t!("structure.empty_checks").into_owned(), cx);
        }
        let h = [
            t!("structure.col_name").into_owned(),
            t!("structure.col_expression").into_owned(),
        ];
        let xs = &d.checks;
        let w = [
            fit(&h[0], xs.iter().map(|x| x.name.as_str()), 320.),
            fit(&h[1], xs.iter().map(|x| x.expression.as_str()), 400.),
        ];
        let cols: Vec<_> = h.into_iter().zip(w.map(Some)).collect();
        let tb = Tbl::new(&cols, self.hscroll(), cx);
        let mut rows = vec![tb.head(&cols, cx)];
        for (i, x) in d.checks.iter().enumerate() {
            rows.push(
                tb.row(("st-chk", i), cx)
                    .child(cell(x.name.clone(), Some(w[0]), t.tx1, false))
                    .child(cell(x.expression.clone(), None, t.tx2, true))
                    .into_any_element(),
            );
        }
        tb.frame("st-checks", rows, cx)
    }

    fn render_ddl(&self, _d: &TableStructure, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let Some(s) = self.structure.as_ref() else {
            return div().into_any_element();
        };
        match &s.ddl {
            Load::Failed(e) => {
                self.structure_empty(t!("structure.ddl_failed", msg = e.clone()).into_owned(), cx)
            }
            Load::Loading => self.structure_empty(t!("structure.loading").into_owned(), cx),
            Load::Ready(text) => {
                let text = text.clone();
                let editor = self.editor.read(cx).state.clone();
                // Copy sits as an icon in the top-right corner of the code, like
                // a code block, clear of the vertical scrollbar.
                div()
                    .size_full()
                    .relative()
                    .group("st-ddl")
                    .rounded(px(6.))
                    .border_1()
                    .border_color(t.ln)
                    .overflow_hidden()
                    .child(Editor::new(&editor).bordered(false).h_full())
                    .child(
                        div()
                            .absolute()
                            .top(px(S3))
                            .right(px(S6))
                            .invisible()
                            .group_hover("st-ddl", |s| s.visible())
                            .rounded(px(R_SM))
                            .bg(cx.theme().background)
                            .child(
                                btn::icon("st-copy-ddl", crate::shell::icons::icon("copy"))
                                    .secondary()
                                    .tooltip(t!("structure.copy_ddl").into_owned())
                                    .on_click(move |_, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            text.clone(),
                                        ));
                                        crate::shell::toast::show(
                                            t!("structure.copied").to_string(),
                                            cx,
                                        );
                                    }),
                            ),
                    )
                    .into_any_element()
            }
        }
    }
}

// ---- card header and footer -------------------------------------------------

impl Locus {
    pub(crate) fn render_structure_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let tab = self.active_tab(cx);
        let tr = tab.read(cx);
        let conn = self.active_conn(cx).cloned();
        let col = self.space().accent(cx);
        let chevron = || {
            crate::shell::icons::icon("chevron-right")
                .size(px(10.))
                .text_color(t.tx5)
        };
        let schema = tr
            .structure
            .as_ref()
            .map(|s| s.r.schema.clone())
            .unwrap_or_default();
        let mut crumb = h_flex().flex_1().min_w_0().gap(px(S4)).items_center();
        if let Some(c) = &conn {
            crumb = crumb
                .child(self.conn_badge(c, cx))
                .child(div().flex_none().text_color(t.tx3).child(c.name.clone()))
                .child(chevron());
        }
        crumb = crumb
            .child(div().flex_none().text_color(t.tx3).child(schema))
            .child(chevron())
            .child(
                h_flex()
                    .min_w_0()
                    .gap(px(S3))
                    .items_center()
                    .child(kind_icon(tab_kind(tr)).size(px(14.)).text_color(col))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(TX_MD))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.tx1)
                            .child(tr.display_title(cx)),
                    ),
            );
        let tab2 = tab.clone();
        h_flex()
            .id("card-header")
            .flex_none()
            .h(px(H_TAB + S2))
            .pl(px(S6))
            .pr(px(S5))
            .gap(px(S5))
            .items_center()
            .border_b_1()
            .border_color(t.ln)
            .text_size(px(TX_SM))
            .child(self.sidebar_toggle(cx))
            .child(crumb)
            .child(
                btn::icon("st-refresh", crate::shell::icons::icon("refresh"))
                    .tooltip(t!("structure.refresh").to_string())
                    .accessibility_label(t!("structure.refresh").to_string())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.request_refresh_structure(tab2.clone(), window, cx)
                    })),
            )
            .into_any_element()
    }

    pub(crate) fn render_structure_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let conn = self.active_conn(cx).cloned();
        let left = match &conn {
            Some(c) => {
                let (st, label) = self.conn_state(&c.id, cx);
                h_flex()
                    .gap(px(S6))
                    .items_center()
                    .child(
                        h_flex()
                            .gap(px(S3))
                            .items_center()
                            .text_color(t.tx2)
                            .child(
                                div()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(crate::shell::theme::state_color(st, cx)),
                            )
                            .child(label),
                    )
                    .children(self.conn_version(&c.id))
            }
            None => h_flex().child("—"),
        };
        h_flex()
            .id("status-bar")
            .flex_none()
            .h(px(H_BAR))
            .px(px(S5))
            .gap(px(S6))
            .items_center()
            .border_t_1()
            .border_color(t.ln)
            .bg(t.foot)
            .text_size(px(TX_XS))
            .text_color(t.tx3)
            .whitespace_nowrap()
            .child(left)
            .into_any_element()
    }
}
