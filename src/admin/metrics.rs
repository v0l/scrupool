use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;

use crate::liveness::{ReadErrorKind, SessionEnd};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RejectReason {
    UnknownWorker,
    NonceOutsideSlice,
    StaleJob,
    Duplicate,
    LowDifficulty,
    LowDifficultyOutsideGrace,
    VerifyError,
    NotRecorded,
    Other,
}

impl RejectReason {
    pub const ALL: [RejectReason; 9] = [
        Self::UnknownWorker,
        Self::NonceOutsideSlice,
        Self::StaleJob,
        Self::Duplicate,
        Self::LowDifficulty,
        Self::LowDifficultyOutsideGrace,
        Self::VerifyError,
        Self::NotRecorded,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::UnknownWorker => "unknown_worker",
            Self::NonceOutsideSlice => "nonce_outside_slice",
            Self::StaleJob => "stale_job",
            Self::Duplicate => "duplicate",
            Self::LowDifficulty => "low_difficulty",
            Self::LowDifficultyOutsideGrace => "low_difficulty_outside_grace",
            Self::VerifyError => "verify_error",
            Self::NotRecorded => "not_recorded",
            Self::Other => "other",
        }
    }

    pub fn classify(reason: &str) -> Self {
        if reason.starts_with("unknown worker") {
            Self::UnknownWorker
        } else if reason.starts_with("nonce outside") {
            Self::NonceOutsideSlice
        } else if reason.starts_with("stale or unknown job") {
            Self::StaleJob
        } else if reason.starts_with("duplicate share") {
            Self::Duplicate
        } else if reason.starts_with("low difficulty share (outside grace") {
            Self::LowDifficultyOutsideGrace
        } else if reason.starts_with("low difficulty") {
            Self::LowDifficulty
        } else if reason.starts_with("RandomX verify error") || reason.starts_with("verify task") {
            Self::VerifyError
        } else if reason.starts_with("share could not be recorded") {
            Self::NotRecorded
        } else {
            Self::Other
        }
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }
}

const LATENCY_BUCKETS: usize = 32;

pub struct PoolMetrics {
    accepted: AtomicU64,
    rejected: [AtomicU64; RejectReason::ALL.len()],
    latency_micros_log2: [AtomicU64; LATENCY_BUCKETS],
    latency_micros_sum: AtomicU64,
    queue_wait_micros_sum: AtomicU64,
    worker_registrations: AtomicU64,
    disconnects: [AtomicU64; SessionEnd::ALL.len()],
    read_errors: [AtomicU64; ReadErrorKind::ALL.len()],
}

impl Default for PoolMetrics {
    fn default() -> Self {
        Self {
            accepted: AtomicU64::new(0),
            rejected: std::array::from_fn(|_| AtomicU64::new(0)),
            latency_micros_log2: std::array::from_fn(|_| AtomicU64::new(0)),
            latency_micros_sum: AtomicU64::new(0),
            queue_wait_micros_sum: AtomicU64::new(0),
            worker_registrations: AtomicU64::new(0),
            disconnects: std::array::from_fn(|_| AtomicU64::new(0)),
            read_errors: std::array::from_fn(|_| AtomicU64::new(0)),
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RejectCount {
    pub reason: &'static str,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LatencySummary {
    pub samples: u64,
    pub p50_micros: u64,
    pub p95_micros: u64,
    pub p99_micros: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MetricsSnapshot {
    pub accepted: u64,
    pub rejected: u64,
    pub rejects_by_reason: Vec<RejectCount>,
    pub stale_rate: f64,
    pub verify_latency: LatencySummary,
    pub worker_registrations: u64,
    pub disconnects_by_reason: Vec<RejectCount>,
    #[serde(default)]
    pub read_errors_by_kind: Vec<RejectCount>,
}

fn bucket_of(micros: u64) -> usize {
    ((64 - micros.max(1).leading_zeros()) as usize - 1).min(LATENCY_BUCKETS - 1)
}

fn bucket_upper_micros(bucket: usize) -> u64 {
    1u64 << (bucket + 1).min(63)
}

impl PoolMetrics {
    pub fn record_accepted(&self) {
        self.accepted.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_rejected(&self, reason: Option<&str>) {
        let class = reason.map_or(RejectReason::Other, RejectReason::classify);
        self.rejected[class.index()].fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_verify_latency(&self, took: Duration) {
        let micros = took.as_micros().min(u128::from(u64::MAX)) as u64;
        self.latency_micros_log2[bucket_of(micros)].fetch_add(1, Ordering::Relaxed);
        self.latency_micros_sum.fetch_add(micros, Ordering::Relaxed);
    }

    pub fn record_queue_wait(&self, took: Duration) {
        let micros = took.as_micros().min(u128::from(u64::MAX)) as u64;
        self.queue_wait_micros_sum.fetch_add(micros, Ordering::Relaxed);
    }

    pub fn render_prometheus(&self, queue_depth: usize, verifiers: usize, workers: usize) -> String {
        let s = self.snapshot();
        let seconds = |micros: u64| micros as f64 / 1e6;
        let mut out = String::new();
        let mut family = |name: &str, kind: &str, samples: Vec<(String, String)>| {
            out.push_str(&format!("# TYPE {name} {kind}\n"));
            for (suffix, value) in samples {
                out.push_str(&format!("{name}{suffix} {value}\n"));
            }
        };
        let one = |value: String| vec![(String::new(), value)];
        let labelled = |label: &str, rows: &[RejectCount]| {
            rows.iter()
                .map(|r| (format!("{{{label}=\"{}\"}}", r.reason), r.count.to_string()))
                .collect::<Vec<_>>()
        };
        family("scrupool_verify_queue_depth", "gauge", one(queue_depth.to_string()));
        family("scrupool_verifiers", "gauge", one(verifiers.to_string()));
        family("scrupool_workers_connected", "gauge", one(workers.to_string()));
        family("scrupool_shares_accepted_total", "counter", one(s.accepted.to_string()));
        family("scrupool_shares_rejected_total", "counter", labelled("reason", &s.rejects_by_reason));
        family("scrupool_disconnects_total", "counter", labelled("reason", &s.disconnects_by_reason));
        family("scrupool_read_errors_total", "counter", labelled("kind", &s.read_errors_by_kind));
        family("scrupool_worker_registrations_total", "counter", one(s.worker_registrations.to_string()));
        family(
            "scrupool_verify_queue_wait_seconds_total",
            "counter",
            one(seconds(self.queue_wait_micros_sum.load(Ordering::Relaxed)).to_string()),
        );
        let mut cumulative = 0;
        let mut latency = Vec::new();
        for (bucket, count) in self.latency_micros_log2.iter().enumerate() {
            cumulative += count.load(Ordering::Relaxed);
            let le = seconds(bucket_upper_micros(bucket));
            latency.push((format!("_bucket{{le=\"{le}\"}}"), cumulative.to_string()));
        }
        latency.push(("_bucket{le=\"+Inf\"}".into(), cumulative.to_string()));
        latency.push(("_sum".into(), seconds(self.latency_micros_sum.load(Ordering::Relaxed)).to_string()));
        latency.push(("_count".into(), cumulative.to_string()));
        family("scrupool_verify_latency_seconds", "histogram", latency);
        out
    }

    pub fn record_worker_registered(&self) {
        self.worker_registrations.fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_disconnect(&self, end: SessionEnd) {
        self.disconnects[end.index()].fetch_add(1, Ordering::Relaxed);
    }

    pub fn record_read_error(&self, kind: ReadErrorKind) {
        self.read_errors[kind.index()].fetch_add(1, Ordering::Relaxed);
    }

    pub fn snapshot(&self) -> MetricsSnapshot {
        let accepted = self.accepted.load(Ordering::Relaxed);
        let rejects_by_reason: Vec<RejectCount> = RejectReason::ALL
            .iter()
            .map(|r| RejectCount {
                reason: r.label(),
                count: self.rejected[r.index()].load(Ordering::Relaxed),
            })
            .collect();
        let rejected: u64 = rejects_by_reason.iter().map(|r| r.count).sum();
        let stale = rejects_by_reason
            .iter()
            .find(|r| r.reason == RejectReason::StaleJob.label())
            .map_or(0, |r| r.count);
        let total = accepted + rejected;
        let counts: Vec<u64> = self
            .latency_micros_log2
            .iter()
            .map(|b| b.load(Ordering::Relaxed))
            .collect();
        MetricsSnapshot {
            accepted,
            rejected,
            rejects_by_reason,
            stale_rate: if total == 0 { 0.0 } else { stale as f64 / total as f64 },
            verify_latency: summarize_latency(&counts),
            worker_registrations: self.worker_registrations.load(Ordering::Relaxed),
            disconnects_by_reason: SessionEnd::ALL
                .iter()
                .map(|e| RejectCount {
                    reason: e.label(),
                    count: self.disconnects[e.index()].load(Ordering::Relaxed),
                })
                .collect(),
            read_errors_by_kind: ReadErrorKind::ALL
                .iter()
                .map(|k| RejectCount {
                    reason: k.label(),
                    count: self.read_errors[k.index()].load(Ordering::Relaxed),
                })
                .collect(),
        }
    }
}

fn percentile_micros(counts: &[u64], total: u64, per_mille: u64) -> u64 {
    if total == 0 {
        return 0;
    }
    let rank = (total * per_mille).div_ceil(1000).max(1);
    let mut seen = 0;
    for (bucket, count) in counts.iter().enumerate() {
        seen += count;
        if seen >= rank {
            return bucket_upper_micros(bucket);
        }
    }
    bucket_upper_micros(counts.len() - 1)
}

fn summarize_latency(counts: &[u64]) -> LatencySummary {
    let samples: u64 = counts.iter().sum();
    LatencySummary {
        samples,
        p50_micros: percentile_micros(counts, samples, 500),
        p95_micros: percentile_micros(counts, samples, 950),
        p99_micros: percentile_micros(counts, samples, 990),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason_literals() -> Vec<String> {
        let source = include_str!("../coordinator.rs");
        let marker = "reason: Some(";
        let mut out = Vec::new();
        let mut rest = source;
        while let Some(at) = rest.find(marker) {
            rest = &rest[at + marker.len()..];
            let end = rest.find(')').unwrap_or(rest.len());
            let expr = &rest[..end];
            if let Some(start) = expr.find('"') {
                let tail = &expr[start + 1..];
                if let Some(close) = tail.find('"') {
                    out.push(tail[..close].to_owned());
                }
            }
        }
        out
    }

    #[test]
    fn every_reject_reason_in_the_coordinator_has_a_class() {
        let literals = reason_literals();
        assert!(literals.len() >= 7, "found {literals:?}");
        for text in literals {
            assert_ne!(RejectReason::classify(&text), RejectReason::Other, "{text}");
        }
    }

    #[test]
    fn rejects_are_counted_by_class_and_stale_rate_follows() {
        let m = PoolMetrics::default();
        m.record_accepted();
        m.record_accepted();
        m.record_rejected(Some("stale or unknown job_id"));
        m.record_rejected(Some("duplicate share"));
        m.record_rejected(Some("something new"));
        let s = m.snapshot();
        assert_eq!(s.accepted, 2);
        assert_eq!(s.rejected, 3);
        let count = |label: &str| s.rejects_by_reason.iter().find(|r| r.reason == label).unwrap().count;
        assert_eq!(count("stale_job"), 1);
        assert_eq!(count("duplicate"), 1);
        assert_eq!(count("other"), 1);
        assert!((s.stale_rate - 0.2).abs() < 1e-9);
    }

    #[test]
    fn disconnects_are_counted_by_reason() {
        let m = PoolMetrics::default();
        m.record_disconnect(SessionEnd::Idle);
        m.record_disconnect(SessionEnd::Idle);
        m.record_disconnect(SessionEnd::PeerClosed);
        let s = m.snapshot();
        assert_eq!(s.disconnects_by_reason.len(), SessionEnd::ALL.len());
        let count = |label: &str| s.disconnects_by_reason.iter().find(|r| r.reason == label).unwrap().count;
        assert_eq!(count("idle_no_bytes"), 2);
        assert_eq!(count("peer_closed"), 1);
        assert_eq!(count("write_error"), 0);
    }

    #[test]
    fn latency_percentiles_come_from_the_buckets() {
        let m = PoolMetrics::default();
        for _ in 0..98 {
            m.record_verify_latency(Duration::from_micros(100));
        }
        m.record_verify_latency(Duration::from_millis(50));
        m.record_verify_latency(Duration::from_millis(50));
        let s = m.snapshot().verify_latency;
        assert_eq!(s.samples, 100);
        assert_eq!(s.p50_micros, 128);
        assert!(s.p99_micros >= 50_000, "{s:?}");
        assert_eq!(PoolMetrics::default().snapshot().verify_latency.p99_micros, 0);
    }
}
