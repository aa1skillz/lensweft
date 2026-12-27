//! Round 5 (R5-4): the target ledger digests (observe, scan, packed summary) and the sealed
//! digests carried in the manifest are the same whichever SHA-256 engine computed them, so a
//! store sealed on a CPU with SHA-NI is checked bit-exactly on one without, and the reverse.
//! One test function only: it switches the process-wide F4D_HASH_ENGINE.
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;

#[test]
fn ledger_roots_identical_across_engines() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let targets: Vec<_> = (0..2)
        .map(|i| {
            let p = root.join(format!("target{i}.sqlite"));
            let id = make_target(&p);
            (p, id)
        })
        .collect();
    let dir = root.join("queue");
    create_with(
        &dir,
        "lab",
        1000,
        CreateOptions {
            ledger_summary: true,
            ..CreateOptions::from_env()
        },
    )
    .unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).unwrap();
    let engines = ["sha2", "mb8", "mb4"];
    let check = |db: &rusqlite::Connection, when: &str| {
        let mut seen = Vec::new();
        for e in engines {
            std::env::set_var("F4D_HASH_ENGINE", e);
            let roots: Vec<_> = targets
                .iter()
                .map(|(p, id)| {
                    let scan = expected_ledger(db, id).unwrap();
                    assert_eq!(expected_ledger_summary(db, id).unwrap(), scan, "{when} {e}");
                    assert_eq!(observe(p, id), Some(scan), "{when} {e} observe");
                    scan
                })
                .collect();
            verify_target_ledgers(db).unwrap();
            seen.push(roots);
        }
        assert!(
            seen.windows(2).all(|w| w[0] == w[1]),
            "{when}: roots differ by engine"
        );
    };
    let admit = |db: &mut rusqlite::Connection, q: &str, t: usize, n: usize, e: &str| {
        std::env::set_var("F4D_HASH_ENGINE", e);
        let (path, id) = targets[t].clone();
        let b = OwnedBatch::new(q, &id, q, rows(&format!("{q}-"), n, "1.00"));
        let out = b.with(|b| c.admit_batch(db, &path, b)).unwrap();
        assert!(
            matches!(out, BatchOutcome::Admitted(_)),
            "{q} under {e}: {out:?}"
        );
    };
    // Each batch admitted (and so observed) under a different engine.
    for (i, (q, t, n)) in [("A1", 0, 40), ("A2", 1, 7), ("A3", 0, 13), ("A4", 1, 1)]
        .into_iter()
        .enumerate()
    {
        admit(&mut db, q, t, n, engines[i % 3]);
    }
    check(&db, "admitted");
    let finish = |db: &mut rusqlite::Connection, q: &str, t: usize, items: usize, e: &str| {
        std::env::set_var("F4D_HASH_ENGINE", e);
        let path = targets[t].0.clone();
        for _ in 0..items {
            let claim = c
                .claim_next(db, q, "w", 600_000)
                .unwrap()
                .expect("claimable");
            c.prepare_employee_save(db, &claim.lease, &path)
                .unwrap()
                .dispatch(&c, db, &path)
                .unwrap();
            assert!(matches!(
                c.verify_employee_save(db, &claim.lease, &path).unwrap(),
                SaveOutcome::Verified { .. }
            ));
        }
    };
    finish(&mut db, "A3", 0, 13, "mb8");
    finish(&mut db, "A2", 1, 7, "sha2");
    std::env::set_var("F4D_HASH_ENGINE", "mb4");
    c.rotate(&mut db, 1000, Fault::None).unwrap().unwrap();
    check(&db, "A3, A2 sealed under mb4");
    finish(&mut db, "A1", 0, 40, "mb4");
    std::env::set_var("F4D_HASH_ENGINE", "sha2");
    c.rotate(&mut db, 1000, Fault::None).unwrap().unwrap();
    check(&db, "A1 sealed under sha2");
    // The next epoch start re-hashes every segment under each engine.
    for e in engines {
        std::env::set_var("F4D_HASH_ENGINE", e);
        let (_c2, report) =
            DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, None).unwrap();
        let expected_engine = {
            #[cfg(target_arch = "x86_64")]
            {
                if e == "mb8" && !std::arch::is_x86_feature_detected!("avx2") {
                    "mb4"
                } else {
                    e
                }
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                "sha2"
            }
        };
        assert_eq!(report.rehash.engine, expected_engine);
        assert!(report.rehash.files > 0);
    }
    std::env::remove_var("F4D_HASH_ENGINE");
}
