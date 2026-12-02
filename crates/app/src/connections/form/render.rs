use super::*;

impl Render for ConnForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let left = self.render_left(cx);
        let right = self.render_right(cx);

        let error = self
            .error
            .clone()
            .map(|e| div().text_sm().text_color(theme.danger).child(e));
        let test = self.render_test_result(cx);
        let footer = self.render_footer(cx);

        v_flex()
            .id("conn-form")
            .gap(px(S6))
            .child(h_flex().gap_4().items_start().child(left).child(right))
            .children(error)
            .children(test)
            .children(self.trust.clone().map(|(host, port)| {
                Button::new("ssh-trust")
                    .outline()
                    .label(t!("ssh.trust", host = host.clone()).to_string())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let path = locus_paths::known_hosts_file().unwrap_or_default();
                        match locus_core::connection::tunnel::trust_pending(&path, &host, port) {
                            Ok(_) => {
                                this.trust = None;
                                this.test(cx);
                            }
                            Err(e) => this.test = Some(TestState::Failed(e)),
                        }
                        cx.notify();
                    }))
            }))
            .child(footer)
    }
}

impl ConnForm {
    /// Left column: engine list and the existing connections to reuse.
    fn render_left(&self, cx: &mut Context<Self>) -> Div {
        // Left: engines.
        let mut engines = v_flex()
            .w(px(184.))
            .flex_none()
            .gap_1()
            .p_2()
            .rounded_lg()
            .bg(crate::shell::theme::tokens(cx).hv);
        engines = engines.child(
            div()
                .px_2()
                .pb_1()
                .text_size(px(TX_XS))
                .font_semibold()
                .text_color(crate::shell::theme::tokens(cx).tx3)
                .child(t!("conn.engine").to_uppercase()),
        );
        for (i, spec) in engine::specs().iter().enumerate() {
            let selected = self.kind == spec.kind;
            let k = spec.kind;
            engines = engines.child(
                h_flex()
                    .id(("engine", i))
                    .gap_2()
                    .px_2()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .items_center()
                    .when(selected, |d| d.bg(crate::shell::theme::tokens(cx).on))
                    .when(!selected, |d| {
                        d.hover(|s| s.bg(crate::shell::theme::tokens(cx).hv))
                    })
                    .child(
                        div()
                            .size(px(24.))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_semibold()
                            .text_color(gpui_kit::white())
                            .bg(hsla(spec.badge_hue, 0.6, 0.45, 1.0))
                            .child(spec.badge_letter),
                    )
                    .child(div().text_sm().truncate().child(spec.label))
                    .on_click(cx.listener(move |this, _, window, cx| this.set_kind(k, window, cx))),
            );
        }
        let t3 = crate::shell::theme::tokens(cx);
        let mut left = v_flex().w(px(200.)).flex_none().gap(px(S5)).child(engines);
        if !self.existing.is_empty() {
            let mut list = v_flex()
                .id("existing-conns")
                .max_h(px(180.))
                .overflow_y_scroll()
                .gap(px(S1));
            for (i, c) in self.existing.iter().enumerate() {
                let id = c.id.clone();
                list = list.child(
                    h_flex()
                        .id(("existing", i))
                        .h(px(H_ROW))
                        .px(px(S4))
                        .gap(px(S4))
                        .items_center()
                        .rounded(px(R_MD))
                        .cursor_pointer()
                        .hover(|s| s.bg(t3.hv))
                        .child(
                            crate::shell::icons::icon("db")
                                .size(px(14.))
                                .text_color(t3.tx3),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(TX_BASE))
                                .child(c.name.clone()),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ConnFormEvent::UseExisting(id.clone()))
                        })),
                );
            }
            left = left.child(
                v_flex()
                    .gap(px(S2))
                    .child(
                        div()
                            .px(px(S4))
                            .text_size(px(TX_XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t3.tx3)
                            .child(t!("t4.existing").to_string().to_uppercase()),
                    )
                    .child(list),
            );
        }
        left
    }

    /// Right column: URL field, page tabs and the page in front.
    fn render_right(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let tab = |id: &'static str, label: String, page: Page, cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .selected(self.page == page)
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    cx.notify();
                }))
        };
        let tabs = h_flex()
            .gap_1()
            .pb_2()
            .border_b_1()
            .border_color(theme.border)
            .child(tab(
                "page-general",
                t!("conn.page_general").into_owned(),
                Page::General,
                cx,
            ))
            .when(engine::spec(self.kind).supports_ssh, |v| {
                v.child(tab("page-ssh", t!("ssh.page").into_owned(), Page::Ssh, cx))
            })
            .when(engine::spec(self.kind).supports_tls, |v| {
                v.child(tab(
                    "page-tls",
                    t!("conn.page_tls").into_owned(),
                    Page::Tls,
                    cx,
                ))
            })
            .child(tab(
                "page-appearance",
                t!("conn.page_appearance").into_owned(),
                Page::Appearance,
                cx,
            ))
            .when(engine::spec(self.kind).supports_mcp, |v| {
                v.child(tab(
                    "page-mcp",
                    t!("mcp.form_page").into_owned(),
                    Page::Mcp,
                    cx,
                ))
            });
        let page = match self.page {
            Page::General => self.render_general(cx),
            Page::Ssh => self.ssh.render(cx),
            Page::Tls => self.render_tls(cx),
            Page::Appearance => self.render_appearance(cx),
            Page::Mcp => self.render_mcp(cx),
        };
        let url = v_flex()
            .gap(px(S3))
            .child(
                Input::new(&self.url)
                    .px(px(crate::shell::scale::S5))
                    .prefix(
                        Icon::new(IconName::ExternalLink)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .cleanable(true),
            )
            .when_some(self.url_note.clone(), |v, n| {
                v.child(
                    div()
                        .text_size(px(TX_SM))
                        .text_color(crate::shell::theme::tokens(cx).tx3)
                        .child(n),
                )
            });
        v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(S5))
            .child(url)
            .child(tabs)
            .child(div().id("conn-page").min_h(px(320.)).child(page))
    }

    /// Result of "Test": spinner, tick or cross with its message.
    fn render_test_result(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let theme = cx.theme().clone();
        self.test.as_ref().map(|s| {
            let (icon, text): (AnyElement, String) = match s {
                TestState::Running => (
                    gpui_kit::component::spinner::Spinner::new()
                        .small()
                        .color(theme.muted_foreground)
                        .into_any_element(),
                    t!("conn.testing").into_owned(),
                ),
                TestState::Ok(m) => (
                    Icon::new(IconName::CircleCheck)
                        .text_color(theme.success)
                        .into_any_element(),
                    m.clone(),
                ),
                TestState::Failed(m) => (
                    Icon::new(IconName::CircleX)
                        .text_color(theme.danger)
                        .into_any_element(),
                    m.clone(),
                ),
            };
            h_flex()
                .id("test-result")
                .gap_2()
                .items_start()
                .text_sm()
                .child(div().flex_none().mt_0p5().child(icon))
                .child(div().flex_1().min_w_0().whitespace_normal().child(text))
        })
    }

    /// Test / Cancel / Save.
    fn render_footer(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        h_flex()
            .gap_2()
            .pt(px(S5))
            .items_center()
            .border_t_1()
            .border_color(theme.border)
            .child(
                Button::new("test")
                    .outline()
                    .icon(IconName::RefreshCw)
                    .label(t!("conn.test").to_string())
                    .loading(matches!(self.test, Some(TestState::Running)))
                    .disabled(matches!(self.test, Some(TestState::Running)))
                    .on_click(cx.listener(|this, _, _, cx| this.test(cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("cancel")
                    .ghost()
                    .label(t!("common.cancel").to_string())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnFormEvent::Cancelled))),
            )
            .child(
                Button::new("save")
                    .primary()
                    .label(t!("common.save").to_string())
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
    }
}
