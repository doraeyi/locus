use super::*;

impl QueryTab {
    pub(super) fn render_results(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::results::ui::{Pane, Special};
        let phase = self.status.read(cx).phase;
        let showing_tool = matches!(self.ui.special, Some(Special::Plan | Special::Stats));
        if self.out.results.is_empty() && self.out.messages.is_empty() && !showing_tool {
            let text = match phase {
                Phase::Connecting => t!("state.connecting"),
                Phase::Running | Phase::Cancelling => t!("results.waiting"),
                _ => t!("grid.empty"),
            };
            let hint = matches!(phase, Phase::Idle).then(|| t!("t2.run_hint").into_owned());
            return empty_with_hint(text.into_owned(), hint, cx);
        }
        // Relations of the tables this query uses: a diagram limited to them.
        let query_tables = {
            let mut v: Vec<(Option<String>, String)> = Vec::new();
            for r in locus_core::query::types::split_statements(&self.last_sql) {
                let stmt = &self.last_sql[r];
                for (_, schema, table) in locus_core::query::sqlrefs::table_refs(stmt) {
                    if !v.iter().any(|(s, t)| {
                        t.eq_ignore_ascii_case(&table)
                            && (s.is_none() || schema.is_none() || *s == schema)
                    }) {
                        v.push((schema, table));
                    }
                }
            }
            if v.is_empty()
                && let Some(t) = self.current_table()
            {
                for c in t.read(cx).delegate().rs.columns() {
                    if let Some(o) = &c.origin
                        && !o.schema.is_empty()
                        && !v
                            .iter()
                            .any(|(s, t)| s.as_deref() == Some(o.schema.as_str()) && *t == o.table)
                    {
                        v.push((Some(o.schema.clone()), o.table.clone()));
                    }
                }
            }
            v
        };
        let strip = self.render_strip(query_tables, cx);
        let body = match self.pane() {
            Pane::Data(i) => self.render_result(&self.out.results[i], cx),
            Pane::NoData => self.render_no_data(cx),
            Pane::Messages => v_flex()
                .size_full()
                .child(div().flex_1().min_h_0().child(self.render_messages(cx)))
                .child(self.messages_footer(cx))
                .into_any_element(),
            Pane::Plan => self.render_plan(cx),
            Pane::Stats => self.render_stats(cx),
        };
        let bar = self.render_export_bar(cx);
        v_flex()
            .size_full()
            .child(strip)
            .children(bar)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    pub fn truncated_at(&self) -> Option<u64> {
        self.out.truncated
    }

    pub(super) fn render_result(&self, r: &ResultTab, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let g = r.table.read(cx).delegate();
        let note = r.note.map(|n| match n {
            Note::Cancelled => (
                t!("results.note_cancelled", n = fmt::count(r.rows)).into_owned(),
                theme.warning,
            ),
            Note::Failed => (
                t!("results.note_failed", n = fmt::count(r.rows)).into_owned(),
                theme.danger,
            ),
            Note::Truncated(n) => (
                t!("results.note_truncated", n = fmt::count(n)).into_owned(),
                theme.warning,
            ),
        });
        let staged = g.staged.count();
        let counts = g.staged.counts();
        let editable = g.editable();
        let rows_editable = g.rows_editable();
        let no_new_rows = g.staged.new_rows.is_empty();
        let picked = g.rows_selected();
        let picked_hidden = if picked > 0 {
            g.rows_selected_hidden()
        } else {
            0
        };
        let picked_deleted = g.selection_all_deleted();
        let mut col = v_flex().size_full();
        if let Some((text, color)) = note {
            col = col.child(line_bar("note", IconName::Info, text, color, cx));
        }
        col = col.children(self.render_chips(cx));
        if picked > 0 {
            col = col.child(self.render_row_pick(
                picked,
                picked_hidden,
                picked_deleted,
                rows_editable,
                cx,
            ));
        } else if editable && staged == 0 && self.ap.error.is_none() {
            col = col.child(
                h_flex()
                    .id("editable")
                    .flex_none()
                    .gap(px(sc::S4))
                    .px(px(sc::S5))
                    .py(px(sc::S2))
                    .items_center()
                    .text_size(sc::text_rem(sc::TX_SM))
                    .text_color(theme.muted_foreground)
                    .border_b_1()
                    .border_color(theme.border)
                    .child(div().flex_1().min_w_0().truncate().child(if rows_editable {
                        t!("edit.editable_hint").to_string()
                    } else {
                        t!("edit.joined_hint").to_string()
                    }))
                    .when(rows_editable, |h| h.child(self.add_row_button(cx))),
            );
        }
        if editable && (staged > 0 || self.ap.error.is_some()) {
            col = col.child(self.render_pending(counts, rows_editable, cx));
        }
        let body = if r.rows == 0 && no_new_rows && r.note == Some(Note::Cancelled) {
            empty(t!("results.cancelled_empty").into_owned(), cx)
        } else {
            DataTable::new(&r.table)
                .bordered(false)
                .stripe(crate::settings::get(cx).grid_stripes())
                .with_size(gpui_kit::component::Size::Size(px(
                    crate::shell::theme::grid_row_height(cx),
                )))
                .into_any_element()
        };
        let pager = self.render_pager(r.rows, cx);
        let grid = crate::shell::theme::no_ligatures(div().flex_1().min_h_0())
            .font_family(crate::shell::theme::grid_font(cx))
            .text_size(px(crate::shell::theme::grid_size(cx)));
        col.child(Self::grid_actions(grid, cx).child(body))
            .children(pager)
            .into_any_element()
    }

    pub(super) fn render_messages(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let tk = crate::shell::theme::tokens(cx);
        let mut list = v_flex()
            .id("messages")
            .size_full()
            .p(px(sc::S4))
            .gap(px(sc::S2))
            .overflow_y_scroll();
        for (i, text) in self.out.echoes.iter().enumerate() {
            list = list.child(
                h_flex()
                    .id(("echo", i))
                    .gap(px(sc::S4))
                    .items_start()
                    .px(px(sc::S4))
                    .py(px(sc::S2))
                    .rounded_md()
                    .bg(theme.muted.opacity(0.4))
                    .text_size(sc::text_rem(sc::TX_BASE))
                    .child(
                        div()
                            .flex_none()
                            .h(px(sc::H_ROW))
                            .flex()
                            .items_center()
                            .child(Icon::new(IconName::Info).small().text_color(tk.tx3)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .py(px(sc::S1))
                            .child(text.clone()),
                    ),
            );
        }
        for m in &self.out.messages {
            let (icon, color, text, detail) = match &m.kind {
                MsgKind::Rows(n) => (
                    IconName::Check,
                    theme.success,
                    t!("msg.rows", n = fmt::rows(*n)).into_owned(),
                    None,
                ),
                MsgKind::Affected(n) => (
                    IconName::Check,
                    theme.success,
                    t!("msg.affected", n = fmt::rows(*n)).into_owned(),
                    None,
                ),
                MsgKind::Truncated(n) => (
                    IconName::Info,
                    theme.warning,
                    t!("msg.truncated", n = fmt::count(*n)).into_owned(),
                    None,
                ),
                MsgKind::Cancelled(n) => (
                    IconName::Info,
                    theme.warning,
                    t!("msg.cancelled", n = fmt::rows(*n)).into_owned(),
                    None,
                ),
                MsgKind::Error(e, n) => {
                    let detail = match e.code {
                        Some(code) => format!("[{code}] {}", e.message),
                        None => e.message.clone(),
                    };
                    let title = if *n > 0 {
                        format!(
                            "{} · {}",
                            statement_error_title(e),
                            t!("msg.rows_kept", n = fmt::rows(*n))
                        )
                    } else {
                        statement_error_title(e)
                    };
                    (IconName::CircleX, theme.danger, title, Some(detail))
                }
            };
            let sql = m
                .sql
                .as_deref()
                .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            list = list.child(
                v_flex()
                    .id(("msg", m.index))
                    .test_support()
                    .gap(px(sc::S1))
                    .px(px(sc::S4))
                    .py(px(sc::S2))
                    .rounded_md()
                    .bg(theme.muted.opacity(0.4))
                    .child(
                        h_flex()
                            .gap(px(sc::S4))
                            .items_center()
                            .text_size(sc::text_rem(sc::TX_BASE))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(theme.muted_foreground)
                                    .child(format!("{}.", m.index + 1)),
                            )
                            .child(Icon::new(icon).small().flex_none().text_color(color))
                            .child(div().flex_none().font_medium().child(text))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.muted_foreground)
                                    .font_family(theme.mono_font_family.clone())
                                    .child(sql),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(sc::text_rem(sc::TX_SM))
                                    .text_color(theme.muted_foreground)
                                    .child(fmt::duration(m.elapsed)),
                            ),
                    )
                    .when_some(detail, |v, d| {
                        let (code, msg) = match d.strip_prefix('[').and_then(|r| r.split_once("] "))
                        {
                            Some((c, m)) => (Some(format!("[{c}]")), m.to_string()),
                            None => (None, d),
                        };
                        let mono = theme.mono_font_family.clone();
                        v.child(
                            h_flex()
                                .gap(px(crate::shell::scale::S3))
                                .items_start()
                                .text_size(crate::shell::scale::text_rem(
                                    crate::shell::scale::TX_SM,
                                ))
                                .children(code.map(|c| {
                                    div()
                                        .flex_none()
                                        .font_family(mono)
                                        .text_color(tk.tx3)
                                        .child(c)
                                }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .whitespace_normal()
                                        .text_color(tk.tx1)
                                        .child(msg),
                                ),
                        )
                    })
                    .when_some(self.out.notice_text(m.index), |v, text| {
                        v.child(
                            div()
                                .id(("notice", m.index))
                                .test_support()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(sc::text_rem(sc::TX_SM))
                                .text_color(tk.tx1)
                                .child(text),
                        )
                    }),
            );
        }
        let hidden = self.out.notices_hidden();
        if hidden > 0 {
            let mut text = t!("msg.notices_hidden", n = fmt::count(hidden as u64)).into_owned();
            if self.out.notices_dropped > 0 {
                text = format!(
                    "{text} · {}",
                    t!(
                        "msg.notices_kept",
                        n = fmt::count(self.out.notices.len() as u64)
                    )
                );
            }
            list = list.child(
                h_flex()
                    .id("notices-more")
                    .test_support()
                    .gap(px(sc::S4))
                    .items_center()
                    .px(px(sc::S4))
                    .text_size(sc::text_rem(sc::TX_SM))
                    .text_color(tk.tx3)
                    .child(
                        div()
                            .id("notices-more-text")
                            .test_support()
                            .min_w_0()
                            .child(text),
                    )
                    .child(
                        crate::ui::btn::secondary("notices-copy")
                            .compact()
                            .label(t!("msg.notices_copy").into_owned())
                            .on_click(cx.listener(|this, _, _, cx| {
                                let text = this.out.all_notices();
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                crate::shell::toast::show(t!("act.copied").to_string(), cx);
                            })),
                    ),
            );
        }
        list.into_any_element()
    }

    /// The pane body: editor and results (toolbar and status bar are in the v3 card).
    pub fn render_pane(
        &self,
        _conns: &[SavedConnection],
        editor_size: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let editor = self.editor.read(cx).state.clone();
        let snippet_mode = self.editor.read(cx).snippet_active(cx);
        let routine_bar = self.render_routine_bar(cx);
        let lower = match self.render_routine_errors(cx) {
            Some(e) => e,
            None => self.render_results(cx).into_any_element(),
        };
        v_flex()
            .key_context("QueryTab")
            .size_full()
            .children(routine_bar)
            .children(
                self.grid_menu
                    .as_ref()
                    .map(|(m, pos, _)| crate::ui::menu::popup_at(m, *pos)),
            )
            .children(self.render_find(cx))
            .child(
                div().flex_1().min_h_0().child(
                    v_resizable(SharedString::from(format!("work-split-{}", self.id)))
                        .child(
                            resizable_panel().size(editor_size).child(
                                div()
                                    .key_context(if snippet_mode {
                                        "Editor SnippetMode"
                                    } else {
                                        "Editor"
                                    })
                                    .on_action(cx.listener(
                                        |this,
                                         _: &crate::shell::keymap::act::AcceptCompletion,
                                         w,
                                         cx| {
                                            this.accept_completion(w, cx);
                                        },
                                    ))
                                    .on_action(cx.listener(
                                        |this,
                                         _: &crate::shell::keymap::act::PrevSnippetStop,
                                         w,
                                         cx| {
                                            this.snippet_prev(w, cx);
                                        },
                                    ))
                                    .on_action(cx.listener(
                                        |this,
                                         _: &crate::shell::keymap::act::ExitSnippet,
                                         _,
                                         cx| {
                                            this.snippet_exit(cx);
                                        },
                                    ))
                                    .size_full()
                                    .map(|d| {
                                        if crate::settings::get(cx).editor_ligatures() {
                                            d
                                        } else {
                                            crate::shell::theme::no_ligatures(d)
                                        }
                                    })
                                    .child(Editor::new(&editor).bordered(false).h_full()),
                            ),
                        )
                        .child(
                            resizable_panel().child(
                                div()
                                    .size_full()
                                    .border_t_1()
                                    .border_color(theme.border)
                                    .child(lower),
                            ),
                        )
                        .on_resize(|state, _, cx| {
                            let (editor, whole) = {
                                let s = state.read(cx);
                                (
                                    s.sizes().first().map(|p| p.as_f32()),
                                    s.container_size().as_f32(),
                                )
                            };
                            let Some(share) =
                                editor.and_then(|e| locus_core::query::split::share_of(e, whole))
                            else {
                                return;
                            };
                            if crate::settings::get(cx).editor_split != Some(share) {
                                crate::settings::update(cx, |s| s.editor_split = Some(share));
                            }
                        }),
                ),
            )
    }
}

pub(crate) fn empty(text: String, cx: &App) -> AnyElement {
    empty_with_hint(text, None, cx)
}

/// Empty state: message in `tx3` 12 px, optional second line with a key hint.
pub(crate) fn empty_with_hint(text: String, hint: Option<String>, cx: &App) -> AnyElement {
    use crate::shell::scale::*;
    let t = crate::shell::theme::tokens(cx);
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap(px(S3))
        .text_size(text_rem(TX_SM))
        .text_color(t.tx3)
        .child(text)
        .children(hint.map(|h| {
            div()
                .text_size(text_rem(TX_MONO))
                .text_color(t.tx4)
                .child(h)
        }))
        .into_any_element()
}

pub(super) fn line_bar(
    id: &'static str,
    icon: IconName,
    text: String,
    color: Hsla,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    h_flex()
        .id(id)
        .flex_none()
        .gap(px(sc::S4))
        .px(px(sc::S5))
        .py(px(sc::S2))
        .items_center()
        .text_size(sc::text_rem(sc::TX_SM))
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::new(icon).xsmall().flex_none().text_color(color))
        .child(div().flex_1().min_w_0().truncate().child(text))
}

impl Render for QueryTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.run_restored_table(window, cx);
        if let Some(v) = &self.pageslot.view {
            return v.clone().into_any_element();
        }
        if self.diagram.is_some() {
            return self.render_diagram(window, cx).into_any_element();
        }
        if self.structure.is_some() {
            return self.render_structure(window, cx);
        }
        if self.table_mode.is_some() {
            return self.render_table_pane(cx);
        }
        let conns = std::mem::take(&mut self.space_conns);
        // E7: the pane is the window minus the title bar, card header, toolbar and status bar (about 150 px).
        let pane_h = f32::from(window.viewport_size().height) - 150.0;
        let share = crate::settings::get(cx).editor_split;
        let editor_h = locus_core::query::split::editor_height(pane_h, share);
        let el = self
            .render_pane(&conns, px(editor_h), cx)
            .into_any_element();
        self.space_conns = conns;
        el
    }
}

/// First non-blank, non-comment line of the buffer, read line by line from
/// the rope (never the whole text: the sidebar shows it every frame and a
/// buffer can be megabytes).
pub fn first_line_title(state: &gpui_kit::component::input::EditorState) -> String {
    use gpui_kit::component::input::RopeExt as _;
    let rope = state.text();
    for row in 0..rope.lines_len().min(50) {
        let line = rope.slice_line(row).to_string();
        let l = line.trim();
        if !l.is_empty() && !l.starts_with("--") {
            return l.chars().take(48).collect();
        }
    }
    String::new()
}
