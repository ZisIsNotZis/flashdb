//! Conservative online rent/buy accounting. All time priors come from this
//! instance's observed work; predictions are advisory, never answer validity.
use crate::query::{Find, ReadWork};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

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
/// #938: which admission policy the cost arm runs. The failure explanations
/// #891 left open become three independently readable arms instead of one
/// guessed explanation. Selected by `FLASHDB_COST_ARM`.
///
/// #978: absent or unrecognised now means `optimistic` -- rent was demoted
/// from a gate to a signal. #954 measured why: `base` admits the same layouts
/// `work` does, only 135-194 reads later, and pays 2.99x/3.43x the per-read
/// cost for the wait. A gate that changes no decision is pure overhead.
/// `base` stays explicitly selectable so #891/#938 keep their reference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CostArm {
    /// #891 as merged: 3 reads AND rent >= 2x the predicted build. No longer
    /// the default; select it with `FLASHDB_COST_ARM=base`.
    Base,
    /// Buy as soon as it can be priced: 1 read AND rent >= 0.5x.
    Early,
    /// Keep the per-account threshold, but let the profiles of one pattern
    /// fund one purchase together. They share a `DiskPattern` and the same
    /// layout serves them, so splitting their rent is bookkeeping rather than
    /// a real difference in what a build costs.
    Pooled,
    /// Never build. Measures what the bookkeeping itself costs, and what the
    /// rent path saves when it buys nothing.
    Rent,
    /// Allow the RAM index to answer before funding a durable alternative.
    Deferred,
    /// #954: buy as soon as the shape is known to repeat, and settle the bill
    /// afterwards. Rent no longer gates the purchase; the build cost is still
    /// charged against the same bounded credit, so it stays an eviction edge
    /// and a reportable amortised reading rather than a precondition.
    ///
    /// Two reads, not one: one read cannot distinguish a repeated shape from a
    /// shape that will never come back, and buying those is the failure mode
    /// the negative control is there to catch.
    #[default]
    Optimistic,
}
pub fn cost_arm() -> CostArm {
    static ARM: std::sync::OnceLock<CostArm> = std::sync::OnceLock::new();
    *ARM.get_or_init(|| match std::env::var("FLASHDB_COST_ARM").as_deref() {
        Ok("deferred") => CostArm::Deferred,
        Ok("early") => CostArm::Early,
        Ok("pooled") => CostArm::Pooled,
        Ok("rent") => CostArm::Rent,
        Ok("optimistic") => CostArm::Optimistic,
        Ok("base") => CostArm::Base,
        _ => CostArm::default(),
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
/// Rent accumulated for one request shape. A shape is `(access_path, profile)`,
/// where `profile` hashes the sorted selection and the limit.
#[derive(Clone, Copy, Default)]
struct Account {
    profile: u64,
    rental_ns: u64,
    reads: u64,
    baseline_ns: u64,
    potential: bool,
}
// One observation covers every request shape that shares a `DiskPattern`; a
// real workload repeats a handful of projections, so this bounds the
// bookkeeping without evicting anything a loop would come back to.
const MAX_ACCOUNTS: usize = 8;
// #954: the smallest repetition count that is not also a single sighting.
const OPTIMISTIC_READS: u64 = 2;
#[derive(Default)]
pub(super) struct Evidence {
    pub source_rows: u64,
    pub source_bytes: u64,
    pub scan_ns: u64,
    // Rent belongs to the shape that paid it. Two projections of one pattern
    // are two separate purchases: a wide read is not made cheap by a narrow
    // one, and pooling them would let either half-fund a layout it never used.
    accounts: BTreeMap<(&'static str, u64), Account>,
    path: &'static str,
    // #978: rent was a gate, so it only had to exist until the moment it
    // opened one. As a reported signal it has to survive the decision: the
    // accounts are cleared when the access path changes and the observation is
    // dropped when its layout is admitted, either of which would otherwise
    // report a shape's rent as zero exactly when the number first matters.
    rent_total: u64,
}
impl Evidence {
    // RAM observes three scans, builds on the next, then can answer the fifth.
    // If it does, require fresh rent on that path before buying a disk layout.
    fn advance_after(&self, arm: CostArm) -> Option<u64> {
        match arm {
            CostArm::Optimistic => Some(OPTIMISTIC_READS),
            CostArm::Deferred if self.path == "scan" => Some(5),
            _ => None,
        }
    }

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
        // A different access path is a different purchase: rent paid for full
        // scans is not still owed once some layout already answers. A different
        // projection or limit is not -- the same pattern was read through the
        // same path, so that shape resumes its own account instead of losing it.
        let changed = self.path != work.access_path;
        if changed {
            self.accounts.clear();
            self.path = work.access_path;
        }
        let fingerprint = profile(find);
        let key = (work.access_path, fingerprint);
        if !self.accounts.contains_key(&key) && self.accounts.len() >= MAX_ACCOUNTS {
            // Keep the widest tenants: the shape that has already paid the most
            // rent is the one worth admitting, so it is never the eviction
            // victim while a cheaper account is present.
            let victim = self
                .accounts
                .iter()
                .min_by(|a, b| a.1.rental_ns.cmp(&b.1.rental_ns).then(a.0.cmp(b.0)))
                .map(|(key, _)| *key)
                .expect("a full account table has a smallest entry");
            self.accounts.remove(&victim);
        }
        let account = self.accounts.entry(key).or_default();
        account.profile = fingerprint;
        account.reads = account.reads.saturating_add(1);
        account.baseline_ns = if account.baseline_ns == 0 {
            work.elapsed_ns.max(1)
        } else {
            account.baseline_ns.min(work.elapsed_ns.max(1))
        };
        account.potential = (work.rows_returned as u64).saturating_mul(4) < work.rows_examined
            || work.projected_bytes.saturating_mul(4) < work.decoded_bytes;
        if account.potential {
            // The smaller recent service observation suppresses foreign-load
            // outliers. Half the observed cost is a conservative initial rent.
            let rent = work.elapsed_ns.min(account.baseline_ns.saturating_mul(2)) / 2;
            account.rental_ns = account.rental_ns.saturating_add(rent);
            self.rent_total = self.rent_total.saturating_add(rent);
        }
        changed
    }
    fn source_known(&self) -> bool {
        self.source_rows >= 64
    }
    /// #978: rent is a signal now, so it has to be readable rather than only
    /// accumulated. It is what `base` would compare against 2x the predicted
    /// build, so reporting it is what makes the demotion checkable. Lifetime
    /// cumulative: a shape's rent is still its rent after the layout it paid
    /// for exists.
    pub fn rent_ns(&self) -> u64 {
        self.rent_total
    }
    fn paying(&self, model: &Model) -> Option<(u64, &Account)> {
        self.paying_under(model, cost_arm())
    }
    /// The gate with the arm supplied by the caller. Tests drive this directly:
    /// the arm comes from a process-wide env var, so a test that set it would
    /// decide other tests' behaviour, and an arm that only works when the env
    /// var happens to be set is not evidence of anything.
    fn paying_under(&self, model: &Model, arm: CostArm) -> Option<(u64, &Account)> {
        if !self.source_known() {
            return None;
        }
        let cost = model.predict(self)?;
        if let Some(min_reads) = self.advance_after(arm) {
            // #954: repetition is the proof. The rent is still accumulated and
            // reported; it is simply no longer consulted, so the 355-782 ms
            // #938 measured as the price of *proving* worth cannot be paid
            // before the first layout exists. `potential` stays: it is a shape
            // property (the projection discards most of what the scan reads),
            // not a rent threshold -- dropping it would let a read that
            // examines everything buy a layout that saves nothing, which is a
            // different defect from the one this arm tests.
            return self
                .accounts
                .values()
                .filter(|account| account.reads >= min_reads && account.potential)
                .map(|account| (account.rental_ns, account, account.reads))
                .max_by_key(|(_, account, reads)| (*reads, account.profile))
                .map(|(rental_ns, account, _)| (rental_ns, account));
        }
        if arm == CostArm::Rent {
            // Never buy: the rent and probe accounting still runs, so this arm
            // prices the bookkeeping and the pure-rent path on their own.
            return None;
        }
        // #891's gate, and the two ways it could be wrong.
        let (min_reads, need) = match arm {
            CostArm::Early => (1u64, cost / 2),
            _ => (3u64, cost.saturating_mul(2)),
        };
        // Accounts are cleared whenever the access path changes, so every
        // surviving account was paid through the current path. Pooling them is
        // therefore pooling two projections of one pattern, which one layout
        // does serve -- unlike pooling across paths, which would charge one
        // purchase to rent that a different access path already answered.
        if arm == CostArm::Pooled {
            let pooled: u64 = self
                .accounts
                .values()
                .filter(|account| account.reads >= min_reads && account.potential)
                .map(|account| account.rental_ns)
                .sum();
            if pooled < need {
                return None;
            }
        }
        self.accounts
            .values()
            .filter(|account| account.reads >= min_reads && account.potential)
            .map(|account| (account.rental_ns, account))
            .filter(|(rental, _)| arm == CostArm::Pooled || *rental >= need)
            .max_by_key(|(rental, account)| (*rental, account.profile))
    }
    pub fn potential(&self) -> bool {
        self.potential_under(cost_arm())
    }
    pub fn potential_under(&self, arm: CostArm) -> bool {
        // A source of a few dozen rows cannot fund a build however many times
        // it is read, and a point read that examines one row must not run the
        // commit-cost probe. This guard is about the source, so it sits outside
        // the per-shape accounts.
        let floor = self.advance_after(arm).unwrap_or(3);
        self.source_known()
            && self
                .accounts
                .values()
                .any(|account| account.reads >= floor && account.potential)
    }
    pub fn eligible(&self, model: &Model) -> bool {
        self.paying(model).is_some()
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
        Self::new_under(evidence, model, cost_arm())
    }
    pub fn new_under(evidence: &Evidence, model: &Model, arm: CostArm) -> Self {
        let predicted = model
            .predict(evidence)
            .expect("eligible measured prediction");
        // The investment is bought by the shape that paid for it: its rent
        // funds the credit, and its baseline and profile are what the layout
        // is later amortised against.
        let (rental_ns, account) = evidence
            .paying_under(model, arm)
            .expect("eligible evidence has a paying shape");
        // #954: under `optimistic` the bill is settled after the build. The
        // bound is unchanged (still at most 4x the measurement this instance
        // already made of its own build), but the opening balance is that bound
        // rather than the rent collected so far. Two reads of rent cannot cover
        // a build, so funding from rent reproduced #938's `early` loop exactly:
        // admit, spend the credit on the build, retire at credit 0, admit again.
        let fronted = evidence.advance_after(arm).is_some();
        let opening = if fronted {
            predicted.saturating_mul(4)
        } else {
            rental_ns.min(predicted.saturating_mul(4))
        };
        Self {
            host: host_key(),
            predicted_ns: predicted,
            credit_ns: opening,
            baseline_ns: account.baseline_ns,
            profile: account.profile,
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
    fn narrow() -> Find {
        serde_json::from_value(json!({"entity":"E","select":["n"],"order_by":["n"],"limit":8}))
            .unwrap()
    }
    fn wide() -> Find {
        serde_json::from_value(json!({"entity":"E","select":["n"],"order_by":["n"],"limit":24}))
            .unwrap()
    }
    /// Two projections of one pattern share a `DiskPattern` but are separate
    /// purchases. Alternating them must not zero the account, must not pool
    /// their rent, and must not leave `reads` stuck at 1.
    #[test]
    fn alternating_projections_keep_separate_accounts_instead_of_resetting() {
        let mut evidence = Evidence::default();
        let mut model = Model::default();
        model.commit(1_000_000);
        // The first read only establishes the access path, which is itself a
        // change; every read after that must leave both accounts alone.
        assert!(evidence.observe(&narrow(), &scan()));
        for _ in 0..40 {
            // A reset would make this return true on every single read.
            assert!(!evidence.observe(&narrow(), &scan()));
            assert!(!evidence.observe(&wide(), &scan()));
        }
        // `reads` is counted per account, so the potential gate can be reached
        // even though the two shapes alternate. Before the fix it never was.
        assert!(evidence.potential_under(CostArm::Base));
        assert!(evidence.paying_under(&model, CostArm::Base).is_some());

        // Rent is not pooled: what one shape paid cannot fund the other. A wide
        // read costs the same here, so both qualify on their own rent; halving
        // one shape's reads must drop only that shape.
        let mut one_sided = Evidence::default();
        for _ in 0..40 {
            one_sided.observe(&narrow(), &scan());
        }
        for _ in 0..4 {
            one_sided.observe(&wide(), &scan());
        }
        let model_expensive = {
            let mut m = Model::default();
            m.commit(8_000_000);
            m
        };
        assert!(
            one_sided
                .paying_under(&model_expensive, CostArm::Base)
                .is_none(),
            "four reads of one shape must not be carried by another shape's rent"
        );

        // Changing the access path does discard the accounts: rent paid for full
        // scans is not still owed once a cheaper path answers.
        let mut moved = Evidence::default();
        for _ in 0..40 {
            moved.observe(&narrow(), &scan());
        }
        assert!(moved.potential_under(CostArm::Base));
        let cheap = ReadWork {
            access_path: "learned_secondary",
            rows_examined: 8,
            rows_returned: 8,
            decoded_bytes: 1024,
            projected_bytes: 100,
            elapsed_ns: 5_000,
            ..Default::default()
        };
        assert!(moved.observe(&narrow(), &cheap));
        assert!(!moved.potential_under(CostArm::Base));
    }
    #[test]
    fn admission_learns_the_current_commit_cost_and_does_not_treat_unknown_as_free() {
        let mut evidence = Evidence::default();
        let mut unknown = Model::default();
        for _ in 0..20 {
            evidence.observe(&find(), &scan());
        }
        assert!(evidence.paying_under(&unknown, CostArm::Base).is_none());
        unknown.commit(1_000_000);
        assert!(evidence.paying_under(&unknown, CostArm::Base).is_some());
        let mut expensive = Model::default();
        expensive.commit(10_000_000);
        assert!(evidence.paying_under(&expensive, CostArm::Base).is_none());
        for _ in 0..128 {
            evidence.observe(&find(), &scan());
        }
        assert!(evidence.paying_under(&expensive, CostArm::Base).is_some());
    }
    #[test]
    fn an_improved_existing_path_discards_stale_full_scan_rent_but_keeps_source_geometry() {
        let mut evidence = Evidence::default();
        let mut model = Model::default();
        model.commit(1_000_000);
        for _ in 0..20 {
            evidence.observe(&find(), &scan());
        }
        assert!(evidence.paying_under(&model, CostArm::Base).is_some());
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
        assert!(evidence.paying_under(&model, CostArm::Base).is_none());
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
    #[test]
    fn deferred_waits_for_ram_then_prices_the_actual_path() {
        let mut model = Model::default();
        model.commit(1_000_000);
        let mut evidence = Evidence::default();
        let arm = CostArm::Deferred;
        for _ in 0..4 {
            evidence.observe(&find(), &scan());
            assert!(!evidence.potential_under(arm));
            assert!(evidence.paying_under(&model, arm).is_none());
        }
        evidence.observe(&find(), &scan());
        assert!(evidence.potential_under(arm));
        assert!(evidence.paying_under(&model, arm).is_some());
        let ram = ReadWork {
            access_path: "learned_secondary",
            elapsed_ns: 50_000,
            ..scan()
        };
        for _ in 0..5 {
            evidence.observe(&find(), &ram);
        }
        assert!(evidence.paying_under(&model, arm).is_none());
        for _ in 0..10_000 {
            evidence.observe(&find(), &ram);
        }
        assert!(evidence.paying_under(&model, arm).is_some());
    }

    /// #954: repetition replaces rent as the proof of worth. The two edges that
    /// must both hold are "one sighting never buys" (or the arm is just
    /// build-everything) and "the second read does" (or it is #891 again).
    #[test]
    fn optimistic_admits_on_the_second_sighting_and_never_on_the_first() {
        let mut model = Model::default();
        model.commit(1_000_000);
        let mut evidence = Evidence::default();
        evidence.observe(&find(), &scan());
        assert!(
            evidence.paying_under(&model, CostArm::Optimistic).is_none(),
            "one sighting cannot tell a repeated shape from a one-off"
        );
        assert!(!evidence.potential_under(CostArm::Optimistic));
        evidence.observe(&find(), &scan());
        assert!(
            evidence.paying_under(&model, CostArm::Optimistic).is_some(),
            "two sightings are enough under optimistic"
        );
        // The same two reads must not be enough under `base`: that is the whole
        // difference the arm is measuring, and if this ever passes the arm is
        // not isolating anything.
        assert!(evidence.paying_under(&model, CostArm::Base).is_none());
        assert!(evidence.paying_under(&model, CostArm::Early).is_none());
    }
    /// #954: the credit must be fronted, not funded by rent. Two reads of rent
    /// are ~10 ms against a ~46 ms predicted build, so a rent-funded opening
    /// balance retires the layout the moment it finishes building -- #938's
    /// `early` loop. The bound stays 4x the price this instance measured.
    #[test]
    fn optimistic_fronts_the_credit_so_the_build_is_settled_afterwards() {
        let mut model = Model::default();
        model.commit(1_000_000);
        let mut evidence = Evidence::default();
        for _ in 0..2 {
            evidence.observe(&find(), &scan());
        }
        let under = Investment::new_under(&evidence, &model, CostArm::Optimistic);
        assert_eq!(under.credit_ns, under.predicted_ns.saturating_mul(4));
        let mut under = under;
        // A build below the fronted bound leaves credit, so the layout keeps
        // serving and its amortised cost is a reading rather than an eviction.
        under.build(under.predicted_ns);
        assert!(!under.read(&find(), &scan(), true));
        // `base` on the same evidence cannot even be constructed: two reads of
        // rent do not clear its gate, which is what #938 measured as the wait.
        assert!(evidence.paying_under(&model, CostArm::Base).is_none());
    }
    /// #978: the demotion itself. Unset `FLASHDB_COST_ARM` must now mean
    /// `optimistic`, and the evidence that `base` refuses must be admitted
    /// under the default -- otherwise "demoted" would be a comment, not a
    /// behaviour. `base` is asserted alongside so the reference stays live.
    #[test]
    fn the_default_arm_settles_rent_afterwards_instead_of_gating_on_it() {
        assert_eq!(CostArm::default(), CostArm::Optimistic);
        let mut model = Model::default();
        model.commit(1_000_000);
        let mut evidence = Evidence::default();
        for _ in 0..2 {
            evidence.observe(&find(), &scan());
        }
        // Rent is far below 2x the predicted build (two reads of a 10 ms scan),
        // which is exactly the state `base` waits out for 135-194 reads.
        let cost = model.predict(&evidence).expect("prediction");
        assert!(evidence.rent_ns() < cost.saturating_mul(2));
        assert!(
            evidence.paying(&model).is_some(),
            "the default arm still gates on rent"
        );
        assert!(
            evidence.paying_under(&model, CostArm::Base).is_none(),
            "base must keep refusing this evidence or the arms are not distinct"
        );
        // Two reads are only enough because they repeat one shape: a single
        // sighting must still buy nothing under the default.
        let mut once = Evidence::default();
        once.observe(&find(), &scan());
        assert!(once.paying(&model).is_none());
    }
}
