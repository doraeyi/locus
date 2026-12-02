use super::*;

impl HistoryPage {
    pub(super) fn render_detail(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let Some((e, text)) = self.detail_text(cx) else {
            return div().into_any_element();
        };
        let conn = self.conn(&e.conn_id).cloned();
        let known = conn.is_some();
        let status = e.status();
        let result = match (status, &e.error) {
            (Status::Failed, Some(err)) => err.clone(),
            (Status::Cancelled, _) => t!("hp.cancelled").into_owned(),
            _ => e.rows.map(locus_core::util::fmt::rows).unwrap_or_default(),
        };
        let via = e
            .mcp_client
            .as_ref()
            .map(|c| format!(" · MCP: {c}"))
            .unwrap_or_default();
        let info = format!(
            "{} · {} · {}{}{}{via}",
            locus_core::workspace::history::format_time(e.at),
            conn.as_ref()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| t!("hp.unknown_conn").into_owned()),
            locus_core::util::fmt::duration(Duration::from_millis(e.ms)),
            if status == Status::Failed || result.is_empty() {
                ""
            } else {
                " · "
            },
            if status == Status::Failed {
                String::new()
            } else {
                result
            },
        );
        let bar = self.detail_bar(&e, info, known, cx);
        let body = self.detail_body(&e, text, status, cx);
        v_flex()
            .flex_none()
            .h(relative(0.4))
            .border_t_1()
            .border_color(t.ln2)
            .child(bar)
            .child(body)
            .into_any_element()
    }

    /// Info line (time, connection, duration, result) with Copy / Open / Re-run.
    fn detail_bar(&self, e: &Entry, info: String, known: bool, cx: &mut Context<Self>) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let (sql_copy, sql_open, sql_rerun) = (e.sql.clone(), e.sql.clone(), e.sql.clone());
        let (p_open, p_rerun) = (e.params.clone(), e.params.clone());
        let (c_open, c_rerun) = (e.conn_id.clone(), e.conn_id.clone());
        let btn = |id: &'static str, label: String| Button::new(id).label(label);
        h_flex()
            .flex_none()
            .h(px(H_TAB - S2))
            .px(px(S6))
            .gap(px(8.))
            .items_center()
            .border_b_1()
            .border_color(t.ln)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(TX_SM))
                    .line_height(relative(1.4))
                    .text_color(t.tx3)
                    .child(info),
            )
            .child(
                btn("hp-copy", t!("hp.copy").into_owned()).on_click(cx.listener(
                    move |_, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(sql_copy.clone()));
                    },
                )),
            )
            .child(
                btn("hp-open", t!("hp.open").into_owned())
                    .disabled(!known)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(HistoryPageEvent::Open {
                            conn_id: c_open.clone(),
                            sql: sql_open.clone(),
                            params: p_open.clone(),
                        });
                    })),
            )
            .child(
                btn("hp-rerun", t!("hp.rerun").into_owned())
                    .primary()
                    .disabled(!known)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(HistoryPageEvent::Rerun {
                            conn_id: c_rerun.clone(),
                            sql: sql_rerun.clone(),
                            params: p_rerun.clone(),
                        });
                    })),
            )
    }

    /// The statement (highlighted), its parameters and, for a failed run, the error.
    fn detail_body(
        &self,
        e: &Entry,
        text: SharedString,
        status: Status,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        div()
            .id("hp-detail-body")
            .flex_1()
            .min_h_0()
            .relative()
            .child(
                v_flex()
                    .id("hp-detail-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.detail_scroll)
                    .px(px(S6))
                    .py(px(S5))
                    .gap(px(8.))
                    .children((status == Status::Failed).then(|| {
                        div()
                            .flex_none()
                            .px(px(S4))
                            .py(px(S2))
                            .rounded(px(R_SM))
                            .bg(t.red.opacity(0.12))
                            .text_color(t.red_text)
                            .text_size(px(12.))
                            .whitespace_normal()
                            .child(e.error.clone().unwrap_or_default())
                    }))
                    .children((!e.params.is_empty()).then(|| {
                        let list = e
                            .params
                            .iter()
                            .map(|p| {
                                if p.ty == "null" {
                                    format!("{} = NULL", p.name)
                                } else {
                                    format!("{} = {}  ({})", p.name, p.value, p.ty)
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        v_flex()
                            .flex_none()
                            .gap(px(2.))
                            .child(
                                div()
                                    .text_size(px(TX_XS))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.tx3)
                                    .child(t!("hp2.params").into_owned()),
                            )
                            .child(
                                div()
                                    .font_family(mono.clone())
                                    .text_size(px(TX_SM))
                                    .text_color(t.tx2)
                                    .whitespace_normal()
                                    .child(list),
                            )
                    }))
                    .child(
                        div()
                            .font_family(mono)
                            .text_size(px(TX_BASE))
                            .line_height(px(19.))
                            .text_color(t.tx)
                            .child(highlighted(text, t.dark)),
                    ),
            )
            .vertical_scrollbar(&self.detail_scroll)
    }
}
