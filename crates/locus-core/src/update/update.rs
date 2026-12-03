//! Update check: is there a newer release on GitHub than this build?
//!
//! Only looks and tells; nothing is downloaded or installed here.
//!
//! - Where: `api.github.com/repos/{REPO}/releases`. Without signing in the API allows 60
//!   requests an hour per address (shared by everyone behind one NAT), so on 403 / 429 the
//!   releases feed (`releases.atom`, a page, not the API) gives the same answer.
//! - Channel: stable releases only, or test versions (RCs, `0.2.0-rc.1`) too when
//!   `Settings::update_beta` is on (default: on for an RC build, off for a stable one).
//!   Versions compare by SemVer, so `0.2.0-rc.1` < `0.2.0`.
//! - When: after start, if the automatic check is on (`Settings::update_check`) and the last one
//!   is more than [`CHECK_EVERY`] ago; or by hand (Settings › About). `update.json` keeps the time
//!   and what was found, so a release found yesterday is still shown after a restart.
//! - How the copy was installed decides what to tell ([`Install`]): Scoop owns its copy, so its
//!   users get `scoop update`; the installer, the portable zip and the single exe are updated
//!   by Locus with the same kind of download (`update_install`).
//! - Requests carry only `User-Agent: Locus/<version>`; nothing about the user or the machine.

use semver::Version;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

const LOG: locus_log::Logger = locus_log::scoped!("update");

/// GitHub repository (owner/name) the releases come from.
pub const REPO: &str = "sao-coding/locus";
/// The running build: the release version (`LOCUS_VERSION`, set by release.yml, so an RC knows
/// it is `0.2.0-rc.1` and not `0.2.0`), else the `Cargo.toml` version (local builds).
pub const CURRENT: &str = match option_env!("LOCUS_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
/// Minimum time between two automatic checks.
pub const CHECK_EVERY: Duration = Duration::from_secs(20 * 60 * 60);
const TIMEOUT: Duration = Duration::from_secs(15);
const STATE_FILE: &str = "update.json";

/// A release newer than this build.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    /// Version without the `v`, e.g. `0.2.0` or `0.2.0-rc.1`.
    pub version: String,
    /// The release page.
    pub url: String,
}

impl Release {
    fn semver(&self) -> Option<Version> {
        Version::parse(&self.version).ok()
    }

    /// A test version (`0.2.0-rc.1`).
    pub fn is_prerelease(&self) -> bool {
        self.semver().is_some_and(|v| !v.pre.is_empty())
    }
}

/// Whether this build is itself a test version: then test versions are offered by default.
pub fn current_is_prerelease() -> bool {
    Version::parse(CURRENT).is_ok_and(|v| !v.pre.is_empty())
}

/// Which of the release downloads this copy is, so an update brings the same kind again.
///
/// Signals, first match wins:
/// - Scoop: `locus.exe` under a Scoop `apps` folder (Scoop's layout, not ours to change).
/// - Installer: `unins000.exe` next to `locus.exe`. Inno Setup writes it on every install
///   (winget runs the same setup), and neither the zip nor the single exe carries one.
/// - Single exe: the binary carries the embedded sidecar (the `embed-sidecar` build, known at
///   compile time; [`crate::connection::driver::has_embedded_sidecar`]) and no `sidecar.exe`
///   sits next to it.
/// - Portable zip: everything else, i.e. a build without the embedded sidecar (it needs the
///   `sidecar.exe` beside it), or a single exe someone put next to a `sidecar.exe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Install {
    /// `locus-<version>-windows-x64.exe`, the sidecar embedded: replaced by the same file.
    SingleExe,
    /// `locus-<version>-windows-x64-portable.zip`: `locus.exe` and `sidecar.exe` side by side,
    /// both replaced from the new zip.
    PortableZip,
    /// Inno Setup (`unins000.exe` next to the exe); the new setup runs silently.
    Installer,
    /// Scoop (`...\scoop\apps\...`): Scoop replaces the exe, Locus must not.
    Scoop,
}

impl Install {
    /// The running copy (decided once). Call it after the app handed over the embedded
    /// sidecar (`set_embedded_sidecar`, first thing in `main`).
    pub fn detect() -> Self {
        static FOUND: std::sync::OnceLock<Install> = std::sync::OnceLock::new();
        *FOUND.get_or_init(|| {
            let embedded = crate::connection::driver::has_embedded_sidecar();
            let Ok(exe) = std::env::current_exe() else {
                return if embedded {
                    Install::SingleExe
                } else {
                    Install::PortableZip
                };
            };
            let roots: Vec<PathBuf> = [
                &locus_settings::env::SCOOP,
                &locus_settings::env::SCOOP_GLOBAL,
            ]
            .iter()
            .filter_map(|v| locus_settings::env::os_string(v).map(PathBuf::from))
            .collect();
            Self::of(&exe, &roots, embedded)
        })
    }

    /// [`detect`](Self::detect) for `exe`; `scoop_roots` are custom Scoop folders
    /// (the `SCOOP` / `SCOOP_GLOBAL` variables), `embedded`: this build carries the sidecar.
    pub fn of(exe: &Path, scoop_roots: &[PathBuf], embedded: bool) -> Self {
        let path = exe.to_string_lossy().to_lowercase().replace('/', "\\");
        let in_root = scoop_roots.iter().any(|r| {
            let r = r.to_string_lossy().to_lowercase().replace('/', "\\");
            let r = r.trim_end_matches('\\');
            !r.is_empty() && path.starts_with(&format!("{r}\\apps\\"))
        });
        let beside = |name: &str| exe.parent().is_some_and(|d| d.join(name).is_file());
        if in_root || path.contains("\\scoop\\apps\\") {
            Install::Scoop
        } else if beside("unins000.exe") {
            Install::Installer
        } else if embedded && !beside("sidecar.exe") {
            Install::SingleExe
        } else {
            Install::PortableZip
        }
    }

    /// The command that updates this copy, when a package manager owns it.
    pub fn command(self) -> Option<&'static str> {
        match self {
            Install::Scoop => Some("scoop update locus"),
            Install::Installer | Install::SingleExe | Install::PortableZip => None,
        }
    }

    /// Locus replaces its own files (single exe, portable zip), so their folder must be
    /// writable; the installer and Scoop do it themselves.
    pub fn swaps_in_place(self) -> bool {
        matches!(self, Install::SingleExe | Install::PortableZip)
    }
}

/// What `update.json` keeps between runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    /// Unix seconds of the last finished check (successful or not).
    #[serde(default)]
    pub last_check: u64,
    /// Newest release the last successful check found (may be older than this build by now).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<Release>,
    /// Version whose prompt the user dismissed: no status bar hint for it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed: Option<String>,
}

impl State {
    pub fn load() -> Self {
        locus_settings::datafile::load_named::<State>(STATE_FILE).unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = locus_paths::data_dir().ok_or_else(|| {
            std::io::Error::other(
                "no data folder: APPDATA is not set and there is no portable data folder",
            )
        })?;
        std::fs::create_dir_all(&dir)?;
        locus_settings::write_atomic(&dir.join(STATE_FILE), &serde_json::to_vec_pretty(self)?)
    }

    /// Whether an automatic check is due at `now` (Unix seconds). A clock that went back
    /// counts as due.
    pub fn due(&self, now: u64) -> bool {
        now < self.last_check || now - self.last_check >= CHECK_EVERY.as_secs()
    }

    /// The release to offer: the one found, if it is newer than `current` (and not a test
    /// version when `beta` is off: one found before the switch was turned off).
    pub fn available(&self, current: &str, beta: bool) -> Option<&Release> {
        let cur = Version::parse(current).ok()?;
        self.found.as_ref().filter(|r| {
            r.semver()
                .is_some_and(|v| v > cur && (beta || v.pre.is_empty()))
        })
    }

    /// Whether the status bar should point at `r` (not dismissed).
    pub fn should_hint(&self, r: &Release) -> bool {
        self.dismissed.as_deref() != Some(r.version.as_str())
    }
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// One release as listed by the API or the feed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Listed {
    tag: String,
    url: String,
    /// Marked pre-release on GitHub (the feed doesn't say; the version's `-rc.N` still does).
    prerelease: bool,
}

/// The newest of `listed` that is newer than `current`; test versions only with `beta`.
fn pick(listed: &[Listed], current: &str, beta: bool) -> Option<Release> {
    let cur = Version::parse(current).ok()?;
    listed
        .iter()
        .filter_map(|l| {
            let v = Version::parse(l.tag.strip_prefix('v').unwrap_or(&l.tag)).ok()?;
            let pre = l.prerelease || !v.pre.is_empty();
            (v > cur && (beta || !pre)).then_some((v, l))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(v, l)| Release {
            version: v.to_string(),
            url: l.url.clone(),
        })
}

/// `GET /repos/{REPO}/releases`: drafts are left out.
fn parse_api(body: &str) -> Result<Vec<Listed>, String> {
    #[derive(Deserialize)]
    struct Item {
        tag_name: String,
        html_url: String,
        #[serde(default)]
        prerelease: bool,
        #[serde(default)]
        draft: bool,
    }
    let items: Vec<Item> =
        serde_json::from_str(body).map_err(|e| format!("unexpected answer from GitHub: {e}"))?;
    Ok(items
        .into_iter()
        .filter(|i| !i.draft)
        .map(|i| Listed {
            tag: i.tag_name,
            url: i.html_url,
            prerelease: i.prerelease,
        })
        .collect())
}

/// `releases.atom`: every entry links to `https://github.com/{REPO}/releases/tag/<tag>`.
fn parse_feed(body: &str) -> Vec<Listed> {
    let prefix = format!("https://github.com/{REPO}/releases/tag/");
    let mut out: Vec<Listed> = Vec::new();
    let mut rest = body;
    while let Some(i) = rest.find(&prefix) {
        let after = &rest[i + prefix.len()..];
        let end = after
            .find(|c: char| c == '"' || c == '<' || c.is_whitespace())
            .unwrap_or(after.len());
        let tag = &after[..end];
        if !tag.is_empty() && !out.iter().any(|l| l.tag == tag) {
            out.push(Listed {
                tag: tag.to_string(),
                url: format!("{prefix}{tag}"),
                prerelease: false,
            });
        }
        rest = &after[end..];
    }
    out
}

fn agent() -> ureq::Agent {
    agent_with(Some(TIMEOUT))
}

/// HTTP client for the update requests: native-tls with the Windows roots, the system proxy,
/// statuses as values. `timeout`: for the whole request (`None` for a download, which instead
/// gets connect and response timeouts).
pub(crate) fn agent_with(timeout: Option<Duration>) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .timeout_global(timeout)
        .timeout_connect(Some(TIMEOUT))
        .timeout_recv_response(Some(TIMEOUT * 2))
        .user_agent(format!("Locus/{CURRENT}"))
        .tls_config(tls)
        .http_status_as_error(false)
        .build()
        .into()
}

/// GET `url`: status and body.
pub(crate) fn get(agent: &ureq::Agent, url: &str, accept: &str) -> Result<(u16, String), String> {
    let mut r = agent
        .get(url)
        .header("Accept", accept)
        .call()
        .map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    let body = r
        .body_mut()
        .with_config()
        .limit(4 << 20)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    Ok((status, body))
}

/// Asks GitHub. `Ok(None)`: this build is the newest there is (test versions count only with
/// `beta`). Blocking (network): call it off the UI thread.
pub fn check(beta: bool) -> Result<Option<Release>, String> {
    let agent = agent();
    let api = format!("https://api.github.com/repos/{REPO}/releases?per_page=30");
    let listed = match get(&agent, &api, "application/vnd.github+json") {
        Ok((200, body)) => parse_api(&body)?,
        // 403 / 429: the hourly limit without signing in is used up; the feed has no limit.
        Ok((403 | 429, _)) => {
            locus_log::info!(LOG => "update check falling back to releases feed reason=rate_limit");
            feed(&agent)?
        }
        Ok((s, _)) => return Err(format!("GitHub answered {s}")),
        Err(e) => {
            locus_log::info!(LOG => "update check falling back to releases feed reason=api_error err={e}");
            feed(&agent).map_err(|_| e)?
        }
    };
    let found = pick(&listed, CURRENT, beta);
    match &found {
        Some(r) => {
            locus_log::info!(LOG => "update check found version={} beta={}", r.version, beta)
        }
        None => {
            locus_log::info!(LOG => "update check up_to_date current={} beta={}", CURRENT, beta)
        }
    }
    Ok(found)
}

fn feed(agent: &ureq::Agent) -> Result<Vec<Listed>, String> {
    let url = format!("https://github.com/{REPO}/releases.atom");
    match get(agent, &url, "application/atom+xml")? {
        (200, body) => Ok(parse_feed(&body)),
        (s, _) => Err(format!("GitHub answered {s}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(tag: &str, pre: bool) -> Listed {
        Listed {
            tag: tag.into(),
            url: format!("https://github.com/{REPO}/releases/tag/{tag}"),
            prerelease: pre,
        }
    }

    #[test]
    fn without_beta_only_stable_releases() {
        let listed = [
            l("v0.1.2", false),
            l("v0.1.3", false),
            l("v0.2.0-rc.1", true),
            l("v0.1.1", false),
        ];
        assert_eq!(pick(&listed, "0.1.2", false).unwrap().version, "0.1.3");
        assert_eq!(pick(&listed, "0.1.3", false), None);
        // A tag GitHub marks pre-release is skipped even without -rc.
        assert_eq!(pick(&[l("v0.1.4", true)], "0.1.3", false), None);
        // An RC build with beta off waits for the stable release.
        let listed = [l("v0.2.0-rc.2", true)];
        assert_eq!(pick(&listed, "0.2.0-rc.1", false), None);
        let listed = [l("v0.2.0-rc.2", true), l("v0.2.0", false)];
        assert_eq!(pick(&listed, "0.2.0-rc.1", false).unwrap().version, "0.2.0");
    }

    #[test]
    fn with_beta_test_versions_too() {
        let listed = [l("v0.2.0-rc.1", true), l("v0.2.0-rc.2", true)];
        assert_eq!(
            pick(&listed, "0.2.0-rc.1", true).unwrap().version,
            "0.2.0-rc.2"
        );
        // A stable build that opted in.
        assert_eq!(pick(&listed, "0.1.2", true).unwrap().version, "0.2.0-rc.2");
        let listed = [l("v0.2.0-rc.2", true), l("v0.2.0", false)];
        assert_eq!(pick(&listed, "0.2.0-rc.1", true).unwrap().version, "0.2.0");
    }

    #[test]
    fn odd_tags_are_ignored() {
        let listed = [l("nightly", false), l("v0.9", false), l("0.1.5", false)];
        let r = pick(&listed, "0.1.2", true).unwrap();
        assert_eq!(r.version, "0.1.5");
        assert!(r.url.ends_with("/releases/tag/0.1.5"));
    }

    #[test]
    fn api_answer_skips_drafts() {
        let body = r#"[
            {"tag_name":"v0.1.4","html_url":"https://github.com/sao-coding/locus/releases/tag/v0.1.4","prerelease":false,"draft":true},
            {"tag_name":"v0.1.3","html_url":"https://github.com/sao-coding/locus/releases/tag/v0.1.3","prerelease":false,"draft":false,"assets":[]}
        ]"#;
        let listed = parse_api(body).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(pick(&listed, "0.1.2", true).unwrap().version, "0.1.3");
        assert!(parse_api("{\"message\":\"API rate limit exceeded\"}").is_err());
    }

    #[test]
    fn feed_lists_each_tag_once() {
        let body = format!(
            r#"<feed><entry><id>tag:github.com,2008:Repository/1/v0.1.3</id>
            <link rel="alternate" type="text/html" href="https://github.com/{REPO}/releases/tag/v0.1.3"/>
            <content>see https://github.com/{REPO}/releases/tag/v0.1.3 for details</content></entry>
            <entry><link rel="alternate" href="https://github.com/{REPO}/releases/tag/v0.2.0-rc.1"/></entry></feed>"#
        );
        let listed = parse_feed(&body);
        assert_eq!(
            listed.iter().map(|l| l.tag.as_str()).collect::<Vec<_>>(),
            ["v0.1.3", "v0.2.0-rc.1"]
        );
        // The feed has no pre-release flag: the -rc version alone keeps it from beta-off copies.
        assert_eq!(pick(&listed, "0.1.2", false).unwrap().version, "0.1.3");
        assert_eq!(
            pick(&listed, "0.2.0-rc.0", true).unwrap().version,
            "0.2.0-rc.1"
        );
    }

    /// `LOCUS_VERSION` (release builds) may only add a pre-release suffix to Cargo.toml's.
    #[test]
    fn current_is_the_cargo_version_with_an_optional_suffix() {
        let v = Version::parse(CURRENT).unwrap();
        let cargo = Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
        assert_eq!(
            (v.major, v.minor, v.patch),
            (cargo.major, cargo.minor, cargo.patch)
        );
    }

    #[test]
    fn state_due_available_and_dismissed() {
        let mut s = State::default();
        assert!(s.due(1_000_000));
        s.last_check = 1_000_000;
        assert!(!s.due(1_000_000 + 3600));
        assert!(s.due(1_000_000 + CHECK_EVERY.as_secs()));
        assert!(s.due(999_000), "clock went back");

        s.found = Some(Release {
            version: "0.1.3".into(),
            url: "u".into(),
        });
        assert!(s.available("0.1.2", false).is_some());
        assert!(s.available("0.1.3", false).is_none(), "already updated");
        let r = s.available("0.1.2", false).cloned().unwrap();
        assert!(s.should_hint(&r));
        s.dismissed = Some("0.1.3".into());
        assert!(!s.should_hint(&r));
        // A test version found earlier is not offered once beta is turned off.
        let rc = s.found.replace(Release {
            version: "0.2.0-rc.1".into(),
            url: "u".into(),
        });
        assert!(s.available("0.1.2", true).is_some());
        assert!(s.available("0.1.2", false).is_none());
        s.found = rc;

        let json = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<State>(&json).unwrap(), s);
        assert_eq!(
            serde_json::from_str::<State>("{}").unwrap(),
            State::default()
        );
    }

    /// A folder holding `locus.exe` (never created: detection only looks at its neighbours),
    /// removed when dropped.
    struct Folder(PathBuf);

    impl Folder {
        fn new(rel: &str) -> Self {
            let root = std::env::temp_dir().join(format!("locus-kind-{}", std::process::id()));
            let d = root.join(rel);
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Folder(d)
        }

        fn exe(&self) -> PathBuf {
            self.0.join("locus.exe")
        }

        fn with(self, file: &str) -> Self {
            std::fs::write(self.0.join(file), b"").unwrap();
            self
        }

        /// The kind for the plain build and for the `embed-sidecar` build.
        fn kinds(&self) -> (Install, Install) {
            (
                Install::of(&self.exe(), &[], false),
                Install::of(&self.exe(), &[], true),
            )
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // One test per flavour.

    #[test]
    fn scoop_by_its_apps_folder() {
        for embedded in [false, true] {
            assert_eq!(
                Install::of(
                    Path::new(r"C:\Users\me\scoop\apps\locus\current\locus.exe"),
                    &[],
                    embedded
                ),
                Install::Scoop
            );
        }
        // Forward slashes and another case are the same path.
        assert_eq!(
            Install::of(
                Path::new("C:/Users/me/Scoop/Apps/locus/current/locus.exe"),
                &[],
                true
            ),
            Install::Scoop
        );
        // A custom root (`SCOOP` / `SCOOP_GLOBAL`), any case, with or without the slash.
        for root in [r"D:\Tools\", r"d:\tools"] {
            assert_eq!(
                Install::of(
                    Path::new(r"D:\tools\apps\locus\0.1.2\locus.exe"),
                    &[PathBuf::from(root)],
                    true
                ),
                Install::Scoop
            );
        }
        // An empty root matches nothing.
        assert_eq!(
            Install::of(Path::new(r"D:\apps\locus.exe"), &[PathBuf::new()], true),
            Install::SingleExe
        );
    }

    #[test]
    fn installer_by_its_uninstaller() {
        let f = Folder::new("installer")
            .with("unins000.exe")
            .with("sidecar.exe");
        assert_eq!(f.kinds(), (Install::Installer, Install::Installer));
    }

    #[test]
    fn single_exe_is_the_embedded_build_alone() {
        let f = Folder::new("single");
        assert_eq!(f.kinds().1, Install::SingleExe);
    }

    #[test]
    fn portable_zip_is_the_plain_build_with_its_sidecar() {
        let f = Folder::new("zip").with("sidecar.exe");
        assert_eq!(f.kinds().0, Install::PortableZip);
    }

    // Edge cases.

    #[test]
    fn scoop_wins_over_an_uninstaller_in_its_folder() {
        let f = Folder::new(r"scoop\apps\locus\current")
            .with("unins000.exe")
            .with("sidecar.exe");
        assert_eq!(f.kinds(), (Install::Scoop, Install::Scoop));
    }

    #[test]
    fn single_exe_build_beside_a_sidecar_is_treated_as_the_zip() {
        // Someone dropped the single exe into a zip folder: updating from the zip keeps the
        // folder consistent (and drops the embedded copy).
        let f = Folder::new("single-in-zip").with("sidecar.exe");
        assert_eq!(f.kinds(), (Install::PortableZip, Install::PortableZip));
    }

    #[test]
    fn plain_build_alone_is_the_zip_kind() {
        // The zip's locus.exe whose sidecar.exe was deleted, or a dev build: the zip update
        // brings the sidecar back.
        let f = Folder::new("plain-alone");
        assert_eq!(f.kinds().0, Install::PortableZip);
    }

    #[test]
    fn other_files_named_like_markers_do_not_count() {
        // A folder named unins000.exe, or an uninstaller of another number, is not ours.
        let f = Folder::new("not-markers");
        std::fs::create_dir_all(f.0.join("unins000.exe")).unwrap();
        std::fs::create_dir_all(f.0.join("sidecar.exe")).unwrap();
        std::fs::write(f.0.join("unins001.exe"), b"").unwrap();
        assert_eq!(f.kinds(), (Install::PortableZip, Install::SingleExe));
    }

    #[test]
    fn unicode_and_space_paths() {
        let f = Folder::new("Program Files\\Locus 測試 ünï").with("unins000.exe");
        assert_eq!(f.kinds(), (Install::Installer, Install::Installer));
        let f = Folder::new("My Apps\\Locus 便攜 ü").with("sidecar.exe");
        assert_eq!(f.kinds(), (Install::PortableZip, Install::PortableZip));
        let f = Folder::new("Téléchargements 下載");
        assert_eq!(f.kinds(), (Install::PortableZip, Install::SingleExe));
        // Scoop under a user name with spaces and non-ASCII letters; a custom root likewise,
        // compared without case (Ü vs ü).
        assert_eq!(
            Install::of(
                Path::new(r"C:\Users\Jürgen Ö 用户\scoop\apps\locus\current\locus.exe"),
                &[],
                true
            ),
            Install::Scoop
        );
        assert_eq!(
            Install::of(
                Path::new(r"E:\Werkzeug Ü\apps\locus\1.0.0\locus.exe"),
                &[PathBuf::from(r"e:\werkzeug ü")],
                false
            ),
            Install::Scoop
        );
    }

    #[test]
    fn who_updates_each_kind() {
        assert_eq!(Install::Scoop.command(), Some("scoop update locus"));
        for k in [Install::SingleExe, Install::PortableZip, Install::Installer] {
            assert_eq!(k.command(), None, "{k:?}");
        }
        assert!(Install::SingleExe.swaps_in_place() && Install::PortableZip.swaps_in_place());
        assert!(!Install::Installer.swaps_in_place() && !Install::Scoop.swaps_in_place());
    }
    /// Real request to GitHub: `cargo test -p locus-core -- --ignored update_check_live`.
    #[test]
    #[ignore = "network"]
    fn update_check_live() {
        let r = check(true);
        println!("{r:?}");
        assert!(r.is_ok(), "{r:?}");
    }

    /// The fallback when the API limit is used up: `-- --ignored update_feed_live`.
    #[test]
    #[ignore = "network"]
    fn update_feed_live() {
        let listed = feed(&agent()).unwrap();
        println!("{listed:?}");
        assert!(listed.iter().any(|l| l.tag == "v0.1.0"), "{listed:?}");
        assert!(pick(&listed, "0.0.1", false).is_some());
    }
}
