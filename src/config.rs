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

    /// Starting share difficulty assigned to newly connected workers (also seeded from reported_hps when higher)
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
}
