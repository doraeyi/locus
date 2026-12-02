use super::*;

impl TableDelegate for ResultGrid {
    fn columns_count(&self, _: &App) -> usize {
        self.rs.columns().len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.rows_count_all()
    }

    fn column(&self, i: usize, _: &App) -> Column {
        let name = &self.rs.columns()[i].name;
        let mut col = Column::new(
            SharedString::from(format!("c{i}")),
            SharedString::from(name.clone()),
        )
        .width(px(self.widths.get(i).copied().unwrap_or(120.)))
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
        sort: ColumnSort,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) {
        if !self.sortable {
            return;
        }
        self.editing = None;
        let n = self.rs.rows();
        let rs = &self.rs;
        let key = |r: &u32| match rs.cell(*r as usize, col) {
            Cell::Null => None,
            Cell::Text(s) => Some(s.as_bytes()),
            Cell::Bytes(b) => Some(b),
        };
        let mut order: Vec<u32> = (0..n as u32).collect();
        match sort {
            ColumnSort::Ascending => order.sort_by(|a, b| key(a).cmp(&key(b))),
            ColumnSort::Descending => order.sort_by(|a, b| key(b).cmp(&key(a))),
            _ => {
                self.order = None;
                self.sort = None;
                self.restart_view();
                return;
            }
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
        let theme = cx.theme();
        let (name, ty) = match self.rs.columns().get(col_ix) {
            Some(c) => (c.name.clone(), c.type_name.to_uppercase()),
            None => (String::new(), String::new()),
        };
        h_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .items_center()
            .group(SharedString::from(format!("th{col_ix}")))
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
                            .flex_shrink_0()
                            .max_w(relative(0.7))
                            .truncate()
                            .child(name),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground.opacity(0.8))
                            .child(ty),
                    ),
            )
            .children(menu)
    }

    fn render_tr(
        &mut self,
        r: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let row = div().id(("row", r));
        match self.source_row(r) {
            None => row.bg(theme.success.opacity(0.14)),
            Some(src) if self.staged.deleted.contains(&src) => {
                row.bg(theme.danger.opacity(0.14)).line_through()
            }
            _ => row,
        }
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
        if let Some((er, ec, input, _)) = &self.editing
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
                .child(
                    Input::new(input)
                        .bordered(false)
                        .focus_bordered(false)
                        .appearance(false)
                        // The input's own padding and 32 px height would stack on the cell's.
                        .p_0()
                        .h_auto()
                        .w_full(),
                )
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
                            div().text_xs().text_color(theme.muted_foreground).child(
                                t!("grid.bytes", n = locus_core::util::fmt::count(n as u64))
                                    .to_string(),
                            ),
                        )
                        .into_any_element(),
                },
            },
        };
        let edited = staged.is_some() && self.source_row(r).is_some();
        let in_range = self.in_range(r, c);
        let tk = crate::shell::theme::tokens(cx);
        let active = self.range.is_some_and(|(_, e)| e == (r, c));
        // Range selection: press starts it (Shift extends), drag moves its end.
        let link = self.fk_link_cell(r, c);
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
            .when_some(link, |d, sql| {
                let tip = t!("fk.open_hint").to_string();
                d.child(
                    div()
                        .id(("fk-link", r * 4096 + c))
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
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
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

    fn context_menu(
        &mut self,
        r: usize,
        menu: PopupMenu,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        grid_menu(
            cx.entity().downgrade(),
            r,
            self.right_col,
            self.editable(),
            self.nav_items(r, self.right_col),
            menu,
        )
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
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(t!("grid.no_rows").to_string())
    }

    fn cell_text(&self, r: usize, c: usize, _: &App) -> String {
        self.value(r, c).unwrap_or_default()
    }
}
