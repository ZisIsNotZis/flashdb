//! Instance-local ready-batch policy. Observes serviced call sizes/gaps and
//! stage/group-end costs; it never waits for a future request to fill a group.
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GroupPolicy {
    #[default]
    Fixed16,
    /// Drain already-ready requests up to the shared group bounds.
    Ready,
    Adaptive,
}

#[derive(Clone, Debug, Serialize)]
pub struct GroupStats {
    pub policy: GroupPolicy,
    pub observed_calls: u64,
    pub observed_requests: u64,
    pub estimated_ready_mean: f64,
    pub observed_call_gap_ns: Option<u64>,
    pub observed_stage_ns: Option<u64>,
    /// Includes no-op transaction teardown; not an assertion of device fsync.
    pub observed_group_end_ns: Option<u64>,
    pub last_group_limit: Option<usize>,
    pub idle_resets: u64,
}
pub(crate) struct GroupController {
    stats: GroupStats,
    last_call: Option<Instant>,
    last_service_ns: u64,
    current_size: usize,
    prior_mean: f64,
}
fn ns(started: Instant) -> u64 {
    started.elapsed().as_nanos().min(u64::MAX as u128) as u64
}
fn update(old: Option<u64>, value: u64) -> Option<u64> {
    Some(old.map_or(value.max(1), |old| {
        old.saturating_sub(old / 8)
            .saturating_add(value.max(1) / 8)
            .max(1)
    }))
}
impl Default for GroupController {
    fn default() -> Self {
        Self {
            stats: GroupStats {
                policy: GroupPolicy::Fixed16,
                observed_calls: 0,
                observed_requests: 0,
                estimated_ready_mean: 1.0,
                observed_call_gap_ns: None,
                observed_stage_ns: None,
                observed_group_end_ns: None,
                last_group_limit: None,
                idle_resets: 0,
            },
            last_call: None,
            last_service_ns: 0,
            current_size: 1,
            prior_mean: 1.0,
        }
    }
}
impl GroupController {
    pub fn configure(&mut self, policy: GroupPolicy) {
        *self = Self::default();
        self.stats.policy = policy;
    }
    pub fn stats(&self) -> GroupStats {
        self.stats.clone()
    }
    pub fn timing(&self) -> Option<Instant> {
        (self.stats.policy == GroupPolicy::Adaptive).then(Instant::now)
    }
    pub fn begin(&mut self, size: usize) -> Option<Instant> {
        let started = self.timing()?;
        let gap = self.last_call.map(|previous| {
            started
                .duration_since(previous)
                .as_nanos()
                .min(u64::MAX as u128) as u64
        });
        self.observe_call(size, gap);
        self.last_call = Some(started);
        Some(started)
    }
    fn observe_call(&mut self, size: usize, gap: Option<u64>) {
        if let Some(gap) = gap {
            self.stats.observed_call_gap_ns = Some(gap);
            if self.last_service_ns > 0 && gap > self.last_service_ns.saturating_mul(8) {
                self.stats.estimated_ready_mean = 1.0;
                self.stats.idle_resets += 1;
            }
        }
        self.current_size = size.max(1);
        self.prior_mean = self.stats.estimated_ready_mean;
        self.stats.observed_calls = self.stats.observed_calls.saturating_add(1);
        self.stats.observed_requests = self.stats.observed_requests.saturating_add(size as u64);
    }
    pub fn finish(&mut self, started: Option<Instant>) {
        if let Some(started) = started {
            self.complete(ns(started));
        }
    }
    fn complete(&mut self, service_ns: u64) {
        self.last_service_ns = service_ns.max(1);
        self.stats.estimated_ready_mean =
            self.stats.estimated_ready_mean * 0.75 + self.current_size as f64 * 0.25;
    }
    pub fn stage(&mut self, started: Option<Instant>) {
        if let Some(started) = started {
            self.record_stage(ns(started));
        }
    }
    pub fn group_end(&mut self, started: Option<Instant>) {
        if let Some(started) = started {
            self.record_group_end(ns(started));
        }
    }
    fn record_stage(&mut self, value: u64) {
        self.stats.observed_stage_ns = update(self.stats.observed_stage_ns, value);
    }
    fn record_group_end(&mut self, value: u64) {
        self.stats.observed_group_end_ns = update(self.stats.observed_group_end_ns, value);
    }
    pub fn limit(&mut self, remaining: usize) -> usize {
        let cap = match (
            self.stats.policy,
            self.stats.observed_stage_ns,
            self.stats.observed_group_end_ns,
        ) {
            (GroupPolicy::Adaptive, Some(stage), Some(end)) => {
                // The geometric mean of current readiness and recent history
                // ramps toward bulk throughput without treating one burst as
                // a permanent mode. The latency horizon grows sublinearly.
                let effective = (self.current_size as f64 * self.prior_mean.max(1.0)).sqrt();
                let horizon = effective.sqrt();
                (((stage as f64 + end as f64) / stage.max(1) as f64) * horizon)
                    .round()
                    .clamp(1.0, 256.0) as usize
            }
            (GroupPolicy::Ready, _, _) => 256,
            _ => 16,
        }
        .min(remaining.max(1));
        if self.stats.policy == GroupPolicy::Adaptive {
            self.stats.last_group_limit = Some(cap);
        }
        cap
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_singleton_never_waits_and_unknown_cost_starts_with_the_fixed_control() {
        let mut controller = GroupController::default();
        controller.configure(GroupPolicy::Adaptive);
        let started = controller.begin(1);
        assert_eq!(controller.limit(1), 1);
        controller.finish(started);
        assert!(controller.stats().observed_stage_ns.is_none());
        let _started = controller.begin(128);
        assert_eq!(controller.limit(128), 16);
    }
    #[test]
    fn measured_io_and_cpu_costs_change_limits_and_repeated_bulk_calls_change_the_mode() {
        let mut io = GroupController::default();
        io.configure(GroupPolicy::Adaptive);
        io.record_stage(100);
        io.record_group_end(1000);
        io.observe_call(256, None);
        let first = io.limit(256);
        let mut cpu = GroupController::default();
        cpu.configure(GroupPolicy::Adaptive);
        cpu.record_stage(1000);
        cpu.record_group_end(100);
        cpu.observe_call(256, None);
        assert!(first > cpu.limit(256));
        for _ in 0..16 {
            // Deterministic timing-independent mode samples; no sleeps or
            // claims about wall-clock throughput in this decision test.
            io.complete(1000);
            io.observe_call(256, Some(1000));
        }
        assert!(io.limit(256) > first);
        io.complete(1000);
        io.observe_call(1, Some(100_000));
        assert_eq!(io.limit(1), 1);
        assert!(io.stats().idle_resets > 0);
    }
    #[test]
    fn ready_only_uses_the_remaining_count_and_shared_cap() {
        let mut controller = GroupController::default();
        controller.configure(GroupPolicy::Ready);
        for size in [1, 4, 17, 256, 1024] {
            assert!(controller.begin(size).is_none());
            assert_eq!(controller.limit(size), size.min(256));
        }
        assert_eq!(controller.stats().observed_calls, 0);
    }

    #[test]
    fn fixed_control_ignores_samples_and_the_adaptive_limit_remains_bounded() {
        let mut controller = GroupController::default();
        controller.record_stage(1);
        controller.record_group_end(u64::MAX);
        assert_eq!(controller.limit(1024), 16);
        controller.configure(GroupPolicy::Adaptive);
        controller.record_stage(1);
        controller.record_group_end(u64::MAX);
        controller.begin(1024);
        assert_eq!(controller.limit(1024), 256);
    }
}
