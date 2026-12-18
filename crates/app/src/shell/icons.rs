//! App glyphs: vendored Lucide icons (https://lucide.dev, ISC licence, lucide-static
//! 0.468.0) in `assets/lucide/`, served under `app/<name>.svg` next to gpui-kit's own
//! icon set. GPUI draws an SVG as a mask tinted with the text colour, so
//! `currentColor` only shapes the mask. The names are ours; each file is the Lucide
//! icon that fits (e.g. `gear` = `settings`, `warn` = `triangle-alert`).

use gpui_kit::component::Icon;
use gpui_kit::*;
use locus_core::connection::store::DbKind;
use std::borrow::Cow;

macro_rules! glyphs {
    ($($n:literal),* $(,)?) => {
        &[$(($n, include_str!(concat!("../../assets/lucide/", $n, ".svg")))),*]
    };
}

const GLYPHS: &[(&str, &str)] = glyphs![
    "analysis",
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

/// The glyph of a database object kind: group folders, leaf rows and palette results.
pub fn object_glyph(kind: locus_core::connection::db::DbObjectKind) -> &'static str {
    use locus_core::connection::db::DbObjectKind as K;
    match kind {
        K::Table => "table",
        K::View => "eye",
        K::MaterializedView => "table-properties",
        K::Index => "key-round",
        K::Sequence => "list-ordered",
        K::Function => "square-function",
        K::Procedure => "workflow",
        K::Package => "package",
        K::Trigger => "zap",
        K::Event => "calendar-clock",
        K::Synonym => "link",
        K::Type => "shapes",
        K::Extension => "puzzle",
        _ => "script",
    }
}

/// [`object_glyph`] as an icon.
pub fn object_icon(kind: locus_core::connection::db::DbObjectKind) -> Icon {
    icon(object_glyph(kind))
}

/// Database engine logos in `assets/db/` (Simple Icons, CC0-1.0; MySQL from devicon, MIT),
/// served under `db/<name>.svg`: one-path marks, tinted like the glyphs. Oracle and SQL
/// Server have none and keep their text badge (sources and trademarks: `assets/db/LICENSE`).
const DB_LOGOS: &[(&str, &str)] = &[
    ("mysql", include_str!("../../assets/db/mysql.svg")),
    ("mariadb", include_str!("../../assets/db/mariadb.svg")),
    ("postgresql", include_str!("../../assets/db/postgresql.svg")),
    ("sqlite", include_str!("../../assets/db/sqlite.svg")),
    ("redis", include_str!("../../assets/db/redis.svg")),
];

/// Logo name of an engine (`MariaDB` once the server said so), `None` for the engines
/// that keep their text badge.
pub fn db_logo(kind: DbKind, mariadb: bool) -> Option<&'static str> {
    match kind {
        DbKind::Mysql if mariadb => Some("mariadb"),
        DbKind::Mysql => Some("mysql"),
        DbKind::Postgres => Some("postgresql"),
        DbKind::Sqlite => Some("sqlite"),
        DbKind::Redis => Some("redis"),
        DbKind::Oracle | DbKind::SqlServer => None,
    }
}

/// A logo of [`DB_LOGOS`] as an icon.
pub fn db_logo_icon(name: &str) -> Icon {
    Icon::default().path(SharedString::from(format!("db/{name}.svg")))
}

/// The engine mark inside a chip: the logo at `size` px (tinted with the text colour), or
/// `fallback` text for an engine without one.
pub fn engine_mark(kind: DbKind, mariadb: bool, size: f32, fallback: &'static str) -> AnyElement {
    match db_logo(kind, mariadb) {
        Some(name) => div()
            .id("engine-logo")
            .flex_none()
            .size(px(size))
            .flex()
            .items_center()
            .justify_center()
            .child(db_logo_icon(name).size(px(size)))
            .test_support()
            .into_any_element(),
        None => fallback.into_any_element(),
    }
}

/// The Locus mark (colour, gradients). A GPUI `svg()` is a one-colour mask, so the mark is
/// drawn with `img()`: resvg rasterises it once and the image cache keeps it.
const MARK: &str = include_str!("../../assets/mark.svg");

/// gpui-kit's assets plus the glyphs above under `app/<name>.svg`.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == "brand/mark.svg" {
            return Ok(Some(Cow::Borrowed(MARK.as_bytes())));
        }
        if let Some(name) = path
            .strip_prefix("db/")
            .and_then(|p| p.strip_suffix(".svg"))
        {
            return Ok(DB_LOGOS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, s)| Cow::Borrowed(s.as_bytes())));
        }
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

    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

/// An app glyph as an icon.
pub fn icon(name: &str) -> Icon {
    Icon::default().path(SharedString::from(format!("app/{name}.svg")))
}

/// The Locus mark, `h` px tall (the SVG is 232 x 212).
pub fn mark(h: f32) -> gpui::Img {
    gpui::img("brand/mark.svg")
        .w(gpui::px(h * 232. / 212.))
        .h(gpui::px(h))
        .flex_none()
}

#[cfg(test)]
mod tests {
    use super::{AppAssets, db_logo};
    use gpui_kit::AssetSource as _;
    use locus_core::connection::store::DbKind;

    /// Every engine with a logo is served under `db/<name>.svg` as a one-path SVG (GPUI
    /// tints it as a mask); Oracle and SQL Server have none and keep their text badge.
    #[test]
    fn engine_logos_are_served_and_oracle_sql_server_keep_the_badge() {
        use locus_core::connection::engine::specs;
        for spec in specs() {
            for maria in [false, true] {
                let Some(name) = db_logo(spec.kind, maria) else {
                    assert!(matches!(spec.kind, DbKind::Oracle | DbKind::SqlServer));
                    continue;
                };
                let svg = AppAssets
                    .load(&format!("db/{name}.svg"))
                    .unwrap()
                    .unwrap_or_else(|| panic!("db/{name}.svg is served"));
                let svg = std::str::from_utf8(&svg).unwrap();
                assert_eq!(svg.matches("<path").count(), 1, "{name}: one path");
                assert!(svg.starts_with("<svg"), "{name}: an SVG");
            }
        }
        assert_eq!(db_logo(DbKind::Mysql, true), Some("mariadb"));
        assert_eq!(db_logo(DbKind::Oracle, false), None);
        assert_eq!(db_logo(DbKind::SqlServer, false), None);
    }
}
