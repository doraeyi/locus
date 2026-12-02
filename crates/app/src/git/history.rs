use super::*;

impl GitPanel {
    // ---- history -----------------------------------------------------------------

    pub(crate) fn set_view(&mut self, v: View, cx: &mut Context<Self>) {
        self.view = v;
        if v == View::History && self.commits.is_empty() && !self.commits_end {
            self.load_commits(true, cx);
        }
        cx.notify();
    }

    /// History of one file (`None` = of the repository).
    pub(crate) fn set_file_history(&mut self, rel: Option<String>, cx: &mut Context<Self>) {
        self.file_history = rel;
        self.view = View::History;
        self.load_commits(true, cx);
    }

    /// Loads the first page (`restart`) or the next one.
    pub(crate) fn load_commits(&mut self, restart: bool, cx: &mut Context<Self>) {
        if self.commits_loading && !restart {
            return;
        }
        if restart {
            self.commits.clear();
            self.commits_end = false;
            self.sel_commit = None;
            self.sel_files.clear();
        } else if self.commits_end {
            return;
        }
        let skip = self.commits.len();
        let file = self.file_history.clone();
        self.commits_loading = true;
        self.run(
            None,
            move |r, _| r.log(skip, PAGE, file.as_deref()),
            move |t, page, cx| {
                t.commits_loading = false;
                t.commits_end = page.len() < PAGE;
                t.commits.extend(page);
                cx.notify();
            },
            cx,
        );
    }

    pub(crate) fn select_commit(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(c) = self.commits.get(ix) else {
            return;
        };
        self.sel_commit = Some(ix);
        self.sel_files.clear();
        let hash = c.hash.clone();
        let want = ix;
        self.run(
            None,
            move |r, _| r.commit_files(&hash),
            move |t, files, cx| {
                if t.sel_commit == Some(want) {
                    t.sel_files = files;
                    cx.notify();
                }
            },
            cx,
        );
        cx.notify();
    }

    /// The loader the list calls when it nears its end.
    pub(crate) fn more_commits(&mut self, cx: &mut Context<Self>) {
        self.load_commits(false, cx);
    }

    pub(crate) fn root_string(&self) -> Option<String> {
        self.root.as_ref().map(|r| r.to_string_lossy().into_owned())
    }
}
