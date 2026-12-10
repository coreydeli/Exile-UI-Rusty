//! Logging setup (ADR-0009): stderr plus a rolling daily file in the log directory.
//!
//! Level policy (conventions): `info!` lifecycle (one line per AHK `LLK_Log`), `debug!` per-event
//! detail, `warn!` degraded fallbacks. Clipboard contents are never logged above `trace!`.

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::paths::Paths;

/// Environment variable with a full `tracing` filter directive; overrides `verbosity`.
pub const LOG_ENV: &str = "EUI_LOG";

/// Number of daily log files kept.
pub const KEEP_LOG_FILES: usize = 7;

/// Prefix of the rolling log files: `exile-ui.log.<YYYY-MM-DD>`.
pub const LOG_FILE_PREFIX: &str = "exile-ui.log";

/// Workspace crate targets that follow `verbosity`; dependencies stay at `warn`.
const OWN_TARGETS: &[&str] = &[
    "eui_core",
    "eui_i18n",
    "eui_gamedata",
    "eui_platform",
    "eui_capture",
    "eui_overlay",
    "eui_ui",
    "eui_vision",
    "eui_features",
    "eui_app",
    "eui_probe",
];

/// Errors from [`init_logging`].
#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    /// The log file appender could not be created.
    #[error("cannot create the log file in {}: {message}", dir.display())]
    File {
        /// The log directory.
        dir: std::path::PathBuf,
        /// Why it failed.
        message: String,
    },
    /// A global subscriber is already installed.
    #[error("a global tracing subscriber is already installed")]
    AlreadyInitialized,
}

/// Keeps the background log writer alive. Drop it at exit to flush buffered lines.
#[must_use = "dropping the guard stops file logging"]
pub struct LogGuard {
    _file: WorkerGuard,
}

/// The directive string for a verbosity level: `0` = info, `1` = debug, `2+` = trace for our crates;
/// everything else stays at `warn`.
pub fn default_directives(verbosity: u8) -> String {
    let level = match verbosity {
        0 => "info",
        1 => "debug",
        _ => "trace",
    };
    let mut s = String::from("warn");
    for target in OWN_TARGETS {
        s.push(',');
        s.push_str(target);
        s.push('=');
        s.push_str(level);
    }
    s
}

/// Builds the filter: a valid `EUI_LOG`-style `env_value` wins, otherwise [`default_directives`].
pub fn build_filter(verbosity: u8, env_value: Option<&str>) -> EnvFilter {
    match env_value.map(str::trim).filter(|v| !v.is_empty()) {
        Some(v) => EnvFilter::try_new(v).unwrap_or_else(|_| EnvFilter::new(default_directives(verbosity))),
        None => EnvFilter::new(default_directives(verbosity)),
    }
}

/// Installs the global subscriber: stderr (ANSI) plus a daily-rolling file in `paths.log_dir`
/// (`exile-ui.log.<date>`, last [`KEEP_LOG_FILES`] kept). `EUI_LOG` overrides `verbosity`.
///
/// Returns a guard that must be kept alive for the lifetime of the program.
pub fn init_logging(paths: &Paths, verbosity: u8) -> Result<LogGuard, LoggingError> {
    std::fs::create_dir_all(&paths.log_dir).map_err(|e| LoggingError::File {
        dir: paths.log_dir.clone(),
        message: e.to_string(),
    })?;
    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(LOG_FILE_PREFIX)
        .max_log_files(KEEP_LOG_FILES)
        .build(&paths.log_dir)
        .map_err(|e| LoggingError::File {
            dir: paths.log_dir.clone(),
            message: e.to_string(),
        })?;
    let (writer, guard) = tracing_appender::non_blocking(appender);

    let env = std::env::var(LOG_ENV).ok();
    let filter = build_filter(verbosity, env.as_deref());
    let stderr_layer = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);
    let file_layer = tracing_subscriber::fmt::layer()
        .with_ansi(false)
        .with_writer(writer);

    tracing_subscriber::registry()
        .with(filter)
        .with(stderr_layer)
        .with(file_layer)
        .try_init()
        .map_err(|_| LoggingError::AlreadyInitialized)?;
    Ok(LogGuard { _file: guard })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directives_by_verbosity() {
        assert!(default_directives(0).starts_with("warn,eui_core=info"));
        assert!(default_directives(1).contains("eui_app=debug"));
        assert!(default_directives(2).contains("eui_platform=trace"));
        assert!(default_directives(9).contains("eui_platform=trace"));
    }

    #[test]
    fn env_value_overrides_and_bad_values_fall_back() {
        let f = build_filter(0, Some("eui_core=trace"));
        assert_eq!(f.to_string(), "eui_core=trace");
        let f = build_filter(0, Some("   "));
        assert_eq!(f.to_string(), build_filter(0, None).to_string());
        let f = build_filter(1, Some("not a [valid filter"));
        assert_eq!(f.to_string(), build_filter(1, None).to_string());
    }

    #[test]
    fn init_writes_a_log_file_and_rejects_second_init() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(dir.path(), dir.path().join("assets"));
        let guard = init_logging(&paths, 1).expect("first init succeeds");
        tracing::info!(target: "eui_core", "hello from the logging test");
        assert!(matches!(
            init_logging(&paths, 0),
            Err(LoggingError::AlreadyInitialized)
        ));
        drop(guard); // flushes the non-blocking writer
        let file = std::fs::read_dir(&paths.log_dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(LOG_FILE_PREFIX)
            })
            .expect("a log file exists");
        let text = std::fs::read_to_string(file).unwrap();
        assert!(text.contains("hello from the logging test"), "{text}");
    }
}
