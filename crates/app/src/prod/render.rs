use super::*;

impl Locus {
    fn chip_text(&self, c: &SavedConnection) -> String {
        if locus_core::connection::engine::spec(c.kind).uses_file_path && c.read_only {
            return t!("wavea.chip_ro").into_owned();
        }
        if c.env != Env::Prod {
            return t!("prod.chip_plain").into_owned();
        }
        match self.prod.unlocked.get(&c.id) {
            None => t!("prod.chip_ro").into_owned(),
            Some(u) => match u.mode {
                UnlockMode::Timed => t!(
                    "prod.chip_rw_min",
                    n = guard::minutes_left(self.secs_left(&c.id).unwrap_or(0)).to_string()
                )
                .into_owned(),
                UnlockMode::NextRun => t!("prod.chip_rw_next").into_owned(),
                UnlockMode::UntilDisconnect => t!("prod.chip_rw").into_owned(),
            },
        }
    }

    pub(crate) fn render_mode_chip(
        &self,
        c: &SavedConnection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let prod = c.env == Env::Prod;
        let locked = self.conn_locked(c);
        let sqlite_ro = locus_core::connection::engine::spec(c.kind).uses_file_path && c.read_only;
        let (bg, fg, icon) = if sqlite_ro {
            (t.on, t.tx3, "lock")
        } else if !prod {
            (t.on, t.tx3, "pencil")
        } else if locked {
            (alpha(t.red, 0.14), t.red_text, "lock")
        } else {
            (alpha(t.yel, 0.14), t.yel_text, "unlock")
        };
        let id = c.id.clone();
        h_flex()
            .id("mode-chip")
            .flex_none()
            .h(px(crate::shell::scale::H_CONTROL))
            .px(px(crate::shell::scale::S4))
            .gap(px(crate::shell::scale::S3))
            .items_center()
            .rounded_full()
            .bg(bg)
            .text_color(fg)
            .font_weight(FontWeight::MEDIUM)
            .when(prod, |d| {
                d.cursor_pointer()
                    .tooltip(tip(if locked {
                        t!("prod.chip_tip_locked")
                    } else {
                        t!("prod.chip_tip_unlocked")
                    }
                    .into_owned()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_prod_lock(&id, window, cx)
                    }))
            })
            .child(crate::shell::icons::icon(icon).size(px(12.)))
            .child(crate::shell::bar_text(
                self.chip_text(c),
                crate::shell::scale::TX_SM,
                cx,
            ))
            .test_support()
            .into_any_element()
    }

    /// The 28 px bar under the header of a Production tab.
    pub(crate) fn render_prodbar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.active_conn(cx).filter(|c| c.env == Env::Prod)?.clone();
        let t = crate::shell::theme::tokens(cx);
        let locked = self.conn_locked(&c);
        let (bg, fg) = if locked {
            (alpha(t.red, 0.10), t.red_text)
        } else {
            (alpha(t.yel, 0.10), t.yel_text)
        };
        let id = c.id.clone();
        Some(
            h_flex()
                .id("prodbar")
                .flex_none()
                .h(px(crate::shell::scale::H_BAR))
                .px(px(crate::shell::scale::S6))
                .gap(px(crate::shell::scale::S4))
                .items_center()
                .bg(bg)
                .text_color(fg)
                .text_size(px(crate::shell::scale::TX_SM))
                .child(
                    crate::shell::icons::icon(if locked { "lock" } else { "unlock" }).size(px(12.)),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(t!("prod.bar_name").into_owned()),
                )
                .child(
                    div().flex_1().min_w_0().truncate().opacity(0.85).child(
                        if locked {
                            t!("prod.bar_locked")
                        } else {
                            t!("prod.bar_unlocked")
                        }
                        .into_owned(),
                    ),
                )
                .child(
                    div()
                        .id("prodbar-link")
                        .flex_none()
                        .h(px(crate::shell::scale::H_COMPACT))
                        .px(px(crate::shell::scale::S4))
                        .flex()
                        .items_center()
                        .rounded(px(crate::shell::scale::R_SM))
                        .border_1()
                        .border_color(fg)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.hv))
                        .font_weight(FontWeight::MEDIUM)
                        .child(
                            if locked {
                                t!("prod.bar_unlock")
                            } else {
                                t!("prod.bar_lock")
                            }
                            .into_owned(),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_prod_lock(&id, window, cx)
                        })),
                )
                .into_any_element(),
        )
    }
}
