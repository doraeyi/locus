//! Panic hook writing crash details to `crash.log` and logging the panic.

use std::path::PathBuf;

/// Writes every panic with a backtrace to `crash_file` (when set), logs an error
/// under target `locus_log::panic`, flushes all sinks, and calls the previous hook.
pub fn install_panic_hook(crash_file: Option<PathBuf>) {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let thread = std::thread::current().name().unwrap_or("?").to_string();
        let text = format!(
            "---- {:?} thread '{thread}' ----\n{info}\n{bt}\n",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        );
        if let Some(ref path) = crash_file {
            if let Some(dir) = path.parent()
                && !dir.as_os_str().is_empty()
            {
                let _ = std::fs::create_dir_all(dir);
            }
            use std::io::Write as _;
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
            {
                let _ = f.write_all(text.as_bytes());
            }
        }
        log::error!(target: "locus_log::panic", "thread '{thread}' panicked: {info}");
        crate::flush();
        default(info);
    }));
}
