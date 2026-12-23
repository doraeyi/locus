//! `<data folder>\settings.json` and the language choice.

use crate::datafile;
use serde::{Deserialize, Serialize};

pub const LANGUAGES: &[&str] = &["en", "zh-TW", "zh-CN", "ja"];

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Settings {
    /// Interface language; missing = the operating-system language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// "light", "dark" or "system" (default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    /// Row limit of new tabs; 0 = unlimited; missing = 100,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_limit: Option<u64>,
    /// Interface font size in pixels; read it with `ui_font_size()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    /// Interface font family; missing = automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ui_font: Option<String>,
    /// SQL editor font family; missing = automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_font: Option<String>,
    /// SQL editor font size in pixels; missing = the interface size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_font_size: Option<f32>,
    /// Draw `!=`, `<>`, `>=` as one sign when the editor font can (default off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_ligatures: Option<bool>,
    /// Result grid font family; missing = the interface font.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_font: Option<String>,
    /// Result grid font size in pixels; missing = one below the interface size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_font_size: Option<f32>,
    /// Share (0..1) of a query pane the editor takes, as last dragged; missing = default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub editor_split: Option<f32>,
    /// Rows a result may keep in memory; 0 = no cap; missing = 1,000,000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rows: Option<u64>,
    /// Minutes a paused (paged) query keeps its server cursor; missing = 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_idle_minutes: Option<u64>,
    /// Turn transitions off.
    #[serde(default)]
    pub reduce_motion: bool,
    /// Do not count the rows of a paused query in the background.
    #[serde(default)]
    pub no_count: bool,
    /// Do not produce the query plan automatically after a SELECT.
    #[serde(default)]
    pub no_auto_plan: bool,
    /// Window material, one of [`MATERIALS`]; missing = the best one the system can show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// How much more see-through than the default the sidebar and title bar are (0, 0.1, 0.2, 0.3); old files hold 0.15..0.75, see `migrate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translucency: Option<f32>,
    /// Strength of the Space colour in the window background (0..2, default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_tint: Option<f32>,
    /// Ask before a write on a non-Production connection (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_nonprod_writes: Option<bool>,
    /// Format SQL: upper-case keywords (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_uppercase: Option<bool>,
    /// Format SQL: spaces per indent level, 2 or 4 (default 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format_indent: Option<u8>,
    /// Production connections open query tabs in Manual transaction mode (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prod_manual_tx: Option<bool>,
    /// Minutes an open Manual transaction may sit idle before a warning; 0 = never; missing = 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tx_idle_minutes: Option<u64>,
    /// Where a newly opened tab goes in the tab list: "bottom" (default, after the
    /// others) or "top" (before them, below the pinned tabs); read it with
    /// `new_tabs_on_top()`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_tab_position: Option<String>,
    /// Alternate the tone of odd and even result rows (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_stripes: Option<bool>,
    /// Look for a new release on GitHub after start (default on); see `update`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_check: Option<bool>,
    /// Download a release found in the background, ready to install on restart (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_download: Option<bool>,
    /// Offer test versions (RCs) too; missing = whether this build is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_beta: Option<bool>,
    /// Parameters (`:name`, `?`, ...) ask for values before a run (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param_enabled: Option<bool>,
    /// `:name` is a parameter (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param_colon: Option<bool>,
    /// `@name` is a parameter on the engines where it is not native (default off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param_at: Option<bool>,
    /// `$name` is a parameter on the engines where it is not native (default off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param_dollar: Option<bool>,
    /// Anonymous `?` is a parameter (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub param_anon: Option<bool>,
    /// Built-in MCP server on 127.0.0.1 (default off).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mcp_enabled: bool,
    /// Its port; missing = [`MCP_DEFAULT_PORT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_port: Option<u16>,
    /// Git panel (Settings › Git).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<GitSettings>,
    /// Per-scope log levels (same keys as `LOCUS_LOG`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<std::collections::BTreeMap<String, String>>,
}

/// Settings › Git. A missing field means its default.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq, Debug)]
pub struct GitSettings {
    /// Path of the git executable; empty or missing = `git` from PATH.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// "ff-only" (default), "rebase" or "merge".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pull: Option<String>,
    /// Minutes between background fetches; 0 or missing = off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_fetch_minutes: Option<u64>,
    /// Warn before committing what looks like a credential (default on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_scan: Option<bool>,
}

impl Settings {
    pub fn git_path(&self) -> String {
        self.git
            .as_ref()
            .and_then(|g| g.path.clone())
            .unwrap_or_default()
    }

    pub fn git_pull(&self) -> String {
        self.git
            .as_ref()
            .and_then(|g| g.pull.clone())
            .unwrap_or_else(|| "ff-only".into())
    }

    pub fn git_auto_fetch_minutes(&self) -> u64 {
        self.git
            .as_ref()
            .and_then(|g| g.auto_fetch_minutes)
            .unwrap_or(0)
    }

    pub fn git_secret_scan(&self) -> bool {
        self.git
            .as_ref()
            .and_then(|g| g.secret_scan)
            .unwrap_or(true)
    }

    pub fn git_mut(&mut self) -> &mut GitSettings {
        self.git.get_or_insert_with(Default::default)
    }
}

/// Port of the MCP server unless the user picks another.
pub const MCP_DEFAULT_PORT: u16 = 7781;

impl Settings {
    /// Whether the automatic update check is on (missing = on).
    pub fn update_check(&self) -> bool {
        self.update_check.unwrap_or(true)
    }

    /// Whether a release found is downloaded by itself (missing = on).
    pub fn update_download(&self) -> bool {
        self.update_download.unwrap_or(true)
    }

    /// Whether test versions (RCs) are offered (missing = on for an RC build, off otherwise).
    pub fn update_beta(&self, current_is_prerelease: bool) -> bool {
        self.update_beta.unwrap_or(current_is_prerelease)
    }
}

impl Settings {
    pub fn load() -> Self {
        datafile::load_named::<Settings>("settings.json")
            .map(|mut s| {
                s.migrate();
                s
            })
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = locus_paths::data_dir().ok_or_else(|| {
            std::io::Error::other(
                "no data folder: APPDATA is not set and there is no portable data folder",
            )
        })?;
        std::fs::create_dir_all(&dir)?;
        write_atomic(
            &dir.join("settings.json"),
            &serde_json::to_vec_pretty(self)?,
        )
    }
}

/// Write to a temp file and rename, so a crash never leaves half a file.
/// Refuses a file that was unreadable at start-up (see `datafile`).
pub fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    if datafile::is_blocked(path) {
        return Err(datafile::refused(path));
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// Maps the OS locale (`zh-TW`, `zh-Hant-HK`, `en-US`, ...) to a supported
/// language. Traditional Chinese (`zh-TW`, `zh-HK`, `zh-MO`, `zh-Hant*`) gets
/// `zh-TW`, every other Chinese (`zh-CN`, `zh-SG`, `zh-Hans*`, plain `zh`) gets
/// `zh-CN`, Japanese (`ja`, `ja-JP`) gets `ja`, everything else `en`.
pub fn system_language() -> &'static str {
    let loc = sys_locale::get_locale().unwrap_or_default();
    pick_language(&loc)
}

fn pick_language(loc: &str) -> &'static str {
    let l = loc.to_ascii_lowercase().replace('_', "-");
    let zh = l == "zh" || l.starts_with("zh-");
    if l == "ja" || l.starts_with("ja-") {
        "ja"
    } else if !zh {
        "en"
    } else if l.contains("hans") {
        "zh-CN"
    } else if l.contains("hant") || l.contains("-tw") || l.contains("-hk") || l.contains("-mo") {
        "zh-TW"
    } else {
        "zh-CN"
    }
}

pub fn normalize(lang: &str) -> &'static str {
    LANGUAGES
        .iter()
        .copied()
        .find(|l| l.eq_ignore_ascii_case(lang))
        .unwrap_or_else(|| pick_language(lang))
}

/// Writes a user file through a temp file in the same folder, so a failed
/// write never leaves half a file.
pub fn write_file(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("wbtmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

impl Settings {
    /// Row limit for new tabs (`None` = unlimited).
    pub fn default_limit(&self) -> Option<u64> {
        match self.row_limit {
            None => Some(crate::DEFAULT_ROW_LIMIT),
            Some(0) => None,
            Some(n) => Some(n),
        }
    }
}

impl Settings {
    /// Rows kept per query before it is stopped (`u64::MAX` = no cap).
    pub fn rows_cap(&self) -> u64 {
        match self.max_rows {
            None => 1_000_000,
            Some(0) => u64::MAX,
            Some(n) => n,
        }
    }

    pub fn page_idle(&self) -> std::time::Duration {
        std::time::Duration::from_secs(60 * self.page_idle_minutes.unwrap_or(10).max(1))
    }
}

/// Interface font size unless the user picks another.
pub const UI_FONT_SIZE: f32 = 14.0;
/// Interface font sizes that fit the layout.
pub const UI_FONT_SIZES: std::ops::RangeInclusive<f32> = 12.0..=16.0;
/// Editor font sizes.
pub const EDITOR_FONT_SIZES: std::ops::RangeInclusive<f32> = 10.0..=32.0;
/// Result grid font sizes.
pub const GRID_FONT_SIZES: std::ops::RangeInclusive<f32> = 10.0..=24.0;

/// `size` kept inside `range`; `or` when it is missing or not a number.
fn font_size_in(size: Option<f32>, or: f32, range: std::ops::RangeInclusive<f32>) -> f32 {
    size.filter(|s| s.is_finite())
        .unwrap_or(or)
        .clamp(*range.start(), *range.end())
}

impl Settings {
    /// Interface font size in use. The file keeps what it holds, also a size out of range.
    pub fn ui_font_size(&self) -> f32 {
        font_size_in(self.font_size, UI_FONT_SIZE, UI_FONT_SIZES)
    }

    /// Editor font size in use.
    pub fn editor_font_size(&self) -> f32 {
        font_size_in(
            self.editor_font_size,
            self.ui_font_size(),
            EDITOR_FONT_SIZES,
        )
    }

    /// Result grid font size in use.
    pub fn grid_font_size(&self) -> f32 {
        font_size_in(
            self.grid_font_size,
            self.ui_font_size() - 1.0,
            GRID_FONT_SIZES,
        )
    }

    /// Whether the editor draws ligatures.
    pub fn editor_ligatures(&self) -> bool {
        self.editor_ligatures.unwrap_or(false)
    }
}

/// Choices of the translucency setting: how much more see-through than the default.
pub const TRANSLUCENCY_CHOICES: [f32; 4] = [0.0, 0.1, 0.2, 0.3];

/// Nearest choice; a tie goes to the lower (more readable) one. Maps the old
/// 0.15 / 0.35 / 0.55 / 0.75 values to 0.1 / 0.3 / 0.3 / 0.3.
pub fn snap_translucency(v: f32) -> f32 {
    let mut best = TRANSLUCENCY_CHOICES[0];
    for c in TRANSLUCENCY_CHOICES {
        if (c - v).abs() < (best - v).abs() - 1e-6 {
            best = c;
        }
    }
    best
}

/// Window materials in the order of the setting.
pub const MATERIALS: [&str; 4] = ["mica", "blur", "mica_alt", "opaque"];

/// Alpha of the window gradient (sidebar, title bar, gutter) for a material:
/// dark .78 blur / .82 mica, light .82 / .86, minus the translucency choice.
/// Opaque = 1. Everything else in the window is opaque whatever this says.
pub fn glass_alpha(material: &str, dark: bool, translucency: f32) -> f32 {
    let base = match (material, dark) {
        ("opaque", _) => return 1.0,
        ("blur", true) => 0.78,
        ("blur", false) => 0.82,
        (_, true) => 0.82,
        (_, false) => 0.86,
    };
    (base - snap_translucency(translucency)).clamp(0.4, 1.0)
}

impl Settings {
    /// Translucency choice in use (missing = 0, old values migrated).
    pub fn translucency_value(&self) -> f32 {
        snap_translucency(self.translucency.unwrap_or(0.0))
    }

    /// Rewrites old saved values to the current choices (done by `load`).
    pub fn migrate(&mut self) {
        if let Some(t) = self.translucency {
            self.translucency = Some(snap_translucency(t));
        }
    }
}

impl Settings {
    /// "Space tint" setting: 0 = none, 1 = the mockup's gradient, 2 = double.
    pub fn space_tint(&self) -> f32 {
        self.space_tint.unwrap_or(1.0).clamp(0.0, 2.0)
    }
}

impl Settings {
    /// New tabs open at the top of the tab list (missing or unknown = bottom).
    pub fn new_tabs_on_top(&self) -> bool {
        self.new_tab_position.as_deref() == Some("top")
    }
}

impl Settings {
    /// Zebra striping of the result grid.
    pub fn grid_stripes(&self) -> bool {
        self.grid_stripes.unwrap_or(true)
    }
}

impl Settings {
    /// "Confirm writes on non-Production connections" (Production always confirms).
    pub fn confirm_nonprod(&self) -> bool {
        self.confirm_nonprod_writes.unwrap_or(true)
    }

    pub fn prod_manual_tx(&self) -> bool {
        self.prod_manual_tx.unwrap_or(true)
    }

    /// Zero = no idle warning.
    pub fn tx_idle(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.tx_idle_minutes.unwrap_or(10) * 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locales() {
        assert_eq!(pick_language("zh-TW"), "zh-TW");
        assert_eq!(pick_language("zh-Hant-HK"), "zh-TW");
        for l in [
            "zh-CN",
            "zh_CN",
            "zh-SG",
            "zh-Hans",
            "zh-Hans-CN",
            "zh-Hans-HK",
            "zh",
        ] {
            assert_eq!(pick_language(l), "zh-CN", "{l}");
        }
        for l in ["zh-TW", "zh-HK", "zh-MO", "zh-Hant", "zh-Hant-TW", "zh_TW"] {
            assert_eq!(pick_language(l), "zh-TW", "{l}");
        }
        for l in ["en-US", "en", "", "zhuang", "jam"] {
            assert_eq!(pick_language(l), "en", "{l}");
        }
        for l in ["ja", "ja-JP", "ja_JP", "JA"] {
            assert_eq!(pick_language(l), "ja", "{l}");
        }
        assert_eq!(normalize("JA"), "ja");
        assert_eq!(normalize("ZH-tw"), "zh-TW");
        assert_eq!(normalize("zh-cn"), "zh-CN");
    }

    #[test]
    fn font_sizes_follow_the_interface_and_stay_in_range() {
        let s = Settings::default();
        assert_eq!(
            (s.ui_font_size(), s.editor_font_size(), s.grid_font_size()),
            (14.0, 14.0, 13.0)
        );
        assert!(!serde_json::to_string(&s).unwrap().contains("font"));
        // A file from before the three places: one size for all.
        let old: Settings = serde_json::from_str(r#"{"font_size":13}"#).unwrap();
        assert_eq!(
            (
                old.ui_font_size(),
                old.editor_font_size(),
                old.grid_font_size()
            ),
            (13.0, 13.0, 12.0)
        );
        let far: Settings =
            serde_json::from_str(r#"{"font_size":18,"editor_font_size":99,"grid_font_size":2}"#)
                .unwrap();
        assert_eq!(
            (
                far.ui_font_size(),
                far.editor_font_size(),
                far.grid_font_size()
            ),
            (16.0, 32.0, 10.0)
        );
        assert_eq!(far.font_size, Some(18.0));
    }

    #[test]
    fn new_tab_position_round_trips_and_defaults_to_bottom() {
        let s = Settings::default();
        assert!(!s.new_tabs_on_top());
        // The default writes nothing, so old files and new ones read the same.
        assert!(
            !serde_json::to_string(&s)
                .unwrap()
                .contains("new_tab_position")
        );
        let top: Settings = serde_json::from_str(r#"{"new_tab_position":"top"}"#).unwrap();
        assert!(top.new_tabs_on_top());
        let back: Settings = serde_json::from_str(&serde_json::to_string(&top).unwrap()).unwrap();
        assert!(back.new_tabs_on_top());
        for other in [
            r#"{"new_tab_position":"bottom"}"#,
            r#"{"new_tab_position":"sideways"}"#,
            "{}",
        ] {
            let s: Settings = serde_json::from_str(other).unwrap();
            assert!(!s.new_tabs_on_top(), "{other}");
        }
    }

    #[test]
    fn translucency_migration() {
        assert_eq!(snap_translucency(0.15), 0.1);
        assert_eq!(snap_translucency(0.35), 0.3);
        assert_eq!(snap_translucency(0.55), 0.3);
        assert_eq!(snap_translucency(0.75), 0.3);
        assert_eq!(snap_translucency(0.0), 0.0);
        assert_eq!(snap_translucency(0.2), 0.2);
        let mut s: Settings =
            serde_json::from_str(r#"{"material":"blur","translucency":0.55}"#).unwrap();
        s.migrate();
        assert_eq!(s.translucency, Some(0.3));
        assert_eq!(s.material.as_deref(), Some("blur"));
    }

    #[test]
    fn glass_alphas() {
        assert_eq!(glass_alpha("opaque", true, 0.3), 1.0);
        assert!((glass_alpha("mica", true, 0.0) - 0.82).abs() < 1e-6);
        assert!((glass_alpha("blur", false, 0.0) - 0.82).abs() < 1e-6);
        assert!((glass_alpha("mica_alt", false, 0.1) - 0.76).abs() < 1e-6);
        assert!((glass_alpha("blur", true, 0.3) - 0.48).abs() < 1e-6);
    }
}

#[cfg(test)]
mod stripe_tests {
    use super::*;

    #[test]
    fn grid_stripes_default_on_and_round_trip() {
        assert!(Settings::default().grid_stripes());
        let off = Settings {
            grid_stripes: Some(false),
            ..Default::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&off).unwrap()).unwrap();
        assert!(!back.grid_stripes());
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(old.grid_stripes());
    }
}

#[cfg(test)]
mod editor_split_tests {
    use super::*;

    #[test]
    fn editor_split_round_trips_and_is_absent_by_default() {
        assert_eq!(Settings::default().editor_split, None);
        let s = Settings {
            editor_split: Some(0.4),
            ..Default::default()
        };
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.editor_split, Some(0.4));
        assert!(
            !serde_json::to_string(&Settings::default())
                .unwrap()
                .contains("editor_split")
        );
    }
}
