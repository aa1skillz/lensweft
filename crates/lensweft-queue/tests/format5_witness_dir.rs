//! F4 production port: one fence witness per store. A process that serves several
//! Format 5 stores gets one witness directory from its deployment; each store's witness
//! file is derived from the store directory's canonical path, so an open fence of one
//! store never refuses another store. A witness directory inside a store directory is
//! refused, and with the production requirement on a missing witness is refused.

use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static LOCK: Mutex<()> = Mutex::new(());

fn env(trust: &Path, witness_dir: Option<&Path>) {
    std::env::set_var("F4D_LINEAGE", "1");
    std::env::set_var("F4D_CKPT_FENCE", "1");
    std::env::set_var("F4D_FENCE_AUTH", "1");
    std::env::set_var("F4D_FENCE_WITNESS_REQUIRED", "1");
    std::env::remove_var("F4D_FENCE_WITNESS");
    fs::create_dir_all(trust).unwrap();
    let key = trust.join("fence.key");
    if !key.exists() {
        fs::write(&key, [9u8; 32]).unwrap();
    }
    std::env::set_var("F4D_FENCE_KEY_FILE", &key);
    match witness_dir {
        Some(w) => std::env::set_var("F4D_FENCE_WITNESS_DIR", w),
        None => std::env::remove_var("F4D_FENCE_WITNESS_DIR"),
    }
    set_wal_bound_for_tests(None);
}

struct Store {
    dir: PathBuf,
    target: PathBuf,
    tid: String,
    db: Connection,
    c: DCoordinator,
    anchor: Anchor,
}

impl Store {
    fn new(root: &Path, name: &str) -> Store {
        let target = root.join(format!("{name}.target.sqlite"));
        let tid = make_target(&target);
        let dir = root.join(name);
        let prev = std::env::var("F4D_JOURNAL").ok();
        std::env::set_var("F4D_JOURNAL", "wal");
        create(&dir, name, 50).unwrap();
        match prev {
            Some(v) => std::env::set_var("F4D_JOURNAL", v),
            None => std::env::remove_var("F4D_JOURNAL"),
        }
        let anchor = Anchor {
            path: root.join("trust").join(format!("{name}.anchor.json")),
        };
        let mut db = open(&dir).unwrap();
        provision_anchor(&db, &anchor).unwrap();
        let (c, _) =
            DCoordinator::start_epoch(&dir, &mut db, EpochCheck::Bound, Some(&anchor)).unwrap();
        Store {
            dir,
            target,
            tid,
            db,
            c,
            anchor,
        }
    }
    fn restart(&mut self) -> Result<(), DError> {
        drop(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ));
        self.db = open(&self.dir)?;
        let (c, _) = DCoordinator::start_epoch(
            &self.dir,
            &mut self.db,
            EpochCheck::Bound,
            Some(&self.anchor),
        )?;
        self.c = c;
        Ok(())
    }
    /// Leave an open checkpoint fence behind: a busy final checkpoint, then process death.
    fn crash_with_open_fence(&mut self, q: &str) {
        let b = OwnedBatch::new(q, &self.tid, q, rows(&format!("{q}-"), 2, "1.00"));
        assert!(matches!(
            b.with(|b| self.c.admit_batch(&mut self.db, &self.target, b))
                .unwrap(),
            BatchOutcome::Admitted(_)
        ));
        let r = Connection::open(active_path(&self.dir)).unwrap();
        r.execute_batch("BEGIN").unwrap();
        let _: i64 = r
            .query_row("SELECT count(*) FROM d_batch_key", [], |x| x.get(0))
            .unwrap();
        assert!(
            rotate_lineage_with(&mut self.db, LineageFault::None)
                .unwrap()
                .busy
        );
        drop(r);
        drop(std::mem::replace(
            &mut self.db,
            Connection::open_in_memory().unwrap(),
        ));
        assert!(fence_open(&self.dir), "an open fence is left behind");
    }
}

#[test]
fn stores_sharing_a_witness_directory_do_not_refuse_each_other() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let trust = tmp.path().join("trust");
    let wdir = trust.join("witness");
    fs::create_dir_all(&wdir).unwrap();
    env(&trust, Some(&wdir));
    let mut a = Store::new(tmp.path(), "a");
    a.crash_with_open_fence("P1");
    // Store B in the same process and witness directory: A's open fence is not B's.
    let mut b = Store::new(tmp.path(), "b");
    b.restart().unwrap();
    let a_w = witness_path(&a.dir).unwrap().unwrap();
    let b_w = witness_path(&b.dir).unwrap().unwrap();
    assert_ne!(a_w, b_w);
    assert!(a_w.starts_with(&wdir) && b_w.starts_with(&wdir));
    // A still opens (its own fence and witness) and keeps its acknowledged admission.
    a.restart().unwrap();
    // Deleting A's open fence is still refused through A's own witness.
    a.crash_with_open_fence("P2");
    fs::remove_file(checkpoint_fence_path(&a.dir)).unwrap();
    let e = a.restart().err().map(|e| e.to_string()).unwrap_or_default();
    assert!(e.contains("fence file is missing"), "{e}");
}

#[test]
fn a_witness_directory_inside_the_store_and_a_missing_witness_are_refused() {
    let _env = lensweft_queue::format5::testkit::env_lock();
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let trust = tmp.path().join("trust");
    env(&trust, None);
    let dir = tmp.path().join("q");
    let prev = std::env::var("F4D_JOURNAL").ok();
    std::env::set_var("F4D_JOURNAL", "wal");
    create(&dir, "q", 50).unwrap();
    match prev {
        Some(v) => std::env::set_var("F4D_JOURNAL", v),
        None => std::env::remove_var("F4D_JOURNAL"),
    }
    let e = witness_path(&dir).map(|w| w.is_none()).unwrap_or(false);
    assert!(e, "no witness configured");
    let inside = dir.join("w");
    fs::create_dir_all(&inside).unwrap();
    std::env::set_var("F4D_FENCE_WITNESS_DIR", &inside);
    let e = witness_path(&dir)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(e.contains("inside the store directory"), "{e}");
    std::env::remove_var("F4D_FENCE_WITNESS_DIR");
    // With the production requirement on and no witness, the store does not open.
    let e = open(&dir).err().map(|e| e.to_string()).unwrap_or_default();
    assert!(e.contains("freshness witness"), "{e}");
}
