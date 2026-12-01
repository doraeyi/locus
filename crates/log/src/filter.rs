//! Layered log filtering (`defaults` < `LOCUS_LOG`/`RUST_LOG` < `settings.json`).

use log::{Level, LevelFilter};
use parking_lot::RwLock;

/// Parsed filter rules for a single layer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    pub locus: Option<LevelFilter>,
    pub third_party: Option<LevelFilter>,
    pub rules: Vec<(Vec<String>, LevelFilter)>,
}

struct FilterState {
    defaults: Layer,
    env: Layer,
    settings: Layer,
    locus_level: LevelFilter,
    third_party_level: LevelFilter,
    // Sorted by path length descending; unique paths.
    rules: Vec<(Vec<String>, LevelFilter)>,
}

impl FilterState {
    fn new() -> Self {
        let defaults = default_layer();
        let mut s = Self {
            defaults,
            env: Layer::default(),
            settings: Layer::default(),
            locus_level: LevelFilter::Info,
            third_party_level: LevelFilter::Warn,
            rules: Vec::new(),
        };
        s.rebuild();
        s
    }

    fn rebuild(&mut self) {
        self.locus_level = self
            .settings
            .locus
            .or(self.env.locus)
            .or(self.defaults.locus)
            .unwrap_or(LevelFilter::Info);
        self.third_party_level = self
            .settings
            .third_party
            .or(self.env.third_party)
            .or(self.defaults.third_party)
            .unwrap_or(LevelFilter::Warn);

        let mut merged: Vec<(Vec<String>, LevelFilter)> = Vec::new();
        for layer in [&self.defaults, &self.env, &self.settings] {
            for (path, level) in &layer.rules {
                upsert_rule(&mut merged, path.clone(), *level);
            }
        }
        // Longer prefixes first so the first match is always the longest match.
        merged.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
        self.rules = merged;
    }

    fn max_level(&self) -> LevelFilter {
        self.rules
            .iter()
            .map(|(_, l)| *l)
            .fold(self.locus_level.max(self.third_party_level), |acc, l| {
                acc.max(l)
            })
    }

    fn enabled<'a>(&self, segments: impl Iterator<Item = &'a str> + Clone, level: Level) -> bool {
        let wanted = level.to_level_filter();
        for (path, rule_level) in &self.rules {
            if is_prefix(path, segments.clone()) {
                return wanted <= *rule_level;
            }
        }
        let mut segs = segments;
        let first = segs.next().unwrap_or("");
        let base = if is_locus_crate(first) {
            self.locus_level
        } else {
            self.third_party_level
        };
        wanted <= base
    }
}

static STATE: std::sync::LazyLock<RwLock<FilterState>> =
    std::sync::LazyLock::new(|| RwLock::new(FilterState::new()));

fn default_layer() -> Layer {
    Layer {
        locus: Some(LevelFilter::Info),
        third_party: Some(LevelFilter::Warn),
        rules: vec![
            (vec!["usvg".into()], LevelFilter::Error),
            (vec!["simplecss".into()], LevelFilter::Error),
        ],
    }
}

fn is_locus_crate(name: &str) -> bool {
    name == "app" || name == "er_diagram" || name.starts_with("locus_") || name.starts_with("db_")
}

fn is_prefix<'a>(prefix: &[String], mut target: impl Iterator<Item = &'a str>) -> bool {
    for p in prefix {
        match target.next() {
            Some(t) if t == p => {}
            _ => return false,
        }
    }
    true
}

fn upsert_rule(rules: &mut Vec<(Vec<String>, LevelFilter)>, path: Vec<String>, level: LevelFilter) {
    if let Some(existing) = rules.iter_mut().find(|(p, _)| *p == path) {
        existing.1 = level;
    } else {
        rules.push((path, level));
    }
}

fn parse_level(s: &str) -> Option<LevelFilter> {
    match s.trim().to_ascii_lowercase().as_str() {
        "trace" => Some(LevelFilter::Trace),
        "debug" => Some(LevelFilter::Debug),
        "info" => Some(LevelFilter::Info),
        "warn" => Some(LevelFilter::Warn),
        "error" => Some(LevelFilter::Error),
        "off" | "none" => Some(LevelFilter::Off),
        _ => None,
    }
}

fn parse_path(raw: &str) -> Result<Vec<String>, String> {
    if raw.is_empty() {
        return Err("empty target".into());
    }
    let mut segments = Vec::new();
    for colon_part in raw.split("::") {
        if colon_part.is_empty() {
            return Err(format!("empty segment in '{raw}'"));
        }
        for dot_part in colon_part.split('.') {
            let seg = dot_part.trim();
            if dot_part.is_empty() || seg.is_empty() {
                return Err(format!("empty segment in '{raw}'"));
            }
            if seg.contains(':') || seg.chars().any(char::is_whitespace) {
                return Err(format!("invalid target '{raw}'"));
            }
            segments.push(seg.to_string());
        }
    }
    Ok(segments)
}

/// Parses a `LOCUS_LOG` / `RUST_LOG` filter string into a [`Layer`] plus any
/// warnings for directives that could not be understood.
pub fn parse(spec: &str) -> (Layer, Vec<String>) {
    let mut layer = Layer::default();
    let mut warnings = Vec::new();

    for raw_part in spec.split(',') {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((k, v)) = part.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            let Some(level) = parse_level(val) else {
                warnings.push(format!("unknown log level '{val}' in '{part}'"));
                continue;
            };
            match key {
                "*" => layer.third_party = Some(level),
                "locus" => layer.locus = Some(level),
                _ => match parse_path(key) {
                    Ok(path) => upsert_rule(&mut layer.rules, path, level),
                    Err(e) => warnings.push(e),
                },
            }
        } else if let Some(level) = parse_level(part) {
            layer.locus = Some(level);
        } else if part == "*" {
            warnings.push("expected '*=level', got '*'".into());
        } else if part == "locus" {
            layer.locus = Some(LevelFilter::Trace);
        } else {
            match parse_path(part) {
                Ok(path) => upsert_rule(&mut layer.rules, path, LevelFilter::Trace),
                Err(e) => warnings.push(e),
            }
        }
    }

    (layer, warnings)
}

/// Reads `LOCUS_LOG` (falling back to `RUST_LOG`) into the env layer.
pub fn init_from_env() -> Vec<String> {
    let spec = std::env::var("LOCUS_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .unwrap_or_default();
    let (layer, warnings) = parse(&spec);
    let mut state = STATE.write();
    state.env = layer;
    state.rebuild();
    warnings
}

/// Replaces the settings layer from `"log"` entries in `settings.json`.
pub fn set_settings<'a>(entries: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<String> {
    let mut layer = Layer::default();
    let mut warnings = Vec::new();

    for (raw_k, raw_v) in entries {
        let key = raw_k.trim();
        let val = raw_v.trim();
        let Some(level) = parse_level(val) else {
            warnings.push(format!("unknown log level '{val}' for '{key}'"));
            continue;
        };
        match key {
            "*" => layer.third_party = Some(level),
            "locus" => layer.locus = Some(level),
            _ => match parse_path(key) {
                Ok(path) => upsert_rule(&mut layer.rules, path, level),
                Err(e) => warnings.push(e),
            },
        }
    }

    let mut state = STATE.write();
    state.settings = layer;
    state.rebuild();
    warnings
}

/// Updates `log::set_max_level` to the most verbose level currently active.
pub fn apply_max_level() {
    let max = STATE.read().max_level();
    log::set_max_level(max);
}

/// Returns whether a record with `segments` and `level` passes the active filters.
pub fn enabled<'a>(segments: impl Iterator<Item = &'a str> + Clone, level: Level) -> bool {
    STATE.read().enabled(segments, level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_bare_levels_and_aliases() {
        let (layer, warnings) = parse("DEBUG");
        assert!(warnings.is_empty());
        assert_eq!(layer.locus, Some(LevelFilter::Debug));
        assert_eq!(layer.third_party, None);
        assert!(layer.rules.is_empty());

        let (layer, warnings) = parse("none");
        assert!(warnings.is_empty());
        assert_eq!(layer.locus, Some(LevelFilter::Off));

        let (layer, warnings) = parse("locus=warn,*=error");
        assert!(warnings.is_empty());
        assert_eq!(layer.locus, Some(LevelFilter::Warn));
        assert_eq!(layer.third_party, Some(LevelFilter::Error));
    }

    #[test]
    fn parse_paths_dot_and_double_colon_equivalent() {
        let (a, wa) = parse("db_mysql.catalog=trace");
        let (b, wb) = parse("db_mysql::catalog=trace");
        assert!(wa.is_empty());
        assert!(wb.is_empty());
        assert_eq!(a.rules, b.rules);
        assert_eq!(
            a.rules,
            vec![(
                vec!["db_mysql".into(), "catalog".into()],
                LevelFilter::Trace
            )]
        );

        let (bare, w) = parse("locus_mcp::http");
        assert!(w.is_empty());
        assert_eq!(
            bare.rules,
            vec![(vec!["locus_mcp".into(), "http".into()], LevelFilter::Trace)]
        );
    }

    #[test]
    fn parse_collects_warnings_and_keeps_valid_rules() {
        let (layer, warnings) = parse("info, ,bad..path=debug,foo=bogus,*=warn,locus_mcp.=info");
        assert_eq!(warnings.len(), 3);
        assert_eq!(layer.locus, Some(LevelFilter::Info));
        assert_eq!(layer.third_party, Some(LevelFilter::Warn));
        assert!(layer.rules.is_empty());
    }

    #[test]
    fn precedence_and_prefix_matching() {
        let mut state = FilterState::new();
        let (env, w) = parse("info,locus_mcp=debug,db_mysql.catalog=warn");
        assert!(w.is_empty());
        state.env = env;
        state.settings = Layer {
            locus: None,
            third_party: Some(LevelFilter::Error),
            rules: vec![
                (
                    vec!["db_mysql".into(), "catalog".into()],
                    LevelFilter::Trace,
                ),
                (vec!["db_mysql".into()], LevelFilter::Off),
            ],
        };
        state.rebuild();

        // Longest prefix wins, and settings overrides env on equal keys.
        assert!(state.enabled("db_mysql::catalog::tables".split("::"), Level::Trace));
        assert!(!state.enabled("db_mysql::pool".split("::"), Level::Error));
        assert!(state.enabled("locus_mcp::server".split("::"), Level::Debug));
        assert!(!state.enabled("locus_mcp::server".split("::"), Level::Trace));

        // Locus vs third-party defaults and built-in rules.
        assert!(state.enabled("app::shell".split("::"), Level::Info));
        assert!(!state.enabled("app::shell".split("::"), Level::Debug));
        assert!(state.enabled("er_diagram::layout".split("::"), Level::Info));
        assert!(!state.enabled("ureq::agent".split("::"), Level::Warn));
        assert!(state.enabled("ureq::agent".split("::"), Level::Error));

        // Built-in noisy dep rule stays Error even if third_party becomes Info.
        state.settings.third_party = Some(LevelFilter::Info);
        state.rebuild();
        assert!(state.enabled("ureq::agent".split("::"), Level::Info));
        assert!(!state.enabled("usvg::parser".split("::"), Level::Warn));
        assert!(state.enabled("usvg::parser".split("::"), Level::Error));
    }
}
