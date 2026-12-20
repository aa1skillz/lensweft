//! Round 3, R3-5: bounded pinned capacity plus dependency-aware bypass.
//!
//! Two questions the R2-D lane left open:
//! * lookahead exhaustion: what happens when more than the bypass window of spooled
//!   batches, all blocked behind an older batch of their own target, sit in front of a
//!   runnable batch on another target;
//! * per-target ordering: under random admission, pinning, finishing and maintenance,
//!   is every target's work activated in exactly its admission order.
//!
//! Lab only. The lookahead bound is selected with `F4D_BYPASS_WINDOW`; tests that set
//! it run serially (`--test-threads=1`, as the whole suite does).

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Instant;

struct Lab {
    _tmp: tempfile::TempDir,
    targets: Vec<(PathBuf, String)>,
    db: Connection,
    c: DCoordinator,
}

fn lab(cap: i64, targets: usize, policy: CapacityPolicy) -> Lab {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let targets = (0..targets)
        .map(|i| {
            let p = root.join(format!("target{i}.sqlite"));
            let id = make_target(&p);
            (p, id)
        })
        .collect();
    let dir = root.join("queue");
    create(&dir, "lab", cap).unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).unwrap();
    c.set_capacity_policy(&mut db, policy).unwrap();
    Lab {
        _tmp: tmp,
        targets,
        db,
        c,
    }
}

impl Lab {
    fn admit(&mut self, q: &str, t: usize, n: usize) -> (BatchOutcome, bool) {
        let (path, id) = self.targets[t].clone();
        let b = OwnedBatch::new(q, &id, q, rows(&format!("{q}-"), n, "1.00"));
        b.with(|b| self.c.admit_batch_detail(&mut self.db, &path, b))
            .unwrap()
    }
    fn finish_all(&mut self, q: &str, t: usize) -> usize {
        let path = self.targets[t].0.clone();
        let mut n = 0;
        while let Some(claim) = self.c.claim_next(&mut self.db, q, "w", 600_000).unwrap() {
            self.c
                .prepare_employee_save(&mut self.db, &claim.lease, &path)
                .unwrap()
                .dispatch(&self.c, &mut self.db, &path)
                .unwrap();
            assert!(matches!(
                self.c
                    .verify_employee_save(&mut self.db, &claim.lease, &path)
                    .unwrap(),
                SaveOutcome::Verified { .. }
            ));
            n += 1;
        }
        n
    }
    fn pin(&mut self, q: &str) -> bool {
        match self.c.claim_next(&mut self.db, q, "w", 600_000).unwrap() {
            Some(claim) => {
                self.c.report_uncertain(&mut self.db, &claim.lease).unwrap();
                true
            }
            None => false,
        }
    }
    fn state(&self, q: &str) -> String {
        self.db
            .query_row(
                &karch::kq(&self.db, "SELECT state FROM d_batch_key WHERE queue_id=?1").unwrap(),
                [q],
                |r| r.get(0),
            )
            .unwrap()
    }
    /// `maintain`, but returning the promotion order.
    fn maintain_ordered(&mut self) -> Vec<String> {
        while self
            .c
            .rotate(&mut self.db, 1000, Fault::None)
            .unwrap()
            .is_some()
        {}
        let mut v = Vec::new();
        while let Some(q) = self.c.promote(&mut self.db).unwrap() {
            v.push(q);
        }
        v
    }
}

fn with_window<R>(w: &str, f: impl FnOnce() -> R) -> R {
    std::env::set_var("F4D_BYPASS_WINDOW", w);
    let r = f();
    std::env::remove_var("F4D_BYPASS_WINDOW");
    r
}

const BYPASS: CapacityPolicy = CapacityPolicy {
    pinned_cap: 0,
    max_bypass: 1_000_000,
    quarantine_cap: 0,
};

/// cap 4. A (target 0, 2 items) pinned: 2 slots left. Spool: H (target 1, 3 items, does
/// not fit), then `blocked` one-item batches on target 1 (each waits for H), then Z
/// (target 2, 1 item), which fits and has no older batch of its own target.
fn exhaustion_fixture(blocked: usize) -> Lab {
    let mut l = lab(4, 3, BYPASS);
    assert!(!l.admit("A", 0, 2).1);
    assert!(l.pin("A"));
    assert!(l.admit("H", 1, 3).1, "H spools: 2 + 3 > 4");
    for i in 0..blocked {
        assert!(
            l.admit(&format!("B{i:04}"), 1, 1).1,
            "FIFO: spools behind H"
        );
    }
    assert!(l.admit("Z", 2, 1).1, "Z spools behind the blocked prefix");
    l
}

#[test]
fn lookahead_exhaustion_at_the_r2_window_boundary() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    // R2 window 256 rows including the head: Z is row blocked + 2.
    for (blocked, z_found) in [(254usize, true), (255, false), (256, false)] {
        let mut l = exhaustion_fixture(blocked);
        let choice = with_window("256", || choose_promotion(&l.db).unwrap());
        if z_found {
            assert!(
                matches!(&choice, Choice::Bypass { chosen, counted: true, .. } if chosen.queue_id == "Z"),
                "blocked {blocked}: {choice:?}"
            );
            let order = with_window("256", || l.maintain_ordered());
            assert_eq!(order, vec!["Z".to_string()], "blocked {blocked}");
        } else {
            assert_eq!(
                choice,
                Choice::Wait {
                    reserved_for_head: false,
                    lookahead_exhausted: true,
                },
                "blocked {blocked}: the stall is reported, not silent"
            );
            let order = with_window("256", || l.maintain_ordered());
            assert!(
                order.is_empty(),
                "blocked {blocked}: Z starves at window 256"
            );
            assert_eq!(l.state("Z"), "spooled");
            // The same store, unbounded lookahead: Z is found and nothing else moves.
            let order = with_window("unbounded", || l.maintain_ordered());
            assert_eq!(order, vec!["Z".to_string()], "blocked {blocked}");
        }
        // Per-target order: no blocked batch overtook H.
        assert_eq!(l.state("H"), "spooled");
        assert_eq!(l.state("B0000"), "spooled");
    }
}

#[test]
fn an_exhausted_scan_with_nothing_runnable_is_not_reported_as_exhausted() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    // After Z is promoted, every remaining spooled batch is blocked behind H: an
    // unbounded scan proves nothing is runnable, a bounded one can only say it stopped.
    let mut l = exhaustion_fixture(300);
    let order = with_window("unbounded", || l.maintain_ordered());
    assert_eq!(order, vec!["Z".to_string()]);
    let choice = with_window("unbounded", || choose_promotion(&l.db).unwrap());
    assert_eq!(
        choice,
        Choice::Wait {
            reserved_for_head: false,
            lookahead_exhausted: false,
        }
    );
    let choice = with_window("256", || choose_promotion(&l.db).unwrap());
    assert_eq!(
        choice,
        Choice::Wait {
            reserved_for_head: false,
            lookahead_exhausted: true,
        },
        "a bounded scan cannot tell 'nothing runnable' from 'not looked'"
    );
}

/// Cost of one promotion decision behind a long blocked prefix (the decision runs
/// inside the promotion writer transaction). Prints a CSV row per size when
/// `F4D_R35_OUT` names a file. Not a gate: a measurement.
#[test]
fn lookahead_scan_cost_grows_linearly_with_the_blocked_prefix() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let sizes: Vec<usize> = std::env::var("F4D_R35_SIZES")
        .ok()
        .map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect())
        .unwrap_or_else(|| vec![300, 2000]);
    let mut out = String::new();
    for &blocked in &sizes {
        let l = exhaustion_fixture(blocked);
        let mut us = Vec::new();
        for _ in 0..7 {
            let t = Instant::now();
            let c = with_window("unbounded", || choose_promotion(&l.db).unwrap());
            us.push(t.elapsed().as_micros());
            assert!(matches!(&c, Choice::Bypass { chosen, .. } if chosen.queue_id == "Z"));
        }
        us.sort();
        out.push_str(&format!(
            "{blocked},{},{},{}\n",
            us[0],
            us[us.len() / 2],
            us[us.len() - 1]
        ));
    }
    eprint!("blocked,min_us,med_us,max_us\n{out}");
    if let Ok(p) = std::env::var("F4D_R35_OUT") {
        std::fs::write(p, format!("blocked,min_us,med_us,max_us\n{out}")).unwrap();
    }
}

/// Random admission, pinning, finishing and maintenance under bounded pinned capacity
/// plus bypass. Every target's batches must become active in exactly their admission
/// order, occupancy must stay within the cap, and no spooled batch may be promoted
/// while an older spooled batch of its target waits.
#[test]
fn per_target_activation_order_is_admission_order_under_bypass() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let seeds: u64 = std::env::var("F4D_R35_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(12);
    let mut promotions = 0usize;
    let mut bypasses = 0usize;
    for seed in 1..=seeds {
        let policy = CapacityPolicy {
            pinned_cap: 3,
            max_bypass: 3,
            quarantine_cap: 0,
        };
        let mut l = lab(8, 5, policy);
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ seed);
        let mut admitted: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let mut activated: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        let mut target_of: BTreeMap<String, usize> = BTreeMap::new();
        let mut active: BTreeSet<String> = BTreeSet::new();
        let mut pinned: BTreeSet<String> = BTreeSet::new();
        let mut next = 0usize;
        let window = if seed % 2 == 0 { "unbounded" } else { "4" };
        for _step in 0..140 {
            match rng.below(10) {
                0..=4 => {
                    let t = rng.below(5) as usize;
                    let n = 1 + rng.below(4) as usize;
                    let q = format!("q{seed}-{next:03}");
                    next += 1;
                    let (o, spooled) = l.admit(&q, t, n);
                    // A held outcome (target blocked by unresolved work) admits nothing.
                    if let BatchOutcome::Admitted(_) = o {
                        admitted.entry(t).or_default().push(q.clone());
                        target_of.insert(q.clone(), t);
                        if !spooled {
                            activated.entry(t).or_default().push(q.clone());
                            active.insert(q);
                        }
                    }
                }
                5..=7 => {
                    let cands: Vec<String> = active.difference(&pinned).cloned().collect();
                    if !cands.is_empty() {
                        let q = cands[rng.below(cands.len() as u64) as usize].clone();
                        let t = target_of[&q];
                        l.finish_all(&q, t);
                        active.remove(&q);
                    }
                }
                8 => {
                    let cands: Vec<String> = active.difference(&pinned).cloned().collect();
                    if pinned.len() < 3 && !cands.is_empty() {
                        let q = cands[rng.below(cands.len() as u64) as usize].clone();
                        if l.pin(&q) {
                            pinned.insert(q);
                        }
                    }
                }
                _ => {}
            }
            let before = with_window(window, || choose_promotion(&l.db).unwrap());
            let order = with_window(window, || l.maintain_ordered());
            if matches!(before, Choice::Bypass { .. }) && !order.is_empty() {
                bypasses += 1;
            }
            for q in order {
                let t = target_of[&q];
                // No older spooled batch of the same target may still be waiting.
                let waiting_older = admitted[&t]
                    .iter()
                    .take_while(|x| **x != q)
                    .any(|x| l.state(x) == "spooled");
                assert!(!waiting_older, "seed {seed}: {q} overtook its own target");
                activated.entry(t).or_default().push(q.clone());
                active.insert(q);
                promotions += 1;
            }
            let occ = occupancy(&l.db).unwrap();
            assert!(occ.counted <= occ.cap, "seed {seed}: {occ:?}");
        }
        for (t, acts) in &activated {
            let adm = &admitted[t];
            assert_eq!(
                acts.as_slice(),
                &adm[..acts.len()],
                "seed {seed} target {t}: activation order differs from admission order"
            );
        }
    }
    eprintln!("seeds {seeds}: promotions {promotions}, bypass promotions {bypasses}");
    assert!(bypasses > 0, "the workload must exercise bypass");
}

#[test]
fn the_round_3_default_lookahead_is_4096_rows() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    std::env::remove_var("F4D_BYPASS_WINDOW");
    assert_eq!(bypass_window(), Some(BYPASS_WINDOW_R3));
    assert_eq!(BYPASS_WINDOW_R3, 4096);
    assert_eq!(with_window("256", bypass_window), Some(256));
    assert_eq!(with_window("unbounded", bypass_window), None);
}
