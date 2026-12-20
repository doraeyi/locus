//! Drawing of a Structure tab: the section switch, the tables of each
//! section, the DDL editor, and the card header / footer.
use super::*;
use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg};
use gpui_kit::component::input::Editor;
use locus_core::connection::db::{StructForeignKey, TableStructure};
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
    rest_min: f32,
    h: ScrollHandle,
    ln: Hsla,
}

impl Tbl {
    fn new(cols: &Cols, h: ScrollHandle, cx: &App) -> Self {
        let first_w = cols.first().and_then(|c| c.1).unwrap_or(200.);
        let rest_min = cols
            .iter()
            .skip(1)
            .map(|(_, w)| w.unwrap_or(120.))
            .sum::<f32>();
        Self {
            first_w,
            rest_min,
            h,
            ln: crate::shell::theme::tokens(cx).ln,
        }
    }

    /// The scrolled part of a row, moved left by the sideways offset.
    fn rest(&self, cells: Vec<Div>) -> Div {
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

    fn split<E: ParentElement>(&self, base: E, mut cells: Vec<Div>) -> E {
        let rest = cells.split_off(1.min(cells.len()));
        let first = cells.pop().unwrap_or_else(div);
        base.child(
            div()
                .flex_none()
                .w(px(self.first_w))
                .h_full()
                .flex()
                .items_center()
                .border_r_1()
                .border_color(self.ln)
                .child(first.w_full()),
        )
        .child(self.rest(rest))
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
        let cells = cols
            .iter()
            .enumerate()
            .map(|(i, (label, w))| {
                let w = if i + 1 == cols.len() { None } else { *w };
                cell(label.clone(), w, t.tx2, false)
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
                .h(px(H_ROW))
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
                    ),
            )
            .into_any_element()
    }
}

/// A body row being built: cells first, then hover / click like a `div`.
struct Row {
    base: Stateful<Div>,
    cells: Vec<Div>,
    tbl: Tbl,
}

impl Row {
    fn child(mut self, c: Div) -> Self {
        self.cells.push(c);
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
}

fn flag(on: bool, cx: &App) -> String {
    let _ = cx;
    if on { "✓".into() } else { String::new() }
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

    pub(crate) fn render_structure(
        &mut self,
        _window: &mut Window,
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
                    Section::Columns => self.sec_columns(&d, cx),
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

    fn sec_columns(&self, d: &TableStructure, cx: &App) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        if d.columns.is_empty() {
            return self.structure_empty(t!("structure.empty_columns").into_owned(), cx);
        }
        let h = [
            t!("structure.col_name").into_owned(),
            t!("structure.col_type").into_owned(),
            t!("structure.col_nullable").into_owned(),
            t!("structure.col_default").into_owned(),
            t!("structure.col_pk").into_owned(),
            t!("structure.col_auto").into_owned(),
            t!("structure.col_comment").into_owned(),
        ];
        let cs = &d.columns;
        let w = [
            fit(&h[0], cs.iter().map(|c| c.name.as_str()), 280.),
            fit(&h[1], cs.iter().map(|c| c.type_name.as_str()), 260.),
            fit(&h[2], ["✓"], 120.),
            fit(
                &h[3],
                cs.iter().map(|c| c.default.as_deref().unwrap_or("")),
                280.,
            ),
            fit(&h[4], ["✓"], 120.),
            fit(&h[5], ["✓"], 120.),
            fit(
                &h[6],
                cs.iter().map(|c| c.comment.as_deref().unwrap_or("")),
                400.,
            ),
        ];
        let cols: Vec<_> = h.into_iter().zip(w.map(Some)).collect();
        let tb = Tbl::new(&cols, self.hscroll(), cx);
        let mut rows = vec![tb.head(&cols, cx)];
        for (i, c) in d.columns.iter().enumerate() {
            rows.push(
                tb.row(("st-col", i), cx)
                    .child(cell(c.name.clone(), Some(w[0]), t.tx1, false).font_weight(
                        if c.primary_key {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        },
                    ))
                    .child(cell(c.type_name.clone(), Some(w[1]), t.tx2, true))
                    .child(cell(flag(c.nullable, cx), Some(w[2]), t.tx2, false))
                    .child(cell(
                        c.default.clone().unwrap_or_default(),
                        Some(w[3]),
                        t.tx2,
                        true,
                    ))
                    .child(cell(flag(c.primary_key, cx), Some(w[4]), t.tx2, false))
                    .child(cell(flag(c.auto_increment, cx), Some(w[5]), t.tx2, false))
                    .child(cell(
                        c.comment.clone().unwrap_or_default(),
                        None,
                        t.tx3,
                        false,
                    ))
                    .into_any_element(),
            );
        }
        tb.frame("st-columns", rows, cx)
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
            .child({
                let tab = tab.clone();
                btn::ghost("st-add-column")
                    .icon(crate::shell::icons::icon("plus"))
                    .label(t!("add_column.button").to_string())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_add_column(tab.clone(), window, cx)
                    }))
            })
            .child(
                btn::icon("st-refresh", crate::shell::icons::icon("refresh"))
                    .tooltip(t!("structure.refresh").to_string())
                    .accessibility_label(t!("structure.refresh").to_string())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.load_structure(tab2.clone(), true, window, cx)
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
