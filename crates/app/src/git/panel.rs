//! The Git panel's views: the four states (no folder, git missing, no repository, ready),
//! the changes list, the history list and the dialogs of the panel.
use super::*;
use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg_fill};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::checkbox::Checkbox;
use locus_git::status::Entry;
use std::rc::Rc;

/// Row height of the lists: the same as the schema tree.
const ROW_H: f32 = 24.0;
/// A commit: subject on one line, hash · author · age on the next.
const COMMIT_H: f32 = 40.0;
/// Row icon size and the button box whose icon (0.75 x) is that size.
const NODE_ICON: f32 = 14.0;
const ACTION_BTN: f32 = NODE_ICON / 0.75;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Conflicts,
    Staged,
    Changes,
}

#[derive(Clone)]
pub(crate) enum Row {
    Group {
        group: Group,
        n: usize,
    },
    File {
        path: String,
        letter: char,
        group: Group,
        untracked: bool,
    },
    Empty,
}

impl GitPanel {
    /// Rebuilds the flat list the changes view draws.
    pub(crate) fn rebuild_rows(&mut self) {
        let mut rows = Vec::new();
        if let Some(st) = &self.status {
            let file = |e: &Entry, group: Group| Row::File {
                path: e.path.clone(),
                letter: match group {
                    Group::Staged => e.index.letter(),
                    Group::Changes if e.is_untracked() => 'U',
                    Group::Changes => e.worktree.letter(),
                    Group::Conflicts => 'C',
                },
                group,
                untracked: e.is_untracked(),
            };
            let conflicts: Vec<_> = st.conflicts().collect();
            if !conflicts.is_empty() {
                rows.push(Row::Group {
                    group: Group::Conflicts,
                    n: conflicts.len(),
                });
                rows.extend(conflicts.iter().map(|e| file(e, Group::Conflicts)));
            }
            let staged: Vec<_> = st.staged().collect();
            if !staged.is_empty() {
                rows.push(Row::Group {
                    group: Group::Staged,
                    n: staged.len(),
                });
                rows.extend(staged.iter().map(|e| file(e, Group::Staged)));
            }
            let un: Vec<_> = st.unstaged().collect();
            if !un.is_empty() {
                rows.push(Row::Group {
                    group: Group::Changes,
                    n: un.len(),
                });
                rows.extend(un.iter().map(|e| file(e, Group::Changes)));
            }
            if rows.is_empty() {
                rows.push(Row::Empty);
            }
        }
        self.rows = rows;
    }

    // ---- header ------------------------------------------------------------------

    /// Fetch, Pull, Push and Refresh for the panel header (same buttons as the schema panel's).
    pub(crate) fn header_actions(&self, me: &Entity<Self>, cx: &App) -> Vec<AnyElement> {
        if self.phase() != Phase::Ready {
            return Vec::new();
        }
        let t = crate::shell::theme::tokens(cx);
        let idle = self.busy.is_none();
        let btn = |id: &'static str,
                   icon: &'static str,
                   tip_key: &'static str,
                   on: Rc<dyn Fn(&mut Self, &mut Context<Self>)>| {
            let me = me.clone();
            let mut b = ib(id, crate::shell::icons::icon(icon), H_COMPACT, false, cx)
                .tooltip(tip(t!(tip_key).into_owned()));
            if !idle && id != "git-refresh" {
                b = b.opacity(0.4).cursor_default();
            }
            b.on_click(move |_, _, cx| {
                let on = on.clone();
                me.update(cx, |g, cx| {
                    if g.busy.is_none() || id == "git-refresh" {
                        on(g, cx)
                    }
                })
            })
            .into_any_element()
        };
        let _ = t;
        vec![
            btn(
                "git-fetch",
                "cloud-download",
                "git.fetch",
                Rc::new(|g, cx| g.fetch(false, cx)),
            ),
            btn("git-pull", "pull", "git.pull", Rc::new(|g, cx| g.pull(cx))),
            btn("git-push", "push", "git.push", Rc::new(|g, cx| g.push(cx))),
            btn(
                "git-refresh",
                "refresh",
                "git.refresh",
                Rc::new(|g, cx| g.refresh(cx)),
            ),
        ]
    }

    // ---- states ------------------------------------------------------------------

    fn centred(&self, cx: &App, icon: &'static str, title: String, body: String) -> Div {
        let t = crate::shell::theme::tokens(cx);
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(S4))
            .px(px(S6))
            .child(
                crate::shell::icons::icon(icon)
                    .size(px(24.))
                    .text_color(t.tx4),
            )
            .child(
                div()
                    .text_size(px(TX_BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.tx1)
                    .text_center()
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(TX_SM))
                    .text_color(t.tx3)
                    .text_center()
                    .whitespace_normal()
                    .child(body),
            )
    }

    fn render_no_folder(&self, cx: &mut Context<Self>) -> AnyElement {
        self.centred(
            cx,
            "folder",
            t!("git.no_folder").into_owned(),
            t!("git.no_folder_note").into_owned(),
        )
        .child(
            Button::new("git-bind")
                .primary()
                .h(px(H_CONTROL))
                .label(t!("git.bind_folder").to_string())
                .on_click(cx.listener(|_, _, _, cx| cx.emit(GitEvent::BindFolder))),
        )
        .into_any_element()
    }

    fn render_missing(&self, cx: &mut Context<Self>) -> AnyElement {
        let program = self.missing_program();
        self.centred(
            cx,
            "warn",
            t!("git.missing").into_owned(),
            t!("git.missing_note", program = program).into_owned(),
        )
        .child(
            h_flex()
                .gap(px(S4))
                .child(
                    Button::new("git-install")
                        .primary()
                        .h(px(H_CONTROL))
                        .label(t!("git.install").to_string())
                        .on_click(|_, _, cx| cx.open_url(locus_git::exec::INSTALL_URL)),
                )
                .child(
                    Button::new("git-retry")
                        .h(px(H_CONTROL))
                        .label(t!("git.retry").to_string())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.missing = None;
                            this.refresh(cx);
                        })),
                ),
        )
        .into_any_element()
    }

    fn render_no_repo(&self, cx: &mut Context<Self>) -> AnyElement {
        let gi = self.init_gitignore;
        self.centred(
            cx,
            "git-branch",
            t!("git.no_repo").into_owned(),
            t!("git.no_repo_note").into_owned(),
        )
        .child(
            Checkbox::new("git-init-ignore")
                .label(t!("git.init_ignore").to_string())
                .checked(gi)
                .on_click(cx.listener(|this, c: &bool, _, cx| {
                    this.init_gitignore = *c;
                    cx.notify();
                })),
        )
        .child(
            Button::new("git-init")
                .primary()
                .h(px(H_CONTROL))
                .label(t!("git.init").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    let gi = this.init_gitignore;
                    this.init_repo(gi, cx)
                })),
        )
        .into_any_element()
    }

    // ---- the ready view --------------------------------------------------------------

    fn render_branch_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let st = self.status.as_ref();
        let name = self
            .branch()
            .map(str::to_string)
            .unwrap_or_else(|| t!("git.detached").into_owned());
        let (ahead, behind, upstream) = st
            .map(|s| (s.branch.ahead, s.branch.behind, s.branch.upstream.is_some()))
            .unwrap_or((0, 0, false));
        let mono = cx.theme().mono_font_family.clone();
        h_flex()
            .flex_none()
            .h(px(H_COMPACT))
            .px(px(S5))
            .gap(px(S3))
            .items_center()
            .child(
                h_flex()
                    .id("git-branch")
                    .flex_1()
                    .min_w_0()
                    .h(px(H_COMPACT))
                    .px(px(S3))
                    .gap(px(S3))
                    .items_center()
                    .rounded(px(R_SM))
                    .cursor_pointer()
                    .text_size(px(TX_BASE))
                    .text_color(t.tx1)
                    .hover(|h| h.bg(t.hv))
                    .tooltip(tip(t!("git.branches_tip").into_owned()))
                    .child(
                        crate::shell::icons::icon("git-branch")
                            .size(px(NODE_ICON))
                            .flex_none()
                            .text_color(t.tx3),
                    )
                    .child(div().min_w_0().truncate().child(name))
                    .child(
                        crate::shell::icons::icon("chevron-down")
                            .size(px(12.))
                            .flex_none()
                            .text_color(t.tx3),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.open_branches(window, cx))),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(S3))
                    .font_family(mono)
                    .text_size(px(TX_XS))
                    .text_color(t.tx3)
                    .when(upstream, |d| {
                        d.child(format!("↑{ahead}")).child(format!("↓{behind}"))
                    })
                    .when(!upstream && st.is_some(), |d| {
                        d.child(
                            div()
                                .font_family(cx.theme().font_family.clone())
                                .child(t!("git.no_upstream").into_owned()),
                        )
                    }),
            )
            .into_any_element()
    }

    /// Progress of a running command, or what git last said.
    fn render_notice(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = crate::shell::theme::tokens(cx);
        if let Some(b) = &self.busy {
            return Some(
                h_flex()
                    .flex_none()
                    .mx(px(S5))
                    .mb(px(S3))
                    .h(px(H_COMPACT))
                    .px(px(S4))
                    .gap(px(S4))
                    .items_center()
                    .rounded(px(R_SM))
                    .bg(t.hv)
                    .text_size(px(TX_SM))
                    .text_color(t.tx2)
                    .child(crate::shell::style::spinner(t.tx3))
                    .child(div().flex_1().min_w_0().truncate().child(b.label.clone()))
                    .child(
                        div()
                            .id("git-cancel")
                            .flex_none()
                            .px(px(S3))
                            .h(px(H_BADGE))
                            .flex()
                            .items_center()
                            .rounded(px(R_XS))
                            .cursor_pointer()
                            .text_color(t.tx1)
                            .hover(|h| h.bg(t.on))
                            .child(t!("common.cancel").into_owned())
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                    .into_any_element(),
            );
        }
        let n = self.notice.as_ref()?;
        let col = if n.error { t.red_text } else { t.tx2 };
        Some(
            h_flex()
                .flex_none()
                .mx(px(S5))
                .mb(px(S3))
                .p(px(S4))
                .gap(px(S3))
                .items_start()
                .rounded(px(R_SM))
                .bg(t.hv)
                .border_1()
                .border_color(if n.error { t.red.opacity(0.4) } else { t.ln })
                .child(
                    div()
                        .id("git-notice-text")
                        .flex_1()
                        .min_w_0()
                        .max_h(px(120.))
                        .overflow_y_scroll()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(TX_MONO))
                        .text_color(col)
                        .whitespace_normal()
                        .child(n.text.clone()),
                )
                .child(
                    ib(
                        "git-notice-x",
                        crate::shell::icons::icon("x"),
                        H_BADGE,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.dismiss_notice(cx))),
                )
                .into_any_element(),
        )
    }

    fn render_commit_box(&self, cx: &mut Context<Self>) -> AnyElement {
        let can = self.can_commit(cx);
        let staged = self.staged_count();
        let label = if self.amend {
            t!("git.amend_btn")
        } else if staged == 0 && self.tracked_unstaged_count() > 0 {
            t!("git.commit_all")
        } else {
            t!("git.commit")
        }
        .into_owned();
        v_flex()
            .flex_none()
            .px(px(S5))
            .pb(px(S4))
            .gap(px(S4))
            .child(
                div()
                    .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                        let k = &ev.keystroke;
                        if k.key == "enter" && k.modifiers.control && !k.modifiers.shift {
                            cx.stop_propagation();
                            this.commit(window, cx);
                        }
                    }))
                    .child(gpui_kit::component::input::Textarea::new(&self.msg).h(px(72.))),
            )
            .child(
                h_flex()
                    .gap(px(S4))
                    .items_center()
                    .child(
                        Checkbox::new("git-amend")
                            .label(t!("git.amend").to_string())
                            .checked(self.amend)
                            .on_click(cx.listener(|this, c: &bool, _, cx| {
                                this.amend = *c;
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("git-commit")
                            .primary()
                            .h(px(H_CONTROL))
                            .label(label)
                            .disabled(!can)
                            .tooltip(t!("git.commit_tip").to_string())
                            .on_click(cx.listener(|this, _, window, cx| this.commit(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> AnyElement {
        let n = self.status.as_ref().map_or(0, |s| s.change_count());
        let view = self.view;
        let me = cx.entity();
        let (m1, m2) = (me.clone(), me.clone());
        let items = vec![
            SegItem::new(
                "git-seg-changes",
                if n > 0 {
                    format!("{} {n}", t!("git.changes"))
                } else {
                    t!("git.changes").into_owned()
                },
                view == View::Changes,
                Rc::new(move |_, _, cx| m1.update(cx, |g, cx| g.set_view(View::Changes, cx))),
            ),
            SegItem::new(
                "git-seg-history",
                t!("git.history").into_owned(),
                view == View::History,
                Rc::new(move |_, _, cx| m2.update(cx, |g, cx| g.set_view(View::History, cx))),
            ),
        ];
        h_flex()
            .flex_none()
            .px(px(S5))
            .pb(px(S4))
            .gap(px(S4))
            .items_center()
            .child(div().flex_1().child(seg_fill(items, cx)))
            .when(view == View::History, |d| {
                d.child(
                    ib(
                        "git-file-history",
                        crate::shell::icons::icon("script"),
                        H_COMPACT,
                        self.file_history.is_some(),
                        cx,
                    )
                    .tooltip(tip(t!("git.file_history_tip").into_owned()))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(GitEvent::FileHistory))),
                )
            })
            .into_any_element()
    }
}

/// The colour of a status letter, in the panel, on tabs and in the commit's file list.
pub(crate) fn letter_color(letter: char, t: &crate::shell::theme::Tokens) -> Hsla {
    match letter {
        'A' | 'U' => t.grn_text,
        'D' | 'C' => t.red_text,
        'R' => t.acc_text,
        _ => t.yel_text,
    }
}

impl Render for GitPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_msg {
            self.focus_msg = false;
            let h = self.msg.read(cx).focus_handle(cx);
            cx.defer_in(window, move |_, window, cx| h.focus(window, cx));
        }
        let body = match self.phase() {
            Phase::NoFolder => self.render_no_folder(cx),
            Phase::GitMissing => self.render_missing(cx),
            Phase::NoRepo => self.render_no_repo(cx),
            Phase::Ready => v_flex()
                .size_full()
                .child(self.render_branch_bar(cx))
                .children(self.render_notice(cx))
                .child(self.render_commit_box(cx))
                .child(self.render_tabs(cx))
                .child(match self.view {
                    View::Changes => self.render_changes(cx),
                    View::History => self.render_history(cx),
                })
                .into_any_element(),
        };
        div()
            .id("git-panel")
            .track_focus(&self.focus)
            .size_full()
            .child(body)
    }
}

mod branches;
mod changes;
mod history;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::ui_tests::{in_window, open, runtime};
    use gpui_kit::TestAppContext;
    use gpui_kit::test::TestWindowExt as _;
    // `super::*` brings GPUI's `test` macro; plain `#[test]` must stay Rust's.
    #[allow(unused_imports)]
    use std::prelude::v1::test;

    /// The panel's Changes / History switcher at the panel's default width.
    struct Tabs(Entity<GitPanel>);

    impl Render for Tabs {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tabs = self.0.update(cx, |g, cx| g.render_tabs(cx));
            div().w(px(crate::shell::scale::W_RIGHT_PANEL)).child(tabs)
        }
    }

    #[gpui_kit::test]
    fn changes_and_history_split_the_panel_and_switch_the_view(cx: &mut TestAppContext) {
        let (h, tabs) = open(cx, 600., 300., |window, cx| {
            let g = cx.new(|cx| GitPanel::new(runtime(), window, cx));
            cx.new(|_| Tabs(g))
        });
        let git = cx.update(|cx| tabs.read(cx).0.clone());
        let view = |cx: &mut TestAppContext| cx.update(|cx| git.read(cx).view);
        in_window(cx, h, |w, cx| {
            let a = w.find("git-seg-changes").bounds();
            let b = w.find("git-seg-history").bounds();
            // Equal halves of the row whatever the labels ("Changes 12" / "History").
            assert!(
                (f32::from(a.size.width) - f32::from(b.size.width)).abs() <= 1.0,
                "{a:?} vs {b:?}"
            );
            // They fill the 264 px panel less its 12 px side padding, the track's
            // 2 px padding and the 2 px gap between them.
            let both = f32::from(a.size.width + b.size.width);
            assert!((both - (264. - 24. - 4. - 2.)).abs() <= 1.0, "{both}");
            assert_eq!(w.find("git-seg-changes").selected(), Some(true));
            w.click("git-seg-history", cx);
        });
        assert!(view(cx) == View::History);
        in_window(cx, h, |w, cx| {
            assert_eq!(w.find("git-seg-history").selected(), Some(true));
            // Picking the open view again keeps it.
            w.click("git-seg-history", cx);
        });
        assert!(view(cx) == View::History);
        in_window(cx, h, |w, cx| w.click("git-seg-changes", cx));
        assert!(view(cx) == View::Changes);
    }
}
