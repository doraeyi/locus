use super::*;
use crate::ui::input;

/// Narrowest text column of a setting row before its control moves below it.
const ROW_TEXT_W: f32 = 180.0;

impl SettingsPage {
    fn choice(id: String, label: String, on: bool, f: impl Fn(&mut Settings) + 'static) -> Choice {
        Choice {
            id,
            label,
            on,
            lang: None,
            apply: Rc::new(f),
        }
    }

    /// The [on, off] pair of a switch whose setting stores a plain bool.
    fn on_off(id: &str, on: bool, set: fn(&mut Settings, bool)) -> Vec<Choice> {
        vec![
            Self::choice(
                format!("{id}-on"),
                t!("settings.count_on").into_owned(),
                on,
                move |s| set(s, true),
            ),
            Self::choice(
                format!("{id}-off"),
                t!("settings.count_off").into_owned(),
                !on,
                move |s| set(s, false),
            ),
        ]
    }

    fn choices(&self, ctl: Ctl) -> Vec<Choice> {
        let s = &self.s;
        macro_rules! c {
            ($id:expr, $label:expr, $on:expr, $f:expr) => {
                Self::choice($id, $label, $on, $f)
            };
        }
        match ctl {
            Ctl::Language => {
                let cur = rust_i18n::locale().to_string();
                locus_settings::LANGUAGES
                    .iter()
                    .copied()
                    .map(|code| Choice {
                        id: format!("lang-{code}"),
                        label: {
                            let k = format!("lang.{code}");
                            t!(&k).into_owned()
                        },
                        on: cur == code,
                        lang: Some(code),
                        apply: Rc::new(|_| {}),
                    })
                    .collect()
            }
            Ctl::Theme => {
                let cur = s.theme.clone().unwrap_or_else(|| "system".into());
                [
                    ("system", "settings.theme_system"),
                    ("light", "settings.theme_light"),
                    ("dark", "settings.theme_dark"),
                ]
                .into_iter()
                .map(|(v, k)| {
                    c!(
                        format!("theme-{v}"),
                        t!(k).into_owned(),
                        cur == v,
                        move |s: &mut Settings| s.theme = Some(v.into())
                    )
                })
                .collect()
            }
            Ctl::FontSize => {
                let cur = s.font_size.unwrap_or(crate::shell::theme::UI_FONT_SIZE);
                [12.0f32, 13.0, 14.0, 15.0, 16.0, 18.0]
                    .into_iter()
                    .map(|f| {
                        c!(
                            format!("font-{f}"),
                            format!("{f}"),
                            (cur - f).abs() < 0.1,
                            move |s: &mut Settings| s.font_size = Some(f)
                        )
                    })
                    .collect()
            }
            Ctl::Motion => {
                let rm = s.reduce_motion;
                vec![
                    c!(
                        "motion-on".into(),
                        t!("settings.motion_on").into_owned(),
                        !rm,
                        |s: &mut Settings| s.reduce_motion = false
                    ),
                    c!(
                        "motion-off".into(),
                        t!("settings.motion_off").into_owned(),
                        rm,
                        |s: &mut Settings| s.reduce_motion = true
                    ),
                ]
            }
            Ctl::NewTabPos => {
                let top = s.new_tabs_on_top();
                vec![
                    c!(
                        "newtab-bottom".into(),
                        t!("sp.new_tab_bottom").into_owned(),
                        !top,
                        |s: &mut Settings| s.new_tab_position = None
                    ),
                    c!(
                        "newtab-top".into(),
                        t!("sp.new_tab_top").into_owned(),
                        top,
                        |s: &mut Settings| s.new_tab_position = Some("top".into())
                    ),
                ]
            }
            Ctl::GridStripes => {
                let on = s.grid_stripes();
                vec![
                    c!(
                        "stripes-on".into(),
                        t!("settings.count_on").into_owned(),
                        on,
                        |s: &mut Settings| s.grid_stripes = Some(true)
                    ),
                    c!(
                        "stripes-off".into(),
                        t!("settings.count_off").into_owned(),
                        !on,
                        |s: &mut Settings| s.grid_stripes = Some(false)
                    ),
                ]
            }
            Ctl::Material => {
                let supported = crate::shell::glass::materials();
                let cur = crate::shell::glass::pick(s.material.as_deref(), supported);
                supported
                    .iter()
                    .copied()
                    .map(|v| {
                        let k = match v {
                            "mica" => "settings.mat_mica",
                            "mica_alt" => "settings.mat_mica_alt",
                            "blur" => "settings.mat_blur",
                            _ => "settings.mat_opaque",
                        };
                        c!(
                            format!("mat-{v}"),
                            t!(k).into_owned(),
                            cur == v,
                            move |s: &mut Settings| s.material = Some(v.into())
                        )
                    })
                    .collect()
            }
            Ctl::Translucency => {
                let cur = s.translucency_value();
                locus_settings::TRANSLUCENCY_CHOICES
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| {
                        c!(
                            format!("tr-{i}"),
                            if i == 0 {
                                t!("t0.tr_default").into_owned()
                            } else {
                                format!("+{}%", (v * 100.0).round())
                            },
                            (cur - v).abs() < 0.01,
                            move |s: &mut Settings| s.translucency = Some(v)
                        )
                    })
                    .collect()
            }
            Ctl::SpaceTint => {
                let cur = s.space_tint();
                [0.0f32, 0.5, 1.0, 1.5, 2.0]
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| {
                        c!(
                            format!("st-{i}"),
                            format!("{v}"),
                            (cur - v).abs() < 0.01,
                            move |s: &mut Settings| s.space_tint = Some(v)
                        )
                    })
                    .collect()
            }
            Ctl::RowLimit => {
                let cur = s.row_limit.unwrap_or(locus_settings::DEFAULT_ROW_LIMIT);
                [1_000u64, 10_000, 100_000, 1_000_000, 0]
                    .into_iter()
                    .map(|n| {
                        let label = if n == 0 {
                            t!("limit.unlimited").into_owned()
                        } else {
                            locus_core::util::fmt::count(n)
                        };
                        c!(
                            format!("limit-{n}"),
                            label,
                            cur == n,
                            move |s: &mut Settings| s.row_limit = Some(n)
                        )
                    })
                    .collect()
            }
            Ctl::RowsCap => {
                let cur = s.max_rows.unwrap_or(1_000_000);
                [100_000u64, 1_000_000, 5_000_000, 0]
                    .into_iter()
                    .map(|n| {
                        let label = if n == 0 {
                            t!("settings.no_cap").into_owned()
                        } else {
                            locus_core::util::fmt::count(n)
                        };
                        c!(
                            format!("cap-{n}"),
                            label,
                            cur == n,
                            move |s: &mut Settings| s.max_rows = Some(n)
                        )
                    })
                    .collect()
            }
            Ctl::PageIdle => {
                let cur = s.page_idle_minutes.unwrap_or(10);
                [2u64, 10, 30, 60]
                    .into_iter()
                    .map(|m| {
                        c!(
                            format!("idle-{m}"),
                            t!("settings.minutes", n = m.to_string()).into_owned(),
                            cur == m,
                            move |s: &mut Settings| s.page_idle_minutes = Some(m)
                        )
                    })
                    .collect()
            }
            Ctl::UpdateCheck => {
                let on = s.update_check();
                vec![
                    c!(
                        "upd-on".into(),
                        t!("settings.count_on").into_owned(),
                        on,
                        |s: &mut Settings| s.update_check = None
                    ),
                    c!(
                        "upd-off".into(),
                        t!("settings.count_off").into_owned(),
                        !on,
                        |s: &mut Settings| s.update_check = Some(false)
                    ),
                ]
            }
            Ctl::UpdateDownload => {
                let on = s.update_download();
                vec![
                    c!(
                        "upd-dl-on".into(),
                        t!("settings.count_on").into_owned(),
                        on,
                        |s: &mut Settings| s.update_download = None
                    ),
                    c!(
                        "upd-dl-off".into(),
                        t!("settings.count_off").into_owned(),
                        !on,
                        |s: &mut Settings| s.update_download = Some(false)
                    ),
                ]
            }
            // Stored either way: the default depends on the build (on for an RC).
            Ctl::UpdateBeta => {
                let on = s.update_beta(locus_core::update::update::current_is_prerelease());
                vec![
                    c!(
                        "upd-beta-on".into(),
                        t!("settings.count_on").into_owned(),
                        on,
                        |s: &mut Settings| s.update_beta = Some(true)
                    ),
                    c!(
                        "upd-beta-off".into(),
                        t!("settings.count_off").into_owned(),
                        !on,
                        |s: &mut Settings| s.update_beta = Some(false)
                    ),
                ]
            }
            Ctl::ParamEnabled => Self::on_off(
                "pe",
                locus_core::query::params::ParamOpts::from(s).enabled,
                |s, v| s.param_enabled = Some(v),
            ),
            Ctl::ParamColon => Self::on_off(
                "pc",
                locus_core::query::params::ParamOpts::from(s).colon,
                |s, v| s.param_colon = Some(v),
            ),
            Ctl::ParamAt => Self::on_off(
                "pa",
                locus_core::query::params::ParamOpts::from(s).at,
                |s, v| s.param_at = Some(v),
            ),
            Ctl::ParamDollar => Self::on_off(
                "pd",
                locus_core::query::params::ParamOpts::from(s).dollar,
                |s, v| s.param_dollar = Some(v),
            ),
            Ctl::ParamAnon => Self::on_off(
                "pq",
                locus_core::query::params::ParamOpts::from(s).anon,
                |s, v| s.param_anon = Some(v),
            ),
            Ctl::Count => {
                let nc = s.no_count;
                vec![
                    c!(
                        "count-on".into(),
                        t!("settings.count_on").into_owned(),
                        !nc,
                        |s: &mut Settings| s.no_count = false
                    ),
                    c!(
                        "count-off".into(),
                        t!("settings.count_off").into_owned(),
                        nc,
                        |s: &mut Settings| s.no_count = true
                    ),
                ]
            }
            Ctl::AutoPlan => {
                let off = s.no_auto_plan;
                vec![
                    c!(
                        "plan-on".into(),
                        t!("settings.count_on").into_owned(),
                        !off,
                        |s: &mut Settings| s.no_auto_plan = false
                    ),
                    c!(
                        "plan-off".into(),
                        t!("settings.count_off").into_owned(),
                        off,
                        |s: &mut Settings| s.no_auto_plan = true
                    ),
                ]
            }
            Ctl::ConfirmNonprod => {
                let cn = s.confirm_nonprod();
                vec![
                    c!(
                        "cn-on".into(),
                        t!("prod.on").into_owned(),
                        cn,
                        |s: &mut Settings| s.confirm_nonprod_writes = Some(true)
                    ),
                    c!(
                        "cn-off".into(),
                        t!("prod.off").into_owned(),
                        !cn,
                        |s: &mut Settings| s.confirm_nonprod_writes = Some(false)
                    ),
                ]
            }
            Ctl::ProdManualTx => {
                let on = s.prod_manual_tx();
                vec![
                    c!(
                        "pmt-on".into(),
                        t!("prod.on").into_owned(),
                        on,
                        |s: &mut Settings| s.prod_manual_tx = Some(true)
                    ),
                    c!(
                        "pmt-off".into(),
                        t!("prod.off").into_owned(),
                        !on,
                        |s: &mut Settings| s.prod_manual_tx = Some(false)
                    ),
                ]
            }
            Ctl::TxIdle => {
                let cur = s.tx_idle_minutes.unwrap_or(10);
                [0u64, 5, 10, 30]
                    .into_iter()
                    .map(|m| {
                        let label = if m == 0 {
                            t!("txn.idle_never").into_owned()
                        } else {
                            t!("settings.minutes", n = m.to_string()).into_owned()
                        };
                        c!(
                            format!("txidle-{m}"),
                            label,
                            cur == m,
                            move |s: &mut Settings| s.tx_idle_minutes = Some(m)
                        )
                    })
                    .collect()
            }
            Ctl::FormatCase => {
                let up = locus_core::config_adapter::format_options(s).uppercase_keywords;
                vec![
                    c!(
                        "fmt-upper".into(),
                        t!("format.upper").into_owned(),
                        up,
                        |s: &mut Settings| s.format_uppercase = Some(true)
                    ),
                    c!(
                        "fmt-asis".into(),
                        t!("format.as_typed").into_owned(),
                        !up,
                        |s: &mut Settings| s.format_uppercase = Some(false)
                    ),
                ]
            }
            Ctl::GitPath => Vec::new(),
            Ctl::GitPull => {
                let cur = s.git_pull();
                [
                    ("ff-only", "git.pull_ff"),
                    ("rebase", "git.pull_rebase"),
                    ("merge", "git.pull_merge"),
                ]
                .into_iter()
                .map(|(v, k)| {
                    c!(
                        format!("gitpull-{v}"),
                        t!(k).into_owned(),
                        cur == v,
                        move |s: &mut Settings| s.git_mut().pull = Some(v.into())
                    )
                })
                .collect()
            }
            Ctl::GitAutoFetch => {
                let cur = s.git_auto_fetch_minutes();
                [0u64, 5, 15, 30]
                    .into_iter()
                    .map(|m| {
                        let label = if m == 0 {
                            t!("git.fetch_off").into_owned()
                        } else {
                            t!("settings.minutes", n = m.to_string()).into_owned()
                        };
                        c!(
                            format!("gitfetch-{m}"),
                            label,
                            cur == m,
                            move |s: &mut Settings| s.git_mut().auto_fetch_minutes = Some(m)
                        )
                    })
                    .collect()
            }
            Ctl::GitSecretScan => {
                let on = s.git_secret_scan();
                vec![
                    c!(
                        "gitscan-on".into(),
                        t!("prod.on").into_owned(),
                        on,
                        |s: &mut Settings| s.git_mut().secret_scan = Some(true)
                    ),
                    c!(
                        "gitscan-off".into(),
                        t!("prod.off").into_owned(),
                        !on,
                        |s: &mut Settings| s.git_mut().secret_scan = Some(false)
                    ),
                ]
            }
            Ctl::FormatIndent => {
                let n = locus_core::config_adapter::format_options(s).indent;
                vec![
                    c!("fmt-i2".into(), "2".into(), n == 2, |s: &mut Settings| s
                        .format_indent =
                        Some(2)),
                    c!("fmt-i4".into(), "4".into(), n == 4, |s: &mut Settings| s
                        .format_indent =
                        Some(4)),
                ]
            }
        }
    }

    pub(super) fn cat_name(c: Cat) -> String {
        let k = CATS
            .iter()
            .find(|(x, _, _)| *x == c)
            .map(|(_, k, _)| *k)
            .unwrap_or("");
        t!(k).into_owned()
    }

    /// Re-reads the settings after a change made elsewhere on the page.
    pub(crate) fn reload_settings(&mut self, cx: &App) {
        self.s = crate::settings::get(cx).clone();
    }

    /// One row "label / description / control".
    pub(crate) fn row(
        &self,
        id: usize,
        label: String,
        desc: String,
        control: AnyElement,
        cx: &App,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        h_flex()
            .id(("srow", id))
            // The control moves below the text when the text would get too narrow to read.
            .flex_wrap()
            .gap_x(px(S7))
            .gap_y(px(S3))
            .py(px(S5))
            .items_center()
            .border_b_1()
            .border_color(t.ln)
            .child(
                v_flex()
                    .flex_grow_1()
                    .flex_basis(px(ROW_TEXT_W))
                    .min_w_0()
                    .gap(px(S1))
                    .child(div().text_color(t.tx).child(label))
                    .children((!desc.is_empty()).then(|| {
                        div()
                            .text_size(px(TX_SM))
                            .line_height(px(18.))
                            .text_color(t.tx3)
                            .whitespace_normal()
                            .child(desc)
                    })),
            )
            .child(div().flex_none().max_w_full().child(control))
            .into_any_element()
    }

    pub(super) fn controls(&self, ctl: Ctl, cx: &mut Context<Self>) -> AnyElement {
        if ctl == Ctl::GitPath {
            return div()
                .w(px(200.))
                .child(input::field(&self.git_path))
                .into_any_element();
        }
        if ctl.is_toggle() {
            return self.switch(ctl, cx);
        }
        let mut items = Vec::new();
        for ch in self.choices(ctl) {
            let (apply, lang) = (ch.apply.clone(), ch.lang);
            let l = cx.listener(move |this, _: &ClickEvent, _, cx| {
                match lang {
                    Some(l) => cx.emit(SettingsPageEvent::Language(l)),
                    None => {
                        crate::settings::update(cx, |s| apply(s));
                        this.s = crate::settings::get(cx).clone();
                        cx.emit(SettingsPageEvent::Changed);
                    }
                }
                cx.notify();
            });
            items.push(SegItem::new(
                ch.id,
                ch.label,
                ch.on,
                Rc::new(move |e, w, cx| l(e, w, cx)),
            ));
        }
        seg(items, cx)
    }

    /// An on/off setting as a switch: `choices` gives [on, off], in that order.
    fn switch(&self, ctl: Ctl, cx: &mut Context<Self>) -> AnyElement {
        let mut ch = self.choices(ctl).into_iter();
        let (Some(on), Some(off)) = (ch.next(), ch.next()) else {
            return div().into_any_element();
        };
        let (set_on, set_off) = (on.apply, off.apply);
        let me = cx.entity().downgrade();
        toggle::switch(SharedString::from(format!("sw-{ctl:?}")))
            .checked(on.on)
            .on_change(move |next, _, cx| {
                let apply = if *next { &set_on } else { &set_off }.clone();
                let _ = me.update(cx, |this, cx| {
                    crate::settings::update(cx, |s| apply(s));
                    this.s = crate::settings::get(cx).clone();
                    cx.emit(SettingsPageEvent::Changed);
                    cx.notify();
                });
            })
            .into_any_element()
    }

    pub(super) fn render_cat(
        &self,
        cat: Cat,
        rows: Vec<AnyElement>,
        show_title: bool,
        cx: &App,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        v_flex()
            .mb(px(S8))
            .children(show_title.then(|| {
                div()
                    .pb(px(S4))
                    .text_size(px(TX_LG))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.tx1)
                    .child(Self::cat_name(cat))
            }))
            .children(rows)
            .into_any_element()
    }
}
