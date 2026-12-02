//! File (size-rotated) and stderr log sinks.

use log::Level;
use parking_lot::Mutex;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// Log files are rotated once they reach 1 MiB.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;

struct FileSink {
    path: PathBuf,
    rotated: Option<PathBuf>,
    file: Option<File>,
    written: u64,
}

impl FileSink {
    fn open_new(path: PathBuf, rotated: Option<PathBuf>) -> io::Result<Self> {
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            std::fs::create_dir_all(dir)?;
        }
        let at_limit = std::fs::metadata(&path).is_ok_and(|m| m.len() >= MAX_FILE_BYTES);
        let file = if at_limit {
            if let Some(ref rot) = rotated {
                if let Some(dir) = rot.parent()
                    && !dir.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(dir)?;
                }
                rename_replace(&path, rot)?;
                OpenOptions::new().create(true).append(true).open(&path)?
            } else {
                OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(&path)?
            }
        } else {
            OpenOptions::new().create(true).append(true).open(&path)?
        };
        let written = file.metadata().map(|m| m.len()).unwrap_or(0);
        Ok(Self {
            path,
            rotated,
            file: Some(file),
            written,
        })
    }

    fn write_line(&mut self, bytes: &[u8]) {
        if let Some(ref mut f) = self.file
            && f.write_all(bytes).is_ok()
        {
            self.written += bytes.len() as u64;
            if self.written >= MAX_FILE_BYTES {
                self.rotate();
            }
        }
    }

    fn rotate(&mut self) {
        // Close the active handle before renaming; Windows refuses to rename an open file.
        self.file = None;
        if let Some(ref rot) = self.rotated {
            if let Some(dir) = rot.parent()
                && !dir.as_os_str().is_empty()
            {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = rename_replace(&self.path, rot);
        }
        if let Ok(f) = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.path)
        {
            self.file = Some(f);
            self.written = 0;
        }
    }
}

fn rename_replace(src: &Path, dst: &Path) -> io::Result<()> {
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err) => {
            if dst.exists() && std::fs::remove_file(dst).is_ok() {
                std::fs::rename(src, dst)
            } else {
                Err(err)
            }
        }
    }
}

struct SinkState {
    file: Option<FileSink>,
    stderr: bool,
}

static SINK: Mutex<SinkState> = Mutex::new(SinkState {
    file: None,
    stderr: false,
});

/// Opens `path` as the log file sink, rotating if it is already `>= MAX_FILE_BYTES`.
/// Calling this again replaces the active file sink.
pub fn init_file(path: PathBuf, rotated: Option<PathBuf>) -> io::Result<()> {
    let mut state = SINK.lock();
    // Release any previous handle to the same path before rotating or reopening.
    state.file = None;
    state.file = Some(FileSink::open_new(path, rotated)?);
    Ok(())
}

/// Also writes formatted log lines to stderr.
pub fn enable_stderr() {
    SINK.lock().stderr = true;
}

fn escape_controls(message: &str) -> String {
    let mut escaped = String::with_capacity(message.len());
    for c in message.chars() {
        if c.is_control() {
            escaped.extend(c.escape_debug());
        } else {
            escaped.push(c);
        }
    }
    escaped
}

/// Formats and writes one log line to every active sink.
pub fn submit(level: Level, target: &str, args: &fmt::Arguments<'_>) {
    let ts = jiff::ZonedDateTime::now().strftime("%Y-%m-%dT%H:%M:%S%.3f%:z");
    let message = escape_controls(&format!("{args}"));
    let line = format!("{ts} {level:<5} [{target}] {message}\n");
    let bytes = line.as_bytes();

    let mut state = SINK.lock();
    if state.stderr {
        let _ = std::io::stderr().write_all(bytes);
    }
    if let Some(ref mut fs) = state.file {
        fs.write_line(bytes);
    }
}

/// Flushes all active sinks.
pub fn flush() {
    let mut state = SINK.lock();
    if let Some(ref mut fs) = state.file
        && let Some(ref mut f) = fs.file
    {
        let _ = f.flush();
    }
    if state.stderr {
        let _ = std::io::stderr().flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "locus-log-test-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rotates_at_open_and_during_writes() {
        let dir = temp_dir("rotate");
        let log_path = dir.join("nested").join("locus.log");
        let old_path = dir.join("nested").join("locus.old.log");

        // Pre-populate at limit so open_new rotates immediately.
        std::fs::create_dir_all(log_path.parent().unwrap()).unwrap();
        std::fs::write(&log_path, vec![b'a'; MAX_FILE_BYTES as usize]).unwrap();

        let mut sink = FileSink::open_new(log_path.clone(), Some(old_path.clone())).unwrap();
        assert_eq!(std::fs::metadata(&old_path).unwrap().len(), MAX_FILE_BYTES);
        assert_eq!(std::fs::metadata(&log_path).unwrap().len(), 0);

        // Write lines until rotation triggers during writing.
        let chunk = vec![b'b'; 512 * 1024];
        sink.write_line(&chunk);
        assert_eq!(std::fs::metadata(&old_path).unwrap().len(), MAX_FILE_BYTES);
        sink.write_line(&chunk);
        // Rotated file now holds the 'b' lines (replaces old 'a' file), active file is truncated.
        assert_eq!(std::fs::metadata(&old_path).unwrap().len(), MAX_FILE_BYTES);
        assert_eq!(std::fs::metadata(&log_path).unwrap().len(), 0);
        assert!(std::fs::read(&old_path).unwrap().iter().all(|&b| b == b'b'));

        sink.write_line(b"after-rotate\n");
        drop(sink);
        assert_eq!(
            std::fs::read_to_string(&log_path).unwrap(),
            "after-rotate\n"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn truncates_without_rotated_path() {
        let dir = temp_dir("truncate");
        let log_path = dir.join("locus.log");

        let mut sink = FileSink::open_new(log_path.clone(), None).unwrap();
        let big = vec![b'x'; MAX_FILE_BYTES as usize + 16];
        sink.write_line(&big);
        assert_eq!(std::fs::metadata(&log_path).unwrap().len(), 0);
        sink.write_line(b"fresh\n");
        drop(sink);
        assert_eq!(std::fs::read_to_string(&log_path).unwrap(), "fresh\n");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn escapes_control_characters_in_log_messages() {
        let escaped = escape_controls("first\nsecond\r\t\u{7}");
        assert_eq!(escaped, r"first\nsecond\r\t\u{7}");
        assert!(!escaped.contains('\n'));
        assert!(!escaped.contains('\r'));
    }
}
