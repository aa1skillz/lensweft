//! Round 2, lane R2-D (D-P1-1): pinned active capacity.
//!
//! v1 reproduces the stall: a batch that needs an operator holds active slots and the
//! FIFO spool head never fits. Three proposals are compared on the same fixture:
//! bounded pinned capacity, dependency-aware fairness (bounded bypass) and explicit
//! capacity quarantine. None of them may resolve, replay or terminalise work, change
//! identities, leases or target blocking, or let the active store grow without bound.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::path::PathBuf;

struct Lab {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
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
        dir,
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
    fn ids(&mut self, q: &str, t: usize, n: usize) -> Vec<i64> {
        match self.admit(q, t, n).0 {
            BatchOutcome::Admitted(a) | BatchOutcome::Redelivery(a) => {
                a.iter().map(|x| x.item_id).collect()
            }
            other => panic!("{q}: {other:?}"),
        }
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
    /// Claim one item and report it uncertain: it now needs an operator (pinned).
    fn pin(&mut self, q: &str) -> Lease {
        let claim = self
            .c
            .claim_next(&mut self.db, q, "w", 600_000)
            .unwrap()
            .expect("claimable");
        self.c.report_uncertain(&mut self.db, &claim.lease).unwrap();
        claim.lease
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
    fn maintain(&mut self) -> (usize, usize) {
        self.c.maintain(&mut self.db, 1000).unwrap()
    }
    /// Everything about the pinned batch A's work that a policy must never change:
    /// its items, attempts and resolutions (finished batches rotate away, so they are
    /// not part of the comparison).
    fn work_fingerprint(&self) -> Vec<(i64, i64, String, Option<String>)> {
        let mut s = self
            .db
            .prepare(
                "SELECT a.item_id, a.generation, a.state, r.decision FROM employee_work_attempt_v1 a
                 JOIN employee_work_item_v1 i ON i.id=a.item_id AND i.queue_id='A'
                 LEFT JOIN employee_resolution_v2 r USING(item_id, generation) ORDER BY 1, 2",
            )
            .unwrap();
        let v = s
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        v
    }
}

const V1: CapacityPolicy = CapacityPolicy {
    pinned_cap: 0,
    max_bypass: 0,
    quarantine_cap: 0,
};

/// Fixture: cap 4. A (target 0, 2 items) pinned; B (target 1, 2 items) finished and
/// rotated; spool: C (target 2, 3 items), D (target 1, 1 item).
fn pinned_fixture(policy: CapacityPolicy) -> (Lab, Lease) {
    let mut l = lab(4, 3, policy);
    assert!(!l.admit("A", 0, 2).1);
    assert!(!l.admit("B", 1, 2).1);
    let lease = l.pin("A");
    assert_eq!(l.finish_all("B", 1), 2);
    assert!(l.admit("C", 2, 3).1, "C spools: 4 active + 3 > 4");
    assert!(l.admit("D", 1, 1).1, "D spools behind C");
    (l, lease)
}

#[test]
fn v1_fifo_stalls_behind_a_pinned_batch() {
    let (mut l, _) = pinned_fixture(V1);
    let before = l.work_fingerprint();
    for _ in 0..5 {
        l.maintain();
    }
    assert_eq!(l.state("B"), "sealed");
    assert_eq!(
        l.state("C"),
        "spooled",
        "C (3) never fits next to pinned A (2)"
    );
    assert_eq!(l.state("D"), "spooled", "D (1) fits but waits behind C");
    let occ = occupancy(&l.db).unwrap();
    assert_eq!((occ.raw, occ.counted, occ.exempt), (2, 2, 0));
    assert_eq!(l.work_fingerprint(), before);
}

#[test]
fn bounded_pinned_capacity_unblocks_and_stays_bounded() {
    let p = CapacityPolicy {
        pinned_cap: 2,
        ..V1
    };
    let (mut l, lease) = pinned_fixture(p);
    let before = l.work_fingerprint();
    l.maintain();
    assert_eq!(l.state("C"), "active");
    assert_eq!(l.state("D"), "active");
    let occ = occupancy(&l.db).unwrap();
    assert_eq!((occ.raw, occ.pinned, occ.exempt, occ.counted), (6, 2, 2, 4));
    assert!(occ.raw <= occ.cap + p.pinned_cap + p.quarantine_cap);
    // Nothing about A changed: still needs the operator, target 0 still blocked.
    assert_eq!(l.work_fingerprint(), before);
    assert_eq!(attention(&l.db).unwrap(), vec![(lease.item_id, 1, true)]);
    // More pinned work than the budget counts again: the excess is back-pressure.
    l.finish_all("C", 2);
    l.finish_all("D", 1);
    l.maintain();
    assert!(!l.admit("E", 1, 2).1);
    l.pin("E");
    assert!(!l.admit("F", 2, 2).1);
    l.pin("F");
    let occ = occupancy(&l.db).unwrap();
    assert_eq!((occ.raw, occ.pinned, occ.exempt, occ.counted), (6, 6, 2, 4));
    assert!(l.admit("G", 2, 1).1, "budget spent: G must spool");
    l.maintain();
    assert_eq!(l.state("G"), "spooled");
    assert!(occupancy(&l.db).unwrap().raw <= 4 + 2);
}

#[test]
fn fairness_alone_passes_the_head_a_bounded_number_of_times() {
    let p = CapacityPolicy {
        max_bypass: 1,
        ..V1
    };
    let (mut l, _) = pinned_fixture(p);
    assert!(l.admit("E", 2, 1).1);
    l.maintain();
    // C (head) does not fit; D fits, is on another target than C and its target holds no
    // pinned work: promoted once. E is on C's target: never ahead of C.
    assert_eq!(l.state("C"), "spooled");
    assert_eq!(l.state("D"), "active");
    assert_eq!(l.state("E"), "spooled");
    assert_eq!(head_bypassed(&l.db).unwrap(), Some(("C".into(), 1)));
    l.finish_all("D", 1);
    l.maintain();
    assert!(l.admit("F", 1, 1).1);
    l.maintain();
    assert_eq!(l.state("F"), "spooled", "capacity is reserved for C");
    assert_eq!(
        choose_promotion(&l.db).unwrap(),
        Choice::Wait {
            reserved_for_head: true,
            lookahead_exhausted: false,
        }
    );
    // Fairness alone cannot help C while A pins 2 of 4 slots: this is the D-P1-1 residue.
    assert_eq!(l.state("C"), "spooled");
}

#[test]
fn a_head_waiting_for_the_operator_is_passed_without_counting() {
    let p = CapacityPolicy {
        max_bypass: 1,
        ..V1
    };
    let mut l = lab(4, 3, p);
    assert!(!l.admit("A", 0, 2).1);
    l.pin("A");
    assert!(!l.admit("B", 1, 2).1);
    assert!(
        l.admit("H", 0, 1).1,
        "H on A's pinned target, head of the spool"
    );
    assert!(l.admit("I", 1, 1).1);
    assert!(l.admit("J", 2, 1).1);
    l.finish_all("B", 1);
    l.maintain();
    assert_eq!(
        l.state("H"),
        "spooled",
        "never promoted onto a pinned target"
    );
    assert_eq!(l.state("I"), "active");
    assert_eq!(l.state("J"), "active");
    assert_eq!(head_bypassed(&l.db).unwrap(), Some(("H".into(), 0)));
}

#[test]
fn explicit_quarantine_is_bounded_and_changes_no_work() {
    let p = CapacityPolicy {
        quarantine_cap: 2,
        ..V1
    };
    let (mut l, lease) = pinned_fixture(p);
    let before = l.work_fingerprint();
    let err = |r: Result<i64, DError>| matches!(r, Err(DError::Capacity(_)));
    assert!(err(l.c.quarantine_batch(&mut l.db, "C", "op", "spooled")));
    assert!(err(l.c.quarantine_batch(&mut l.db, "Z", "op", "unknown")));
    assert!(err(l.c.quarantine_batch(&mut l.db, "A", "", "no operator")));
    assert!(err(l.c.quarantine_batch(&mut l.db, "A", "op", "")));
    assert_eq!(
        l.c.quarantine_batch(&mut l.db, "A", "op", "vendor outage, reconcile later")
            .unwrap(),
        2
    );
    assert!(err(l.c.quarantine_batch(&mut l.db, "A", "op", "twice")));
    l.maintain();
    assert_eq!(l.state("C"), "active");
    assert_eq!(l.state("D"), "active");
    assert_eq!(l.work_fingerprint(), before, "quarantine changes no work");
    assert_eq!(attention(&l.db).unwrap(), vec![(lease.item_id, 1, true)]);
    // A non-pinned batch cannot be quarantined.
    assert!(err(l.c.quarantine_batch(&mut l.db, "C", "op", "healthy")));
    // The budget holds: E pinned too, but 2 + 2 > 2.
    l.finish_all("C", 2);
    l.finish_all("D", 1);
    l.maintain();
    assert!(!l.admit("E", 1, 2).1);
    l.pin("E");
    assert!(err(l.c.quarantine_batch(
        &mut l.db,
        "E",
        "op",
        "over budget"
    )));
    // The operator resolves A in place; A finishes, rotates, and the row goes with it.
    l.c.retry_unspent_employee_save(&mut l.db, &lease).unwrap();
    assert_eq!(l.finish_all("A", 0), 2);
    l.maintain();
    assert_eq!(l.state("A"), "sealed");
    assert!(capacity_quarantines(&l.db).unwrap().is_empty());
    let h = history(&l.dir, &l.db, "A").unwrap();
    assert_eq!(h.iter().map(|r| r.0).collect::<Vec<_>>(), vec![1, 2]);
}

#[test]
fn release_makes_the_batch_count_again() {
    let p = CapacityPolicy {
        quarantine_cap: 2,
        ..V1
    };
    let (mut l, _) = pinned_fixture(p);
    l.maintain();
    assert_eq!(occupancy(&l.db).unwrap().counted, 2);
    l.c.quarantine_batch(&mut l.db, "A", "op", "set aside")
        .unwrap();
    assert_eq!(occupancy(&l.db).unwrap().counted, 0);
    assert!(l.c.release_capacity_quarantine(&mut l.db, "A").unwrap());
    assert_eq!(occupancy(&l.db).unwrap().counted, 2);
    assert!(!l.c.release_capacity_quarantine(&mut l.db, "A").unwrap());
}

#[test]
fn a_forged_quarantine_row_fails_closed() {
    let (l, _) = pinned_fixture(CapacityPolicy {
        quarantine_cap: 2,
        ..V1
    });
    let raw = Connection::open(active_path(&l.dir)).unwrap();
    raw.execute(
        "INSERT INTO d_capacity_quarantine VALUES ('ghost', 5, 'op', 'forged', 0)",
        [],
    )
    .unwrap();
    let mut l = l;
    // The full active audit trips: promotion refuses, admission holds, a restart refuses.
    assert!(l.c.promote(&mut l.db).is_err());
    let (path, id) = l.targets[2].clone();
    let b = OwnedBatch::new("E", &id, "E", rows("E-", 1, "1.00"));
    assert!(matches!(
        b.with(|b| l.c.admit_batch(&mut l.db, &path, b)),
        Ok(BatchOutcome::HoldIncomplete)
    ));
    l.db = open(&l.dir).unwrap();
    assert!(DCoordinator::start_epoch(&l.dir, &mut l.db, EpochCheck::Bound, None).is_err());
}

#[test]
fn promotion_order_never_changes_identities() {
    for p in [
        V1,
        CapacityPolicy {
            pinned_cap: 2,
            max_bypass: 2,
            quarantine_cap: 2,
        },
    ] {
        let (mut l, _) = pinned_fixture(p);
        let c = l.ids("C", 2, 3);
        let d = l.ids("D", 1, 1);
        assert_eq!((c.clone(), d.clone()), (vec![5, 6, 7], vec![8]));
        if p.quarantine_cap > 0 {
            l.c.quarantine_batch(&mut l.db, "A", "op", "x").unwrap();
        }
        l.maintain();
        assert_eq!(l.ids("C", 2, 3), c);
        assert_eq!(l.ids("D", 1, 1), d);
    }
}

#[test]
fn policies_survive_restart_and_full_verification() {
    let p = CapacityPolicy {
        pinned_cap: 2,
        max_bypass: 1,
        quarantine_cap: 2,
    };
    let (mut l, _) = pinned_fixture(p);
    l.c.quarantine_batch(&mut l.db, "A", "op", "x").unwrap();
    l.maintain();
    drop(l.c);
    l.db = open(&l.dir).unwrap();
    let (c, _) =
        DCoordinator::start_epoch(&l.dir, &mut l.db, EpochCheck::FullRelational, None).unwrap();
    l.c = c;
    assert_eq!(capacity_policy(&l.db).unwrap(), p);
    assert_eq!(capacity_quarantines(&l.db).unwrap().len(), 1);
}
