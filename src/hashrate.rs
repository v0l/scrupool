use std::time::Instant;

const MIN_AGE_SECS: f64 = 60.0;

#[derive(Debug, Clone, Copy)]
pub struct WorkRate {
    tau_secs: f64,
    started: Instant,
    updated: Instant,
    decayed_work: f64,
}

impl WorkRate {
    pub fn new(tau_secs: u64, now: Instant) -> Self {
        Self { tau_secs: tau_secs.max(1) as f64, started: now, updated: now, decayed_work: 0.0 }
    }

    fn decayed_at(&self, now: Instant) -> f64 {
        let idle = now.saturating_duration_since(self.updated).as_secs_f64();
        self.decayed_work * (-idle / self.tau_secs).exp()
    }

    pub fn add(&mut self, work: u64, now: Instant) {
        self.decayed_work = self.decayed_at(now) + work as f64;
        self.updated = now.max(self.updated);
    }

    pub fn hps(&self, now: Instant) -> u64 {
        let age = now.saturating_duration_since(self.started).as_secs_f64().max(MIN_AGE_SECS);
        let covered = self.tau_secs * (1.0 - (-age / self.tau_secs).exp());
        (self.decayed_at(now) / covered).round() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn fed(rate_hps: u64, share_every: u64, secs: u64) -> (WorkRate, Instant) {
        let start = Instant::now();
        let mut rate = WorkRate::new(600, start);
        for s in (share_every..=secs).step_by(share_every as usize) {
            rate.add(rate_hps * share_every, start + Duration::from_secs(s));
        }
        (rate, start + Duration::from_secs(secs))
    }

    #[test]
    fn a_steady_miner_reads_its_real_rate_early_and_late() {
        for secs in [120, 600, 3600] {
            let (rate, now) = fed(10_000, 5, secs);
            let got = rate.hps(now);
            assert!((9_500..=10_500).contains(&got), "after {secs}s read {got}");
        }
    }

    #[test]
    fn an_idle_miner_decays_towards_zero() {
        let (rate, now) = fed(10_000, 5, 3600);
        assert!(rate.hps(now + Duration::from_secs(600)) < 4_000);
        assert_eq!(rate.hps(now + Duration::from_secs(36_000)), 0);
    }

    #[test]
    fn one_early_share_is_spread_over_a_minute() {
        let start = Instant::now();
        let mut rate = WorkRate::new(600, start);
        rate.add(600_000, start);
        assert!(rate.hps(start) <= 10_600);
    }
}
