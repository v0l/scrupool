use std::sync::Arc;

use serde::Serialize;

use crate::config::PoolConfig;
use crate::coordinator::{now_unix_secs, PoolCoordinator, WorkerRow};
use crate::ledger::{BlockStatus, LedgerError, MinerAccount, PoolBlockRecord, PoolLedger};
use crate::payouts::{fetch_spendable, wallet_address_hashes};

use super::churn::ChurnSnapshot;
use super::metrics::MetricsSnapshot;

pub const CHURN_ROWS_MAX: usize = 20;

pub const MINER_ROWS_MAX: usize = 200;
pub const BLOCK_ROWS_MAX: usize = 100;

#[derive(Debug, Serialize)]
pub struct MinersResponse {
    pub connected_workers: usize,
    pub connected_miners: usize,
    pub worker_registrations: u64,
    pub workers: Vec<WorkerRow>,
    pub top_accounts: Vec<MinerAccount>,
    pub accounts_total: usize,
}

#[derive(Debug, Serialize)]
pub struct SharesResponse {
    pub accepted_last_minute: u64,
    pub metrics: MetricsSnapshot,
    pub verify_queue_depth: usize,
    pub verifier_engines: usize,
    pub verifier_engines_created: usize,
    pub churn: ChurnSnapshot,
}

#[derive(Debug, Serialize)]
pub struct BlocksResponse {
    pub found: usize,
    pub immature: usize,
    pub confirmed: usize,
    pub orphaned: usize,
    pub recent: Vec<PoolBlockRecord>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct LedgerResponse {
    pub owed_grains: u64,
    pub owed_payable_grains: u64,
    pub owed_below_minimum_grains: u64,
    pub accounts_owed: usize,
    pub paid_grains_total: u64,
    pub fees_charged_grains_total: u64,
    pub payouts_total: usize,
    pub last_payout_unix: u64,
    pub in_flight_payouts: usize,
    pub immature_reward_grains: u64,
    pub min_payout_grains: u64,
    pub fee_bps: u16,
    pub fee_address: Option<String>,
    pub payout_interval_secs: u64,
    pub payout_cooldown_secs: u64,
    pub next_payout_unix: u64,
}

#[derive(Debug, Serialize)]
pub struct WalletResponse {
    pub spendable_grains: Option<u64>,
    pub immature_grains: Option<u64>,
    pub owed_grains: u64,
    pub solvency_grains: Option<i128>,
    pub error: Option<String>,
}

pub fn miners_snapshot(coord: &PoolCoordinator) -> Result<MinersResponse, LedgerError> {
    let workers = coord.worker_rows();
    let connected_miners = workers
        .iter()
        .map(|w| w.address.as_str())
        .collect::<std::collections::HashSet<_>>()
        .len();
    let mut accounts = coord.ledger.list_miners()?;
    let accounts_total = accounts.len();
    accounts.sort_by(|a, b| {
        b.pending_grains
            .cmp(&a.pending_grains)
            .then(b.last_seen.cmp(&a.last_seen))
    });
    accounts.truncate(MINER_ROWS_MAX);
    Ok(MinersResponse {
        connected_workers: workers.len(),
        connected_miners,
        worker_registrations: coord.metrics.snapshot().worker_registrations,
        workers,
        top_accounts: accounts,
        accounts_total,
    })
}

pub fn shares_snapshot(coord: &PoolCoordinator) -> SharesResponse {
    let verifiers = coord.verifiers();
    SharesResponse {
        accepted_last_minute: coord.accepted_shares_since(now_unix_secs().saturating_sub(60)),
        metrics: coord.metrics.snapshot(),
        verify_queue_depth: verifiers.waiting(),
        verifier_engines: verifiers.capacity(),
        verifier_engines_created: verifiers.cache_builds() as usize,
        churn: coord.churn.snapshot(now_unix_secs(), CHURN_ROWS_MAX),
    }
}

pub fn blocks_snapshot(ledger: &PoolLedger) -> Result<BlocksResponse, LedgerError> {
    let blocks = ledger.list_blocks()?;
    let count = |s: BlockStatus| blocks.iter().filter(|b| b.status == s).count();
    Ok(BlocksResponse {
        found: blocks.len(),
        immature: count(BlockStatus::Immature),
        confirmed: count(BlockStatus::Confirmed),
        orphaned: count(BlockStatus::Orphaned),
        recent: blocks.into_iter().take(BLOCK_ROWS_MAX).collect(),
    })
}

pub fn ledger_snapshot(
    ledger: &PoolLedger,
    config: &PoolConfig,
    fee_address: Option<String>,
) -> Result<LedgerResponse, LedgerError> {
    let miners = ledger.list_miners()?;
    let min_payout = config.min_payout_grains.max(scruple::params::DUST_FLOOR);
    let owed: u64 = miners.iter().map(|m| m.pending_grains).sum();
    let payable: u64 = miners
        .iter()
        .filter(|m| m.pending_grains >= min_payout)
        .map(|m| m.pending_grains)
        .sum();
    let payouts = ledger.list_payouts(usize::MAX)?;
    let last_payout_unix = payouts.first().map_or(0, |p| p.timestamp);
    let cooldown_secs = config.payout_cooldown().as_secs();
    let next_payout_unix = if last_payout_unix == 0 || cooldown_secs == 0 {
        0
    } else {
        last_payout_unix.saturating_add(cooldown_secs)
    };
    let blocks = ledger.list_blocks()?;
    Ok(LedgerResponse {
        owed_grains: owed,
        owed_payable_grains: payable,
        owed_below_minimum_grains: owed - payable,
        accounts_owed: miners.iter().filter(|m| m.pending_grains > 0).count(),
        paid_grains_total: miners.iter().map(|m| m.paid_grains).sum(),
        fees_charged_grains_total: payouts.iter().map(|p| p.fee_charged_grains).sum(),
        payouts_total: payouts.len(),
        last_payout_unix,
        in_flight_payouts: ledger.list_pending_payouts()?.len(),
        immature_reward_grains: blocks
            .iter()
            .filter(|b| b.status == BlockStatus::Immature)
            .map(|b| b.reward_grains)
            .sum(),
        min_payout_grains: min_payout,
        fee_bps: config.fee_bps,
        fee_address,
        payout_interval_secs: config.payout_interval().as_secs(),
        payout_cooldown_secs: config.payout_cooldown().as_secs(),
        next_payout_unix,
    })
}

pub async fn wallet_snapshot(coord: &Arc<PoolCoordinator>, owed_grains: u64) -> WalletResponse {
    let hashes = wallet_address_hashes(coord).await;
    match fetch_spendable(coord, &hashes).await {
        Ok(utxos) => {
            let spendable: u64 = utxos
                .iter()
                .filter(|u| u.mature)
                .map(|u| u.utxo.output.amount)
                .sum();
            let immature: u64 = utxos
                .iter()
                .filter(|u| !u.mature)
                .map(|u| u.utxo.output.amount)
                .sum();
            WalletResponse {
                spendable_grains: Some(spendable),
                immature_grains: Some(immature),
                owed_grains,
                solvency_grains: Some(i128::from(spendable) - i128::from(owed_grains)),
                error: None,
            }
        }
        Err(e) => WalletResponse {
            spendable_grains: None,
            immature_grains: None,
            owed_grains,
            solvency_grains: None,
            error: Some(e.chars().take(200).collect()),
        },
    }
}
