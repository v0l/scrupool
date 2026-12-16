use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::reload;
use tracing_subscriber::util::SubscriberInitExt;

pub const LOG_LEVEL_ENV: &str = "SCRUPLE_POOL_LOG_LEVEL";
pub const LOG_FILE_ENV: &str = "SCRUPLE_POOL_LOG_FILE";
pub const LOG_FILE_NAME: &str = "scrupool.log";
pub const LOG_MAX_FILES: usize = 4;

type EnvFilter = tracing_subscriber::EnvFilter;

static ACTIVE_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
static RELOAD: OnceLock<reload::Handle<EnvFilter, tracing_subscriber::Registry>> = OnceLock::new();
static GUARD: OnceLock<Option<WorkerGuard>> = OnceLock::new();

pub fn log_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LOG_FILE_NAME)
}

pub fn build_filter() -> EnvFilter {
    EnvFilter::try_from_env(LOG_LEVEL_ENV).unwrap_or_else(|_| EnvFilter::new("info"))
}

fn split_log_path(path: &Path) -> (PathBuf, String, String) {
    let directory = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "scrupool".to_owned());
    let suffix = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_else(|| ".log".to_owned());
    (directory, stem, suffix)
}

pub fn init() {
    let filter = build_filter();
    let (reload_layer, handle) = reload::Layer::new(filter.clone());
    let _ = RELOAD.set(handle);

    let stdout_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stdout)
        .compact();

    let file_path = std::env::var(LOG_FILE_ENV)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);

    match file_path.clone() {
        Some(path) => {
            let directory = split_log_path(&path).0;
            match RollingFileAppender::builder()
                .rotation(Rotation::DAILY)
                .filename_prefix("scrupool")
                .filename_suffix("log")
                .max_log_files(LOG_MAX_FILES)
                .build(directory)
            {
                Ok(appender) => {
                    let (writer, guard) = tracing_appender::non_blocking(appender);
                    let _ = ACTIVE_PATH.set(Some(path));
                    let _ = GUARD.set(Some(guard));
                    let file_layer =
                        tracing_subscriber::fmt::layer().with_writer(writer).compact();
                    tracing_subscriber::Registry::default()
                        .with(reload_layer)
                        .with(stdout_layer)
                        .with(file_layer)
                        .with(filter)
                        .init();
                }
                Err(e) => {
                    eprintln!("log file {path:?} could not be opened ({e}); logging to stdout only");
                    let _ = ACTIVE_PATH.set(None);
                    tracing_subscriber::Registry::default()
                        .with(reload_layer)
                        .with(stdout_layer)
                        .with(filter)
                        .init();
                }
            }
        }
        None => {
            let _ = ACTIVE_PATH.set(None);
            tracing_subscriber::Registry::default()
                .with(reload_layer)
                .with(stdout_layer)
                .with(filter)
                .init();
        }
    };

    install_panic_hook();
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "unknown".to_owned());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".to_owned()
        };
        let backtrace = std::backtrace::Backtrace::force_capture();
        tracing::error!(location = %location, payload = %payload, "panic");
        if let Some(path) = ACTIVE_PATH.get().cloned().flatten() {
            if let Ok(mut file) = File::options().create(true).append(true).open(&path) {
                let _ = writeln!(file, "panicked at {location}: {payload}\n{backtrace}");
                let _ = file.flush();
            }
        }
        previous(info);
    }));
}

pub fn set_level(level: &str) -> Result<(), String> {
    if !level_enabled(level) {
        return Err(format!(
            "unknown log level {level:?}, expected error, warn, info, debug or trace"
        ));
    }
    match RELOAD.get() {
        Some(handle) => handle
            .reload(EnvFilter::new(level))
            .map_err(|e| e.to_string()),
        None => Err("logging is not initialised yet".to_owned()),
    }
}

pub fn level_enabled(level: &str) -> bool {
    matches!(
        level.trim().to_ascii_lowercase().as_str(),
        "error" | "warn" | "info" | "debug" | "trace"
    )
}

pub fn current_level() -> Option<&'static str> {
    let value = std::env::var(LOG_LEVEL_ENV).ok()?;
    match value.trim().to_ascii_lowercase().as_str() {
        "error" => Some("error"),
        "warn" => Some("warn"),
        "info" => Some("info"),
        "debug" => Some("debug"),
        "trace" => Some("trace"),
        _ => None,
    }
}

pub fn file_log_path() -> Option<PathBuf> {
    ACTIVE_PATH.get().cloned().flatten()
}

pub fn log_files_for(path: &Path) -> Vec<PathBuf> {
    let (dir, stem, _) = split_log_path(path);
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == stem || name.starts_with(&format!("{stem}.")) {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    files
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PoolConfig;
    use clap::Parser;

    #[test]
    fn levels_are_accepted_and_others_refused() {
        assert!(level_enabled("info"));
        assert!(level_enabled("DEBUG"));
        assert!(!level_enabled("verbose"));
        assert!(!level_enabled(""));
    }

    #[test]
    fn log_files_for_lists_the_stem_and_its_rotated_siblings() {
        let dir = std::env::temp_dir().join(format!(
            "scrupool-logfiles-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("scrupool.log");
        std::fs::write(&log, b"x").unwrap();
        std::fs::write(dir.join("scrupool.log.2026-12-15"), b"x").unwrap();
        std::fs::write(dir.join("other.log"), b"x").unwrap();
        let found = log_files_for(&log);
        assert_eq!(found.len(), 2, "found {found:?}");
        assert!(found.contains(&log));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn no_secrets_survive_the_config_check() {
        let passphrase = "canary-pass-8f2a91";
        let addr = "xsl1q9l5v8x2f4k6d0s7n3j2h5g1c0b9a8z7y6x5w4v3u2t1s0r9q8p7o6n5m4l3k2j1h0g";
        let config = PoolConfig::try_parse_from([
            "scrupool",
            "--wallet-passphrase",
            passphrase,
            "--rpc-cookie",
            "/run/scruple/.cookie",
            "--fee-address",
            addr,
        ])
        .unwrap()
        .normalized();
        let rendered = crate::config::render_effective(&config).unwrap();
        assert!(!rendered.contains(passphrase), "{rendered}");
        assert!(!rendered.contains(addr), "{rendered}");
        assert!(rendered.contains("rpc_cookie = /run/scruple/.cookie"), "{rendered}");
    }
}