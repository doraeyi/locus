//! App glyphs: vendored Lucide icons (https://lucide.dev, ISC licence, lucide-static
//! 0.468.0) in `assets/lucide/`, served under `app/<name>.svg` next to gpui-kit's own
//! icon set. GPUI draws an SVG as a mask tinted with the text colour, so
//! `currentColor` only shapes the mask. The names are ours; each file is the Lucide
//! icon that fits (e.g. `gear` = `settings`, `warn` = `triangle-alert`).

use gpui_kit::component::Icon;
use gpui_kit::*;
use std::borrow::Cow;

macro_rules! glyphs {
    ($($n:literal),* $(,)?) => {
        &[$(($n, include_str!(concat!("../assets/lucide/", $n, ".svg")))),*]
    };
}

const GLYPHS: &[(&str, &str)] = glyphs![
    "analysis",
    "arrow-down-to-line",
    "arrow-up-to-line",
    "database",
    "layers",
    "eye",
    "table-properties",
    "list-ordered",
    "square-function",
    "workflow",
    "zap",
    "shapes",
    "puzzle",
    "users",
    "package",
    "calendar-clock",
    "bar-chart",
    "message",
    "caret-down",
    "case-sensitive",
    "case-sensitive",
    "check",
    "dot",
    "chevron-down",
    "chevron-up",
    "chevron-down",
    "chevron-up",
    "chevron-right",
    "close",
    "copy",
    "db",
    "ddl",
    "download",
    "explain",
    "external-link",
    "filter",
    "folder",
    "format",
    "gear",
    "history",
    "info",
    "key-round",
    "link",
    "lock",
    "map",
    "maximize",
    "minus",
    "monitor",
    "moon",
    "more",
    "panel-right",
    "pencil",
    "play",
    "plus",
    "pull",
    "push",
    "query",
    "refresh",
    "replace",
    "replace-all",
    "replace",
    "replace-all",
    "restore",
    "save",
    "schema",
    "script",
    "search",
    "sidebar",
    "stop",
    "sun",
    "square",
    "star",
    "table",
    "trash",
    "unlock",
    "warn",
    "x",
    // Git panel.
    "git-branch",
    "git-commit",
    "cloud-download",
    "undo",
];

/// gpui-kit's assets plus the glyphs above under `app/<name>.svg`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path
            .strip_prefix("app/")
            .and_then(|p| p.strip_suffix(".svg"))
        {
            return Ok(GLYPHS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, s)| Cow::Borrowed(s.as_bytes())));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

/// An app glyph as an icon.
pub fn icon(name: &str) -> Icon {
    Icon::default().path(SharedString::from(format!("app/{name}.svg")))
}
