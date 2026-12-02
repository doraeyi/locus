//! Conversions from persisted settings to types owned by locus-core dependencies.

/// SQL formatting options configured by the user.
pub fn format_options(settings: &locus_settings::Settings) -> db_core::format::FormatOptions {
    db_core::format::FormatOptions {
        uppercase_keywords: settings.format_uppercase.unwrap_or(true),
        indent: match settings.format_indent {
            Some(2) => 2,
            _ => 4,
        },
    }
}
