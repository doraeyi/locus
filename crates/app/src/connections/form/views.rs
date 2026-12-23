use super::*;
use crate::ui::input;

/// Appearance page icon picker: cell box and the glyph inside it.
pub(super) const ICON_CELL: f32 = 40.;
const ICON_GLYPH: f32 = 20.;

impl ConnForm {
    fn accent(&self) -> Hsla {
        self.color
            .as_deref()
            .and_then(parse_hex)
            .unwrap_or(hsla(0.6, 0.6, 0.5, 1.0))
    }

    pub(super) fn render_general(&self, cx: &mut Context<Self>) -> AnyElement {
        let spec = engine::spec(self.kind);
        let db_label = match spec.database_field {
            DatabaseField::Service => t!("conn.service"),
            DatabaseField::PostgresDatabase => t!("conn.database_pg"),
            DatabaseField::Database => t!("conn.database"),
            DatabaseField::FilePath => t!("sqlite.file"),
            DatabaseField::RedisIndex => t!("redis.db_index"),
        };
        let t = crate::shell::theme::tokens(cx);
        if spec.uses_file_path {
            return v_flex()
                .gap(px(14.))
                .child(field(
                    cx,
                    t!("conn.name").into_owned(),
                    input::field(&self.name).id("conn-name"),
                ))
                .child(self.render_env(cx))
                .child(field(
                    cx,
                    t!("sqlite.file").into_owned(),
                    h_flex()
                        .gap(px(S3))
                        .items_center()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(input::field(&self.database).id("conn-database")),
                        )
                        .child(
                            crate::shell::btn::secondary("sqlite-browse")
                                .icon(IconName::FolderOpen)
                                .label(t!("sqlite.browse").to_string())
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.browse(window, cx)),
                                ),
                        )
                        .child(
                            crate::shell::btn::secondary("sqlite-new")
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
                            toggle::checkbox("sqlite-ro")
                                .label(t!("sqlite.read_only").to_string())
                                .checked(self.read_only)
                                .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                    this.read_only = *checked;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .text_size(crate::shell::scale::text_rem(
                                    crate::shell::scale::TX_XS,
                                ))
                                .text_color(t.tx4)
                                .child(t!("sqlite.read_only_note").to_string()),
                        ),
                )
                .child(
                    div()
                        .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_XS))
                        .text_color(t.tx4)
                        .child(t!("sqlite.note").to_string()),
                )
                .into_any_element();
        }
        let mut form = div()
            .id("conn-general-grid")
            .grid()
            .grid_cols(4)
            .gap_x(px(S5))
            .gap_y(px(14.))
            .w_full()
            .child(
                field(
                    cx,
                    t!("conn.name").into_owned(),
                    input::field(&self.name).id("conn-name"),
                )
                .col_span(4),
            )
            .child(div().col_span(4).child(self.render_env(cx)));
        if spec.uses_host_port {
            form = form
                .child(
                    field(
                        cx,
                        t!("conn.host").into_owned(),
                        input::field(&self.host).id("conn-host"),
                    )
                    .col_span(3),
                )
                .child(
                    field(
                        cx,
                        t!("conn.port").into_owned(),
                        input::field(&self.port).id("conn-port"),
                    )
                    .col_span(1),
                );
        }
        if spec.has_user {
            form = form.child(
                field(
                    cx,
                    t!("conn.user").into_owned(),
                    input::field(&self.user).id("conn-user"),
                )
                .col_span(if spec.has_password { 2 } else { 4 }),
            );
        }
        if spec.has_password {
            form = form.child(
                field(
                    cx,
                    t!("conn.password").into_owned(),
                    input::field(&self.password)
                        .id("conn-password")
                        .mask_toggle(),
                )
                .col_span(if spec.has_user { 2 } else { 4 }),
            );
            form = form.child(
                div()
                    .col_span(4)
                    .mt(px(-6.))
                    .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_MONO))
                    .text_color(t.tx4)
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
        form = form.child(
            field(
                cx,
                db_label.into_owned(),
                input::field(&self.database).id("conn-database"),
            )
            .col_span(4),
        );
        if spec.supports_program_name {
            form = form
                .child(
                    field(
                        cx,
                        t!("conn.program").into_owned(),
                        input::field(&self.program).id("conn-program"),
                    )
                    .col_span(4),
                )
                .child(
                    div()
                        .col_span(4)
                        .mt(px(-6.))
                        .text_size(text_rem(TX_SM))
                        .text_color(t.tx3)
                        .child(t!("conn.program_note").to_string()),
                );
        }
        form.test_support().into_any_element()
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
                .rounded(px(R_MD))
                .border_1()
                .border_color(theme.warning)
                .bg(theme.warning.opacity(0.12))
                .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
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
                toggle::radio_group("tls")
                    .selected(Some(tls_ix))
                    .on_change(cx.listener(|this, ix: &usize, _, cx| {
                        this.tls = match *ix {
                            0 => Tls::Required,
                            1 => Tls::Unverified,
                            _ => Tls::Disabled,
                        };
                        cx.notify();
                    }))
                    .child(toggle::radio("tls-required").label(t!("conn.tls_required").to_string()))
                    .child(
                        toggle::radio("tls-unverified")
                            .label(t!("conn.tls_unverified").to_string()),
                    )
                    .child(
                        toggle::radio("tls-disabled").label(t!("conn.tls_disabled").to_string()),
                    ),
            ))
            .children(warning)
            .when(
                engine::spec(self.kind).supports_legacy_certificates && self.tls != Tls::Disabled,
                |v| {
                    v.child(
                        v_flex()
                            .gap(px(S3))
                            .child(
                                toggle::checkbox("tls-legacy-certs")
                                    .label(t!("conn.tls_legacy_certs").to_string())
                                    .checked(self.allow_legacy_certs)
                                    .on_change(cx.listener(|this, checked: &bool, _, cx| {
                                        this.allow_legacy_certs = *checked;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(text_rem(TX_SM))
                                    .text_color(crate::shell::theme::tokens(cx).tx3)
                                    .child(t!("conn.tls_legacy_certs_note").to_string()),
                            ),
                    )
                },
            )
            .when_some(engine::spec(self.kind).tls_note_key, |v, key| {
                v.child(
                    div()
                        .text_size(text_rem(TX_SM))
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
        let mut icons = h_flex()
            .id("conn-icons")
            .gap(px(S3))
            .flex_wrap()
            .test_support();
        let mut none = div()
            .id("conn-icon-none")
            .size(px(ICON_CELL))
            .rounded_md()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
            .hover(|s| s.bg(theme.muted))
            .tooltip(|w, cx| {
                crate::shell::style::Tip::new(t!("conn.icon_initials").to_string()).build(w, cx)
            })
            .child("Aa")
            .on_click(cx.listener(|this, _, _, cx| {
                this.icon = None;
                cx.notify();
            }))
            .test_support();
        if self.icon.is_none() {
            none = none.bg(theme.muted).border_1().border_color(accent);
        }
        icons = icons.child(none);
        // The component icons, then the database engine logos; both keyed by name.
        let choices = CONN_ICONS
            .iter()
            .map(|(k, i)| (*k, Icon::new(i.clone())))
            .chain(
                CONN_DB_ICONS
                    .iter()
                    .map(|k| (*k, crate::shell::icons::db_logo_icon(k))),
            );
        for (i, (key, icon)) in choices
            .enumerate()
            .filter(|(_, (k, _))| q.is_empty() || k.contains(&q))
        {
            let selected = self.icon.as_deref() == Some(key);
            let k = key.to_string();
            icons = icons.child(
                div()
                    .id(("conn-icon", i))
                    .size(px(ICON_CELL))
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
                        move |w, cx| crate::shell::style::Tip::new(k.clone()).build(w, cx)
                    })
                    .child(icon.size(px(ICON_GLYPH)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.icon = Some(k.clone());
                        cx.notify();
                    }))
                    .test_support(),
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
            .rounded(px(R_MD))
            .bg(crate::shell::theme::tokens(cx).hv)
            .border_1()
            .border_color(theme.border)
            .child(badge(&name, accent, conn_icon(&self.icon), 28.0))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_SM))
                            .font_medium()
                            .truncate()
                            .child(name),
                    )
                    .child(
                        div()
                            .text_size(text_rem(TX_SM))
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
                        input::field(&self.icon_search)
                            .id("conn-icon-search")
                            .cleanable(true),
                    )
                    .child(icons),
            ))
            .child(field(cx, t!("conn.preview").into_owned(), preview))
            .into_any_element()
    }

    /// Colour swatches of the Appearance page and the custom colour picker.
    fn color_swatches(&self, cx: &mut Context<Self>) -> Div {
        let mut swatches = h_flex().gap(px(S2)).ml(px(-3.)).flex_wrap().items_center();
        for (i, hex) in CONN_COLORS.iter().enumerate() {
            let c = parse_hex(hex).unwrap();
            let selected = self.color.as_deref() == Some(*hex);
            let h = hex.to_string();
            swatches = swatches.child(
                div()
                    .id(("conn-color", i))
                    .size(px(28.))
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
                    .text_size(text_rem(TX_SM))
                    .text_color(t.tx2)
                    .child(t!("mcp.form_label").into_owned()),
            )
            .child(
                div()
                    .text_size(text_rem(TX_SM))
                    .text_color(t.tx3)
                    .whitespace_normal()
                    .child(t!("mcp.form_help").into_owned()),
            )
            .child(seg_fill_panel(items, cx))
            .child(
                div()
                    .p(px(S4))
                    .rounded(px(R_MD))
                    .bg(if warn { t.red.opacity(0.10) } else { t.hv })
                    .text_size(text_rem(TX_SM))
                    .text_color(if warn { t.red_text } else { t.tx2 })
                    .whitespace_normal()
                    .child(t!(desc).into_owned()),
            )
            .into_any_element()
    }

    /// Environment: five-way segmented control, with a single-line note below.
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
                it = it
                    .tone(t.red_text)
                    .tone_fill(t.red.opacity(0.22), t.red.opacity(0.45));
            }
            items.push(it);
        }
        let desc = match self.env {
            Env::Local => "t4.env_desc_local",
            Env::Dev => "t4.env_desc_dev",
            Env::Staging => "t4.env_desc_staging",
            Env::Team => "t4.env_desc_team",
            Env::Prod => "prod.env_note",
        };
        let prod = self.env == Env::Prod;
        let hint = if prod {
            h_flex()
                .id("env-hint")
                .mt(px(S2))
                .gap(px(S3))
                .items_center()
                .child(div().size(px(6.)).rounded_full().bg(t.red).flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(text_rem(TX_SM))
                        .text_color(t.red_text)
                        .truncate()
                        .child(t!(desc).to_string()),
                )
                .test_support()
                .into_any_element()
        } else {
            div()
                .id("env-hint")
                .mt(px(S2))
                .text_size(text_rem(TX_SM))
                .text_color(t.tx4)
                .truncate()
                .child(t!(desc).to_string())
                .test_support()
                .into_any_element()
        };
        v_flex()
            .id("conn-env")
            .gap(px(5.))
            .child(
                div()
                    .text_size(text_rem(TX_SM))
                    .text_color(t.tx2)
                    .child(t!("prod.env").into_owned()),
            )
            .child(seg_fill_panel(items, cx))
            .child(hint)
            .test_support()
            .into_any_element()
    }
}
