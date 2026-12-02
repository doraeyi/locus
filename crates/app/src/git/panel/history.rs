use super::*;
use std::ops::Range;

impl GitPanel {
    // ---- history ------------------------------------------------------------------------

    fn render_commit(&mut self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let Some(c) = self.commits.get(ix) else {
            // The row after the last commit: "Load more" while there are more.
            return h_flex()
                .id("git-more")
                .h(px(COMMIT_H))
                .px(px(S5))
                .items_center()
                .text_size(px(TX_SM))
                .text_color(t.tx3)
                .child(if self.commits_end {
                    String::new()
                } else {
                    t!("git.loading").into_owned()
                })
                .into_any_element();
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let age = age_text(locus_git::log::age(now, c.time));
        let on = self.sel_commit == Some(ix);
        let (subject, short, author) = (c.subject.clone(), c.short.clone(), c.author.clone());
        let (hash, root) = (c.hash.clone(), self.root_string().unwrap_or_default());
        let mono = cx.theme().mono_font_family.clone();
        v_flex()
            .id(("git-commit", ix))
            .w_full()
            .h(px(COMMIT_H))
            .px(px(S4))
            .justify_center()
            .gap(px(S1))
            .rounded(px(R_MD))
            .cursor_pointer()
            .when(on, |d| d.bg(t.on))
            .when(!on, |d| d.hover(|h| h.bg(t.hv)))
            .child(
                div()
                    .truncate()
                    .text_size(px(TX_BASE))
                    .text_color(t.tx)
                    .child(if subject.is_empty() {
                        t!("git.no_subject").into_owned()
                    } else {
                        subject
                    }),
            )
            .child(
                h_flex()
                    .gap(px(S3))
                    .min_w_0()
                    .text_size(px(TX_XS))
                    .text_color(t.tx3)
                    .child(
                        div()
                            .flex_none()
                            .font_family(mono)
                            .text_color(t.acc_text)
                            .child(short.clone()),
                    )
                    .child(div().min_w_0().truncate().child(author))
                    .child(div().flex_none().child(age)),
            )
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                this.select_commit(ix, cx);
                if e.click_count() >= 2 {
                    cx.emit(GitEvent::OpenDiff(DiffSpec {
                        root: root.clone(),
                        path: String::new(),
                        what: DiffWhat::Commit {
                            hash: hash.clone(),
                            short: short.clone(),
                        },
                    }));
                }
            }))
            .into_any_element()
    }

    /// The files of the selected commit, under the list.
    fn render_commit_files(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = crate::shell::theme::tokens(cx);
        let c = self.commits.get(self.sel_commit?)?;
        let root = self.root_string().unwrap_or_default();
        let (hash, short) = (c.hash.clone(), c.short.clone());
        let whole = DiffSpec {
            root: root.clone(),
            path: String::new(),
            what: DiffWhat::Commit {
                hash: hash.clone(),
                short: short.clone(),
            },
        };
        let mut list = v_flex().gap(px(S1)).px(px(S4)).pb(px(S4));
        for (i, f) in self.sel_files.iter().enumerate() {
            let (dir, name) = locus_git::root::split_name(&f.path);
            let spec = DiffSpec {
                root: root.clone(),
                path: f.path.clone(),
                what: DiffWhat::Commit {
                    hash: hash.clone(),
                    short: short.clone(),
                },
            };
            list = list.child(
                h_flex()
                    .id(("git-cfile", i))
                    .w_full()
                    .h(px(ROW_H))
                    .px(px(S2))
                    .gap(px(S2))
                    .items_center()
                    .rounded(px(R_MD))
                    .cursor_pointer()
                    .text_size(px(TX_BASE))
                    .hover(|h| h.bg(t.hv))
                    .child(
                        div()
                            .flex_none()
                            .w(px(16.))
                            .text_center()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(TX_XS))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(letter_color(f.letter, t))
                            .child(f.letter.to_string()),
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
                                    .child(name.to_string()),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(TX_XS))
                                    .text_color(t.tx3)
                                    .child(dir.to_string()),
                            ),
                    )
                    .on_click(
                        cx.listener(move |_, _, _, cx| cx.emit(GitEvent::OpenDiff(spec.clone()))),
                    ),
            );
        }
        Some(
            v_flex()
                .flex_none()
                .max_h(relative(0.45))
                .border_t_1()
                .border_color(t.ln)
                .child(
                    h_flex()
                        .flex_none()
                        .h(px(H_COMPACT))
                        .pl(px(S5))
                        .pr(px(S4))
                        .items_center()
                        .text_size(px(TX_XS))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.tx3)
                        .child(
                            div().flex_1().child(
                                t!("git.commit_files", n = self.sel_files.len().to_string())
                                    .to_uppercase(),
                            ),
                        )
                        .child(
                            Button::new("git-open-commit")
                                .ghost()
                                .xsmall()
                                .label(t!("git.open_diff").to_string())
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(GitEvent::OpenDiff(whole.clone()))
                                })),
                        ),
                )
                .child(
                    div()
                        .id("git-cfiles-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(list),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_history(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let n = self.commits.len() + usize::from(!self.commits_end || self.commits.is_empty());
        let banner = self.file_history.clone().map(|p| {
            h_flex()
                .flex_none()
                .mx(px(S5))
                .mb(px(S3))
                .h(px(H_COMPACT))
                .px(px(S4))
                .gap(px(S3))
                .items_center()
                .rounded(px(R_SM))
                .bg(t.hv)
                .text_size(px(TX_SM))
                .text_color(t.tx2)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(t!("git.history_of", file = p).into_owned()),
                )
                .child(
                    ib(
                        "git-file-history-x",
                        crate::shell::icons::icon("x"),
                        H_BADGE,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.file_history = None;
                        this.load_commits(true, cx);
                    })),
                )
        });
        let list: AnyElement = if self.commits.is_empty() && self.commits_end {
            div()
                .px(px(S6))
                .py(px(S5))
                .text_size(px(TX_BASE))
                .text_color(t.tx3)
                .child(t!("git.no_commits").into_owned())
                .into_any_element()
        } else {
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .px(px(S4))
                .child(
                    uniform_list(
                        "git-history",
                        n,
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            if range.end + 8 >= this.commits.len() && !this.commits_end {
                                this.more_commits(cx);
                            }
                            range.map(|i| this.render_commit(i, cx)).collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.hist_scroll)
                    .size_full(),
                )
                .vertical_scrollbar(&self.hist_scroll)
                .into_any_element()
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .children(banner)
            .child(list)
            .children(self.render_commit_files(cx))
            .into_any_element()
    }
}

fn age_text(a: locus_git::log::Age) -> String {
    use locus_git::log::Age::*;
    match a {
        Now => t!("git.age_now").into_owned(),
        Minutes(n) => t!("git.age_min", n = n.to_string()).into_owned(),
        Hours(n) => t!("git.age_hour", n = n.to_string()).into_owned(),
        Days(n) => t!("git.age_day", n = n.to_string()).into_owned(),
        Months(n) => t!("git.age_month", n = n.to_string()).into_owned(),
        Years(n) => t!("git.age_year", n = n.to_string()).into_owned(),
    }
}
