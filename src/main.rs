use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Parser;
use scrupool::config::PoolConfig;
use scrupool::coordinator::PoolCoordinator;
use scrupool::ledger_check::{self, VerifyArgs};
use scrupool::http::serve;
use scrupool::logging;
use scrupool::payouts::run_settlement_cycle;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let raw_args: Vec<String> = std::env::args().collect();

    if raw_args.get(1).map(String::as_str) == Some("admin-token") {
        println!("{}", scrupool::admin::token::run(&raw_args[2..])?);
        return Ok(());
    }
    if raw_args.get(1).map(String::as_str) == Some("ledger")
        && raw_args.get(2).map(String::as_str) == Some("verify")
    {
        let args = VerifyArgs::parse_from(raw_args.iter().skip(2));
        let report = tokio::task::spawn_blocking(move || ledger_check::run(args)).await??;
        print!("{report}");
        return Ok(());
    }
    if raw_args.get(1).map(String::as_str) == Some("config")
        && raw_args.get(2).map(String::as_str) == Some("check")
    {
        let config = scrupool::config::effective(&raw_args)?;
        config.validate()?;
        print!("{}", scrupool::config::render_effective(&config)?);
        return Ok(());
    }
    if raw_args.get(1).map(String::as_str) == Some("log") {
        match raw_args.get(2).map(String::as_str) {
            Some("path") => {
                let config = scrupool::config::effective(&raw_args)?;
                println!("{}", log_file_for(&config).display());
            }
            Some("tail") => {
                let lines = raw_args
                    .get(3)
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(100);
                let config = scrupool::config::effective(&raw_args)?;
                let path = log_file_for(&config);
                let all = read_log_files(&path)?;
                let kept: Vec<&str> = all.lines().rev().take(lines).collect();
                print!("{}", kept.into_iter().rev().collect::<Vec<_>>().join("\n"));
            }
            Some("export") => {
                let config = scrupool::config::effective(&raw_args)?;
                let out = raw_args
                    .get(3)
                    .map(PathBuf::from)
                    .ok_or("usage: scrupool log export <output file>")?;
                let combined = read_log_files(&log_file_for(&config))?;
                std::fs::write(&out, combined)
                    .map_err(|e| format!("write {}: {e}", out.display()))?;
            }
            Some("level") => {
                match raw_args.get(3).map(String::as_str) {
                    Some(level) => {
                        logging::set_level(level)?;
                        println!("{level}");
                    }
                    None => {
                        let config = scrupool::config::effective(&raw_args)?;
                        println!(
                            "{}",
                            match logging::current_level() {
                                Some(l) => l.to_owned(),
                                None => config
                                    .log_level
                                    .clone()
                                    .unwrap_or_else(|| "info".to_owned()),
                            }
                        );
                    }
                }
            }
            _ => {
                eprintln!(
                    "usage: scrupool log path | scrupool log tail [lines] | scrupool log export <output file> | scrupool log level [level]"
                );
                std::process::exit(2);
            }
        }
        return Ok(());
    }

    let config = PoolConfig::try_parse_from(std::env::args())?;
    config.validate()?;
    if let Some(path) = &config.log_file {
        std::env::set_var(logging::LOG_FILE_ENV, path);
    } else {
        std::env::set_var(logging::LOG_FILE_ENV, logging::log_file_path(&config.data_dir));
    }
    if let Some(level) = config.log_level.as_deref() {
        std::env::set_var(logging::LOG_LEVEL_ENV, level);
    }
    logging::init();
    let revision = option_env!("SCRUPLE_POOL_REVISION").unwrap_or("dev");
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        revision = revision,
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        network = ?config.network,
        listen = %config.listen,
        node_rpc = %config.node_rpc,
        data_dir = %config.data_dir.display(),
        pool_name = %config.pool_name,
        fee_bps = config.fee_bps,
        min_payout_grains = config.min_payout_grains,
        target_share_secs = config.target_share_secs,
        template_poll_ms = config.template_poll_ms,
        verify_threads = config.verify_threads,
        payout_interval_secs = config.payout_interval_secs,
        keepalive_secs = config.keepalive_secs,
        missed_keepalives = config.missed_keepalives,
        expose_public_miners = config.expose_public_miners,
        log_file = logging::file_log_path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "stdout only".to_owned()),
        "startup"
    );

    let coord = PoolCoordinator::open(config.clone())?;
    let admin_auth = scrupool::admin::build_auth(&coord)?;
    tracing::info!(
        listen = %coord.config.listen,
        admin_enabled = admin_auth.is_enabled(),
        "listening"
    );

    if let Err(e) = coord.refresh_template(true).await {
        tracing::warn!(%e, "initial template wait failed; background poller will retry");
    }

    tokio::spawn(Arc::clone(&coord).run_template_poller());

    {
        let c = Arc::clone(&coord);
        let payout_interval = config.payout_interval();
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(payout_interval);
            loop {
                ticker.tick().await;
                if let Err(e) = run_settlement_cycle(&c).await {
                    tracing::error!(%e, "payout cycle failed");
                }
            }
        });
    }

    let listener = tokio::net::TcpListener::bind(&config.listen).await?;
    serve(listener, coord).await?;

    Ok(())
}

fn log_file_for(config: &PoolConfig) -> PathBuf {
    config
        .log_file
        .clone()
        .unwrap_or_else(|| logging::log_file_path(&config.data_dir))
}

fn read_log_files(log_path: &Path) -> Result<String, String> {
    let mut combined = String::new();
    for file in logging::log_files_for(log_path) {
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
