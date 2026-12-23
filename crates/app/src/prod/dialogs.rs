use super::*;
use crate::ui::input;

impl Locus {
    fn first_non_prod(&self) -> Option<String> {
        self.space()
            .connections
            .iter()
            .filter_map(|id| self.conns.iter().find(|c| &c.id == id))
            .find(|c| c.env != Env::Prod)
            .map(|c| c.id.clone())
    }

    /// Opens a copy of the tab on another connection (not run).
    fn duplicate_tab_to(
        &mut self,
        tab: &Entity<QueryTab>,
        conn_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = tab
            .read(cx)
            .editor
            .read(cx)
            .state
            .read(cx)
            .value()
            .to_string();
        let mut data = self.blank_tab(Some(conn_id), cx);
        data.sql = text;
        let new = self.make_tab(&data, window, cx);
        let s = self.space_mut();
        s.add_tab(new, cx);
        s.show_alone(&data.id, cx);
        self.sync_space_conns(self.active_space, cx);
        self.focus_editor(window, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    pub(super) fn open_blocked(
        &mut self,
        g: Gated,
        info: WriteInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity().downgrade();
        let alt = self.first_non_prod();
        window.open_pop_dialog(cx, move |dialog, _, cx| {
            let t = crate::shell::theme::tokens(cx);
            let kw = keywords_text(&info);
            let body = t!("prod.blocked_body", kw = kw, name = g.conn.name.clone()).into_owned();
            let (me1, me2, me3) = (me.clone(), me.clone(), me.clone());
            let (g1, g2) = (g.clone(), g.clone());
            let mut buttons = h_flex()
                .gap(px(S4))
                .items_center()
                .child(div().flex_1())
                .child(
                    btn::secondary("blk-cancel")
                        .label(t!("common.cancel").to_string())
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                );
            if let (Some(alt), Some(_)) = (alt.clone(), g.tab.as_ref()) {
                buttons = buttons.child(
                    btn::secondary("blk-elsewhere")
                        .label(t!("prod.run_elsewhere").to_string())
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            let (alt, Some(tab)) = (alt.clone(), g1.tab.clone()) else {
                                return;
                            };
                            let _ = me1.update(cx, |this, cx| {
                                this.duplicate_tab_to(&tab, alt, window, cx)
                            });
                        }),
                );
            }
            buttons = buttons.child(
                btn::danger("blk-unlock")
                    .label(t!("prod.unlock_more").to_string())
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let g = g2.clone();
                        let then: Cont =
                            Rc::new(move |wb, window, cx| wb.gate(g.clone(), window, cx));
                        let id = g2.conn.id.clone();
                        let _ =
                            me2.update(cx, |this, cx| this.open_unlock(id, Some(then), window, cx));
                    }),
            );
            let _ = &me3;
            dialog
                .title(t!("prod.blocked_title").to_string())
                .w(px(W_DLG_M))
                .child(
                    v_flex()
                        .gap(px(S5))
                        .child(warn_box("lock", body, t, cx))
                        .child(sql_preview(&g.preview, t, cx))
                        .child(buttons),
                )
        });
    }

    pub(super) fn open_confirm(
        &mut self,
        g: Gated,
        info: WriteInfo,
        type_keyword: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity().downgrade();
        let db = g.conn.database.clone().unwrap_or_else(|| "—".into());
        let maria = self
            .conn_version(&g.conn.id)
            .is_some_and(|v| v.contains("MariaDB"));
        let typed = type_keyword
            .as_ref()
            .map(|_| cx.new(|cx| InputState::new(window, cx)));
        let first = Cell::new(true);
        let keyword = type_keyword.unwrap_or_default();
        let prod = g.conn.env == Env::Prod;
        let estimate = self.start_estimate(&g, window, cx);
        window.open_pop_dialog(cx, move |dialog, window, cx| {
            let t = crate::shell::theme::tokens(cx);
            if first.replace(false)
                && let Some(i) = &typed
            {
                i.read(cx).focus_handle(cx).focus(window, cx);
            }
            let kw_shown = info.keyword().to_string();
            let target = confirm_target(&g, maria, &db, cx);
            let mut body = v_flex().gap_3().child(target);
            if info.count > 1 || info.keywords.len() > 1 {
                body = body.child(
                    div()
                        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
                        .child(
                            t!(
                                "prod.confirm_multi",
                                n = info.count.to_string(),
                                kws = keywords_text(&info)
                            )
                            .into_owned(),
                        ),
                );
            }
            if info.missing_where {
                body = body.child(warn_box(
                    "warn",
                    t!("prod.confirm_no_where").into_owned(),
                    t,
                    cx,
                ));
            }
            if let Some(line) = estimate
                .as_ref()
                .and_then(|e| super::estimate::estimate_line(*e.cell.borrow(), t))
            {
                body = body.child(line);
            }
            body = body.child(sql_preview(&g.preview, t, cx));
            if prod {
                body = body.child(
                    div()
                        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                        .text_color(t.tx3)
                        .child(t!("gate.fn_note").into_owned()),
                );
            }
            let ok = match &typed {
                Some(i) => guard::keyword_ok(&i.read(cx).value(), &keyword),
                None => true,
            };
            if let Some(i) = &typed {
                body = body.child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_size(crate::shell::scale::text_rem(
                                    crate::shell::scale::TX_SM,
                                ))
                                .text_color(t.tx3)
                                .child(t!("prod.confirm_type", kw = keyword.clone()).into_owned()),
                        )
                        .child(input::field(i)),
                );
            }
            let run_label = t!("prod.confirm_btn", kw = kw_shown).to_string();
            let run_click = confirm_run_click(me.clone(), g.clone(), info.clone());
            let enter = run_click.clone();
            let run_btn = run_click.clone();
            let run = if prod {
                btn::danger("confirm-run")
            } else {
                btn::primary("confirm-run")
            }
            .label(run_label)
            .disabled(!ok)
            .on_click(move |e, w, cx| run_btn(e, w, cx));
            body = body.child(
                h_flex()
                    .gap(px(S4))
                    .items_center()
                    .child(div().flex_1())
                    .child(
                        btn::secondary("confirm-cancel")
                            .label(t!("common.cancel").to_string())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(run),
            );
            // Enter activates the primary button (once its guard is satisfied), never just closes.
            dialog
                .title(t!("prod.confirm_title", kw = kw_shown).to_string())
                .w(px(W_DLG_M))
                .child(body)
                .on_ok(move |e, w, cx| {
                    if ok {
                        enter(e, w, cx);
                    }
                    false
                })
        });
    }

    /// A Production write requested by an MCP client: Allow runs it, Deny / closing /
    /// 60 s without an answer refuses it. The `slot` answers the waiting request;
    /// dropping it (dialog gone) is a Deny.
    pub(crate) fn open_mcp_confirm(
        &mut self,
        conn: SavedConnection,
        client: String,
        sql: String,
        info: WriteInfo,
        slot: Rc<std::cell::RefCell<crate::mcp::Slot>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = slot.borrow().id;
        self.prod.mcp_open = Some(id);
        let db = conn.database.clone().unwrap_or_else(|| "—".into());
        let maria = self
            .conn_version(&conn.id)
            .is_some_and(|v| v.contains("MariaDB"));
        let g = Gated {
            tab: None,
            conn,
            classified: Vec::new(),
            preview: sql,
            go: Rc::new(|_, _, _| {}),
        };
        let secs = locus_mcp::tools::CONFIRM_TIMEOUT.as_secs();
        window.open_pop_dialog(cx, move |dialog, _, cx| {
            let t = crate::shell::theme::tokens(cx);
            let answer = |slot: &Rc<std::cell::RefCell<crate::mcp::Slot>>, yes: bool| {
                if let Some(tx) = slot.borrow_mut().reply.take() {
                    let _ = tx.send(yes);
                }
            };
            let mut body = v_flex()
                .gap(px(S5))
                .child(confirm_target(&g, maria, &db, cx))
                .child(warn_box(
                    "warn",
                    t!(
                        "mcp.confirm_body",
                        client = client.clone(),
                        n = info.count.to_string(),
                        kws = keywords_text(&info)
                    )
                    .into_owned(),
                    t,
                    cx,
                ));
            if info.missing_where {
                body = body.child(warn_box(
                    "warn",
                    t!("prod.confirm_no_where").into_owned(),
                    t,
                    cx,
                ));
            }
            let (s1, s2) = (slot.clone(), slot.clone());
            body = body
                .child(sql_preview(&g.preview, t, cx))
                .child(
                    div()
                        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                        .text_color(t.tx3)
                        .child(t!("mcp.confirm_timeout", n = secs.to_string()).into_owned()),
                )
                .child(
                    h_flex()
                        .gap(px(S4))
                        .items_center()
                        .child(div().flex_1())
                        .child(
                            btn::secondary("mcp-deny")
                                .label(t!("mcp.deny").into_owned())
                                .on_click(move |_, window, cx| {
                                    answer(&s1, false);
                                    window.close_dialog(cx);
                                }),
                        )
                        .child(
                            btn::danger("mcp-allow")
                                .label(t!("mcp.allow").into_owned())
                                .on_click(move |_, window, cx| {
                                    answer(&s2, true);
                                    window.close_dialog(cx);
                                }),
                        ),
                );
            dialog
                .title(t!("mcp.confirm_title").into_owned())
                .w(px(W_DLG_M))
                .child(body)
        });
    }

    /// The unlock dialog. `then` runs after a successful unlock.
    pub(crate) fn open_unlock(
        &mut self,
        conn_id: String,
        then: Option<Cont>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.conns.iter().find(|c| c.id == conn_id).cloned() else {
            return;
        };
        let engine = self
            .conn_version(&c.id)
            .unwrap_or_else(|| engine_label(c.kind).to_string());
        let host = format!("{}:{}", c.host, c.port);
        let name_in = cx.new(|cx| InputState::new(window, cx));
        let reason_in =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("prod.reason_ph").to_string()));
        let mode = Rc::new(Cell::new(UnlockMode::Timed));
        let first = Cell::new(true);
        let me = cx.entity().downgrade();
        let secs = guard::unlock_duration().as_secs();
        let timed_label = match secs {
            60 => t!("prod.dur_minute"),
            s if s >= 60 => t!("prod.dur_minutes", n = (s / 60).to_string()),
            s => t!("prod.dur_seconds", n = s.to_string()),
        }
        .into_owned();
        let copied = Rc::new(Cell::new(false));
        window.open_pop_dialog(cx, move |dialog, window, cx| {
            let t = crate::shell::theme::tokens(cx);
            if first.replace(false) {
                // The name is the one required field; the reason is optional.
                name_in.read(cx).focus_handle(cx).focus(window, cx);
            }
            let typed = name_in.read(cx).value().to_string();
            let reason = reason_in.read(cx).value().to_string();
            let ok = guard::unlock_ok(&typed, &c.name);
            let warn = t!(
                "prod.unlock_warn",
                name = c.name.clone(),
                engine = engine.clone(),
                host = host.clone()
            )
            .into_owned();
            let mut segs = Vec::new();
            for (i, (m, label)) in [
                (UnlockMode::Timed, timed_label.clone()),
                (UnlockMode::NextRun, t!("prod.dur_next").into_owned()),
                (
                    UnlockMode::UntilDisconnect,
                    t!("prod.dur_disc").into_owned(),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let cell = mode.clone();
                segs.push(SegItem::new(
                    SharedString::from(format!("unlock-dur-{i}")),
                    label,
                    mode.get() == m,
                    Rc::new(move |_, _, cx| {
                        cell.set(m);
                        cx.refresh_windows();
                    }),
                ));
            }
            let seg = seg_fill(segs, cx);
            let (me, id, then, mode, reason2) =
                (me.clone(), c.id.clone(), then.clone(), mode.clone(), reason);
            let field = |label: String, child: AnyElement| {
                v_flex()
                    .gap(px(S3))
                    .child(
                        div()
                            .text_size(text_rem(TX_SM))
                            .text_color(t.tx2)
                            .child(label),
                    )
                    .child(child)
            };
            dialog
                .title(t!("prod.unlock_title").to_string())
                .w(px(W_DLG_M))
                .child(
                    v_flex()
                        .gap(px(S5))
                        .child(warn_box("warn", warn, t, cx))
                        .child(field(t!("prod.unlock_for").into_owned(), seg))
                        .child(field(
                            t!("prod.reason").into_owned(),
                            input::field(&reason_in)
                                .id("unlock-reason")
                                .into_any_element(),
                        ))
                        .child(
                            v_flex()
                                .gap(px(S3))
                                .child(name_to_type(&c.name, copied.clone(), t, cx))
                                .child(input::field(&name_in).id("unlock-name")),
                        )
                        .child(
                            h_flex()
                                .gap(px(S4))
                                .items_center()
                                .child(div().flex_1())
                                .child(
                                    btn::secondary("unlock-cancel")
                                        .label(t!("common.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    btn::danger("unlock-ok")
                                        .label(t!("prod.unlock_btn").to_string())
                                        .disabled(!ok)
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let (id, then, m, reason) = (
                                                id.clone(),
                                                then.clone(),
                                                mode.get(),
                                                reason2.clone(),
                                            );
                                            let _ = me.update(cx, |this, cx| {
                                                this.do_unlock(&id, m, reason.trim(), cx);
                                                if let Some(then) = then {
                                                    then(this, window, cx);
                                                }
                                            });
                                        }),
                                ),
                        ),
                )
        });
    }

    /// Chip / bar action: unlock dialog when locked, lock now when unlocked.
    pub(crate) fn toggle_prod_lock(
        &mut self,
        conn_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.conns.iter().find(|c| c.id == conn_id).cloned() else {
            return;
        };
        if c.env != Env::Prod {
            return;
        }
        if self.conn_locked(&c) {
            self.open_unlock(conn_id.to_string(), None, window, cx);
        } else {
            self.relock(conn_id, "manual", cx);
        }
    }
}
/// Red warning box (`.warn` in the mockup).
fn warn_box(icon: &str, text: String, t: &crate::shell::theme::Tokens, _cx: &App) -> Div {
    h_flex()
        .gap(px(S5))
        .items_start()
        .px(px(S5))
        .py(px(S5))
        .rounded(px(R_MD))
        .border_1()
        .border_color(alpha(t.red, 0.3))
        .bg(alpha(t.red, 0.1))
        .text_color(t.tx)
        .child(
            div()
                .flex_none()
                .mt(px(2.))
                .text_color(t.red_text)
                .child(crate::shell::icons::icon(icon).size(px(14.))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .text_size(text_rem(TX_BASE))
                .child(text),
        )
}

/// "Type the connection name to confirm:" followed by the name as a chip that
/// copies it on click (a check replaces the copy icon once it was copied), so
/// the user can paste it instead of retyping.
fn name_to_type(
    name: &str,
    copied: Rc<Cell<bool>>,
    t: &crate::shell::theme::Tokens,
    cx: &App,
) -> Div {
    let done = copied.get();
    let text = name.to_string();
    h_flex()
        .flex_wrap()
        .gap(px(S3))
        .items_center()
        .text_size(text_rem(TX_SM))
        .child(
            div()
                .text_color(t.tx2)
                .child(t!("prod.type_name").into_owned()),
        )
        .child(
            h_flex()
                .id("unlock-name-copy")
                .min_w_0()
                .max_w_full()
                .h(px(H_COMPACT))
                .px(px(S3))
                .gap(px(S3))
                .items_center()
                .rounded(px(R_SM))
                .border_1()
                .border_color(t.ln2)
                .bg(t.hv)
                .text_color(t.tx1)
                .font_family(cx.theme().mono_font_family.clone())
                .cursor_pointer()
                .hover(|s| s.bg(t.on))
                .tooltip(tip(t!("prod.copy_name").into_owned()))
                .child(div().min_w_0().truncate().child(text.clone()))
                .child(
                    crate::shell::icons::icon(if done { "check" } else { "copy" })
                        .size(px(12.))
                        .flex_none()
                        .text_color(if done { t.grn_text } else { t.tx3 }),
                )
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    copied.set(true);
                    cx.refresh_windows();
                })
                .test_support(),
        )
}

/// SQL preview (`.sqlp`): monospace, first 40 lines.
fn sql_preview(sql: &str, t: &crate::shell::theme::Tokens, cx: &App) -> Stateful<Div> {
    let mut lines: Vec<String> = sql
        .lines()
        .take(40)
        .map(|l| {
            if l.is_empty() {
                " ".to_string()
            } else {
                l.chars().take(400).collect()
            }
        })
        .collect();
    if sql.lines().count() > 40 {
        lines.push("…".into());
    }
    v_flex()
        .id("sqlp")
        .max_h(px(150.))
        .overflow_y_scroll()
        .px(px(S5))
        .py(px(S4))
        .rounded(px(R_MD))
        .border_1()
        .border_color(t.ln)
        .bg(t.hv)
        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_MONO))
        .font_family(cx.theme().mono_font_family.clone())
        .children(
            lines
                .into_iter()
                .map(|l| div().whitespace_normal().child(l)),
        )
}

/// Engine badge (same look as the connection list's).
fn engine_badge(kind: DbKind, maria: bool, cx: &App) -> AnyElement {
    let size = crate::shell::theme::ChipSize {
        w: 20.,
        h: 18.,
        r: 5.,
        text: 9.5,
    };
    crate::shell::theme::engine_chip(kind, maria, size, cx)
}

/// "Target: engine badge, connection name, environment, database" row of the confirm dialog.
fn confirm_target(g: &Gated, maria: bool, db: &str, cx: &App) -> Div {
    let t = crate::shell::theme::tokens(cx);
    let (ebg, efg) = crate::shell::theme::env_colors(g.conn.env, cx);
    h_flex()
        .gap(px(S4))
        .text_size(text_rem(TX_SM))
        .items_center()
        .child(
            div()
                .text_color(t.tx3)
                .child(t!("prod.confirm_target").into_owned()),
        )
        .child(engine_badge(g.conn.kind, maria, cx))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(g.conn.name.clone()),
        )
        .child(
            div()
                .px(px(S3))
                .py(px(1.))
                .rounded(px(4.))
                .bg(ebg)
                .text_color(efg)
                .text_size(text_rem(TX_XS))
                .font_weight(FontWeight::SEMIBOLD)
                .child(g.conn.env.badge()),
        )
        .child(div().text_color(t.tx3).child(format!("· {db}")))
}

/// The confirm button: decides again when the lock came back, audits and runs the write.
fn confirm_run_click(
    me: WeakEntity<Locus>,
    g: Gated,
    info: WriteInfo,
) -> Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)> {
    let info2 = info;
    Rc::new(move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
        window.close_dialog(cx);
        let (g, info) = (g.clone(), info2.clone());
        let _ = me.update(cx, |this, cx| {
            // The lock may have come back while the dialog was open
            // (time is up, or Lock now): decide again.
            if g.conn.env == Env::Prod && this.conn_locked(&g.conn) {
                return this.gate(g, window, cx);
            }
            this.audit_write(&g.conn, "confirmed_sent", &info, &g.preview);
            this.mark_sent(&g.conn.id);
            (g.go.clone())(this, window, cx);
        });
    })
}
