//! Updates in the app (logic: `locus_core::update::update`, `locus_core::update::update_install`). One `Updates`
//! entity, a global: the status bar shows a hint when a newer release is known, Settings › About
//! shows the state and the next action.
//!
//! - Check: a little after start, so it never competes with the first frames, and only for the
//!   real data folder (not the demo / UI-test scenes); or "Check now".
//! - Download: with "Download updates automatically" on (default), a release found is
//!   downloaded and its signature checked in the background; or "Download and update".
//! - Install: only when the user picks "Restart and update". Locus closes the normal way
//!   (`should_close`: open transactions, running queries), and while it quits
//!   (`on_app_quit`) the update is put in place and the new version started.
//! - A Scoop copy belongs to Scoop: it only gets the command.
use gpui_kit::*;
use locus_core::update::update::{self, Checked, Install, Latest, Release, State};
use locus_core::update::update_install::{self as inst, DlError, Progress};
use rust_i18n::t;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// Wait after start before the automatic check.
const START_DELAY: Duration = Duration::from_secs(10);
/// Repaint interval while a download runs (progress).
const TICK: Duration = Duration::from_millis(250);
const LOG: locus_log::Logger = locus_log::scoped!("update");

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// Nothing asked this run (the state may still hold what an earlier run found).
    Idle,
    Checking,
    /// The last check this run found nothing newer.
    UpToDate,
    Failed(String),
}

/// The download of the release in `version`.
#[derive(Clone, Debug)]
pub(crate) enum Dl {
    Idle,
    Downloading {
        version: String,
        progress: Arc<Progress>,
    },
    /// Downloaded and signature checked: ready to install.
    Ready {
        version: String,
        path: PathBuf,
    },
    Failed {
        version: String,
        err: DlError,
    },
}

impl Dl {
    /// Failed for good: a release without a signature can only be installed by hand.
    pub fn unsigned(&self) -> bool {
        matches!(
            self,
            Dl::Failed {
                err: DlError::Unsigned,
                ..
            }
        )
    }
}

/// The next step Settings › About offers for a newer release ([`Updates::offer`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Offer {
    /// No newer release known.
    Nothing,
    /// A package manager owns this copy: its command, with a copy button (Scoop).
    Command(&'static str),
    /// "Download and update", or "Retry" after a failed download.
    Download { retry: bool },
    /// Progress in the summary line, no button.
    Downloading,
    /// "Restart and update".
    Restart,
    /// The release has no signature: the release page is the main action.
    ByHand,
}

/// What the release notes card in Settings › About shows ([`Updates::notes_view`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NotesView {
    /// The notes of this release.
    Text(Latest),
    /// A release is known (or the check found none) but has no notes.
    Empty(Option<Latest>),
    /// A check is under way, or about to start.
    Loading,
    /// Nothing kept and the check failed or cannot run.
    Offline,
}

/// What the version line in Settings › About says about this build ([`Updates::badge`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Badge {
    Unknown,
    UpToDate,
    /// A newer release (its version) is known.
    Update(String),
}

pub(crate) struct Updates {
    pub status: Status,
    pub state: State,
    pub install: Install,
    pub dl: Dl,
    /// Set by "Restart and update": installed while Locus quits.
    pending: Option<PathBuf>,
    /// Online actions allowed (the real data folder).
    online: bool,
    /// Test versions are offered (`Settings::update_beta`, kept in step with the settings).
    beta: bool,
}

struct UpdatesGlobal(Entity<Updates>);
impl Global for UpdatesGlobal {}

/// Creates the entity. `load`: read `update.json` (the data folder is written to); `auto`: the
/// real data folder, so the automatic check and download may run.
pub(crate) fn init(load: bool, auto: bool, cx: &mut App) -> Entity<Updates> {
    let state = if load {
        State::load()
    } else {
        State::default()
    };
    let beta =
        crate::settings::get(cx).update_beta(locus_core::update::update::current_is_prerelease());
    let e = cx.new(|_| Updates {
        status: Status::Idle,
        state,
        install: Install::detect(),
        dl: Dl::Idle,
        pending: None,
        online: auto,
        beta,
    });
    // Turning "Receive test versions" on or off asks again: the answer depends on it.
    cx.observe_global::<crate::settings::AppSettings>(|cx| {
        let beta = crate::settings::get(cx)
            .update_beta(locus_core::update::update::current_is_prerelease());
        if let Some(u) = entity(cx) {
            u.update(cx, |u, cx| {
                if u.beta != beta {
                    u.beta = beta;
                    if u.online {
                        u.check(true, cx);
                    }
                    cx.notify();
                }
            });
        }
    })
    .detach();
    cx.set_global(UpdatesGlobal(e.clone()));
    cx.on_app_quit(|cx| {
        if let Some(u) = entity(cx) {
            u.update(cx, |u, _| u.install_pending());
        }
        async {}
    })
    .detach();
    if auto {
        // Leftovers of an earlier update; a newer download still waiting is kept.
        let keep = e.read(cx).available().map(|r| r.version.clone());
        cx.background_executor()
            .spawn(async move { inst::cleanup(keep.as_deref()) })
            .detach();
        let weak = e.downgrade();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(START_DELAY).await;
            let _ = weak.update(cx, |u, cx| {
                let s = crate::settings::get(cx);
                if s.update_check() && u.state.due(update::now()) {
                    u.check(false, cx);
                } else if s.update_download() {
                    // Known from an earlier run: reuses the file if it is already there.
                    u.download(false, cx);
                }
            });
        })
        .detach();
    }
    e
}

pub(crate) fn entity(cx: &App) -> Option<Entity<Updates>> {
    cx.try_global::<UpdatesGlobal>().map(|g| g.0.clone())
}

impl Updates {
    /// The newer release known, if any.
    pub fn available(&self) -> Option<&Release> {
        self.state.available(update::CURRENT, self.beta)
    }

    /// The newest release and its notes from the last successful check (cached, so they show
    /// at once and offline).
    pub fn notes(&self) -> Option<&Latest> {
        self.state.notes(self.beta)
    }

    /// What the notes card shows: the cached notes whatever the last check said, else why not.
    pub fn notes_view(&self) -> NotesView {
        match self.notes() {
            Some(l) if l.notes().is_some() => NotesView::Text(l.clone()),
            Some(l) => NotesView::Empty(Some(l.clone())),
            None => match self.status {
                Status::Checking => NotesView::Loading,
                Status::Idle if self.online => NotesView::Loading,
                Status::UpToDate => NotesView::Empty(None),
                Status::Idle | Status::Failed(_) => NotesView::Offline,
            },
        }
    }

    /// Settings › About opened: asks once when there are no notes to show yet (never run
    /// offline-only, and not while a check is already under way).
    pub fn ensure_notes(&mut self, cx: &mut Context<Self>) {
        if self.online && self.notes().is_none() && self.status != Status::Checking {
            self.check(true, cx);
        }
    }

    /// The badge next to the version in About: a newer release, or "up to date" once a check
    /// (this run, or an earlier one whose answer was kept) found nothing newer. Nothing while
    /// unknown, e.g. after a failed check.
    pub fn badge(&self) -> Badge {
        if let Some(r) = self.available() {
            return Badge::Update(r.version.clone());
        }
        let known = match self.status {
            Status::UpToDate => true,
            Status::Idle => self.state.last_check > 0 && self.state.latest.is_some(),
            Status::Checking | Status::Failed(_) => false,
        };
        if known {
            Badge::UpToDate
        } else {
            Badge::Unknown
        }
    }

    /// The release the status bar points at (newer and not dismissed).
    pub fn hint(&self) -> Option<&Release> {
        self.available().filter(|r| self.state.should_hint(r))
    }

    /// Whether Locus can update this copy itself (not Scoop's). Also whether Settings shows
    /// "Download updates automatically" and "Receive test versions".
    pub fn can_install(&self) -> bool {
        self.install.command().is_none()
    }

    /// What Settings › About offers for the release on offer (the release page link and
    /// "Check now" come with every one but `Nothing`'s).
    pub fn offer(&self) -> Offer {
        if self.available().is_none() {
            return Offer::Nothing;
        }
        if let Some(c) = self.install.command() {
            return Offer::Command(c);
        }
        match self.dl_for_available() {
            dl if dl.unsigned() => Offer::ByHand,
            Dl::Ready { .. } => Offer::Restart,
            Dl::Downloading { .. } => Offer::Downloading,
            Dl::Failed { .. } => Offer::Download { retry: true },
            Dl::Idle => Offer::Download { retry: false },
        }
    }

    /// The download state of the release on offer (`Dl::Idle` when it is for another one).
    pub fn dl_for_available(&self) -> &Dl {
        let v = self.available().map(|r| r.version.as_str());
        let of = match &self.dl {
            Dl::Idle => None,
            Dl::Downloading { version, .. }
            | Dl::Ready { version, .. }
            | Dl::Failed { version, .. } => Some(version.as_str()),
        };
        if v.is_some() && v == of {
            &self.dl
        } else {
            &Dl::Idle
        }
    }

    /// Asks GitHub in the background. `manual`: from Settings (no toast, the page shows it).
    pub fn check(&mut self, manual: bool, cx: &mut Context<Self>) {
        if self.status == Status::Checking {
            return;
        }
        self.status = Status::Checking;
        cx.notify();
        let beta = self.beta;
        let task = cx
            .background_executor()
            .spawn(async move { update::check(beta) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |u, cx| {
                u.finish(result, manual, cx);
                // The switch changed while asking: ask again with the new choice.
                if u.beta != beta && u.online {
                    u.check(true, cx);
                }
            });
        })
        .detach();
    }

    fn finish(&mut self, result: Result<Checked, String>, manual: bool, cx: &mut Context<Self>) {
        self.state.last_check = update::now();
        match result {
            Ok(Checked { found, latest }) => {
                let new = found.is_some() && found != self.state.found;
                self.state.found = found;
                self.state.latest = latest.map(|l| l.keeping_notes_of(self.state.latest.as_ref()));
                self.status = Status::UpToDate;
                let auto_dl = crate::settings::get(cx).update_download() && self.can_install();
                if let Some(r) = self.hint().filter(|_| new && !manual && !auto_dl) {
                    let msg = t!("upd.toast", v = r.version.clone()).into_owned();
                    crate::shell::toast::show(msg, cx);
                }
                if auto_dl {
                    self.download(false, cx);
                }
            }
            Err(e) => {
                locus_log::warn!(LOG => "update check failed err={e}");
                self.status = Status::Failed(e);
            }
        }
        self.save(cx);
        cx.notify();
    }

    /// Downloads and checks the release on offer in the background. `manual`: "Download and
    /// update" (retries a failed download); automatic downloads only run online.
    pub fn download(&mut self, manual: bool, cx: &mut Context<Self>) {
        let Some(version) = self.available().map(|r| r.version.clone()) else {
            return;
        };
        if !self.can_install() || (!manual && !self.online) {
            return;
        }
        match self.dl_for_available() {
            Dl::Downloading { .. } | Dl::Ready { .. } => return,
            Dl::Failed { .. } if !manual => return,
            _ => {}
        }
        let progress = Arc::new(Progress::default());
        self.dl = Dl::Downloading {
            version: version.clone(),
            progress: progress.clone(),
        };
        cx.notify();
        let install = self.install;
        let (v, p) = (version.clone(), progress.clone());
        let task = cx
            .background_executor()
            .spawn(async move { inst::download(&v, install, &p) });
        // Repaint while it runs, for the progress.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let running = this
                    .update(cx, |u, cx| {
                        cx.notify();
                        matches!(u.dl, Dl::Downloading { .. })
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |u, cx| {
                u.dl = match result {
                    Ok(path) => {
                        if !manual && u.hint().is_some() {
                            let msg = t!("upd.toast_ready", v = version.clone()).into_owned();
                            crate::shell::toast::show(msg, cx);
                        }
                        Dl::Ready { version, path }
                    }
                    Err(err) => {
                        if !matches!(err, DlError::BadSignature(_) | DlError::Unsigned) {
                            locus_log::warn!(
                                LOG => "update download failed version={} err={}",
                                version,
                                err
                            );
                        }
                        Dl::Failed { version, err }
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    /// "Restart and update": marks the ready download to be installed while Locus quits.
    /// The caller then closes the window.
    pub fn request_install(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let Dl::Ready { path, .. } = self.dl_for_available().clone() else {
            return Err(t!("upd.not_ready").into_owned());
        };
        if self.install.swaps_in_place() {
            inst::can_swap().map_err(|e| t!("upd.cannot_write", msg = e).into_owned())?;
        }
        self.pending = Some(path.clone());
        locus_log::info!(LOG => "update install scheduled path={}", path.display());
        cx.notify();
        Ok(())
    }

    /// Runs at quit: puts the pending update in place and starts the new version.
    fn install_pending(&mut self) {
        let Some(path) = self.pending.take() else {
            return;
        };
        match inst::apply(&path, self.install, true) {
            Ok(()) => locus_log::info!(
                LOG => "update handed over path={} install={:?}",
                path.display(),
                self.install
            ),
            Err(e) => locus_log::error!(
                LOG => "update install failed path={} err={}",
                path.display(),
                e
            ),
        }
    }

    /// No status bar hint for this version any more (Settings › About still shows it).
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.available().map(|r| r.version.clone()) {
            self.state.dismissed = Some(v);
            self.save(cx);
            cx.notify();
        }
    }

    fn save(&self, cx: &mut Context<Self>) {
        let s = self.state.clone();
        cx.background_executor()
            .spawn(async move {
                if let Err(e) = s.save() {
                    locus_log::warn!(LOG => "update.json save failed err={e}");
                }
            })
            .detach();
    }

    /// One line for Settings › About: what is known and when it was last checked.
    pub fn summary(&self) -> String {
        let when = (self.state.last_check > 0)
            .then(|| locus_core::workspace::history::format_time(self.state.last_check));
        match (&self.status, self.available(), self.dl_for_available()) {
            (_, Some(_), Dl::Downloading { version, progress }) => match progress.percent() {
                Some(p) => t!("upd.downloading_pct", v = version.clone(), p = p).into_owned(),
                None => t!("upd.downloading", v = version.clone()).into_owned(),
            },
            (_, Some(_), Dl::Ready { version, .. }) => {
                t!("upd.ready", v = version.clone()).into_owned()
            }
            (_, Some(_), Dl::Failed { version, err }) => match err {
                DlError::Unsigned => t!("upd.unsigned", v = version.clone()).into_owned(),
                DlError::BadSignature(e) => t!("upd.bad_signature", msg = e.clone()).into_owned(),
                DlError::Failed(e) => t!("upd.dl_failed", msg = e.clone()).into_owned(),
            },
            (Status::Checking, _, _) => t!("upd.checking").into_owned(),
            (_, Some(r), _) => t!("upd.available", v = r.version.clone()).into_owned(),
            (Status::Failed(e), None, _) => t!("upd.failed", msg = e.clone()).into_owned(),
            (_, None, _) => match when {
                Some(w) => t!("upd.up_to_date", when = w).into_owned(),
                None => t!("upd.never").into_owned(),
            },
        }
    }
}

/// `--after-update <pid>`: started by the updater of the version that just quit. Waits (at
/// most 15 s) for process `pid` to end, so the two never run side by side; 0 = nothing to wait
/// for (the installer started us).
pub(crate) fn wait_for_previous(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
    const SYNCHRONIZE: u32 = 0x0010_0000;
    if pid == 0 || pid == std::process::id() {
        return;
    }
    // SAFETY: plain Win32 calls on a handle we own; a null handle (already gone) is skipped.
    unsafe {
        let h = OpenProcess(SYNCHRONIZE, 0, pid);
        if !h.is_null() {
            WaitForSingleObject(h, 15_000);
            CloseHandle(h);
        }
    }
}

#[cfg(test)]
impl Updates {
    /// A state for tests: `found` as the newest release known, offline, nothing pending.
    pub(crate) fn for_test(install: Install, found: Option<&str>, dl: Dl) -> Self {
        Updates {
            status: Status::Idle,
            state: State {
                found: found.map(|v| Release {
                    version: v.into(),
                    url: format!("https://github.com/sao-coding/locus/releases/tag/v{v}"),
                }),
                ..State::default()
            },
            install,
            dl,
            pending: None,
            online: false,
            beta: false,
        }
    }

    /// `latest` as the newest release known (with its notes) and `status` as the last check.
    pub(crate) fn with_notes(mut self, latest: Option<Latest>, status: Status) -> Self {
        self.state.latest = latest;
        self.state.last_check = 1;
        self.status = status;
        self
    }

    /// Makes `self` the app's [`Updates`] (what [`init`] does, without the check or the
    /// download it starts).
    pub(crate) fn set_global_for_test(self, cx: &mut App) -> Entity<Updates> {
        let e = cx.new(|_| self);
        cx.set_global(UpdatesGlobal(e.clone()));
        e
    }
}

#[cfg(test)]
mod tests {
    //! What each kind of copy is offered (Settings › About reads [`Updates::offer`],
    //! [`Updates::can_install`] and [`Updates::summary`]) and what "Restart and update" does
    //! with it. Nothing here touches the network: downloads are set up by hand.
    use super::*;
    use gpui_kit::TestAppContext;
    use locus_core::update::update_install::Progress;
    // `super::*` brings GPUI's `test` macro; plain `#[test]` must stay Rust's.
    use std::prelude::v1::test;

    const NEWER: &str = "99.0.0";
    const KINDS: [Install; 4] = [
        Install::SingleExe,
        Install::PortableZip,
        Install::Installer,
        Install::Scoop,
    ];

    fn updates(install: Install, found: Option<&str>, dl: Dl) -> Updates {
        Updates::for_test(install, found, dl)
    }

    fn ready() -> Dl {
        Dl::Ready {
            version: NEWER.into(),
            path: PathBuf::from(r"C:\updates\locus-99.0.0-windows-x64-portable"),
        }
    }

    fn failed(err: DlError) -> Dl {
        Dl::Failed {
            version: NEWER.into(),
            err,
        }
    }

    #[test]
    fn nothing_is_offered_without_a_newer_release() {
        for k in KINDS {
            assert_eq!(updates(k, None, Dl::Idle).offer(), Offer::Nothing, "{k:?}");
            // An older or equal release is not newer.
            let old = updates(k, Some("0.0.1"), Dl::Idle);
            assert_eq!(old.offer(), Offer::Nothing, "{k:?}");
            assert!(old.available().is_none());
        }
    }

    #[test]
    fn scoop_gets_the_command_only() {
        // Whatever the download state says, Scoop's copy is Scoop's.
        for dl in [Dl::Idle, ready(), failed(DlError::Unsigned)] {
            let u = updates(Install::Scoop, Some(NEWER), dl);
            assert_eq!(u.offer(), Offer::Command("scoop update locus"));
            assert!(!u.can_install());
        }
    }

    #[test]
    fn locus_updates_the_installer_the_zip_and_the_single_exe_itself() {
        for k in [Install::SingleExe, Install::PortableZip, Install::Installer] {
            let u = updates(k, Some(NEWER), Dl::Idle);
            assert!(
                u.can_install(),
                "{k:?}: shows the automatic download and beta rows"
            );
            assert_eq!(u.offer(), Offer::Download { retry: false }, "{k:?}");
            assert!(u.summary().contains(NEWER), "{k:?}: {}", u.summary());
        }
    }

    #[test]
    fn offer_follows_the_download() {
        for k in [Install::SingleExe, Install::PortableZip, Install::Installer] {
            let of = |dl| updates(k, Some(NEWER), dl).offer();
            let downloading = Dl::Downloading {
                version: NEWER.into(),
                progress: Arc::new(Progress::default()),
            };
            assert_eq!(of(downloading), Offer::Downloading, "{k:?}");
            assert_eq!(of(ready()), Offer::Restart, "{k:?}");
            assert_eq!(
                of(failed(DlError::Failed("timeout".into()))),
                Offer::Download { retry: true },
                "{k:?}"
            );
            assert_eq!(
                of(failed(DlError::BadSignature("bad".into()))),
                Offer::Download { retry: true },
                "{k:?}"
            );
            assert_eq!(of(failed(DlError::Unsigned)), Offer::ByHand, "{k:?}");
            // A download for another version is not this one's.
            let other = Dl::Ready {
                version: "98.0.0".into(),
                path: PathBuf::new(),
            };
            assert_eq!(of(other), Offer::Download { retry: false }, "{k:?}");
        }
    }

    #[test]
    fn summary_per_download_state() {
        let u = updates(Install::PortableZip, Some(NEWER), ready());
        assert_eq!(
            u.summary(),
            t!("upd.ready", v = NEWER.to_string()).into_owned()
        );
        let u = updates(Install::Installer, Some(NEWER), failed(DlError::Unsigned));
        assert_eq!(
            u.summary(),
            t!("upd.unsigned", v = NEWER.to_string()).into_owned()
        );
        let u = updates(Install::Scoop, Some(NEWER), Dl::Idle);
        assert_eq!(
            u.summary(),
            t!("upd.available", v = NEWER.to_string()).into_owned()
        );
    }

    #[gpui_kit::test]
    fn restart_and_update_schedules_the_ready_download(cx: &mut TestAppContext) {
        for k in [Install::SingleExe, Install::PortableZip, Install::Installer] {
            let u = cx.new(|_| updates(k, Some(NEWER), ready()));
            // A copy that swaps itself checks its folder takes a file (the test binary's
            // folder, writable); the installer does not need to.
            let r = u.update(cx, |u, cx| u.request_install(cx));
            assert_eq!(r, Ok(()), "{k:?}");
            let pending = u.read_with(cx, |u, _| u.pending.clone());
            assert_eq!(
                pending,
                Some(PathBuf::from(
                    r"C:\updates\locus-99.0.0-windows-x64-portable"
                )),
                "{k:?}"
            );
        }
    }

    #[gpui_kit::test]
    fn restart_and_update_needs_a_ready_download(cx: &mut TestAppContext) {
        for dl in [Dl::Idle, failed(DlError::Unsigned)] {
            let u = cx.new(|_| updates(Install::PortableZip, Some(NEWER), dl));
            let r = u.update(cx, |u, cx| u.request_install(cx));
            assert_eq!(r, Err(t!("upd.not_ready").into_owned()));
            assert!(u.read_with(cx, |u, _| u.pending.is_none()));
        }
    }

    #[gpui_kit::test]
    fn scoop_never_downloads(cx: &mut TestAppContext) {
        let u = cx.new(|_| updates(Install::Scoop, Some(NEWER), Dl::Idle));
        u.update(cx, |u, cx| u.download(true, cx));
        assert!(u.read_with(cx, |u, _| matches!(u.dl, Dl::Idle)));
    }

    fn latest(version: &str, body: Option<&str>) -> Latest {
        Latest {
            version: version.into(),
            url: format!("https://github.com/sao-coding/locus/releases/tag/v{version}"),
            body: body.map(str::to_string),
            date: Some("2026-12-01".into()),
        }
    }

    #[test]
    fn badge_follows_what_is_known() {
        let mut u = updates(Install::Installer, None, Dl::Idle);
        // Never checked, or the last check failed: nothing is claimed.
        assert_eq!(u.badge(), Badge::Unknown);
        u.status = Status::Failed("offline".into());
        assert_eq!(u.badge(), Badge::Unknown);
        u.status = Status::Checking;
        assert_eq!(u.badge(), Badge::Unknown);
        u.status = Status::UpToDate;
        assert_eq!(u.badge(), Badge::UpToDate);
        // After a restart: the answer kept in update.json counts.
        let u = updates(Install::Installer, None, Dl::Idle)
            .with_notes(Some(latest(update::CURRENT, Some("x"))), Status::Idle);
        assert_eq!(u.badge(), Badge::UpToDate);
        let u = updates(Install::Installer, Some(NEWER), Dl::Idle);
        assert_eq!(u.badge(), Badge::Update(NEWER.into()));
    }

    #[test]
    fn notes_view_per_state() {
        let notes = latest(NEWER, Some("## New\n- a"));
        let bare = latest(NEWER, None);
        let view = |l: Option<Latest>, s: Status, online: bool| {
            let mut u = updates(Install::Installer, None, Dl::Idle).with_notes(l, s);
            u.online = online;
            u.notes_view()
        };
        // Kept notes show whatever the last check said, offline included.
        let failed = Status::Failed("offline".into());
        assert_eq!(
            view(Some(notes.clone()), failed.clone(), true),
            NotesView::Text(notes.clone())
        );
        assert_eq!(
            view(Some(bare.clone()), Status::UpToDate, true),
            NotesView::Empty(Some(bare))
        );
        assert_eq!(view(None, Status::Checking, false), NotesView::Loading);
        assert_eq!(view(None, Status::Idle, true), NotesView::Loading);
        assert_eq!(view(None, Status::Idle, false), NotesView::Offline);
        assert_eq!(view(None, failed, true), NotesView::Offline);
        assert_eq!(view(None, Status::UpToDate, true), NotesView::Empty(None));
    }

    #[gpui_kit::test]
    fn opening_about_asks_only_without_notes(cx: &mut TestAppContext) {
        // Offline copies (the demo / test data folder) never reach for the network.
        let u = cx.new(|_| updates(Install::Installer, None, Dl::Idle));
        u.update(cx, |u, cx| u.ensure_notes(cx));
        assert!(u.read_with(cx, |u, _| u.status == Status::Idle));
        // Online with notes kept: nothing to ask for.
        let u = cx.new(|_| {
            let mut u = updates(Install::Installer, None, Dl::Idle)
                .with_notes(Some(latest(NEWER, Some("x"))), Status::Idle);
            u.online = true;
            u
        });
        u.update(cx, |u, cx| u.ensure_notes(cx));
        assert!(u.read_with(cx, |u, _| u.status == Status::Idle));
    }
    #[gpui_kit::test]
    fn nothing_to_download_without_a_newer_release(cx: &mut TestAppContext) {
        for k in KINDS {
            let u = cx.new(|_| updates(k, None, Dl::Idle));
            u.update(cx, |u, cx| u.download(true, cx));
            assert!(u.read_with(cx, |u, _| matches!(u.dl, Dl::Idle)), "{k:?}");
        }
    }
}
