use std::sync::Mutex;

use scruple::crypto::Hash32;
use scruple::pow::{PowError, RandomXEngine};
use scruple::types::BlockHeader;
use tokio::sync::Semaphore;

pub const LIGHT_ENGINE_BYTES_PER_SEED: u64 = 258 * 1024 * 1024;
pub const SEEDS_HELD_PER_ENGINE: u64 = 2;

pub fn verifier_count(configured: usize, cpus: usize, mem_available_bytes: Option<u64>) -> usize {
    if configured > 0 {
        return configured;
    }
    let by_memory = mem_available_bytes
        .map(|m| (m / (LIGHT_ENGINE_BYTES_PER_SEED * SEEDS_HELD_PER_ENGINE)) as usize)
        .unwrap_or(1);
    cpus.min(by_memory).max(1)
}

pub fn mem_available_bytes() -> Option<u64> {
    let host = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| parse_meminfo_available(&s));
    let cgroup = cgroup_headroom(
        std::fs::read_to_string("/sys/fs/cgroup/memory.max").ok().as_deref(),
        std::fs::read_to_string("/sys/fs/cgroup/memory.current").ok().as_deref(),
    );
    match (host, cgroup) {
        (Some(h), Some(c)) => Some(h.min(c)),
        (h, c) => h.or(c),
    }
}

fn parse_meminfo_available(meminfo: &str) -> Option<u64> {
    meminfo
        .lines()
        .find_map(|l| l.strip_prefix("MemAvailable:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .map(|kb| kb * 1024)
}

fn cgroup_headroom(max: Option<&str>, current: Option<&str>) -> Option<u64> {
    let max: u64 = max?.trim().parse().ok()?;
    let current: u64 = current.and_then(|c| c.trim().parse().ok()).unwrap_or(0);
    Some(max.saturating_sub(current))
}

pub struct VerifierPool {
    permits: Semaphore,
    idle: Mutex<Vec<RandomXEngine>>,
    capacity: usize,
    waiting: std::sync::atomic::AtomicUsize,
}

impl VerifierPool {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            permits: Semaphore::new(capacity),
            idle: Mutex::new(Vec::with_capacity(capacity)),
            capacity,
            waiting: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    pub fn waiting(&self) -> usize {
        self.waiting.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn engines_created(&self) -> usize {
        self.idle.lock().unwrap().len() + (self.capacity - self.permits.available_permits())
    }

    pub async fn checkout(&self) -> VerifierLease<'_> {
        self.waiting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let permit = self.permits.acquire().await;
        self.waiting.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        let permit = permit.expect("verifier pool closed");
        let engine = self.idle.lock().unwrap().pop().unwrap_or_default();
        VerifierLease {
            pool: self,
            engine: Some(engine),
            _permit: permit,
        }
    }
}

pub struct VerifierLease<'a> {
    pool: &'a VerifierPool,
    engine: Option<RandomXEngine>,
    _permit: tokio::sync::SemaphorePermit<'a>,
}

impl VerifierLease<'_> {
    pub async fn hash_header(
        &mut self,
        seed: Hash32,
        header: BlockHeader,
    ) -> Result<Result<Hash32, PowError>, tokio::task::JoinError> {
        let mut engine = self.engine.take().expect("lease holds an engine");
        let (engine, hash) = tokio::task::spawn_blocking(move || {
            let hash = engine.hash_header(seed, &header);
            (engine, hash)
        })
        .await?;
        self.engine = Some(engine);
        Ok(hash)
    }
}

impl Drop for VerifierLease<'_> {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.take() {
            self.pool.idle.lock().unwrap().push(engine);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifier_count_is_capped_by_cpus_and_by_memory() {
        let gb = 1024 * 1024 * 1024u64;
        assert_eq!(verifier_count(0, 48, Some(64 * gb)), 48);
        assert_eq!(verifier_count(0, 48, Some(4 * gb)), 7);
        assert_eq!(verifier_count(0, 2, Some(4 * gb)), 2);
        assert_eq!(verifier_count(0, 8, Some(100 * 1024 * 1024)), 1);
        assert_eq!(verifier_count(0, 8, None), 1);
        assert_eq!(verifier_count(3, 48, Some(64 * gb)), 3);
    }

    #[test]
    fn available_memory_reads_meminfo_and_a_container_limit() {
        let meminfo = "MemTotal:       65176224 kB\nMemFree:  100 kB\nMemAvailable:    4194304 kB\n";
        assert_eq!(parse_meminfo_available(meminfo), Some(4 * 1024 * 1024 * 1024));
        assert_eq!(parse_meminfo_available("MemTotal: 1 kB\n"), None);
        assert_eq!(cgroup_headroom(Some("max\n"), Some("100\n")), None);
        assert_eq!(cgroup_headroom(Some("2147483648\n"), Some("1073741824\n")), Some(1073741824));
        assert_eq!(cgroup_headroom(Some("100"), Some("200")), Some(0));
        assert_eq!(cgroup_headroom(None, Some("1")), None);
    }

    #[tokio::test]
    async fn engines_are_created_on_demand_and_reused() {
        let pool = VerifierPool::new(4);
        assert_eq!(pool.engines_created(), 0);
        {
            let _a = pool.checkout().await;
            let _b = pool.checkout().await;
            assert_eq!(pool.engines_created(), 2);
        }
        assert_eq!(pool.engines_created(), 2);
        let _c = pool.checkout().await;
        assert_eq!(pool.engines_created(), 2);
    }

    #[tokio::test]
    async fn concurrent_hashes_use_separate_engines_and_agree() {
        let pool = std::sync::Arc::new(VerifierPool::new(4));
        let header = BlockHeader {
            version: 1,
            prev_hash: [1u8; 32],
            merkle_root: [2u8; 32],
            timestamp: 1_700_000_000,
            target_bits: 0x207f_ffff,
            nonce: 0,
        };
        let seed = [9u8; 32];
        let reference = RandomXEngine::new().hash_header(seed, &header).unwrap();
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let pool = std::sync::Arc::clone(&pool);
            let header = header.clone();
            tasks.push(tokio::spawn(async move {
                let mut lease = pool.checkout().await;
                lease.hash_header(seed, header).await.unwrap().unwrap()
            }));
        }
        for t in tasks {
            assert_eq!(t.await.unwrap(), reference);
        }
        assert_eq!(pool.engines_created(), 4);
    }
}
