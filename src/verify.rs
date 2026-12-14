use std::sync::Arc;

use scruple::crypto::Hash32;
use scruple::pow::{PowError, SharedVerifier};
use scruple::types::BlockHeader;
use tokio::sync::Semaphore;

pub fn verifier_count(configured: usize, cpus: usize) -> usize {
    if configured > 0 {
        configured
    } else {
        cpus.max(1)
    }
}

pub struct VerifierPool {
    permits: Semaphore,
    verifier: Arc<SharedVerifier>,
    capacity: usize,
    waiting: std::sync::atomic::AtomicUsize,
}

impl VerifierPool {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            permits: Semaphore::new(capacity),
            verifier: Arc::new(SharedVerifier::new()),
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

    pub fn cache_builds(&self) -> u64 {
        self.verifier.cache_builds()
    }

    pub async fn checkout(&self) -> VerifierLease<'_> {
        self.waiting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let permit = self.permits.acquire().await;
        self.waiting.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        VerifierLease {
            verifier: Arc::clone(&self.verifier),
            _permit: permit.expect("verifier pool closed"),
        }
    }
}

pub struct VerifierLease<'a> {
    verifier: Arc<SharedVerifier>,
    _permit: tokio::sync::SemaphorePermit<'a>,
}

impl VerifierLease<'_> {
    pub async fn hash_header(
        &mut self,
        seed: Hash32,
        header: BlockHeader,
    ) -> Result<Result<Hash32, PowError>, tokio::task::JoinError> {
        let verifier = Arc::clone(&self.verifier);
        tokio::task::spawn_blocking(move || verifier.hash_header(seed, &header)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scruple::pow::RandomXEngine;

    #[test]
    fn verifier_count_defaults_to_the_cpu_count_and_honours_the_setting() {
        assert_eq!(verifier_count(0, 48), 48);
        assert_eq!(verifier_count(0, 0), 1);
        assert_eq!(verifier_count(3, 48), 3);
    }

    fn sample_header() -> BlockHeader {
        BlockHeader {
            version: 1,
            prev_hash: [1u8; 32],
            merkle_root: [2u8; 32],
            timestamp: 1_700_000_000,
            target_bits: 0x207f_ffff,
            nonce: 0,
        }
    }

    #[tokio::test]
    async fn the_light_cache_is_built_once_per_seed_however_many_hash_at_once() {
        let pool = Arc::new(VerifierPool::new(4));
        assert_eq!(pool.cache_builds(), 0);
        let seed = [9u8; 32];
        let reference = RandomXEngine::new().hash_header(seed, &sample_header()).unwrap();
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let pool = Arc::clone(&pool);
            tasks.push(tokio::spawn(async move {
                let mut lease = pool.checkout().await;
                lease.hash_header(seed, sample_header()).await.unwrap().unwrap()
            }));
        }
        for t in tasks {
            assert_eq!(t.await.unwrap(), reference);
        }
        assert_eq!(pool.cache_builds(), 1);
    }

    #[tokio::test]
    async fn at_most_the_capacity_hash_at_the_same_time() {
        let pool = VerifierPool::new(2);
        let _a = pool.checkout().await;
        let _b = pool.checkout().await;
        assert_eq!(pool.waiting(), 0);
        let third = tokio::time::timeout(std::time::Duration::from_millis(50), pool.checkout()).await;
        assert!(third.is_err());
    }
}
