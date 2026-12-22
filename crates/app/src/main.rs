#![windows_subsystem = "windows"]
//! Locus: database client shell.
//!
//! `locus.exe` starts the product. `locus.exe <scene> [fixtures-dir]`
//! starts the same shell in bench mode for the local regression harness (see `dev/bench.rs`).

rust_i18n::i18n!("locales", fallback = "en");

mod activity;
mod connections;
#[cfg(feature = "dev")]
mod dev;
mod diagram;
mod git;
mod history;
mod import;
mod mcp;
mod palette;
mod panels;
mod prod;
mod query;
mod redis;
mod results;
mod routines;
mod saved;
mod settings;
mod shell;
mod structure;
mod update;
mod viewer;

pub(crate) use locus_ui as ui;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use shell::Locus;
use std::time::Instant;

const LOG: locus_log::Logger = locus_log::default_logger!();

fn attach_console() {
    // The exe is a GUI app; in bench mode the harness reads stdout through a
    // pipe, which works without a console. When started from a terminal,
    // attach to it so the lines are visible there too.
    // SAFETY: `AttachConsole` takes no pointers; failing (no parent console) is harmless.
    unsafe {
        windows_sys::Win32::System::Console::AttachConsole(
            windows_sys::Win32::System::Console::ATTACH_PARENT_PROCESS,
        );
    }
}

/// `sidecar.exe` as built into the single-file exe (`embed-sidecar`, copied to `OUT_DIR` by
/// build.rs); empty in every other build.
#[cfg(feature = "embed-sidecar")]
const EMBEDDED_SIDECAR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sidecar.bin"));
#[cfg(not(feature = "embed-sidecar"))]
const EMBEDDED_SIDECAR: &[u8] = &[];

fn main() {
    locus_log::install_panic_hook(locus_paths::crash_log_file());
    // Only the single-file release exe carries sidecar.exe. It is unpacked when the sidecar is
    // first needed, and only if no sidecar.exe sits next to locus.exe. Empty: ignored.
    locus_core::connection::driver::set_embedded_sidecar(EMBEDDED_SIDECAR);
    let t0 = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    // Bench scenes exist only in `--features dev` builds.
    #[cfg(feature = "dev")]
    let scene = args
        .get(1)
        .filter(|a| dev::bench::SCENES.contains(&a.as_str()))
        .cloned();
    #[cfg(not(feature = "dev"))]
    let scene: Option<String> = None;
    #[cfg(feature = "dev")]
    let fixtures = args.get(2).cloned().unwrap_or_else(|| "../fixtures".into());
    #[cfg(not(feature = "dev"))]
    let _ = &args;
    if scene.is_some() {
        attach_console();
    }
    // Started by the updater (`update::Updates::install_pending`, or the installer with pid 0):
    // let the version that just quit finish first.
    let after_update = match args.get(1).map(String::as_str) {
        Some("--after-update") => {
            let pid = args.get(2).and_then(|p| p.parse().ok()).unwrap_or(0);
            update::wait_for_previous(pid);
            true
        }
        _ => false,
    };

    locus_log::init(locus_log::Options {
        file: locus_paths::log_file(),
        rotated: locus_paths::old_log_file(),
        stderr: scene.is_some(),
    });
    let mode = scene.as_deref().unwrap_or("window");
    locus_log::info!(
        LOG => "locus {} starting mode={} max_level={} (override with LOCUS_LOG)",
        locus_core::update::update::CURRENT,
        mode,
        log::max_level()
    );
    match locus_paths::portable() {
        locus_paths::Portable::On(d) => {
            locus_log::info!(LOG => "portable mode: data in {}", d.display())
        }
        locus_paths::Portable::Unwritable(d) => locus_log::warn!(
            LOG => "portable data folder {} is not writable; using AppData", d.display()
        ),
        locus_paths::Portable::Off => {}
    }
    let settings = locus_settings::Settings::load();
    let lang = match locus_settings::env::raw_string(&locus_settings::env::LANG) {
        Some(l) => locus_settings::normalize(&l),
        None if scene.is_some() => locus_settings::system_language(),
        None => settings
            .language
            .as_deref()
            .map(locus_settings::normalize)
            .unwrap_or_else(locus_settings::system_language),
    };
    rust_i18n::set_locale(lang);

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("db-driver")
        .enable_all()
        .build()
        .expect("tokio runtime");
    let handle = rt.handle().clone();

    #[cfg(feature = "dev")]
    let (initial_sql, extra, load_ms) = match &scene {
        Some(s) => dev::bench::initial_sql(s, &fixtures),
        None => (
            "SELECT * FROM student_real;".to_string(),
            String::new(),
            0.0,
        ),
    };
    #[cfg(not(feature = "dev"))]
    let initial_sql = "SELECT * FROM student_real;".to_string();

    gpui_kit::application()
        .with_assets(shell::icons::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            ui::menu::init(cx);
            shell::style::watch_menus(cx);
            settings::init(settings, cx);
            // After gpui_kit::init: at the same context depth the later binding wins.
            let keymap_errors = shell::keymap::init(cx);
            gpui_kit::component::set_locale(lang);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let mut opts = TitleBar::window_options();
            opts.window_bounds = Some(WindowBounds::Windowed(bounds));
            opts.window_min_size = Some(size(px(720.), px(480.)));
            if let Some(tb) = &mut opts.titlebar {
                tb.title = Some(rust_i18n::t!("app.title").to_string().into());
            }
            let persist = matches!(scene.as_deref(), Some("demo" | "history-type"))
                && locus_paths::data_dir_override_is_set();
            let store = if scene.is_some() {
                locus_core::connection::store::Store::Memory {
                    passwords: Vec::new(),
                    persist,
                }
            } else {
                locus_core::connection::store::Store::Disk
            };
            #[cfg(feature = "dev")]
            let scene2 = scene.clone();
            let (_, wb) = gpui_kit::open_window(opts, cx, move |window, cx| {
                shell::apply_theme(window, cx);
                cx.new(|cx| Locus::new(store, handle, &initial_sql, window, cx))
            })
            .expect("open window");
            #[cfg(not(feature = "dev"))]
            let _ = (&wb, t0);
            // Data files that could not be read were kept as .bad-*.json (see locus_settings::datafile).
            if !keymap_errors.is_empty() {
                shell::toast::show(
                    rust_i18n::t!("keymap.invalid", n = keymap_errors.len()).to_string(),
                    cx,
                );
            }
            for n in locus_settings::datafile::take_notices() {
                shell::toast::show(
                    rust_i18n::t!("dataerr.datafile", file = n.file, backup = n.backup).to_string(),
                    cx,
                );
            }
            // A `data` folder next to locus.exe that cannot be written to: AppData is used instead.
            if let Some(dir) = locus_paths::portable_fallback() {
                shell::toast::show(
                    rust_i18n::t!("dataerr.portable_readonly", dir = dir.display()).to_string(),
                    cx,
                );
            }
            if after_update {
                shell::toast::show(
                    rust_i18n::t!("upd.updated", v = locus_core::update::update::CURRENT)
                        .to_string(),
                    cx,
                );
            }

            #[cfg(feature = "dev")]
            if let Some(scene) = scene2 {
                if let Some((c, pw)) = dev::bench::bench_connection() {
                    if scene == "demo" {
                        // A second entry to try switching connections mid-query.
                        let mut c2 = c.clone();
                        c2.id = "bench-2".into();
                        c2.name = format!("{} (2)", c.name);
                        // Test hook: LOCUS_DEMO_ENV=prod tags this second entry (named "prod-test").
                        if let Some(e) =
                            locus_settings::env::raw_string(&locus_settings::env::DEMO_ENV)
                                .and_then(|e| serde_json::from_str(&format!("\"{e}\"")).ok())
                        {
                            c2.env = e;
                            c2.name = "prod-test".into();
                        }
                        let pw2 = pw.clone();
                        wb.update(cx, |wb, cx| wb.add_ephemeral(c2, pw2, cx));
                    }
                    wb.update(cx, |wb, cx| wb.add_ephemeral(c, pw, cx));
                }
                let b = cx.new(|_| dev::bench::Bench::new(scene, wb.clone(), t0, extra, load_ms));
                wb.update(cx, |wb, _| {
                    wb.bench = Some(b.clone().into_any());
                    wb.first_frame = Some(Box::new(move |window, cx| {
                        dev::bench::Bench::boot(b, window, cx)
                    }));
                });
            }
        });
    rt.shutdown_timeout(std::time::Duration::from_secs(2));
    locus_log::info!(LOG => "locus stopped uptime_ms={}", t0.elapsed().as_millis());
    locus_log::flush();
}

/// The `embed-sidecar` feature decides what is built in: nothing by default, the sidecar
/// (all of it) with the feature. CI runs this both ways (ci.yml, `test` and `embedded sidecar`).
#[cfg(test)]
mod embedded_sidecar_test {
    use super::EMBEDDED_SIDECAR;

    #[cfg(not(feature = "embed-sidecar"))]
    #[::core::prelude::v1::test]
    fn default_build_embeds_nothing() {
        assert!(EMBEDDED_SIDECAR.is_empty());
        // Handed over at start, it is no embedded copy.
        locus_core::connection::driver::set_embedded_sidecar(EMBEDDED_SIDECAR);
        assert!(!locus_core::connection::driver::has_embedded_sidecar());
    }

    #[cfg(feature = "embed-sidecar")]
    #[::core::prelude::v1::test]
    fn embed_sidecar_build_carries_the_whole_sidecar() {
        // A Windows exe (MZ header), byte for byte the sidecar build.rs found.
        assert!(
            EMBEDDED_SIDECAR.len() > 1 << 20,
            "{}",
            EMBEDDED_SIDECAR.len()
        );
        assert_eq!(&EMBEDDED_SIDECAR[..2], b"MZ");
        let built =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sidecar/bin/sidecar.exe");
        if let Ok(b) = std::fs::read(&built) {
            assert_eq!(
                b,
                EMBEDDED_SIDECAR,
                "embedded bytes differ from {}",
                built.display()
            );
        }
        locus_core::connection::driver::set_embedded_sidecar(EMBEDDED_SIDECAR);
        assert!(locus_core::connection::driver::has_embedded_sidecar());
    }
}

#[cfg(test)]
mod dependency_order_test {
    use std::fs;

    fn manifest_has_db_dependency(manifest: &str) -> bool {
        let mut dependency_root = None;

        for line in manifest.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if line.starts_with('[') && line.ends_with(']') {
                let parts = table_path(&line[1..line.len() - 1]);
                dependency_root = dependency_root_index(&parts);
                if dependency_root.is_some_and(|root| {
                    parts[root + 1..].iter().any(|part| part.starts_with("db-"))
                }) {
                    return true;
                }
                continue;
            }

            if dependency_root.is_none() {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = unquote(key.trim());
            if key.starts_with("db-")
                || (key == "package" && db_package(value))
                || inline_db_package(value)
            {
                return true;
            }
        }

        false
    }

    fn dependency_root_index(parts: &[String]) -> Option<usize> {
        parts.iter().position(|part| {
            (part == "dependencies" || part == "dev-dependencies")
                && (parts.first().is_some_and(|first| first == part)
                    || (parts.first().is_some_and(|first| first == "target")
                        && parts.iter().position(|item| item == part).unwrap_or(0) >= 2))
        })
    }

    fn table_path(path: &str) -> Vec<String> {
        let mut parts = Vec::new();
        let mut part = String::new();
        let mut quote = None;
        let mut escaped = false;

        for ch in path.chars() {
            if escaped {
                part.push(ch);
                escaped = false;
            } else if quote == Some('"') && ch == '\\' {
                escaped = true;
            } else if let Some(delimiter) = quote {
                if ch == delimiter {
                    quote = None;
                } else {
                    part.push(ch);
                }
            } else if ch == '"' || ch == '\'' {
                quote = Some(ch);
            } else if ch == '.' {
                parts.push(part.trim().to_string());
                part.clear();
            } else {
                part.push(ch);
            }
        }
        parts.push(part.trim().to_string());
        parts
    }

    fn unquote(value: &str) -> &str {
        let value = value.trim();
        if value.len() >= 2
            && ((value.starts_with('"') && value.ends_with('"'))
                || (value.starts_with('\'') && value.ends_with('\'')))
        {
            &value[1..value.len() - 1]
        } else {
            value
        }
    }

    fn db_package(value: &str) -> bool {
        let value = value.trim();
        let package = match value.chars().next() {
            Some(quote @ ('"' | '\'')) => value[1..].split(quote).next().unwrap_or_default(),
            _ => value,
        };
        package.starts_with("db-")
    }

    fn inline_db_package(value: &str) -> bool {
        let mut rest = value;
        while let Some(index) = rest.find("package") {
            let after_name = &rest[index + "package".len()..];
            let before_is_boundary = index == 0
                || !rest.as_bytes()[index - 1].is_ascii_alphanumeric()
                    && rest.as_bytes()[index - 1] != b'_';
            if before_is_boundary
                && let Some(value) = after_name.trim_start().strip_prefix('=')
                && db_package(value.trim().trim_end_matches([',', '}']))
            {
                return true;
            }
            rest = after_name;
        }
        false
    }

    #[test]
    fn app_has_no_direct_db_crate_dependencies() {
        let manifest = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
            .expect("read app Cargo.toml");
        assert!(
            !manifest_has_db_dependency(&manifest),
            "app must not depend directly on db-* crates"
        );
    }

    #[test]
    fn dependency_guard_catches_table_headers_aliases_and_quoted_keys() {
        assert!(manifest_has_db_dependency(
            "[dependencies.db-redis]\nversion = \"1\"\n"
        ));
        assert!(manifest_has_db_dependency(
            "[\"dependencies\".\"db-redis\"]\nversion = \"1\"\n"
        ));
        assert!(manifest_has_db_dependency(
            "[target.'cfg(windows)'.dependencies.db-redis]\nversion = \"1\"\n"
        ));
        assert!(manifest_has_db_dependency(
            "[dependencies]\n\"db-redis\" = \"1\"\n"
        ));
        assert!(manifest_has_db_dependency(
            "[dependencies.alias]\npackage = \"db-redis\"\n"
        ));
        assert!(manifest_has_db_dependency(
            "[dependencies]\nalias = { package = \"db-redis\", version = \"1\" }\n"
        ));
        assert!(manifest_has_db_dependency(
            "[dependencies]\nalias = { \n package = \"db-redis\",\n version = \"1\"\n}\n"
        ));
        assert!(!manifest_has_db_dependency("[features]\ndb-redis = []\n"));
    }
}
