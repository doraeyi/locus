use super::*;

impl ConnForm {
    fn accent(&self) -> Hsla {
        self.color
            .as_deref()
            .and_then(parse_hex)
            .unwrap_or(hsla(0.6, 0.6, 0.5, 1.0))
    }

    pub(super) fn render_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let spec = engine::spec(self.kind);
        let db_label = match spec.database_field {
            DatabaseField::Service => t!("conn.service"),
            DatabaseField::PostgresDatabase => t!("conn.database_pg"),
            DatabaseField::Database => t!("conn.database"),
            DatabaseField::FilePath => t!("sqlite.file"),
            DatabaseField::RedisIndex => t!("redis.db_index"),
        };
        if spec.uses_file_path {
            return v_flex()
                .gap(px(S6))
                .child(field(
                    cx,
                    t!("conn.name").into_owned(),
                    Input::new(&self.name).px(px(crate::shell::scale::S5)),
                ))
                .child(self.render_env(cx))
                .child(field(
                    cx,
                    t!("sqlite.file").into_owned(),
                    h_flex()
                        .gap(px(S3))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Input::new(&self.database).px(px(crate::shell::scale::S5))),
                        )
                        .child(
                            Button::new("sqlite-browse")
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label(t!("sqlite.browse").to_string())
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.browse(window, cx)),
                                ),
                        )
                        .child(
                            Button::new("sqlite-new")
                                .outline()
                                .icon(IconName::Plus)
                                .label(t!("sqlite.new_file").to_string())
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.new_file(window, cx)),
                                ),
                        ),
                ))
                .child(
                    v_flex()
                        .gap(px(S3))
                        .child(
                            gpui_kit::component::checkbox::Checkbox::new("sqlite-ro")
                                .label(t!("sqlite.read_only").to_string())
                                .checked(self.read_only)
                                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                    this.read_only = *checked;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(t!("sqlite.read_only_note").to_string()),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(t!("sqlite.note").to_string()),
                )
                .into_any_element();
        }
        let mut form = v_flex()
            .gap(px(S6))
            .child(field(
                cx,
                t!("conn.name").into_owned(),
                Input::new(&self.name).px(px(crate::shell::scale::S5)),
            ))
            .child(self.render_env(cx));
        if spec.uses_host_port {
            form = form.child(
                h_flex()
                    .gap(px(S6))
                    .items_start()
                    .child(
                        field(
                            cx,
                            t!("conn.host").into_owned(),
                            Input::new(&self.host).px(px(crate::shell::scale::S5)),
                        )
                        .flex_1(),
                    )
                    .child(
                        field(
                            cx,
                            t!("conn.port").into_owned(),
                            Input::new(&self.port).px(px(crate::shell::scale::S5)),
                        )
                        .w(px(110.))
                        .flex_none(),
                    ),
            );
        }
        if spec.has_user || spec.has_password {
            let mut credentials = h_flex().gap(px(S6)).items_start();
            if spec.has_user {
                credentials = credentials.child(
                    field(
                        cx,
                        t!("conn.user").into_owned(),
                        Input::new(&self.user).px(px(crate::shell::scale::S5)),
                    )
                    .flex_1(),
                );
            }
            if spec.has_password {
                credentials = credentials.child(
                    field(
                        cx,
                        t!("conn.password").into_owned(),
                        Input::new(&self.password)
                            .px(px(crate::shell::scale::S5))
                            .mask_toggle(),
                    )
                    .flex_1(),
                );
            }
            form = form.child(credentials);
        }
        if spec.has_password {
            form = form.child(
                div()
                    .mt_neg_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        if self.has_password {
                            t!("conn.password_note_keep")
                        } else {
                            t!("conn.password_note")
                        }
                        .to_string(),
                    ),
            );
        }
        form.child(field(
            cx,
            db_label.into_owned(),
            Input::new(&self.database).px(px(crate::shell::scale::S5)),
        ))
        .into_any_element()
    }

    pub(super) fn render_tls(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let tls_ix = match self.tls {
            Tls::Required => 0,
            Tls::Unverified => 1,
            Tls::Disabled => 2,
        };
        let warning_text = match self.tls {
            Tls::Required => None,
            Tls::Unverified => Some(t!("conn.tls_unverified_warning")),
            Tls::Disabled => Some(t!("conn.tls_warning")),
        };
        let warning = warning_text.map(|text| {
            h_flex()
                .id("tls-warning")
                .gap_2()
                .items_start()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(theme.warning)
                .bg(theme.warning.opacity(0.12))
                .text_sm()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .text_color(theme.warning)
                        .flex_shrink_0()
                        .mt_0p5(),
                )
                .child(div().flex_1().min_w_0().child(text.to_string()))
        });
        v_flex()
            .gap(px(S6))
            .child(field(
                cx,
                t!("conn.tls").into_owned(),
                RadioGroup::vertical("tls")
                    .selected_index(Some(tls_ix))
                    .on_click(cx.listener(|this, ix: &usize, _, cx| {
                        this.tls = match *ix {
                            0 => Tls::Required,
                            1 => Tls::Unverified,
                            _ => Tls::Disabled,
                        };
                        cx.notify();
                    }))
                    .child(Radio::new("tls-required").label(t!("conn.tls_required").to_string()))
                    .child(
                        Radio::new("tls-unverified").label(t!("conn.tls_unverified").to_string()),
                    )
                    .child(Radio::new("tls-disabled").label(t!("conn.tls_disabled").to_string())),
            ))
            .children(warning)
            .when(
                engine::spec(self.kind).supports_legacy_certificates && self.tls != Tls::Disabled,
                |v| {
                    v.child(
                        v_flex()
                            .gap(px(S3))
                            .child(
                                gpui_kit::component::checkbox::Checkbox::new("tls-legacy-certs")
                                    .label(t!("conn.tls_legacy_certs").to_string())
                                    .checked(self.allow_legacy_certs)
                                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                        this.allow_legacy_certs = *checked;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(TX_SM))
                                    .text_color(crate::shell::theme::tokens(cx).tx3)
                                    .child(t!("conn.tls_legacy_certs_note").to_string()),
                            ),
                    )
                },
            )
            .when_some(engine::spec(self.kind).tls_note_key, |v, key| {
                v.child(
                    div()
                        .text_size(px(TX_SM))
                        .text_color(crate::shell::theme::tokens(cx).tx3)
                        .child(t!(key).to_string()),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let accent = self.accent();
        let swatches = self.color_swatches(cx);
        let q = self.icon_search.read(cx).value().to_lowercase();
        let mut icons = h_flex().gap_1().flex_wrap();
        let mut none = div()
            .id("conn-icon-none")
            .size(px(30.))
            .rounded_md()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_xs()
            .hover(|s| s.bg(theme.muted))
            .tooltip(|w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(t!("conn.icon_initials").to_string())
                    .build(w, cx)
            })
            .child("Aa")
            .on_click(cx.listener(|this, _, _, cx| {
                this.icon = None;
                cx.notify();
            }));
        if self.icon.is_none() {
            none = none.bg(theme.muted).border_1().border_color(accent);
        }
        icons = icons.child(none);
        for (i, (key, icon)) in CONN_ICONS
            .iter()
            .enumerate()
            .filter(|(_, (k, _))| q.is_empty() || k.contains(&q))
        {
            let selected = self.icon.as_deref() == Some(*key);
            let k = key.to_string();
            icons = icons.child(
                div()
                    .id(("conn-icon", i))
                    .size(px(30.))
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.muted))
                    .when(selected, |d| {
                        d.bg(theme.muted).border_1().border_color(accent)
                    })
                    .tooltip({
                        let k = k.clone();
                        move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(k.clone()).build(w, cx)
                        }
                    })
                    .child(Icon::new(icon.clone()).small())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.icon = Some(k.clone());
                        cx.notify();
                    })),
            );
        }
        // Live preview: how the connection will look in the sidebar.
        let name = self.name.read(cx).value().to_string();
        let name = if name.trim().is_empty() {
            t!("conn.preview_name").into_owned()
        } else {
            name
        };
        let sub = format!(
            "{}@{}:{}",
            self.user.read(cx).value(),
            self.host.read(cx).value(),
            self.port.read(cx).value()
        );
        let preview = h_flex()
            .gap_2()
            .p_2()
            .rounded_lg()
            .bg(crate::shell::theme::tokens(cx).hv)
            .border_1()
            .border_color(theme.border)
            .child(badge(&name, accent, conn_icon(&self.icon), 28.0))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().font_medium().truncate().child(name))
                    .child(
                        div()
                            .text_size(px(TX_SM))
                            .text_color(crate::shell::theme::tokens(cx).tx3)
                            .truncate()
                            .child(sub),
                    ),
            );
        v_flex()
            .gap(px(S6))
            .child(field(cx, t!("conn.color").into_owned(), swatches))
            .child(field(
                cx,
                t!("conn.icon").into_owned(),
                v_flex()
                    .gap_2()
                    .child(
                        Input::new(&self.icon_search)
                            .px(px(crate::shell::scale::S5))
                            .cleanable(true),
                    )
                    .child(icons),
            ))
            .child(field(cx, t!("conn.preview").into_owned(), preview))
            .into_any_element()
    }

    /// Colour swatches of the Appearance page and the custom colour picker.
    fn color_swatches(&self, cx: &mut Context<Self>) -> Div {
        let mut swatches = h_flex().gap(px(S3)).flex_wrap().items_center();
        for (i, hex) in CONN_COLORS.iter().enumerate() {
            let c = parse_hex(hex).unwrap();
            let selected = self.color.as_deref() == Some(*hex);
            let h = hex.to_string();
            swatches = swatches.child(
                div()
                    .id(("conn-color", i))
                    .size(px(H_ROW))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .border_2()
                    .border_color(if selected {
                        crate::shell::theme::tokens(cx).tx
                    } else {
                        hsla(0., 0., 0., 0.)
                    })
                    .child(
                        div()
                            .size(px(S7 - S1))
                            .rounded_full()
                            .bg(c)
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |d| {
                                d.child(
                                    crate::shell::icons::icon("check")
                                        .size(px(13.))
                                        .text_color(gpui_kit::white()),
                                )
                            }),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.color = Some(h.clone());
                        cx.notify();
                    })),
            );
        }
        swatches = swatches.child(
            ColorPicker::new(&self.picker)
                .small()
                .label(t!("conn.custom_color").to_string()),
        );
        swatches
    }
}

impl ConnForm {
    /// Opens the MCP page (Settings › MCP › Edit).
    pub fn show_mcp_page(&mut self, cx: &mut Context<Self>) {
        if engine::spec(self.kind).supports_mcp {
            self.page = Page::Mcp;
            cx.notify();
        }
    }

    /// MCP access: Off / Read-only / Read-write, with the default of the
    /// environment marked, and what each means.
    pub(super) fn render_mcp(&self, cx: &mut Context<Self>) -> AnyElement {
        use locus_core::connection::store::{Env, McpAccess};
        let t = crate::shell::theme::tokens(cx);
        let default = McpAccess::default_for(self.env);
        let cur = self.mcp.unwrap_or(default);
        let mut items = Vec::new();
        for (i, a) in [McpAccess::Off, McpAccess::ReadOnly, McpAccess::ReadWrite]
            .into_iter()
            .enumerate()
        {
            let l = cx.listener(move |this, _: &ClickEvent, _, cx| {
                // Picking the default again keeps following the environment.
                this.mcp = (a != McpAccess::default_for(this.env)).then_some(a);
                cx.notify();
            });
            let mut label = crate::mcp::page::access_label(a);
            if a == default {
                label = t!("mcp.default_mark", label = label).into_owned();
            }
            items.push(SegItem::new(
                SharedString::from(format!("conn-mcp-{i}")),
                label,
                cur == a,
                Rc::new(move |e, w, cx| l(e, w, cx)),
            ));
        }
        let desc = match (cur, self.env == Env::Prod) {
            (McpAccess::Off, _) => "mcp.form_off",
            (McpAccess::ReadOnly, _) => "mcp.form_ro",
            (McpAccess::ReadWrite, false) => "mcp.form_rw",
            (McpAccess::ReadWrite, true) => "mcp.form_rw_prod",
        };
        let warn = cur == McpAccess::ReadWrite && self.env == Env::Prod;
        v_flex()
            .gap(px(S3))
            .child(
                div()
                    .text_size(px(TX_SM))
                    .text_color(t.tx2)
                    .child(t!("mcp.form_label").into_owned()),
            )
            .child(
                div()
                    .text_size(px(TX_SM))
                    .text_color(t.tx3)
                    .whitespace_normal()
                    .child(t!("mcp.form_help").into_owned()),
            )
            .child(seg_fill(items, cx))
            .child(
                div()
                    .p(px(S4))
                    .rounded(px(R_MD))
                    .bg(if warn { t.red.opacity(0.10) } else { t.hv })
                    .text_size(px(TX_SM))
                    .text_color(if warn { t.red_text } else { t.tx2 })
                    .whitespace_normal()
                    .child(t!(desc).into_owned()),
            )
            .into_any_element()
    }

    /// Environment: five-way segmented control, with a note for Production.
    fn render_env(&self, cx: &mut Context<Self>) -> AnyElement {
        use locus_core::connection::store::Env;
        let t = crate::shell::theme::tokens(cx);
        let mut items = Vec::new();
        for (i, (env, key)) in [
            (Env::Local, "prod.env_local"),
            (Env::Dev, "prod.env_dev"),
            (Env::Staging, "prod.env_staging"),
            (Env::Team, "prod.env_team"),
            (Env::Prod, "prod.env_prod"),
        ]
        .into_iter()
        .enumerate()
        {
            let l = cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.env = env;
                cx.notify();
            });
            let mut it = SegItem::new(
                SharedString::from(format!("conn-env-{i}")),
                t!(key).to_string(),
                self.env == env,
                Rc::new(move |e, w, cx| l(e, w, cx)),
            );
            if env == Env::Prod {
                it = it.tone(t.red_text);
            }
            items.push(it);
        }
        let desc = match self.env {
            Env::Local => "t4.env_desc_local",
            Env::Dev => "t4.env_desc_dev",
            Env::Staging => "t4.env_desc_staging",
            Env::Team => "t4.env_desc_team",
            Env::Prod => "t4.env_desc_prod",
        };
        let prod = self.env == Env::Prod;
        v_flex()
            .gap(px(S3))
            .child(
                div()
                    .text_size(px(TX_SM))
                    .text_color(t.tx2)
                    .child(t!("prod.env").into_owned()),
            )
            .child(
                div()
                    .text_size(px(TX_SM))
                    .text_color(t.tx3)
                    .whitespace_normal()
                    .child(t!("t4.env_help").to_string()),
            )
            .child(seg_fill(items, cx))
            .child(
                div()
                    .p(px(S4))
                    .rounded(px(R_MD))
                    .bg(if prod { t.red.opacity(0.10) } else { t.hv })
                    .text_size(px(TX_SM))
                    .text_color(if prod { t.red_text } else { t.tx2 })
                    .whitespace_normal()
                    .child(t!(desc).to_string()),
            )
            .into_any_element()
    }
}
