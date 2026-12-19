//! Round 6 workstream D: cost of the checkpoint fence on the lineage rotation.
//!
//! The same workload (admit 4 items, claim/prepare/dispatch/verify them) runs between
//! rotations; each rotation is timed end to end and per step. Run once with
//! F4D_CKPT_FENCE=0 and once with =1 on the candidate profile. Measurement, not a gate:
//! `F4D_R6_FENCE_COST_OUT` writes the samples as CSV. Also checks that the fence file
//! is gone after every completed rotation (nothing extra at rest).

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;

#[test]
fn rotation_cost_with_and_without_fence() {
    if !lineage_on() {
        return;
    }
    let n: usize = std::env::var("F4D_R6_FENCE_ROTATIONS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(40);
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let tpath = root.join("target.sqlite");
    let tid = make_target(&tpath);
    let dir = root.join("queue");
    create(&dir, "lab", 4000).unwrap();
    let mut db = open(&dir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, None).unwrap();
    let mut csv = String::from("fence,i,rotated,busy,frames,total_us,s0_us,a_us,b_us,c_us,d_us\n");
    for i in 0..n {
        let q = format!("q{i:05}");
        let b = OwnedBatch::new(&q, &tid, &q, rows(&format!("{q}-"), 4, "1.00"));
        let _ = b.with(|b| c.admit_batch(&mut db, &tpath, b)).unwrap();
        while let Some(claim) = c.claim_next(&mut db, &q, "w", 600_000).unwrap() {
            c.prepare_employee_save(&mut db, &claim.lease, &tpath)
                .unwrap()
                .dispatch(&c, &mut db, &tpath)
                .unwrap();
            c.verify_employee_save(&mut db, &claim.lease, &tpath)
                .unwrap();
        }
        let r = rotate_lineage_with(&mut db, LineageFault::None).unwrap();
        assert!(r.rotated && !r.busy, "rotation {i}: {r:?}");
        assert!(
            !checkpoint_fence_path(&dir).exists(),
            "fence left after rotation {i}"
        );
        let s = r.steps_us;
        csv.push_str(&format!(
            "{},{i},{},{},{},{},{},{},{},{},{}\n",
            u8::from(ckpt_fence_on()),
            r.rotated,
            r.busy,
            r.frames,
            r.us,
            s[0],
            s[1],
            s[2],
            s[3],
            s[4]
        ));
    }
    drop(db);
    let mut db = open(&dir).unwrap();
    DCoordinator::start_epoch(&dir, &mut db, EpochCheck::FullRelational, None).unwrap();
    if let Ok(p) = std::env::var("F4D_R6_FENCE_COST_OUT") {
        std::fs::write(p, &csv).unwrap();
    }
}
