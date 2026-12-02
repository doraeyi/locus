use super::*;

impl Render for SettingsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::shell::theme::tokens(cx);
        let q = self.query.trim().to_string();
        let searching = !q.is_empty();
        let mut sections: Vec<AnyElement> = Vec::new();
        let mut shown_rows = 0usize;
        for (cat, _, _) in CATS {
            if !searching && *cat != self.cat {
                continue;
            }
            let rows = self.cat_rows(*cat, &q, cx);
            if rows.is_empty() {
                continue;
            }
            shown_rows += rows.len();
            sections.push(self.render_cat(*cat, rows, true, cx));
        }
        let pane: AnyElement = if shown_rows == 0 {
            div()
                .py(px(S8))
                .text_color(t.tx3)
                .child(t!("sp.no_match", q = q.clone()).into_owned())
                .into_any_element()
        } else {
            v_flex().children(sections).into_any_element()
        };
        let nav = self.render_nav(searching, cx);
        h_flex()
            .id("settings-page")
            .track_focus(&self.focus)
            .size_full()
            .child(
                v_flex()
                    .flex_none()
                    .w(px(232.))
                    .h_full()
                    .gap(px(S5))
                    .px(px(S5))
                    .py(px(S6))
                    .border_r_1()
                    .border_color(t.ln)
                    .child(
                        Input::new(&self.search)
                            .px(px(crate::shell::scale::S5))
                            .cleanable(true)
                            .prefix(
                                crate::shell::icons::icon("search")
                                    .size(px(14.))
                                    .text_color(t.tx3),
                            ),
                    )
                    .child(nav),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .id("settings-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(px(S8))
                            .pt(px(S7))
                            .pb(px(S8))
                            .child(v_flex().w_full().max_w(px(720.)).mx_auto().child(pane)),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

impl SettingsPage {
    /// Rows of one category (shortcut list, About, or its settings), filtered by the search text.
    fn cat_rows(&self, cat: Cat, q: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = crate::shell::theme::tokens(cx);
        let searching = !q.is_empty();
        let mut rows = Vec::new();
        if cat == Cat::Shortcuts {
            for (i, (label, keys)) in crate::shell::shortcuts::listing(cx).into_iter().enumerate() {
                if searching
                    && !matches_query(&format!("{label} {keys} {}", Self::cat_name(cat)), q)
                {
                    continue;
                }
                let keys_el = div()
                    .px(px(S4))
                    .py(px(S1))
                    .rounded(px(R_SM))
                    .bg(t.hv)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(TX_MONO))
                    .text_color(t.tx2)
                    .child(keys);
                rows.push(self.row(
                    1000 + i,
                    label,
                    String::new(),
                    keys_el.into_any_element(),
                    cx,
                ));
            }
        } else if cat == Cat::Mcp {
            rows = self.mcp_rows(q, cx);
        } else if cat == Cat::About {
            let line = |id: usize, label: String, v: &'static str| {
                let val = div().text_color(t.tx2).child(v);
                self.row(id, label, String::new(), val.into_any_element(), cx)
            };
            let (name, tag) = (t!("sp.about_name").into_owned(), t!("sp.about_tagline"));
            let (lv, ll) = (t!("sp.about_version").into_owned(), t!("sp.about_license"));
            let hay = format!("{name} {tag} {lv} {ll} {}", Self::cat_name(cat));
            if !searching || matches_query(&hay, q) {
                let head = h_flex()
                    .gap(px(S6))
                    .py(px(S6))
                    .items_center()
                    .border_b_1()
                    .border_color(t.ln)
                    .child(crate::shell::icons::mark(56.))
                    .child(
                        v_flex()
                            .gap(px(S1))
                            .child(
                                div()
                                    .text_size(px(TX_LG))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(t.tx1)
                                    .child(name),
                            )
                            .child(div().text_color(t.tx3).child(tag.into_owned())),
                    );
                rows.push(head.into_any_element());
                rows.push(line(2000, lv, locus_core::update::update::CURRENT));
                rows.push(line(2001, ll.into_owned(), "AGPL-3.0-only"));
            }
            let (lu, la) = (t!("upd.label").into_owned(), t!("upd.auto").into_owned());
            let la_d = t!("upd.auto_note").into_owned();
            let (ld, ld_d) = (
                t!("upd.auto_download").into_owned(),
                t!("upd.auto_download_note").into_owned(),
            );
            let (lb, lb_d) = (
                t!("upd.beta").into_owned(),
                t!("upd.beta_note").into_owned(),
            );
            let hay = format!(
                "{lu} {la} {la_d} {ld} {ld_d} {lb} {lb_d} {}",
                Self::cat_name(cat)
            );
            if let Some(u) =
                crate::update::entity(cx).filter(|_| !searching || matches_query(&hay, q))
            {
                let self_updating = u.read(cx).can_install();
                rows.push(self.update_row(&u, lu, cx));
                let ctl = self.controls(Ctl::UpdateCheck, cx);
                rows.push(self.row(2003, la, la_d, ctl, cx));
                if self_updating {
                    let ctl = self.controls(Ctl::UpdateDownload, cx);
                    rows.push(self.row(2004, ld, ld_d, ctl, cx));
                    let ctl = self.controls(Ctl::UpdateBeta, cx);
                    rows.push(self.row(2005, lb, lb_d, ctl, cx));
                }
            }
        } else {
            for (i, (c, lk, dk, ctl)) in DEFS.iter().enumerate() {
                if *c != cat
                    || (matches!(ctl, Ctl::Material | Ctl::Translucency)
                        && !crate::shell::style::glass_experiment())
                {
                    continue;
                }
                let (label, desc) = (t!(*lk).into_owned(), t!(*dk).into_owned());
                if searching && !matches_query(&format!("{label} {desc}"), q) {
                    continue;
                }
                let control = self.controls(*ctl, cx);
                rows.push(self.row(i, label, desc, control, cx));
            }
        }
        rows
    }

    /// About › Updates: what the check knows and the next step. A newer release opens its
    /// page (installer, portable exe) or offers the command (Scoop owns its copy).
    fn update_row(
        &self,
        u: &Entity<crate::update::Updates>,
        label: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ur = u.read(cx);
        let checking = ur.status == crate::update::Status::Checking;
        let avail = ur.available().cloned();
        let hinted = avail.as_ref().is_some_and(|r| ur.state.should_hint(r));
        let cmd = ur.install.command();
        let mut desc = ur.summary();
        let mut ctl = h_flex().gap(px(S3)).items_center();
        if let Some(r) = avail {
            match cmd {
                Some(c) => {
                    desc = format!("{desc} {}", t!("upd.by_command"));
                    let t = crate::shell::theme::tokens(cx);
                    ctl = ctl
                        .child(
                            div()
                                .px(px(S4))
                                .py(px(S1))
                                .rounded(px(R_SM))
                                .bg(t.hv)
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(px(TX_MONO))
                                .text_color(t.tx2)
                                .child(c),
                        )
                        .child(
                            Button::new("upd-copy")
                                .label(t!("upd.copy").into_owned())
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(c.into()));
                                    crate::shell::toast::show(t!("upd.copied").into_owned(), cx);
                                }),
                        );
                }
                None => {
                    use crate::update::Dl;
                    let dl = ur.dl_for_available();
                    // Unsigned releases can only be installed by hand: no retry, the release
                    // page becomes the main action.
                    let by_hand = dl.unsigned();
                    match dl {
                        _ if by_hand => {}
                        Dl::Ready { .. } => {
                            ctl = ctl.child(
                                Button::new("upd-restart")
                                    .primary()
                                    .label(t!("upd.restart").into_owned())
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(SettingsPageEvent::RestartToUpdate)
                                    })),
                            );
                        }
                        Dl::Downloading { .. } => {}
                        failed @ (Dl::Idle | Dl::Failed { .. }) => {
                            let label = if matches!(failed, Dl::Failed { .. }) {
                                t!("upd.retry")
                            } else {
                                t!("upd.download_update")
                            };
                            let u = u.clone();
                            ctl = ctl.child(
                                Button::new("upd-get")
                                    .primary()
                                    .label(label.into_owned())
                                    .on_click(move |_, _, cx| {
                                        u.update(cx, |u, cx| u.download(true, cx))
                                    }),
                            );
                        }
                    }
                    // The release page: notes, and the files for doing it by hand.
                    let url = r.url.clone();
                    let open = Button::new("upd-open")
                        .label(t!("upd.release_page").into_owned())
                        .on_click(move |_, _, cx| cx.open_url(&url));
                    ctl = ctl.child(if by_hand {
                        open.primary()
                    } else {
                        open.ghost()
                    });
                }
            }
            if hinted {
                let u = u.clone();
                ctl = ctl.child(
                    Button::new("upd-dismiss")
                        .ghost()
                        .label(t!("upd.dismiss").into_owned())
                        .on_click(move |_, _, cx| u.update(cx, |u, cx| u.dismiss(cx))),
                );
            }
        }
        let u = u.clone();
        ctl = ctl.child(
            Button::new("upd-check")
                .label(t!("upd.check_now").into_owned())
                .disabled(checking)
                .on_click(move |_, _, cx| u.update(cx, |u, cx| u.check(true, cx))),
        );
        self.row(2002, label, desc, ctl.into_any_element(), cx)
    }

    /// Category list on the left.
    fn render_nav(&self, searching: bool, cx: &mut Context<Self>) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let mut nav = v_flex().gap(px(S1));
        for (cat, key, icon) in CATS {
            let on = !searching && *cat == self.cat;
            let cat = *cat;
            nav = nav.child(
                h_flex()
                    .id(("scat", cat as usize))
                    .h(px(H_ROW))
                    .px(px(S4))
                    .gap(px(S4))
                    .items_center()
                    .rounded(px(R_MD))
                    .cursor_pointer()
                    .text_color(if on { t.tx1 } else { t.tx2 })
                    .when(on, |r| r.bg(t.on))
                    .hover(|r| r.bg(t.hv))
                    .child(
                        crate::shell::icons::icon(icon)
                            .size(px(14.))
                            .text_color(t.tx3),
                    )
                    .child(t!(*key).into_owned())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.cat = cat;
                        this.query.clear();
                        this.search.update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    })),
            );
        }
        nav
    }
}
