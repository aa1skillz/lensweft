//! Round 5 (R5-4) measurement only (ignored by default): where `observe` spends its time on a
//! seeded target. F4D_PROBE_TARGET=<target.sqlite> cargo test --release --test observe_probe -- --ignored --nocapture
use lensweft_journal::file_identity;
use lensweft_queue::format5::*;
use rusqlite::{Connection, OpenFlags};
use std::time::Instant;

#[test]
#[ignore]
fn observe_split() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let Ok(p) = std::env::var("F4D_PROBE_TARGET") else {
        return;
    };
    let p = std::path::PathBuf::from(p);
    let id = file_identity(&p).unwrap();
    for rep in 0..3 {
        let t = Instant::now();
        let db = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let mut stmt = db
            .prepare("SELECT id,business_key,payload,receipt,operation_id FROM records ORDER BY id")
            .unwrap();
        let mut rows = stmt.query([]).unwrap();
        let mut ops = Vec::new();
        let mut bytes = 0usize;
        while let Some(r) = rows.next().unwrap() {
            let a: i64 = r.get(0).unwrap();
            let b: String = r.get(1).unwrap();
            let c: String = r.get(2).unwrap();
            let d: String = r.get(3).unwrap();
            let e: Option<String> = r.get(4).unwrap();
            bytes += 8 + b.len() + c.len() + d.len() + e.as_ref().map_or(0, |x| x.len());
            let _ = a;
            ops.push(e);
        }
        let scan = t.elapsed();
        let t = Instant::now();
        let mut buckets = std::collections::BTreeSet::new();
        for o in &ops {
            buckets.insert(bucket_of(o.as_deref()));
        }
        let parse = t.elapsed();
        let mut full = Vec::new();
        for e in ["sha2", "mb8"] {
            std::env::set_var("F4D_HASH_ENGINE", e);
            let t = Instant::now();
            let r = observe(&p, &id);
            full.push((e, t.elapsed(), r));
        }
        assert_eq!(full[0].2, full[1].2);
        println!(
            "rep {rep}: rows {} buckets {} bytes {bytes} scan+fetch {:?} bucket_of+set {:?} observe sha2 {:?} mb8 {:?}",
            ops.len(),
            buckets.len(),
            scan,
            parse,
            full[0].1,
            full[1].1
        );
    }
}
