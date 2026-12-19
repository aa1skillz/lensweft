//! Round 7 workstream A: compressed sealed history images (lab switch F4D_SEG_ZSTD).
//!
//! * The codec refuses every malformed stored image: corrupted frame (checksum),
//!   truncation, trailing bytes after the frame, a declared size over the cap.
//! * End to end with the switch on: sealed segments are stored compressed, the manifest
//!   SHA-256 and size cover the stored bytes, every epoch mode accepts the clean store
//!   and refuses a flipped byte, a truncated image or an appended byte.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use std::fs;
use std::path::PathBuf;

fn image() -> Vec<u8> {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE t(a INTEGER PRIMARY KEY, b TEXT);
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<500)
         INSERT INTO t SELECT i, hex(randomblob(20)) FROM n;",
    )
    .unwrap();
    db.serialize("main").unwrap().to_vec()
}

#[test]
fn codec_round_trip_and_refusals() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let img = image();
    let z = sealimg::encode(&img, 9).unwrap();
    assert!(sealimg::is_compressed(&z));
    assert!(z.len() < img.len());
    assert_eq!(sealimg::decode(&z).unwrap(), img);
    // Corrupted frame body: the frame checksum (or the decoder) refuses it.
    let mut bad = z.clone();
    let k = bad.len() / 2;
    bad[k] ^= 0x01;
    assert!(sealimg::decode(&bad).is_err(), "flipped byte");
    // Truncated.
    assert!(sealimg::decode(&z[..z.len() - 3]).is_err(), "truncated");
    // Trailing bytes after the frame.
    let mut tail = z.clone();
    tail.push(0);
    assert!(sealimg::decode(&tail).is_err(), "trailing byte");
    // A second frame appended is trailing data too.
    let mut two = z.clone();
    two.extend_from_slice(&z);
    assert!(sealimg::decode(&two).is_err(), "two frames");
    // Declared content size over the cap: a frame of 65 MiB of zeros.
    let huge = vec![0u8; 65 * 1024 * 1024];
    let zh = sealimg::encode_unchecked_for_test(&huge, 1);
    assert!(sealimg::decode(&zh).is_err(), "over the cap");
    // Not a zstd frame at all.
    assert!(!sealimg::is_compressed(&img));
}

struct Lab {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    target: PathBuf,
    tid: String,
}

fn lab() -> Lab {
    std::env::set_var("F4D_SEG_ZSTD", "9");
    assert_eq!(sealimg::level(), Some(9));
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("target.sqlite");
    let tid = make_target(&target);
    let dir = tmp.path().join("queue");
    create(&dir, "lab", 50).unwrap();
    Lab {
        _tmp: tmp,
        dir,
        target,
        tid,
    }
}

fn seal_one(l: &Lab, db: &mut rusqlite::Connection, c: &DCoordinator, q: &str) {
    let b = OwnedBatch::new(q, &l.tid, q, rows(&format!("{q}-"), 3, "1.00"));
    let out = b.with(|b| c.admit_batch(db, &l.target, b)).unwrap();
    assert!(matches!(out, BatchOutcome::Admitted(_)));
    for _ in 0..3 {
        let claim = c.claim_next(db, q, "w", 600_000).unwrap().unwrap();
        c.prepare_employee_save(db, &claim.lease, &l.target)
            .unwrap()
            .dispatch(c, db, &l.target)
            .unwrap();
        assert!(matches!(
            c.verify_employee_save(db, &claim.lease, &l.target).unwrap(),
            SaveOutcome::Verified { .. }
        ));
    }
    c.rotate(db, 1000, Fault::None).unwrap().unwrap();
}

fn segments(l: &Lab) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(segment_dir(&l.dir))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("history-")
        })
        .collect();
    v.sort();
    v
}

fn epoch(l: &Lab, check: EpochCheck) -> Result<EpochReport, DError> {
    let mut db = open(&l.dir)?;
    DCoordinator::start_epoch(&l.dir, &mut db, check, None).map(|(_, r)| r)
}

#[test]
fn compressed_segments_verify_and_refuse_changes() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let l = lab();
    {
        let mut db = open(&l.dir).unwrap();
        let (c, _) = DCoordinator::start_epoch(&l.dir, &mut db, EpochCheck::Bound, None).unwrap();
        for q in ["A", "B"] {
            seal_one(&l, &mut db, &c, q);
        }
    }
    let segs = segments(&l);
    assert_eq!(segs.len(), 2, "{segs:?}");
    for s in &segs {
        assert!(
            sealimg::file_is_compressed(s).unwrap(),
            "{s:?} stored compressed"
        );
    }
    for check in [
        EpochCheck::HashOnly,
        EpochCheck::Bound,
        EpochCheck::FullRelational,
    ] {
        let r = epoch(&l, check).unwrap_or_else(|e| panic!("{check:?}: {e}"));
        assert_eq!(r.segments, 2);
    }
    let orig = fs::read(&segs[0]).unwrap();
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("flip", {
            let mut b = orig.clone();
            let k = b.len() / 2;
            b[k] ^= 0x20;
            b
        }),
        ("truncate", orig[..orig.len() - 1].to_vec()),
        ("append", {
            let mut b = orig.clone();
            b.push(0);
            b
        }),
        ("plain image", sealimg::decode(&orig).unwrap()),
    ];
    for (name, bytes) in cases {
        fs::write(&segs[0], &bytes).unwrap();
        for check in [EpochCheck::HashOnly, EpochCheck::FullRelational] {
            let r = epoch(&l, check);
            assert!(r.is_err(), "{name} with {check:?} must be refused: {r:?}");
        }
        fs::write(&segs[0], &orig).unwrap();
    }
    epoch(&l, EpochCheck::FullRelational).unwrap();
}
