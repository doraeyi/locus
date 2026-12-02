//! Header of the main card (48 px): breadcrumb (engine badge, connection
//! picker, database, tab), connection state, Run split button, Save and the
//! right-panel toggle.
use super::*;
use gpui_kit::component::Disableable as _;

/// Below this header width the database picker and Explain show their icon
/// only (the name and label move to the tooltip).
const HEAD_TIGHT_W: f32 = 1040.0;

impl Locus {
    pub(crate) fn render_card_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let tab = self.active_tab(cx);
        if let Some(page) = tab.read(cx).pageslot.kind {
            if matches!(
                page,
                locus_core::workspace::spaces::TabPage::Redis
                    | locus_core::workspace::spaces::TabPage::Activity
            ) {
                return self.render_redis_header(&tab, cx);
            }
            return self.render_page_header(page, cx);
        }
        if tab.read(cx).diagram.is_some() {
            return self.render_diagram_header(cx);
        }
        if tab.read(cx).structure.is_some() {
            return self.render_structure_header(cx);
        }
        let tr = tab.read(cx);
        // Stop only while rows are fetched or the server executes (`runview`); a
        // paused query offers Load more / Load all / Release in the result footer.
        let rv = tr.status.read(cx).view();
        let busy = rv.button != locus_core::query::runview::Button::Run || tr.ap.applying;
        let stopping = rv.button == locus_core::query::runview::Button::Stopping;
        let modified = tr.doc.modified;
        let title = tr.display_title(cx);
        let kind = tab_kind(tr);
        let is_diagram = tr.diagram.is_some();
        let conn = self.active_conn(cx).cloned();
        let col = self.space().accent(cx);
        let tight = self.card_head_w.get() < HEAD_TIGHT_W;
        let crumb = self.header_crumb(&tab, conn.as_ref(), (title, kind, col, modified), tight, cx);

        let chip = conn.as_ref().map(|c| self.render_mode_chip(c, cx));
        let tx_controls = conn.as_ref().map(|c| self.render_tx_controls(&tab, c, cx));

        // Connection state.
        let state = conn.as_ref().map(|c| {
            let (s, label) = self.conn_state(&c.id, cx);
            h_flex()
                .id("conn-state")
                .h(px(scale::H_CONTROL))
                .min_w_0()
                .overflow_hidden()
                .flex_shrink(8.)
                .gap(px(scale::S3))
                .items_center()
                .text_color(t.tx3)
                .child(
                    div()
                        .flex_none()
                        .size(px(scale::S4 - 1.))
                        .rounded_full()
                        .bg(crate::shell::theme::state_color(s, cx)),
                )
                .child(bar_text(label, scale::TX_BASE, cx).min_w_0().truncate())
                .test_support()
        });

        // Run split button (Stop while a query runs or is paused).
        let prod = conn
            .as_ref()
            .is_some_and(|c| c.env == locus_core::connection::store::Env::Prod);
        let can_run = conn.is_some() && !is_diagram;
        // Explain needs an engine with a plan statement (Oracle: hidden for now).
        let can_explain = can_run && self.explain_engine(cx).is_some();
        let run: AnyElement = if busy {
            self.header_stop_button(&tab, stopping, cx)
        } else {
            self.header_run_split(&tab, prod, can_run, can_explain, cx)
        };

        let probe = self.card_head_w.clone();
        let me_id = cx.entity_id();
        h_flex()
            .id("card-header")
            .relative()
            .flex_none()
            .h(px(scale::H_TAB + scale::S2))
            .pl(px(scale::S6))
            .pr(px(scale::S5))
            .gap(px(scale::S5))
            .items_center()
            .border_b_1()
            .border_color(if prod { t.red } else { t.ln })
            .child(
                // Width probe: re-render only when `HEAD_TIGHT_W` is crossed.
                canvas(
                    move |bounds, _, cx| {
                        let w = f32::from(bounds.size.width);
                        let old = probe.replace(w);
                        if (old < HEAD_TIGHT_W) != (w < HEAD_TIGHT_W) {
                            cx.notify(me_id);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(self.sidebar_toggle(cx))
            .child(crumb)
            .children(chip)
            .children(tx_controls)
            .children(state)
            .child(div().flex_none().w(px(1.)).h(px(20.)).bg(t.on))
            .child(self.header_actions(run, &tab, can_explain, tight, cx))
            .into_any_element()
    }

    /// Breadcrumb: engine badge, connection picker, database, tab title and the unsaved marker.
    fn header_crumb(
        &self,
        tab: &Entity<QueryTab>,
        conn: Option<&SavedConnection>,
        (title, kind, col, modified): (String, crate::shell::theme::TabKind, Hsla, bool),
        tight: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let conn = conn.cloned();
        let chevron = || {
            crate::shell::icons::icon("chevron-right")
                .size(px(10.))
                .text_color(t.tx4)
                .flex_none()
        };

        // Connection picker: the Space's connections.
        let me = cx.entity().downgrade();
        let items: Vec<(String, String)> = self
            .space()
            .connections
            .iter()
            .filter_map(|id| self.conns.iter().find(|c| &c.id == id))
            .map(|c| (c.id.clone(), c.name.clone()))
            .collect();
        let current = conn.as_ref().map(|c| c.id.clone());
        let tab2 = tab.clone();
        // Connection picker: a full-height (28 px) target holding the engine
        // badge, the name and a caret, so the whole pill opens the menu.
        let picker = Button::new("conn-picker")
            .ghost()
            .small()
            .h(px(scale::H_CONTROL))
            .px(px(scale::S3))
            .min_w(px(112.))
            .flex_none()
            .dropdown_caret(true)
            .children(conn.as_ref().map(|c| self.conn_badge(c, cx)))
            .child(
                bar_text(
                    conn.as_ref()
                        .map(|c| short_label(&c.name, 28))
                        .unwrap_or_else(|| t!("toolbar.pick_connection").into_owned()),
                    scale::TX_BASE,
                    cx,
                )
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(t.tx1),
            )
            .tooltip(t!("toolbar.pick_connection_hint").to_string())
            .dropdown_menu(move |mut menu, _, _| {
                if items.is_empty() {
                    menu = menu.item(PopupMenuItem::label(
                        t!("toolbar.no_space_connections").to_string(),
                    ));
                }
                for (id, name) in items.iter().cloned() {
                    let me = me.clone();
                    let tab = tab2.clone();
                    let checked = current.as_deref() == Some(id.as_str());
                    menu = menu.item(PopupMenuItem::new(name).checked(checked).on_click(
                        move |_, _, cx| {
                            let _ = me.update(cx, |this, cx| {
                                this.set_tab_connection(tab.clone(), Some(id.clone()), cx)
                            });
                        },
                    ));
                }
                menu
            });

        // Database: same 28 px target. The database is a setting of the
        // connection, so its menu says so and offers to edit the connection.
        let database = conn
            .as_ref()
            .and_then(|c| c.database.clone())
            .unwrap_or_else(|| "—".into());
        let me_db = cx.entity().downgrade();
        let conn_db = conn.clone();
        let db_picker = Button::new("crumb-db")
            .ghost()
            .small()
            .h(px(scale::H_CONTROL))
            .px(px(scale::S3))
            .flex_none()
            .dropdown_caret(true)
            .disabled(conn.is_none())
            .child(
                crate::shell::icons::icon("db")
                    .size(px(14.))
                    .flex_none()
                    .text_color(t.tx3),
            )
            .when(!tight, |b| {
                b.child(
                    bar_text(short_label(db_file_name(&database), 24), scale::TX_BASE, cx)
                        .text_color(t.tx2),
                )
            })
            .tooltip(database)
            .dropdown_menu(move |menu, _, _| {
                let me = me_db.clone();
                let c = conn_db.clone();
                menu.label(t!("toolbar.db_from_conn").to_string()).item(
                    PopupMenuItem::new(t!("sidebar.edit").to_string()).on_click(
                        move |_, window, cx| {
                            let c = c.clone();
                            let _ = me.update(cx, |this, cx| this.open_form(c, window, cx));
                        },
                    ),
                )
            });

        // Priority when the window is narrow: the tab title (already in the tab
        // strip) gives way first and can shrink to nothing; its chevron and the
        // unsaved dot live inside it, so nothing is left behind when it does.
        // The connection and database keep their size (their labels are already
        // shortened; below `HEAD_TIGHT_W` the database shows its icon only), and
        // the crumb never gets narrower than 120 px, so the connection picker
        // cannot disappear.
        h_flex()
            .flex_1()
            .min_w(px(120.))
            .overflow_hidden()
            .gap(px(scale::S1))
            .items_center()
            .child(picker)
            .child(chevron())
            .child(db_picker)
            .child(
                h_flex()
                    .id("crumb-title")
                    .min_w_0()
                    .flex_shrink(20.)
                    .overflow_hidden()
                    .gap(px(scale::S3))
                    .items_center()
                    .tooltip(tip(if modified {
                        format!("{title} · {}", t!("shell.unsaved"))
                    } else {
                        title.clone()
                    }))
                    .child(chevron())
                    .child(kind_icon(kind).size(px(14.)).text_color(col).flex_none())
                    .child(
                        bar_text(title, scale::TX_BASE, cx)
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.tx1),
                    )
                    // Unsaved: just the dot; the words live in the tooltip.
                    .when(modified, |c| {
                        c.child(div().flex_none().size(px(7.)).rounded_full().bg(t.acc))
                    })
                    .test_support(),
            )
    }

    /// The red Stop button shown while a query runs.
    fn header_stop_button(
        &self,
        tab: &Entity<QueryTab>,
        stopping: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let tab = tab.clone();
        h_flex()
            .id("stop")
            .flex_none()
            .h(px(scale::H_CONTROL))
            .px(px(scale::S5))
            .gap(px(scale::S3))
            .items_center()
            .rounded(px(scale::R_MD))
            .border_1()
            .border_color(t.red)
            .text_color(t.red_text)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(scale::TX_BASE))
            .cursor_pointer()
            .hover(|s| s.bg(t.hv))
            .tooltip(tip(t!("toolbar.cancel_hint").into_owned()))
            .child(crate::shell::style::spinner(t.red_text))
            .child(bar_text(
                if stopping {
                    t!("runview.status_cancelling").into_owned()
                } else {
                    t!("shell.stop").into_owned()
                },
                scale::TX_BASE,
                cx,
            ))
            .child(bar_mono("Esc", scale::TX_XS, cx).opacity(0.6))
            .on_click(cx.listener(move |_, _, _, cx| tab.update(cx, |t, cx| t.cancel(cx))))
            .into_any_element()
    }

    /// Run split button with its options menu.
    fn header_run_split(
        &self,
        tab: &Entity<QueryTab>,
        prod: bool,
        can_run: bool,
        can_explain: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let tab_a = tab.clone();
        let me = cx.entity().downgrade();
        let tab_m = tab.clone();
        let caret = Button::new("run-menu")
            .ghost()
            .xsmall()
            .icon(
                crate::shell::icons::icon("caret-down")
                    .size(px(11.))
                    .text_color(if prod { t.red_text } else { t.acc_fg }),
            )
            .tooltip(t!("shell.run_options").to_string())
            .disabled(!can_run)
            .dropdown_menu(move |menu, _, _| {
                let (m1, m2, t1, t2) = (me.clone(), me.clone(), tab_m.clone(), tab_m.clone());
                let (m3, m4) = (me.clone(), me.clone());
                menu.item(crate::shell::menu::row(
                    t!("shell.run_current").to_string(),
                    Some("play"),
                    Some("Ctrl+Enter"),
                    false,
                    move |window, cx| {
                        let _ = m1.update(cx, |this, cx| {
                            this.run_tab(t1.clone(), RunMode::Current, None, window, cx)
                        });
                    },
                ))
                .item(crate::shell::menu::row(
                    t!("shell.run_all").to_string(),
                    Some("script"),
                    Some("Ctrl+Shift+Enter"),
                    false,
                    move |window, cx| {
                        let _ = m2.update(cx, |this, cx| {
                            this.run_tab(t2.clone(), RunMode::Script, None, window, cx)
                        });
                    },
                ))
                .when(can_explain, |m| {
                    m.separator()
                        .item(crate::shell::menu::row(
                            t!("explain.menu").to_string(),
                            Some("explain"),
                            Some("Ctrl+E"),
                            false,
                            move |window, cx| {
                                let _ = m3.update(cx, |this, cx| this.explain(false, window, cx));
                            },
                        ))
                        .item(crate::shell::menu::item(
                            t!("explain.menu_analyze").to_string(),
                            Some("explain"),
                            move |window, cx| {
                                let _ = m4.update(cx, |this, cx| this.explain(true, window, cx));
                            },
                        ))
                })
            });
        // Production: outlined, no accent fill (the mockup's `.run.prod`).
        let fg = if prod { t.red_text } else { t.acc_fg };
        h_flex()
            .id("run-split")
            .flex_none()
            .h(px(scale::H_CONTROL))
            .rounded(px(scale::R_MD))
            .overflow_hidden()
            .when(!prod, |d| d.bg(t.acc))
            .when(prod, |d| d.border_1().border_color(t.red))
            .text_color(fg)
            .when(!can_run, |d| d.opacity(0.5))
            .child(
                h_flex()
                    .id("run")
                    .h_full()
                    .px(px(scale::S5))
                    .gap(px(scale::S3))
                    .items_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(scale::TX_BASE))
                    .cursor_pointer()
                    .hover(move |s| {
                        s.bg(if prod {
                            t.hv
                        } else {
                            mix(t.acc, gpui_kit::white(), 0.08)
                        })
                    })
                    .tooltip(tip(t!("toolbar.run_hint").into_owned()))
                    .child(crate::shell::icons::icon("play").size(px(12.)))
                    .child(bar_text(t!("toolbar.run").into_owned(), scale::TX_BASE, cx))
                    .child(bar_mono("Ctrl+Enter", scale::TX_XS, cx).opacity(0.55))
                    .when(can_run, |d| {
                        d.on_click(cx.listener(move |this, _, window, cx| {
                            this.run_tab(tab_a.clone(), RunMode::Current, None, window, cx)
                        }))
                    })
                    .test_support(),
            )
            .child(div().h_full().w(px(1.)).bg(if prod {
                t.red
            } else {
                hsla(0.07, 0.24, 0.08, 0.25)
            }))
            .child(
                div()
                    .w(px(scale::H_COMPACT))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(caret),
            )
            .test_support()
            .into_any_element()
    }

    /// Run, Explain, Format, Find, Save and the right-panel toggle.
    fn header_actions(
        &self,
        run: AnyElement,
        tab: &Entity<QueryTab>,
        can_explain: bool,
        tight: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let tab_s = tab.clone();
        h_flex()
            .flex_none()
            .gap(px(scale::S3))
            .items_center()
            .child(run)
            .when(can_explain, |h| {
                h.child(
                    h_flex()
                        .id("explain")
                        .flex_none()
                        .h(px(scale::H_CONTROL))
                        .px(px(scale::S4))
                        .gap(px(scale::S3))
                        .items_center()
                        .rounded(px(scale::R_MD))
                        .border_1()
                        .border_color(t.ln2)
                        .text_size(px(scale::TX_BASE))
                        .text_color(t.tx2)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hv))
                        .tooltip(tip(t!("explain.tooltip").into_owned()))
                        .child(crate::shell::icons::icon("explain").size(px(14.)))
                        .when(!tight, |d| {
                            d.child(bar_text(
                                t!("explain.button").into_owned(),
                                scale::TX_BASE,
                                cx,
                            ))
                        })
                        .on_click(
                            cx.listener(|this, _, window, cx| this.explain(false, window, cx)),
                        )
                        .test_support(),
                )
            })
            .child(div().flex_none().w(px(1.)).h(px(16.)).mx(px(2.)).bg(t.on))
            .child(
                ib(
                    "format",
                    crate::shell::icons::icon("format"),
                    scale::H_CONTROL,
                    false,
                    cx,
                )
                .tooltip(tip(t!("format.tooltip").into_owned()))
                .on_click(cx.listener(|this, _, window, cx| this.format_sql(window, cx))),
            )
            .child(
                ib(
                    "find",
                    crate::shell::icons::icon("search"),
                    scale::H_CONTROL,
                    false,
                    cx,
                )
                .tooltip(tip(t!("find.tooltip").into_owned()))
                .on_click(cx.listener(|this, _, window, cx| this.find_replace(false, window, cx))),
            )
            .child(
                ib(
                    "save",
                    crate::shell::icons::icon("save"),
                    scale::H_CONTROL,
                    false,
                    cx,
                )
                .tooltip(tip(t!("shell.save").into_owned()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.save_tab(tab_s.clone(), false, false, window, cx)
                })),
            )
            .child(
                ib(
                    "panel-toggle",
                    crate::shell::icons::icon("panel-right"),
                    scale::H_CONTROL,
                    self.right_panel.is_some(),
                    cx,
                )
                .tooltip(tip(t!("shell.right_panel").into_owned()))
                .on_click(cx.listener(|this, _, _, cx| {
                    let p = if this.right_panel.is_some() {
                        None
                    } else {
                        Some(RightPanel::Schema)
                    };
                    this.set_right_panel(p, cx);
                })),
            )
    }
}

/// `s` cut to `max` characters, ending in "…" when it was longer.
fn short_label(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The file name of a path-like database (SQLite); other names unchanged.
fn db_file_name(db: &str) -> &str {
    db.rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(db)
}

#[cfg(test)]
mod tests {
    use super::{db_file_name, short_label};

    #[test]
    fn labels_are_shortened() {
        assert_eq!(short_label("blog", 24), "blog");
        assert_eq!(short_label("abcdef", 4), "abc…");
        assert_eq!(short_label("連線名稱很長很長", 5), "連線名稱…");
        assert_eq!(db_file_name("C:/data/demo.db"), "demo.db");
        assert_eq!(db_file_name(r"C:\data\demo.db"), "demo.db");
        assert_eq!(db_file_name("blog"), "blog");
        assert_eq!(db_file_name("dir/"), "dir/");
    }
}
