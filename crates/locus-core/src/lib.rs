//! Locus logic without GPUI. The `app` crate (locus.exe) holds the
//! views; everything here is plain Rust and unit-tested without a window.
//!
//! Strings come from `crates/app/locales` (the same files the app embeds);
//! the language is the process-wide `rust_i18n::set_locale` the app sets.
//!
//! Modules are grouped into one-way dependency layers. A layer may depend on
//! folders to its left, but never folders to its right:
//! `util` -> `grid` -> `connection` -> `query` ->
//! `redis` / `data_io` / `workspace` / `update`.
//! The right-hand folders are peers and must not depend on one another.

rust_i18n::i18n!("../app/locales", fallback = "en");

pub mod config_adapter;
#[cfg(test)]
mod datafile_tests;
mod locale_keys;

pub mod connection;
pub mod data_io;
pub mod grid;
pub mod query;
pub mod redis;
pub mod update;
pub mod util;
pub mod workspace;

#[cfg(test)]
mod dependency_order_test {
    use std::fs;
    use std::path::Path;

    const RANK: &[(&str, usize)] = &[
        ("util", 0),
        ("grid", 1),
        ("connection", 2),
        ("query", 3),
        ("redis", 4),
        ("data_io", 5),
        ("workspace", 6),
        ("update", 7),
    ];

    fn rank(folder: &str) -> Option<usize> {
        RANK.iter()
            .find_map(|(name, rank)| (*name == folder).then_some(*rank))
    }

    fn refs(path: &Path) -> Vec<String> {
        let text = fs::read_to_string(path).unwrap();
        fn first_ident(text: &str) -> Option<String> {
            let ident: String = text
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            (!ident.is_empty()).then_some(ident)
        }

        fn grouped_refs(group: &str, refs: &mut Vec<String>) {
            let mut depth = 0;
            let mut start = 0;
            for (index, ch) in group.char_indices() {
                match ch {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    ',' if depth == 0 => {
                        if let Some(target) = first_ident(&group[start..index]) {
                            refs.push(target);
                        }
                        start = index + ch.len_utf8();
                    }
                    _ => {}
                }
            }
            if let Some(target) = first_ident(&group[start..]) {
                refs.push(target);
            }
        }

        let mut refs = Vec::new();
        for (start, _) in text.match_indices("crate::") {
            let tail = text[start + "crate::".len()..].trim_start();
            if let Some(group) = tail.strip_prefix('{') {
                let mut depth = 1;
                for (end, ch) in group.char_indices() {
                    match ch {
                        '{' => depth += 1,
                        '}' => {
                            depth -= 1;
                            if depth == 0 {
                                grouped_refs(&group[..end], &mut refs);
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            } else if let Some(target) = first_ident(tail) {
                refs.push(target);
            }
        }
        refs
    }

    #[test]
    fn locus_core_folders_are_in_one_way_order() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut violations = Vec::new();

        fn visit(dir: &Path, violations: &mut Vec<String>, src: &Path) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    visit(&path, violations, src);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let relative = path.strip_prefix(src).unwrap();
                    let source_folder = relative
                        .components()
                        .next()
                        .and_then(|part| part.as_os_str().to_str());
                    let Some(source_folder) = source_folder.filter(|name| rank(name).is_some())
                    else {
                        continue;
                    };
                    let source_rank = rank(source_folder).unwrap();
                    for target in refs(&path) {
                        if let Some(target_rank) = rank(&target)
                            && (target_rank > source_rank
                                || (target_rank >= 4
                                    && source_rank >= 4
                                    && target_rank != source_rank))
                        {
                            violations.push(format!(
                                "{} -> {} ({} -> {})",
                                relative.display(),
                                target,
                                source_folder,
                                target
                            ));
                        }
                    }
                }
            }
        }

        visit(&src, &mut violations, &src);
        assert!(
            violations.is_empty(),
            "locus-core dependency violations:\n{}",
            violations.join("\n")
        );
    }
}
