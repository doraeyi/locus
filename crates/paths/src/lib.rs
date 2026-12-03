//! Platform paths for user data, updates, sidecars and SSH known hosts.
//!
//! Where Locus keeps its files, first match wins:
//! 1. `LOCUS_DATA_DIR`, when set (tests, scripted runs).
//! 2. Portable mode: a `data` folder next to `locus.exe`. Everything Locus writes goes in it.
//!    The portable zip ships with that folder; the installer, Scoop and the single exe do not,
//!    but creating `data` next to any `locus.exe` turns portable mode on.
//!    If that folder cannot be written to (say the zip was unpacked under Program Files),
//!    Locus falls back to AppData and [`portable_fallback`] names the folder so the app can say so.
//! 3. `%APPDATA%\Locus` (settings, connections, history, logs) and `%LOCALAPPDATA%\Locus`
//!    (downloaded updates, the unpacked sidecar).
//!
//! Saved passwords are never files: they live in Windows Credential Manager on this machine.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const APP_FOLDER: &str = "Locus";

/// The folder next to `locus.exe` that turns on portable mode and holds its data.
pub const PORTABLE_FOLDER: &str = "data";

fn env(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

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

/// What the `data` folder next to the exe means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Portable {
    /// No `data` folder (or no exe folder): AppData.
    Off,
    /// Portable mode: everything goes in this folder.
    On(PathBuf),
    /// The folder exists but cannot be written to: AppData is used instead.
    Unwritable(PathBuf),
}

/// Decides portable mode for `exe_dir`. `is_dir` and `writable` are passed in for tests.
pub fn portable_from(
    exe_dir: Option<&Path>,
    is_dir: impl Fn(&Path) -> bool,
    writable: impl Fn(&Path) -> bool,
) -> Portable {
    let Some(dir) = exe_dir.map(|d| d.join(PORTABLE_FOLDER)) else {
        return Portable::Off;
    };
    if !is_dir(&dir) {
        Portable::Off
    } else if writable(&dir) {
        Portable::On(dir)
    } else {
        Portable::Unwritable(dir)
    }
}

/// Creates and removes a probe file: the only reliable test on Windows (ACLs, read-only media).
fn can_write(dir: &Path) -> bool {
    let probe = dir.join(format!(".locus-write-test-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// Portable mode for the running exe, decided once per process.
pub fn portable() -> &'static Portable {
    static P: OnceLock<Portable> = OnceLock::new();
    P.get_or_init(|| {
        let exe = std::env::current_exe().ok();
        portable_from(
            exe.as_deref().and_then(Path::parent),
            Path::is_dir,
            can_write,
        )
    })
}

/// The `data` folder next to the exe that could not be written to, when Locus fell back to
/// AppData because of it. The app shows this once at start.
pub fn portable_fallback() -> Option<&'static Path> {
    match portable() {
        Portable::Unwritable(d) => Some(d),
        _ => None,
    }
}

/// Where Locus keeps each kind of file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dirs {
    /// Settings, connections, history, logs, audit log.
    pub data: Option<PathBuf>,
    /// Machine-local files: the unpacked sidecar.
    pub local: Option<PathBuf>,
    /// Downloaded updates.
    pub updates: Option<PathBuf>,
}

/// The inputs read from the environment, passed in for tests.
pub struct Inputs<'a> {
    pub override_dir: Option<OsString>,
    pub portable: &'a Portable,
    pub appdata: Option<OsString>,
    pub local_appdata: Option<OsString>,
}

/// Order: `LOCUS_DATA_DIR`, then portable mode, then AppData.
pub fn dirs_from(i: Inputs<'_>) -> Dirs {
    let nonempty = |v: Option<OsString>| v.filter(|v| !v.is_empty()).map(PathBuf::from);
    let appdata_local = nonempty(i.local_appdata).map(|d| d.join(APP_FOLDER));
    if let Some(o) = nonempty(i.override_dir) {
        // The override moves data and updates; the sidecar stays in LocalAppData.
        return Dirs {
            updates: Some(o.join("updates")),
            data: Some(o),
            local: appdata_local,
        };
    }
    if let Portable::On(d) = i.portable {
        return Dirs {
            data: Some(d.clone()),
            local: Some(d.clone()),
            updates: Some(d.join("updates")),
        };
    }
    Dirs {
        data: nonempty(i.appdata).map(|d| d.join(APP_FOLDER)),
        updates: appdata_local.as_ref().map(|d| d.join("updates")),
        local: appdata_local,
    }
}

fn dirs() -> Dirs {
    dirs_from(Inputs {
        override_dir: data_dir_override().map(Into::into),
        portable: portable(),
        appdata: env("APPDATA"),
        local_appdata: env("LOCALAPPDATA"),
    })
}

/// User data: `LOCUS_DATA_DIR`, `<exe>\data` (portable) or `%APPDATA%\Locus`.
pub fn data_dir() -> Option<PathBuf> {
    dirs().data
}

/// Machine-local data: `<exe>\data` (portable) or `%LOCALAPPDATA%\Locus`.
/// Not moved by `LOCUS_DATA_DIR`.
pub fn local_dir() -> Option<PathBuf> {
    dirs().local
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

/// Downloaded updates: `LOCUS_DATA_DIR\updates`, `<exe>\data\updates` (portable) or
/// `%LOCALAPPDATA%\Locus\updates`.
pub fn updates_dir() -> Option<PathBuf> {
    dirs().updates
}

/// Where the `sidecar.exe` embedded in `locus.exe` is unpacked.
pub fn sidecar_dir() -> Option<PathBuf> {
    local_dir().map(|d| d.join("sidecar"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROAMING: &str = r"C:\Users\u\AppData\Roaming";
    const LOCAL: &str = r"C:\Users\u\AppData\Local";

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    fn p(s: &str) -> Option<PathBuf> {
        Some(PathBuf::from(s))
    }

    fn resolve(override_dir: Option<OsString>, portable: &Portable) -> Dirs {
        dirs_from(Inputs {
            override_dir,
            portable,
            appdata: os(ROAMING),
            local_appdata: os(LOCAL),
        })
    }

    fn appdata_dirs() -> Dirs {
        Dirs {
            data: p(r"C:\Users\u\AppData\Roaming\Locus"),
            local: p(r"C:\Users\u\AppData\Local\Locus"),
            updates: p(r"C:\Users\u\AppData\Local\Locus\updates"),
        }
    }

    /// `exe_dir` with or without a `data` folder, writable or not.
    fn portable_at(exe_dir: &str, has_data: bool, writable: bool) -> Portable {
        portable_from(Some(Path::new(exe_dir)), |_| has_data, |_| writable)
    }

    #[test]
    fn marker_absent_is_not_portable() {
        assert_eq!(portable_at(r"D:\Tools\Locus", false, true), Portable::Off);
        assert_eq!(portable_from(None, |_| true, |_| true), Portable::Off);
    }

    #[test]
    fn marker_present_is_portable() {
        assert_eq!(
            portable_at(r"D:\Tools\Locus", true, true),
            Portable::On(PathBuf::from(r"D:\Tools\Locus\data"))
        );
    }

    #[test]
    fn marker_checked_where_the_exe_is() {
        let seen = std::cell::RefCell::new(Vec::new());
        portable_from(
            Some(Path::new(r"E:\usb\Locus")),
            |d| {
                seen.borrow_mut().push(d.to_path_buf());
                false
            },
            |_| unreachable!("no folder, nothing to probe"),
        );
        assert_eq!(*seen.borrow(), vec![PathBuf::from(r"E:\usb\Locus\data")]);
    }

    #[test]
    fn unwritable_marker_falls_back_to_appdata_and_says_so() {
        let state = portable_at(r"C:\Program Files\Locus", true, false);
        assert_eq!(
            state,
            Portable::Unwritable(PathBuf::from(r"C:\Program Files\Locus\data"))
        );
        assert_eq!(resolve(None, &state), appdata_dirs());
    }

    #[test]
    fn appdata_without_override_or_marker() {
        assert_eq!(resolve(None, &Portable::Off), appdata_dirs());
        assert_eq!(resolve(os(""), &Portable::Off), appdata_dirs());
    }

    #[test]
    fn portable_puts_everything_under_data() {
        let d = resolve(None, &portable_at(r"D:\Tools\Locus", true, true));
        assert_eq!(
            d,
            Dirs {
                data: p(r"D:\Tools\Locus\data"),
                local: p(r"D:\Tools\Locus\data"),
                updates: p(r"D:\Tools\Locus\data\updates"),
            }
        );
    }

    #[test]
    fn portable_needs_no_appdata() {
        let d = dirs_from(Inputs {
            override_dir: None,
            portable: &Portable::On(PathBuf::from(r"D:\L\data")),
            appdata: None,
            local_appdata: None,
        });
        assert_eq!(d.data, p(r"D:\L\data"));
        assert_eq!(d.updates, p(r"D:\L\data\updates"));
    }

    #[test]
    fn override_wins_over_marker_and_appdata() {
        for portable in [
            Portable::Off,
            Portable::On(PathBuf::from(r"D:\L\data")),
            Portable::Unwritable(PathBuf::from(r"D:\L\data")),
        ] {
            let d = resolve(os(r"C:\tmp\locus-test"), &portable);
            assert_eq!(d.data, p(r"C:\tmp\locus-test"));
            assert_eq!(d.updates, p(r"C:\tmp\locus-test\updates"));
            assert_eq!(d.local, p(r"C:\Users\u\AppData\Local\Locus"));
        }
    }

    /// Each download: the installer and Scoop never ship `data`; the zip does; the single exe
    /// is portable only once someone creates `data` next to it.
    #[test]
    fn each_download() {
        let installer = portable_at(r"C:\Program Files\Locus", false, false);
        let scoop = portable_at(r"C:\Users\u\scoop\apps\locus\current", false, true);
        let zip = portable_at(r"D:\Tools\locus-1.0-portable", true, true);
        let single = portable_at(r"C:\Users\u\Downloads", false, true);
        let single_marked = portable_at(r"C:\Users\u\Downloads", true, true);
        assert_eq!(resolve(None, &installer), appdata_dirs());
        assert_eq!(resolve(None, &scoop), appdata_dirs());
        assert_eq!(resolve(None, &single), appdata_dirs());
        assert_eq!(
            resolve(None, &zip).data,
            p(r"D:\Tools\locus-1.0-portable\data")
        );
        assert_eq!(
            resolve(None, &single_marked).data,
            p(r"C:\Users\u\Downloads\data")
        );
    }

    #[test]
    fn nothing_known_is_none() {
        let d = dirs_from(Inputs {
            override_dir: None,
            portable: &Portable::Off,
            appdata: None,
            local_appdata: os(""),
        });
        assert_eq!(
            d,
            Dirs {
                data: None,
                local: None,
                updates: None
            }
        );
    }

    #[test]
    fn write_probe_on_a_real_folder() {
        let d = std::env::temp_dir().join(format!("locus-paths-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        assert!(!can_write(&d), "missing folder");
        std::fs::create_dir_all(&d).unwrap();
        assert!(can_write(&d));
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 0, "probe removed");
        let exe_dir = d.clone();
        std::fs::create_dir(d.join(PORTABLE_FOLDER)).unwrap();
        assert_eq!(
            portable_from(Some(&exe_dir), Path::is_dir, can_write),
            Portable::On(d.join(PORTABLE_FOLDER))
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn data_dir_override_empty_is_not_set() {
        assert!(!data_dir_override_is_set_from(None));
        assert!(!data_dir_override_is_set_from(Some(OsString::new())));
        assert!(data_dir_override_is_set_from(Some(OsString::from("path"))));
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

    /// The portable zip must ship the `data` marker, or it silently uses AppData.
    #[test]
    fn release_zip_ships_the_data_marker() {
        let yml = include_str!("../../../.github/workflows/release.yml");
        let stage = yml
            .lines()
            .any(|l| l.contains("stage/plain/data") && l.contains("New-Item"));
        assert!(stage, "release.yml must create stage/plain/data");
        assert!(
            yml.contains("stage/plain/data/README.txt"),
            "release.yml must put a file in data so the zip keeps the folder"
        );
    }
}
