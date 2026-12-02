use super::*;

impl GitPanel {
    // ---- branches -------------------------------------------------------------------------

    /// The branch switcher: a list with a filter box, and "create" for a name that is new.
    pub(crate) fn open_branches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.repo(cx) else {
            return;
        };
        let handle = self.rt.spawn_blocking(move || repo.branches());
        cx.spawn_in(window, async move |this, cx| {
            let res = handle
                .await
                .unwrap_or_else(|e| Err(GitError::Io(e.to_string())));
            let _ = this.update_in(cx, |this, window, cx| match res {
                Ok(list) => {
                    let me = cx.entity();
                    let picker = cx.new(|cx| BranchPicker::new(me, list, window, cx));
                    let first = std::cell::Cell::new(true);
                    window.open_pop_dialog(cx, move |dialog, window, cx| {
                        if first.replace(false) {
                            picker
                                .read(cx)
                                .filter
                                .read(cx)
                                .focus_handle(cx)
                                .focus(window, cx);
                        }
                        dialog
                            .title(t!("git.branches_title").to_string())
                            .w(px(W_DLG_S))
                            .child(picker.clone())
                    });
                }
                Err(e) => this.set_error(e, cx),
            });
        })
        .detach();
    }
}

// ---- branch picker --------------------------------------------------------------------

/// The body of the branch dialog.
struct BranchPicker {
    git: Entity<GitPanel>,
    all: Vec<locus_git::branch::BranchInfo>,
    filter: Entity<InputState>,
    _sub: Subscription,
}

impl BranchPicker {
    fn new(
        git: Entity<GitPanel>,
        all: Vec<locus_git::branch::BranchInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("git.branch_filter").to_string()));
        filter.read(cx).focus_handle(cx).focus(window, cx);
        let sub = cx.subscribe_in(
            &filter,
            window,
            |this, input, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    // Enter: the only match, else create the typed name.
                    let q = input.read(cx).value().trim().to_string();
                    let m = this.matches(&q);
                    if m.len() == 1 {
                        let b = m[0].clone();
                        this.pick(b.name, b.remote, window, cx);
                    } else if this.can_create(&q) {
                        this.create(q, window, cx);
                    }
                }
                _ => {}
            },
        );
        Self {
            git,
            all,
            filter,
            _sub: sub,
        }
    }

    fn matches(&self, q: &str) -> Vec<locus_git::branch::BranchInfo> {
        let q = q.to_lowercase();
        self.all
            .iter()
            .filter(|b| q.is_empty() || b.name.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }

    fn can_create(&self, q: &str) -> bool {
        locus_git::branch::valid_name(q) && !self.all.iter().any(|b| b.name == q)
    }

    fn pick(&mut self, name: String, remote: bool, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        self.git
            .update(cx, |g, cx| g.switch_branch(name, remote, cx));
    }

    fn create(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        self.git.update(cx, |g, cx| g.create_branch(name, cx));
    }
}

impl Render for BranchPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::shell::theme::tokens(cx);
        let q = self.filter.read(cx).value().trim().to_string();
        let list = self.matches(&q);
        let create = self.can_create(&q).then(|| q.clone());
        let mut col = v_flex().gap(px(S1));
        for (i, b) in list.into_iter().enumerate() {
            let (name, remote) = (b.name.clone(), b.remote);
            col = col.child(
                h_flex()
                    .id(("git-br", i))
                    .w_full()
                    .h(px(H_ROW))
                    .px(px(S4))
                    .gap(px(S4))
                    .items_center()
                    .rounded(px(R_MD))
                    .cursor_pointer()
                    .text_size(px(TX_BASE))
                    .text_color(t.tx)
                    .when(b.current, |d| d.bg(t.on))
                    .hover(|h| h.bg(t.hv))
                    .child(div().flex_none().w(px(14.)).when(b.current, |d| {
                        d.child(
                            crate::shell::icons::icon("check")
                                .size(px(NODE_ICON))
                                .text_color(t.acc_text),
                        )
                    }))
                    .child(div().flex_1().min_w_0().truncate().child(b.name.clone()))
                    .when(b.remote, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(TX_XS))
                                .text_color(t.tx3)
                                .child(t!("git.remote").into_owned()),
                        )
                    })
                    .when_some(b.upstream.clone().filter(|_| !b.remote), |d, u| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(TX_XS))
                                .text_color(t.tx3)
                                .child(u),
                        )
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick(name.clone(), remote, window, cx)
                    })),
            );
        }
        if let Some(name) = create {
            let label = t!("git.create_branch", name = name.clone()).into_owned();
            col = col.child(
                h_flex()
                    .id("git-br-create")
                    .w_full()
                    .h(px(H_ROW))
                    .px(px(S4))
                    .gap(px(S4))
                    .items_center()
                    .rounded(px(R_MD))
                    .cursor_pointer()
                    .text_size(px(TX_BASE))
                    .text_color(t.acc_text)
                    .hover(|h| h.bg(t.hv))
                    .child(
                        crate::shell::icons::icon("plus")
                            .size(px(NODE_ICON))
                            .flex_none(),
                    )
                    .child(div().min_w_0().truncate().child(label))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.create(name.clone(), window, cx)
                    })),
            );
        }
        v_flex().gap(px(S4)).child(Input::new(&self.filter)).child(
            div()
                .id("git-br-list")
                .max_h(px(300.))
                .overflow_y_scroll()
                .child(col),
        )
    }
}
