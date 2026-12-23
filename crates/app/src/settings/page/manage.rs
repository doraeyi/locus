//! Settings › Spaces and Settings › Connections: lists of what the app holds, each row
//! opening the existing editor (Space popover, connection dialog). The page reads the
//! app (`Locus`) it was given with [`SettingsPage::set_host`]; the actions go back as
//! [`ManageEvent`]s and run in `Locus::on_manage_event`.
use super::*;

/// What a button on the Spaces or Connections page asks the app to do.
#[derive(Clone, Debug)]
pub(crate) enum ManageEvent {
    /// Space id: open its popover (name, colour, icon).
    EditSpace(String),
    NewSpace,
    NewConnection,
    /// Connection id: open its dialog.
    EditConnection(String),
    ImportDbeaver,
    ImportEnv,
    /// Connections without passwords, to a JSON file.
    ExportConnections,
}

struct SpaceRow {
    id: String,
    name: String,
    color: Hsla,
    conns: usize,
    tabs: usize,
    folder: Option<String>,
}

struct ConnRow {
    id: String,
    name: String,
    badge: AnyElement,
    env: locus_core::connection::store::Env,
    place: String,
    spaces: Vec<String>,
}

impl SettingsPage {
    /// The app whose Spaces and connections the page lists (re-rendered when it changes).
    pub(crate) fn set_host(&mut self, host: &Entity<Locus>, cx: &mut Context<Self>) {
        self.host = Some(host.downgrade());
        self._host = Some(cx.observe(host, |_, _, cx| cx.notify()));
    }

    fn space_rows_data(&self, cx: &App) -> Vec<SpaceRow> {
        let Some(h) = self.host.as_ref().and_then(|h| h.upgrade()) else {
            return Vec::new();
        };
        h.read(cx)
            .spaces
            .iter()
            .map(|s| SpaceRow {
                id: s.id.clone(),
                name: s.name.clone(),
                color: s.accent(cx),
                conns: s.connections.len(),
                tabs: s.tabs.len(),
                folder: s.folder.clone(),
            })
            .collect()
    }

    fn conn_rows_data(&self, cx: &App) -> Vec<ConnRow> {
        let Some(h) = self.host.as_ref().and_then(|h| h.upgrade()) else {
            return Vec::new();
        };
        let l = h.read(cx);
        l.conns
            .iter()
            .map(|c| {
                let spec = locus_core::connection::engine::spec(c.kind);
                let place = if spec.uses_file_path {
                    c.database.clone().unwrap_or_default()
                } else {
                    format!("{}:{}", c.host, c.port)
                };
                ConnRow {
                    id: c.id.clone(),
                    name: c.name.clone(),
                    badge: l.conn_badge(c, cx),
                    env: c.env,
                    place,
                    spaces: l
                        .spaces
                        .iter()
                        .filter(|s| s.connections.contains(&c.id))
                        .map(|s| s.name.clone())
                        .collect(),
                }
            })
            .collect()
    }

    /// One list row: leading mark, title (+ trailing tag), subtitle, "Edit…".
    fn manage_row(
        id: ElementId,
        lead: AnyElement,
        title: String,
        tag: Option<AnyElement>,
        sub: String,
        on_edit: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let btn_id = ElementId::NamedChild(Arc::new(id.clone()), "edit".into());
        h_flex()
            .id(id)
            .gap(px(S5))
            .py(px(S5))
            .items_center()
            .border_b_1()
            .border_color(t.ln)
            .child(lead)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(S1))
                    .child(
                        h_flex()
                            .gap(px(S3))
                            .items_center()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_color(t.tx)
                                    .child(title),
                            )
                            .children(tag),
                    )
                    .child(
                        div()
                            .text_size(text_rem(TX_SM))
                            .text_color(t.tx3)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(sub),
                    ),
            )
            .child(
                btn::ghost(btn_id)
                    .label(t!("sp.m_edit").into_owned())
                    .on_click(on_edit),
            )
            .into_any_element()
    }

    /// Rows of Settings › Spaces, filtered by the search text.
    pub(super) fn spaces_rows(&self, q: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        let cat = Self::cat_name(Cat::Spaces);
        for s in self.space_rows_data(cx) {
            let mut sub = t!(
                "sp.m_space_sub",
                conns = s.conns.to_string(),
                tabs = s.tabs.to_string()
            )
            .into_owned();
            if let Some(f) = &s.folder {
                sub.push_str(&t!("sp.m_space_git", path = f.clone()));
            }
            if !q.is_empty() && !matches_query(&format!("{} {sub} {cat}", s.name), q) {
                continue;
            }
            let dot = div()
                .flex_none()
                .size(px(10.))
                .rounded_full()
                .bg(s.color)
                .into_any_element();
            let id = s.id.clone();
            let edit = cx.listener(move |_, _: &ClickEvent, _, cx| {
                cx.emit(SettingsPageEvent::Manage(ManageEvent::EditSpace(
                    id.clone(),
                )))
            });
            rows.push(Self::manage_row(
                ElementId::Name(format!("mspace-{}", s.id).into()),
                dot,
                s.name,
                None,
                sub,
                edit,
                cx,
            ));
        }
        if q.is_empty() || matches_query(&format!("{} {cat}", t!("sp.m_new_space")), q) {
            rows.push(
                h_flex()
                    .pt(px(S5))
                    .child(
                        btn::secondary("mspace-new")
                            .label(t!("sp.m_new_space").into_owned())
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(SettingsPageEvent::Manage(ManageEvent::NewSpace))
                            })),
                    )
                    .into_any_element(),
            );
        }
        rows
    }

    /// Rows of Settings › Connections, filtered by the search text.
    pub(super) fn conns_rows(&self, q: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = crate::shell::theme::tokens(cx);
        let cat = Self::cat_name(Cat::Connections);
        let all = self.conn_rows_data(cx);
        let mut rows = Vec::new();
        if q.is_empty() {
            rows.push(
                div()
                    .pb(px(S3))
                    .text_size(text_rem(TX_SM))
                    .text_color(t.tx3)
                    .child(t!("sp.m_all_conns", n = all.len().to_string()).into_owned())
                    .into_any_element(),
            );
        }
        let sep = t!("sp.m_list_sep").into_owned();
        for c in all {
            let mut sub = c.place.clone();
            if !c.spaces.is_empty() {
                sub.push_str(&t!("sp.m_used_in", spaces = c.spaces.join(&sep)));
            }
            if !q.is_empty()
                && !matches_query(&format!("{} {sub} {} {cat}", c.name, c.env.badge()), q)
            {
                continue;
            }
            let (ebg, efg) = crate::shell::theme::env_colors(c.env, cx);
            let tag = div()
                .flex_none()
                .px(px(S3))
                .py(px(1.))
                .rounded(px(4.))
                .bg(ebg)
                .text_color(efg)
                .text_size(text_rem(TX_XS))
                .font_weight(FontWeight::SEMIBOLD)
                .child(c.env.badge())
                .into_any_element();
            let id = c.id.clone();
            let edit = cx.listener(move |_, _: &ClickEvent, _, cx| {
                cx.emit(SettingsPageEvent::Manage(ManageEvent::EditConnection(
                    id.clone(),
                )))
            });
            rows.push(Self::manage_row(
                ElementId::Name(format!("mconn-{}", c.id).into()),
                c.badge,
                c.name,
                Some(tag),
                sub,
                edit,
                cx,
            ));
        }
        let footer_hay = format!(
            "{} {} {} {cat}",
            t!("sp.m_new_conn"),
            t!("sp.m_import"),
            t!("sp.m_export")
        );
        if q.is_empty() || matches_query(&footer_hay, q) {
            let me = cx.entity().downgrade();
            let import = btn::secondary("mconn-import")
                .label(t!("sp.m_import").into_owned())
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    let (a, b) = (me.clone(), me.clone());
                    menu.item(
                        crate::ui::menu::new(t!("sp.m_import_dbeaver").to_string()).on_click(
                            move |_, _, cx| {
                                let _ = a.update(cx, |_, cx| {
                                    cx.emit(SettingsPageEvent::Manage(ManageEvent::ImportDbeaver))
                                });
                            },
                        ),
                    )
                    .item(
                        crate::ui::menu::new(t!("sp.m_import_env").to_string()).on_click(
                            move |_, _, cx| {
                                let _ = b.update(cx, |_, cx| {
                                    cx.emit(SettingsPageEvent::Manage(ManageEvent::ImportEnv))
                                });
                            },
                        ),
                    )
                });
            rows.push(
                h_flex()
                    .pt(px(S5))
                    .gap(px(S4))
                    .items_center()
                    .flex_wrap()
                    .child(
                        btn::primary("mconn-new")
                            .label(t!("sp.m_new_conn").into_owned())
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(SettingsPageEvent::Manage(ManageEvent::NewConnection))
                            })),
                    )
                    .child(import)
                    .child(
                        btn::secondary("mconn-export")
                            .label(t!("sp.m_export").into_owned())
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(SettingsPageEvent::Manage(ManageEvent::ExportConnections))
                            })),
                    )
                    .into_any_element(),
            );
        }
        rows
    }
}
