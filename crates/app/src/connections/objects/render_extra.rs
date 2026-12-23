use super::render::{detail_cell, name_cell, row_actions};
use super::*;

impl ObjectTree {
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
                conn,
                schema,
                kind,
                open,
                count,
                of,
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
                            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                            .text_color(theme.muted_foreground)
                            .child(text),
                    )
                })
                .on_click(cx.listener(move |t, _, _, cx| {
                    t.toggle(ix, cx);
                }))
                .test_support()
                .context_menu(self.folder_menu(conn, schema, *kind, cx.entity().downgrade()))
                .into_any_element(),
            Row::More { .. } => self.render_more_row(ix, base, cx),
            Row::Entry { .. } => self.render_entry_row(ix, base, cx),
            Row::ConnFolder { conn, info, open } => base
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
                    t.toggle(ix, cx);
                }))
                .test_support()
                .context_menu(Self::conn_folder_menu(conn, *info, cx.entity().downgrade()))
                .into_any_element(),
            Row::Principal(p) => base
                .child(div().w(px(12.)).flex_none())
                .child(
                    Icon::new(IconName::User)
                        .size(px(NODE_ICON))
                        .flex_none()
                        .text_color(theme.muted_foreground),
                )
                .child(name_cell(("user-name", ix), p.name.clone()).test_support())
                .child(
                    detail_cell(("user-kind", ix), p.kind.clone())
                        .text_color(theme.muted_foreground),
                )
                .into_any_element(),
            Row::Info(i) => base
                .child(div().w(px(12.)).flex_none())
                .child(
                    name_cell(("info-name", ix), format!("{} · {}", i.group, i.name))
                        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                        .text_color(theme.muted_foreground)
                        .test_support(),
                )
                .child(detail_cell(("info-value", ix), i.value.clone()))
                .tooltip(crate::shell::style::tip(format!("{}: {}", i.name, i.value)))
                .into_any_element(),
            Row::Search(None) => base
                .text_color(theme.muted_foreground)
                .child(crate::shell::style::spinner(theme.muted_foreground))
                .child(t!("objects.searching").to_string())
                .into_any_element(),
            Row::Search(Some(e)) => base
                .text_color(theme.danger)
                .child(
                    div()
                        .truncate()
                        .child(t!("objects.search_failed", msg = e.clone()).to_string()),
                )
                .tooltip(crate::shell::style::tip(e.clone()))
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
                    .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                    .text_color(theme.muted_foreground)
                    .child(msg),
            )
            .child(
                crate::shell::btn::ghost(("more", ix))
                    .compact()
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

    /// Row of an object that is not a table or view: its name, its status, and the buttons on hover.
    fn render_entry_row(
        &self,
        ix: usize,
        base: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme().clone();
        let row = &self.rows[ix].1;
        let (Row::Entry { kind, entry, .. }, Some(sel)) = (row, selection::row_sel(row)) else {
            return div().into_any_element();
        };
        let label = entry_label(entry);
        let tip = match &entry.detail {
            Some(d) => format!("{label} · {d}"),
            None => label.clone(),
        };
        let invalid = entry.detail.as_deref() == Some("INVALID");
        let selected = self.selected.as_ref() == Some(&sel);
        let menu = self.entry_menu(&sel, cx.entity().downgrade());
        let mut actions = Vec::new();
        if self.has_source(&sel.conn, *kind) {
            actions.push(Self::event_button(
                crate::shell::btn::icon(("entry-src", ix), crate::shell::icons::icon("script"))
                    .tooltip(t!("routines.edit_source").to_string()),
                sel.source_event(),
                cx,
            ));
        }
        if *kind != DbObjectKind::Index {
            actions.push(Self::event_button(
                crate::shell::btn::icon(("entry-ddl", ix), IconName::FileText)
                    .tooltip(t!("objects.view_ddl").to_string()),
                sel.ddl_event(),
                cx,
            ));
        }
        base.group(SharedString::from(format!("obj-row-{ix}")))
            .cursor_pointer()
            .when(selected, |r| r.bg(crate::shell::theme::tokens(cx).sel))
            .when(!selected, |r| {
                r.hover(|s| s.bg(theme.background.opacity(0.5)))
            })
            .child(div().w(px(12.)).flex_none())
            .child(
                crate::shell::icons::object_icon(*kind)
                    .size(px(NODE_ICON))
                    .flex_none()
                    .text_color(theme.muted_foreground),
            )
            .child(name_cell(("entry-name", ix), label).test_support())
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
                    detail_cell(("entry-detail", ix), d)
                        .text_color(if invalid {
                            theme.danger
                        } else {
                            theme.muted_foreground
                        })
                        .test_support(),
                )
            })
            .when(!actions.is_empty(), |r| {
                r.child(row_actions(ix, actions, cx))
            })
            .tooltip(crate::shell::style::tip(tip))
            .on_click(cx.listener(move |t, e: &ClickEvent, window, cx| {
                if t.select_row(ix, window, cx) && e.click_count() >= 2 {
                    t.open_row(ix, cx);
                }
            }))
            .test_support()
            .context_menu(menu)
            .into_any_element()
    }
}
