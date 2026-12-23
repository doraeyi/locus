//! Settings › About: the hero (logo, name, version and its badge, licence), the support row
//! (star, repository, report an issue), the update rows, and the notes of the newest release.
use super::*;
use crate::shell::bar_text;
use crate::update::{Badge, NotesView};
use gpui_kit::component::text::TextView;

/// Tallest the release notes card grows before it scrolls.
const NOTES_MAX_H: f32 = 280.;
/// Words the hero and support row also answer to, whatever the language of the page.
const KEYWORDS: &str = "about star github version issue bug report release notes changelog";

fn repo_url() -> String {
    format!("https://github.com/{}", locus_core::update::update::REPO)
}

impl SettingsPage {
    /// Rows of About, filtered by the search text: hero, support row, update rows, notes.
    pub(super) fn about_rows(&self, q: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let searching = !q.is_empty();
        let mut rows = Vec::new();
        let (name, tag) = (t!("sp.about_name").into_owned(), t!("sp.about_tagline"));
        let (lv, ll) = (t!("sp.about_version").into_owned(), t!("sp.about_license"));
        let (support, star) = (t!("sp.about_support"), t!("sp.about_star"));
        let (report, notes) = (t!("sp.about_report"), t!("sp.about_notes_current"));
        let hay = format!(
            "{name} {tag} {lv} {ll} {support} {star} {report} {notes} {KEYWORDS} {}",
            Self::cat_name(Cat::About)
        );
        let updates = crate::update::entity(cx);
        if !searching || matches_query(&hay, q) {
            rows.push(self.hero(&name, &tag, &ll, updates.as_ref(), cx));
            rows.push(self.support_row(cx));
        }

        let (lu, la) = (t!("upd.label").into_owned(), t!("upd.auto").into_owned());
        let la_d = t!("upd.auto_note").into_owned();
        let (ld, ld_d) = (
            t!("upd.auto_download").into_owned(),
            t!("upd.auto_download_note").into_owned(),
        );
        let (lb, lb_d) = (
            t!("upd.beta").into_owned(),
            t!("upd.beta_note").into_owned(),
        );
        let hay = format!(
            "{lu} {la} {la_d} {ld} {ld_d} {lb} {lb_d} {}",
            Self::cat_name(Cat::About)
        );
        if let Some(u) = updates
            .as_ref()
            .filter(|_| !searching || matches_query(&hay, q))
        {
            // Scoop updates its own copy: no automatic download, no test versions.
            let self_updating = u.read(cx).can_install();
            #[cfg(test)]
            self.shown.borrow_mut().clear();
            rows.push(self.update_row(u, lu, cx));
            let ctl = self.controls(Ctl::UpdateCheck, cx);
            rows.push(self.row(2003, la, la_d, ctl, cx));
            if self_updating {
                #[cfg(test)]
                self.shown
                    .borrow_mut()
                    .extend(["row-auto-download", "row-beta"]);
                let ctl = self.controls(Ctl::UpdateDownload, cx);
                rows.push(self.row(2004, ld, ld_d, ctl, cx));
                let ctl = self.controls(Ctl::UpdateBeta, cx);
                rows.push(self.row(2005, lb, lb_d, ctl, cx));
            }
        }

        let cat = Self::cat_name(Cat::About);
        if !searching || matches_query(&format!("{KEYWORDS} {notes} {cat}"), q) {
            rows.push(self.notes_section(updates.as_ref(), cx));
        }
        rows
    }

    /// Logo, name, tagline, then the version pill with its badge, and the licence.
    fn hero(
        &self,
        name: &str,
        tag: &str,
        license: &str,
        updates: Option<&Entity<crate::update::Updates>>,
        cx: &App,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let badge = updates.map_or(Badge::Unknown, |u| u.read(cx).badge());
        let pill = |id: &'static str, text: String, fg: Hsla, bg: Hsla| {
            h_flex()
                .id(id)
                .h(px(H_BADGE))
                .px(px(S4))
                .items_center()
                .rounded(px(R_SM))
                .bg(bg)
                .text_color(fg)
                .child(bar_text(text, TX_XS, cx))
                .test_support()
        };
        let version = pill(
            "about-version",
            format!("v{}", locus_core::update::update::CURRENT),
            t.tx2,
            t.hv,
        );
        let badge = match badge {
            Badge::Unknown => None,
            Badge::UpToDate => Some(pill(
                "about-badge",
                t!("sp.about_badge_latest").into_owned(),
                t.grn_text,
                t.grn.opacity(0.14),
            )),
            Badge::Update(v) => Some(pill(
                "about-badge",
                t!("sp.about_badge_update", v = v).into_owned(),
                t.acc_text,
                t.acc.opacity(0.14),
            )),
        };
        h_flex()
            .id("about-hero")
            .w_full()
            .gap(px(S6))
            .py(px(S6))
            .items_start()
            .child(
                div()
                    .id("about-logo")
                    .flex_none()
                    .child(crate::shell::icons::mark(56.))
                    .test_support(),
            )
            .child(
                v_flex()
                    .gap(px(S1))
                    .child(
                        div()
                            .text_size(text_rem(TX_LG))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.tx1)
                            .child(name.to_string()),
                    )
                    .child(div().text_color(t.tx3).child(tag.to_string()))
                    .child(
                        h_flex()
                            .id("about-version-line")
                            .mt(px(S3))
                            .gap(px(S4))
                            .items_center()
                            .child(version)
                            .children(badge)
                            .test_support(),
                    )
                    .child(
                        div()
                            .mt(px(S2))
                            .text_size(text_rem(TX_XS))
                            .text_color(t.tx3)
                            .child(format!("{license} · AGPL-3.0-only")),
                    ),
            )
            .test_support()
            .into_any_element()
    }

    /// "Enjoying Locus?" and the three buttons that open GitHub in the browser.
    fn support_row(&self, cx: &App) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let repo = repo_url();
        let (star, home, issues) = (
            repo.clone(),
            repo.clone(),
            format!("{repo}/issues/new/choose"),
        );
        h_flex()
            .id("about-support")
            .w_full()
            .py(px(S5))
            .gap(px(S7))
            .items_center()
            .justify_between()
            .border_t_1()
            .border_b_1()
            .border_color(t.ln)
            .child(
                div()
                    .id("about-support-text")
                    .flex_1()
                    .min_w_0()
                    .text_color(t.tx2)
                    .child(t!("sp.about_support").into_owned())
                    .test_support(),
            )
            .child(
                h_flex()
                    .id("about-support-buttons")
                    .flex_none()
                    .gap(px(S3))
                    .items_center()
                    .child(
                        btn::secondary("about-star")
                            .icon(crate::shell::icons::icon("star"))
                            .label(t!("sp.about_star").into_owned())
                            .on_click(move |_, _, cx| cx.open_url(&star)),
                    )
                    .child(
                        btn::ghost("about-github")
                            .label(t!("sp.about_github").into_owned())
                            .on_click(move |_, _, cx| cx.open_url(&home)),
                    )
                    .child(
                        btn::ghost("about-issues")
                            .label(t!("sp.about_report").into_owned())
                            .on_click(move |_, _, cx| cx.open_url(&issues)),
                    )
                    .test_support(),
            )
            .test_support()
            .into_any_element()
    }

    /// "What's new in vX.Y.Z": the notes of the newest release in a scrolling card, or why
    /// there are none; "View on GitHub" opens the release page.
    fn notes_section(
        &self,
        updates: Option<&Entity<crate::update::Updates>>,
        cx: &App,
    ) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let view = updates.map_or(NotesView::Offline, |u| u.read(cx).notes_view());
        let latest = match &view {
            NotesView::Text(l) | NotesView::Empty(Some(l)) => Some(l.clone()),
            _ => None,
        };
        let title = match &latest {
            Some(l) if l.is_current(locus_core::update::update::CURRENT) => {
                t!("sp.about_notes_current").into_owned()
            }
            Some(l) => t!("sp.about_notes_latest", v = l.version.clone()).into_owned(),
            None => t!("sp.about_notes_unknown").into_owned(),
        };
        let url = latest
            .as_ref()
            .map_or_else(|| format!("{}/releases", repo_url()), |l| l.url.clone());
        let date = latest.as_ref().and_then(|l| l.date.clone());

        let message = |text: String| {
            div()
                .id("about-notes-message")
                .p(px(S6))
                .text_color(t.tx3)
                .child(text)
                .test_support()
                .into_any_element()
        };
        let body: AnyElement = match view {
            NotesView::Text(l) => {
                let md = l.notes().unwrap_or_default().to_string();
                div()
                    .relative()
                    .child(
                        div()
                            .id("about-notes-scroll")
                            .max_h(px(NOTES_MAX_H))
                            .overflow_y_scroll()
                            .track_scroll(&self.notes_scroll)
                            .p(px(S6))
                            .text_size(text_rem(TX_BASE))
                            .child(TextView::markdown("about-notes-md", md))
                            .test_support(),
                    )
                    .vertical_scrollbar(&self.notes_scroll)
                    .into_any_element()
            }
            NotesView::Empty(_) => message(t!("sp.about_notes_none").into_owned()),
            NotesView::Loading => message(t!("sp.about_notes_loading").into_owned()),
            NotesView::Offline => message(t!("sp.about_notes_offline").into_owned()),
        };

        v_flex()
            .id("about-notes")
            .w_full()
            .mt(px(S7))
            .gap(px(S5))
            .child(
                h_flex()
                    .id("about-notes-head")
                    .gap(px(S5))
                    .items_center()
                    .child(
                        div()
                            .text_size(text_rem(TX_MD))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.tx1)
                            .child(title),
                    )
                    .children(date.map(|d| {
                        div()
                            .text_size(text_rem(TX_SM))
                            .text_color(t.tx3)
                            .child(t!("sp.about_notes_date", date = d).into_owned())
                    }))
                    .child(div().flex_1())
                    .child(
                        btn::ghost("about-notes-open")
                            .compact()
                            .icon(crate::shell::icons::icon("external-link"))
                            .label(t!("sp.about_notes_open").into_owned())
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .test_support(),
            )
            .child(
                div()
                    .id("about-notes-card")
                    .w_full()
                    .overflow_hidden()
                    .rounded(px(R_MD))
                    .border_1()
                    .border_color(t.ln)
                    .child(body)
                    .test_support(),
            )
            .test_support()
            .into_any_element()
    }
}
