//! Welcome card shown while a Space has no connection.
use super::*;
use crate::ui::input;

// ---- welcome -----------------------------------------------------------------------

impl Locus {
    pub(crate) fn open_form_with(
        &mut self,
        url: Option<String>,
        kind: Option<locus_core::connection::store::DbKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_form(None, window, cx);
        if let Some(f) = self.form.clone() {
            f.update(cx, |f, cx| {
                if let Some(k) = kind {
                    f.set_kind(k, window, cx);
                }
                if let Some(u) = &url {
                    f.apply_url(u, window, cx);
                }
            });
        }
    }

    /// Shown instead of the panes while the Space has no connection.
    pub(crate) fn render_welcome(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let action = |id: &'static str,
                      icon: IconName,
                      label: String,
                      keys: String,
                      s: Shortcut,
                      cx: &mut Context<Self>| {
            h_flex()
                .id(id)
                .gap(px(scale::S5))
                .px(px(scale::S4))
                .h(px(scale::H_ROW))
                .items_center()
                .rounded(px(scale::R_SM))
                .cursor_pointer()
                .text_color(t.tx2)
                .hover(|st| st.bg(t.hv).text_color(t.tx))
                .child(Icon::new(icon).small().text_color(t.tx3))
                .child(
                    div()
                        .flex_1()
                        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
                        .child(label),
                )
                .child(
                    div()
                        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                        .text_color(t.tx4)
                        .child(keys),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.perform(s, false, window, cx);
                }))
                .test_support()
        };
        let card = v_flex()
            .id("welcome-card")
            .w(px(scale::W_DLG_M))
            .pt(px(28.))
            .px(px(scale::S7))
            .pb(px(scale::S5))
            .rounded(px(scale::R_LG))
            .bg(crate::shell::style::panel_bg(self.space().look(), cx))
            .border_1()
            .border_color(t.ln)
            .shadow_lg()
            .child(
                v_flex()
                    .items_center()
                    .child(
                        div()
                            .pb(px(scale::S5))
                            .child(crate::shell::icons::mark(44.)),
                    )
                    .child(
                        div()
                            .mb(px(scale::S2))
                            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_LG))
                            .font_semibold()
                            .text_color(t.tx1)
                            .child(t!("welcome.title").to_string()),
                    )
                    .child(
                        div()
                            .mb(px(18.))
                            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
                            .text_color(t.tx3)
                            .child(
                                t!("welcome.subtitle", space = self.space().name.clone())
                                    .to_string(),
                            ),
                    ),
            )
            .child(
                h_flex().justify_center().mb(px(scale::S5)).child(
                    btn::primary("welcome-add")
                        .icon(IconName::Plus)
                        .label(t!("conn.add_title").to_string())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_form(None, window, cx);
                        })),
                ),
            )
            .child(
                input::field(&self.welcome_url).id("welcome-url").prefix(
                    crate::shell::icons::icon("link")
                        .size(px(14.))
                        .text_color(t.tx4),
                ),
            )
            .child(div().h(px(1.)).bg(t.ln).mt(px(scale::S6)).mb(px(scale::S3)))
            .child(
                v_flex()
                    .gap(px(scale::S1))
                    .child(action(
                        "welcome-open",
                        IconName::FileText,
                        t!("actions.open").into_owned(),
                        crate::shell::keymap::first_key(Shortcut::OpenFile, cx),
                        Shortcut::OpenFile,
                        cx,
                    ))
                    .child(action(
                        "welcome-palette",
                        IconName::Search,
                        t!("palette.title").into_owned(),
                        crate::shell::keymap::first_key(Shortcut::Palette, cx),
                        Shortcut::Palette,
                        cx,
                    ))
                    .child(action(
                        "welcome-settings",
                        IconName::Settings,
                        t!("actions.settings").into_owned(),
                        crate::shell::keymap::first_key(Shortcut::Settings, cx),
                        Shortcut::Settings,
                        cx,
                    )),
            )
            .test_support();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(card)
            .into_any_element()
    }
}
