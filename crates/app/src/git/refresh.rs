use super::*;
use locus_git::status::tab_letter;
use std::time::Duration;

impl GitPanel {
    // ---- folder and refresh --------------------------------------------------

    /// The Space changed or its folder was (un)bound.
    pub(crate) fn set_folder(&mut self, folder: Option<String>, cx: &mut Context<Self>) {
        if self.folder == folder {
            return;
        }
        self.folder = folder;
        self.reset_repo_state();
        self.refresh(cx);
    }

    fn reset_repo_state(&mut self) {
        self.root = None;
        self.status = None;
        self.rows.clear();
        self.letters.clear();
        self.commits.clear();
        self.commits_end = false;
        self.sel_commit = None;
        self.sel_files.clear();
        self.file_history = None;
        self.notice = None;
        self.watch = None;
        self.rev += 1;
    }

    /// Reads the status in the background. Calls that arrive meanwhile become one more run.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.refreshing {
            self.again = true;
            return;
        }
        let Some(folder) = self.folder.clone() else {
            self.finish_refresh(None, Ok(None), cx);
            return;
        };
        let path = crate::settings::get(cx).git_path();
        if path != self.cfg_path {
            self.cfg_path = path;
            self.missing = None;
        }
        self.refreshing = true;
        let git = self.git(cx);
        let job = self
            .rt
            .spawn_blocking(move || -> (Option<PathBuf>, R<Option<Status>>) {
                let dir = PathBuf::from(&folder);
                let root = root::find_root(&dir);
                match &root {
                    Some(r) => {
                        let st = Repo::new(git, r.clone()).status().map(Some);
                        (root, st)
                    }
                    // No repository: is git there at all?
                    None => (None, Repo::version(&git).map(|_| None)),
                }
            });
        cx.spawn(async move |this, cx| {
            let (root, res) = job
                .await
                .unwrap_or_else(|e| (None, Err(GitError::Io(e.to_string()))));
            let _ = this.update(cx, |this, cx| this.finish_refresh(root, res, cx));
        })
        .detach();
    }

    fn finish_refresh(
        &mut self,
        root: Option<PathBuf>,
        res: R<Option<Status>>,
        cx: &mut Context<Self>,
    ) {
        self.refreshing = false;
        let root_changed = self.root != root;
        self.root = root;
        match res {
            Ok(st) => {
                self.missing = None;
                if let Some(st) = &st {
                    self.letters = st
                        .entries
                        .iter()
                        .map(|e| (e.path.to_lowercase(), tab_letter(e)))
                        .collect();
                } else {
                    self.letters.clear();
                }
                if self.status != st {
                    self.rev += 1;
                }
                self.status = st;
            }
            Err(GitError::NotInstalled(p)) => {
                self.missing = Some(p);
                self.status = None;
                self.letters.clear();
                self.rev += 1;
            }
            Err(e) => {
                // A repository that git cannot read (broken, dubious ownership): say so.
                self.status = None;
                self.letters.clear();
                self.set_error(e, cx);
            }
        }
        if root_changed {
            self.commits.clear();
            self.commits_end = false;
            self.sel_commit = None;
            self.sel_files.clear();
            self.start_watch(cx);
            if self.view == View::History {
                self.load_commits(true, cx);
            }
        }
        self.rebuild_rows();
        cx.emit(GitEvent::Changed);
        cx.notify();
        if self.again {
            self.again = false;
            self.refresh(cx);
        }
    }

    /// Watches the work tree: a burst of file events becomes one refresh after half a second.
    fn start_watch(&mut self, cx: &mut Context<Self>) {
        use notify::{EventKind, RecursiveMode, Watcher};
        self.watch = None;
        let Some(root) = self.root.clone() else {
            return;
        };
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let skip = root.clone();
        let w = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| {
            let Ok(ev) = ev else { return };
            if matches!(ev.kind, EventKind::Access(_)) {
                return;
            }
            // `.git` changes with every command of ours; those refresh explicitly.
            let outside = ev.paths.iter().any(|p| {
                root::rel_path(&skip, p).is_some_and(|r| r != ".git" && !r.starts_with(".git/"))
            });
            if outside {
                let _ = tx.send(());
            }
        });
        let Ok(mut w) = w else { return };
        if w.watch(&root, RecursiveMode::Recursive).is_err() {
            return;
        }
        self.watch = Some(w);
        let task = cx.spawn(async move |this, cx| {
            while rx.recv().await.is_some() {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                while rx.try_recv().is_ok() {}
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
        });
        // The watcher task replaces the previous one.
        self._tasks.truncate(1);
        self._tasks.push(task);
    }

    /// Settings › Git › auto-fetch: one timer for the panel's life; it asks the setting each minute.
    pub(super) fn start_auto_fetch(&mut self, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(60))
                    .await;
                let ok = this
                    .update(cx, |this, cx| {
                        let mins = crate::settings::get(cx).git_auto_fetch_minutes();
                        if mins > 0
                            && this.root.is_some()
                            && this.busy.is_none()
                            && this.last_fetch.elapsed() >= Duration::from_secs(mins * 60)
                        {
                            this.last_fetch = std::time::Instant::now();
                            this.fetch(true, cx);
                        }
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        });
        self._tasks.push(task);
    }
}
