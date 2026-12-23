//! Status bar of the main card (H_BAR): connection state, server version,
//! database | Ln/Col, UTF-8, last run, rows, row limit, unsaved tabs of the Space.
use super::*;
use crate::ui::menu::Tick;

/// Below each of these widths the bar leaves out more, the least needed first.
const STEPS: [f32; 5] = [980., 800., 640., 500., 360.];

/// How many of [`STEPS`] a bar `w` wide is below (0 before the first layout).
pub(crate) fn steps(w: f32) -> usize {
    STEPS.iter().filter(|s| w > 0. && w < **s).count()
}

impl Locus {
    pub(crate) fn render_status_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let tab = self.active_tab(cx);
        if tab.read(cx).diagram.is_some() {
            return self.render_diagram_footer(cx);
        }
        if tab.read(cx).structure.is_some() {
            return self.render_structure_footer(cx);
        }
        let conn = self.active_conn(cx).cloned();
        let narrow = steps(self.card_head_w.get());
        let left = self
            .status_connection(conn.as_ref(), narrow < 2, cx)
            .id("status-conn")
            .test_support()
            // Gives way long before the run state on the right does.
            .flex_shrink(8.)
            .overflow_hidden();
        let tr = tab.read(cx);
        let mono = crate::shell::theme::ui_mono(cx);
        let s = self.space();
        let unsaved = s.tabs.iter().filter(|x| x.read(cx).doc.modified).count();

        // Row limit of the tab in front.
        let limit = row_limit_button(&tab, tr.limit);

        // S8: caret, encoding, status and row limit only mean something for an editor tab with a connection.
        let editor_info = conn.is_some() && tr.pageslot.kind.is_none();
        let col = s.accent(cx);
        let space = t!(
            "shell.space_unsaved",
            space = s.name.clone(),
            n = unsaved.to_string()
        )
        .into_owned();
        h_flex()
            .id("status-bar")
            .test_support()
            .flex_none()
            .h(px(scale::H_BAR))
            .px(px(scale::S5))
            .gap(px(scale::S6))
            .items_center()
            .border_t_1()
            .border_color(t.ln)
            .bg(t.foot)
            .text_size(scale::text_rem(scale::TX_XS))
            .text_color(t.tx3)
            .whitespace_nowrap()
            .overflow_hidden()
            .child(left)
            .child(div().flex_1())
            .when(editor_info, |h| {
                h.child(
                    div()
                        .id("status-caret")
                        .test_support()
                        .flex_none()
                        .text_size(scale::text_rem(scale::TX_XS))
                        .font_family(mono.clone())
                        .child(tr.caret.clone()),
                )
            })
            .when(editor_info && narrow < 1, |h| {
                h.child(
                    div()
                        .flex_none()
                        .text_size(scale::text_rem(scale::TX_XS))
                        .font_family(mono)
                        .child("UTF-8"),
                )
            })
            .when(editor_info && narrow < 5, |h| {
                h.child(
                    div()
                        .id("status-run")
                        .test_support()
                        .min_w_0()
                        .overflow_hidden()
                        .child(tr.status.clone()),
                )
            })
            .when(editor_info && narrow < 4, |h| {
                h.child(
                    div()
                        .id("status-limit")
                        .test_support()
                        .flex_none()
                        .text_color(t.tx3)
                        .child(limit),
                )
            })
            .when(narrow < 4, |h| h.children(self.render_mcp_status(cx)))
            .when(narrow < 3, |h| {
                h.children(self.git_status_item(cx))
                    .children(self.update_hint(col, cx))
            })
            .child(
                h_flex()
                    .id("status-space")
                    .test_support()
                    .flex_none()
                    .gap(px(scale::S3))
                    .items_center()
                    .child(div().size(px(6.)).rounded_full().bg(col))
                    .map(|h| {
                        if narrow < 1 {
                            h.child(space)
                        } else {
                            h.tooltip(tip(space))
                        }
                    }),
            )
            .into_any_element()
    }

    /// "Locus x.y.z available" when the update check found a newer release that was not
    /// dismissed; opens Settings › About.
    fn update_hint(&self, accent: Hsla, cx: &mut Context<Self>) -> Option<AnyElement> {
        let u = crate::update::entity(cx)?;
        let (r, ready) = {
            let u = u.read(cx);
            let r = u.hint()?.clone();
            let ready = matches!(u.dl_for_available(), crate::update::Dl::Ready { .. });
            (r, ready)
        };
        let text = if ready {
            t!("upd.hint_ready", v = r.version)
        } else {
            t!("upd.hint", v = r.version)
        };
        let t = crate::shell::theme::tokens(cx);
        Some(
            h_flex()
                .id("status-update")
                .flex_none()
                .gap(px(scale::S3))
                .items_center()
                .cursor_pointer()
                .text_color(t.tx2)
                .hover(|h| h.text_color(t.tx))
                .tooltip(tip(t!("upd.hint_tip").into_owned()))
                .child(
                    crate::shell::icons::icon("download")
                        .size(px(12.))
                        .text_color(accent),
                )
                .child(text.into_owned())
                .on_click(cx.listener(|this, _, window, cx| this.open_settings_about(window, cx)))
                .into_any_element(),
        )
    }

    /// Connection state, server version (opens the activity monitor) and the database or Redis keys.
    /// `version` is off in a narrow bar.
    fn status_connection(
        &self,
        conn: Option<&SavedConnection>,
        version: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = crate::shell::theme::tokens(cx);
        match conn {
            Some(c) => {
                let (st, label) = self.conn_state(&c.id, cx);
                h_flex()
                    .min_w_0()
                    .gap(px(scale::S6))
                    .items_center()
                    .child(
                        h_flex()
                            .flex_none()
                            .gap(px(scale::S3))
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
                    .children(self.conn_version(&c.id).filter(|_| version).map(|v| {
                        let cid = c.id.clone();
                        let can = locus_core::connection::activity::of(c.kind).is_some();
                        div()
                            .id("status-version")
                            .flex_none()
                            .when(can, |d| {
                                d.cursor_pointer()
                                    .hover(|h| h.text_color(t.tx))
                                    .tooltip(tip(t!("act.menu").into_owned()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_activity(cid.clone(), window, cx)
                                    }))
                            })
                            .child(v)
                    }))
                    .children(Self::status_database(c).map(|(shown, full)| {
                        // The only item here that can be long: it gives way so the
                        // right side of the bar stays visible.
                        div()
                            .id("status-database")
                            .min_w_0()
                            .truncate()
                            .when_some(full, |d, full| d.tooltip(tip(full)))
                            .child(shown)
                    }))
            }
            None => h_flex().child("—"),
        }
    }

    /// The database part of the status bar, and the full text for a tooltip when
    /// it is shortened. A file database shows only the file name: the whole path
    /// pushed the caret, encoding and row limit off the bar.
    fn status_database(c: &SavedConnection) -> Option<(String, Option<String>)> {
        if let Some(h) = crate::redis::health(&c.id)
            .filter(|_| !locus_core::connection::engine::spec(c.kind).is_sql)
        {
            let shown = match h.keys {
                Some(n) => t!(
                    "redis2.status_keys",
                    db = h.db,
                    n = locus_core::util::fmt::count(n)
                )
                .into_owned(),
                None => format!("DB {}", h.db),
            };
            return Some((shown, None));
        }
        let db = c.database.clone()?;
        if !locus_core::connection::engine::spec(c.kind).uses_file_path {
            return Some((db, None));
        }
        let name = std::path::Path::new(&db)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|n| *n != db);
        Some(match name {
            Some(n) => (n, Some(db)),
            None => (db, None),
        })
    }
}

/// Row limit menu of the status bar.
fn row_limit_button(tab: &Entity<QueryTab>, cur: Option<u64>) -> impl IntoElement {
    let limit_label = match cur {
        Some(n) => t!("limit.rows", n = locus_core::util::fmt::count(n)).into_owned(),
        None => t!("limit.unlimited").into_owned(),
    };
    let tab_l = tab.downgrade();
    btn::ghost("row-limit")
        .compact()
        .label(limit_label)
        .tooltip(locus_core::query::runview::limit_hint(
            cur,
            &rust_i18n::locale(),
        ))
        .dropdown_menu(move |mut menu, _, _| {
            for v in [
                Some(1_000u64),
                Some(10_000),
                Some(100_000),
                Some(1_000_000),
                None,
            ] {
                let tab = tab_l.clone();
                let label = match v {
                    Some(n) => t!("limit.rows", n = locus_core::util::fmt::count(n)).into_owned(),
                    None => t!("limit.unlimited").into_owned(),
                };
                menu = menu.item(crate::ui::menu::new(label).tick(cur == v).on_click(
                    move |_, _, cx| {
                        let _ = tab.update(cx, |t, cx| t.set_limit(v, cx));
                    },
                ));
            }
            menu
        })
}
