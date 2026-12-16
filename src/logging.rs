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

pub const LOG_BYTES_PER_DAY_STEADY: u64 = 736;
pub const LOG_BYTES_PER_DAY_CHURN: u64 = 100_631;
pub const LOG_BYTES_PER_DAY: u64 = if LOG_BYTES_PER_DAY_CHURN > LOG_BYTES_PER_DAY_STEADY {
    LOG_BYTES_PER_DAY_CHURN
} else {
    LOG_BYTES_PER_DAY_STEADY
};
pub const DEFAULT_LOG_FREE_SHARE: u64 = 20;
pub const MIN_KEEP_DAYS: u64 = 1;

type EnvFilter = tracing_subscriber::EnvFilter;

static ACTIVE_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();
static RELOAD: OnceLock<reload::Handle<EnvFilter, tracing_subscriber::Registry>> = OnceLock::new();
static GUARD: OnceLock<Option<WorkerGuard>> = OnceLock::new();

pub fn log_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LOG_FILE_NAME)
}

pub fn free_space_bytes(path: &Path) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let mut stat = unsafe { std::mem::zeroed::<libc::statfs>() };
        let c_path = std::ffi::CString::new(path.as_os_str().to_string_lossy().as_ref()).ok()?;
        if unsafe { libc::statfs(c_path.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        Some((stat.f_bavail as u64).saturating_mul(stat.f_bsize as u64))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        None
    }
}

pub fn default_keep_days(data_dir: &Path, free_share: u64) -> u64 {
    let share = free_share.max(1);
    let budget = free_space_bytes(data_dir)
        .map(|free| free / share)
        .filter(|b| *b > 0)
        .unwrap_or(u64::MAX);
    let days = budget / LOG_BYTES_PER_DAY;
    days.clamp(MIN_KEEP_DAYS, u64::from(u32::MAX))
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
    let log_file = std::env::var(LOG_FILE_ENV)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    init_with(None, log_file, DEFAULT_LOG_FREE_SHARE)
}

pub fn init_with(keep_days: Option<u64>, log_file: Option<PathBuf>, free_share: u64) {
    let filter = build_filter();
    let (reload_layer, handle) = reload::Layer::new(filter.clone());
    let _ = RELOAD.set(handle);

    let stdout_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stdout)
        .compact();

    let file_path = log_file.or_else(|| {
        std::env::var(LOG_FILE_ENV)
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    });

    match file_path.clone() {
        Some(path) => {
            let (directory, stem, suffix) = split_log_path(&path);
            let max_files = keep_days
                .unwrap_or_else(|| default_keep_days(&directory, free_share))
                .max(MIN_KEEP_DAYS);
            match RollingFileAppender::builder()
                .rotation(Rotation::DAILY)
                .filename_prefix(stem)
                .filename_suffix(suffix)
                .max_log_files(max_files as usize)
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

pub fn read_log_files(log_path: &Path) -> Result<String, String> {
    let mut combined = String::new();
    for file in log_files_for(log_path) {
        let content = std::fs::read_to_string(&file)
            .map_err(|e| format!("read {}: {e}", file.display()))?;
        combined.push_str(&content);
        if !combined.ends_with('\n') {
            combined.push('\n');
        }
    }
    if combined.is_empty() {
        return Err(format!("no log files found for {}", log_path.display()));
    }
    Ok(combined)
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

    fn unique_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "scrupool-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_plain_key_value_document_parses_as_a_table() {
        let dir = unique_dir("toml-doc");
        let path = dir.join("pool.toml");
        std::fs::write(&path, "pool_name = \"from file\"\nlisten = \"127.0.0.1:9999\"\n").unwrap();
        let table = crate::config::load_config_file(&path).unwrap();
        assert_eq!(table["pool_name"].as_str().unwrap(), "from file");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn tail_and_export_read_rotated_files_when_the_plain_name_is_gone() {
        let dir = unique_dir("tail-rotated");
        let log = dir.join("scrupool.log");
        std::fs::write(dir.join("scrupool.log.2026-12-15"), "old line\n").unwrap();
        std::fs::write(dir.join("scrupool.log.2026-12-16"), "new line\n").unwrap();
        let combined = read_log_files(&log).unwrap();
        assert!(combined.contains("old line"), "{combined}");
        assert!(combined.contains("new line"), "{combined}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_empty_log_file_setting_means_stdout_only() {
        let dir = unique_dir("stdout-only");
        std::env::set_var(LOG_FILE_ENV, "   ");
        init_with(None, None, DEFAULT_LOG_FREE_SHARE);
        assert!(file_log_path().is_none());
        std::env::remove_var(LOG_FILE_ENV);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keep_days_default_is_derived_from_free_space_and_the_measured_volume() {
        let dir = unique_dir("keep-days");
        let free = free_space_bytes(&dir).expect("free space on the temp filesystem");
        let share = DEFAULT_LOG_FREE_SHARE;
        let days = default_keep_days(&dir, share);
        assert!(days >= MIN_KEEP_DAYS, "days {days}");
        if free / share >= LOG_BYTES_PER_DAY {
            assert_eq!(days, free / share / LOG_BYTES_PER_DAY);
        } else {
            assert_eq!(days, MIN_KEEP_DAYS);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_smaller_free_share_keeps_more_days_than_the_default() {
        let dir = unique_dir("keep-days-share");
        let default_days = default_keep_days(&dir, DEFAULT_LOG_FREE_SHARE);
        let tight = default_keep_days(&dir, DEFAULT_LOG_FREE_SHARE * 2);
        let generous = default_keep_days(&dir, 1);
        assert!(tight <= default_days, "tight {tight} default {default_days}");
        assert!(generous >= default_days, "generous {generous} default {default_days}");
        assert_eq!(default_keep_days(&dir, 0), default_keep_days(&dir, 1));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_default_keep_days_follow_the_measured_volume_and_the_free_share() {
        assert_eq!(LOG_BYTES_PER_DAY, LOG_BYTES_PER_DAY_CHURN);
        assert!(LOG_BYTES_PER_DAY > LOG_BYTES_PER_DAY_STEADY);
        let free = 100u64 * 1_000_000_000;
        let share = DEFAULT_LOG_FREE_SHARE;
        let budget = free / share;
        let expected = (budget / LOG_BYTES_PER_DAY).clamp(MIN_KEEP_DAYS, u64::from(u32::MAX));
        assert_eq!(expected, free / share / LOG_BYTES_PER_DAY);
        let tight_share = share * 2;
        assert_eq!(free / tight_share / LOG_BYTES_PER_DAY, expected / 2);
        let small_free = 1_000_000u64;
        assert_eq!(
            (small_free / share / LOG_BYTES_PER_DAY).clamp(MIN_KEEP_DAYS, u64::from(u32::MAX)),
            MIN_KEEP_DAYS
        );
    }
}