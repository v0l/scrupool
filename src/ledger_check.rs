use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use clap::Parser;
use scruple::params::Network;
use scruple::rpc::{call_rpc, read_rpc_cookie};

use crate::ledger::{revocation_plan, BlockStatus, MinerAccount, PoolBlockRecord, PoolLedger};

#[derive(Debug, Clone, Parser)]
#[command(name = "scrupool ledger verify")]
pub struct VerifyArgs {
    #[arg(long)]
    pub ledger: PathBuf,
    #[arg(long, default_value = "127.0.0.1:18332")]
    pub node_rpc: String,
    #[arg(long)]
    pub rpc_cookie: Option<PathBuf>,
    #[arg(long, default_value = "mainnet")]
    pub network: Network,
    #[arg(long)]
    pub fee_address: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainMatch {
    Active,
    Replaced,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockCheck {
    pub height: u64,
    pub ledger_hash: String,
    pub node_hash: Option<String>,
    pub status: BlockStatus,
    pub chain: ChainMatch,
    pub credited_grains: u64,
    pub recoverable_grains: u64,
    pub paid_grains: u64,
}

pub fn check_blocks(
    blocks: &[PoolBlockRecord],
    miners: &[MinerAccount],
    fee_address: Option<&str>,
    node_hash_at: impl Fn(u64) -> Option<String>,
) -> Vec<BlockCheck> {
    let mut pending: BTreeMap<&str, u64> = miners
        .iter()
        .map(|m| (m.address.as_str(), m.pending_grains))
        .collect();
    let mut ordered: Vec<&PoolBlockRecord> = blocks.iter().collect();
    ordered.sort_by_key(|b| (b.height, b.hash_hex.clone()));
    ordered
        .into_iter()
        .map(|blk| {
            let node_hash = node_hash_at(blk.height);
            let chain = match &node_hash {
                None => ChainMatch::Unknown,
                Some(h) if h.eq_ignore_ascii_case(&blk.hash_hex) => ChainMatch::Active,
                Some(_) => ChainMatch::Replaced,
            };
            let credited_now = blk.settled && blk.status == BlockStatus::Confirmed;
            let (credited, recoverable) = if credited_now && chain == ChainMatch::Replaced {
                let plan = revocation_plan(blk, fee_address, |a| {
                    pending.get(a).copied().unwrap_or(0)
                });
                for r in &plan {
                    if let Some(p) = pending.get_mut(r.address.as_str()) {
                        *p -= r.recoverable;
                    }
                }
                (
                    plan.iter().map(|r| r.credited).sum(),
                    plan.iter().map(|r| r.recoverable).sum(),
                )
            } else if credited_now {
                (blk.reward_grains, 0)
            } else {
                (0, 0)
            };
            BlockCheck {
                height: blk.height,
                ledger_hash: blk.hash_hex.clone(),
                node_hash,
                status: blk.status,
                chain,
                credited_grains: credited,
                recoverable_grains: recoverable,
                paid_grains: if chain == ChainMatch::Replaced {
                    credited - recoverable
                } else {
                    0
                },
            }
        })
        .collect()
}

pub fn render_report(checks: &[BlockCheck]) -> String {
    let mut out = String::from("height\tstatus\tchain\tledger_hash\tnode_hash\tcredited\tunpaid\tpaid\n");
    for c in checks {
        out.push_str(&format!(
            "{}\t{:?}\t{:?}\t{}\t{}\t{}\t{}\t{}\n",
            c.height,
            c.status,
            c.chain,
            c.ledger_hash,
            c.node_hash.as_deref().unwrap_or("-"),
            c.credited_grains,
            c.recoverable_grains,
            c.paid_grains,
        ));
    }
    let bad: Vec<&BlockCheck> = checks
        .iter()
        .filter(|c| c.chain == ChainMatch::Replaced && c.status != BlockStatus::Orphaned)
        .collect();
    let credited: u64 = bad.iter().map(|c| c.credited_grains).sum();
    let unpaid: u64 = bad.iter().map(|c| c.recoverable_grains).sum();
    let paid: u64 = bad.iter().map(|c| c.paid_grains).sum();
    out.push_str(&format!(
        "blocks_checked={} mismatched_not_orphaned={} credited={credited} unpaid={unpaid} paid={paid}\n",
        checks.len(),
        bad.len()
    ));
    out
}

fn node_hash_at(rpc: &str, cookie: Option<&str>, height: u64) -> Result<Option<String>, String> {
    let resp = call_rpc(
        rpc,
        "get_headers",
        serde_json::json!({ "from_height": height, "count": 1 }),
        cookie,
    )?;
    Ok(resp["headers"]
        .as_array()
        .and_then(|a| a.first())
        .filter(|h| h["height"].as_u64().is_none_or(|got| got == height))
        .and_then(|h| h["hash"].as_str())
        .map(str::to_owned))
}

fn resolve_cookie(path: Option<&Path>) -> Result<Option<String>, String> {
    match path {
        None => Ok(None),
        Some(p) if p.is_dir() => read_rpc_cookie(p).map(Some),
        Some(p) => std::fs::read_to_string(p)
            .map(|s| Some(s.trim().to_owned()))
            .map_err(|e| format!("read cookie {}: {e}", p.display())),
    }
}

pub fn run(args: VerifyArgs) -> Result<String, String> {
    let ledger = PoolLedger::open_existing(&args.ledger).map_err(|e| e.to_string())?;
    let blocks = ledger.list_blocks().map_err(|e| e.to_string())?;
    let miners = ledger.list_miners().map_err(|e| e.to_string())?;
    let cookie = resolve_cookie(args.rpc_cookie.as_deref())?;
    let mut hashes: BTreeMap<u64, Option<String>> = BTreeMap::new();
    for blk in &blocks {
        if let std::collections::btree_map::Entry::Vacant(slot) = hashes.entry(blk.height) {
            let h = node_hash_at(&args.node_rpc, cookie.as_deref(), blk.height)?;
            slot.insert(h);
        }
    }
    let checks = check_blocks(&blocks, &miners, args.fee_address.as_deref(), |h| {
        hashes.get(&h).cloned().flatten()
    });
    Ok(render_report(&checks))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(height: u64, hash: &str, status: BlockStatus, weights: &[(&str, u128)]) -> PoolBlockRecord {
        PoolBlockRecord {
            height,
            hash_hex: hash.into(),
            reward_grains: 1_000,
            fee_grains: 0,
            finder_address: "a".into(),
            finder_worker: "w".into(),
            timestamp: 1,
            status,
            settled: status != BlockStatus::Immature,
            pplns_weights: weights.iter().map(|(a, w)| ((*a).into(), *w)).collect(),
            round_work: 0,
            expected_work: 0,
            effort_pct: 0.0,
            fee_bps: Some(0),
            fee_address: None,
            unrecovered_grains: 0,
        }
    }

    fn miner(addr: &str, pending: u64) -> MinerAccount {
        MinerAccount {
            address: addr.into(),
            pending_grains: pending,
            ..MinerAccount::default()
        }
    }

    #[test]
    fn replaced_confirmed_block_splits_credit_into_unpaid_and_paid() {
        let blocks = vec![
            block(5, "aa", BlockStatus::Confirmed, &[("a", 1), ("b", 1)]),
            block(6, "bb", BlockStatus::Confirmed, &[("a", 1)]),
        ];
        let miners = vec![miner("a", 100), miner("b", 500)];
        let checks = check_blocks(&blocks, &miners, None, |h| {
            Some(if h == 5 { "cc".into() } else { "bb".into() })
        });
        assert_eq!(checks[0].chain, ChainMatch::Replaced);
        assert_eq!(checks[0].credited_grains, 1_000);
        assert_eq!(checks[0].recoverable_grains, 600);
        assert_eq!(checks[0].paid_grains, 400);
        assert_eq!(checks[1].chain, ChainMatch::Active);
        assert_eq!(checks[1].paid_grains, 0);
    }

    #[test]
    fn report_counts_only_mismatches_not_yet_orphaned() {
        let blocks = vec![
            block(5, "aa", BlockStatus::Confirmed, &[("a", 1)]),
            block(6, "bb", BlockStatus::Orphaned, &[("a", 1)]),
        ];
        let checks = check_blocks(&blocks, &[miner("a", 1_000)], None, |_| Some("zz".into()));
        let report = render_report(&checks);
        assert!(report.contains("mismatched_not_orphaned=1 credited=1000 unpaid=1000 paid=0"));
    }
}
