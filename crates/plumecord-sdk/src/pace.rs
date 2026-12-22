use std::collections::HashSet;

const SHORTEST_PAUSE_MS: u64 = 1_000;
const UNNAMED_PAUSE_MS: u64 = 60_000;
const LONGEST_PAUSE_S: f64 = 3_600.0;

#[derive(Debug)]
pub struct Pacer {
    gap: u64,
    ready_at: u64,
    seen: u64,
    in_flight: bool,
    failed: HashSet<u64>,
}

impl Pacer {
    #[must_use]
    pub fn new(gap_ms: u64) -> Self {
        Self {
            gap: gap_ms,
            ready_at: 0,
            seen: 0,
            in_flight: false,
            failed: HashSet::new(),
        }
    }

    pub fn next(&mut self, now: u64) -> Option<u64> {
        self.clock(now);
        if self.in_flight {
            return None;
        }
        self.in_flight = true;
        Some(self.ready_at.max(now))
    }

    pub fn done(&mut self, now: u64) {
        self.clock(now);
        self.in_flight = false;
        self.pause_until(now.saturating_add(self.gap));
    }

    pub fn failed(&mut self, id: u64) {
        self.failed.insert(id);
    }

    #[must_use]
    pub fn is_failed(&self, id: u64) -> bool {
        self.failed.contains(&id)
    }

    pub fn pause_until(&mut self, at: u64) {
        self.ready_at = self.ready_at.max(at);
    }

    const fn clock(&mut self, now: u64) {
        if now < self.seen {
            self.ready_at = self.ready_at.saturating_sub(self.seen - now);
        }
        self.seen = now;
    }
}

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to an hour of milliseconds first"
)]
pub fn retry_after_ms(seconds: Option<f64>) -> u64 {
    seconds
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        .map_or(UNNAMED_PAUSE_MS, |seconds| {
            (seconds.min(LONGEST_PAUSE_S) * 1_000.0).ceil() as u64
        })
        .max(SHORTEST_PAUSE_MS)
}
