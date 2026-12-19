//! Serial oracle: the unchanged production Format 4 queue (single store) and the
//! Option D prototype receive the same random operation sequence. Rotation and
//! promotion run after every operation on the D side.
//!
//! Strict mode (large active cap): every outcome must be identical.
//! Backpressure mode (tiny active cap): admission outcomes and item identities must
//! be identical; claims on a spooled submission wait in D (assumption A4), so
//! they are skipped on both sides. After draining, the full per-item history and
//! the target ledgers must be identical.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use lensweft_queue::{ClaimError, Coordinator, SavePermit};
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const TARGETS: usize = 8;

struct Open {
    queue: String,
    pl: Lease,
    dl: Lease,
    pp: Option<SavePermit>,
    dp: Option<DPermit>,
    stage: u8, // 0 claimed, 1 prepared, 2 dispatched, 3 quarantined
}

fn kind<T: std::fmt::Debug, E: std::fmt::Debug>(r: &Result<T, E>) -> String {
    match r {
        Ok(v) => format!("Ok({v:?})"),
        Err(e) => {
            let s = format!("{e:?}");
            s.split('(').next().unwrap().to_string()
        }
    }
}

fn norm_lease(l: &Lease) -> (i64, String, i64) {
    (l.item_id, l.worker_incarnation.clone(), l.generation)
}

fn records(path: &Path) -> Vec<(i64, String, String, Option<String>)> {
    let db = Connection::open(path).unwrap();
    let mut s = db
        .prepare("SELECT id,business_key,payload,operation_id FROM records ORDER BY id")
        .unwrap();
    let v = s
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    v
}

const PROD_HISTORY: &str = "SELECT i.id, i.employee_id, a.generation, a.state, r.decision FROM employee_work_item_v1 i
     LEFT JOIN employee_work_attempt_v1 a ON a.item_id=i.id AND a.generation=(SELECT max(generation) FROM employee_work_attempt_v1 x WHERE x.item_id=i.id)
     LEFT JOIN employee_resolution_v2 r ON r.item_id=a.item_id AND r.generation=a.generation
     WHERE i.queue_id=?1 ORDER BY i.id";

fn prod_history(db: &Connection, q: &str) -> Vec<HistoryRow> {
    let mut s = db.prepare(PROD_HISTORY).unwrap();
    let v = s
        .query_map([q], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    v
}

struct World {
    _tmp: tempfile::TempDir,
    p: Connection,
    pc: Coordinator,
    pt: Vec<PathBuf>,
    dd: PathBuf,
    d: Connection,
    dc: DCoordinator,
    dt: Vec<PathBuf>,
    tid: [Vec<String>; 2],
}

fn world(cap: i64) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    std::fs::create_dir_all(root.join("p")).unwrap();
    std::fs::create_dir_all(root.join("dt")).unwrap();
    let pt: Vec<PathBuf> = (0..TARGETS)
        .map(|t| root.join(format!("p/t{t}.sqlite")))
        .collect();
    let dt: Vec<PathBuf> = (0..TARGETS)
        .map(|t| root.join(format!("dt/t{t}.sqlite")))
        .collect();
    let ptid: Vec<String> = pt.iter().map(|p| make_target(p)).collect();
    let dtid: Vec<String> = dt.iter().map(|p| make_target(p)).collect();
    let mut p = make_format4(&root.join("p/queue.sqlite"));
    let pc = Coordinator::start_epoch(&mut p).unwrap();
    let dd = root.join("d");
    create(&dd, "oracle", cap).unwrap();
    let mut d = open(&dd).unwrap();
    let (dc, _) = DCoordinator::start_epoch(&dd, &mut d, EpochCheck::FullRelational, None).unwrap();
    World {
        _tmp: tmp,
        p,
        pc,
        pt,
        dd,
        d,
        dc,
        dt,
        tid: [ptid, dtid],
    }
}

fn run(seed: u64, steps: usize, cap: i64, strict: bool) -> (usize, usize, usize) {
    let mut rng = Rng(seed);
    let mut w = world(cap);
    let mut batches: Vec<(OwnedBatch, usize)> = Vec::new(); // (prod-side batch, target index)
    let mut open: Vec<Open> = Vec::new();
    let mut rotations = 0;
    let mut spooled = 0;
    let mut compared = 0;
    for step in 0..steps {
        let op = rng.below(12);
        match op {
            0 | 1 => {
                // New admission, or a redelivery / conflicting resubmission.
                let t = rng.below(TARGETS as u64) as usize;
                let (queue, rows_v, period) = if !batches.is_empty() && rng.below(4) == 0 {
                    let (b, _) = &batches[rng.below(batches.len() as u64) as usize];
                    let changed = rng.below(3) == 0;
                    (
                        b.queue.clone(),
                        if changed {
                            rows("X", b.rows.len(), "9.00")
                        } else {
                            b.rows.clone()
                        },
                        b.period.clone(),
                    )
                } else {
                    let k = batches.len();
                    (
                        format!("q{k:04}"),
                        rows(&format!("E{k:04}-"), 1 + rng.below(4) as usize, "1.00"),
                        format!("p{}", rng.below(40)),
                    )
                };
                let pb = OwnedBatch::new(&queue, &w.tid[0][t], &period, rows_v.clone());
                let db = OwnedBatch::new(&queue, &w.tid[1][t], &period, rows_v);
                let pr = pb.with(|b| w.pc.admit_batch(&mut w.p, &w.pt[t], b));
                let dr = db.with(|b| w.dc.admit_batch_detail(&mut w.d, &w.dt[t], b));
                assert_eq!(
                    kind(&pr),
                    kind(&dr.as_ref().map(|x| &x.0)),
                    "step {step} admit {queue}"
                );
                if let Ok((_, true)) = dr {
                    spooled += 1;
                }
                if matches!(pr, Ok(lensweft_queue::BatchOutcome::Admitted(_))) {
                    batches.push((pb, t));
                }
            }
            2 | 3 => {
                if batches.is_empty() {
                    continue;
                }
                let (b, _) = &batches[rng.below(batches.len() as u64) as usize];
                let q = b.queue.clone();
                let state: String =
                    w.d.query_row(
                        &karch::kq(&w.d, "SELECT state FROM d_batch_key WHERE queue_id=?1")
                            .unwrap(),
                        [&q],
                        |r| r.get(0),
                    )
                    .unwrap();
                if state == "spooled" {
                    assert!(!strict, "strict mode never spools");
                    assert!(w
                        .dc
                        .claim_next(&mut w.d, &q, "w", 600_000)
                        .unwrap()
                        .is_none());
                    continue;
                }
                let pr = w.pc.claim_next(&mut w.p, &q, "w", 600_000);
                let dr = w.dc.claim_next(&mut w.d, &q, "w", 600_000);
                match (pr, dr) {
                    (Ok(Some(a)), Ok(Some(b))) => {
                        assert_eq!(
                            norm_lease(&a.lease),
                            norm_lease(&b.lease),
                            "step {step} claim"
                        );
                        assert_eq!(
                            (
                                &a.item.queue_id,
                                &a.item.employee_id,
                                &a.item.name,
                                &a.item.amount
                            ),
                            (
                                &b.item.queue_id,
                                &b.item.employee_id,
                                &b.item.name,
                                &b.item.amount
                            )
                        );
                        open.push(Open {
                            queue: q,
                            pl: a.lease,
                            dl: b.lease,
                            pp: None,
                            dp: None,
                            stage: 0,
                        });
                    }
                    (Ok(None), Ok(None)) => {}
                    (a, b) => panic!(
                        "step {step} claim diverged: {:?} vs {:?}",
                        a.map(|x| x.map(|c| c.lease)),
                        b.map(|x| x.map(|c| c.lease))
                    ),
                }
            }
            _ => {
                if open.is_empty() {
                    continue;
                }
                let i = rng.below(open.len() as u64) as usize;
                let t = batches
                    .iter()
                    .find(|(b, _)| b.queue == open[i].queue)
                    .unwrap()
                    .1;
                let o = &mut open[i];
                let choice = rng.below(6);
                match (o.stage, choice) {
                    (0, 0..=3) => {
                        let a = w.pc.prepare_employee_save(&mut w.p, &o.pl, &w.pt[t]);
                        let b = w.dc.prepare_employee_save(&mut w.d, &o.dl, &w.dt[t]);
                        assert_eq!(
                            a.is_ok(),
                            b.is_ok(),
                            "step {step} prepare {:?} {:?}",
                            a.as_ref().err(),
                            b.as_ref().err()
                        );
                        if let (Ok(a), Ok(b)) = (a, b) {
                            o.pp = Some(a);
                            o.dp = Some(b);
                            o.stage = 1;
                        }
                    }
                    (0..=2, 4) => {
                        // Worker reports uncertainty, or the coordinator fences the attempt.
                        let a = w.pc.report_uncertain(&mut w.p, &o.pl);
                        let b = w.dc.report_uncertain(&mut w.d, &o.dl);
                        assert_eq!(kind(&a), kind(&b), "step {step} uncertain");
                        o.pp = None;
                        o.dp = None;
                        o.stage = 3;
                    }
                    (1, 0..=2) => {
                        // Kept so the recorded random sequence is unchanged.
                        let _ = rng.below(5);
                        let a = o.pp.take().unwrap().dispatch(&w.pc, &mut w.p, &w.pt[t]);
                        let b = o.dp.take().unwrap().dispatch(&w.dc, &mut w.d, &w.dt[t]);
                        assert_eq!(kind(&a), kind(&b), "step {step} dispatch");
                        o.stage = 2;
                    }
                    (2, 0..=3) => {
                        let a = w.pc.verify_employee_save(&mut w.p, &o.pl, &w.pt[t]);
                        let b = w.dc.verify_employee_save(&mut w.d, &o.dl, &w.dt[t]);
                        assert_eq!(kind(&a), kind(&b), "step {step} verify");
                        let done = matches!(a, Ok(SaveOutcome::Verified { .. }));
                        if done {
                            open.remove(i);
                        } else {
                            o.stage = 3;
                        }
                    }
                    (3, 0..=2) => {
                        let a = w.pc.reconcile_employee_save(&mut w.p, &o.pl, &w.pt[t]);
                        let b = w.dc.reconcile_employee_save(&mut w.d, &o.dl, &w.dt[t]);
                        assert_eq!(kind(&a), kind(&b), "step {step} reconcile");
                        if matches!(a, Ok(SaveOutcome::Verified { .. })) {
                            open.remove(i);
                        }
                    }
                    (3, 3) => {
                        let a = w.pc.retry_unspent_employee_save(&mut w.p, &o.pl);
                        let b = w.dc.retry_unspent_employee_save(&mut w.d, &o.dl);
                        assert_eq!(kind(&a), kind(&b), "step {step} retry");
                        if a.is_ok() {
                            open.remove(i);
                        }
                    }
                    (3, 4) if rng.below(4) == 0 => {
                        let a = w.pc.abandon_employee_save(
                            &mut w.p,
                            &o.pl,
                            ResolutionNote {
                                actor: "operator",
                                evidence: "checked by hand",
                                reason: "oracle",
                            },
                        );
                        let b = w.dc.abandon_employee_save(
                            &mut w.d,
                            &o.dl,
                            ResolutionNote {
                                actor: "operator",
                                evidence: "checked by hand",
                                reason: "oracle",
                            },
                        );
                        assert_eq!(kind(&a), kind(&b), "step {step} abandon");
                        if a.is_ok() {
                            open.remove(i);
                        }
                    }
                    (3, 4 | 5) => {
                        let a = w.pc.operator_verify_employee_save(
                            &mut w.p,
                            &o.pl,
                            &w.pt[t],
                            ResolutionNote {
                                actor: "operator",
                                evidence: "checked by hand",
                                reason: "oracle",
                            },
                        );
                        let b = w.dc.operator_verify_employee_save(
                            &mut w.d,
                            &o.dl,
                            &w.dt[t],
                            ResolutionNote {
                                actor: "operator",
                                evidence: "checked by hand",
                                reason: "oracle",
                            },
                        );
                        assert_eq!(kind(&a), kind(&b), "step {step} operator verify");
                        if matches!(a, Ok(SaveOutcome::Verified { .. })) {
                            open.remove(i);
                        }
                    }
                    _ => {}
                }
            }
        }
        let (r, _) = w.dc.maintain(&mut w.d, 1 + rng.below(8) as i64).unwrap();
        rotations += r;
        if step % 25 == 0 {
            compared += compare(&w, &batches);
        }
    }
    drop(open);
    if !strict {
        drain(&mut w, &batches);
    }
    compared += compare(&w, &batches);
    // The whole directory passes a fresh epoch with the full relational audit.
    let (_, report) =
        DCoordinator::start_epoch(&w.dd, &mut w.d, EpochCheck::FullRelational, None).unwrap();
    assert_eq!(report.orphans_removed, 0);
    let sealed: usize =
        w.d.query_row(
            &karch::kq(
                &w.d,
                "SELECT count(*) FROM d_batch_key WHERE state='sealed'",
            )
            .unwrap(),
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap() as usize;
    eprintln!("seed {seed:x}: segments {rotations}, sealed batches {sealed}, spooled {spooled}, batches {}", batches.len());
    (sealed, spooled, compared)
}

/// Finish every pending item on both sides (fresh claims only), rotating and promoting in D.
fn drain(w: &mut World, batches: &[(OwnedBatch, usize)]) {
    for _ in 0..10_000 {
        let mut progressed = false;
        for (b, t) in batches {
            let state: String =
                w.d.query_row(
                    &karch::kq(&w.d, "SELECT state FROM d_batch_key WHERE queue_id=?1").unwrap(),
                    [&b.queue],
                    |r| r.get(0),
                )
                .unwrap();
            if state != "active" {
                continue;
            }
            let dr =
                w.dc.claim_next(&mut w.d, &b.queue, "drain", 600_000)
                    .unwrap();
            let pr =
                w.pc.claim_next(&mut w.p, &b.queue, "drain", 600_000)
                    .unwrap();
            match (pr, dr) {
                (Some(a), Some(c)) => {
                    assert_eq!(norm_lease(&a.lease), norm_lease(&c.lease));
                    w.pc.prepare_employee_save(&mut w.p, &a.lease, &w.pt[*t])
                        .unwrap()
                        .dispatch(&w.pc, &mut w.p, &w.pt[*t])
                        .unwrap();
                    w.dc.prepare_employee_save(&mut w.d, &c.lease, &w.dt[*t])
                        .unwrap()
                        .dispatch(&w.dc, &mut w.d, &w.dt[*t])
                        .unwrap();
                    assert_eq!(
                        w.pc.verify_employee_save(&mut w.p, &a.lease, &w.pt[*t])
                            .unwrap(),
                        w.dc.verify_employee_save(&mut w.d, &c.lease, &w.dt[*t])
                            .unwrap()
                    );
                    progressed = true;
                }
                (None, None) => {}
                (a, c) => panic!(
                    "drain diverged {:?} {:?}",
                    a.map(|x| x.lease),
                    c.map(|x| x.lease)
                ),
            }
        }
        let (r, p) = w.dc.maintain(&mut w.d, 5).unwrap();
        if !progressed && r == 0 && p == 0 {
            break;
        }
    }
}

fn compare(w: &World, batches: &[(OwnedBatch, usize)]) -> usize {
    let mut n = 0;
    for (b, _) in batches {
        let ph = prod_history(&w.p, &b.queue);
        let dh = history(&w.dd, &w.d, &b.queue).unwrap();
        let state: String =
            w.d.query_row(
                &karch::kq(&w.d, "SELECT state FROM d_batch_key WHERE queue_id=?1").unwrap(),
                [&b.queue],
                |r| r.get(0),
            )
            .unwrap();
        if state == "spooled" {
            // Never claimed on either side; D holds it in a spool segment.
            assert!(ph.iter().all(|r| r.2.is_none()));
            assert_eq!(
                ph.iter().map(|r| (r.0, r.1.clone())).collect::<Vec<_>>(),
                dh.iter().map(|r| (r.0, r.1.clone())).collect::<Vec<_>>()
            );
        } else {
            assert_eq!(ph, dh, "history {}", b.queue);
        }
        n += 1;
        let po = lensweft_queue::format5::outstanding(&w.p, &b.queue)
            .unwrap()
            .map(|(l, r)| (norm_lease(&l), r));
        let do_ = outstanding(&w.d, &b.queue)
            .unwrap()
            .map(|(l, r)| (norm_lease(&l), r));
        assert_eq!(po, do_, "outstanding {}", b.queue);
    }
    for t in 0..TARGETS {
        let a: Vec<_> = records(&w.pt[t])
            .into_iter()
            .map(|r| (r.0, r.1, r.2, r.3))
            .collect();
        let b: Vec<_> = records(&w.dt[t])
            .into_iter()
            .map(|r| (r.0, r.1, r.2, r.3))
            .collect();
        assert_eq!(a, b, "target {t}");
    }
    let mut by_state = BTreeMap::new();
    let mut s =
        w.d.prepare(
            &karch::kq(
                &w.d,
                "SELECT state, count(*) FROM d_batch_key GROUP BY state",
            )
            .unwrap(),
        )
        .unwrap();
    for r in s
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .unwrap()
    {
        let (k, v) = r.unwrap();
        by_state.insert(k, v);
    }
    let _ = ClaimError::StaleLease;
    n
}

#[test]
fn strict_equivalence_with_rotation() {
    let mut total = 0;
    for seed in 1..=8u64 {
        let (rot, spool, cmp) = run(seed * 0x9E37_79B9, 2500, 1_000_000, true);
        assert_eq!(spool, 0);
        total += rot;
        eprintln!("strict seed {seed}: rotations {rot}, comparisons {cmp}");
    }
    assert!(total > 100, "only {total} sealed batches");
}

#[test]
fn backpressure_equivalence_with_spool() {
    let (mut rots, mut spools) = (0, 0);
    for seed in 1..=8u64 {
        let (rot, spool, cmp) = run(seed * 0xC2B2_AE35, 2500, 12, false);
        rots += rot;
        spools += spool;
        eprintln!("backpressure seed {seed}: rotations {rot}, spooled {spool}, comparisons {cmp}");
    }
    assert!(rots > 50 && spools > 50, "sealed {rots}, spooled {spools}");
}
