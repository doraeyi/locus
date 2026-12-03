//! Product environment variables and typed accessors.

use std::ffi::OsString;
use std::str::FromStr;

pub struct EnvVar {
    pub name: &'static str,
    pub value_type: &'static str,
    pub default: &'static str,
    pub doc: &'static str,
    pub dev_only: bool,
    pub documentation_only: bool,
}

macro_rules! env_var {
    ($name:ident, $env:literal, $ty:literal, $default:literal, $doc:literal, $dev:literal) => {
        pub const $name: EnvVar = EnvVar {
            name: $env,
            value_type: $ty,
            default: $default,
            doc: $doc,
            dev_only: $dev,
            documentation_only: false,
        };
    };
}

env_var!(
    LANG,
    "LOCUS_LANG",
    "string",
    "system/settings language",
    "Overrides the interface language.",
    false
);
env_var!(
    THEME,
    "LOCUS_THEME",
    "string",
    "system appearance",
    "Pins the interface theme to light or dark.",
    false
);
env_var!(
    GLASS,
    "LOCUS_GLASS",
    "flag/string",
    "unset",
    "Enables the experimental glass surface; value debug enables diagnostics.",
    false
);
env_var!(
    SIDECAR,
    "LOCUS_SIDECAR",
    "path",
    "automatic discovery",
    "Uses this sidecar executable before automatic discovery.",
    false
);
env_var!(
    SYNTAX_LIMIT,
    "LOCUS_SYNTAX_LIMIT",
    "usize",
    "1048576",
    "Maximum SQL buffer size parsed for syntax highlighting.",
    false
);
env_var!(
    KEYLOG,
    "LOCUS_KEYLOG",
    "path",
    "unset",
    "Appends key events to this file in dev builds.",
    true
);
env_var!(
    DEMO_ENV,
    "LOCUS_DEMO_ENV",
    "string",
    "unset",
    "Sets the environment label for the dev demo connection.",
    true
);
env_var!(
    UNLOCK_SECS,
    "LOCUS_UNLOCK_SECS",
    "u64",
    "900",
    "Shortens the timed Production unlock in dev builds; cannot exceed 900 seconds.",
    true
);
env_var!(
    MCP_TOKEN,
    "LOCUS_MCP_TOKEN",
    "string",
    "unset",
    "Provides a non-persisted MCP token for dev builds.",
    true
);
env_var!(
    BENCH_DSN,
    "BENCH_DSN",
    "string",
    "unset",
    "Database DSN for dev UI benchmark scenes.",
    true
);
env_var!(
    BENCH_TRACE,
    "BENCH_TRACE",
    "flag",
    "unset",
    "Prints benchmark stream-run timing in dev builds.",
    true
);
env_var!(
    BENCH_DUMP,
    "BENCH_DUMP",
    "path",
    "unset",
    "Writes benchmark frame samples to this path in dev builds.",
    true
);
env_var!(
    BENCH_WARMUP,
    "BENCH_WARMUP",
    "usize",
    "120 frames",
    "Number of warm-up frames in dev UI benchmarks.",
    true
);
env_var!(
    BENCH_FRAMES,
    "BENCH_FRAMES",
    "usize",
    "900 frames",
    "Number of measured frames in dev UI benchmarks.",
    true
);
env_var!(
    SCOOP,
    "SCOOP",
    "path",
    "unset",
    "Optional Scoop root used to identify package-managed installs.",
    false
);
env_var!(
    SCOOP_GLOBAL,
    "SCOOP_GLOBAL",
    "path",
    "unset",
    "Optional global Scoop root used to identify package-managed installs.",
    false
);
pub const GODEBUG: EnvVar = EnvVar {
    name: "GODEBUG",
    value_type: "string",
    default: "unset",
    doc: "Passed through to the sidecar process when set.",
    dev_only: false,
    documentation_only: true,
};

/// Lower-layer variables are listed for discoverability but read by their owning crates.
pub const DATA_DIR: EnvVar = EnvVar {
    name: "LOCUS_DATA_DIR",
    value_type: "path",
    default: "<exe>\\data if present, else %APPDATA%\\Locus",
    doc: "Relocates user data files; owned and read by locus-paths.",
    dev_only: false,
    documentation_only: true,
};
pub const LOCUS_LOG: EnvVar = EnvVar {
    name: "LOCUS_LOG",
    value_type: "filter string",
    default: "info for Locus, warn for dependencies",
    doc: "Sets log filters; owned and read by locus-log.",
    dev_only: false,
    documentation_only: true,
};
pub const RUST_LOG: EnvVar = EnvVar {
    name: "RUST_LOG",
    value_type: "filter string",
    default: "ignored when LOCUS_LOG is set",
    doc: "Fallback log filter; owned and read by locus-log.",
    dev_only: false,
    documentation_only: true,
};

pub const ALL: &[&EnvVar] = &[
    &LANG,
    &THEME,
    &GLASS,
    &SIDECAR,
    &SYNTAX_LIMIT,
    &KEYLOG,
    &DEMO_ENV,
    &UNLOCK_SECS,
    &MCP_TOKEN,
    &BENCH_DSN,
    &BENCH_TRACE,
    &BENCH_DUMP,
    &BENCH_WARMUP,
    &BENCH_FRAMES,
    &SCOOP,
    &SCOOP_GLOBAL,
    &GODEBUG,
    &DATA_DIR,
    &LOCUS_LOG,
    &RUST_LOG,
];

/// Reads a string variable, treating an empty value as unset.
pub fn string(v: &EnvVar) -> Option<String> {
    raw_string(v).filter(|s| !s.is_empty())
}

/// Reads the exact string value, including an empty value.
pub fn raw_string(v: &EnvVar) -> Option<String> {
    std::env::var(v.name).ok()
}

/// Reads a flag whose presence is true except for the explicit false spellings.
pub fn flag(v: &EnvVar) -> bool {
    flag_value(raw_string(v).as_deref())
}

fn flag_value(value: Option<&str>) -> bool {
    value.is_some_and(|s| !s.eq_ignore_ascii_case("false") && s != "0")
}

/// Reads a typed value without changing the environment string's whitespace.
pub fn parse<T: FromStr>(v: &EnvVar) -> Option<T> {
    string(v)?.parse().ok()
}

/// Reads an OS-native value, preserving non-Unicode paths.
pub fn os_string(v: &EnvVar) -> Option<OsString> {
    std::env::var_os(v.name)
}

/// Whether a non-flag variable exists, including an empty value; flag values
/// are checked for their enabled state.
pub fn is_set(v: &EnvVar) -> bool {
    if matches!(v.value_type, "flag" | "flag/string") {
        flag(v)
    } else {
        os_string(v).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_names_are_unique_and_documented() {
        let mut names = HashSet::new();
        for var in ALL {
            assert!(names.insert(var.name), "duplicate env var: {}", var.name);
            assert!(!var.doc.trim().is_empty(), "missing doc: {}", var.name);
        }
    }

    #[test]
    fn flag_false_spellings_are_disabled() {
        assert!(!flag_value(None));
        assert!(!flag_value(Some("0")));
        assert!(!flag_value(Some("false")));
        assert!(!flag_value(Some("FALSE")));
        assert!(flag_value(Some("1")));
        assert!(flag_value(Some("debug")));
    }
}
