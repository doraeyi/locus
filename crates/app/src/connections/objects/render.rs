use super::*;
use crate::ui::input;

/// A row's name: shortened when the panel is narrow, whole once the tree is scrolled sideways.
pub(super) fn name_cell(id: (&'static str, usize), text: String) -> Stateful<Div> {
    div()
        .id(id)
        .flex_initial()
        .min_w(px(60.))
        .max_w(px(NAME_MAX))
        .truncate()
        .child(text)
}

/// The small second column. A status word or two is never cut; longer text gives way first.
pub(super) fn detail_cell(id: (&'static str, usize), text: String) -> Stateful<Div> {
    let short = text.chars().count() <= 16;
    let mut d = div()
        .id(id)
        .max_w(px(DETAIL_MAX))
        .whitespace_nowrap()
        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS));
    if short {
        d.flex_none().child(text)
    } else {
        d.style().flex_shrink = Some(3.);
        d.min_w(px(40.)).truncate().child(text)
    }
}

/// Buttons shown over the right end of a hovered row (group `obj-row-{ix}`), so they take no
/// room from its text. Hover only: visibility changes, never display (gpui-fast panics on that).
pub(super) fn row_actions(ix: usize, buttons: Vec<AnyElement>, cx: &App) -> AnyElement {
    h_flex()
        .id(("obj-actions", ix))
        .absolute()
        .top_0()
        .bottom_0()
        .right_0()
        .pl(px(ROW_GAP))
        .rounded_md()
        .bg(crate::shell::theme::tokens(cx).panel)
        .invisible()
        .group_hover(SharedString::from(format!("obj-row-{ix}")), |s| s.visible())
        .children(buttons)
        .test_support()
        .into_any_element()
}

impl ObjectTree {
    /// A compact row button that asks the shell for `ev`.
    pub(super) fn event_button(
        btn: crate::shell::btn::Btn,
        ev: ObjectsEvent,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        btn.compact()
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(ev.clone());
            }))
            .into_any_element()
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (depth, row) = &self.rows[ix];
        let base = h_flex()
            .id(("obj", ix))
            .w_full()
            .h(px(24.))
            .pl(px(4. + *depth as f32 * INDENT))
            .pr(px(4.))
            .gap(px(ROW_GAP))
            .items_center()
            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
            .rounded_md();
        if matches!(
            row,
            Row::Folder { .. }
                | Row::More { .. }
                | Row::Entry { .. }
                | Row::ConnFolder { .. }
                | Row::Principal(_)
                | Row::Info(_)
                | Row::Search(_)
        ) {
            return self
                .render_extra(ix, base, cx)
                .unwrap_or_else(|| div().into_any_element());
        }
        match row {
            Row::Conn { .. } => self.render_conn_row(ix, base, cx),
            Row::Schema { .. } => self.render_schema_row(ix, base, cx),
            Row::Object { .. } => self.render_object_row(ix, base, cx),
            Row::Column(c) => base
                .child(
                    div()
                        .w(px(12.))
                        .flex_none()
                        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                        .text_color(theme.warning)
                        .child(if c.primary_key {
                            crate::shell::icons::icon("key-round")
                                .size(px(11.))
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        }),
                )
                .child(name_cell(("col-name", ix), c.name.clone()))
                .child(
                    detail_cell(
                        ("col-type", ix),
                        format!("{}{}", c.type_name, if c.nullable { " ?" } else { "" }),
                    )
                    .text_color(theme.muted_foreground),
                )
                .into_any_element(),
            Row::Loading => base
                .text_color(theme.muted_foreground)
                .child(crate::shell::style::spinner(theme.muted_foreground))
                .child(t!("objects.loading").to_string())
                .into_any_element(),
            Row::Error(e) => base
                .text_color(theme.danger)
                .child(
                    div()
                        .truncate()
                        .child(t!("objects.error", msg = e.clone()).to_string()),
                )
                .tooltip(crate::shell::style::tip(e.clone()))
                .into_any_element(),
            Row::Note(n) => base
                .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                .text_color(theme.muted_foreground)
                .child(div().truncate().child(n.clone()))
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    /// Connection row: chevron, name and the hover-only diagram button.
    fn render_conn_row(
        &self,
        ix: usize,
        base: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let chevron = |open: bool| {
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(theme.muted_foreground)
        };
        let Row::Conn {
            id,
            name,
            open,
            connected,
        } = &self.rows[ix].1
        else {
            return div().into_any_element();
        };
        base.group(SharedString::from(format!("obj-row-{ix}")))
            .cursor_pointer()
            .hover(|s| s.bg(theme.background.opacity(0.5)))
            .when(!*connected, |r| r.opacity(0.55))
            .child(chevron(*open))
            .child(
                crate::shell::icons::icon("database")
                    .size(px(NODE_ICON))
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name.clone()),
            )
            // Hover only: visibility changes, never display (gpui-fast panics on that).
            .when(*connected, |r| {
                let conn = id.clone();
                r.child(
                    div()
                        .flex_none()
                        .invisible()
                        .group_hover(SharedString::from(format!("obj-row-{ix}")), |s| s.visible())
                        .child(
                            crate::shell::btn::icon(("conn-diagram", ix), IconName::Network)
                                .compact()
                                .tooltip(t!("erv3.conn_open").to_string())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(ObjectsEvent::OpenConnDiagram(conn.clone()));
                                })),
                        ),
                )
            })
            .on_click(cx.listener(move |t, _, _, cx| t.toggle(ix, cx)))
            .test_support()
            .context_menu({
                let me = cx.entity().downgrade();
                let (conn, connected) = (id.clone(), *connected);
                move |menu: PopupMenu, _, _| {
                    let (me1, c1) = (me.clone(), conn.clone());
                    let menu = menu.item(crate::ui::menu::item(
                        t!("shell.new_query_here").to_string(),
                        Some("query"),
                        move |_, cx| {
                            let _ =
                                me1.update(cx, |_, cx| cx.emit(ObjectsEvent::NewQuery(c1.clone())));
                        },
                    ));
                    if !connected {
                        return menu;
                    }
                    let (me2, c2) = (me.clone(), conn.clone());
                    menu.item(crate::ui::menu::item(
                        t!("erv3.conn_open").to_string(),
                        Some("schema"),
                        move |_, cx| {
                            let _ = me2.update(cx, |_, cx| {
                                cx.emit(ObjectsEvent::OpenConnDiagram(c2.clone()))
                            });
                        },
                    ))
                }
            })
            .into_any_element()
    }

    /// Schema row: chevron, name, diagram button and import menu.
    fn render_schema_row(
        &self,
        ix: usize,
        base: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let chevron = |open: bool| {
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(theme.muted_foreground)
        };
        let Row::Schema {
            conn: conn_of_schema,
            schema,
            open,
        } = &self.rows[ix].1
        else {
            return div().into_any_element();
        };
        base.cursor_pointer()
            .hover(|s| s.bg(theme.background.opacity(0.5)))
            .child(chevron(*open))
            .child(
                crate::shell::icons::icon("layers")
                    .size(px(NODE_ICON))
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(div().flex_1().min_w_0().truncate().child(schema.clone()))
            .child(
                crate::shell::btn::icon(("diagram", ix), IconName::Network)
                    .compact()
                    .tooltip(t!("diagram.open").to_string())
                    .on_click(cx.listener(move |t, _, _, cx| {
                        cx.stop_propagation();
                        if let Some((_, Row::Schema { conn, schema, .. })) = t.rows.get(ix).cloned()
                        {
                            cx.emit(ObjectsEvent::OpenDiagram {
                                conn_id: conn,
                                schema,
                            });
                        }
                    })),
            )
            .on_click(cx.listener(move |t, _, _, cx| t.toggle(ix, cx)))
            .test_support()
            .context_menu({
                let me = cx.entity().downgrade();
                let (c, s) = (conn_of_schema.clone(), schema.clone());
                let conn_name = |id: &str| {
                    self.conns
                        .iter()
                        .find(|x| x.0 == id)
                        .map_or_else(|| id.to_string(), |x| x.1.clone())
                };
                // "Compare structure with …" once a base is picked, on any other schema.
                let base = self
                    .compare_base
                    .clone()
                    .filter(|b| *b != (c.clone(), s.clone()))
                    .map(|b| {
                        let label = t!(
                            "schema_compare.menu_with",
                            schema = b.1,
                            conn = conn_name(&b.0)
                        )
                        .into_owned();
                        (b, label)
                    });
                let base_set = t!(
                    "schema_compare.base_set",
                    schema = s.clone(),
                    conn = conn_name(&c)
                )
                .into_owned();
                move |menu: PopupMenu, _, _| {
                    let (me0, c0) = (me.clone(), c.clone());
                    let (me1, c1, s1) = (me.clone(), c.clone(), s.clone());
                    let (me2, c2, s2) = (me.clone(), c.clone(), s.clone());
                    let base_set = base_set.clone();
                    let mut menu = menu
                        .item(crate::ui::menu::item(
                            t!("shell.new_query_here").to_string(),
                            Some("query"),
                            move |_, cx| {
                                let _ = me0.update(cx, |_, cx| {
                                    cx.emit(ObjectsEvent::NewQuery(c0.clone()))
                                });
                            },
                        ))
                        .separator()
                        .item(crate::ui::menu::item(
                            t!("imp.menu_new").to_string(),
                            Some("table"),
                            move |_, cx| {
                                let _ = me1.update(cx, |_, cx| {
                                    cx.emit(ObjectsEvent::ImportInto {
                                        conn_id: c1.clone(),
                                        schema: s1.clone(),
                                        table: None,
                                    })
                                });
                            },
                        ))
                        .separator()
                        .item(crate::ui::menu::item(
                            t!("schema_compare.menu_base").to_string(),
                            Some("layers"),
                            move |_, cx| {
                                let _ = me2.update(cx, |t, cx| {
                                    t.compare_base = Some((c2.clone(), s2.clone()));
                                    crate::shell::toast::show(base_set.clone(), cx);
                                    cx.notify();
                                });
                            },
                        ));
                    if let Some((a, label)) = base.clone() {
                        let (me3, b) = (me.clone(), (c.clone(), s.clone()));
                        menu = menu.item(crate::ui::menu::item(
                            label,
                            Some("table-properties"),
                            move |_, cx| {
                                let _ = me3.update(cx, |_, cx| {
                                    cx.emit(ObjectsEvent::CompareSchemas {
                                        a: a.clone(),
                                        b: b.clone(),
                                    })
                                });
                            },
                        ));
                    }
                    menu
                }
            })
            .into_any_element()
    }

    /// Table or view row with its hover buttons and context menu.
    fn render_object_row(
        &self,
        ix: usize,
        base: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let chevron = |open: bool| {
            Icon::new(if open {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(theme.muted_foreground)
        };
        let Row::Object {
            conn,
            schema,
            obj,
            open,
        } = &self.rows[ix].1
        else {
            return div().into_any_element();
        };
        let Some(sel) = selection::row_sel(&self.rows[ix].1) else {
            return div().into_any_element();
        };
        let selected = self.selected.as_ref() == Some(&sel);
        let editing = self.edit.as_ref().filter(|e| e.sel == sel);
        let tk = crate::shell::theme::tokens(cx);
        let can_rename = self.can_rename(conn, obj.kind);
        let menu = Self::table_menu(&sel, can_rename, cx.entity().downgrade());
        let mut actions = vec![Self::event_button(
            crate::shell::btn::icon(
                ("structure", ix),
                crate::shell::icons::icon("table-properties"),
            )
            .tooltip(t!("structure.open").to_string()),
            ObjectsEvent::ShowStructure {
                conn_id: conn.clone(),
                schema: schema.clone(),
                table: obj.name.clone(),
            },
            cx,
        )];
        // A view has no foreign keys: the diagram would not show it.
        if obj.kind != ObjectKind::View {
            actions.push(Self::event_button(
                crate::shell::btn::icon(("relations", ix), IconName::Network)
                    .tooltip(t!("diagram.relations").to_string()),
                ObjectsEvent::ShowRelations {
                    conn_id: conn.clone(),
                    schema: schema.clone(),
                    table: obj.name.clone(),
                },
                cx,
            ));
        }
        actions.push(Self::event_button(
            crate::shell::btn::icon(("obj-ddl", ix), IconName::FileText)
                .tooltip(t!("objects.view_ddl").to_string()),
            sel.ddl_event(),
            cx,
        ));
        base.group(SharedString::from(format!("obj-row-{ix}")))
            .cursor_pointer()
            .when(selected, |r| r.bg(tk.sel))
            .when(!selected, |r| {
                r.hover(|s| s.bg(theme.background.opacity(0.5)))
            })
            .child(
                div()
                    .id(("obj-chevron", ix))
                    .child(chevron(*open))
                    .on_click(cx.listener(move |t, _, _, cx| {
                        cx.stop_propagation();
                        t.toggle(ix, cx)
                    })),
            )
            .child(
                crate::shell::icons::icon(if obj.kind == ObjectKind::View {
                    "eye"
                } else {
                    "table"
                })
                .size(px(NODE_ICON))
                .flex_none()
                .text_color(theme.muted_foreground),
            )
            .child(match editing {
                // The field sits in the label's own box: same left edge, font and line box, so the
                // text does not move. The frame is drawn over it and takes no room.
                Some(e) => div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .child(input::bare(&e.input))
                    .child(
                        div()
                            .absolute()
                            .top(px(-2.))
                            .bottom(px(-2.))
                            .left(px(-3.))
                            .right(px(-3.))
                            .rounded_sm()
                            .border_1()
                            .border_color(tk.sel_ring),
                    ),
                None => div().flex_1().min_w_0().truncate().child(obj.name.clone()),
            })
            .child(row_actions(ix, actions, cx))
            .tooltip(crate::shell::style::tip(
                t!("objects.open_hint").into_owned(),
            ))
            .on_click(cx.listener(move |t, e: &ClickEvent, window, cx| {
                // A click selects the row and expands it to the next level; a double click opens
                // the table. The double click's first click already toggled, so its second one
                // toggles back and the tree is left as it was.
                if !t.select_row(ix, window, cx) {
                    return;
                }
                t.toggle(ix, cx);
                if e.click_count() >= 2 {
                    t.open_table(ix, cx)
                }
            }))
            .test_support()
            .context_menu(menu)
            .into_any_element()
    }
}

impl Render for ObjectTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.rows.len();
        v_flex()
            .size_full()
            .key_context("ObjectTree")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|t, e: &KeyDownEvent, _, cx| {
                // Up / Down move the selection, Enter opens it (F2 is the `locus::RenameObject` binding).
                let m = &e.keystroke.modifiers;
                if t.edit.is_some() || m.control || m.alt || m.shift || m.platform {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "down" => t.move_selection(true, cx),
                    "up" => t.move_selection(false, cx),
                    "enter" => match t.selected_ix() {
                        Some(ix) => t.open_row(ix, cx),
                        None => return,
                    },
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list(
                            "object-tree",
                            n,
                            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                                range.map(|i| this.render_row(i, cx)).collect::<Vec<_>>()
                            }),
                        )
                        .with_horizontal_sizing_behavior(
                            gpui_kit::ListHorizontalSizingBehavior::Unconstrained,
                        )
                        // Long names scroll sideways: the widest row sets the content width. A
                        // row is always as wide as what is visible of it, so what sits at its
                        // right edge stays in reach.
                        .with_width_from_item(self.widest)
                        .track_scroll(&self.scroll)
                        .pr(px(BAR_ROOM))
                        .pb(px(BAR_ROOM))
                        .size_full(),
                    )
                    .vertical_scrollbar(&self.scroll)
                    .horizontal_scrollbar(&self.scroll),
            )
    }
}
