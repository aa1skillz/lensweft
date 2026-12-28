//! Round 5 (D18): safe yield points inside maintenance.
//!
//! `maintain_yielding` lets the coordinator serve waiting claims (and their worker
//! steps) between maintenance steps instead of after the whole maintenance. The yield
//! points are: after each rotation's phase A (temporary segment written) and phase B
//! (renamed), after the promotions, and before each reclaim step after the first. None
//! is inside a transaction or inside the lineage rotation. These tests check, against a
//! twin store driven by the same scripted workload with plain `maintain` (work after the
//! maintenance), that work done at every yield point keeps:
//! * every admitted item processed exactly once, each queue in admission (item id) order;
//! * the same final per-queue item sets as the serial twin;
//! * a clean strict restart (full relational epoch, SQLite integrity_check);
//! * atomicity when a yield point fails (maintenance stops, the store reopens and
//!   drains completely).

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

struct Lab {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    targets: Vec<(PathBuf, String)>,
    db: Connection,
    c: DCoordinator,
    /// queue -> item ids in the order they were verified.
    done: BTreeMap<String, Vec<i64>>,
    queues: Vec<String>,
    yields: usize,
    /// worker steps done at a yield point (inside a maintenance).
    inside: usize,
    admitted: usize,
}

fn lab(cap: i64, targets: usize) -> Lab {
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
    Lab {
        _tmp: tmp,
        dir,
        targets,
        db,
        c,
        done: BTreeMap::new(),
        queues: Vec::new(),
        yields: 0,
        inside: 0,
        admitted: 0,
    }
}

/// One worker step: claim the next item of the first queue (in admission order) that has
/// one, prepare, dispatch, verify. Returns whether an item was processed.
fn work(
    c: &DCoordinator,
    db: &mut Connection,
    targets: &[(PathBuf, String)],
    queues: &[String],
    done: &mut BTreeMap<String, Vec<i64>>,
) -> bool {
    for q in queues {
        let t: usize = q.split('-').nth(1).unwrap().parse().unwrap();
        let path: &Path = &targets[t].0;
        if let Some(claim) = c.claim_next(db, q, "w", 600_000).unwrap() {
            c.prepare_employee_save(db, &claim.lease, path)
                .unwrap()
                .dispatch(c, db, path)
                .unwrap();
            assert!(matches!(
                c.verify_employee_save(db, &claim.lease, path).unwrap(),
                SaveOutcome::Verified { .. }
            ));
            done.entry(q.clone()).or_default().push(claim.lease.item_id);
            return true;
        }
    }
    false
}

impl Lab {
    fn admit(&mut self, n: usize, t: usize, size: usize) {
        let q = format!("q{n:04}-{t}");
        let (path, id) = self.targets[t].clone();
        let b = OwnedBatch::new(&q, &id, &q, rows(&format!("{q}-"), size, "1.00"));
        let (out, _spooled) = b
            .with(|b| self.c.admit_batch_detail(&mut self.db, &path, b))
            .unwrap();
        assert!(matches!(out, BatchOutcome::Admitted(_)), "{out:?}");
        self.queues.push(q);
        self.admitted += size;
    }
    fn work(&mut self) -> bool {
        work(
            &self.c,
            &mut self.db,
            &self.targets,
            &self.queues,
            &mut self.done,
        )
    }
    /// Serial: maintenance, then `steps` worker steps.
    fn maintain_then(&mut self, segment: i64, steps: usize) {
        self.c.maintain(&mut self.db, segment).unwrap();
        for _ in 0..steps {
            self.work();
        }
    }
    /// Yielding: up to `steps` worker steps at each safe yield point (every yield point
    /// is used), the remainder after the maintenance.
    fn maintain_yielding(&mut self, segment: i64, steps: usize) {
        let mut left = steps;
        let Lab {
            c,
            db,
            targets,
            queues,
            done,
            yields,
            inside,
            ..
        } = self;
        let c: &DCoordinator = c;
        c.maintain_yielding(db, segment, &mut |db| {
            *yields += 1;
            if left > 0 && work(c, db, targets, queues, done) {
                left -= 1;
                *inside += 1;
            }
            Ok(())
        })
        .unwrap();
        for _ in 0..left {
            self.work();
        }
    }
    fn processed(&self) -> usize {
        self.done.values().map(Vec::len).sum()
    }
    fn drain(&mut self, segment: i64, yielding: bool) {
        for _ in 0..10_000 {
            if self.processed() == self.admitted {
                // Seal what is finished, then stop.
                self.c.maintain(&mut self.db, segment).unwrap();
                return;
            }
            if yielding {
                self.maintain_yielding(segment, 1);
            } else {
                self.maintain_then(segment, 1);
            }
            while self.work() {}
        }
        panic!(
            "drain did not finish: {} of {}",
            self.processed(),
            self.admitted
        );
    }
    /// Close and restart with the strict reference epoch; SQLite integrity_check.
    fn restart_strict(&mut self) {
        let ok: String = self
            .db
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ok, "ok");
        let db = std::mem::replace(&mut self.db, Connection::open_in_memory().unwrap());
        close_store(db).unwrap();
        let mut db = open(&self.dir).unwrap();
        let (c, _) =
            DCoordinator::start_epoch(&self.dir, &mut db, EpochCheck::FullRelational, None)
                .unwrap();
        self.db = db;
        self.c = c;
    }
}

/// The same scripted workload on two stores.
fn script(seed: u64, l: &mut Lab, yielding: bool) {
    let mut rng = Rng(seed);
    let targets = l.targets.len() as u64;
    let mut n = 0;
    for round in 0..40 {
        for _ in 0..rng.below(3) + 1 {
            let t = rng.below(targets) as usize;
            let size = rng.below(5) as usize + 1;
            l.admit(n, t, size);
            n += 1;
        }
        let steps = rng.below(6) as usize;
        if yielding {
            l.maintain_yielding(4, steps);
        } else {
            l.maintain_then(4, steps);
        }
        if round % 13 == 12 {
            l.restart_strict();
        }
    }
    l.drain(4, yielding);
}

fn check_order(l: &Lab) -> usize {
    let mut total = 0;
    for (q, ids) in &l.done {
        assert!(
            ids.windows(2).all(|w| w[0] < w[1]),
            "{q}: not in admission order or repeated: {ids:?}"
        );
        total += ids.len();
    }
    total
}

#[test]
fn work_at_every_yield_point_matches_the_serial_twin() {
    for seed in [1u64, 7, 42, 2026, 99_991] {
        let mut serial = lab(8, 3);
        script(seed, &mut serial, false);
        let mut yielding = lab(8, 3);
        script(seed, &mut yielding, true);
        assert!(
            yielding.yields > 0,
            "seed {seed}: no yield point was reached"
        );
        assert!(
            yielding.inside > 0,
            "seed {seed}: no work was done inside a maintenance"
        );
        eprintln!(
            "seed {seed}: {} items, {} yield points, {} worker steps inside maintenance",
            yielding.processed(),
            yielding.yields,
            yielding.inside
        );
        let a = check_order(&serial);
        let b = check_order(&yielding);
        assert_eq!(a, b, "seed {seed}: processed counts differ");
        // Every admitted item processed exactly once: each queue's item count is its
        // batch size, identical in both stores.
        let sizes = |l: &Lab| {
            l.done
                .iter()
                .map(|(q, v)| (q.clone(), v.len()))
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(sizes(&serial), sizes(&yielding), "seed {seed}");
        assert_eq!(a, serial.admitted, "seed {seed}: serial");
        assert_eq!(
            serial.queues.len(),
            serial.done.len(),
            "seed {seed}: serial"
        );
        assert_eq!(
            yielding.queues.len(),
            yielding.done.len(),
            "seed {seed}: yielding"
        );
        serial.restart_strict();
        yielding.restart_strict();
    }
}

#[test]
fn a_failing_yield_point_stops_maintenance_atomically() {
    for fail_at in 1..=6 {
        let mut l = lab(8, 3);
        for n in 0..12 {
            l.admit(n, n % 3, 3);
        }
        // Finish enough to make rotations and promotions pending.
        for _ in 0..10 {
            l.work();
        }
        let mut k = 0;
        let r = l.c.maintain_yielding(&mut l.db, 4, &mut |_| {
            k += 1;
            if k == fail_at {
                Err(DError::RollbackSuspected("lab: yield point failure".into()))
            } else {
                Ok(())
            }
        });
        if k >= fail_at {
            assert!(r.is_err(), "fail_at {fail_at}: error not propagated");
        }
        eprintln!(
            "fail_at {fail_at}: reached {k} yield points, error {}",
            r.is_err()
        );
        // The store reopens with the strict reference epoch and drains completely.
        l.restart_strict();
        l.drain(4, false);
        let total = check_order(&l);
        assert_eq!(total, 36, "fail_at {fail_at}");
        l.restart_strict();
    }
}

#[test]
fn spool_at_either_rotation_yield_survives_restart() {
    for at in [1, 2] {
        let mut l = lab(1, 1);
        l.admit(0, 0, 1);
        assert!(l.work());
        let before = history(&l.dir, &l.db, &l.queues[0]).unwrap();

        // The finished batch still occupies the only slot until rotation commits.
        let (path, id) = &l.targets[0];
        let q = "q0001-0";
        let batch = OwnedBatch::new(q, id, q, rows("next-", 1, "1.00"));
        let mut yields = 0;
        let rotation = l.c.rotate_yielding(&mut l.db, 1, Fault::None, &mut |db| {
            yields += 1;
            if yields == at {
                let admitted = batch.with(|b| l.c.admit_batch_detail(db, path, b)).unwrap();
                assert!(matches!(admitted, (BatchOutcome::Admitted(_), true)));
            }
            Ok(())
        });
        assert_eq!(yields, 2);
        l.restart_strict();
        assert!(rotation.is_err()); // The spool took the copied segment's sequence.
        assert_eq!(
            l.c.rotate(&mut l.db, 1, Fault::None).unwrap().unwrap().seq,
            2
        );
        assert_eq!(history(&l.dir, &l.db, &l.queues[0]).unwrap(), before);
        assert_eq!(l.c.promote(&mut l.db).unwrap().as_deref(), Some(q));
        l.queues.push(q.into());
        assert!(l.work());
        assert_eq!(l.done[q], [2]);
        l.restart_strict();
    }
}
