//! The Git panel: what the Space's folder says about its repository, and the commands that
//! change it. The engine (process wrapper, parsers, secret scan) is the `locus-git` crate;
//! this module is the model (`GitPanel`, an entity next to the shell), `panel.rs` draws it
//! in the right panel, `diffpage.rs` is the diff tab and `glue.rs` ties it to the shell
//! (tab decoration, status bar, palette commands).
//!
//! Every git call runs on the tokio runtime (`Locus::pool.rt()`), never on the UI thread.
//! A refresh runs after a folder change, a save, a command of the panel, when the window
//! is activated and (debounced) when files of the work tree change; nothing polls.
pub(crate) mod diffpage;
pub(crate) mod glue;
pub(crate) mod panel;

use crate::shell::*;
use gpui_kit::component::input::TextareaState;
use locus_git::log::{Commit, FileChange};
use locus_git::ops::Discard;
use locus_git::status::Status;
use locus_git::{Cancel, Git, GitError, PullMode, Repo, root, secrets};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// How many commits one page of History loads.
const PAGE: usize = 50;

pub(crate) enum GitEvent {
    /// Status, branch or the repository itself changed: repaint tab letters and the status bar.
    Changed,
    OpenFile(PathBuf),
    OpenDiff(DiffSpec),
    BindFolder,
    /// "File history": the shell knows the active tab.
    FileHistory,
}

impl EventEmitter<GitEvent> for GitPanel {}

/// What a diff tab shows. Saved in the tab (`TabData::sql`), so it returns after a restart.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DiffSpec {
    pub root: String,
    pub path: String,
    pub what: DiffWhat,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum DiffWhat {
    Unstaged,
    Staged,
    Untracked,
    /// One commit; an empty `path` is the whole commit.
    Commit {
        hash: String,
        short: String,
    },
}

impl DiffSpec {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
    pub fn from_json(s: &str) -> Option<Self> {
        serde_json::from_str(s).ok()
    }
}

/// A running command the user can see and stop.
pub(crate) struct Busy {
    pub label: String,
    pub cancel: Cancel,
}

/// The box under the header: what git said.
pub(crate) struct Notice {
    pub text: String,
    pub error: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum View {
    Changes,
    History,
}

/// Which of the panel's states applies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Phase {
    NoFolder,
    GitMissing,
    NoRepo,
    Ready,
}

pub(crate) struct GitPanel {
    rt: tokio::runtime::Handle,
    /// The Space's folder.
    folder: Option<String>,
    /// The repository root found above it.
    pub(crate) root: Option<PathBuf>,
    /// The program that could not be started (shown in the "git not found" state).
    missing: Option<String>,
    pub(crate) status: Option<Status>,
    /// The flat list of the Changes view (`panel::GitPanel::rebuild_rows`).
    pub(crate) rows: Vec<panel::Row>,
    /// "Initialize repository" also writes a `.gitignore`.
    pub(crate) init_gitignore: bool,
    /// Lower-case relative path -> tab letter.
    letters: HashMap<String, char>,
    /// Bumped whenever the status changed; diff tabs reload on it.
    pub(crate) rev: u64,
    refreshing: bool,
    again: bool,
    pub(crate) busy: Option<Busy>,
    pub(crate) notice: Option<Notice>,
    pub(crate) msg: Entity<TextareaState>,
    pub(crate) amend: bool,
    pub(crate) view: View,
    pub(crate) commits: Vec<Commit>,
    pub(crate) commits_end: bool,
    commits_loading: bool,
    /// History of one file instead of the repository.
    pub(crate) file_history: Option<String>,
    pub(crate) sel_commit: Option<usize>,
    pub(crate) sel_files: Vec<FileChange>,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) hist_scroll: UniformListScrollHandle,
    pub(crate) focus: FocusHandle,
    /// Git path / pull mode as last read from Settings (a change re-checks git).
    cfg_path: String,
    watch: Option<notify::RecommendedWatcher>,
    _tasks: Vec<Task<()>>,
    last_fetch: std::time::Instant,
    /// Palette "Commit": focus the box once it is drawn.
    pub(crate) focus_msg: bool,
}

type R<T> = Result<T, GitError>;

impl GitPanel {
    pub fn new(rt: tokio::runtime::Handle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let msg = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder(t!("git.msg_placeholder").to_string())
        });
        let mut me = Self {
            rt,
            folder: None,
            root: None,
            missing: None,
            status: None,
            rows: Vec::new(),
            init_gitignore: true,
            letters: HashMap::new(),
            rev: 0,
            refreshing: false,
            again: false,
            busy: None,
            notice: None,
            msg,
            amend: false,
            view: View::Changes,
            commits: Vec::new(),
            commits_end: false,
            commits_loading: false,
            file_history: None,
            sel_commit: None,
            sel_files: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            hist_scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            cfg_path: String::new(),
            watch: None,
            _tasks: Vec::new(),
            last_fetch: std::time::Instant::now(),
            focus_msg: false,
        };
        me.start_auto_fetch(cx);
        me
    }

    // ---- state -------------------------------------------------------------

    pub(crate) fn phase(&self) -> Phase {
        if self.folder.is_none() {
            Phase::NoFolder
        } else if self.missing.is_some() {
            Phase::GitMissing
        } else if self.root.is_none() {
            Phase::NoRepo
        } else {
            Phase::Ready
        }
    }

    pub(crate) fn missing_program(&self) -> String {
        self.missing.clone().unwrap_or_else(|| "git".into())
    }

    fn git(&self, cx: &App) -> Git {
        Git::with_path(&crate::settings::get(cx).git_path())
    }

    fn repo(&self, cx: &App) -> Option<Repo> {
        Some(Repo::new(self.git(cx), self.root.clone()?))
    }

    /// Current branch name, or `None` (no repository, or a detached HEAD).
    pub(crate) fn branch(&self) -> Option<&str> {
        self.status.as_ref()?.branch.head.as_deref()
    }

    /// `branch · N changes` for the status bar; `None` without a repository.
    pub(crate) fn summary(&self) -> Option<(String, usize)> {
        let st = self.status.as_ref()?;
        self.root.as_ref()?;
        Some((
            st.branch
                .head
                .clone()
                .unwrap_or_else(|| t!("git.detached").into_owned()),
            st.change_count(),
        ))
    }

    /// The letter a tab of this file wears (`M`, `A`, `U`, `C`, ...), if the file is changed.
    pub(crate) fn letter_for(&self, file: &std::path::Path) -> Option<char> {
        let root = self.root.as_ref()?;
        let rel = root::rel_path(root, file)?;
        self.letters.get(&rel.to_lowercase()).copied()
    }

    pub(crate) fn rel_of(&self, file: &std::path::Path) -> Option<String> {
        root::rel_path(self.root.as_ref()?, file)
    }

    pub(crate) fn staged_count(&self) -> usize {
        self.status.as_ref().map_or(0, |s| s.staged().count())
    }

    /// Changes `commit -a` would take (tracked, not staged).
    pub(crate) fn tracked_unstaged_count(&self) -> usize {
        self.status
            .as_ref()
            .map_or(0, |s| s.unstaged().filter(|e| !e.is_untracked()).count())
    }

    /// The commit message box has the keyboard focus.
    pub(crate) fn msg_focused(&self, window: &Window, cx: &App) -> bool {
        self.msg
            .read(cx)
            .focus_handle(cx)
            .contains_focused(window, cx)
    }

    pub(crate) fn can_commit(&self, cx: &App) -> bool {
        let msg = !self.msg.read(cx).value().trim().is_empty();
        let has = self.staged_count() > 0 || self.tracked_unstaged_count() > 0;
        self.busy.is_none() && (self.amend || (msg && has))
    }
}

mod actions;
mod history;
mod refresh;
