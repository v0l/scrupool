use std::collections::HashMap;
use std::sync::Mutex;

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ChurnRow {
    pub address: String,
    pub connections: u64,
    pub read_errors: u64,
    pub first_unix: u64,
    pub last_unix: u64,
    pub over_limit: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ChurnSnapshot {
    pub limit: u64,
    pub window_secs: u64,
    pub top: Vec<ChurnRow>,
}

#[derive(Debug, Clone)]
struct Entry {
    window_start: u64,
    connections: u64,
    read_errors: u64,
    first_unix: u64,
    last_unix: u64,
    flagged: bool,
}

pub struct ChurnTracker {
    limit: u64,
    window_secs: u64,
    entries: Mutex<HashMap<String, Entry>>,
    last_prune: Mutex<u64>,
}

impl ChurnTracker {
    pub fn new(limit: u64, window_secs: u64) -> Self {
        Self {
            limit: limit.max(1),
            window_secs: window_secs.max(1),
            entries: Mutex::new(HashMap::new()),
            last_prune: Mutex::new(0),
        }
    }

    pub fn record_connection(&self, address: &str, now: u64) -> bool {
        self.record(address, now, 1, 0)
    }

    pub fn record_read_error(&self, address: &str, now: u64) -> bool {
        self.record(address, now, 0, 1)
    }

    fn record(&self, address: &str, now: u64, connections: u64, read_errors: u64) -> bool {
        let mut entries = self.entries.lock().unwrap();
        self.prune(&mut entries, now);
        let entry = entries.entry(address.to_owned()).or_insert(Entry {
            window_start: now,
            connections: 0,
            read_errors: 0,
            first_unix: now,
            last_unix: now,
            flagged: false,
        });
        if now.saturating_sub(entry.window_start) >= self.window_secs {
            *entry = Entry {
                window_start: now,
                connections: 0,
                read_errors: 0,
                first_unix: now,
                last_unix: now,
                flagged: false,
            };
        }
        entry.connections += connections;
        entry.read_errors += read_errors;
        entry.last_unix = now;
        let crossed =
            !entry.flagged && (entry.connections > self.limit || entry.read_errors > self.limit);
        if crossed {
            entry.flagged = true;
            tracing::warn!(
                ip = %address,
                connections = entry.connections,
                read_errors = entry.read_errors,
                limit = self.limit,
                window_s = self.window_secs,
                first_unix = entry.first_unix,
                last_unix = entry.last_unix,
                "address connection churn over limit"
            );
        }
        crossed
    }

    fn prune(&self, entries: &mut HashMap<String, Entry>, now: u64) {
        let mut last = self.last_prune.lock().unwrap();
        if now.saturating_sub(*last) < self.window_secs {
            return;
        }
        *last = now;
        entries.retain(|_, e| now.saturating_sub(e.window_start) < self.window_secs);
    }

    pub fn snapshot(&self, now: u64, rows_max: usize) -> ChurnSnapshot {
        let entries = self.entries.lock().unwrap();
        let mut top: Vec<ChurnRow> = entries
            .iter()
            .filter(|(_, e)| now.saturating_sub(e.window_start) < self.window_secs)
            .map(|(address, e)| ChurnRow {
                address: address.clone(),
                connections: e.connections,
                read_errors: e.read_errors,
                first_unix: e.first_unix,
                last_unix: e.last_unix,
                over_limit: e.flagged,
            })
            .collect();
        top.sort_by(|a, b| {
            b.connections
                .cmp(&a.connections)
                .then(b.read_errors.cmp(&a.read_errors))
                .then(a.address.cmp(&b.address))
        });
        top.truncate(rows_max);
        ChurnSnapshot {
            limit: self.limit,
            window_secs: self.window_secs,
            top,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_the_limit_flags_once_per_window() {
        let t = ChurnTracker::new(3, 100);
        let flags: Vec<bool> = (0..8)
            .map(|i| t.record_connection("1.2.3.4", 10 + i))
            .collect();
        assert_eq!(flags.iter().filter(|f| **f).count(), 1);
        assert!(flags[3]);
        let row = &t.snapshot(20, 10).top[0];
        assert_eq!(
            (
                row.connections,
                row.first_unix,
                row.last_unix,
                row.over_limit
            ),
            (8, 10, 17, true)
        );
    }

    #[test]
    fn read_errors_cross_the_limit_on_their_own() {
        let t = ChurnTracker::new(2, 100);
        assert!(!t.record_read_error("a", 1));
        assert!(!t.record_read_error("a", 2));
        assert!(t.record_read_error("a", 3));
        assert!(!t.record_read_error("a", 4));
    }

    #[test]
    fn a_new_window_starts_clean_and_can_flag_again() {
        let t = ChurnTracker::new(1, 10);
        assert!(!t.record_connection("a", 0));
        assert!(t.record_connection("a", 1));
        assert!(!t.record_connection("a", 10));
        assert!(t.record_connection("a", 11));
    }

    #[test]
    fn addresses_are_counted_apart_and_ranked() {
        let t = ChurnTracker::new(100, 100);
        t.record_connection("quiet", 1);
        for _ in 0..4 {
            t.record_connection("busy", 2);
        }
        let snap = t.snapshot(5, 1);
        assert_eq!(snap.top.len(), 1);
        assert_eq!(snap.top[0].address, "busy");
        assert!(t.snapshot(500, 10).top.is_empty());
    }

    #[test]
    fn expired_entries_are_pruned() {
        let t = ChurnTracker::new(5, 10);
        t.record_connection("old", 0);
        t.record_connection("new", 25);
        assert_eq!(t.entries.lock().unwrap().len(), 1);
    }
}
