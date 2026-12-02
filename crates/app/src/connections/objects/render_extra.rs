use super::*;

impl ObjectTree {
    pub(super) fn ddl_button(
        id: (&'static str, usize),
        conn: String,
        schema: String,
        kind: DbObjectKind,
        name: String,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(id)
            .ghost()
            .with_size(Size::Size(px(ACTION_BTN)))
            .icon(IconName::FileText)
            .tooltip(t!("objects.view_ddl").to_string())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(ObjectsEvent::ShowDdl {
                    conn_id: conn.clone(),
                    schema: schema.clone(),
                    kind,
                    name: name.clone(),
                });
            }))
    }

    /// Rows added by the category folders.
    pub(super) fn render_extra(
        &self,
        ix: usize,
        base: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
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
        Some(match &self.rows[ix].1 {
            Row::Folder {
                kind,
                open,
                count,
                of,
                ..
            } => base
                .cursor_pointer()
                .hover(|s| s.bg(theme.background.opacity(0.5)))
                .child(chevron(*open))
                .child(
                    crate::shell::icons::object_icon(*kind)
                        .size(px(NODE_ICON))
                        .flex_none()
                        .text_color(theme.muted_foreground),
                )
                .child(div().flex_1().min_w_0().truncate().child(kind_label(*kind)))
                .when_some(*count, |r, n| {
                    let text = match of {
                        Some(t) if *t > n as u64 => format!(
                            "{} / {}",
                            locus_core::util::fmt::count(n as u64),
                            locus_core::util::fmt::count(*t)
                        ),
                        _ => locus_core::util::fmt::count(n as u64),
                    };
                    r.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(text),
                    )
                })
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.toggle_extra(ix, cx);
                }))
                .into_any_element(),
            Row::More { .. } => self.render_more_row(ix, base, cx),
            Row::Entry { .. } => self.render_entry_row(ix, base, cx),
            Row::ConnFolder { info, open, .. } => base
                .cursor_pointer()
                .hover(|s| s.bg(theme.background.opacity(0.5)))
                .child(chevron(*open))
                .child(
                    crate::shell::icons::icon(if *info { "info" } else { "users" })
                        .size(px(NODE_ICON))
                        .flex_none()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div().flex_1().min_w_0().truncate().child(
                        if *info {
                            t!("objects.server_info")
                        } else {
                            t!("objects.principals")
                        }
                        .to_string(),
                    ),
                )
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.toggle_extra(ix, cx);
                }))
                .into_any_element(),
            Row::Principal(p) => base
                .child(div().w(px(12.)).flex_none())
                .child(
                    Icon::new(IconName::User)
                        .size(px(NODE_ICON))
                        .flex_none()
                        .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(160.))
                        .truncate()
                        .child(p.name.clone()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(p.kind.clone()),
                )
                .into_any_element(),
            Row::Info(i) => base
                .child(div().w(px(12.)).flex_none())
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(140.))
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("{} · {}", i.group, i.name)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .child(i.value.clone()),
                )
                .into_any_element(),
            _ => return None,
        })
    }

    /// "First N of M" row with the load-more button.
    fn render_more_row(
        &self,
        ix: usize,
        base: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let Row::More {
            conn,
            schema,
            kind,
            shown,
            total,
            busy,
        } = &self.rows[ix].1
        else {
            return div().into_any_element();
        };
        let (c, s, k, busy) = (conn.clone(), schema.clone(), *kind, *busy);
        let msg = match total {
            Some(t) => t!(
                "wavea.first_of",
                n = locus_core::util::fmt::count(*shown as u64),
                total = locus_core::util::fmt::count(*t)
            )
            .into_owned(),
            None => t!(
                "wavea.first_n",
                n = locus_core::util::fmt::count(*shown as u64)
            )
            .into_owned(),
        };
        base.w_full()
            .overflow_hidden()
            .child(div().w(px(12.)).flex_none())
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(msg),
            )
            .child(
                Button::new(("more", ix))
                    .ghost()
                    .xsmall()
                    .loading(busy)
                    .label(t!("wavea.load_more").to_string())
                    .on_click(cx.listener(move |t, _, _, cx| {
                        cx.stop_propagation();
                        if !busy {
                            t.load_more(&c, &s, k, cx);
                        }
                    })),
            )
            .into_any_element()
    }

    /// Index, routine or trigger row.
    fn render_entry_row(
        &self,
        ix: usize,
        base: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let Row::Entry {
            conn,
            schema,
            kind,
            entry,
        } = &self.rows[ix].1
        else {
            return div().into_any_element();
        };
        let label = match &entry.parent {
            Some(p) => format!("{} ({p})", entry.name),
            None => entry.name.clone(),
        };
        let (c, s, k, n) = (conn.clone(), schema.clone(), *kind, entry.name.clone());
        let routine = is_routine(k);
        let invalid = entry.detail.as_deref() == Some("INVALID");
        let (c2, s2, n2) = (c.clone(), s.clone(), n.clone());
        base.w_full()
            .overflow_hidden()
            .cursor_pointer()
            .hover(|st| st.bg(theme.background.opacity(0.5)))
            .child(div().w(px(12.)).flex_none())
            .child(
                crate::shell::icons::object_icon(*kind)
                    .size(px(NODE_ICON))
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(px(160.))
                    .truncate()
                    .child(label),
            )
            .when(invalid, |r| {
                r.child(
                    Icon::new(IconName::CircleX)
                        .xsmall()
                        .flex_none()
                        .text_color(theme.danger),
                )
            })
            .when_some(entry.detail.clone(), |r, d| {
                r.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(if invalid {
                            theme.danger
                        } else {
                            theme.muted_foreground
                        })
                        .child(d),
                )
            })
            .when(routine, |r| {
                r.child(
                    Button::new(("entry-src", ix))
                        .ghost()
                        .with_size(Size::Size(px(ACTION_BTN)))
                        .icon(crate::shell::icons::icon("script"))
                        .tooltip(t!("routines.edit_source").to_string())
                        .flex_none()
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            cx.emit(ObjectsEvent::OpenSource {
                                conn_id: c2.clone(),
                                schema: s2.clone(),
                                kind: k,
                                name: n2.clone(),
                            });
                        })),
                )
            })
            .when(k != DbObjectKind::Index, |r| {
                r.child(
                    Self::ddl_button(("entry-ddl", ix), c.clone(), s.clone(), k, n.clone(), cx)
                        .flex_none(),
                )
            })
            .on_click(cx.listener(move |_, e: &ClickEvent, _, cx| {
                if e.click_count() >= 2 {
                    let (conn_id, schema, name) = (c.clone(), s.clone(), n.clone());
                    cx.emit(if routine {
                        ObjectsEvent::OpenSource {
                            conn_id,
                            schema,
                            kind: k,
                            name,
                        }
                    } else {
                        ObjectsEvent::ShowDdl {
                            conn_id,
                            schema,
                            kind: k,
                            name,
                        }
                    });
                }
            }))
            .into_any_element()
    }
}
