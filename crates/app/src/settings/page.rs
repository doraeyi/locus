//! The Settings tab ("Strata v3" settings page): a search box and categories
//! on the left, sections of rows "label / description / control" on the right.
//! Only settings that exist in `locus_settings` are listed, plus a read-only
//! Shortcuts category generated from the real bindings (`shortcuts::listing`).
//! Every change is saved and applied at once.
use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg};
use crate::shell::*;
use crate::ui::toggle;
use std::rc::Rc;

mod about;
mod controls;
mod fonts;
mod manage;
mod render;
pub(crate) use manage::ManageEvent;

pub(crate) enum SettingsPageEvent {
    Language(&'static str),
    /// A setting was saved: re-apply theme, material, motion.
    Changed,
    /// "Restart and update" in About.
    RestartToUpdate,
    /// MCP access summary: open this connection's dialog.
    EditConnection(String),
    /// Settings › Spaces / Connections asks the app to act.
    Manage(ManageEvent),
}

impl EventEmitter<SettingsPageEvent> for SettingsPage {}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Cat {
    General,
    /// Every Space, each opening its popover (`manage`).
    Spaces,
    /// Every saved connection, each opening its dialog (`manage`).
    Connections,
    Appearance,
    /// Font and size of the editor, the result grid and the interface (`fonts`).
    Fonts,
    Editor,
    Queries,
    Production,
    /// The built-in MCP server (`crate::mcp::page`).
    Mcp,
    Git,
    Shortcuts,
    /// Logo, name, version and licence. Manual check: Ctrl+, then click "About" in the
    /// left list (last entry); the harness cannot click, so `about_is_in_the_nav` guards it.
    About,
}

const CATS: &[(Cat, &str, &str)] = &[
    (Cat::General, "sp.cat_general", "gear"),
    (Cat::Spaces, "sp.cat_spaces", "layers"),
    (Cat::Connections, "sp.cat_connections", "database"),
    (Cat::Appearance, "sp.cat_appearance", "panel-right"),
    (Cat::Fonts, "font.cat", "case-sensitive"),
    (Cat::Editor, "sp.cat_editor", "query"),
    (Cat::Queries, "sp.cat_queries", "table"),
    (Cat::Production, "sp.cat_production", "lock"),
    (Cat::Mcp, "sp.cat_mcp", "link"),
    (Cat::Git, "git.set_cat", "git-branch"),
    (Cat::Shortcuts, "sp.cat_shortcuts", "query"),
    (Cat::About, "sp.cat_about", "info"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Ctl {
    Language,
    Theme,
    /// Shown in Fonts, not through `DEFS`.
    Ligatures,
    Motion,
    NewTabPos,
    Material,
    Translucency,
    SpaceTint,
    GridStripes,
    RowLimit,
    RowsCap,
    PageIdle,
    Count,
    AutoPlan,
    ConfirmNonprod,
    FormatCase,
    FormatIndent,
    ProdManualTx,
    TxIdle,
    /// Shown in About, not through `DEFS`.
    UpdateCheck,
    UpdateDownload,
    UpdateBeta,
    ParamEnabled,
    ParamColon,
    ParamAt,
    ParamDollar,
    ParamAnon,
    GitPath,
    GitPull,
    GitAutoFetch,
    GitSecretScan,
}

impl Ctl {
    /// On/off settings, drawn as a switch (their `choices` are [on, off]); the others keep
    /// the segmented control.
    fn is_toggle(self) -> bool {
        matches!(
            self,
            Ctl::Motion
                | Ctl::Ligatures
                | Ctl::GridStripes
                | Ctl::Count
                | Ctl::AutoPlan
                | Ctl::ConfirmNonprod
                | Ctl::ProdManualTx
                | Ctl::UpdateCheck
                | Ctl::UpdateDownload
                | Ctl::UpdateBeta
                | Ctl::ParamEnabled
                | Ctl::ParamColon
                | Ctl::ParamAt
                | Ctl::ParamDollar
                | Ctl::ParamAnon
                | Ctl::GitSecretScan
        )
    }
}

/// (category, label key, description key, control)
const DEFS: &[(Cat, &str, &str, Ctl)] = &[
    (Cat::General, "lang.label", "sp.d_language", Ctl::Language),
    (Cat::General, "settings.theme", "sp.d_theme", Ctl::Theme),
    (Cat::General, "settings.motion", "sp.d_motion", Ctl::Motion),
    (
        Cat::General,
        "sp.new_tab_pos",
        "sp.d_new_tab_pos",
        Ctl::NewTabPos,
    ),
    (
        Cat::Appearance,
        "settings.material",
        "sp.d_material",
        Ctl::Material,
    ),
    (
        Cat::Appearance,
        "t0.translucency",
        "t3.d_translucency",
        Ctl::Translucency,
    ),
    (
        Cat::Appearance,
        "shell.space_tint",
        "shell.space_tint_note",
        Ctl::SpaceTint,
    ),
    (
        Cat::Appearance,
        "settings.stripes",
        "sp.d_stripes",
        Ctl::GridStripes,
    ),
    (
        Cat::Editor,
        "format.setting_keywords",
        "sp.d_fmt_case",
        Ctl::FormatCase,
    ),
    (
        Cat::Editor,
        "format.setting_indent",
        "sp.d_fmt_indent",
        Ctl::FormatIndent,
    ),
    (
        Cat::Queries,
        "settings.row_limit",
        "settings.row_limit_note",
        Ctl::RowLimit,
    ),
    (Cat::Queries, "settings.rows_cap", "sp.d_cap", Ctl::RowsCap),
    (
        Cat::Queries,
        "settings.page_idle",
        "sp.d_idle",
        Ctl::PageIdle,
    ),
    (Cat::Queries, "settings.count", "sp.d_count", Ctl::Count),
    (
        Cat::Queries,
        "sp.param_enabled",
        "sp.d_param_enabled",
        Ctl::ParamEnabled,
    ),
    (
        Cat::Queries,
        "sp.param_colon",
        "sp.d_param_colon",
        Ctl::ParamColon,
    ),
    (Cat::Queries, "sp.param_at", "sp.d_param_at", Ctl::ParamAt),
    (
        Cat::Queries,
        "sp.param_dollar",
        "sp.d_param_dollar",
        Ctl::ParamDollar,
    ),
    (
        Cat::Queries,
        "sp.param_anon",
        "sp.d_param_anon",
        Ctl::ParamAnon,
    ),
    (
        Cat::Queries,
        "settings.auto_plan",
        "sp.d_auto_plan",
        Ctl::AutoPlan,
    ),
    (
        Cat::Production,
        "prod.setting_confirm",
        "prod.setting_note",
        Ctl::ConfirmNonprod,
    ),
    (
        Cat::Production,
        "txn.setting_prod_manual",
        "txn.setting_prod_manual_note",
        Ctl::ProdManualTx,
    ),
    (
        Cat::Queries,
        "txn.setting_idle",
        "txn.setting_idle_note",
        Ctl::TxIdle,
    ),
    (Cat::Git, "git.set_path", "git.set_path_note", Ctl::GitPath),
    (Cat::Git, "git.set_pull", "git.set_pull_note", Ctl::GitPull),
    (
        Cat::Git,
        "git.set_fetch",
        "git.set_fetch_note",
        Ctl::GitAutoFetch,
    ),
    (
        Cat::Git,
        "git.set_scan",
        "git.set_scan_note",
        Ctl::GitSecretScan,
    ),
];

/// Every word of `query` appears in `hay` (case-insensitive). Empty matches all.
pub(crate) fn matches_query(hay: &str, query: &str) -> bool {
    let hay = hay.to_lowercase();
    query
        .split_whitespace()
        .all(|w| hay.contains(&w.to_lowercase()))
}

type Apply = Rc<dyn Fn(&mut Settings)>;

struct Choice {
    id: String,
    label: String,
    on: bool,
    lang: Option<&'static str>,
    apply: Apply,
}

pub(crate) struct SettingsPage {
    s: Settings,
    search: Entity<InputState>,
    cat: Cat,
    query: String,
    /// Settings › Fonts: the list of each of [`fonts::PLACES`].
    fonts: [fonts::FontPicker; 3],
    /// Settings › Git: path of the git executable.
    git_path: Entity<InputState>,
    scroll: ScrollHandle,
    /// The release notes card in About.
    notes_scroll: ScrollHandle,
    /// Page focus target: the search box is not focused when the tab opens (audit S2).
    focus: FocusHandle,
    _git_sub: Subscription,
    _sub: Subscription,
    /// Re-renders About when the update check changes state.
    _upd: Option<Subscription>,
    /// MCP port box (Settings › MCP).
    pub(crate) mcp_port: Entity<InputState>,
    /// Re-renders MCP when the server state changes.
    _mcp: Option<Subscription>,
    _mcp_port: Subscription,
    /// The app listed by Spaces and Connections (`manage`); `None` in tests.
    host: Option<WeakEntity<Locus>>,
    _host: Option<Subscription>,
    /// What the last render of About › Updates showed (button ids, optional rows), for tests.
    #[cfg(test)]
    pub(crate) shown: std::cell::RefCell<Vec<&'static str>>,
}

impl SettingsPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("sp.search").to_string()));
        let sub = cx.subscribe(&search, |this: &mut Self, input, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                this.query = input.read(cx).value().to_string();
                cx.notify();
            }
        });
        let mcp_port = cx.new(|cx| {
            let mut i = InputState::new(window, cx);
            i.set_value(crate::mcp::Mcp::port(cx).to_string(), window, cx);
            i
        });
        let mcp_sub = cx.subscribe_in(
            &mcp_port,
            window,
            |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.apply_mcp_port(window, cx);
                }
            },
        );
        let git_path = cx.new(|cx| {
            let mut i =
                InputState::new(window, cx).placeholder(t!("git.set_path_placeholder").to_string());
            i.set_value(crate::settings::get(cx).git_path(), window, cx);
            i
        });
        let git_sub = cx.subscribe(&git_path, |this: &mut Self, input, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                let v = input.read(cx).value().trim().to_string();
                crate::settings::update(cx, |s| s.git_mut().path = (!v.is_empty()).then_some(v));
                this.s = crate::settings::get(cx).clone();
                cx.emit(SettingsPageEvent::Changed);
            }
        });
        // Also changed elsewhere (the new-tab position in the sidebar, another window).
        cx.observe_global::<crate::settings::AppSettings>(|this, cx| {
            this.s = crate::settings::get(cx).clone();
            cx.notify();
        })
        .detach();
        let fonts = fonts::PLACES.map(|p| fonts::FontPicker::new(p, window, cx));
        Self {
            s: crate::settings::get(cx).clone(),
            fonts,
            search,
            git_path,
            _git_sub: git_sub,
            cat: Cat::General,
            query: String::new(),
            scroll: ScrollHandle::new(),
            notes_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _sub: sub,
            _upd: crate::update::entity(cx).map(|u| cx.observe(&u, |_, _, cx| cx.notify())),
            mcp_port,
            _mcp: crate::mcp::entity(cx).map(|m| cx.observe(&m, |_, _, cx| cx.notify())),
            _mcp_port: mcp_sub,
            host: None,
            _host: None,
            #[cfg(test)]
            shown: Default::default(),
        }
    }

    /// Switches to `cat` (clears the search).
    pub(crate) fn show_cat(&mut self, cat: Cat, window: &mut Window, cx: &mut Context<Self>) {
        self.cat = cat;
        self.query.clear();
        self.search.update(cx, |s, cx| s.set_value("", window, cx));
        self.entered(cat, cx);
        cx.notify();
    }

    /// `cat` was opened: About asks GitHub for the release notes when none are kept yet.
    fn entered(&self, cat: Cat, cx: &mut App) {
        if cat == Cat::About
            && let Some(u) = crate::update::entity(cx)
        {
            u.update(cx, |u, cx| u.ensure_notes(cx));
        }
    }

    pub fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn search_matches_every_word_in_any_order() {
        assert!(matches_query(
            "Row limit of new tabs Existing tabs keep their own limit",
            "limit"
        ));
        assert!(matches_query("Row limit of new tabs", "TABS row"));
        assert!(!matches_query("Row limit of new tabs", "row cap"));
        assert!(matches_query("anything", "   "));
    }

    #[::core::prelude::v1::test]
    fn about_is_in_the_nav() {
        let e = CATS
            .iter()
            .find(|c| c.0 == Cat::About)
            .expect("About entry");
        assert_eq!(e.1, "sp.cat_about");
        assert_eq!(CATS.iter().filter(|c| c.0 == Cat::About).count(), 1);
        for k in ["sp.cat_about", "sp.about_version", "sp.about_license"] {
            assert_ne!(t!(k), k, "missing string {k}");
        }
    }

    #[::core::prelude::v1::test]
    fn every_setting_is_listed_once() {
        for ctl in [
            Ctl::Language,
            Ctl::Theme,
            Ctl::Motion,
            Ctl::NewTabPos,
            Ctl::Material,
            Ctl::Translucency,
            Ctl::SpaceTint,
            Ctl::GridStripes,
            Ctl::RowLimit,
            Ctl::RowsCap,
            Ctl::PageIdle,
            Ctl::Count,
            Ctl::AutoPlan,
            Ctl::ConfirmNonprod,
            Ctl::FormatCase,
            Ctl::FormatIndent,
            Ctl::GitPath,
            Ctl::GitPull,
            Ctl::GitAutoFetch,
            Ctl::GitSecretScan,
        ] {
            assert_eq!(DEFS.iter().filter(|d| d.3 == ctl).count(), 1, "{ctl:?}");
        }
    }
}

/// Settings › About › Updates per kind of copy, rendered for real: the buttons
/// ([`render::update_buttons`]) and the rows a copy that updates itself gets.
#[cfg(test)]
mod about_update_tests {
    use super::*;
    use crate::update::{Dl, Offer, Updates};
    use gpui_kit::TestAppContext;
    use locus_core::update::update::Install;
    use locus_core::update::update_install::DlError;
    use std::path::PathBuf;
    // `super::*` brings GPUI's `test` macro; plain `#[test]` must stay Rust's.
    use std::prelude::v1::test;

    const NEWER: &str = "99.0.0";

    fn ready() -> Dl {
        Dl::Ready {
            version: NEWER.into(),
            path: PathBuf::from("x"),
        }
    }

    fn unsigned() -> Dl {
        Dl::Failed {
            version: NEWER.into(),
            err: DlError::Unsigned,
        }
    }

    /// Renders About with `u` as the app's updates; what it showed.
    fn shown(cx: &mut TestAppContext, u: Updates) -> Vec<&'static str> {
        cx.update(|cx| {
            gpui_kit::init(cx);
            u.set_global_for_test(cx);
        });
        let (page, vcx) = cx.add_window_view(SettingsPage::new);
        vcx.update(|window, cx| page.update(cx, |p, cx| p.show_cat(Cat::About, window, cx)));
        vcx.run_until_parked();
        vcx.update(|_, cx| page.read(cx).shown.borrow().clone())
    }

    const SELF_UPDATING: [Install; 3] =
        [Install::SingleExe, Install::PortableZip, Install::Installer];

    #[gpui_kit::test]
    fn up_to_date_shows_only_check_now(cx: &mut TestAppContext) {
        for k in SELF_UPDATING {
            let s = shown(cx, Updates::for_test(k, None, Dl::Idle));
            assert_eq!(s, ["upd-check", "row-auto-download", "row-beta"], "{k:?}");
        }
        let s = shown(cx, Updates::for_test(Install::Scoop, None, Dl::Idle));
        assert_eq!(s, ["upd-check"]);
    }

    #[gpui_kit::test]
    fn scoop_gets_the_command_and_no_download_rows(cx: &mut TestAppContext) {
        let s = shown(cx, Updates::for_test(Install::Scoop, Some(NEWER), ready()));
        assert_eq!(s, ["upd-copy", "upd-dismiss", "upd-check"]);
    }

    #[gpui_kit::test]
    fn installer_zip_and_single_exe_get_download_then_restart(cx: &mut TestAppContext) {
        for k in SELF_UPDATING {
            let rows = ["row-auto-download", "row-beta"];
            let s = shown(cx, Updates::for_test(k, Some(NEWER), Dl::Idle));
            assert_eq!(
                s,
                [
                    &["upd-get", "upd-open", "upd-dismiss", "upd-check"][..],
                    &rows
                ]
                .concat(),
                "{k:?}"
            );
            let s = shown(cx, Updates::for_test(k, Some(NEWER), ready()));
            assert_eq!(
                s,
                [
                    &["upd-restart", "upd-open", "upd-dismiss", "upd-check"][..],
                    &rows
                ]
                .concat(),
                "{k:?}"
            );
            let s = shown(cx, Updates::for_test(k, Some(NEWER), unsigned()));
            assert_eq!(
                s,
                [&["upd-open", "upd-dismiss", "upd-check"][..], &rows].concat(),
                "{k:?}"
            );
        }
    }

    /// The hero, support row and notes answer to "about", "star", "github" and "version"; the
    /// update rows to their own words only.
    #[gpui_kit::test]
    fn about_search_finds_hero_support_and_notes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            Updates::for_test(Install::Installer, None, Dl::Idle).set_global_for_test(cx);
        });
        let (page, vcx) = cx.add_window_view(SettingsPage::new);
        let count = |q: &str, cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|_, cx| page.update(cx, |p, cx| p.about_rows(q, cx).len()))
        };
        // Hero, support row, notes (+ the four update rows when they match).
        for q in ["about", "star", "github", "version", "issue", "STAR GitHub"] {
            assert!(count(q, vcx) >= 3, "{q:?} finds the hero and support row");
        }
        assert_eq!(count("beta", vcx), 4, "only the update rows");
        assert_eq!(count("zzz-nothing", vcx), 0);
    }
    #[test]
    fn buttons_per_offer() {
        use render::update_buttons as b;
        assert_eq!(b(Offer::Nothing, true), ["upd-check"]);
        assert_eq!(
            b(Offer::Command("scoop update locus"), false),
            ["upd-copy", "upd-check"]
        );
        assert_eq!(
            b(Offer::Download { retry: true }, false),
            ["upd-get", "upd-open", "upd-check"]
        );
        assert_eq!(b(Offer::Downloading, false), ["upd-open", "upd-check"]);
        assert_eq!(
            b(Offer::Restart, true),
            ["upd-restart", "upd-open", "upd-dismiss", "upd-check"]
        );
        assert_eq!(b(Offer::ByHand, false), ["upd-open", "upd-check"]);
    }
}
