//! Where Locus keeps its files: the one place that reads `APPDATA`,
//! `LOCALAPPDATA`, `USERPROFILE` and `LOCUS_DATA_DIR`.
//!
//! | Folder | Default | With `LOCUS_DATA_DIR=<d>` |
//! |---|---|---|
//! | [`data_dir`] (settings, connections, history, logs) | `%APPDATA%\Locus` | `<d>` |
//! | [`updates_dir`] (downloaded updates) | `%LOCALAPPDATA%\Locus\updates` | `<d>\updates` |
//! | [`sidecar_dir`] (unpacked `sidecar.exe`) | `%LOCALAPPDATA%\Locus\sidecar` | unchanged |
//!
//! `LOCUS_DATA_DIR` relocates the user data so UI tests never touch the real
//! profile. Every function returns `None` when the variable it needs is unset.

use std::ffi::OsString;
use std::path::PathBuf;

/// Name of the folder under `%APPDATA%` and `%LOCALAPPDATA%`.
const APP_FOLDER: &str = "Locus";

fn env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

/// The test override `LOCUS_DATA_DIR`, if set.
fn data_dir_override() -> Option<PathBuf> {
    env("LOCUS_DATA_DIR").map(PathBuf::from)
}

/// Whether `LOCUS_DATA_DIR` has a non-empty value.
pub fn data_dir_override_is_set() -> bool {
    data_dir_override_is_set_from(std::env::var_os("LOCUS_DATA_DIR"))
}

fn data_dir_override_is_set_from(value: Option<OsString>) -> bool {
    value.is_some_and(|v| !v.is_empty())
}

/// User data (roaming): `%APPDATA%\Locus`, or `LOCUS_DATA_DIR`.
pub fn data_dir() -> Option<PathBuf> {
    data_dir_from(env("LOCUS_DATA_DIR"), env("APPDATA"))
}

fn data_dir_from(override_dir: Option<OsString>, appdata: Option<OsString>) -> Option<PathBuf> {
    override_dir
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            appdata
                .filter(|v| !v.is_empty())
                .map(|d| PathBuf::from(d).join(APP_FOLDER))
        })
}

/// Machine-local data: `%LOCALAPPDATA%\Locus`. Not moved by `LOCUS_DATA_DIR`.
pub fn local_dir() -> Option<PathBuf> {
    local_dir_from(env("LOCALAPPDATA"))
}

fn local_dir_from(local_appdata: Option<OsString>) -> Option<PathBuf> {
    local_appdata
        .filter(|v| !v.is_empty())
        .map(|d| PathBuf::from(d).join(APP_FOLDER))
}

/// The user's home folder (`USERPROFILE`).
pub fn home_dir() -> Option<PathBuf> {
    env("USERPROFILE").map(PathBuf::from)
}

/// `~\Documents`, the starting folder of file dialogs; empty when unknown, so
/// the dialog picks its own.
pub fn documents_dir() -> PathBuf {
    documents_dir_from(home_dir())
}

fn documents_dir_from(home: Option<PathBuf>) -> PathBuf {
    home.map(|h| h.join("Documents")).unwrap_or_default()
}

/// A file directly in [`data_dir`], such as `settings.json`.
pub fn data_file(name: &str) -> Option<PathBuf> {
    data_dir().map(|d| d.join(name))
}

pub fn settings_file() -> Option<PathBuf> {
    data_file("settings.json")
}

pub fn keymap_file() -> Option<PathBuf> {
    data_file("keymap.json")
}

/// SSH host keys Locus has accepted.
pub fn known_hosts_file() -> Option<PathBuf> {
    data_file("known_hosts")
}

/// The current log file.
pub fn log_file() -> Option<PathBuf> {
    data_file("locus.log")
}

/// The previous log, kept when [`log_file`] is rotated.
pub fn old_log_file() -> Option<PathBuf> {
    data_file("locus.old.log")
}

/// Panics with their backtraces (the release exe has no console).
pub fn crash_log_file() -> Option<PathBuf> {
    data_file("crash.log")
}

/// Downloaded updates: `%LOCALAPPDATA%\Locus\updates`, or `LOCUS_DATA_DIR\updates`.
pub fn updates_dir() -> Option<PathBuf> {
    updates_dir_from(data_dir_override(), local_dir())
}

fn updates_dir_from(override_dir: Option<PathBuf>, local: Option<PathBuf>) -> Option<PathBuf> {
    match override_dir {
        Some(d) => Some(d.join("updates")),
        None => local.map(|d| d.join("updates")),
    }
}

/// Where the `sidecar.exe` embedded in `locus.exe` is unpacked.
pub fn sidecar_dir() -> Option<PathBuf> {
    local_dir().map(|d| d.join("sidecar"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_prefers_override_over_appdata() {
        let dir = data_dir_from(
            Some(OsString::from(r"C:\tmp\locus-test")),
            Some(OsString::from(r"C:\Users\u\AppData\Roaming")),
        );
        assert_eq!(dir, Some(PathBuf::from(r"C:\tmp\locus-test")));
    }

    #[test]
    fn data_dir_uses_appdata_when_override_missing_or_empty() {
        let appdata = Some(OsString::from(r"C:\Users\u\AppData\Roaming"));
        assert_eq!(
            data_dir_from(None, appdata.clone()),
            Some(PathBuf::from(r"C:\Users\u\AppData\Roaming\Locus"))
        );
        assert_eq!(
            data_dir_from(Some(OsString::new()), appdata),
            Some(PathBuf::from(r"C:\Users\u\AppData\Roaming\Locus"))
        );
        assert_eq!(data_dir_from(None, None), None);
        assert_eq!(data_dir_from(None, Some(OsString::new())), None);
    }

    #[test]
    fn data_dir_override_empty_is_not_set() {
        assert!(!data_dir_override_is_set_from(None));
        assert!(!data_dir_override_is_set_from(Some(OsString::new())));
        assert!(data_dir_override_is_set_from(Some(OsString::from("path"))));
    }

    #[test]
    fn local_and_updates_dirs() {
        let local = local_dir_from(Some(OsString::from(r"C:\Users\u\AppData\Local")));
        assert_eq!(
            local,
            Some(PathBuf::from(r"C:\Users\u\AppData\Local\Locus"))
        );
        assert_eq!(local_dir_from(Some(OsString::new())), None);

        assert_eq!(
            updates_dir_from(None, local.clone()),
            Some(PathBuf::from(r"C:\Users\u\AppData\Local\Locus\updates"))
        );
        assert_eq!(
            updates_dir_from(Some(PathBuf::from(r"C:\tmp\test")), local),
            Some(PathBuf::from(r"C:\tmp\test\updates"))
        );
        assert_eq!(updates_dir_from(None, None), None);
    }

    #[test]
    fn documents_dir_joins_home_or_is_empty() {
        assert_eq!(
            documents_dir_from(Some(PathBuf::from(r"C:\Users\u"))),
            PathBuf::from(r"C:\Users\u\Documents")
        );
        assert_eq!(documents_dir_from(None), PathBuf::new());
    }

    #[test]
    fn file_helpers_match_expected_names() {
        if let Some(dir) = data_dir() {
            assert_eq!(settings_file(), Some(dir.join("settings.json")));
            assert_eq!(keymap_file(), Some(dir.join("keymap.json")));
            assert_eq!(known_hosts_file(), Some(dir.join("known_hosts")));
            assert_eq!(log_file(), Some(dir.join("locus.log")));
            assert_eq!(old_log_file(), Some(dir.join("locus.old.log")));
            assert_eq!(crash_log_file(), Some(dir.join("crash.log")));
        }
        if let Some(local) = local_dir() {
            assert_eq!(sidecar_dir(), Some(local.join("sidecar")));
        }
    }
}
