use super::*;

impl GitPanel {
    // ---- running commands ----------------------------------------------------

    pub(crate) fn set_error(&mut self, e: GitError, cx: &mut Context<Self>) {
        match e {
            GitError::NotInstalled(p) => self.missing = Some(p),
            GitError::Cancelled => {
                self.notice = Some(Notice {
                    text: t!("git.cancelled").into_owned(),
                    error: false,
                })
            }
            GitError::Timeout => {
                self.notice = Some(Notice {
                    text: t!("git.timeout").into_owned(),
                    error: true,
                })
            }
            e => {
                self.notice = Some(Notice {
                    text: e.to_string(),
                    error: true,
                })
            }
        }
        cx.notify();
    }

    /// Runs `job` off the UI thread. `label` shows the progress box with a Cancel button.
    /// On success `then` runs on the UI thread; on failure git's words go to the notice box.
    pub(super) fn run<T: Send + 'static>(
        &mut self,
        label: Option<String>,
        job: impl FnOnce(Repo, Cancel) -> R<T> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repo(cx) else {
            return;
        };
        let cancel = Cancel::new();
        if let Some(label) = label {
            self.busy = Some(Busy {
                label,
                cancel: cancel.clone(),
            });
            self.notice = None;
        }
        let tracked = self.busy.is_some();
        cx.notify();
        let handle = self.rt.spawn_blocking(move || job(repo, cancel));
        cx.spawn(async move |this, cx| {
            let res = handle
                .await
                .unwrap_or_else(|e| Err(GitError::Io(e.to_string())));
            let _ = this.update(cx, |this, cx| {
                if tracked {
                    this.busy = None;
                }
                match res {
                    Ok(v) => then(this, v, cx),
                    Err(e) => {
                        this.set_error(e, cx);
                        this.refresh(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn then_refresh(&mut self, cx: &mut Context<Self>) {
        self.refresh(cx);
    }

    pub(crate) fn stage(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.run(
            None,
            move |r, _| r.stage(&paths),
            |t, _, cx| t.then_refresh(cx),
            cx,
        );
    }

    pub(crate) fn unstage(&mut self, paths: Vec<String>, cx: &mut Context<Self>) {
        self.run(
            None,
            move |r, _| r.unstage(&paths),
            |t, _, cx| t.then_refresh(cx),
            cx,
        );
    }

    pub(crate) fn stage_all(&mut self, cx: &mut Context<Self>) {
        self.run(
            None,
            |r, _| r.stage_all(),
            |t, _, cx| t.then_refresh(cx),
            cx,
        );
    }

    pub(crate) fn unstage_all(&mut self, cx: &mut Context<Self>) {
        self.run(
            None,
            |r, _| r.unstage_all(),
            |t, _, cx| t.then_refresh(cx),
            cx,
        );
    }

    /// Discards after the user confirmed: `tracked` back to the index, `untracked` deleted.
    pub(crate) fn discard(
        &mut self,
        tracked: Vec<String>,
        untracked: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.run(
            None,
            move |r, _| {
                if !tracked.is_empty() {
                    r.discard(&tracked, Discard::Worktree)?;
                }
                if !untracked.is_empty() {
                    r.discard(&untracked, Discard::Untracked)?;
                }
                Ok(())
            },
            |t, _, cx| t.then_refresh(cx),
            cx,
        );
    }

    pub(crate) fn fetch(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.root.is_none() {
            return;
        }
        self.last_fetch = std::time::Instant::now();
        let label = (!quiet).then(|| t!("git.busy_fetch").into_owned());
        if quiet {
            self.run(None, |r, c| r.fetch(&c), |t, _, cx| t.then_refresh(cx), cx);
            return;
        }
        self.run(label, |r, c| r.fetch(&c), |t, out, cx| t.done(out, cx), cx);
    }

    pub(crate) fn pull(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.root.is_none() {
            return;
        }
        let mode = PullMode::parse(&crate::settings::get(cx).git_pull());
        self.run(
            Some(t!("git.busy_pull").into_owned()),
            move |r, c| r.pull(mode, &c),
            |t, out, cx| t.done(out, cx),
            cx,
        );
    }

    pub(crate) fn push(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() || self.root.is_none() {
            return;
        }
        let (branch, up) = self
            .status
            .as_ref()
            .map(|s| (s.branch.head.clone(), s.branch.upstream.is_some()))
            .unwrap_or((None, true));
        self.run(
            Some(t!("git.busy_push").into_owned()),
            move |r, c| r.push(branch.as_deref(), up, &c),
            |t, out, cx| t.done(out, cx),
            cx,
        );
    }

    /// A finished network command: show what git said, refresh.
    fn done(&mut self, out: String, cx: &mut Context<Self>) {
        let out = out.trim().to_string();
        self.notice = (!out.is_empty()).then_some(Notice {
            text: out,
            error: false,
        });
        self.refresh(cx);
        if self.view == View::History {
            self.load_commits(true, cx);
        }
    }

    pub(crate) fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(b) = &self.busy {
            b.cancel.cancel();
        }
        cx.notify();
    }

    pub(crate) fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.notice = None;
        cx.notify();
    }

    pub(crate) fn init_repo(&mut self, gitignore: bool, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let git = self.git(cx);
        let handle = self
            .rt
            .spawn_blocking(move || Repo::init(&git, std::path::Path::new(&folder), gitignore));
        cx.spawn(async move |this, cx| {
            let res = handle
                .await
                .unwrap_or_else(|e| Err(GitError::Io(e.to_string())));
            let _ = this.update(cx, |this, cx| match res {
                Ok(_) => this.refresh(cx),
                Err(e) => this.set_error(e, cx),
            });
        })
        .detach();
    }

    // ---- committing ------------------------------------------------------------

    /// Ctrl+Enter / the Commit button: scan for credentials, then commit.
    pub(crate) fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_commit(cx) {
            return;
        }
        let message = self.msg.read(cx).value().to_string();
        let amend = self.amend;
        // Like VS Code: with nothing staged, commit what is tracked and changed.
        let all = self.staged_count() == 0 && self.tracked_unstaged_count() > 0;
        let scan = crate::settings::get(cx).git_secret_scan() && !(amend && message.is_empty());
        let paths: Vec<String> = self
            .status
            .as_ref()
            .map(|s| {
                s.entries
                    .iter()
                    .filter(|e| {
                        if all {
                            !e.is_untracked()
                        } else {
                            e.is_staged()
                        }
                    })
                    .map(|e| e.path.clone())
                    .collect()
            })
            .unwrap_or_default();
        let Some(repo) = self.repo(cx) else {
            return;
        };
        self.busy = Some(Busy {
            label: t!("git.busy_commit").into_owned(),
            cancel: Cancel::new(),
        });
        self.notice = None;
        cx.notify();
        let cancel = self.busy.as_ref().map(|b| b.cancel.clone()).unwrap();
        let repo2 = repo.clone();
        let scan_job = self.rt.spawn_blocking(move || -> R<Vec<secrets::Finding>> {
            if !scan {
                return Ok(vec![]);
            }
            let diffs = if all {
                repo2.diff_unstaged_all()?
            } else {
                repo2.diff_staged()?
            };
            Ok(secrets::scan(&paths, &diffs))
        });
        cx.spawn_in(window, async move |this, cx| {
            let found = scan_job
                .await
                .unwrap_or_else(|e| Err(GitError::Io(e.to_string())));
            let _ = this.update_in(cx, |this, window, cx| match found {
                Err(e) => {
                    this.busy = None;
                    this.set_error(e, cx);
                }
                Ok(f) if f.is_empty() => {
                    this.do_commit(repo, message, amend, all, cancel, window, cx)
                }
                Ok(f) => {
                    this.busy = None;
                    cx.notify();
                    this.secret_dialog(f, repo, message, amend, all, window, cx);
                }
            });
        })
        .detach();
    }

    fn do_commit(
        &mut self,
        repo: Repo,
        message: String,
        amend: bool,
        all: bool,
        cancel: Cancel,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_none() {
            self.busy = Some(Busy {
                label: t!("git.busy_commit").into_owned(),
                cancel: cancel.clone(),
            });
        }
        let handle = self
            .rt
            .spawn_blocking(move || repo.commit(&message, amend, all, &cancel));
        cx.spawn_in(window, async move |this, cx| {
            let res = handle
                .await
                .unwrap_or_else(|e| Err(GitError::Io(e.to_string())));
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                match res {
                    Ok(out) => {
                        this.msg.update(cx, |m, cx| m.set_value("", window, cx));
                        this.amend = false;
                        let first = out.lines().next().unwrap_or("").to_string();
                        this.notice = (!first.is_empty()).then_some(Notice {
                            text: first,
                            error: false,
                        });
                        this.commits.clear();
                        this.commits_end = false;
                    }
                    Err(e) => this.set_error(e, cx),
                }
                this.refresh(cx);
                if this.view == View::History {
                    this.load_commits(true, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Warns about credentials in what is about to be committed.
    #[allow(clippy::too_many_arguments)]
    fn secret_dialog(
        &mut self,
        found: Vec<secrets::Finding>,
        repo: Repo,
        message: String,
        amend: bool,
        all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity();
        window.open_pop_dialog(cx, move |dialog, _, cx| {
            use crate::shell::scale::*;
            let t = crate::shell::theme::tokens(cx);
            let mono = cx.theme().mono_font_family.clone();
            let mut list = v_flex().gap(px(S3));
            for f in found.iter().take(12) {
                let place = if f.line == 0 {
                    f.path.clone()
                } else {
                    format!("{}:{}", f.path, f.line)
                };
                let what = match f.kind {
                    secrets::Kind::UrlPassword => t!("git.secret_url"),
                    secrets::Kind::Password => t!("git.secret_password"),
                    secrets::Kind::PrivateKey => t!("git.secret_key"),
                    secrets::Kind::EnvFile => t!("git.secret_env"),
                    secrets::Kind::CloudKey => t!("git.secret_cloud"),
                };
                list = list.child(
                    v_flex()
                        .gap(px(S1))
                        .child(
                            h_flex()
                                .gap(px(S4))
                                .child(
                                    div()
                                        .font_family(mono.clone())
                                        .text_size(px(TX_SM))
                                        .text_color(t.tx1)
                                        .child(place),
                                )
                                .child(
                                    div()
                                        .text_size(px(TX_SM))
                                        .text_color(t.yel_text)
                                        .child(what.into_owned()),
                                ),
                        )
                        .when(!f.excerpt.is_empty(), |d| {
                            d.child(
                                div()
                                    .font_family(mono.clone())
                                    .text_size(px(TX_XS))
                                    .text_color(t.tx3)
                                    .truncate()
                                    .child(f.excerpt.clone()),
                            )
                        }),
                );
            }
            if found.len() > 12 {
                list =
                    list.child(div().text_size(px(TX_SM)).text_color(t.tx3).child(
                        t!("git.secret_more", n = (found.len() - 12).to_string()).into_owned(),
                    ));
            }
            let (me2, repo2, msg2) = (me.clone(), repo.clone(), message.clone());
            let body = v_flex()
                .gap(px(S5))
                .child(
                    div()
                        .text_size(px(TX_BASE))
                        .text_color(t.tx2)
                        .child(t!("git.secret_note").into_owned()),
                )
                .child(list)
                .child(
                    h_flex()
                        .gap(px(S4))
                        .child(div().flex_1())
                        .child(
                            Button::new("git-secret-cancel")
                                .h(px(H_ROW))
                                .label(t!("common.cancel").to_string())
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("git-secret-go")
                                .h(px(H_ROW))
                                .primary()
                                .label(t!("git.commit_anyway").to_string())
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let (repo, msg) = (repo2.clone(), msg2.clone());
                                    me2.update(cx, |this, cx| {
                                        this.do_commit(
                                            repo,
                                            msg,
                                            amend,
                                            all,
                                            Cancel::new(),
                                            window,
                                            cx,
                                        )
                                    });
                                }),
                        ),
                );
            dialog
                .title(t!("git.secret_title").to_string())
                .w(px(W_DLG_M))
                .child(body)
        });
    }

    // ---- branches ----------------------------------------------------------------

    pub(crate) fn switch_branch(&mut self, name: String, remote: bool, cx: &mut Context<Self>) {
        self.run(
            Some(t!("git.busy_switch", name = name.clone()).into_owned()),
            move |r, _| r.switch(&name, remote),
            |t, _, cx| {
                t.commits.clear();
                t.commits_end = false;
                t.refresh(cx);
                if t.view == View::History {
                    t.load_commits(true, cx);
                }
            },
            cx,
        );
    }

    pub(crate) fn create_branch(&mut self, name: String, cx: &mut Context<Self>) {
        self.run(
            Some(t!("git.busy_switch", name = name.clone()).into_owned()),
            move |r, _| r.create_branch(&name),
            |t, _, cx| t.then_refresh(cx),
            cx,
        );
    }
}
