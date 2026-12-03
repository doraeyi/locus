//! Downloading and installing a release found by [`crate::update::update`].
//!
//! - What: the file this copy is made of ([`asset_name`], by [`Install`]): the setup for an
//!   installed copy, the portable zip for a zip copy, the single exe (sidecar embedded) for a
//!   single-exe copy. So a zip or installed copy never turns into the single exe, which unpacks
//!   an exe at run time and trips antivirus heuristics. A Scoop copy is Scoop's to update.
//! - Trust: every release file has a minisign signature (`<file>.minisig`, made by the release
//!   workflow, `scripts/ci/sign.ps1`). The file is kept only when the signature is from
//!   [`PUBLIC_KEY`] and its trusted comment (which the key signs too) is exactly
//!   `file:<name> version:<version>`, so another signed file or an older release can't be
//!   passed off as this one. Releases made before signing have no `.minisig`: they can only be
//!   downloaded by hand.
//! - Where: `%LOCALAPPDATA%\Locus\updates` (`<exe>\data\updates` when portable; `LOCUS_DATA_DIR\updates` in UI tests). A download
//!   goes to `<file>.part` and is renamed only after the check. The zip is then unpacked
//!   (only `locus.exe` and `sidecar.exe`) into the folder `locus-<version>-windows-x64-portable`
//!   next to it, which is what gets installed.
//! - Install ([`apply`], called while Locus quits): the setup runs silently and starts Locus
//!   again (`/RELAUNCH=1`, see `installer/locus.iss`); it replaces the files under Program
//!   Files itself, Locus never writes there. A single exe, or the zip's `locus.exe` and
//!   `sidecar.exe` together, are swapped in place ([`swap_all`]: each new file is first copied
//!   next to its target as `<name>.new`, then each target goes to `<name>.old` and the new one
//!   takes its name; Windows lets a running exe be renamed, not overwritten). Any failure puts
//!   every old file back. The new `locus.exe` is started with `--after-update <pid>`, which
//!   waits for this process to end. `.old` files go at the next start ([`cleanup`]).

use crate::update::update::{Install, REPO};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const LOG: locus_log::Logger = locus_log::scoped!("update");

/// The release signing key (`minisign.pub` in the repository).
pub const PUBLIC_KEY: &str = "RWRDNREpYa8EZ59rUGsAnTVNIMjNfUWhciyq6SgS2MpNZvMGj0yVAZ0s";
/// Larger downloads are refused (a release exe is tens of MB).
const MAX_SIZE: u64 = 512 << 20;

/// The release files that update one kind of copy, as named on the release page (release.yml
/// makes all three for every kind and checks they are there before publishing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    /// What is downloaded and installed.
    pub file: String,
    /// Its minisign signature, checked before the file is kept.
    pub minisig: String,
    /// Its SHA-256, for people checking by hand; the updater relies on the signature.
    pub sha256: String,
}

/// The release files that update a copy installed as `install`; `None` for Scoop. Only ever
/// this kind's file: a release without it fails the download, it never falls back to
/// another kind's file.
pub fn asset(version: &str, install: Install) -> Option<Asset> {
    let file = match install {
        Install::SingleExe => format!("locus-{version}-windows-x64.exe"),
        Install::PortableZip => format!("locus-{version}-windows-x64-portable.zip"),
        Install::Installer => format!("locus-{version}-windows-x64-setup.exe"),
        Install::Scoop => return None,
    };
    Some(Asset {
        minisig: format!("{file}.minisig"),
        sha256: format!("{file}.sha256"),
        file,
    })
}

/// The files a portable zip copy is made of, replaced together.
const ZIP_FILES: [&str; 2] = ["locus.exe", "sidecar.exe"];

pub use locus_paths::updates_dir;

/// Checks `data` against the minisign signature `sig` (the `.minisig` text): made by
/// [`PUBLIC_KEY`], trusted comment `file:<name> version:<version>`.
pub fn verify(data: &[u8], sig: &str, name: &str, version: &str) -> Result<(), String> {
    verify_with(PUBLIC_KEY, data, sig, name, version)
}

fn verify_with(key: &str, data: &[u8], sig: &str, name: &str, version: &str) -> Result<(), String> {
    let key = minisign_verify::PublicKey::from_base64(key).map_err(|e| format!("bad key: {e}"))?;
    let sig = minisign_verify::Signature::decode(sig)
        .map_err(|e| format!("unreadable signature: {e}"))?;
    key.verify(data, &sig, false)
        .map_err(|e| format!("signature check failed: {e}"))?;
    let want = format!("file:{name} version:{version}");
    if sig.trusted_comment() != want {
        return Err(format!(
            "the signature is for \"{}\", not \"{want}\"",
            sig.trusted_comment()
        ));
    }
    Ok(())
}

/// Download progress, read by the UI while [`download`] runs on another thread.
#[derive(Default, Debug)]
pub struct Progress {
    pub done: AtomicU64,
    /// 0 while unknown.
    pub total: AtomicU64,
}

impl Progress {
    /// Percent done, when the size is known.
    pub fn percent(&self) -> Option<u64> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| self.done.load(Ordering::Relaxed).min(total) * 100 / total)
    }
}

fn release_url(version: &str, file: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/v{version}/{file}")
}

/// Why a download did not give a file to install. The UI words each kind itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DlError {
    /// The release has no `.minisig` (made before releases were signed): by hand only.
    Unsigned,
    /// The file does not match its signature, or the signature is not from the release key.
    BadSignature(String),
    /// Network or disk; worth trying again.
    Failed(String),
}

impl std::fmt::Display for DlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DlError::Unsigned => f.write_str("the release has no signature"),
            DlError::BadSignature(e) | DlError::Failed(e) => f.write_str(e),
        }
    }
}

/// Downloads and checks the file that updates `install` to `version`; returns what [`apply`]
/// installs: the file, or for the portable zip the folder it was unpacked into. A file already
/// downloaded and still valid is reused. Blocking (network): call it off the UI thread.
pub fn download(version: &str, install: Install, progress: &Progress) -> Result<PathBuf, DlError> {
    let dir = updates_dir()
        .ok_or_else(|| DlError::Failed("no updates folder: LOCALAPPDATA is not set".into()))?;
    let source = GitHub(crate::update::update::agent_with(None));
    download_in(&dir, &source, PUBLIC_KEY, version, install, progress)
}

/// Where release files come from: GitHub, or a stand-in in tests.
trait Source {
    /// A small text file (a signature): the HTTP status and the body.
    fn text(&self, url: &str) -> Result<(u16, String), String>;
    /// A release file, written to `to`; an error for anything but 200.
    fn file(&self, url: &str, to: &Path, progress: &Progress) -> Result<(), String>;
}

struct GitHub(ureq::Agent);

impl Source for GitHub {
    fn text(&self, url: &str) -> Result<(u16, String), String> {
        crate::update::update::get(&self.0, url, "*/*")
    }

    fn file(&self, url: &str, to: &Path, progress: &Progress) -> Result<(), String> {
        fetch(&self.0, url, to, progress)
    }
}

/// [`download`] with the folder, the source and the signing key passed in.
fn download_in(
    dir: &Path,
    source: &dyn Source,
    key: &str,
    version: &str,
    install: Install,
    progress: &Progress,
) -> Result<PathBuf, DlError> {
    let file = download_file(dir, source, key, version, install, progress)?;
    if install != Install::PortableZip {
        return Ok(file);
    }
    let dest = portable_dir(&file);
    unpack(&file, &dest).map_err(|e| {
        locus_log::error!(LOG => "update unpack failed path={} err={}", file.display(), e);
        DlError::Failed(e)
    })?;
    locus_log::info!(LOG => "update unpacked version={} path={}", version, dest.display());
    Ok(dest)
}

/// Unpacks `locus.exe` and `sidecar.exe` from the (signature-checked) zip into `dest`,
/// through `<dest>.part`; both must be there. Other entries are skipped, and only top-level
/// names are taken, so nothing can be written outside `dest`.
fn unpack(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("{}: {e}", zip_path.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not a zip file: {e}"))?;
    // Not `with_extension`: the version's dots would count as one.
    let part = suffixed(dest, ".part");
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).map_err(|e| format!("{}: {e}", part.display()))?;
    let result = (|| {
        let mut found = 0;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let Some(name) = ZIP_FILES
                .iter()
                .find(|n| entry.is_file() && entry.name().is_ok_and(|s| s.eq_ignore_ascii_case(n)))
            else {
                continue;
            };
            let to = part.join(name);
            let mut out =
                std::fs::File::create(&to).map_err(|e| format!("{}: {e}", to.display()))?;
            let n = std::io::copy(&mut (&mut entry).take(MAX_SIZE), &mut out)
                .map_err(|e| format!("{name}: {e}"))?;
            if n != entry.size() {
                return Err(format!("{name}: unpacked {n} of {} bytes", entry.size()));
            }
            out.sync_all().map_err(|e| e.to_string())?;
            found += 1;
        }
        match ZIP_FILES.iter().find(|n| !part.join(n).is_file()) {
            Some(missing) => Err(format!("the zip has no {missing}")),
            None if found == ZIP_FILES.len() => Ok(()),
            None => Err("the zip lists a file twice".into()),
        }
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_dir_all(&part);
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(dest);
    std::fs::rename(&part, dest).map_err(|e| format!("{}: {e}", dest.display()))
}

/// `...\locus-<v>-windows-x64-portable.zip` -> `...\locus-<v>-windows-x64-portable`.
fn portable_dir(zip: &Path) -> PathBuf {
    let s = zip.to_string_lossy();
    PathBuf::from(s.strip_suffix(".zip").unwrap_or(&s).to_string())
}

/// `path` with `suffix` appended to its last component (`locus.exe` -> `locus.exe.old`).
fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Fetches `install`'s release file into `dir` and keeps it only when its signature checks out
/// with `key`; a valid file already there is reused.
fn download_file(
    dir: &Path,
    source: &dyn Source,
    key: &str,
    version: &str,
    install: Install,
    progress: &Progress,
) -> Result<PathBuf, DlError> {
    let failed = |e: String| DlError::Failed(e);
    let Asset {
        file: name,
        minisig,
        ..
    } = asset(version, install)
        .ok_or_else(|| failed("this copy is updated by its package manager".into()))?;
    std::fs::create_dir_all(dir).map_err(|e| failed(format!("{}: {e}", dir.display())))?;
    let target = dir.join(&name);
    let sig_path = dir.join(&minisig);
    if let (Ok(data), Ok(sig)) = (std::fs::read(&target), std::fs::read_to_string(&sig_path))
        && verify_with(key, &data, &sig, &name, version).is_ok()
    {
        let n = data.len() as u64;
        progress.total.store(n, Ordering::Relaxed);
        progress.done.store(n, Ordering::Relaxed);
        locus_log::info!(
            LOG => "update download reused_cached version={} path={} bytes={}",
            version,
            target.display(),
            n
        );
        return Ok(target);
    }

    locus_log::info!(LOG => "update download started version={} asset={}", version, name);
    // The signature first: a release without one (made before signing, or missing this kind's
    // file) is not downloaded at all.
    let sig = match source
        .text(&release_url(version, &minisig))
        .map_err(failed)?
    {
        (200, body) => body,
        (404, _) => {
            locus_log::warn!(LOG => "update download unsigned version={} asset={}", version, name);
            return Err(DlError::Unsigned);
        }
        (s, _) => return Err(failed(format!("GitHub answered {s} for the signature"))),
    };

    let part = dir.join(format!("{name}.part"));
    let result = source
        .file(&release_url(version, &name), &part, progress)
        .map_err(failed)
        .and_then(|()| {
            let data = std::fs::read(&part).map_err(|e| failed(e.to_string()))?;
            verify_with(key, &data, &sig, &name, version).map_err(|e| {
                locus_log::error!(
                    LOG => "update signature verification failed version={} asset={} err={}",
                    version,
                    name,
                    e
                );
                DlError::BadSignature(e)
            })
        });
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::write(&sig_path, &sig).map_err(|e| failed(e.to_string()))?;
    let _ = std::fs::remove_file(&target);
    std::fs::rename(&part, &target).map_err(|e| failed(e.to_string()))?;
    locus_log::info!(
        LOG => "update download finished version={} path={} bytes={}",
        version,
        target.display(),
        progress.done.load(Ordering::Relaxed)
    );
    Ok(target)
}

fn fetch(agent: &ureq::Agent, url: &str, to: &Path, progress: &Progress) -> Result<(), String> {
    let mut r = agent.get(url).call().map_err(|e| e.to_string())?;
    let status = r.status().as_u16();
    if status != 200 {
        return Err(format!("GitHub answered {status} for the download"));
    }
    let total = r
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(0);
    if total > MAX_SIZE {
        return Err(format!("the download is too large ({total} bytes)"));
    }
    progress.total.store(total, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let mut body = r.body_mut().with_config().limit(MAX_SIZE).reader();
    let mut file = std::fs::File::create(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let mut buf = vec![0u8; 64 << 10];
    loop {
        let n = body.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        progress.done.fetch_add(n as u64, Ordering::Relaxed);
    }
    file.sync_all().map_err(|e| e.to_string())
}

/// At start: removes the `locus.exe.old*` / `sidecar.exe.old*` a swap left next to the exe
/// (one still running, an old sidecar, stays until a later start), and downloads that are not
/// for `keep` (the newer version still waiting, if any), unpacked folders included.
pub fn cleanup(keep: Option<&str>) {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf));
    cleanup_in(exe_dir.as_deref(), updates_dir().as_deref(), keep);
}

/// [`cleanup`] with the exe's folder and the updates folder passed in.
fn cleanup_in(exe_dir: Option<&Path>, updates: Option<&Path>, keep: Option<&str>) {
    if let Some(dir) = exe_dir {
        remove_old_files(dir);
    }
    let Some(dir) = updates else { return };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let prefix = keep.map(|v| format!("locus-{v}-"));
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let kept = prefix
            .as_deref()
            .is_some_and(|p| name.starts_with(p) && !name.ends_with(".part"));
        if !kept {
            let p = e.path();
            let _ = if p.is_dir() {
                std::fs::remove_dir_all(&p)
            } else {
                std::fs::remove_file(&p)
            };
        }
    }
}

/// Best effort: the `.old` files of [`swap_all`] in `dir`.
fn remove_old_files(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if ZIP_FILES
            .iter()
            .any(|f| name.starts_with(&format!("{f}.old")))
        {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn old_path(exe: &Path) -> PathBuf {
    suffixed(exe, ".old")
}

/// What replaces what for a copy swapped in place: (file next to `exe`, its new version).
/// `file` is the single exe, or for the zip the folder [`download`] unpacked it into.
fn swap_plan(exe: &Path, file: &Path, install: Install) -> Vec<(PathBuf, PathBuf)> {
    match install {
        Install::PortableZip => {
            let dir = exe.parent().unwrap_or(Path::new("."));
            // locus.exe under the running exe's own name, sidecar.exe next to it.
            vec![
                (exe.to_path_buf(), file.join(ZIP_FILES[0])),
                (dir.join(ZIP_FILES[1]), file.join(ZIP_FILES[1])),
            ]
        }
        _ => vec![(exe.to_path_buf(), file.to_path_buf())],
    }
}

/// Installs the checked download `file` (see [`download`]) for a copy installed as
/// `install`. Called while Locus quits; `relaunch` starts the new version afterwards.
pub fn apply(file: &Path, install: Install, relaunch: bool) -> Result<(), String> {
    match install {
        // The setup replaces the installed files (Program Files included) itself.
        Install::Installer => {
            let mut cmd = std::process::Command::new(file);
            cmd.args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]);
            if relaunch {
                cmd.arg("/RELAUNCH=1");
            }
            cmd.spawn()
                .map(drop)
                .map_err(|e| format!("cannot start the installer: {e}"))
        }
        Install::SingleExe | Install::PortableZip => {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            swap_all(&swap_plan(&exe, file, install))?;
            if relaunch {
                std::process::Command::new(&exe)
                    .args(["--after-update", &std::process::id().to_string()])
                    .spawn()
                    .map_err(|e| format!("updated, but cannot start it: {e}"))?;
            }
            Ok(())
        }
        Install::Scoop => Err("this copy is updated by Scoop".into()),
    }
}

/// Whether a portable copy can be swapped: its folder takes a new file. Checked before Locus
/// quits for the update, so a read-only folder is reported instead of failing at quit.
pub fn can_swap() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let probe = exe.with_extension("exe.write-test");
    std::fs::write(&probe, b"").map_err(|e| {
        format!(
            "{}: {e}",
            exe.parent()
                .map(|d| d.display().to_string())
                .unwrap_or_default()
        )
    })?;
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

/// Puts each `(target, new)` pair's `new` in place of `target`, all or none. Targets may be
/// running (Windows lets a running exe be renamed, not overwritten) or missing (then there is
/// nothing to keep).
///
/// 1. Stage: every `new` is copied to `<target>.new`, so the slow part and a full disk fail
///    before anything is touched.
/// 2. Aside: every existing target is renamed to `<target>.old` (`.old-<pid>` when an older
///    `.old` is still running and can't be removed).
/// 3. In place: every `<target>.new` is renamed to `<target>`.
///
/// A failure in 2 or 3 removes what was put in place and renames every old file back.
fn swap_all(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let staged: Vec<PathBuf> = pairs.iter().map(|(t, _)| suffixed(t, ".new")).collect();
    let unstage = || {
        for s in &staged {
            let _ = std::fs::remove_file(s);
        }
    };
    for ((target, new), s) in pairs.iter().zip(&staged) {
        if let Err(e) = std::fs::copy(new, s) {
            unstage();
            return Err(format!("cannot write next to {}: {e}", target.display()));
        }
    }
    // (target, where the old one went), for the roll back.
    let mut aside: Vec<(&Path, PathBuf)> = Vec::new();
    let restore = |aside: &[(&Path, PathBuf)]| {
        for (t, old) in aside.iter().rev() {
            let _ = std::fs::rename(old, t);
        }
    };
    for (target, _) in pairs {
        if !target.exists() {
            continue;
        }
        let mut old = old_path(target);
        if std::fs::remove_file(&old).is_err() && old.exists() {
            old = suffixed(target, &format!(".old-{}", std::process::id()));
            let _ = std::fs::remove_file(&old);
        }
        if let Err(e) = std::fs::rename(target, &old) {
            restore(&aside);
            unstage();
            return Err(format!("cannot move {} aside: {e}", target.display()));
        }
        aside.push((target, old));
    }
    for (i, ((target, _), s)) in pairs.iter().zip(&staged).enumerate() {
        if let Err(e) = std::fs::rename(s, target) {
            for (t, _) in &pairs[..i] {
                let _ = std::fs::remove_file(t);
            }
            restore(&aside);
            unstage();
            return Err(format!(
                "cannot put the new {} in place: {e}",
                target.display()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Throwaway key and a signature of DATA made with `minisign -S -t
    /// "file:locus-9.9.9-windows-x64.exe version:9.9.9"`.
    const TEST_KEY: &str = "RWRgF3i/UBrPSTPpMxIcOBCB+2vxc8p4TkOntNkvww24F8vGzRbBUyw9";
    const DATA: &[u8] = b"locus update test payload";
    const SIG: &str = "untrusted comment: signature from minisign secret key
RURgF3i/UBrPSbehqsX3XKwfOkdSlSNFmd89wUqYQlNxuDbfmn3Xwv+nT3YFRMWVYrUauCcMz3xe7oMx5HkN5sBhSwSgpM6cIgM=
trusted comment: file:locus-9.9.9-windows-x64.exe version:9.9.9
V10Pnj5QHOIWziHSusDZjSnoODyKZ+w0/Mtwbul60OyJ+hOGAn3WO75QF/3t6x7LLFf9xH4/AsGqcdimVVedAg==
";
    const NAME: &str = "locus-9.9.9-windows-x64.exe";

    #[test]
    fn signature_must_match_key_file_and_version() {
        assert_eq!(verify_with(TEST_KEY, DATA, SIG, NAME, "9.9.9"), Ok(()));
        // Changed bytes.
        assert!(verify_with(TEST_KEY, b"locus update test payloaD", SIG, NAME, "9.9.9").is_err());
        // Another file or an older version under the same signature.
        let e = verify_with(
            TEST_KEY,
            DATA,
            SIG,
            "locus-9.9.9-windows-x64-setup.exe",
            "9.9.9",
        );
        assert!(
            e.unwrap_err()
                .contains("not \"file:locus-9.9.9-windows-x64-setup.exe")
        );
        assert!(verify_with(TEST_KEY, DATA, SIG, NAME, "9.9.8").is_err());
        // The release key did not make this signature.
        assert!(
            verify(DATA, SIG, NAME, "9.9.9")
                .unwrap_err()
                .contains("signature check failed")
        );
        // A trusted comment edited by hand breaks the signature.
        let forged = SIG.replace("version:9.9.9", "version:9.9.10");
        assert!(verify_with(TEST_KEY, DATA, &forged, NAME, "9.9.10").is_err());
        assert!(verify_with(TEST_KEY, DATA, "garbage", NAME, "9.9.9").is_err());
    }

    #[test]
    fn release_key_parses() {
        assert!(minisign_verify::PublicKey::from_base64(PUBLIC_KEY).is_ok());
    }

    fn asset_of(version: &str, install: Install) -> Asset {
        asset(version, install).unwrap()
    }

    #[test]
    fn single_exe_asset() {
        let a = asset_of("0.2.0", Install::SingleExe);
        assert_eq!(a.file, "locus-0.2.0-windows-x64.exe");
        assert_eq!(a.minisig, "locus-0.2.0-windows-x64.exe.minisig");
        assert_eq!(a.sha256, "locus-0.2.0-windows-x64.exe.sha256");
    }

    #[test]
    fn portable_zip_asset() {
        let a = asset_of("0.2.0", Install::PortableZip);
        assert_eq!(a.file, "locus-0.2.0-windows-x64-portable.zip");
        assert_eq!(a.minisig, "locus-0.2.0-windows-x64-portable.zip.minisig");
        assert_eq!(a.sha256, "locus-0.2.0-windows-x64-portable.zip.sha256");
    }

    #[test]
    fn installer_asset() {
        let a = asset_of("0.2.0-rc.1", Install::Installer);
        assert_eq!(a.file, "locus-0.2.0-rc.1-windows-x64-setup.exe");
        assert_eq!(a.minisig, "locus-0.2.0-rc.1-windows-x64-setup.exe.minisig");
        assert_eq!(a.sha256, "locus-0.2.0-rc.1-windows-x64-setup.exe.sha256");
    }

    #[test]
    fn scoop_has_no_asset() {
        assert_eq!(asset("0.2.0", Install::Scoop), None);
        let d = temp("scoop-dl");
        let src = FakeRelease::default();
        let e = download_in(
            &d,
            &src,
            TEST_KEY,
            "9.9.9",
            Install::Scoop,
            &Progress::default(),
        )
        .unwrap_err();
        assert!(matches!(e, DlError::Failed(m) if m.contains("package manager")));
        assert!(src.asked().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn every_kind_has_its_own_files() {
        let kinds = [Install::SingleExe, Install::PortableZip, Install::Installer];
        let files: Vec<String> = kinds.iter().map(|k| asset_of("1.0.0", *k).file).collect();
        for (i, f) in files.iter().enumerate() {
            assert_eq!(files.iter().filter(|g| *g == f).count(), 1, "{f}");
            // The names release.yml gives the files ("$base.exe", "$base-portable.zip",
            // "$base-setup.exe" with $base = locus-<v>-windows-x64).
            let base = "locus-1.0.0-windows-x64";
            assert_eq!(
                *f,
                [
                    format!("{base}.exe"),
                    format!("{base}-portable.zip"),
                    format!("{base}-setup.exe")
                ][i]
            );
        }
        assert_eq!(
            release_url("0.2.0", "locus-0.2.0-windows-x64.exe"),
            "https://github.com/sao-coding/locus/releases/download/v0.2.0/locus-0.2.0-windows-x64.exe"
        );
    }

    /// A release on a stand-in for GitHub: file name -> bytes. Records what was asked for.
    #[derive(Default)]
    struct FakeRelease {
        files: std::collections::HashMap<String, Vec<u8>>,
        asked: std::cell::RefCell<Vec<String>>,
    }

    impl FakeRelease {
        fn with(mut self, name: &str, data: &[u8]) -> Self {
            self.files.insert(name.to_string(), data.to_vec());
            self
        }

        /// `name` and its signature by `signer`, trusted comment for `version`.
        fn signed(self, signer: &TestSigner, name: &str, version: &str, data: &[u8]) -> Self {
            let sig = signer.sign(data, &format!("file:{name} version:{version}"));
            self.with(name, data)
                .with(&format!("{name}.minisig"), sig.as_bytes())
        }

        fn lookup(&self, url: &str) -> Option<&Vec<u8>> {
            self.asked.borrow_mut().push(url.to_string());
            let name = url.rsplit('/').next().unwrap();
            self.files.get(name)
        }

        fn asked(&self) -> Vec<String> {
            self.asked
                .borrow()
                .iter()
                .map(|u| u.rsplit('/').next().unwrap().to_string())
                .collect()
        }
    }

    impl Source for FakeRelease {
        fn text(&self, url: &str) -> Result<(u16, String), String> {
            Ok(match self.lookup(url) {
                Some(b) => (200, String::from_utf8(b.clone()).unwrap()),
                None => (404, String::new()),
            })
        }

        fn file(&self, url: &str, to: &Path, _: &Progress) -> Result<(), String> {
            match self.lookup(url) {
                Some(b) => std::fs::write(to, b).map_err(|e| e.to_string()),
                None => Err("GitHub answered 404 for the download".into()),
            }
        }
    }

    /// Minisign signatures from a throwaway key, made here: the prehashed `ED` form that
    /// `minisign -S` writes (BLAKE2b-512 of the file signed with Ed25519, then the signature
    /// and the trusted comment signed again).
    struct TestSigner {
        key: ed25519_dalek::SigningKey,
        id: [u8; 8],
    }

    impl TestSigner {
        fn new(seed: u8) -> Self {
            TestSigner {
                key: ed25519_dalek::SigningKey::from_bytes(&[seed; 32]),
                id: [seed, 1, 2, 3, 4, 5, 6, 7],
            }
        }

        fn public(&self) -> String {
            use base64::Engine;
            let mut b = b"Ed".to_vec();
            b.extend(self.id);
            b.extend(self.key.verifying_key().to_bytes());
            base64::engine::general_purpose::STANDARD.encode(b)
        }

        fn sign(&self, data: &[u8], trusted: &str) -> String {
            use base64::Engine;
            use blake2::Digest;
            use ed25519_dalek::Signer;
            let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
            let hash = blake2::Blake2b512::digest(data);
            let sig = self.key.sign(&hash).to_bytes();
            let mut line = b"ED".to_vec();
            line.extend(self.id);
            line.extend(sig);
            let mut global = sig.to_vec();
            global.extend(trusted.as_bytes());
            let global = self.key.sign(&global).to_bytes();
            format!(
                "untrusted comment: test key\n{}\ntrusted comment: {trusted}\n{}\n",
                b64(&line),
                b64(&global)
            )
        }
    }

    #[test]
    fn test_signer_makes_signatures_the_check_accepts() {
        let s = TestSigner::new(9);
        let sig = s.sign(b"data", "file:a version:1.0.0");
        assert_eq!(
            verify_with(&s.public(), b"data", &sig, "a", "1.0.0"),
            Ok(())
        );
        assert!(verify_with(&s.public(), b"datA", &sig, "a", "1.0.0").is_err());
        assert!(verify_with(&TestSigner::new(8).public(), b"data", &sig, "a", "1.0.0").is_err());
    }

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    const ZIP: &str = "locus-9.9.9-windows-x64-portable.zip";

    fn good_zip() -> Vec<u8> {
        zip_bytes(&[
            ("locus.exe", b"new app"),
            ("sidecar.exe", b"new sidecar"),
            ("LICENSE", b"agpl"),
        ])
    }

    /// Every file in `dir`, sorted.
    fn listing(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .map(|r| {
                r.flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    #[test]
    fn portable_update_checks_the_signature_then_unpacks_the_two_exes() {
        let d = temp("dl-zip");
        let s = TestSigner::new(1);
        let src = FakeRelease::default().signed(&s, ZIP, "9.9.9", &good_zip());
        let p = Progress::default();
        let staged = download_in(&d, &src, &s.public(), "9.9.9", Install::PortableZip, &p).unwrap();
        assert_eq!(staged, d.join("locus-9.9.9-windows-x64-portable"));
        assert_eq!(listing(&staged), ["locus.exe", "sidecar.exe"]);
        assert_eq!(std::fs::read(staged.join("locus.exe")).unwrap(), b"new app");
        assert_eq!(src.asked(), [format!("{ZIP}.minisig"), ZIP.to_string()]);
        assert_eq!(
            listing(&d),
            [
                "locus-9.9.9-windows-x64-portable",
                "locus-9.9.9-windows-x64-portable.zip",
                "locus-9.9.9-windows-x64-portable.zip.minisig"
            ]
        );

        // Again: the checked zip is reused (no request) and unpacked afresh.
        std::fs::write(staged.join("locus.exe"), b"tampered").unwrap();
        let none = FakeRelease::default();
        let again = download_in(&d, &none, &s.public(), "9.9.9", Install::PortableZip, &p).unwrap();
        assert_eq!(again, staged);
        assert_eq!(std::fs::read(staged.join("locus.exe")).unwrap(), b"new app");
        assert!(none.asked().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn portable_update_with_a_bad_signature_stages_nothing() {
        let s = TestSigner::new(1);
        // Signed by another key; the bytes changed after signing; signed for the single
        // exe's name; signed for another version.
        let other = TestSigner::new(2);
        let cases: Vec<(&str, FakeRelease)> = vec![
            (
                "other key",
                FakeRelease::default().signed(&other, ZIP, "9.9.9", &good_zip()),
            ),
            ("changed bytes", {
                let r = FakeRelease::default().signed(&s, ZIP, "9.9.9", &good_zip());
                let mut bad = good_zip();
                let n = bad.len();
                bad[n / 2] ^= 0xff;
                r.with(ZIP, &bad)
            }),
            ("another file", {
                let sig = s.sign(
                    &good_zip(),
                    "file:locus-9.9.9-windows-x64.exe version:9.9.9",
                );
                FakeRelease::default()
                    .with(ZIP, &good_zip())
                    .with(&format!("{ZIP}.minisig"), sig.as_bytes())
            }),
            ("another version", {
                let sig = s.sign(&good_zip(), &format!("file:{ZIP} version:9.9.8"));
                FakeRelease::default()
                    .with(ZIP, &good_zip())
                    .with(&format!("{ZIP}.minisig"), sig.as_bytes())
            }),
            (
                "garbage signature",
                FakeRelease::default()
                    .with(ZIP, &good_zip())
                    .with(&format!("{ZIP}.minisig"), b"not a signature"),
            ),
        ];
        for (what, src) in cases {
            let d = temp("dl-badsig");
            let e = download_in(
                &d,
                &src,
                &s.public(),
                "9.9.9",
                Install::PortableZip,
                &Progress::default(),
            )
            .unwrap_err();
            assert!(matches!(e, DlError::BadSignature(_)), "{what}: {e:?}");
            assert!(listing(&d).is_empty(), "{what}: {:?}", listing(&d));
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn portable_update_without_the_sidecar_in_the_zip_fails() {
        let d = temp("dl-nosc");
        let s = TestSigner::new(1);
        let zip = zip_bytes(&[("locus.exe", b"app")]);
        let src = FakeRelease::default().signed(&s, ZIP, "9.9.9", &zip);
        let e = download_in(
            &d,
            &src,
            &s.public(),
            "9.9.9",
            Install::PortableZip,
            &Progress::default(),
        )
        .unwrap_err();
        assert!(
            matches!(&e, DlError::Failed(m) if m.contains("sidecar.exe")),
            "{e:?}"
        );
        assert!(!d.join("locus-9.9.9-windows-x64-portable").exists());
        assert!(!d.join("locus-9.9.9-windows-x64-portable.part").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A release without this kind's file never falls back to another kind's.
    #[test]
    fn release_without_this_kinds_file_fails_and_asks_for_nothing_else() {
        let s = TestSigner::new(1);
        let all = |skip: Install| {
            let mut r = FakeRelease::default();
            for k in [Install::SingleExe, Install::PortableZip, Install::Installer] {
                if k != skip {
                    r = r.signed(&s, &asset_of("9.9.9", k).file, "9.9.9", b"payload");
                }
            }
            r
        };
        for kind in [Install::SingleExe, Install::PortableZip, Install::Installer] {
            let want = asset_of("9.9.9", kind);
            let src = all(kind);
            let d = temp("dl-missing");
            let e = download_in(&d, &src, &s.public(), "9.9.9", kind, &Progress::default())
                .unwrap_err();
            assert_eq!(e, DlError::Unsigned, "{kind:?}");
            assert_eq!(src.asked(), std::slice::from_ref(&want.minisig), "{kind:?}");
            assert!(listing(&d).is_empty());

            // The signature is there but the file is not: a failure, still nothing else.
            let src = all(kind).with(&want.minisig, s.sign(b"x", "t").as_bytes());
            let e = download_in(&d, &src, &s.public(), "9.9.9", kind, &Progress::default())
                .unwrap_err();
            assert!(
                matches!(&e, DlError::Failed(m) if m.contains("404")),
                "{e:?}"
            );
            assert_eq!(src.asked(), [want.minisig.clone(), want.file.clone()]);
            assert!(listing(&d).is_empty(), "{:?}", listing(&d));
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn single_exe_and_installer_updates_are_kept_as_downloaded() {
        let s = TestSigner::new(1);
        for kind in [Install::SingleExe, Install::Installer] {
            let d = temp("dl-file");
            let a = asset_of("9.9.9", kind);
            let src = FakeRelease::default().signed(&s, &a.file, "9.9.9", b"exe bytes");
            let p =
                download_in(&d, &src, &s.public(), "9.9.9", kind, &Progress::default()).unwrap();
            assert_eq!(p, d.join(&a.file));
            assert_eq!(std::fs::read(&p).unwrap(), b"exe bytes");
            assert_eq!(listing(&d), [a.file.clone(), a.minisig.clone()]);
            let _ = std::fs::remove_dir_all(&d);
        }
    }

    #[test]
    fn cleanup_keeps_only_the_waiting_version() {
        let d = temp("cleanup");
        let (app, upd) = (d.join("app"), d.join("updates"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(upd.join("locus-1.0.0-windows-x64-portable")).unwrap();
        std::fs::create_dir_all(upd.join("locus-2.0.0-windows-x64-portable")).unwrap();
        for f in [
            "locus-1.0.0-windows-x64-portable.zip",
            "locus-2.0.0-windows-x64-portable.zip",
            "locus-2.0.0-windows-x64-portable.zip.minisig",
            "locus-2.0.0-windows-x64-portable.zip.part",
        ] {
            std::fs::write(upd.join(f), b"").unwrap();
        }
        std::fs::create_dir_all(upd.join("locus-2.0.0-windows-x64-portable.part")).unwrap();
        for f in [
            "locus.exe",
            "locus.exe.old",
            "sidecar.exe",
            "sidecar.exe.old-77",
        ] {
            std::fs::write(app.join(f), b"").unwrap();
        }
        cleanup_in(Some(&app), Some(&upd), Some("2.0.0"));
        assert_eq!(listing(&app), ["locus.exe", "sidecar.exe"]);
        assert_eq!(
            listing(&upd),
            [
                "locus-2.0.0-windows-x64-portable",
                "locus-2.0.0-windows-x64-portable.zip",
                "locus-2.0.0-windows-x64-portable.zip.minisig"
            ]
        );
        // Nothing waiting: everything goes.
        cleanup_in(None, Some(&upd), None);
        assert!(listing(&upd).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("locus-upd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn swap(exe: &Path, new: &Path) -> Result<(), String> {
        swap_all(&swap_plan(exe, new, Install::SingleExe))
    }

    #[test]
    fn swap_keeps_the_old_exe_aside() {
        let d = temp("swap");
        let exe = d.join("locus.exe");
        let new = d.join("download.exe");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&new, b"new").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(old_path(&exe)).unwrap(), b"old");
        assert!(!exe.with_extension("exe.new").exists());
        // A second swap replaces the earlier .old.
        std::fs::write(&new, b"newer").unwrap();
        swap(&exe, &new).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"newer");
        assert_eq!(std::fs::read(old_path(&exe)).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn swap_fails_cleanly_when_the_download_is_missing() {
        let d = temp("swap-fail");
        let exe = d.join("locus.exe");
        std::fs::write(&exe, b"old").unwrap();
        assert!(swap(&exe, &d.join("missing.exe")).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(!old_path(&exe).exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn swap_plan_per_install_kind() {
        let exe = Path::new(r"D:\Locus\locus.exe");
        let staged = Path::new(r"C:\u\locus-1.0.0-windows-x64-portable");
        assert_eq!(
            swap_plan(exe, staged, Install::PortableZip),
            vec![
                (exe.to_path_buf(), staged.join("locus.exe")),
                (
                    PathBuf::from(r"D:\Locus\sidecar.exe"),
                    staged.join("sidecar.exe")
                ),
            ]
        );
        let single = Path::new(r"C:\u\locus-1.0.0-windows-x64.exe");
        assert_eq!(
            swap_plan(exe, single, Install::SingleExe),
            vec![(exe.to_path_buf(), single.to_path_buf())]
        );
        assert_eq!(
            portable_dir(Path::new(r"C:\u\locus-1.0.0-rc.1-windows-x64-portable.zip")),
            PathBuf::from(r"C:\u\locus-1.0.0-rc.1-windows-x64-portable")
        );
    }

    /// A zip copy: locus.exe and sidecar.exe are replaced together, both olds kept aside.
    #[test]
    fn swap_all_replaces_both_zip_files() {
        let d = temp("swap-zip");
        let (app, staged) = (d.join("app"), d.join("staged"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&staged).unwrap();
        let exe = app.join("locus.exe");
        std::fs::write(&exe, b"old app").unwrap();
        std::fs::write(app.join("sidecar.exe"), b"old sidecar").unwrap();
        std::fs::write(staged.join("locus.exe"), b"new app").unwrap();
        std::fs::write(staged.join("sidecar.exe"), b"new sidecar").unwrap();

        swap_all(&swap_plan(&exe, &staged, Install::PortableZip)).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new app");
        assert_eq!(
            std::fs::read(app.join("sidecar.exe")).unwrap(),
            b"new sidecar"
        );
        assert_eq!(
            std::fs::read(app.join("locus.exe.old")).unwrap(),
            b"old app"
        );
        assert_eq!(
            std::fs::read(app.join("sidecar.exe.old")).unwrap(),
            b"old sidecar"
        );
        assert!(!app.join("locus.exe.new").exists() && !app.join("sidecar.exe.new").exists());

        // The next start clears the .old files.
        remove_old_files(&app);
        let mut left: Vec<_> = std::fs::read_dir(&app)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["locus.exe", "sidecar.exe"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A portable copy keeps its data in `data\` next to the exes, and its downloads in
    /// `data\updates`. Updating swaps the two exes only: every data file stays as it was, even
    /// when the new zip carries its own `data\` (its README).
    #[test]
    fn portable_update_leaves_the_data_folder_untouched() {
        let app = temp("swap-data");
        let data = app.join("data");
        let updates = data.join("updates");
        std::fs::create_dir_all(data.join("diagrams")).unwrap();
        std::fs::create_dir_all(&updates).unwrap();
        let exe = app.join("locus.exe");
        std::fs::write(&exe, b"old app").unwrap();
        std::fs::write(app.join("sidecar.exe"), b"old sidecar").unwrap();
        let files: [(&str, &[u8]); 5] = [
            ("settings.json", b"{\"theme\":\"dark\"}"),
            ("connections.json", b"[{\"name\":\"prod\"}]"),
            ("history.json", b"[]"),
            ("audit.log", b"{\"sql\":\"DELETE\"}\n"),
            ("diagrams/c__s.json", b"{}"),
        ];
        for (name, body) in files {
            std::fs::write(data.join(name), body).unwrap();
        }

        let zip = updates.join("locus-9.9.9-windows-x64-portable.zip");
        std::fs::write(
            &zip,
            zip_bytes(&[
                ("locus.exe", b"new app"),
                ("sidecar.exe", b"new sidecar"),
                ("data/README.txt", b"readme"),
                ("data/settings.json", b"{}"),
            ]),
        )
        .unwrap();
        let staged = updates.join("locus-9.9.9-windows-x64-portable");
        unpack(&zip, &staged).unwrap();
        swap_all(&swap_plan(&exe, &staged, Install::PortableZip)).unwrap();
        remove_old_files(&app);
        cleanup_in(Some(&app), Some(&updates), None);

        assert_eq!(std::fs::read(&exe).unwrap(), b"new app");
        assert_eq!(
            std::fs::read(app.join("sidecar.exe")).unwrap(),
            b"new sidecar"
        );
        for (name, body) in files {
            assert_eq!(std::fs::read(data.join(name)).unwrap(), body, "{name}");
        }
        assert!(!data.join("README.txt").exists());
        let mut top = listing(&app);
        top.sort();
        assert_eq!(top, ["data", "locus.exe", "sidecar.exe"]);
        let _ = std::fs::remove_dir_all(&app);
    }

    /// No sidecar.exe beside the exe yet (a dev build, or one deleted): it is just added.
    #[test]
    fn swap_all_adds_a_missing_sidecar() {
        let d = temp("swap-add");
        let staged = d.join("staged");
        std::fs::create_dir_all(&staged).unwrap();
        let exe = d.join("locus.exe");
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(staged.join("locus.exe"), b"new").unwrap();
        std::fs::write(staged.join("sidecar.exe"), b"sc").unwrap();
        swap_all(&swap_plan(&exe, &staged, Install::PortableZip)).unwrap();
        assert_eq!(std::fs::read(d.join("sidecar.exe")).unwrap(), b"sc");
        assert!(!d.join("sidecar.exe.old").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// sidecar.exe can't be moved (opened without delete sharing): locus.exe, already moved
    /// aside, is put back, and nothing new is left behind.
    #[test]
    fn swap_all_rolls_back_when_one_file_is_locked() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = temp("swap-locked");
        let staged = d.join("staged");
        std::fs::create_dir_all(&staged).unwrap();
        let exe = d.join("locus.exe");
        let sidecar = d.join("sidecar.exe");
        std::fs::write(&exe, b"old app").unwrap();
        std::fs::write(&sidecar, b"old sidecar").unwrap();
        std::fs::write(staged.join("locus.exe"), b"new app").unwrap();
        std::fs::write(staged.join("sidecar.exe"), b"new sidecar").unwrap();
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ only: no rename
            .open(&sidecar)
            .unwrap();

        let e = swap_all(&swap_plan(&exe, &staged, Install::PortableZip)).unwrap_err();
        assert!(e.contains("sidecar.exe"), "{e}");
        drop(lock);
        assert_eq!(std::fs::read(&exe).unwrap(), b"old app");
        assert_eq!(std::fs::read(&sidecar).unwrap(), b"old sidecar");
        for leftover in [
            "locus.exe.old",
            "locus.exe.new",
            "sidecar.exe.old",
            "sidecar.exe.new",
        ] {
            assert!(!d.join(leftover).exists(), "{leftover}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut w = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn unpack_takes_only_the_two_exes() {
        let d = temp("unpack");
        let zip = d.join("locus-1.0.0-windows-x64-portable.zip");
        write_zip(
            &zip,
            &[
                ("LICENSE", b"agpl"),
                ("locus.exe", b"app"),
                ("../evil.exe", b"x"),
                ("sub/sidecar.exe", b"nested"),
                ("Sidecar.exe", b"sc"),
            ],
        );
        let dest = portable_dir(&zip);
        unpack(&zip, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join("locus.exe")).unwrap(), b"app");
        assert_eq!(std::fs::read(dest.join("sidecar.exe")).unwrap(), b"sc");
        let n = std::fs::read_dir(&dest).unwrap().count();
        assert_eq!(n, 2);
        assert!(!d.join("evil.exe").exists());
        assert!(!suffixed(&dest, ".part").exists());
        // Again over the earlier result (a reused download).
        unpack(&zip, &dest).unwrap();
        assert_eq!(std::fs::read(dest.join("locus.exe")).unwrap(), b"app");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Only the top-level `locus.exe` and `sidecar.exe` are taken: entries with the same file
    /// name under a folder, behind `../`, or as an absolute path are skipped, and nothing is
    /// written outside the folder.
    #[test]
    fn unpack_skips_nested_traversal_and_absolute_entries() {
        let d = temp("unpack-evil");
        let inner = d.join("a").join("b");
        std::fs::create_dir_all(&inner).unwrap();
        let zip = inner.join("p.zip");
        std::fs::write(
            &zip,
            zip_bytes(&[
                ("../locus.exe", b"up one"),
                ("../../sidecar.exe", b"up two"),
                ("..\\locus.exe", b"backslash up"),
                ("/locus.exe", b"root"),
                ("C:/sidecar.exe", b"drive"),
                ("C:\\Windows\\locus.exe", b"drive backslash"),
                ("bin/locus.exe", b"nested"),
                ("locus-1.0/sidecar.exe", b"nested 2"),
                ("locus.exe", b"top app"),
                ("readme.txt", b"extra"),
                ("sidecar.exe", b"top sidecar"),
                ("LICENSE", b"extra"),
            ]),
        )
        .unwrap();
        let dest = inner.join("p");
        unpack(&zip, &dest).unwrap();
        assert_eq!(listing(&dest), ["locus.exe", "sidecar.exe"]);
        assert_eq!(std::fs::read(dest.join("locus.exe")).unwrap(), b"top app");
        assert_eq!(
            std::fs::read(dest.join("sidecar.exe")).unwrap(),
            b"top sidecar"
        );
        // Nothing next to or above the folder.
        assert_eq!(listing(&inner), ["p", "p.zip"]);
        assert_eq!(listing(&d.join("a")), ["b"]);
        assert_eq!(listing(&d), ["a"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unpack_refuses_a_zip_listing_an_exe_twice() {
        let d = temp("unpack-twice");
        let zip = d.join("p.zip");
        std::fs::write(
            &zip,
            zip_bytes(&[
                ("locus.exe", b"one"),
                ("sidecar.exe", b"sc"),
                ("LOCUS.EXE", b"two"),
            ]),
        )
        .unwrap();
        let e = unpack(&zip, &d.join("p")).unwrap_err();
        assert!(e.contains("twice"), "{e}");
        assert!(!d.join("p").exists() && !d.join("p.part").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Leftovers of a swap that crashed half way: `.new` files (staged, never moved in) and
    /// `.old` files (kept from an earlier update). The next swap overwrites the first and
    /// replaces the second.
    #[test]
    fn swap_after_a_crash_overwrites_leftover_new_and_old_files() {
        let d = temp("swap-crash");
        let staged = d.join("staged");
        std::fs::create_dir_all(&staged).unwrap();
        let exe = d.join("locus.exe");
        std::fs::write(&exe, b"current app").unwrap();
        std::fs::write(d.join("sidecar.exe"), b"current sidecar").unwrap();
        for (f, b) in [
            ("locus.exe.new", &b"half-written"[..]),
            ("sidecar.exe.new", b"half"),
            ("locus.exe.old", b"older app"),
            ("sidecar.exe.old", b"older sidecar"),
        ] {
            std::fs::write(d.join(f), b).unwrap();
        }
        std::fs::write(staged.join("locus.exe"), b"new app").unwrap();
        std::fs::write(staged.join("sidecar.exe"), b"new sidecar").unwrap();

        swap_all(&swap_plan(&exe, &staged, Install::PortableZip)).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new app");
        assert_eq!(
            std::fs::read(d.join("sidecar.exe")).unwrap(),
            b"new sidecar"
        );
        assert_eq!(
            std::fs::read(d.join("locus.exe.old")).unwrap(),
            b"current app"
        );
        assert_eq!(
            std::fs::read(d.join("sidecar.exe.old")).unwrap(),
            b"current sidecar"
        );
        assert!(!d.join("locus.exe.new").exists() && !d.join("sidecar.exe.new").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// An old sidecar from the last update still running (its `.old` can't be removed): the
    /// current one goes to `.old-<pid>` instead, and a later start removes both.
    #[test]
    fn swap_with_a_leftover_old_file_still_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = temp("swap-busy-old");
        let staged = d.join("staged");
        std::fs::create_dir_all(&staged).unwrap();
        let exe = d.join("locus.exe");
        std::fs::write(&exe, b"app").unwrap();
        std::fs::write(d.join("sidecar.exe"), b"current sidecar").unwrap();
        std::fs::write(d.join("sidecar.exe.old"), b"running").unwrap();
        std::fs::write(staged.join("locus.exe"), b"new app").unwrap();
        std::fs::write(staged.join("sidecar.exe"), b"new sidecar").unwrap();
        let busy = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ only: can't be deleted or renamed
            .open(d.join("sidecar.exe.old"))
            .unwrap();

        swap_all(&swap_plan(&exe, &staged, Install::PortableZip)).unwrap();
        assert_eq!(
            std::fs::read(d.join("sidecar.exe")).unwrap(),
            b"new sidecar"
        );
        let pid_old = d.join(format!("sidecar.exe.old-{}", std::process::id()));
        assert_eq!(std::fs::read(&pid_old).unwrap(), b"current sidecar");
        drop(busy);
        remove_old_files(&d);
        assert_eq!(listing(&d), ["locus.exe", "sidecar.exe", "staged"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unpack_refuses_a_zip_without_the_sidecar() {
        let d = temp("unpack-miss");
        let zip = d.join("p.zip");
        write_zip(&zip, &[("locus.exe", b"app")]);
        let dest = d.join("p");
        let e = unpack(&zip, &dest).unwrap_err();
        assert!(e.contains("sidecar.exe"), "{e}");
        assert!(!dest.exists() && !suffixed(&dest, ".part").exists());
        std::fs::write(&zip, b"not a zip").unwrap();
        assert!(unpack(&zip, &dest).unwrap_err().contains("not a zip"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn progress_percent() {
        let p = Progress::default();
        assert_eq!(p.percent(), None);
        p.total.store(200, Ordering::Relaxed);
        p.done.store(50, Ordering::Relaxed);
        assert_eq!(p.percent(), Some(25));
        p.done.store(300, Ordering::Relaxed);
        assert_eq!(p.percent(), Some(100));
    }

    /// A release made before signing: `-- --ignored update_download_unsigned_live`.
    #[test]
    #[ignore = "network"]
    fn update_download_unsigned_live() {
        let e = download("0.1.2", Install::SingleExe, &Progress::default()).unwrap_err();
        assert_eq!(e, DlError::Unsigned);
    }
}
