use super::*;

impl ObjectTree {
    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let (depth, row) = &self.rows[ix];
        let base = h_flex()
            .id(("obj", ix))
            .w_full()
            .h(px(24.))
            .pl(px(4. + *depth as f32 * 14.))
            .pr(px(14.))
            .gap(px(ROW_GAP))
            .items_center()
            .text_sm()
            .rounded_md();
        if matches!(
            row,
            Row::Folder { .. }
                | Row::More { .. }
                | Row::Entry { .. }
                | Row::ConnFolder { .. }
                | Row::Principal(_)
                | Row::Info(_)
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
                        .text_xs()
                        .text_color(theme.warning)
                        .child(if c.primary_key {
                            crate::shell::icons::icon("key-round")
                                .size(px(11.))
                                .into_any_element()
                        } else {
                            div().into_any_element()
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(120.))
                        .truncate()
                        .child(c.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "{}{}",
                            c.type_name,
                            if c.nullable { " ?" } else { "" }
                        )),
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
                .into_any_element(),
            Row::Note(n) => base
                .text_xs()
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
                            schema = b.1.clone(),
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
                    let (me1, c1, s1) = (me.clone(), c.clone(), s.clone());
                    let (me2, c2, s2) = (me.clone(), c.clone(), s.clone());
                    let base_set = base_set.clone();
                    let mut menu = menu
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
        let sel = Sel {
            conn: conn.clone(),
            schema: schema.clone(),
            name: obj.name.clone(),
            kind: obj.kind,
        };
        let selected = self.selected.as_ref() == Some(&sel);
        let editing = self.edit.as_ref().filter(|e| e.sel == sel);
        let tk = crate::shell::theme::tokens(cx);
        let can_rename = self.can_rename(conn, obj.kind);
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
                    .child(
                        Input::new(&e.input)
                            .bordered(false)
                            .focus_bordered(false)
                            .appearance(false)
                            .p_0()
                            .h_auto()
                            .w_full(),
                    )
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
            .child(
                div()
                    .flex_none()
                    .invisible()
                    .group_hover(SharedString::from(format!("obj-row-{ix}")), |s| s.visible())
                    .child(
                        crate::shell::btn::icon(
                            ("structure", ix),
                            crate::shell::icons::icon("table-properties"),
                        )
                        .compact()
                        .tooltip(t!("structure.open").to_string())
                        .on_click(cx.listener(move |t, _, _, cx| {
                            cx.stop_propagation();
                            if let Some((
                                _,
                                Row::Object {
                                    conn, schema, obj, ..
                                },
                            )) = t.rows.get(ix).cloned()
                            {
                                cx.emit(ObjectsEvent::ShowStructure {
                                    conn_id: conn,
                                    schema,
                                    table: obj.name,
                                });
                            }
                        })),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .invisible()
                    .group_hover(SharedString::from(format!("obj-row-{ix}")), |s| s.visible())
                    .child(
                        crate::shell::btn::icon(("relations", ix), IconName::Network)
                            .compact()
                            .tooltip(t!("diagram.relations").to_string())
                            .on_click(cx.listener(move |t, _, _, cx| {
                                cx.stop_propagation();
                                if let Some((
                                    _,
                                    Row::Object {
                                        conn, schema, obj, ..
                                    },
                                )) = t.rows.get(ix).cloned()
                                {
                                    cx.emit(ObjectsEvent::ShowRelations {
                                        conn_id: conn,
                                        schema,
                                        table: obj.name,
                                    });
                                }
                            })),
                    ),
            )
            .child(Self::ddl_button(
                ("obj-ddl", ix),
                conn.clone(),
                schema.clone(),
                if obj.kind == ObjectKind::View {
                    DbObjectKind::View
                } else {
                    DbObjectKind::Table
                },
                obj.name.clone(),
                cx,
            ))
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
            .context_menu(Self::table_menu(cx.entity().downgrade(), sel, can_rename))
            .into_any_element()
    }

    /// Right-click menu of a table or view row.
    fn table_menu(
        me: WeakEntity<Self>,
        sel: Sel,
        can_rename: bool,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let (c, s, o) = (sel.conn.clone(), sel.schema.clone(), sel.name.clone());
        move |menu: PopupMenu, _, _| {
            let (me6, sel6) = (me.clone(), sel.clone());
            let (me7, me8) = (me.clone(), me.clone());
            let (c7, s7, o7) = (c.clone(), s.clone(), o.clone());
            let (c8, s8, o8) = (c.clone(), s.clone(), o.clone());
            let (me1, me2, me3, me4, me5) =
                (me.clone(), me.clone(), me.clone(), me.clone(), me.clone());
            let (c5, s5, o5) = (c.clone(), s.clone(), o.clone());
            let (c4, s4, o4) = (c.clone(), s.clone(), o.clone());
            let (c1, s1, o1) = (c.clone(), s.clone(), o.clone());
            let (c2, s2, o2) = (c.clone(), s.clone(), o.clone());
            let (c3, s3, o3) = (c.clone(), s.clone(), o.clone());
            menu.item(crate::ui::menu::item(
                t!("shell.pop_out").to_string(),
                Some("external-link"),
                move |_, cx| {
                    let _ = me7.update(cx, |_, cx| {
                        cx.emit(ObjectsEvent::OpenTableWindow {
                            conn_id: c7.clone(),
                            schema: s7.clone(),
                            table: o7.clone(),
                        })
                    });
                },
            ))
            .item(crate::ui::menu::item(
                t!("structure.open").to_string(),
                Some("table"),
                move |_, cx| {
                    let _ = me1.update(cx, |_, cx| {
                        cx.emit(ObjectsEvent::ShowStructure {
                            conn_id: c1.clone(),
                            schema: s1.clone(),
                            table: o1.clone(),
                        })
                    });
                },
            ))
            .item(crate::ui::menu::item(
                t!("diagram.relations").to_string(),
                Some("schema"),
                move |_, cx| {
                    let _ = me2.update(cx, |_, cx| {
                        cx.emit(ObjectsEvent::ShowRelations {
                            conn_id: c2.clone(),
                            schema: s2.clone(),
                            table: o2.clone(),
                        })
                    });
                },
            ))
            .item(crate::ui::menu::item(
                t!("diagram.relations_window").to_string(),
                Some("external-link"),
                move |_, cx| {
                    let _ = me8.update(cx, |_, cx| {
                        cx.emit(ObjectsEvent::ShowRelationsWindow {
                            conn_id: c8.clone(),
                            schema: s8.clone(),
                            table: o8.clone(),
                        })
                    });
                },
            ))
            .item(crate::ui::menu::item(
                t!("objects.view_ddl").to_string(),
                Some("script"),
                move |_, cx| {
                    let _ = me3.update(cx, |_, cx| {
                        cx.emit(ObjectsEvent::ShowDdl {
                            conn_id: c3.clone(),
                            schema: s3.clone(),
                            kind: DbObjectKind::Table,
                            name: o3.clone(),
                        })
                    });
                },
            ))
            .item(crate::ui::menu::item(
                t!("imp.menu_into").to_string(),
                Some("table"),
                move |_, cx| {
                    let _ = me4.update(cx, |_, cx| {
                        cx.emit(ObjectsEvent::ImportInto {
                            conn_id: c4.clone(),
                            schema: s4.clone(),
                            table: Some(o4.clone()),
                        })
                    });
                },
            ))
            .item(crate::ui::menu::item(
                t!("exp2.export_table").to_string(),
                Some("download"),
                move |_, cx| {
                    let _ = me5.update(cx, |_, cx| {
                        cx.emit(ObjectsEvent::ExportTable {
                            conn_id: c5.clone(),
                            schema: s5.clone(),
                            table: o5.clone(),
                        })
                    });
                },
            ))
            .when(can_rename, |menu| {
                menu.separator().item(crate::ui::menu::row(
                    t!("rename.menu").to_string(),
                    Some("pencil"),
                    Some("F2"),
                    false,
                    move |window, cx| {
                        let _ = me6.update(cx, |t, cx| {
                            t.selected = Some(sel6.clone());
                            t.begin_rename(window, cx);
                        });
                    },
                ))
            })
        }
    }
}

impl Render for ObjectTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let n = self.rows.len();
        // The widest row (by text length + indent) sets the content width, so long names scroll
        // sideways instead of being cut off.
        let widest = self
            .rows
            .iter()
            .enumerate()
            .max_by_key(|(_, (depth, row))| {
                let chars = match row {
                    Row::Conn { name, .. } => name.chars().count(),
                    Row::Schema { schema, .. } => schema.chars().count(),
                    Row::Object { obj, .. } => obj.name.chars().count(),
                    Row::Entry { entry, .. } => {
                        entry.name.chars().count()
                            + entry.detail.as_ref().map_or(0, |d| d.chars().count())
                    }
                    Row::Column(c) => c.name.chars().count() + c.type_name.chars().count() + 3,
                    _ => 0,
                };
                chars * 7 + depth * 14
            })
            .map(|(i, _)| i);
        v_flex()
            .size_full()
            .key_context("ObjectTree")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|t, e: &KeyDownEvent, _, cx| {
                // Up / Down move the selection (F2 is the `locus::RenameObject` binding).
                let m = &e.keystroke.modifiers;
                if t.edit.is_some() || m.control || m.alt || m.shift || m.platform {
                    return;
                }
                match e.keystroke.key.as_str() {
                    "down" => t.move_selection(true, cx),
                    "up" => t.move_selection(false, cx),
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
                        .with_width_from_item(widest)
                        .track_scroll(&self.scroll)
                        .size_full(),
                    )
                    .vertical_scrollbar(&self.scroll)
                    .horizontal_scrollbar(&self.scroll),
            )
    }
}
