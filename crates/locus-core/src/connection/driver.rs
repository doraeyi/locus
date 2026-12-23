//! The driver of one open connection: MySQL / MariaDB in process, or Oracle
//! through the Go sidecar. Everything above this file works on `DriverHandle`
//! through the `Driver` trait.

use crate::connection::engine;
use crate::connection::store::{DbKind, SavedConnection, Tls};
use db_core::{Catalog, DbError, Driver, ErrorKind, Param, QueryHandle, QueryOptions};
use db_mysql::MysqlDriver;
use db_sidecar_client::SidecarDriver;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const LOG: locus_log::Logger = locus_log::scoped!("conn");
const SIDECAR_LOG: locus_log::Logger = locus_log::scoped!("sidecar");

pub struct DriverHandle {
    kind: DbKind,
    inner: Arc<dyn Driver>,
}

impl DriverHandle {
    pub fn from_driver(kind: DbKind, driver: impl Driver) -> Self {
        Self {
            kind,
            inner: Arc::new(driver),
        }
    }

    pub fn engine_kind(&self) -> DbKind {
        self.kind
    }

    /// How this server folds unquoted identifiers (see [`db_core::complete::Fold`]).
    pub fn ident_fold(&self) -> db_core::complete::Fold {
        self.inner.ident_fold()
    }

    /// Server-side read-only mode for every session this driver hands out.
    pub fn set_read_only(&self, on: bool) {
        self.inner.set_read_only(on);
    }

    pub fn is_sqlite(&self) -> bool {
        engine::spec(self.kind).uses_file_path
    }

    pub fn is_oracle(&self) -> bool {
        self.kind == DbKind::Oracle
    }

    /// One pinned server connection (for a transaction).
    pub async fn session(&self) -> Result<Box<dyn Driver>, DbError> {
        self.inner.session().await
    }
}

/// Tunnel settings of a connection, with the SSH secret taken from the form
/// (`ssh.secret`) or Credential Manager. `None` for SQLite and when SSH is off.
fn tunnel_spec(
    conn: &SavedConnection,
    known_hosts: Option<PathBuf>,
) -> Option<crate::connection::tunnel::TunnelSpec> {
    let mut ssh = conn.ssh.clone()?;
    if !engine::spec(conn.kind).supports_ssh {
        return None;
    }
    if ssh.secret.is_none() && ssh.auth != crate::connection::sshcfg::SshAuth::Agent {
        ssh.secret = crate::connection::creds::read(
            &crate::connection::sshcfg::SshConfig::secret_id(&conn.id),
        )
        .ok()
        .flatten();
    }
    Some(crate::connection::tunnel::TunnelSpec {
        conn_id: conn.id.clone(),
        ssh,
        target_host: conn.host.clone(),
        target_port: conn.port,
        known_hosts: known_hosts.unwrap_or_default(),
    })
}

/// The `sidecar.exe` bytes compiled into `locus.exe`, set once at startup
/// by the app. Only the single-file release exe (the app's `embed-sidecar`
/// feature) sets it; the installer and the portable zip ship `sidecar.exe`
/// next to `locus.exe` instead.
static EMBEDDED_SIDECAR: std::sync::OnceLock<&'static [u8]> = std::sync::OnceLock::new();

/// Hands the embedded `sidecar.exe` to the driver layer. Only stores the
/// slice; nothing is written until the sidecar is first needed.
pub fn set_embedded_sidecar(bytes: &'static [u8]) {
    if !bytes.is_empty() {
        let _ = EMBEDDED_SIDECAR.set(bytes);
    }
}

/// Whether this build carries `sidecar.exe` (the single-file exe). The updater uses it to
/// fetch the same kind of download.
pub fn has_embedded_sidecar() -> bool {
    EMBEDDED_SIDECAR.get().is_some()
}

/// Where `sidecar.exe` is, first match wins:
///
/// 1. `LOCUS_SIDECAR`, taken as given (the handshake still refuses a
///    mismatch, with the reason). Set to something that is not a file, it is
///    an error, not a fall through.
/// 2. `sidecar.exe` next to `locus.exe` (installer, portable zip). Nothing
///    is unpacked then.
/// 3. The copy embedded in `locus.exe` (single-file exe only), unpacked once
///    into `%LOCALAPPDATA%\Locus\sidecar` (`<exe>\data\sidecar` when portable).
/// 4. The build output of this checkout (development).
///
/// Otherwise an error says to keep `sidecar.exe` next to `locus.exe`.
///
/// When there is an embedded copy, a `sidecar.exe` next to `locus.exe` is
/// used only if its hello frame matches this build (an older one left behind
/// when a portable copy is replaced by the single-file exe would otherwise
/// win); else the embedded copy is used and the reason logged. Without an
/// embedded copy it is used either way and the handshake reports a mismatch.
pub fn sidecar_exe() -> Result<PathBuf, DbError> {
    let me = std::env::current_exe().ok();
    let local = locus_paths::sidecar_dir();
    resolve_sidecar(
        locus_settings::env::os_string(&locus_settings::env::SIDECAR).as_deref(),
        me.as_deref().and_then(|m| m.parent()),
        EMBEDDED_SIDECAR.get().copied(),
        local.as_deref(),
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sidecar/bin/sidecar.exe"),
        &cached_probe,
    )
}

/// [`db_sidecar_client::probe`], remembered per file (path, size, modified
/// time) so a connect does not start an extra process each time.
fn cached_probe(exe: &Path) -> Result<(), DbError> {
    type Key = (PathBuf, u64, Option<std::time::SystemTime>);
    static SEEN: std::sync::Mutex<Option<(Key, Result<(), String>)>> = std::sync::Mutex::new(None);
    let meta = std::fs::metadata(exe).ok();
    let key = (
        exe.to_path_buf(),
        meta.as_ref().map_or(0, |m| m.len()),
        meta.and_then(|m| m.modified().ok()),
    );
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let result = match seen.as_ref() {
        Some((k, r)) if *k == key => r.clone(),
        _ => {
            let r = db_sidecar_client::probe(exe)
                .map(drop)
                .map_err(|e| e.message);
            *seen = Some((key, r.clone()));
            r
        }
    };
    result.map_err(|m| DbError::new(ErrorKind::Internal, m))
}

/// [`sidecar_exe`] with every input passed in. `probe` checks a
/// `sidecar.exe` found next to `locus.exe` when there is an embedded copy
/// to fall back on; `dev_build` is `sidecar/bin/sidecar.exe` of the checkout.
fn resolve_sidecar(
    env_value: Option<&std::ffi::OsStr>,
    exe_dir: Option<&Path>,
    embedded: Option<&[u8]>,
    extract_dir: Option<&Path>,
    dev_build: &Path,
    probe: &dyn Fn(&Path) -> Result<(), DbError>,
) -> Result<PathBuf, DbError> {
    let mut tried = Vec::new();
    if let Some(p) = env_value {
        let c = PathBuf::from(p);
        if c.is_file() {
            locus_log::info!(SIDECAR_LOG => "using sidecar path={} reason=LOCUS_SIDECAR", c.display());
            return Ok(c);
        }
        // Set on purpose: running another sidecar instead would hide the mistake.
        locus_log::error!(SIDECAR_LOG => "LOCUS_SIDECAR is not a file path={}", c.display());
        return Err(DbError::new(
            ErrorKind::Internal,
            format!(
                "LOCUS_SIDECAR is set to {}, which is not a file: fix or unset it",
                c.display()
            ),
        ));
    }
    let embedded = embedded.filter(|b| !b.is_empty());
    if let Some(dir) = exe_dir {
        let c = dir.join("sidecar.exe");
        if c.is_file() {
            match probe(&c) {
                Ok(()) => {
                    locus_log::info!(SIDECAR_LOG => "using sidecar path={} reason=beside_exe", c.display());
                    return Ok(c);
                }
                // Nothing to fall back on: the handshake reports it.
                Err(e) if embedded.is_none() => {
                    locus_log::warn!(
                        SIDECAR_LOG => "using unverified sidecar path={} reason=beside_exe_no_embedded err={}",
                        c.display(),
                        e.message
                    );
                    return Ok(c);
                }
                Err(e) => locus_log::warn!(
                    SIDECAR_LOG => "skipping sidecar path={} reason=probe_failed err={}",
                    c.display(),
                    e.message
                ),
            }
        }
        tried.push(c.display().to_string());
    }
    if let Some(bytes) = embedded {
        let dir = extract_dir.ok_or_else(|| {
            let e = DbError::new(
                ErrorKind::Internal,
                "cannot unpack the embedded sidecar: LOCALAPPDATA is not set and there is no portable data folder",
            );
            locus_log::error!(SIDECAR_LOG => "sidecar extract failed err={}", e.message);
            e
        })?;
        match extract_sidecar(dir, bytes) {
            Ok(p) => {
                locus_log::info!(SIDECAR_LOG => "using sidecar path={} reason=embedded", p.display());
                return Ok(p);
            }
            Err(e) => {
                locus_log::error!(SIDECAR_LOG => "sidecar extract failed err={}", e.message);
                return Err(e);
            }
        }
    }
    if dev_build.is_file() {
        locus_log::info!(SIDECAR_LOG => "using sidecar path={} reason=dev_build", dev_build.display());
        return Ok(dev_build.to_path_buf());
    }
    tried.push(dev_build.display().to_string());
    locus_log::error!(SIDECAR_LOG => "sidecar not found tried={}", tried.join(", "));
    Err(DbError::new(
        ErrorKind::Internal,
        format!(
            "sidecar.exe not found: this copy of Locus has no built-in sidecar, so sidecar.exe must be in the same folder as locus.exe (reinstall, or unpack the whole portable zip). Looked in: {}",
            tried.join(", ")
        ),
    ))
}

/// Writes `bytes` to `dir\sidecar-<12 hex of SHA-256>.exe` unless a file of
/// that name and size is already there (it may be running in another Locus).
/// The write goes to a temp file first, then a rename. Older `sidecar-*.exe`
/// files are removed best-effort; one in use just fails to delete.
fn extract_sidecar(dir: &Path, bytes: &[u8]) -> Result<PathBuf, DbError> {
    use sha2::{Digest, Sha256};
    let fail = |what: &str, target: &Path, e: std::io::Error| {
        DbError::new(
            ErrorKind::Internal,
            format!(
                "cannot unpack the database helper ({what} {}): {e}",
                target.display()
            ),
        )
    };
    let name = format!("sidecar-{}.exe", &hex::encode(Sha256::digest(bytes))[..12]);
    let target = dir.join(&name);
    let right_size =
        |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.len() == bytes.len() as u64);
    if !right_size(&target) {
        std::fs::create_dir_all(dir).map_err(|e| fail("creating", dir, e))?;
        let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, bytes).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            fail("writing", &tmp, e)
        })?;
        if let Err(e) = std::fs::rename(&tmp, &target) {
            let _ = std::fs::remove_file(&tmp);
            // Another instance may have put the same file there meanwhile.
            if !right_size(&target) {
                return Err(fail("replacing", &target, e));
            }
        }
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let n = e.file_name();
            let n = n.to_string_lossy();
            if n != name && n.starts_with("sidecar-") && n.ends_with(".exe") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    Ok(target)
}

#[cfg(test)]
mod sidecar_embed_tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("locus-sc-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn extract_writes_file_named_by_hash() {
        let d = temp("write");
        let p = extract_sidecar(&d.join("sub"), b"hello sidecar").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"hello sidecar");
        let n = p.file_name().unwrap().to_string_lossy().to_string();
        assert!(n.starts_with("sidecar-") && n.ends_with(".exe") && n.len() == 24);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn extract_is_idempotent() {
        let d = temp("idem");
        let p = extract_sidecar(&d, b"abc123").unwrap();
        let m1 = std::fs::metadata(&p).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert_eq!(extract_sidecar(&d, b"abc123").unwrap(), p);
        assert_eq!(std::fs::metadata(&p).unwrap().modified().unwrap(), m1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn extract_replaces_wrong_size_and_removes_old_hashes() {
        let d = temp("wrong");
        let p = extract_sidecar(&d, b"abc123").unwrap();
        std::fs::write(&p, b"x").unwrap();
        let old = d.join("sidecar-000000000000.exe");
        std::fs::write(&old, b"old").unwrap();
        assert_eq!(extract_sidecar(&d, b"abc123").unwrap(), p);
        assert_eq!(std::fs::read(&p).unwrap(), b"abc123");
        assert!(!old.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn extract_unwritable_folder_names_the_path() {
        let d = temp("ro");
        let blocker = d.join("file");
        std::fs::write(&blocker, b"x").unwrap();
        let e = extract_sidecar(&blocker.join("sidecar"), b"abc").unwrap_err();
        assert!(e.message.contains("cannot unpack"), "{}", e.message);
        assert!(e.message.contains("file"), "{}", e.message);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A throwaway layout for [`resolve_sidecar`], with every input passed in (no
    /// `current_exe`, no `LOCUS_SIDECAR`, no `%LOCALAPPDATA%`): `bin\` is the exe's folder,
    /// `ex\` where an embedded copy is unpacked, `dev\sidecar.exe` the checkout's build.
    /// Nothing exists until a test puts it there.
    struct Layout {
        root: PathBuf,
        exe_dir: PathBuf,
        ex: PathBuf,
        dev: PathBuf,
    }

    impl Layout {
        fn new(tag: &str) -> Self {
            let root = temp(&format!("res-{tag}"));
            let exe_dir = root.join("bin");
            std::fs::create_dir_all(&exe_dir).unwrap();
            Layout {
                ex: root.join("ex"),
                dev: root.join("dev").join("sidecar.exe"),
                exe_dir,
                root,
            }
        }

        fn beside(&self) -> PathBuf {
            self.exe_dir.join("sidecar.exe")
        }

        fn env_file(&self) -> PathBuf {
            self.root.join("custom").join("my-sidecar.exe")
        }

        fn put(&self, p: &Path) -> PathBuf {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"file").unwrap();
            p.to_path_buf()
        }

        /// Every candidate present.
        fn full(tag: &str) -> Self {
            let l = Layout::new(tag);
            l.put(&l.beside());
            l.put(&l.env_file());
            l.put(&l.dev);
            l
        }

        fn resolve(&self, env: Option<&Path>, embedded: Option<&[u8]>) -> Result<PathBuf, DbError> {
            resolve_sidecar(
                env.map(Path::as_os_str),
                Some(&self.exe_dir),
                embedded,
                Some(&self.ex),
                &self.dev,
                &|_| Ok(()),
            )
        }

        fn unpacked(&self) -> bool {
            self.ex.exists()
        }
    }

    impl Drop for Layout {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    // 1. LOCUS_SIDECAR

    #[test]
    fn env_var_wins_over_the_sidecar_beside_the_exe() {
        let l = Layout::full("env-wins");
        let env = l.env_file();
        assert_eq!(l.resolve(Some(&env), Some(b"emb")).unwrap(), env);
        assert_eq!(l.resolve(Some(&env), None).unwrap(), env);
        assert!(!l.unpacked());
    }

    #[test]
    fn env_var_pointing_at_a_missing_file_is_an_error() {
        // Everything else is there: it is still an error, not a fall through.
        let l = Layout::full("env-missing");
        let missing = l.root.join("nope").join("sidecar.exe");
        let e = l.resolve(Some(&missing), Some(b"emb")).unwrap_err();
        assert!(e.message.contains("LOCUS_SIDECAR"), "{}", e.message);
        assert!(e.message.contains("not a file"), "{}", e.message);
        assert!(
            e.message.contains(&missing.display().to_string()),
            "{}",
            e.message
        );
        assert!(!l.unpacked());
    }

    #[test]
    fn env_var_pointing_at_a_folder_is_an_error() {
        let l = Layout::full("env-dir");
        let e = l.resolve(Some(&l.exe_dir), None).unwrap_err();
        assert!(e.message.contains("LOCUS_SIDECAR"), "{}", e.message);
    }

    #[test]
    fn env_var_is_never_probed() {
        let l = Layout::full("env-probe");
        let env = l.env_file();
        let p = resolve_sidecar(
            Some(env.as_os_str()),
            Some(&l.exe_dir),
            Some(b"emb"),
            Some(&l.ex),
            &l.dev,
            &|_| panic!("probed"),
        )
        .unwrap();
        assert_eq!(p, env);
    }

    // 2. sidecar.exe beside the exe

    #[test]
    fn beside_the_exe_wins_over_the_embedded_copy_and_nothing_is_unpacked() {
        let l = Layout::new("beside-wins");
        let beside = l.put(&l.beside());
        l.put(&l.dev);
        assert_eq!(l.resolve(None, Some(b"emb")).unwrap(), beside);
        assert!(!l.unpacked(), "found beside the exe: no temp extraction");
    }

    #[test]
    fn beside_the_exe_without_an_embedded_copy() {
        let l = Layout::new("beside-plain");
        let beside = l.put(&l.beside());
        l.put(&l.dev);
        assert_eq!(l.resolve(None, None).unwrap(), beside);
        assert!(!l.unpacked());
    }

    #[test]
    fn stale_sidecar_beside_the_exe_gives_way_to_the_embedded_copy() {
        let l = Layout::new("stale-emb");
        l.put(&l.beside());
        let stale = |_: &Path| Err(DbError::new(ErrorKind::Internal, "build 0.0.1"));
        let p = resolve_sidecar(
            None,
            Some(&l.exe_dir),
            Some(b"emb"),
            Some(&l.ex),
            &l.dev,
            &stale,
        )
        .unwrap();
        assert!(p.starts_with(&l.ex), "{}", p.display());
        assert_eq!(std::fs::read(&p).unwrap(), b"emb");
    }

    #[test]
    fn stale_sidecar_beside_the_exe_is_still_used_without_an_embedded_copy() {
        // Nothing to fall back on: the handshake then reports the mismatch.
        let l = Layout::new("stale-plain");
        let beside = l.put(&l.beside());
        l.put(&l.dev);
        let stale = |_: &Path| Err(DbError::new(ErrorKind::Internal, "build 0.0.1"));
        let p = resolve_sidecar(None, Some(&l.exe_dir), None, Some(&l.ex), &l.dev, &stale).unwrap();
        assert_eq!(p, beside);
        assert!(!l.unpacked());
    }

    #[test]
    fn no_exe_folder_skips_that_step() {
        let l = Layout::new("no-exe-dir");
        l.put(&l.beside());
        let dev = l.put(&l.dev);
        let p = resolve_sidecar(None, None, None, Some(&l.ex), &l.dev, &|_| Ok(())).unwrap();
        assert_eq!(p, dev);
    }

    // 3. The embedded copy (only the `embed-sidecar` build hands one over)

    #[test]
    fn embedded_copy_is_unpacked_when_nothing_is_beside_the_exe() {
        let l = Layout::new("emb");
        l.put(&l.dev);
        let p = l.resolve(None, Some(b"embedded bytes")).unwrap();
        assert!(p.starts_with(&l.ex), "{}", p.display());
        assert_eq!(std::fs::read(&p).unwrap(), b"embedded bytes");
    }

    #[test]
    fn without_the_feature_nothing_is_unpacked() {
        // A build without `embed-sidecar` hands over nothing (None), or at most an empty
        // slice, which counts as nothing.
        for embedded in [None, Some(&b""[..])] {
            let l = Layout::new("no-feature");
            let dev = l.put(&l.dev);
            assert_eq!(l.resolve(None, embedded).unwrap(), dev);
            assert!(!l.unpacked());
        }
    }

    #[test]
    fn empty_bytes_are_not_stored_as_an_embedded_copy() {
        set_embedded_sidecar(&[]);
        assert!(!has_embedded_sidecar());
    }

    #[test]
    fn embedded_copy_without_a_folder_to_unpack_into_is_an_error() {
        let l = Layout::new("emb-no-dir");
        l.put(&l.dev);
        let e = resolve_sidecar(None, Some(&l.exe_dir), Some(b"emb"), None, &l.dev, &|_| {
            Ok(())
        })
        .unwrap_err();
        assert!(e.message.contains("LOCALAPPDATA"), "{}", e.message);
    }

    // 4. The dev build

    #[test]
    fn embedded_copy_wins_over_the_dev_build() {
        let l = Layout::new("emb-over-dev");
        l.put(&l.dev);
        let p = l.resolve(None, Some(b"emb")).unwrap();
        assert!(p.starts_with(&l.ex), "{}", p.display());
    }

    #[test]
    fn dev_build_is_the_last_resort() {
        let l = Layout::new("dev");
        let dev = l.put(&l.dev);
        assert_eq!(l.resolve(None, None).unwrap(), dev);
    }

    // 5. Nothing found

    #[test]
    fn nothing_found_is_a_clear_error() {
        let l = Layout::new("none");
        let e = l.resolve(None, None).unwrap_err();
        assert!(
            e.message.starts_with("sidecar.exe not found"),
            "{}",
            e.message
        );
        assert!(
            e.message.contains("same folder as locus.exe"),
            "{}",
            e.message
        );
        // It lists where it looked: beside the exe, then the dev build.
        assert!(
            e.message.contains(&l.beside().display().to_string()),
            "{}",
            e.message
        );
        assert!(
            e.message.contains(&l.dev.display().to_string()),
            "{}",
            e.message
        );
        assert!(!l.unpacked());
    }
}

fn conn_target(conn: &SavedConnection) -> String {
    if engine::spec(conn.kind).uses_file_path {
        let p = conn.database.as_deref().unwrap_or("");
        Path::new(p)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(p)
            .to_string()
    } else {
        format!("{}:{}", conn.host, conn.port)
    }
}

pub type ConnectorFuture =
    Pin<Box<dyn Future<Output = Result<Box<dyn Driver>, DbError>> + Send + 'static>>;
type ConnectFn =
    fn(tokio::runtime::Handle, db_core::ConnectOptions, String, bool) -> ConnectorFuture;

pub struct Connector {
    kind: DbKind,
    connect: ConnectFn,
}

impl Connector {
    pub fn connect(
        &self,
        rt: tokio::runtime::Handle,
        opts: db_core::ConnectOptions,
        path: String,
        read_only: bool,
    ) -> ConnectorFuture {
        (self.connect)(rt, opts, path, read_only)
    }
}

fn mysql(
    rt: tokio::runtime::Handle,
    opts: db_core::ConnectOptions,
    _: String,
    _: bool,
) -> ConnectorFuture {
    Box::pin(async move { Ok(Box::new(MysqlDriver::connect(&rt, opts).await?) as Box<dyn Driver>) })
}

fn postgres(
    rt: tokio::runtime::Handle,
    opts: db_core::ConnectOptions,
    _: String,
    _: bool,
) -> ConnectorFuture {
    Box::pin(async move {
        Ok(Box::new(db_postgres::PgDriver::connect(&rt, opts).await?) as Box<dyn Driver>)
    })
}

fn oracle(
    rt: tokio::runtime::Handle,
    opts: db_core::ConnectOptions,
    _: String,
    _: bool,
) -> ConnectorFuture {
    Box::pin(async move {
        let exe = sidecar_exe()?;
        Ok(
            Box::new(SidecarDriver::spawn_driver(&rt, exe, "oracle", opts).await?)
                as Box<dyn Driver>,
        )
    })
}

fn sqlserver(
    rt: tokio::runtime::Handle,
    opts: db_core::ConnectOptions,
    _: String,
    _: bool,
) -> ConnectorFuture {
    Box::pin(async move {
        let exe = sidecar_exe()?;
        Ok(
            Box::new(SidecarDriver::spawn_driver(&rt, exe, "mssql", opts).await?)
                as Box<dyn Driver>,
        )
    })
}

fn sqlite(
    _: tokio::runtime::Handle,
    _: db_core::ConnectOptions,
    path: String,
    read_only: bool,
) -> ConnectorFuture {
    Box::pin(async move {
        Ok(Box::new(db_sqlite::SqliteDriver::connect(path, read_only).await?) as Box<dyn Driver>)
    })
}

fn redis(
    _: tokio::runtime::Handle,
    _: db_core::ConnectOptions,
    _: String,
    _: bool,
) -> ConnectorFuture {
    Box::pin(async {
        Err(DbError::new(
            ErrorKind::Internal,
            "Redis connections have no SQL driver",
        ))
    })
}

const CONNECTORS: [Connector; 6] = [
    Connector {
        kind: DbKind::Mysql,
        connect: mysql,
    },
    Connector {
        kind: DbKind::Postgres,
        connect: postgres,
    },
    Connector {
        kind: DbKind::Oracle,
        connect: oracle,
    },
    Connector {
        kind: DbKind::SqlServer,
        connect: sqlserver,
    },
    Connector {
        kind: DbKind::Sqlite,
        connect: sqlite,
    },
    Connector {
        kind: DbKind::Redis,
        connect: redis,
    },
];

pub fn connector(kind: DbKind) -> &'static Connector {
    CONNECTORS
        .iter()
        .find(|connector| connector.kind == kind)
        .expect("every DbKind has a registered connector")
}

impl DriverHandle {
    pub fn connect(
        rt: &tokio::runtime::Handle,
        conn: &SavedConnection,
        password: String,
        ro: Arc<AtomicBool>,
    ) -> impl std::future::Future<Output = Result<DriverHandle, DbError>> + Send + 'static {
        Self::connect_with_known_hosts(rt, conn, password, ro, locus_paths::known_hosts_file())
    }

    /// [`connect`](Self::connect) with the SSH `known_hosts` file given
    /// instead of taken from the app data folder.
    pub fn connect_with_known_hosts(
        rt: &tokio::runtime::Handle,
        conn: &SavedConnection,
        password: String,
        ro: Arc<AtomicBool>,
        known_hosts: Option<PathBuf>,
    ) -> impl std::future::Future<Output = Result<DriverHandle, DbError>> + Send + 'static {
        let mut opts = conn.options(password);
        let tunnel_spec = tunnel_spec(conn, known_hosts);
        let rt = rt.clone();
        let kind = conn.kind;
        let path = conn.database.clone().unwrap_or_default();
        let read_only = conn.read_only;
        let conn_id = conn.id.clone();
        let engine = engine::spec(kind).id;
        let target = conn_target(conn);
        let has_ssh = tunnel_spec.is_some();
        let has_tls = engine::spec(kind).supports_tls && conn.tls != Tls::Disabled;
        async move {
            let t0 = Instant::now();
            let _t = locus_log::time!(LOG => "connect").warn_if_gt(Duration::from_secs(10));
            locus_log::info!(
                LOG => "connecting conn={} engine={} target={} ssh={} tls={}",
                conn_id,
                engine,
                target,
                has_ssh,
                has_tls
            );
            let res: Result<DriverHandle, DbError> = async {
                // SSH step first: the driver then connects to the local end of the tunnel.
                let tunnel = match tunnel_spec {
                    Some(spec) => {
                        let t = crate::connection::tunnel::acquire(&rt, spec).await?;
                        opts.host = "127.0.0.1".into();
                        opts.port = t.local_port();
                        Some(t)
                    }
                    None => None,
                };
                let d = connector(kind)
                    .connect(rt.clone(), opts, path, read_only)
                    .await
                    .map_err(|mut e| {
                        if tunnel.is_some() {
                            e.message =
                                format!("database step (the SSH tunnel is up): {}", e.message);
                        }
                        e
                    })?;
                // Read at the end of the connect, so an unlock that happened while
                // connecting is not missed.
                let driver = DriverHandle {
                    kind,
                    inner: Arc::from(d),
                };
                if ro.load(Ordering::SeqCst) {
                    driver.set_read_only(true);
                }
                Ok(driver)
            }
            .await;
            match &res {
                Ok(_) => locus_log::info!(
                    LOG => "connected conn={} engine={} target={} ssh={} tls={} took={}ms",
                    conn_id,
                    engine,
                    target,
                    has_ssh,
                    has_tls,
                    t0.elapsed().as_millis()
                ),
                Err(e) => locus_log::warn!(
                    LOG => "connect failed conn={} engine={} target={} kind={:?} err={}",
                    conn_id,
                    engine,
                    target,
                    e.kind,
                    locus_log::truncate_for_log(&e.message, 500)
                ),
            }
            res
        }
    }
}

impl Driver for DriverHandle {
    fn kind(&self) -> &'static str {
        self.inner.kind()
    }
    fn query(&self, sql: String, opts: QueryOptions) -> QueryHandle {
        self.inner.query(sql, opts)
    }
    fn kill_session(&self, session_id: u64) -> QueryHandle {
        self.inner.kill_session(session_id)
    }
    fn execute(&self, sql: String, params: Vec<Param>, opts: QueryOptions) -> QueryHandle {
        self.inner.execute(sql, params, opts)
    }
    fn quote_identifier(&self, name: &str) -> String {
        self.inner.quote_identifier(name)
    }
    fn catalog(&self) -> Option<&dyn Catalog> {
        self.inner.catalog()
    }
    fn ident_fold(&self) -> db_core::complete::Fold {
        self.inner.ident_fold()
    }
    fn set_read_only(&self, on: bool) {
        self.inner.set_read_only(on);
    }
    fn session(
        &self,
    ) -> Pin<Box<dyn Future<Output = Result<Box<dyn Driver>, DbError>> + Send + '_>> {
        self.inner.session()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::store::Tls;

    /// Read only: `SELECT` of the version. `cargo test -p app oracle_connect -- --ignored`
    /// with ORACLE_TEST_HOST / PORT / SERVICE / USER / PASSWORD set.
    #[tokio::test]
    #[ignore = "needs a live Oracle server"]
    async fn oracle_connect() {
        let env = |n: &str| std::env::var(n).unwrap_or_else(|_| panic!("{n} is not set"));
        let conn = SavedConnection {
            env: Default::default(),
            kind: DbKind::Oracle,
            id: "t".into(),
            name: "t".into(),
            host: env("ORACLE_TEST_HOST"),
            port: env("ORACLE_TEST_PORT").parse().unwrap(),
            user: env("ORACLE_TEST_USER"),
            database: Some(env("ORACLE_TEST_SERVICE")),
            tls: Tls::Disabled,
            allow_legacy_certs: false,
            program: None,
            color: None,
            icon: None,
            read_only: false,
            ssh: None,
            mcp: None,
        };
        let d = DriverHandle::connect(
            &tokio::runtime::Handle::current(),
            &conn,
            env("ORACLE_TEST_PASSWORD"),
            Default::default(),
        )
        .await
        .unwrap_or_else(|e| panic!("{e:?}"));
        assert!(d.is_oracle() && d.catalog().is_some());
        let mut h = d.query("SELECT 1 FROM DUAL".into(), Default::default());
        let mut rows = 0;
        while let Some(ev) = h.next().await {
            if let db_core::QueryEvent::Batch(b) = ev {
                rows += b.rows();
            }
        }
        assert_eq!(rows, 1);
    }
}

#[cfg(test)]
mod wiring_tests {
    use super::*;
    use crate::connection::store::Tls;

    /// No network: the sidecar path comes from LOCUS_SIDECAR first, and an
    /// Oracle connection's service name travels as the database option.
    #[test]
    fn oracle_wiring_without_a_server() {
        let dir = std::env::temp_dir().join("wb-sidecar-test");
        let _ = std::fs::create_dir_all(&dir);
        let exe = dir.join("sidecar.exe");
        std::fs::write(&exe, b"not really").unwrap();
        assert_eq!(
            resolve_sidecar(
                Some(exe.as_os_str()),
                None,
                None,
                None,
                &dir.join("dev.exe"),
                &|_| Ok(())
            )
            .unwrap(),
            exe
        );
        let c = SavedConnection {
            env: Default::default(),
            kind: DbKind::Oracle,
            id: "o".into(),
            name: "o".into(),
            host: "db.example".into(),
            port: DbKind::Oracle.default_port(),
            user: "u".into(),
            database: Some("ORCLPDB1".into()),
            tls: Tls::Disabled,
            allow_legacy_certs: false,
            program: None,
            color: None,
            icon: None,
            read_only: false,
            ssh: None,
            mcp: None,
        };
        let o = c.options("pw".into());
        assert_eq!((o.port, o.database.as_deref()), (1521, Some("ORCLPDB1")));
        let _ = std::fs::remove_file(exe);
    }
}

/// Creates an empty SQLite database file (the connection form's "New file").
/// Fails when the file exists, so nothing is ever overwritten.
pub fn create_sqlite_file(path: &std::path::Path) -> Result<(), DbError> {
    db_sqlite::create_database(path)
}
