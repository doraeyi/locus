use super::*;

fn pane_footer(text: String, cx: &App) -> impl IntoElement {
    let t = crate::shell::theme::tokens(cx);
    h_flex()
        .id("pane-footer")
        .flex_none()
        .h(px(H_BAR + S1))
        .px(px(S6))
        .gap(px(S5))
        .items_center()
        .border_t_1()
        .border_color(t.ln)
        .text_size(px(TX_XS))
        .text_color(t.tx3)
        .child(div().min_w_0().truncate().child(text))
}
impl QueryTab {
    pub fn render_no_data(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(S3))
            .text_size(px(TX_SM))
            .text_color(t.tx3)
            .child(
                div()
                    .text_size(px(TX_BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.tx2)
                    .child(t!("rt.no_result_title").to_string()),
            )
            .child(
                div()
                    .max_w(px(380.))
                    .text_center()
                    .whitespace_normal()
                    .child(t!("rt.no_result_body").to_string()),
            )
            .child(
                Button::new("go-messages")
                    .label(t!("rt.view_messages").to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.ui.special = None;
                        this.out.active = this.out.results.len();
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    pub fn render_plan(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        let centered = |title: String, body: Option<String>, color: Hsla| {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap(px(S3))
                .text_size(px(TX_SM))
                .text_color(t.tx3)
                .child(
                    div()
                        .text_size(px(TX_BASE))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color)
                        .child(title),
                )
                .children(body.map(|b| {
                    div()
                        .max_w(px(560.))
                        .text_center()
                        .whitespace_normal()
                        .child(b)
                }))
        };
        let (body, footer): (AnyElement, String) = match &self.ui.plan {
            PlanState::Idle => (
                centered(
                    t!("plan.idle_title").into_owned(),
                    Some(t!("plan.idle_body").into_owned()),
                    t.tx2,
                )
                .into_any_element(),
                "—".into(),
            ),
            PlanState::Running { analyze } => {
                let k = if *analyze {
                    "plan.running_analyze"
                } else {
                    "plan.running"
                };
                (
                    centered(t!(k).into_owned(), None, t.tx2).into_any_element(),
                    "—".into(),
                )
            }
            PlanState::Failed { msg, .. } => (
                centered(
                    t!("plan.failed").into_owned(),
                    Some(msg.clone()),
                    t.red_text,
                )
                .into_any_element(),
                "—".into(),
            ),
            PlanState::Done { plan, sql, elapsed } => {
                let mut list = v_flex()
                    .id("plan-rows")
                    .size_full()
                    .overflow_y_scroll()
                    .px(px(S6))
                    .py(px(S5));
                list = list.child(
                    div()
                        .pb(px(8.))
                        .text_size(px(TX_MONO))
                        .font_family(mono.clone())
                        .text_color(t.tx4)
                        .truncate()
                        .child(sql.split_whitespace().collect::<Vec<_>>().join(" ")),
                );
                for (i, n) in plan.nodes.iter().enumerate() {
                    list = list.child(plan_node_row(i, n, &mono, t));
                }
                let parts = plan_footer_parts(plan, *elapsed);
                (list.into_any_element(), parts.join(" · "))
            }
        };
        v_flex()
            .size_full()
            .child(div().flex_1().min_h_0().child(body))
            .child(pane_footer(footer, cx))
            .into_any_element()
    }

    pub fn render_stats(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        if !self.has_run {
            return v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_size(px(TX_SM))
                .text_color(t.tx3)
                .child(t!("stats.never").to_string())
                .into_any_element();
        }
        let st = self.status.read(cx);
        let phase = st.phase;
        let elapsed = st.elapsed_now();
        let affected: u64 = self
            .out
            .messages
            .iter()
            .filter_map(|m| {
                if let MsgKind::Affected(n) = m.kind {
                    Some(n)
                } else {
                    None
                }
            })
            .sum();
        let kinds = {
            let mut v: Vec<String> = Vec::new();
            for c in locus_core::query::types::classify_script(&self.last_sql) {
                let k = if c.keyword.is_empty() {
                    "?".to_string()
                } else {
                    c.keyword
                };
                if !v.contains(&k) {
                    v.push(k);
                }
            }
            v.join(", ")
        };
        let mut rows: Vec<(String, String)> = vec![
            (t!("stats.status").into_owned(), phase.label()),
            (t!("stats.kind").into_owned(), kinds),
            (
                t!("stats.statements").into_owned(),
                self.out
                    .messages
                    .iter()
                    .filter(|m| !matches!(m.kind, MsgKind::Error(..)) || true)
                    .count()
                    .to_string(),
            ),
            (
                t!("stats.rows").into_owned(),
                fmt::count(self.out.rows_total),
            ),
            (
                t!("stats.affected").into_owned(),
                if self
                    .out
                    .messages
                    .iter()
                    .any(|m| matches!(m.kind, MsgKind::Affected(_)))
                {
                    fmt::count(affected)
                } else {
                    "—".into()
                },
            ),
            (t!("stats.elapsed").into_owned(), fmt::duration(elapsed)),
        ];
        if let Some(fr) = self.ui.timing.first_row {
            rows.push((t!("stats.first_row").into_owned(), fmt::duration(fr)));
            if let Some(end) = self.ui.timing.end {
                rows.push((
                    t!("stats.fetch").into_owned(),
                    fmt::duration(end.saturating_sub(fr)),
                ));
            }
        }
        rows.push((
            t!("stats.row_limit").into_owned(),
            self.limit
                .map(fmt::count)
                .unwrap_or_else(|| t!("limit.unlimited").into_owned()),
        ));
        if let Some(n) = self.truncated_at() {
            rows.push((t!("stats.truncated").into_owned(), fmt::count(n)));
        }
        let mut grid = h_flex().flex_wrap().gap_x(px(48.)).items_start();
        for (k, v) in rows {
            grid = grid.child(
                h_flex()
                    .w(px(340.))
                    .h(px(28.))
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(t.ln)
                    .child(div().text_color(t.tx3).child(k))
                    .child(
                        div()
                            .text_size(px(TX_SM))
                            .font_family(mono.clone())
                            .child(v),
                    ),
            );
        }
        let footer = t!(
            "stats.footer",
            phase = phase.label(),
            elapsed = fmt::duration(elapsed)
        )
        .into_owned();
        v_flex()
            .size_full()
            .child(
                div()
                    .id("stats")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(S6))
                    .py(px(S4))
                    .text_size(px(TX_BASE))
                    .child(grid),
            )
            .child(pane_footer(footer, cx))
            .into_any_element()
    }

    pub fn messages_footer(&self, cx: &App) -> impl IntoElement {
        pane_footer(
            t!(
                "rt.messages_footer",
                n = self.out.messages.len().to_string()
            )
            .into_owned(),
            cx,
        )
    }
}
/// One operator of the plan: tree glyph, name, detail and the share bar.
fn plan_node_row(
    i: usize,
    n: &plan::PlanNode,
    mono: &SharedString,
    t: &crate::shell::theme::Tokens,
) -> Stateful<Div> {
    let share = n.share;
    h_flex()
        .id(("plan-node", i))
        .h(px(28.))
        .flex_none()
        .pl(px(n.depth as f32 * 18.))
        .items_center()
        .border_b_1()
        .border_color(t.ln)
        .child(
            div()
                .mr(px(8.))
                .font_family(mono.clone())
                .text_color(t.tx4)
                .child("└"),
        )
        .child(
            div()
                .min_w(px(132.))
                .whitespace_nowrap()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.acc_text)
                .child(n.op.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(TX_MONO))
                .font_family(mono.clone())
                .text_color(t.tx3)
                .child(n.detail.clone()),
        )
        .child(
            div()
                .flex_none()
                .w(px(120.))
                .h(px(4.))
                .mx(px(12.))
                .rounded(px(2.))
                .bg(t.on)
                .overflow_hidden()
                .when_some(share, |d, s| {
                    d.child(
                        div()
                            .h(px(4.))
                            .w(relative((s / 100.0) as f32))
                            .bg(t.acc)
                            .opacity(0.8),
                    )
                }),
        )
        .child(
            div()
                .flex_none()
                .w(px(40.))
                .text_right()
                .text_size(px(TX_XS))
                .font_family(mono.clone())
                .text_color(t.tx3)
                .child(
                    share
                        .map(|s| {
                            if s < 1.0 && s > 0.0 {
                                "<1%".to_string()
                            } else {
                                format!("{:.0}%", s)
                            }
                        })
                        .unwrap_or_else(|| "–".into()),
                ),
        )
}

/// Footer pieces of a finished plan: cost, actual time, planning time, basis and the round trip.
fn plan_footer_parts(plan: &Plan, elapsed: std::time::Duration) -> Vec<String> {
    let basis = match plan.basis {
        Basis::Cost => t!("plan.basis_cost"),
        Basis::Time => t!("plan.basis_time"),
        Basis::Rows => t!("plan.basis_rows"),
        Basis::None => t!("plan.basis_none"),
    }
    .into_owned();
    let mut parts = Vec::new();
    if let Some(c) = plan.total_cost {
        parts.push(t!("plan.cost", v = format!("{c:.2}")).into_owned());
    }
    if plan.analyze {
        parts.push(match plan.exec_ms {
            Some(ms) => t!("plan.actual", v = format!("{ms:.2}")).into_owned(),
            None => t!("plan.actual_run").into_owned(),
        });
    }
    if let Some(ms) = plan.plan_ms {
        parts.push(t!("plan.planning", v = format!("{ms:.2}")).into_owned());
    }
    parts.push(basis);
    parts.push(t!("plan.took", v = fmt::duration(elapsed)).into_owned());
    parts
}
