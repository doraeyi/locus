use super::*;
use gpui_kit::component::Size;
use std::ops::Range;

impl GitPanel {
    // ---- changes ----------------------------------------------------------------------

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let Some(row) = self.rows.get(ix).cloned() else {
            return div().h(px(ROW_H)).into_any_element();
        };
        let base = h_flex()
            .id(("git-row", ix))
            .w_full()
            .h(px(ROW_H))
            .pl(px(S2))
            .pr(px(S5))
            .gap(px(S2))
            .items_center()
            .text_size(px(TX_BASE))
            .rounded(px(R_MD));
        match row {
            Row::Empty => base
                .text_color(t.tx3)
                .pl(px(S4))
                .child(t!("git.clean").into_owned())
                .into_any_element(),
            Row::Group { group, n } => self.render_group_row(ix, base, group, n, cx),
            Row::File {
                path,
                letter,
                group,
                untracked,
            } => self.render_file_row(ix, base, path, letter, group, untracked, cx),
        }
    }

    fn render_group_row(
        &self,
        ix: usize,
        base: Stateful<Div>,
        group: Group,
        n: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let title = match group {
            Group::Conflicts => t!("git.g_conflicts"),
            Group::Staged => t!("git.g_staged"),
            Group::Changes => t!("git.g_changes"),
        };
        let gname = SharedString::from(format!("git-grow-{ix}"));
        let all_btn = |id: &'static str, icon: &'static str, tipk: &'static str| {
            Button::new((id, ix))
                .ghost()
                .with_size(Size::Size(px(ACTION_BTN)))
                .icon(crate::shell::icons::icon(icon))
                .tooltip(t!(tipk).to_string())
        };
        let actions = h_flex()
            .flex_none()
            .invisible()
            .group_hover(gname.clone(), |s| s.visible())
            .when(group == Group::Staged, |d| {
                d.child(
                    all_btn("git-unstage-all", "minus", "git.unstage_all")
                        .on_click(cx.listener(|this, _, _, cx| this.unstage_all(cx))),
                )
            })
            .when(group == Group::Changes, |d| {
                d.child(
                    all_btn("git-discard-all", "undo", "git.discard_all").on_click(cx.listener(
                        |this, _, window, cx| {
                            let (tr, un) = this.changes_paths();
                            this.confirm_discard(tr, un, window, cx)
                        },
                    )),
                )
                .child(
                    all_btn("git-stage-all", "plus", "git.stage_all")
                        .on_click(cx.listener(|this, _, _, cx| this.stage_all(cx))),
                )
            });
        base.group(gname)
            .pl(px(S4))
            .text_size(px(TX_XS))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if group == Group::Conflicts {
                t.red_text
            } else {
                t.tx3
            })
            .child(
                div()
                    .flex_1()
                    .child(format!("{} ({n})", title.to_uppercase())),
            )
            .child(actions)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_file_row(
        &self,
        ix: usize,
        base: Stateful<Div>,
        path: String,
        letter: char,
        group: Group,
        untracked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let (dir, name) = locus_git::root::split_name(&path);
        let (dir, name) = (dir.to_string(), name.to_string());
        let gname = SharedString::from(format!("git-frow-{ix}"));
        let what = match group {
            Group::Staged => DiffWhat::Staged,
            _ if untracked => DiffWhat::Untracked,
            _ => DiffWhat::Unstaged,
        };
        let root = self.root_string().unwrap_or_default();
        let (p_click, p_open, p_stage, p_discard) =
            (path.clone(), path.clone(), path.clone(), path.clone());
        let btn = |id: &'static str, icon: &'static str, tipk: &'static str| {
            Button::new((id, ix))
                .ghost()
                .with_size(Size::Size(px(ACTION_BTN)))
                .icon(crate::shell::icons::icon(icon))
                .tooltip(t!(tipk).to_string())
        };
        let actions = h_flex()
            .flex_none()
            .invisible()
            .group_hover(gname.clone(), |s| s.visible())
            .child(
                btn("git-open", "pencil", "git.open_file").on_click(cx.listener(
                    move |this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(root) = &this.root {
                            cx.emit(GitEvent::OpenFile(root::abs_path(root, &p_open)));
                        }
                    },
                )),
            )
            .when(group == Group::Changes, |d| {
                let (tr, un) = if untracked {
                    (vec![], vec![p_discard.clone()])
                } else {
                    (vec![p_discard.clone()], vec![])
                };
                d.child(
                    btn("git-discard", "undo", "git.discard").on_click(cx.listener(
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.confirm_discard(tr.clone(), un.clone(), window, cx)
                        },
                    )),
                )
            })
            .when(group != Group::Conflicts, |d| {
                let staged = group == Group::Staged;
                d.child(
                    btn(
                        "git-stage",
                        if staged { "minus" } else { "plus" },
                        if staged { "git.unstage" } else { "git.stage" },
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if staged {
                            this.unstage(vec![p_stage.clone()], cx)
                        } else {
                            this.stage(vec![p_stage.clone()], cx)
                        }
                    })),
                )
            });
        let col = letter_color(letter, t);
        base.group(gname)
            .cursor_pointer()
            .hover(|s| s.bg(t.hv))
            .child(
                div()
                    .flex_none()
                    .w(px(16.))
                    .text_center()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(TX_XS))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(col)
                    .child(letter.to_string()),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(S3))
                    .items_baseline()
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(160.))
                            .truncate()
                            .text_color(if group == Group::Conflicts {
                                t.red_text
                            } else {
                                t.tx
                            })
                            .child(name),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(TX_XS))
                            .text_color(t.tx3)
                            .child(dir),
                    ),
            )
            .child(actions)
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if e.click_count() >= 2 {
                    if let Some(root) = &this.root {
                        cx.emit(GitEvent::OpenFile(root::abs_path(root, &p_click)));
                    }
                } else {
                    cx.emit(GitEvent::OpenDiff(DiffSpec {
                        root: root.clone(),
                        path: p_click.clone(),
                        what: what.clone(),
                    }));
                }
            }))
            .into_any_element()
    }

    /// (tracked, untracked) paths of the Changes group.
    fn changes_paths(&self) -> (Vec<String>, Vec<String>) {
        let mut tr = Vec::new();
        let mut un = Vec::new();
        if let Some(st) = &self.status {
            for e in st.unstaged() {
                if e.is_untracked() {
                    un.push(e.path.clone());
                } else {
                    tr.push(e.path.clone());
                }
            }
        }
        (tr, un)
    }

    /// Discarding cannot be undone: ask first.
    pub(crate) fn confirm_discard(
        &mut self,
        tracked: Vec<String>,
        untracked: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n = tracked.len() + untracked.len();
        if n == 0 {
            return;
        }
        let me = cx.entity();
        let what = if n == 1 {
            tracked
                .first()
                .or(untracked.first())
                .cloned()
                .unwrap_or_default()
        } else {
            t!("git.n_files", n = n.to_string()).into_owned()
        };
        let del = untracked.len();
        window.open_pop_dialog(cx, move |dialog, _, cx| {
            let t = crate::shell::theme::tokens(cx);
            let (me2, tr, un) = (me.clone(), tracked.clone(), untracked.clone());
            let body = v_flex()
                .gap(px(S5))
                .child(
                    div()
                        .text_size(px(TX_BASE))
                        .text_color(t.tx1)
                        .whitespace_normal()
                        .child(t!("git.discard_body", what = what.clone()).into_owned()),
                )
                .child(
                    div()
                        .text_size(px(TX_SM))
                        .text_color(t.tx3)
                        .whitespace_normal()
                        .child(if del > 0 {
                            t!("git.discard_note_untracked", n = del.to_string()).into_owned()
                        } else {
                            t!("git.discard_note").into_owned()
                        }),
                )
                .child(
                    h_flex()
                        .gap(px(S4))
                        .child(div().flex_1())
                        .child(
                            Button::new("git-discard-cancel")
                                .h(px(H_ROW))
                                .label(t!("common.cancel").to_string())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("git-discard-go")
                                .h(px(H_ROW))
                                .danger()
                                .label(t!("git.discard").to_string())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let (tr, un) = (tr.clone(), un.clone());
                                    me2.update(cx, |g, cx| g.discard(tr, un, cx));
                                }),
                        ),
                );
            dialog
                .title(t!("git.discard_title").to_string())
                .w(px(W_DLG_S))
                .child(body)
        });
    }

    pub(super) fn render_changes(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.rows.len();
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .px(px(S4))
            .child(
                uniform_list(
                    "git-changes",
                    n,
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range.map(|i| this.render_row(i, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full(),
            )
            .vertical_scrollbar(&self.scroll)
            .into_any_element()
    }
}
