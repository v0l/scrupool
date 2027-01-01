use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Duration;

use clap::Parser;
use scruple::params::Network;

#[derive(Debug, Clone, Parser)]
#[command(
    name = "scrupool",
    version,
    about = "Headless pure-Rust PPLNS mining pool coordinator for Scruple (XSL / ℈)"
)]
pub struct PoolConfig {
    #[arg(
        long,
        global = true,
        env = "SCRUPLE_POOL_CONFIG",
        help = "TOML file with any of the settings below; flags and environment variables win over it"
    )]
    pub config: Option<PathBuf>,
    /// Network preset (`mainnet`, `testnet`, or `devnet`)
    #[arg(long, env = "SCRUPLE_POOL_NETWORK", default_value = "mainnet")]
    pub network: Network,

    /// HTTP + WebSocket bind address (`GET /ws`, `GET /ws/pool`, `GET /api/v1/*`)
    #[arg(long, env = "SCRUPLE_POOL_LISTEN", default_value = "0.0.0.0:8334")]
    pub listen: String,

    /// Pool state directory (`pool.redb`, `pool-wallet.json`, `pool-wallet.mnemonic`)
    #[arg(long, env = "SCRUPLE_POOL_DATA_DIR", default_value = "./pool-data")]
    pub data_dir: PathBuf,

    /// Scruple node JSON-RPC host:port
    #[arg(long, env = "SCRUPLE_POOL_NODE_RPC", default_value = "127.0.0.1:18332")]
    pub node_rpc: String,

    /// Path to Scruple node `.cookie` file (or raw 64-hex cookie token)
    #[arg(long, env = "SCRUPLE_POOL_RPC_COOKIE")]
    pub rpc_cookie: Option<PathBuf>,

    /// Human-readable pool name advertised in `Welcome` and `/api/v1/stats`
    #[arg(long, env = "SCRUPLE_POOL_NAME", default_value = "Scruple Pool")]
    pub pool_name: String,

    /// Public site URL used for canonical links, Open Graph tags and the sitemap (for example `https://scruple.eu`)
    #[arg(long, env = "SCRUPLE_POOL_SITE_URL")]
    pub site_url: Option<String>,

    /// Directory holding the built dashboard (`index.html` and `assets/`), read on each request
    #[arg(long, env = "SCRUPLE_POOL_WEB_DIR", default_value = "web/dist")]
    pub web_dir: PathBuf,

    /// Pool fee in basis points (`100` = 1.00%, max `5000` = 50%)
    #[arg(long, env = "SCRUPLE_POOL_FEE_BPS", default_value_t = 0)]
    pub fee_bps: u16,

    /// Optional payout address receiving `--fee-bps` when blocks mature
    #[arg(long, env = "SCRUPLE_POOL_FEE_ADDRESS")]
    pub fee_address: Option<String>,

    /// Optional file containing a payout address for `--fee-bps` (checked dynamically before each block settles)
    #[arg(long, env = "SCRUPLE_POOL_FEE_ADDRESS_FILE")]
    pub fee_address_file: Option<PathBuf>,

    /// Minimum pending balance in grains before batch payout (`10_000_000` = 0.10 XSL)
    #[arg(
        long,
        env = "SCRUPLE_POOL_MIN_PAYOUT_GRAINS",
        default_value_t = 10_000_000
    )]
    pub min_payout_grains: u64,

    /// PPLNS hard cap on the number of recent shares examined when snapshotting a block
    #[arg(long, env = "SCRUPLE_POOL_PPLNS_SHARES", default_value_t = 200_000)]
    pub pplns_shares: usize,

    /// PPLNS window length as a multiple of the expected work of one network block (0 = share cap only)
    #[arg(long, env = "SCRUPLE_POOL_PPLNS_WINDOW_FACTOR", default_value_t = 2)]
    pub pplns_window_factor: u64,

    /// Starting share difficulty assigned to newly connected workers
    #[arg(long, env = "SCRUPLE_POOL_INITIAL_SHARE_DIFF", default_value_t = 8_192)]
    pub initial_share_diff: u64,

    /// Minimum allowed VarDiff share difficulty
    #[arg(long, env = "SCRUPLE_POOL_MIN_SHARE_DIFF", default_value_t = 4)]
    pub min_share_diff: u64,

    /// Target interval between shares per worker for VarDiff retargeting (seconds)
    #[arg(long, env = "SCRUPLE_POOL_TARGET_SHARE_SECS", default_value_t = 20)]
    pub target_share_secs: u64,

    /// Maximum concurrent WebSocket connections allowed from a single source IP
    #[arg(long, env = "SCRUPLE_POOL_MAX_CONNS_PER_IP", default_value_t = 32)]
    pub max_conns_per_ip: usize,

    /// Pause between template polls in milliseconds; 0 starts the next `info` call as soon as the previous one returns
    #[arg(long, env = "SCRUPLE_POOL_TEMPLATE_POLL_MS", default_value_t = 0)]
    pub template_poll_ms: u64,

    /// Most RandomX verifications running at once, all on one shared light cache per seed; 0 uses the CPU count
    #[arg(long, env = "SCRUPLE_POOL_VERIFY_THREADS", default_value_t = 0)]
    pub verify_threads: usize,

    /// Verify shares against a full RandomX dataset: several times faster when shares arrive in bursts, needs about 2.1 GB more memory
    #[arg(long, env = "SCRUPLE_POOL_VERIFY_FULL_MEM", default_value_t = false, action = clap::ArgAction::Set)]
    pub verify_full_mem: bool,

    /// Payout & maturity check interval in seconds
    #[arg(long, env = "SCRUPLE_POOL_PAYOUT_INTERVAL_SECS", default_value_t = 15)]
    pub payout_interval_secs: u64,

    /// Comma separated proxy addresses whose X-Forwarded-For header is trusted (loopback always trusted)
    #[arg(
        long,
        env = "SCRUPLE_POOL_TRUSTED_PROXIES",
        value_delimiter = ',',
        default_value = ""
    )]
    pub trusted_proxies: Vec<String>,

    /// Minimum seconds between batch payout transactions (0 disables the cooldown; at most 3600)
    #[arg(
        long,
        env = "SCRUPLE_POOL_PAYOUT_COOLDOWN_SECS",
        default_value_t = 1800
    )]
    pub payout_cooldown_secs: u64,

    #[arg(long, env = "SCRUPLE_POOL_KEEPALIVE_SECS", default_value_t = 15)]
    pub keepalive_secs: u64,

    #[arg(long, env = "SCRUPLE_POOL_MISSED_KEEPALIVES", default_value_t = 6)]
    pub missed_keepalives: u32,

    /// Wallet passphrase for `<data-dir>/pool-wallet.json` (prefer env `SCRUPLE_POOL_WALLET_PASSPHRASE` or unencrypted 0600 key inside private volume)
    #[arg(long, env = "SCRUPLE_POOL_WALLET_PASSPHRASE")]
    pub wallet_passphrase: Option<String>,

    /// Expose truncated miner addresses, worker names, and public address leaderboards on unauthenticated `/api/v1/*` endpoints (disabled by default for miner privacy)
    #[arg(
        long,
        env = "SCRUPLE_POOL_EXPOSE_PUBLIC_MINERS",
        default_value_t = false
    )]
    pub expose_public_miners: bool,

    /// Comma separated hex or npub public keys allowed to sign admin requests (empty disables the admin routes)
    #[arg(
        long,
        env = "SCRUPLE_POOL_ADMIN_PUBKEYS",
        value_delimiter = ',',
        default_value = ""
    )]
    pub admin_pubkeys: Vec<String>,

    /// Directory holding the built admin dashboard, served only on the admin listener
    #[arg(long, env = "SCRUPLE_POOL_ADMIN_WEB_DIR", default_value = "web/dist-admin")]
    pub admin_web_dir: PathBuf,

    /// Seconds an admin request signature stays valid either side of now (at most 60, the NIP-98 suggestion)
    #[arg(long, env = "SCRUPLE_POOL_ADMIN_WINDOW_SECS", default_value_t = 60)]
    pub admin_window_secs: u64,

    #[arg(
        long,
        env = "SCRUPLE_POOL_LOG_LEVEL",
        help = "Log level (`error`, `warn`, `info`, `debug`, `trace`), or a filter like `scrupool=debug`; wins over `SCRUPLE_POOL_LOG_LEVEL`"
    )]
    pub log_level: Option<String>,

    #[arg(
        long,
        env = "SCRUPLE_POOL_LOG_FILE",
        help = "Path of the rotating log file; default is `<data-dir>/scrupool.log`. Empty or unset means stdout only"
    )]
    pub log_file: Option<PathBuf>,

    #[arg(
        long,
        env = "SCRUPLE_POOL_LOG_KEEP_DAYS",
        help = "How many days of log files to keep; the shown default is computed from the measured log volume and the free space of the data directory"
    )]
    pub log_keep_days: Option<u64>,

    #[arg(
        long,
        env = "SCRUPLE_POOL_LOG_FREE_SHARE",
        default_value_t = crate::logging::DEFAULT_LOG_FREE_SHARE
    )]
    pub log_free_share: u64,
}

impl PoolConfig {
    pub fn normalized(mut self) -> Self {
        fn blank_to_none(value: Option<String>) -> Option<String> {
            value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
        }
        self.fee_address = blank_to_none(self.fee_address);
        self.site_url = blank_to_none(self.site_url);
        if self.web_dir.to_string_lossy().trim().is_empty() {
            self.web_dir = PathBuf::from("web/dist");
        }
        if self.admin_web_dir.to_string_lossy().trim().is_empty() {
            self.admin_web_dir = PathBuf::from("web/dist-admin");
        }
        self.wallet_passphrase = self.wallet_passphrase.filter(|v| !v.is_empty());
        self.rpc_cookie = self.rpc_cookie.filter(|p| !p.as_os_str().is_empty());
        self.fee_address_file = self.fee_address_file.filter(|p| !p.as_os_str().is_empty());
        self
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.keepalive_secs == 0 {
            return Err("--keepalive-secs must be at least 1, zero would ping in a tight loop".into());
        }
        if self.missed_keepalives == 0 {
            return Err("--missed-keepalives must be at least 1, zero would drop a worker before its first keepalive is due".into());
        }
        Ok(())
    }

    pub fn keepalive_interval(&self) -> Duration {
        Duration::from_secs(self.keepalive_secs)
    }

    pub fn worker_idle_floor(&self) -> Duration {
        crate::liveness::idle_limit(self.keepalive_interval(), self.missed_keepalives, Duration::ZERO)
    }

    pub fn pplns_window_work(&self, expected_block_work: u64) -> u64 {
        expected_block_work.saturating_mul(self.pplns_window_factor)
    }

    pub fn template_poll_interval(&self) -> Duration {
        Duration::from_millis(self.template_poll_ms.min(10_000))
    }

    pub fn payout_interval(&self) -> Duration {
        Duration::from_secs(self.payout_interval_secs.clamp(1, 300))
    }

    pub fn payout_cooldown(&self) -> Duration {
        Duration::from_secs(self.payout_cooldown_secs.min(3600))
    }
}

pub const KNOWN_CONFIG_KEYS: [&str; 35] = [
    "network",
    "listen",
    "data_dir",
    "node_rpc",
    "rpc_cookie",
    "pool_name",
    "site_url",
    "web_dir",
    "fee_bps",
    "fee_address",
    "fee_address_file",
    "min_payout_grains",
    "pplns_shares",
    "pplns_window_factor",
    "initial_share_diff",
    "min_share_diff",
    "target_share_secs",
    "max_conns_per_ip",
    "template_poll_ms",
    "verify_threads",
    "verify_full_mem",
    "payout_interval_secs",
    "trusted_proxies",
    "payout_cooldown_secs",
    "keepalive_secs",
    "missed_keepalives",
    "wallet_passphrase",
    "expose_public_miners",
    "admin_pubkeys",
    "admin_web_dir",
    "admin_window_secs",
    "log_level",
    "log_file",
    "log_keep_days",
    "log_free_share",
];

fn default_of(flag: &str) -> Option<&'static str> {
    let pairs: [(&str, &str); 28] = [
        ("--network", "mainnet"),
        ("--listen", "0.0.0.0:8334"),
        ("--data-dir", "./pool-data"),
        ("--node-rpc", "127.0.0.1:18332"),
        ("--rpc-cookie", ""),
        ("--pool-name", "Scruple Pool"),
        ("--site-url", ""),
        ("--web-dir", "web/dist"),
        ("--fee-bps", "0"),
        ("--fee-address", ""),
        ("--fee-address-file", ""),
        ("--min-payout-grains", "10000000"),
        ("--pplns-shares", "200000"),
        ("--pplns-window-factor", "2"),
        ("--initial-share-diff", "8192"),
        ("--min-share-diff", "4"),
        ("--target-share-secs", "20"),
        ("--max-conns-per-ip", "32"),
        ("--template-poll-ms", "0"),
        ("--verify-threads", "0"),
        ("--payout-interval-secs", "15"),
        ("--trusted-proxies", ""),
        ("--payout-cooldown-secs", "1800"),
        ("--keepalive-secs", "15"),
        ("--missed-keepalives", "6"),
        ("--wallet-passphrase", ""),
        ("--expose-public-miners", "false"),
        ("--log-free-share", "20"),
    ];
    pairs.iter().find(|(f, _)| *f == flag).map(|(_, v)| *v)
}

fn explicit_keys(args: &[String]) -> Vec<String> {
    let mut keys = Vec::new();
    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];
        if let Some((flag, value)) = arg.split_once('=') {
            if flag.starts_with("--") && default_of(flag) != Some(value) {
                keys.push(format!("{flag}={value}"));
            }
        } else if arg.starts_with("--") {
            let flag = arg.to_owned();
            let next = args.get(i + 1);
            let takes_value = !matches!(
                flag.as_str(),
                "--expose-public-miners" | "--help" | "--version"
            );
            if takes_value {
                if let Some(v) = next {
                    if default_of(&flag) != Some(v.as_str()) {
                        keys.push(format!("{flag}={v}"));
                    }
                }
                i += 1;
            } else {
                keys.push(flag);
            }
        }
        i += 1;
    }
    keys
}

fn env_key_of(flag: &str) -> Option<&'static str> {
    let pairs: [(&str, &str); 35] = [
        ("--network", "network"),
        ("--listen", "listen"),
        ("--data-dir", "data_dir"),
        ("--node-rpc", "node_rpc"),
        ("--rpc-cookie", "rpc_cookie"),
        ("--pool-name", "pool_name"),
        ("--site-url", "site_url"),
        ("--web-dir", "web_dir"),
        ("--fee-bps", "fee_bps"),
        ("--fee-address", "fee_address"),
        ("--fee-address-file", "fee_address_file"),
        ("--min-payout-grains", "min_payout_grains"),
        ("--pplns-shares", "pplns_shares"),
        ("--pplns-window-factor", "pplns_window_factor"),
        ("--initial-share-diff", "initial_share_diff"),
        ("--min-share-diff", "min_share_diff"),
        ("--target-share-secs", "target_share_secs"),
        ("--max-conns-per-ip", "max_conns_per_ip"),
        ("--template-poll-ms", "template_poll_ms"),
        ("--verify-threads", "verify_threads"),
        ("--verify-full-mem", "verify_full_mem"),
        ("--payout-interval-secs", "payout_interval_secs"),
        ("--trusted-proxies", "trusted_proxies"),
        ("--payout-cooldown-secs", "payout_cooldown_secs"),
        ("--keepalive-secs", "keepalive_secs"),
        ("--missed-keepalives", "missed_keepalives"),
        ("--wallet-passphrase", "wallet_passphrase"),
        ("--expose-public-miners", "expose_public_miners"),
        ("--admin-pubkeys", "admin_pubkeys"),
        ("--admin-window-secs", "admin_window_secs"),
        ("--admin-web-dir", "admin_web_dir"),
        ("--log-level", "log_level"),
        ("--log-file", "log_file"),
        ("--log-keep-days", "log_keep_days"),
        ("--log-free-share", "log_free_share"),
    ];
    pairs.iter().find(|(f, _)| *f == flag).map(|(_, k)| *k)
}

fn env_set() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for flag in [
        "--network", "--listen", "--data-dir", "--node-rpc", "--rpc-cookie", "--pool-name",
        "--site-url", "--web-dir", "--fee-bps", "--fee-address", "--fee-address-file",
        "--min-payout-grains", "--pplns-shares", "--pplns-window-factor", "--initial-share-diff",
        "--min-share-diff", "--target-share-secs", "--max-conns-per-ip", "--template-poll-ms",
        "--verify-threads", "--verify-full-mem", "--payout-interval-secs", "--trusted-proxies", "--payout-cooldown-secs",
        "--keepalive-secs", "--missed-keepalives", "--wallet-passphrase", "--expose-public-miners",
        "--admin-pubkeys", "--admin-window-secs", "--admin-web-dir", "--log-level", "--log-file", "--log-keep-days", "--log-free-share",
    ] {
        if let Some(key) = env_key_of(flag) {
            let var = format!("SCRUPLE_POOL_{}", key.to_uppercase());
            if std::env::var_os(&var).is_some_and(|v| !v.is_empty()) {
                out.insert(key.to_owned());
            }
        }
    }
    out
}

pub fn load_config_file(path: &std::path::Path) -> Result<toml::Table, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("read config file {}: {e}", path.display()))?;
    let table: toml::Table = toml::from_str(&raw)
        .map_err(|e| format!("config file {}: {e}", path.display()))?;
    for key in table.keys() {
        if !KNOWN_CONFIG_KEYS.contains(&key.as_str()) {
            return Err(format!("config file {}: unknown setting `{key}`", path.display()));
        }
    }
    Ok(table)
}

fn toml_string(value: &toml::Value) -> Option<String> {
    match value {
        toml::Value::String(s) => Some(s.clone()),
        toml::Value::Integer(n) => Some(n.to_string()),
        toml::Value::Float(n) => Some(n.to_string()),
        toml::Value::Boolean(b) => Some(b.to_string()),
        toml::Value::Array(items) => {
            let parts: Option<Vec<String>> = items.iter().map(toml_string).collect();
            parts.map(|v| v.join(","))
        }
        _ => None,
    }
}

pub fn effective(args: &[String]) -> Result<PoolConfig, String> {
    let keys: Vec<String> = explicit_keys(args)
        .into_iter()
        .filter(|k| k != "--config")
        .collect();
    let envs = env_set();
    let config_path = config_path_arg(args);
    let file_values: Vec<String> = match &config_path {
        Some(path) => {
            let table = load_config_file(path)?;
            let overridden: Vec<String> = keys
                .iter()
                .filter_map(|k| k.split_once('=').map(|(f, _)| f.trim_start_matches("--").replace('-', "_")))
                .collect();
            table
                .iter()
                .filter(|(k, _)| {
                    !overridden.contains(k) && !envs.contains(k.as_str())
                })
                .filter_map(|(k, v)| {
                    toml_string(v).map(|s| format!("--{}={s}", k.replace('_', "-")))
                })
                .collect()
        }
        None => Vec::new(),
    };
    let mut cli = vec!["scrupool".to_owned()];
    for key in &file_values {
        cli.push(key.clone());
    }
    cli.extend(keys.iter().cloned());
    let mut config = PoolConfig::try_parse_from(cli)
        .map_err(|e| format!("settings from the config file are not valid: {e}"))?;
    config.config = config_path;
    Ok(config)
}

pub fn config_path_arg(args: &[String]) -> Option<PathBuf> {
    let mut value = std::env::var_os("SCRUPLE_POOL_CONFIG").map(PathBuf::from);
    let mut i = 1;
    while i < args.len() {
        if let Some(v) = args[i].strip_prefix("--config=") {
            value = Some(PathBuf::from(v));
            break;
        } else if args[i] == "--config" {
            value = args.get(i + 1).map(PathBuf::from);
            break;
        }
        i += 1;
    }
    value
}

pub fn render_effective(config: &PoolConfig) -> Result<String, String> {
    let mut out = String::new();
    let mut push = |key: &str, value: String| {
        out.push_str(&format!("{key} = {value}\n"));
    };
    push("network", format!("{:?}", config.network));
    push("listen", config.listen.clone());
    push("data_dir", config.data_dir.display().to_string());
    push("node_rpc", config.node_rpc.clone());
    push(
        "rpc_cookie",
        match &config.rpc_cookie {
            Some(p) => p.display().to_string(),
            None => "(none)".to_owned(),
        },
    );
    push("pool_name", config.pool_name.clone());
    push(
        "site_url",
        config.site_url.clone().unwrap_or_else(|| "(none)".to_owned()),
    );
    push("web_dir", config.web_dir.display().to_string());
    push("fee_bps", config.fee_bps.to_string());
    push(
        "fee_address",
        config
            .fee_address
            .as_deref()
            .map(crate::redact::mask_address)
            .unwrap_or_else(|| "(none)".to_owned()),
    );
    push(
        "fee_address_file",
        config
            .fee_address_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(none)".to_owned()),
    );
    push("min_payout_grains", config.min_payout_grains.to_string());
    push("pplns_shares", config.pplns_shares.to_string());
    push("pplns_window_factor", config.pplns_window_factor.to_string());
    push("initial_share_diff", config.initial_share_diff.to_string());
    push("min_share_diff", config.min_share_diff.to_string());
    push("target_share_secs", config.target_share_secs.to_string());
    push("max_conns_per_ip", config.max_conns_per_ip.to_string());
    push("template_poll_ms", config.template_poll_ms.to_string());
    push("verify_threads", config.verify_threads.to_string());
    push("verify_full_mem", config.verify_full_mem.to_string());
    push("payout_interval_secs", config.payout_interval_secs.to_string());
    push("trusted_proxies", config.trusted_proxies.join(","));
    push("payout_cooldown_secs", config.payout_cooldown_secs.to_string());
    push("keepalive_secs", config.keepalive_secs.to_string());
    push("missed_keepalives", config.missed_keepalives.to_string());
    push(
        "wallet_passphrase",
        crate::redact::mask_secret(config.wallet_passphrase.as_deref().unwrap_or("")),
    );
    push("expose_public_miners", config.expose_public_miners.to_string());
    push(
        "admin_pubkeys",
        if config.admin_pubkeys.is_empty() {
            "(none)".to_owned()
        } else {
            format!("({} keys)", config.admin_pubkeys.len())
        },
    );
    push("admin_web_dir", config.admin_web_dir.display().to_string());
    push("admin_window_secs", config.admin_window_secs.to_string());
    push(
        "config_file",
        config
            .config
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(none)".to_owned()),
    );
    push(
        "log_level",
        config.log_level.clone().unwrap_or_else(|| "info".to_owned()),
    );
    push(
        "log_file",
        config
            .log_file
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(default: data_dir/scrupool.log)".to_owned()),
    );
    push(
        "log_keep_days",
        config
            .log_keep_days
            .map(|d| d.to_string())
            .unwrap_or_else(|| format!("({})", crate::logging::default_keep_days(&config.data_dir, config.log_free_share))),
    );
    push("log_free_share", config.log_free_share.to_string());
    if let Some(path) = &config.config {
        let table = load_config_file(path)?;
        for (key, value) in &table {
            let shown = if key == "wallet_passphrase" {
                "(redacted)".to_owned()
            } else {
                value.to_string()
            };
            out.push_str(&format!("# file {key} = {shown}\n"));
        }
    }
    Ok(out)
}

pub fn redacted_value(key: &str, value: &str) -> String {
    if matches!(key, "wallet_passphrase") {
        return "(redacted)".to_owned();
    }
    value.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn parse(extra: &[&str]) -> PoolConfig {
        let mut args = vec!["scrupool"];
        args.extend_from_slice(extra);
        PoolConfig::parse_from(args)
    }

    #[test]
    fn defaults_keep_the_old_ninety_second_limit() {
        let c = parse(&[]);
        assert!(c.validate().is_ok());
        assert_eq!(c.keepalive_interval(), Duration::from_secs(15));
        assert_eq!(c.worker_idle_floor(), Duration::from_secs(90));
    }

    #[test]
    fn zero_keepalive_or_zero_missed_is_a_validation_error_not_a_clamp() {
        let zero_keepalive = parse(&["--keepalive-secs", "0"]);
        assert!(zero_keepalive.validate().unwrap_err().contains("--keepalive-secs"));
        let zero_missed = parse(&["--missed-keepalives", "0"]);
        assert!(zero_missed.validate().unwrap_err().contains("--missed-keepalives"));
    }

    #[test]
    fn large_values_are_taken_as_given() {
        let c = parse(&["--keepalive-secs", "300", "--missed-keepalives", "1"]);
        assert!(c.validate().is_ok());
        assert_eq!(c.keepalive_interval(), Duration::from_secs(300));
        assert_eq!(c.worker_idle_floor(), Duration::from_secs(300));
    }

    fn write_config(dir: &std::path::Path, body: &str) -> PathBuf {
        let path = dir.join("pool.toml");
        std::fs::write(&path, body).unwrap();
        path
    }

    #[test]
    fn unknown_keys_are_an_error_naming_the_key() {
        let dir = std::env::temp_dir().join(format!(
            "scrupool-config-unknown-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_config(&dir, "pool_nmae = \"typo\"\n");
        let err = load_config_file(&path).unwrap_err();
        assert!(err.contains("pool_nmae"), "{err}");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn effective_merges_file_flag_and_environment() {
        let dir = std::env::temp_dir().join(format!(
            "scrupool-config-merge-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_config(
            &dir,
            "pool_name = \"from file\"\nlisten = \"0.0.0.0:9999\"\n",
        );
        let args: Vec<String> = vec![
            "scrupool".into(),
            format!("--config={}", path.display()),
            "--pool-name".into(),
            "from flag".into(),
        ];
        std::env::set_var("SCRUPLE_POOL_LISTEN", "127.0.0.1:7777");
        let config = effective(&args).unwrap();
        std::env::remove_var("SCRUPLE_POOL_LISTEN");
        assert_eq!(config.pool_name, "from flag");
        assert_eq!(config.listen, "127.0.0.1:7777");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn render_masks_the_fee_address_and_the_passphrase() {
        let config = PoolConfig::parse_from([
            "scrupool",
            "--fee-address",
            "xsl1q9l5v8x2f4k6d0s7n3j2h5g1c0b9a8z7y6x5w4v3u2t1s0r9q8p7o6n5m4l3k2j1h0g",
            "--wallet-passphrase",
            "hunter2",
        ])
        .normalized();
        let rendered = render_effective(&config).unwrap();
        assert!(
            !rendered.contains("xsl1q9l5v8x2f4k6d0s7n3j2h5g1c0b9a8z7y6x5w4v3u2t1s0r9q8p7o6n5m4l3k2j1h0g"),
            "{rendered}"
        );
        assert!(rendered.contains("xsl1q9"));
        assert!(!rendered.contains("hunter2"), "{rendered}");
        assert!(rendered.contains("wallet_passphrase = (redacted)"), "{rendered}");
    }

    #[test]
    fn render_masks_a_passphrase_read_from_the_config_file() {
        let dir = std::env::temp_dir().join(format!(
            "scrupool-config-render-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_config(&dir, "wallet_passphrase = \"filesecret\"\n");
        let config = effective(&[
            "scrupool".into(),
            "--config".into(),
            path.display().to_string(),
        ])
        .unwrap();
        let rendered = render_effective(&config).unwrap();
        assert!(!rendered.contains("filesecret"), "{rendered}");
        assert!(rendered.contains("# file wallet_passphrase = (redacted)"), "{rendered}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
