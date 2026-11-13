//! Conservative online rent/buy accounting. All time priors come from this
//! instance's observed work; predictions are advisory, never answer validity.
use crate::query::{Find, ReadWork};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DiskPolicy {
    #[default]
    Work,
    Cost,
}

fn ewma(old: u64, sample: u64) -> u64 {
    if old == 0 {
        sample.max(1)
    } else {
        old.saturating_sub(old / 8)
            .saturating_add(sample.max(1) / 8)
            .max(1)
    }
}
fn profile(find: &Find) -> u64 {
    let mut fields = find.select.clone();
    fields.sort();
    let encoded = serde_json::to_vec(&(fields, find.limit)).expect("scalar request profile");
    u64::from_be_bytes(Sha256::digest(encoded)[..8].try_into().unwrap())
}
fn host_key() -> u64 {
    static KEY: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *KEY.get_or_init(|| {
        let machine = std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_default();
        let text = format!(
            "{}:{}:{}:{}:{}",
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg!(debug_assertions),
            env!("CARGO_PKG_VERSION"),
            machine
        );
        u64::from_be_bytes(Sha256::digest(text.as_bytes())[..8].try_into().unwrap())
    })
}
#[derive(Default)]
pub(super) struct Model {
    pub commit_ns: u64,
    pub entry_ns: u64,
    pub samples: u64,
}
impl Model {
    pub fn commit(&mut self, ns: u64) {
        self.commit_ns = ewma(self.commit_ns, ns);
        self.samples = self.samples.saturating_add(1);
    }
    pub fn build(&mut self, rows: u64, ns: u64) {
        if rows > 0 {
            self.entry_ns = ewma(self.entry_ns, ns / rows);
        }
    }
    pub fn predict(&self, evidence: &Evidence) -> Option<u64> {
        if self.samples == 0 || evidence.source_rows < 64 {
            return None;
        }
        let rows = evidence.source_rows;
        let scan = evidence.scan_ns.max(1);
        let entry = if self.entry_ns == 0 {
            scan / rows
        } else {
            self.entry_ns
        };
        // Chunks may hit different row/byte limits, and a boundary chunk needs
        // an end-of-range confirmation. Use their additive bound, not a lower
        // bound that would repeatedly underfund variable-size builds.
        let steps = rows
            .div_ceil(128)
            .saturating_add(
                evidence
                    .source_bytes
                    .saturating_add(rows.saturating_mul(128))
                    .div_ceil(256 * 1024),
            )
            .saturating_add(1);
        Some(
            scan.saturating_add(entry.saturating_mul(rows))
                .saturating_add(self.commit_ns.saturating_mul(steps)),
        )
    }
}
#[derive(Default)]
pub(super) struct Evidence {
    pub source_rows: u64,
    pub source_bytes: u64,
    pub scan_ns: u64,
    pub rental_ns: u64,
    pub reads: u64,
    pub baseline_ns: u64,
    pub profile: u64,
    path: &'static str,
    potential: bool,
}
impl Evidence {
    pub fn observe(&mut self, find: &Find, work: &ReadWork) -> bool {
        if work.access_path == "scan" {
            self.source_rows = self.source_rows.max(work.rows_examined);
            self.source_bytes = self.source_bytes.max(work.decoded_bytes);
            self.scan_ns = if self.scan_ns == 0 {
                work.elapsed_ns.max(1)
            } else {
                self.scan_ns.min(work.elapsed_ns.max(1))
            };
        }
        let fingerprint = profile(find);
        let changed = self.path != work.access_path || self.profile != fingerprint;
        if changed {
            self.rental_ns = 0;
            self.reads = 0;
            self.baseline_ns = 0;
            self.path = work.access_path;
            self.profile = fingerprint;
        }
        self.reads = self.reads.saturating_add(1);
        self.baseline_ns = if self.baseline_ns == 0 {
            work.elapsed_ns.max(1)
        } else {
            self.baseline_ns.min(work.elapsed_ns.max(1))
        };
        self.potential = (work.rows_returned as u64).saturating_mul(4) < work.rows_examined
            || work.projected_bytes.saturating_mul(4) < work.decoded_bytes;
        if self.potential {
            // The smaller recent service observation suppresses foreign-load
            // outliers. Half the observed cost is a conservative initial rent.
            self.rental_ns = self
                .rental_ns
                .saturating_add(work.elapsed_ns.min(self.baseline_ns.saturating_mul(2)) / 2);
        }
        changed
    }
    pub fn potential(&self) -> bool {
        self.reads >= 3 && self.source_rows >= 64 && self.potential
    }
    pub fn eligible(&self, model: &Model) -> bool {
        self.potential()
            && model
                .predict(self)
                .is_some_and(|cost| self.rental_ns >= cost.saturating_mul(2))
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Investment {
    #[serde(default)]
    host: u64,
    pub predicted_ns: u64,
    pub credit_ns: u64,
    pub baseline_ns: u64,
    pub profile: u64,
    pub build_ns: u64,
    pub maintenance_ns: u64,
    pub estimated_savings_ns: u64,
    reads: u64,
    writes: u64,
    read_costs: [u64; 8],
    read_position: usize,
}
impl Investment {
    pub fn new(evidence: &Evidence, model: &Model) -> Self {
        let predicted = model
            .predict(evidence)
            .expect("eligible measured prediction");
        Self {
            host: host_key(),
            predicted_ns: predicted,
            credit_ns: evidence.rental_ns.min(predicted.saturating_mul(4)),
            baseline_ns: evidence.baseline_ns,
            profile: evidence.profile,
            build_ns: 0,
            maintenance_ns: 0,
            estimated_savings_ns: 0,
            reads: 0,
            writes: 0,
            read_costs: [0; 8],
            read_position: 0,
        }
    }
    pub fn compatible(&self) -> bool {
        self.host == host_key()
    }
    pub fn build(&mut self, ns: u64) {
        self.build_ns = self.build_ns.saturating_add(ns);
        self.credit_ns = self.credit_ns.saturating_sub(ns);
    }
    pub fn read(&mut self, find: &Find, work: &ReadWork, ready: bool) -> bool {
        if profile(find) != self.profile {
            return false;
        }
        if !ready {
            self.baseline_ns = self.baseline_ns.min(work.elapsed_ns.max(1));
            self.credit_ns = self
                .credit_ns
                .saturating_add(work.elapsed_ns.min(self.baseline_ns.saturating_mul(2)) / 2)
                .min(self.predicted_ns.saturating_mul(4));
            return false;
        }
        self.read_costs[self.read_position % 8] = work.elapsed_ns.max(1);
        self.read_position = (self.read_position % 8 + 1) % 8;
        self.reads = self.reads.saturating_add(1);
        if self.reads % 8 != 0 {
            return false;
        }
        let service = *self.read_costs.iter().min().unwrap();
        if service <= self.baseline_ns {
            let saved = self.baseline_ns.saturating_sub(service).saturating_mul(8);
            self.estimated_savings_ns = self.estimated_savings_ns.saturating_add(saved);
            self.credit_ns = self
                .credit_ns
                .saturating_add(saved)
                .min(self.predicted_ns.saturating_mul(4));
        } else {
            self.credit_ns = self
                .credit_ns
                .saturating_sub(service.saturating_sub(self.baseline_ns).saturating_mul(8));
        }
        self.credit_ns == 0
    }
    pub fn maintain(&mut self, ns: u64) -> bool {
        self.writes = self.writes.saturating_add(1);
        self.maintenance_ns = self.maintenance_ns.saturating_add(ns);
        self.credit_ns = self.credit_ns.saturating_sub(ns);
        self.writes >= 8 && self.credit_ns == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn find() -> Find {
        serde_json::from_value(json!({"entity":"E","select":["n"],"order_by":["n"],"limit":10}))
            .unwrap()
    }
    fn scan() -> ReadWork {
        ReadWork {
            access_path: "scan",
            rows_examined: 1024,
            rows_returned: 10,
            decoded_bytes: 1024 * 4096,
            projected_bytes: 100,
            elapsed_ns: 10_000_000,
            ..Default::default()
        }
    }
    #[test]
    fn admission_learns_the_current_commit_cost_and_does_not_treat_unknown_as_free() {
        let mut evidence = Evidence::default();
        let mut unknown = Model::default();
        for _ in 0..20 {
            evidence.observe(&find(), &scan());
        }
        assert!(!evidence.eligible(&unknown));
        unknown.commit(1_000_000);
        assert!(evidence.eligible(&unknown));
        let mut expensive = Model::default();
        expensive.commit(10_000_000);
        assert!(!evidence.eligible(&expensive));
        for _ in 0..128 {
            evidence.observe(&find(), &scan());
        }
        assert!(evidence.eligible(&expensive));
    }
    #[test]
    fn an_improved_existing_path_discards_stale_full_scan_rent_but_keeps_source_geometry() {
        let mut evidence = Evidence::default();
        let mut model = Model::default();
        model.commit(1_000_000);
        for _ in 0..20 {
            evidence.observe(&find(), &scan());
        }
        assert!(evidence.eligible(&model));
        let faster = ReadWork {
            access_path: "learned_secondary",
            rows_examined: 10,
            rows_returned: 10,
            decoded_bytes: 40960,
            projected_bytes: 100,
            elapsed_ns: 50_000,
            ..Default::default()
        };
        evidence.observe(&find(), &faster);
        assert_eq!(evidence.source_rows, 1024);
        assert!(!evidence.eligible(&model));
    }
    #[test]
    fn unused_write_heavy_or_measured_slower_representations_exhaust_their_bounded_credit() {
        let mut evidence = Evidence::default();
        let mut model = Model::default();
        model.commit(1_000_000);
        for _ in 0..20 {
            evidence.observe(&find(), &scan());
        }
        let mut investment = Investment::new(&evidence, &model);
        investment.build(20_000_000);
        let mut retired = false;
        for _ in 0..100 {
            if investment.maintain(2_000_000) {
                retired = true;
                break;
            }
        }
        assert!(retired);
        let mut investment = Investment::new(&evidence, &model);
        let slower = ReadWork {
            access_path: "learned_covering",
            elapsed_ns: 50_000_000,
            ..Default::default()
        };
        assert!((0..64).any(|_| investment.read(&find(), &slower, true)));
    }
}
