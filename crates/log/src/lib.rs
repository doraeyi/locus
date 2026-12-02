//! The Locus logger, modelled on Zed's `zlog`.
//!
//! - **One logger for everything.** [`init`] installs a [`log::Log`], so the
//!   plain `log::info!` calls of every crate, and of dependencies, go through
//!   the same filter and sinks. Existing calls need no rewrite.
//! - **Scopes.** A [`Logger`] names a subsystem under its crate
//!   (`locus_core::connection::pool`, `locus_mcp::http`) so it can be filtered on its own,
//!   across modules. Make one with [`scoped!`] and log with
//!   `info!(LOG => "...")`; without `LOG =>` the macros log under the module
//!   path, like `log::info!`.
//! - **Layered filters** (see [`filter`]): built-in defaults, then the
//!   `LOCUS_LOG` (or `RUST_LOG`) variable, then the `"log"` object of
//!   `settings.json`, which can change while the app runs
//!   ([`set_settings_filters`]).
//! - **Sinks** (see [`sink`]): a file rotated at [`sink::MAX_FILE_BYTES`] with
//!   one old copy kept, and optionally stderr.
//! - **Timers.** [`time!`] logs how long a block took at debug level, or as a
//!   warning past a limit.
//!
//! ```ignore
//! const LOG: locus_log::Logger = locus_log::scoped!("pool");
//!
//! locus_log::info!(LOG => "connected to {name}");
//! let _t = locus_log::time!(LOG => "load catalog").warn_if_gt(Duration::from_secs(2));
//! ```

pub mod filter;
mod panic;
pub mod sink;

pub use log::{Level, LevelFilter};
pub use panic::install_panic_hook;
pub use sink::flush;

#[doc(hidden)]
pub use log as __log_crate;

use std::borrow::Cow;
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Truncates `s` to at most `max_chars` characters and collapses line breaks so
/// log records stay on a single line. Returns `Cow::Borrowed` when no change is
/// needed.
pub fn truncate_for_log(s: &str, max_chars: usize) -> Cow<'_, str> {
    if !s.contains(['\n', '\r']) {
        return match s.char_indices().nth(max_chars) {
            None => Cow::Borrowed(s),
            Some((idx, _)) => Cow::Owned(format!("{}...", &s[..idx])),
        };
    }
    let mut out = String::with_capacity(s.len().min(max_chars.saturating_add(4)));
    let mut count = 0;
    let mut prev_nl = false;
    let mut truncated = false;
    for ch in s.chars() {
        let mapped = match ch {
            '\n' | '\r' => {
                if prev_nl {
                    continue;
                }
                prev_nl = true;
                ' '
            }
            _ => {
                prev_nl = false;
                ch
            }
        };
        if count >= max_chars {
            truncated = true;
            break;
        }
        out.push(mapped);
        count += 1;
    }
    if truncated {
        out.push_str("...");
    }
    Cow::Owned(out)
}

/// Most names a scope holds: the crate plus three.
pub const SCOPE_DEPTH_MAX: usize = 4;

/// Where the log goes, given to [`init`].
#[derive(Default)]
pub struct Options {
    /// The log file.
    pub file: Option<PathBuf>,
    /// Where the log file is moved when it grows past [`sink::MAX_FILE_BYTES`];
    /// without one the file is emptied instead.
    pub rotated: Option<PathBuf>,
    /// Also write to stderr (a console is attached, or tests).
    pub stderr: bool,
}

/// Installs the logger once per process; later calls only add sinks. Reads
/// `LOCUS_LOG` (or `RUST_LOG`) and logs what in it could not be understood.
pub fn init(opts: Options) {
    if let Some(path) = opts.file
        && let Err(e) = sink::init_file(path.clone(), opts.rotated)
    {
        eprintln!("log file {} could not be opened: {e}", path.display());
    }
    if opts.stderr {
        sink::enable_stderr();
    }
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let warnings = filter::init_from_env();
        // Fails only when another logger was installed first (a test harness).
        let _ = log::set_logger(&LOGGER);
        filter::apply_max_level();
        for w in warnings {
            log::warn!(target: "locus_log", "LOCUS_LOG: {w}");
        }
    });
}

/// For tests: the logger with stderr output, safe to call from every test.
pub fn init_test() {
    init(Options {
        stderr: true,
        ..Options::default()
    });
}

/// Applies the `"log"` object of `settings.json` (names to levels) on top of
/// `LOCUS_LOG`. Call again whenever the settings change; an empty map removes
/// the layer. Returns what could not be understood.
pub fn set_settings_filters<'a>(
    entries: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> Vec<String> {
    let warnings = filter::set_settings(entries);
    filter::apply_max_level();
    warnings
}

struct Global;
static LOGGER: Global = Global;

impl log::Log for Global {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        filter::enabled(metadata.target().split("::"), metadata.level())
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            sink::submit(record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {
        sink::flush();
    }
}

/// A named place to log from: the crate plus up to three scope names. Make
/// one with [`scoped!`]; it is `Copy` and can be a `const`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Logger {
    scope: [&'static str; SCOPE_DEPTH_MAX],
}

impl Logger {
    /// The logger of a crate; [`default_logger!`] gives the current one.
    pub const fn new(crate_name: &'static str) -> Self {
        Self {
            scope: [crate_name, "", "", ""],
        }
    }

    /// A child scope. Past [`SCOPE_DEPTH_MAX`] names the extra name is dropped.
    pub const fn scoped(self, name: &'static str) -> Self {
        let mut scope = self.scope;
        let mut i = 1;
        while i < SCOPE_DEPTH_MAX {
            if scope[i].is_empty() {
                scope[i] = name;
                break;
            }
            i += 1;
        }
        Self { scope }
    }

    fn names(&self) -> impl Iterator<Item = &'static str> + Clone {
        self.scope.into_iter().take_while(|s| !s.is_empty())
    }

    /// The target this logger logs under: `crate::scope::scope`.
    pub fn target(&self) -> String {
        self.names().collect::<Vec<_>>().join("::")
    }

    pub fn enabled(&self, level: Level) -> bool {
        level <= log::max_level() && filter::enabled(self.names(), level)
    }

    /// Used by the macros; check [`Logger::enabled`] first.
    #[doc(hidden)]
    pub fn write(
        &self,
        level: Level,
        module_path: &'static str,
        file: &'static str,
        line: u32,
        args: fmt::Arguments,
    ) {
        let target = self.target();
        log::logger().log(
            &log::Record::builder()
                .level(level)
                .target(&target)
                .module_path_static(Some(module_path))
                .file_static(Some(file))
                .line(Some(line))
                .args(args)
                .build(),
        );
    }
}

/// The crate name in a `module_path!()`: what is before the first `::`.
#[doc(hidden)]
pub const fn crate_name(module_path: &'static str) -> &'static str {
    let bytes = module_path.as_bytes();
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b':' && bytes[i + 1] == b':' {
            let (head, _) = bytes.split_at(i);
            return match std::str::from_utf8(head) {
                Ok(s) => s,
                Err(_) => module_path,
            };
        }
        i += 1;
    }
    module_path
}

/// The [`Logger`] of the crate this is written in.
#[macro_export]
macro_rules! default_logger {
    () => {
        $crate::Logger::new($crate::crate_name(::core::module_path!()))
    };
}

/// A child [`Logger`]: `scoped!("pool")` under the current crate, or
/// `scoped!(PARENT => "cursor")` under another logger. Usable in a `const`.
#[macro_export]
macro_rules! scoped {
    ($parent:expr => $name:expr) => {
        $crate::Logger::scoped($parent, $name)
    };
    ($name:expr) => {
        $crate::Logger::scoped($crate::default_logger!(), $name)
    };
}

/// `log!(LOG => Level::Info, "...")`, or `log!(Level::Info, "...")` under the
/// module path like `log::log!`.
#[macro_export]
macro_rules! log {
    ($logger:expr => $level:expr, $($arg:tt)+) => {{
        let logger: $crate::Logger = $logger;
        let level: $crate::Level = $level;
        if logger.enabled(level) {
            logger.write(
                level,
                ::core::module_path!(),
                ::core::file!(),
                ::core::line!(),
                ::core::format_args!($($arg)+),
            );
        }
    }};
    ($level:expr, $($arg:tt)+) => {
        $crate::__log_crate::log!($level, $($arg)+)
    };
}

/// `error!(LOG => "...")` or `error!("...")`.
#[macro_export]
macro_rules! error {
    ($logger:expr => $($arg:tt)+) => { $crate::log!($logger => $crate::Level::Error, $($arg)+) };
    ($($arg:tt)+) => { $crate::log!($crate::Level::Error, $($arg)+) };
}

/// `warn!(LOG => "...")` or `warn!("...")`.
#[macro_export]
macro_rules! warn {
    ($logger:expr => $($arg:tt)+) => { $crate::log!($logger => $crate::Level::Warn, $($arg)+) };
    ($($arg:tt)+) => { $crate::log!($crate::Level::Warn, $($arg)+) };
}

/// `info!(LOG => "...")` or `info!("...")`.
#[macro_export]
macro_rules! info {
    ($logger:expr => $($arg:tt)+) => { $crate::log!($logger => $crate::Level::Info, $($arg)+) };
    ($($arg:tt)+) => { $crate::log!($crate::Level::Info, $($arg)+) };
}

/// `debug!(LOG => "...")` or `debug!("...")`.
#[macro_export]
macro_rules! debug {
    ($logger:expr => $($arg:tt)+) => { $crate::log!($logger => $crate::Level::Debug, $($arg)+) };
    ($($arg:tt)+) => { $crate::log!($crate::Level::Debug, $($arg)+) };
}

/// `trace!(LOG => "...")` or `trace!("...")`.
#[macro_export]
macro_rules! trace {
    ($logger:expr => $($arg:tt)+) => { $crate::log!($logger => $crate::Level::Trace, $($arg)+) };
    ($($arg:tt)+) => { $crate::log!($crate::Level::Trace, $($arg)+) };
}

/// Starts a [`Timer`]: `time!(LOG => "load catalog")` or `time!("load catalog")`.
/// Keep it in a variable (`let _t = ...`); dropping it logs the time.
#[macro_export]
macro_rules! time {
    ($logger:expr => $name:expr) => {
        $crate::Timer::new($logger, $name)
    };
    ($name:expr) => {
        $crate::Timer::new($crate::default_logger!(), $name)
    };
}

/// Logs how long it lived: at debug level, or as a warning when it took
/// longer than [`Timer::warn_if_gt`].
#[must_use = "the time is logged when the timer is dropped"]
pub struct Timer {
    logger: Logger,
    name: &'static str,
    start: Instant,
    warn_after: Option<Duration>,
    done: bool,
}

impl Timer {
    pub fn new(logger: Logger, name: &'static str) -> Self {
        Self {
            logger,
            name,
            start: Instant::now(),
            warn_after: None,
            done: false,
        }
    }

    /// Warn instead of debug when it takes longer than `limit`.
    pub fn warn_if_gt(mut self, limit: Duration) -> Self {
        self.warn_after = Some(limit);
        self
    }

    /// Logs now instead of when dropped.
    pub fn end(mut self) {
        self.finish();
    }

    fn finish(&mut self) {
        if std::mem::replace(&mut self.done, true) {
            return;
        }
        let took = self.start.elapsed();
        let (level, over) = match self.warn_after {
            Some(limit) if took > limit => (Level::Warn, format!(" (limit {limit:?})")),
            _ => (Level::Debug, String::new()),
        };
        if self.logger.enabled(level) {
            let name = self.name;
            self.logger.write(
                level,
                module_path!(),
                file!(),
                line!(),
                format_args!("{name} took {took:?}{over}"),
            );
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crate_name_is_before_the_first_separator() {
        assert_eq!(
            crate_name("locus_core::connection::driver::pool"),
            "locus_core"
        );
        assert_eq!(crate_name("app"), "app");
    }

    #[test]
    fn scopes_nest_up_to_the_limit() {
        const ROOT: Logger = Logger::new("locus_core::connection");
        const POOL: Logger = scoped!(ROOT => "pool");
        assert_eq!(POOL.target(), "locus_core::connection::pool");
        let deep = POOL.scoped("a").scoped("b").scoped("c");
        assert_eq!(deep.target(), "locus_core::connection::pool::a::b");
    }

    #[test]
    fn default_logger_is_this_crate() {
        assert_eq!(default_logger!().target(), "locus_log");
        assert_eq!(scoped!("x").target(), "locus_log::x");
    }

    #[test]
    fn truncate_for_log_borrows_short_single_line() {
        let s = "SELECT 1";
        assert!(matches!(
            truncate_for_log(s, 500),
            Cow::Borrowed("SELECT 1")
        ));
        assert!(matches!(truncate_for_log("abc", 3), Cow::Borrowed("abc")));
    }

    #[test]
    fn truncate_for_log_cuts_utf8_and_flattens_newlines() {
        assert_eq!(truncate_for_log("abcdef", 3), "abc...");
        assert_eq!(truncate_for_log("a\r\nb\nc", 10), "a b c");
        assert_eq!(truncate_for_log("測試文字", 2), "測試...");
        assert_eq!(truncate_for_log("line1\nline2", 7), "line1 l...");
    }
}
