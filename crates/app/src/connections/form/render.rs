use super::*;
use crate::ui::input;

/// What a dialog leaves free above and below itself, with its border.
const DIALOG_ROOM: f32 = 48.;

impl Render for ConnForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::shell::theme::tokens(cx);
        let title = if self.is_edit() {
            t!("conn.edit_title")
        } else {
            t!("conn.add_title")
        };
        let header = h_flex()
            .id("conn-header")
            .h(px(H_TAB))
            .pl(px(20.))
            .pr(px(S5))
            .items_center()
            .border_b_1()
            .border_color(t.ln)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_semibold()
                    .text_color(t.tx1)
                    .child(title.to_string()),
            )
            .child(
                crate::shell::btn::icon("conn-close", IconName::Close)
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnFormEvent::Cancelled))),
            )
            .test_support()
            .into_any_element();
        let left = self.render_left(cx);
        let right = self.render_right(cx);
        let footer = self.render_footer(cx);

        v_flex()
            .id("conn-form")
            .w_full()
            // In a low window only the fields scroll: the title and the buttons stay.
            .max_h((window.viewport_size().height - px(DIALOG_ROOM)).max(px(200.)))
            .child(header)
            .child(
                h_flex()
                    .items_stretch()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(left)
                    .child(right),
            )
            .child(footer)
            .test_support()
            .into_any_element()
    }
}

impl ConnForm {
    /// Left column: engine list and the existing connections to reuse.
    fn render_left(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let mut rail = v_flex()
            .id("conn-rail")
            .w(px(200.))
            .flex_none()
            .border_r_1()
            .border_color(t.ln)
            .py(px(S5))
            .px(px(S4))
            .gap(px(S1))
            .child(
                div()
                    .px(px(S4))
                    .pt(px(S2))
                    .pb(px(S3))
                    .text_size(text_rem(TX_SM))
                    .text_color(t.tx4)
                    .child(t!("conn.kind").to_string()),
            );
        let badge_fg = if t.dark { t.acc_fg } else { gpui_kit::white() };
        for (i, spec) in engine::specs().iter().enumerate() {
            let selected = self.kind == spec.kind;
            let k = spec.kind;
            rail = rail.child(
                h_flex()
                    .id(("engine", i))
                    .h(px(H_ROW))
                    .gap(px(9.))
                    .px(px(S4))
                    .rounded(px(R_SM))
                    .cursor_pointer()
                    .items_center()
                    .when(selected, |d| d.bg(t.on).text_color(t.tx1))
                    .when(!selected, |d| d.text_color(t.tx2).hover(|s| s.bg(t.hv)))
                    .child(
                        div()
                            .size(px(H_BADGE))
                            .flex_none()
                            .rounded(px(R_XS))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_TINY))
                            .font_semibold()
                            .text_color(badge_fg)
                            .bg(crate::shell::theme::engine_color(
                                spec.theme_color_index,
                                cx,
                            ))
                            .child(crate::shell::icons::engine_mark(
                                spec.kind,
                                false,
                                16.,
                                spec.badge_letter,
                            )),
                    )
                    .child(
                        div()
                            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
                            .truncate()
                            .child(spec.label),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| this.set_kind(k, window, cx)))
                    .test_support()
                    .into_any_element(),
            );
        }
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
                        .rounded(px(R_SM))
                        .cursor_pointer()
                        .text_color(t.tx3)
                        .hover(|s| s.bg(t.hv).text_color(t.tx))
                        .child(
                            crate::shell::icons::icon("db")
                                .size(px(14.))
                                .text_color(t.tx3),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(text_rem(TX_BASE))
                                .child(c.name.clone()),
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.emit(ConnFormEvent::UseExisting(id.clone()))
                        }))
                        .test_support()
                        .into_any_element(),
                );
            }
            rail = rail
                .child(div().h(px(1.)).bg(t.ln).mx(px(S2)).my(px(10.)))
                .child(
                    div()
                        .px(px(S4))
                        .pt(px(S2))
                        .pb(px(S3))
                        .text_size(text_rem(TX_SM))
                        .text_color(t.tx4)
                        .child(t!("t4.existing").to_string()),
                )
                .child(list);
        }
        rail.test_support().into_any_element()
    }

    /// Right column: URL field, page tabs and the page in front.
    fn render_right(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().clone();
        let t = crate::shell::theme::tokens(cx);
        let tab = |id: &'static str, label: String, page: Page, cx: &mut Context<Self>| {
            let active = self.page == page;
            h_flex()
                .id(id)
                .h(px(H_ROW))
                .items_center()
                .border_b_2()
                .border_color(if active {
                    t.acc
                } else {
                    gpui_kit::transparent_black()
                })
                .text_color(if active { t.tx1 } else { t.tx3 })
                .when(!active, |d| d.hover(|s| s.text_color(t.tx)))
                .cursor_pointer()
                .child(crate::shell::bar_text(label, TX_BASE, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    cx.notify();
                }))
                .test_support()
                .into_any_element()
        };
        let tabs = h_flex()
            .gap(px(18.))
            .border_b_1()
            .border_color(t.ln)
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
            .child(input::field(&self.url).id("conn-url").cleanable(true))
            .when_some(self.url_note.clone(), |v, n| {
                v.child(div().text_size(text_rem(TX_SM)).text_color(t.tx3).child(n))
            });
        let error = self.error.clone().map(|e| {
            div()
                .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
                .text_color(theme.danger)
                .child(e)
        });
        let test = self.render_test_result(cx);
        let trust = self.trust.clone().map(|(host, port)| {
            crate::shell::btn::secondary("ssh-trust")
                .label(t!("ssh.trust", host = host).to_string())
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
        });
        v_flex()
            .flex_1()
            .min_w_0()
            .pt(px(14.))
            .px(px(20.))
            .pb(px(S5))
            .gap(px(14.))
            .child(url)
            .child(tabs)
            .child(
                div()
                    .id("conn-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(div().min_h(px(330.)).child(page))
                    .test_support(),
            )
            .children(error)
            .children(test)
            .children(trust)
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
                .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
                .child(div().flex_none().mt_0p5().child(icon))
                .child(div().flex_1().min_w_0().whitespace_normal().child(text))
        })
    }

    /// Test / Cancel / Save.
    fn render_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        h_flex()
            .id("conn-footer")
            .gap(px(S4))
            .py(px(10.))
            .pl(px(20.))
            .pr(px(S5))
            .items_center()
            .border_t_1()
            .border_color(t.ln)
            .child(
                crate::shell::btn::secondary("test")
                    .icon(IconName::RefreshCw)
                    .label(t!("conn.test").to_string())
                    .loading(matches!(self.test, Some(TestState::Running)))
                    .disabled(matches!(self.test, Some(TestState::Running)))
                    .on_click(cx.listener(|this, _, _, cx| this.test(cx))),
            )
            .child(div().flex_1())
            .child(
                crate::shell::btn::secondary("cancel")
                    .label(t!("common.cancel").to_string())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ConnFormEvent::Cancelled))),
            )
            .child(
                crate::shell::btn::primary("save")
                    .label(t!("common.save").to_string())
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
            .test_support()
            .into_any_element()
    }
}
