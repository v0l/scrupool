use std::net::SocketAddr;
use std::sync::Arc;

use clap::Parser;
use scrupool::config::PoolConfig;
use scrupool::coordinator::PoolCoordinator;
use scrupool::ledger_check::{self, VerifyArgs};
use scrupool::http::serve;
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
    let config = PoolConfig::parse();
    let listen_addr: SocketAddr = config.listen.parse()?;
    let poll_interval = config.template_poll_interval();
    let payout_interval = config.payout_interval();

    let coord = PoolCoordinator::open(config.clone())?;
    let admin_auth = scrupool::admin::build_auth(&coord)?;
    eprintln!(
        "[scrupool] admin_pubkeys={:?} admin_listen={:?}",
        admin_auth.allow_list_npubs(),
        config.admin_listen
    );
    let admin_listener = match (&config.admin_listen, admin_auth.is_enabled()) {
        (Some(addr), true) => Some(tokio::net::TcpListener::bind(addr.parse::<SocketAddr>()?).await?),
        (Some(_), false) => {
            eprintln!("[scrupool] admin listener not started: no --admin-pubkeys");
            None
        }
        _ => None,
    };
    eprintln!(
        "[scrupool] listening on {} network={:?} rpc={} wallet_addr={} fee_bps={} template_poll={:?}",
        listen_addr,
        config.network,
        config.node_rpc,
        coord.current_mining_address(),
        config.fee_bps,
        poll_interval
    );

    // Wait briefly or do best-effort initial template pull so workers get work immediately on start.
    if let Err(e) = coord.refresh_template(true).await {
        eprintln!("[scrupool] initial template wait ({e}); background poller will retry");
    }

    // Template & cookie poller loop.
    tokio::spawn(Arc::clone(&coord).run_template_poller());

    // Maturity + PPLNS batch payout loop.
    {
        let c = Arc::clone(&coord);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(payout_interval);
            loop {
                ticker.tick().await;
                if let Err(e) = run_settlement_cycle(&c).await {
                    eprintln!("[scrupool] payout cycle: {e}");
                }
            }
        });
    }

    if let Some(admin_listener) = admin_listener {
        let c = Arc::clone(&coord);
        tokio::spawn(async move {
            if let Err(e) = scrupool::admin::serve_admin(admin_listener, c).await {
                eprintln!("[scrupool] admin listener: {e}");
            }
        });
    }

    let listener = tokio::net::TcpListener::bind(listen_addr).await?;
    serve(listener, coord).await?;

    Ok(())
}
