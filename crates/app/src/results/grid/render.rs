use super::*;
use crate::ui::input;
use gpui_kit::base::ElementExt as _;

impl TableDelegate for ResultGrid {
    fn columns_count(&self, _: &App) -> usize {
        self.rs.columns().len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows_count_all()
    }

    fn column(&self, i: usize, cx: &App) -> Column {
        let zoom = crate::shell::theme::grid_zoom(cx);
        let name = &self.rs.columns()[i].name;
        let mut col = Column::new(
            SharedString::from(format!("c{i}")),
            SharedString::from(name.clone()),
        )
        .width(px(super::zoomed(
            self.widths.get(i).copied().unwrap_or(120.),
            zoom,
        )))
        .resizable(true);
        if self.sortable {
            col = col.sortable();
            if let Some((c, s)) = self.sort
                && c == i
            {
                col = col.sort(s);
            }
        }
        col
    }

    fn perform_sort(
        &mut self,
        col: usize,
        _: ColumnSort,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        if !self.sortable {
            return;
        }
        self.editing = None;
        // Every grid cycles asc -> desc -> none -> asc. The table library picks its own next
        // state (none -> desc -> asc), so ignore it, work the next one out from the sort shown
        // and redraw the header from `column()` next frame.
        let next = next_sort(self.sort.filter(|(c, _)| *c == col).map(|(_, s)| s));
        let table = cx.entity();
        window.defer(cx, move |_, cx| table.update(cx, |t, cx| t.refresh(cx)));
        if let Some(on_sort) = self.on_sort.clone() {
            // Table view: the server sorts (ORDER BY) and the rows come back in that order.
            let order = match (next, self.rs.columns().get(col).map(|c| c.name.clone())) {
                (Some(s), Some(n)) => Some((n, s == ColumnSort::Descending)),
                _ => None,
            };
            self.show_server_order(order.as_ref());
            on_sort(order, window, cx);
            return;
        }
        let Some(sort) = next else {
            self.order = None;
            self.sort = None;
            self.restart_view();
            return;
        };
        let n = self.rs.rows();
        let rs = &self.rs;
        let kind = rs.columns().get(col).map_or(sortcmp::SortKind::Text, |c| {
            sortcmp::sort_kind(&c.type_name)
        });
        let cmp = |a: &u32, b: &u32| {
            sortcmp::cmp_cells(kind, &rs.cell(*a as usize, col), &rs.cell(*b as usize, col))
        };
        let mut order: Vec<u32> = (0..n as u32).collect();
        if sort == ColumnSort::Descending {
            order.sort_by(|a, b| cmp(b, a));
        } else {
            order.sort_by(cmp);
        }
        self.sort = Some((col, sort));
        self.order = Some(order);
        self.restart_view();
    }

    /// Header: column name and, muted, its server type (`id INT`).
    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let menu = self.header_menu(col_ix, cx);
        // Joined result: a lock on a column that cannot be edited, the reason in its tooltip.
        let lock = self.column_reason(col_ix).map(|why| {
            let tip = why.to_string();
            div()
                .id(("th-lock", col_ix))
                .test_support()
                .flex_none()
                .child(
                    crate::shell::icons::icon("lock")
                        .size(px(11.))
                        .text_color(cx.theme().muted_foreground.opacity(0.8)),
                )
                .tooltip(move |w, cx| crate::shell::style::Tip::new(tip.clone()).build(w, cx))
        });
        let theme = cx.theme();
        let (name, ty) = match self.rs.columns().get(col_ix) {
            Some(c) => (c.name.clone(), c.type_name.to_uppercase()),
            None => (String::new(), String::new()),
        };
        h_flex()
            .id(("th", col_ix))
            .test_support()
            .w_full()
            .min_w_0()
            .gap_1()
            .items_center()
            .group(SharedString::from(format!("th{col_ix}")))
            // Right-click: the header's own menu (copy the name). Stopping here keeps
            // the table's row menu (on the whole table) from opening as well.
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |t, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let names: Vec<String> = t
                        .delegate()
                        .rs
                        .columns()
                        .iter()
                        .map(|c| c.name.clone())
                        .collect();
                    let menu =
                        PopupMenu::build(window, cx, move |m, _, _| header_menu(&names, col_ix, m));
                    menu.read(cx).focus_handle(cx).focus(window, cx);
                    t.delegate().up(GridUp::ColMenu(menu, ev.position), cx);
                }),
            )
            .child(
                // Name and type share a baseline (inner row); that row is centred with the icons, the 2 px below lifts it so the cap height is centred.
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .pb(px(2.))
                    .items_baseline()
                    .child(
                        div()
                            .id(("th-name", col_ix))
                            .test_support()
                            .flex_shrink_0()
                            // Room for the type, when there is one (an expression has none).
                            .max_w(relative(if ty.is_empty() { 1. } else { 0.7 }))
                            .truncate()
                            .child(name),
                    )
                    .when(!ty.is_empty(), |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(super::small_text(cx)))
                                .text_color(theme.muted_foreground.opacity(0.8))
                                .child(ty),
                        )
                    }),
            )
            .children(lock)
            .children(menu)
    }

    fn render_header(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        // The table adds the column headers after this: the cell above the row numbers.
        let tk = crate::shell::theme::tokens(cx);
        let table = cx.entity();
        div()
            .id("header")
            // The header is as wide as the table: remember it for `render_last_empty_col`.
            .on_prepaint(move |bounds, _, cx| {
                table.update(cx, |t, cx| {
                    let w = f32::from(bounds.size.width);
                    if (t.delegate().table_w - w).abs() > 0.5 {
                        t.delegate_mut().table_w = w;
                        cx.notify();
                    }
                })
            })
            .child(
                div()
                    .flex_none()
                    .w(px(gutter_w(cx)))
                    .h_full()
                    .border_r_1()
                    .border_color(tk.ln),
            )
    }

    fn render_tr(
        &mut self,
        r: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let theme = cx.theme().clone();
        let tk = crate::shell::theme::tokens(cx);
        // The table adds the cells after this child, so the row number stays at the left
        // edge while the cells scroll sideways.
        let deleted = self
            .source_row(r)
            .is_some_and(|src| self.staged.deleted.contains(&src));
        let tint = if self.row_selected(r) {
            Some(tk.sel)
        } else if deleted {
            Some(theme.danger.opacity(0.14))
        } else if self.source_row(r).is_none() && r < self.rows_count_all() {
            Some(theme.success.opacity(0.14))
        } else {
            None
        };
        // The table sets its hover background on this same element, after ours, so a row
        // background would vanish under the pointer. A layer under the cells keeps the
        // selection, delete and new-row colors visible while hovered.
        div()
            .id(("row", r))
            .relative()
            .when_some(tint, |d, c| d.child(div().absolute().inset_0().bg(c)))
            .when(deleted, |d| d.line_through())
            .child(self.render_gutter(r, cx).test_support())
    }

    fn render_td(
        &mut self,
        r: usize,
        c: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if r >= self.rows_count_all() {
            return div().into_any_element();
        }
        if let Some(CellEdit {
            r: er,
            c: ec,
            input: EditInput::Line(input),
            ..
        }) = &self.editing
            && *er == r
            && *ec == c
        {
            // Context `CellEdit` (for user keymaps); Esc is handled by the shell (`esc_step`).
            // The editor fills the whole cell box (the table's selection frame covers the same rect) and
            // insets its text by `cell padding - border`, so the text does not move when editing starts.
            let pad = gpui_kit::component::Size::default().table_cell_padding();
            let (pl, pr) =
                super::super::cellbox::editor_padding(f32::from(pad.left), f32::from(pad.right));
            return div()
                .key_context("CellEdit")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .border_1()
                // The border is only there to take the same room as the table's selection frame, which
                // paints the visible one over it.
                .border_color(gpui_kit::Hsla::default())
                .pl(px(pl))
                .pr(px(pr))
                .child(input::bare(input).text_size(px(crate::shell::theme::grid_size(cx))))
                .into_any_element();
        }
        let staged = match self.source_row(r) {
            Some(src) => self.staged.cells.get(&(src, c)).cloned(),
            None => self
                .staged
                .new_rows
                .get(r - self.view_rows())
                .and_then(|row| row[c].clone()),
        };
        let theme = cx.theme().clone();
        let content = match &staged {
            Some(None) => null_badge(cx),
            Some(Some(s)) => short(s).into_any_element(),
            None => match self.source_row(r) {
                None => div()
                    .text_color(theme.muted_foreground)
                    .child(t!("grid.default").to_string())
                    .into_any_element(),
                Some(src) => match cell_display(self.rs.cell(src, c)) {
                    Display::Null => null_badge(cx),
                    Display::Text(s) => s.into_any_element(),
                    Display::Binary(h, n) => h_flex()
                        .gap_1()
                        .child(h)
                        .child(
                            div()
                                .text_size(px(super::small_text(cx)))
                                .text_color(theme.muted_foreground)
                                .child(
                                    t!("grid.bytes", n = locus_core::util::fmt::count(n as u64))
                                        .to_string(),
                                ),
                        )
                        .into_any_element(),
                },
            },
        };
        let content = self.with_value_popup(content, r, c, cx);
        let edited = staged.is_some() && self.source_row(r).is_some();
        let in_range = self.in_range(r, c);
        let tk = crate::shell::theme::tokens(cx);
        let active = self.range.is_some_and(|(_, e)| e == (r, c));
        // Range selection: press starts it (Shift extends), drag moves its end.
        let link = self.link_cell(r, c);
        div()
            .id(("cell", r * 4096 + c))
            .group("fk-cell")
            .relative()
            .size_full()
            // One line box centred in the row; the editor centres the same way.
            .flex()
            .items_center()
            .when(edited, |d| d.bg(theme.warning.opacity(0.22)))
            .when(in_range, |d| d.bg(tk.sel))
            // One cell: the table draws its own active-cell frame; ours only marks a range end.
            .when(active && self.range.is_some_and(|(a, e)| a != e), |d| {
                d.border_1().border_color(tk.sel_ring)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |t, ev: &MouseDownEvent, _, cx| {
                    let g = t.delegate_mut();
                    g.clear_row_selection();
                    if ev.modifiers.shift
                        && let Some((a, _)) = g.range
                    {
                        g.range = Some((a, (r, c)));
                    } else {
                        g.range = Some(((r, c), (r, c)));
                    }
                    g.dragging = true;
                    // Ctrl+click on a foreign-key cell opens the referenced row.
                    if ev.modifiers.control
                        && !ev.modifiers.shift
                        && let Some(n) = g.nav_out(r, c).into_iter().next()
                    {
                        g.up(GridUp::Open(n.sql), cx);
                    }
                    g.range_changed(cx);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |t, ev: &MouseMoveEvent, _, cx| {
                let g = t.delegate_mut();
                if g.dragging && ev.pressed_button == Some(MouseButton::Left) {
                    if let Some((a, e)) = g.range
                        && e != (r, c)
                    {
                        g.range = Some((a, (r, c)));
                        g.range_changed(cx);
                        cx.notify();
                    }
                } else if g.dragging {
                    g.dragging = false;
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|t, _, _, _| t.delegate_mut().dragging = false),
            )
            .child(content)
            .when_some(link, |d, link| {
                let (sql, tip) = (link.sql, link.tip);
                d.child(
                    div()
                        .id(("fk-link", r * 4096 + c))
                        .test_support()
                        .absolute()
                        .right(px(2.))
                        .top_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .px(px(3.))
                        .rounded(px(3.))
                        .bg(tk.sel)
                        .text_color(theme.primary)
                        .cursor_pointer()
                        .invisible()
                        .group_hover("fk-cell", |s| s.visible())
                        .tooltip(move |w, cx| {
                            crate::shell::style::Tip::new(tip.clone()).build(w, cx)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |t, _, _, cx| {
                                cx.stop_propagation();
                                t.delegate().up(GridUp::Open(sql.clone()), cx);
                            }),
                        )
                        .child(crate::shell::icons::icon("link").size(px(12.))),
                )
            })
            .into_any_element()
    }

    /// The table's own row menu stays empty: the grid selects cells, so a right click emits
    /// `TableEvent::RightClickedCell` and the query tab opens [`grid_menu`] itself.
    fn context_menu(
        &mut self,
        _: usize,
        menu: gpui_kit::component::menu::PopupMenu,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> gpui_kit::component::menu::PopupMenu {
        menu
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
            .text_color(cx.theme().muted_foreground)
            .child(t!("grid.no_rows").to_string())
    }

    /// The vertical scrollbar floats over the right edge. This column is as wide as its track, so
    /// scrolled fully right the last column ends where the track starts and is never under it.
    ///
    /// The horizontal scrollbar's track spans the whole table, the row-number gutter included,
    /// but the columns scroll in the space right of the gutter. Dragging the thumb to its end
    /// therefore stops [`gutter_w`] short of the true end and leaves the last column that far
    /// under the right panel (or the window edge). When there is something to scroll, the
    /// gutter's width is added here, so the drag reaches the last column too (the wheel then
    /// leaves a wider empty band after it, which hides nothing).
    fn render_last_empty_col(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let gutter = gutter_w(cx);
        let track = gpui_kit::component::scroll::Scrollbar::width();
        let zoom = crate::shell::theme::grid_zoom(cx);
        let columns: f32 = self.widths.iter().map(|w| super::zoomed(*w, zoom)).sum();
        let scrolls = columns + f32::from(track) > self.table_w - gutter;
        div()
            .id("grid-end-gap")
            .test_support()
            .flex_none()
            .w(if scrolls { track + px(gutter) } else { track })
            .h_full()
    }

    fn cell_text(&self, r: usize, c: usize, _: &App) -> String {
        self.value(r, c).unwrap_or_default()
    }
}

impl ResultGrid {
    /// Row number at the left of row `r`: click, Shift+click, Ctrl+click and drag
    /// pick whole rows (`rowsel.rs`). Empty for the filler rows under the last one.
    fn render_gutter(&self, r: usize, cx: &mut Context<TableState<Self>>) -> Stateful<Div> {
        let tk = crate::shell::theme::tokens(cx);
        let cell = div()
            .id(("gutter", r))
            .flex_none()
            .w(px(gutter_w(cx)))
            .h_full()
            .px(px(crate::shell::scale::S3))
            .flex()
            .items_center()
            .justify_end()
            .border_r_1()
            .border_color(tk.ln)
            .text_size(px(super::small_text(cx)))
            .font_family(crate::shell::theme::ui_mono(cx));
        if r >= self.rows_count_all() {
            return cell;
        }
        let selected = self.row_selected(r);
        let label = match self.source_row(r) {
            Some(_) => (self.page.map(|(s, _)| s).unwrap_or(0) + r + 1).to_string(),
            None => "+".into(),
        };
        cell.cursor_pointer()
            .text_color(if selected { tk.tx } else { tk.tx3 })
            .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
            .hover(|d| d.text_color(tk.tx))
            .child(label)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |t, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let ctrl = ev.modifiers.control || ev.modifiers.platform;
                    super::rowsel::pick_row(t, r, ev.modifiers.shift, ctrl, cx);
                    // The table takes the keys (Delete, Ctrl+C) after a row pick too.
                    t.focus_handle(cx).focus(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(move |t, ev: &MouseMoveEvent, _, cx| {
                let g = t.delegate_mut();
                if ev.pressed_button == Some(MouseButton::Left) {
                    if g.drag_row(r) {
                        cx.notify();
                    }
                } else {
                    g.end_row_drag();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|t, _, _, _| t.delegate_mut().end_row_drag()),
            )
    }
}

/// The sort a header click moves a column to: ascending, descending, then none.
fn next_sort(cur: Option<ColumnSort>) -> Option<ColumnSort> {
    match cur {
        None | Some(ColumnSort::Default) => Some(ColumnSort::Ascending),
        Some(ColumnSort::Ascending) => Some(ColumnSort::Descending),
        Some(ColumnSort::Descending) => None,
    }
}

#[cfg(test)]
mod next_sort_tests {
    use super::{ColumnSort, next_sort};

    #[test]
    fn header_clicks_go_ascending_descending_none() {
        assert_eq!(next_sort(None), Some(ColumnSort::Ascending));
        assert_eq!(
            next_sort(Some(ColumnSort::Ascending)),
            Some(ColumnSort::Descending)
        );
        assert_eq!(next_sort(Some(ColumnSort::Descending)), None);
    }
}
