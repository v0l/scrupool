use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use crate::config::PoolConfig;
use crate::ledger::{AuditEntry, AuditRecord, LedgerError, PoolLedger};

pub const FEE_BPS_MAX: u16 = 5_000;
pub const TARGET_SHARE_SECS_MIN: u64 = 5;
pub const TARGET_SHARE_SECS_MAX: u64 = 300;
pub const TEXT_MAX_CHARS: usize = 200;
pub const WORKERS_LIMIT_MAX: usize = 1024;
pub const EXPIRY_MAX_SECS: u64 = 10 * 365 * 86_400;

const KEY_PAUSED: &str = "payouts_paused";
const KEY_SETTINGS: &str = "settings";
const KEY_RESTRICTION_PREFIX: &str = "restriction:";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestrictionKind {
    Ban,
    Limit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Restriction {
    pub address: String,
    pub kind: RestrictionKind,
    pub reason: String,
    pub reject_text: String,
    pub created_at: u64,
    pub expires_at: Option<u64>,
    pub max_workers: Option<usize>,
}

impl Restriction {
    fn active(&self, now: u64) -> bool {
        self.expires_at.is_none_or(|exp| exp > now)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub fee_bps: u16,
    pub min_share_diff: u64,
    pub target_share_secs: u64,
}

impl Settings {
    pub fn from_config(config: &PoolConfig) -> Self {
        Self {
            fee_bps: config.fee_bps.min(FEE_BPS_MAX),
            min_share_diff: config.min_share_diff.max(1),
            target_share_secs: config
                .target_share_secs
                .clamp(TARGET_SHARE_SECS_MIN, TARGET_SHARE_SECS_MAX),
        }
    }

    pub fn validate(&self, config: &PoolConfig) -> Result<(), String> {
        if self.fee_bps > FEE_BPS_MAX {
            return Err(format!("fee_bps must be at most {FEE_BPS_MAX}"));
        }
        let ceiling = config.initial_share_diff.max(config.min_share_diff).max(1);
        if self.min_share_diff == 0 || self.min_share_diff > ceiling {
            return Err(format!("min_share_diff must be between 1 and {ceiling}"));
        }
        if !(TARGET_SHARE_SECS_MIN..=TARGET_SHARE_SECS_MAX).contains(&self.target_share_secs) {
            return Err(format!(
                "target_share_secs must be between {TARGET_SHARE_SECS_MIN} and {TARGET_SHARE_SECS_MAX}"
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct SettingsPatch {
    pub fee_bps: Option<u16>,
    pub min_share_diff: Option<u64>,
    pub target_share_secs: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct Actor {
    pub pubkey: String,
    pub event_id: String,
}

pub struct AdminControls {
    paused: AtomicBool,
    fee_bps: AtomicU64,
    min_share_diff: AtomicU64,
    target_share_secs: AtomicU64,
    restriction_count: AtomicUsize,
    restrictions: RwLock<HashMap<String, Restriction>>,
    pub settlement_gate: tokio::sync::Mutex<()>,
}

fn clean_text(label: &str, raw: &str, required: bool) -> Result<String, String> {
    let text = raw.trim();
    if required && text.is_empty() {
        return Err(format!("{label} is required"));
    }
    if text.chars().count() > TEXT_MAX_CHARS {
        return Err(format!("{label} is longer than {TEXT_MAX_CHARS} characters"));
    }
    if text.chars().any(char::is_control) {
        return Err(format!("{label} has control characters"));
    }
    Ok(text.to_owned())
}

fn entry(at: u64, actor: &Actor, action: &str, target: &str, before: String, after: String) -> AuditEntry {
    AuditEntry {
        at,
        pubkey: actor.pubkey.clone(),
        event_id: actor.event_id.clone(),
        action: action.to_owned(),
        target: target.to_owned(),
        before,
        after,
    }
}

impl AdminControls {
    pub fn load(ledger: &PoolLedger, config: &PoolConfig) -> Result<Self, LedgerError> {
        let defaults = Settings::from_config(config);
        let settings = ledger
            .admin_state_get(KEY_SETTINGS)?
            .and_then(|raw| serde_json::from_str::<Settings>(&raw).ok())
            .filter(|s| s.validate(config).is_ok())
            .unwrap_or(defaults);
        let paused = ledger.admin_state_get(KEY_PAUSED)?.is_some();
        let mut map = HashMap::new();
        for (_, raw) in ledger.admin_state_list(KEY_RESTRICTION_PREFIX)? {
            if let Ok(r) = serde_json::from_str::<Restriction>(&raw) {
                map.insert(r.address.clone(), r);
            }
        }
        Ok(Self {
            paused: AtomicBool::new(paused),
            fee_bps: AtomicU64::new(u64::from(settings.fee_bps)),
            min_share_diff: AtomicU64::new(settings.min_share_diff),
            target_share_secs: AtomicU64::new(settings.target_share_secs),
            restriction_count: AtomicUsize::new(map.len()),
            restrictions: RwLock::new(map),
            settlement_gate: tokio::sync::Mutex::new(()),
        })
    }

    pub fn payouts_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn settings(&self) -> Settings {
        Settings {
            fee_bps: self.fee_bps.load(Ordering::Relaxed) as u16,
            min_share_diff: self.min_share_diff.load(Ordering::Relaxed),
            target_share_secs: self.target_share_secs.load(Ordering::Relaxed),
        }
    }

    pub fn fee_bps(&self) -> u16 {
        self.fee_bps.load(Ordering::Relaxed) as u16
    }

    pub fn min_share_diff(&self) -> u64 {
        self.min_share_diff.load(Ordering::Relaxed)
    }

    pub fn target_share_secs(&self) -> u64 {
        self.target_share_secs.load(Ordering::Relaxed)
    }

    pub fn has_restrictions(&self) -> bool {
        self.restriction_count.load(Ordering::Relaxed) > 0
    }

    pub fn restrictions(&self) -> Vec<Restriction> {
        let mut all: Vec<Restriction> = self.restrictions.read().unwrap().values().cloned().collect();
        all.sort_by(|a, b| a.address.cmp(&b.address));
        all
    }

    pub fn ban_text(&self, address: &str, now: u64) -> Option<String> {
        if !self.has_restrictions() {
            return None;
        }
        self.restrictions
            .read()
            .unwrap()
            .get(address)
            .filter(|r| r.kind == RestrictionKind::Ban && r.active(now))
            .map(|r| r.reject_text.clone())
    }

    pub fn registration_refusal(&self, address: &str, connected_for_address: usize, now: u64) -> Option<String> {
        if !self.has_restrictions() {
            return None;
        }
        let guard = self.restrictions.read().unwrap();
        let r = guard.get(address).filter(|r| r.active(now))?;
        match r.kind {
            RestrictionKind::Ban => Some(r.reject_text.clone()),
            RestrictionKind::Limit => r
                .max_workers
                .filter(|max| connected_for_address >= *max)
                .map(|_| r.reject_text.clone()),
        }
    }

    pub fn set_payouts_paused(
        &self,
        ledger: &PoolLedger,
        actor: &Actor,
        paused: bool,
        reason: &str,
        now: u64,
    ) -> Result<AuditRecord, String> {
        let reason = clean_text("reason", reason, paused)?;
        let before = self.payouts_paused();
        let value = paused.then_some(reason.as_str());
        let action = if paused { "payouts.pause" } else { "payouts.resume" };
        let record = ledger
            .admin_state_apply(
                KEY_PAUSED,
                value,
                &entry(now, actor, action, "payouts", format!("paused={before}"), format!("paused={paused} reason={reason}")),
            )
            .map_err(|e| e.to_string())?;
        self.paused.store(paused, Ordering::Relaxed);
        Ok(record)
    }

    pub fn apply_settings(
        &self,
        ledger: &PoolLedger,
        config: &PoolConfig,
        actor: &Actor,
        patch: &SettingsPatch,
        now: u64,
    ) -> Result<AuditRecord, String> {
        let before = self.settings();
        let after = Settings {
            fee_bps: patch.fee_bps.unwrap_or(before.fee_bps),
            min_share_diff: patch.min_share_diff.unwrap_or(before.min_share_diff),
            target_share_secs: patch.target_share_secs.unwrap_or(before.target_share_secs),
        };
        if after == before {
            return Err("no setting changed".into());
        }
        after.validate(config)?;
        let encode = |s: &Settings| serde_json::to_string(s).unwrap_or_default();
        let record = ledger
            .admin_state_apply(
                KEY_SETTINGS,
                Some(&encode(&after)),
                &entry(now, actor, "settings.change", "settings", encode(&before), encode(&after)),
            )
            .map_err(|e| e.to_string())?;
        self.fee_bps.store(u64::from(after.fee_bps), Ordering::Relaxed);
        self.min_share_diff.store(after.min_share_diff, Ordering::Relaxed);
        self.target_share_secs.store(after.target_share_secs, Ordering::Relaxed);
        Ok(record)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn restrict(
        &self,
        ledger: &PoolLedger,
        actor: &Actor,
        address: String,
        kind: RestrictionKind,
        reason: &str,
        reject_text: &str,
        expires_at: Option<u64>,
        max_workers: Option<usize>,
        now: u64,
    ) -> Result<AuditRecord, String> {
        let reason = clean_text("reason", reason, true)?;
        let reject_text = clean_text("reject_text", reject_text, true)?;
        if let Some(exp) = expires_at {
            if exp <= now || exp > now + EXPIRY_MAX_SECS {
                return Err("expires_at must be in the future and within ten years".into());
            }
        }
        let max_workers = match (kind, max_workers) {
            (RestrictionKind::Limit, Some(n)) if (1..=WORKERS_LIMIT_MAX).contains(&n) => Some(n),
            (RestrictionKind::Limit, _) => {
                return Err(format!("max_workers must be between 1 and {WORKERS_LIMIT_MAX}"))
            }
            (RestrictionKind::Ban, _) => None,
        };
        let restriction = Restriction {
            address: address.clone(),
            kind,
            reason,
            reject_text,
            created_at: now,
            expires_at,
            max_workers,
        };
        let before = self
            .restrictions
            .read()
            .unwrap()
            .get(&address)
            .map(|r| serde_json::to_string(r).unwrap_or_default())
            .unwrap_or_default();
        let after = serde_json::to_string(&restriction).map_err(|e| e.to_string())?;
        let action = match kind {
            RestrictionKind::Ban => "miner.ban",
            RestrictionKind::Limit => "miner.limit",
        };
        let record = ledger
            .admin_state_apply(
                &format!("{KEY_RESTRICTION_PREFIX}{address}"),
                Some(&after),
                &entry(now, actor, action, &address, before, after.clone()),
            )
            .map_err(|e| e.to_string())?;
        let mut guard = self.restrictions.write().unwrap();
        guard.insert(address, restriction);
        self.restriction_count.store(guard.len(), Ordering::Relaxed);
        Ok(record)
    }

    pub fn lift(
        &self,
        ledger: &PoolLedger,
        actor: &Actor,
        address: &str,
        now: u64,
    ) -> Result<AuditRecord, String> {
        let before = self
            .restrictions
            .read()
            .unwrap()
            .get(address)
            .map(|r| serde_json::to_string(r).unwrap_or_default())
            .ok_or_else(|| "no restriction for that address".to_owned())?;
        let record = ledger
            .admin_state_apply(
                &format!("{KEY_RESTRICTION_PREFIX}{address}"),
                None,
                &entry(now, actor, "miner.unrestrict", address, before, String::new()),
            )
            .map_err(|e| e.to_string())?;
        let mut guard = self.restrictions.write().unwrap();
        guard.remove(address);
        self.restriction_count.store(guard.len(), Ordering::Relaxed);
        Ok(record)
    }
}
