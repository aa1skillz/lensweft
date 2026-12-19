//! End-to-end benchmark of the Option D prototype and the unchanged Format 4 baseline.
//!
//! seed-d  <dir> <n> <busy|spread> <small|large> <inorder|ooo>
//! seed-4  <dir> <n> <busy|spread> <small|large>
//! run-d   <dir> <pre:0|1000|2000> <cold|warm> <hash|full> <rep>   -> CSV line on stdout
//! run-4   <dir> <cold|warm> <rep>                                  -> CSV line on stdout
//! stats   <dir>                                                    -> storage breakdown
//! contend <seed> <idle|rotate|admit|verify|verify-snap> <secs> <workers> <label> -> R2-E samples
//! capacity <dir> <uniform|mixed> <pinned> <policy> <budget> <items>  -> R2-D CSV line
//!
//! Every timed figure is one real call of the prototype (start_epoch, admit_batch,
//! claim_next, prepare_employee_save) against a seeded directory, never a sum of parts.

use crate::trace;
use lensweft_journal::file_identity;
use lensweft_queue::format5::profile;
use lensweft_queue::format5::testkit::*;
use lensweft_queue::format5::*;
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const CAP: i64 = 2000;
/// Items written per seeding round; one rotation pass follows each round.
const ROUND: usize = 1000;

fn batch_size(n: usize, dist: &str) -> usize {
    match dist {
        "small" => 10,
        "large" => (n / 10).clamp(10, 1000),
        other => panic!("dist {other}"),
    }
}

fn target_for(busy: bool, id: &str, j: usize) -> String {
    if busy {
        id.to_string()
    } else {
        format!("other-{:012}", j % 100)
    }
}

/// Insert one synthetic batch through the D allocator (carried key first, then the
/// Format 4 rows). Unless `pending`, it is completed with Dot's history pattern.
/// Round 7 (R7-A/D): `F4D_SEED_ENTROPY=1` seeds history with realistic byte entropy
/// (random per-batch revision/profile hashes and source/request digests, random per-save
/// request digests and receipts, varied names, months and amounts) so that storage and
/// compression results are not flattered by the constant synthetic values. Off by default.
fn entropy() -> bool {
    std::env::var("F4D_SEED_ENTROPY").as_deref() == Ok("1")
}

fn insert_batch(tx: &Transaction<'_>, q: &str, target: &str, k: usize, lo: i64, pending: bool) {
    if entropy() {
        return insert_batch_entropy(tx, q, target, k, lo, pending);
    }
    tx.execute(
        "INSERT INTO d_batch_key (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,item_lo,item_hi,state)
         VALUES (?1,?2,'synthetic','seed',?1,zeroblob(32),zeroblob(32),?3,?4,?5,'active')",
        params![q, target, k as i64, lo, lo + k as i64 - 1],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO employee_batch_v1(queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count) VALUES(?1,?2,'synthetic','seed',?1,zeroblob(32),zeroblob(32),?3)",
        params![q, target, k as i64],
    )
    .unwrap();
    tx.execute(
        "WITH RECURSIVE seq(k) AS (SELECT 0 UNION ALL SELECT k+1 FROM seq WHERE k<?1-1)
         INSERT INTO employee_work_item_v1(id,queue_id,employee_id,name,start_month,amount,workflow_id,revision_hash,profile_hash)
         SELECT ?2+k,?3,printf('E%08d',?2+k),'Synthetic','01/2026','1.00','employee:v1',?4,?5 FROM seq",
        params![k as i64, lo, q, REV, PROF],
    )
    .unwrap();
    if !pending {
        complete(tx, lo, lo + k as i64 - 1);
    }
}

fn insert_batch_entropy(
    tx: &Transaction<'_>,
    q: &str,
    target: &str,
    k: usize,
    lo: i64,
    pending: bool,
) {
    let (rev, prof): (String, String) = tx
        .query_row(
            "SELECT lower(hex(randomblob(32))), lower(hex(randomblob(32)))",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    tx.execute(
        "INSERT INTO d_batch_key (queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count,item_lo,item_hi,state)
         VALUES (?1,?2,'synthetic','seed',?1,randomblob(32),randomblob(32),?3,?4,?5,'active')",
        params![q, target, k as i64, lo, lo + k as i64 - 1],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO employee_batch_v1(queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count)
         SELECT queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count FROM d_batch_key WHERE queue_id=?1",
        params![q],
    )
    .unwrap();
    tx.execute(
        "WITH RECURSIVE seq(k) AS (SELECT 0 UNION ALL SELECT k+1 FROM seq WHERE k<?1-1)
         INSERT INTO employee_work_item_v1(id,queue_id,employee_id,name,start_month,amount,workflow_id,revision_hash,profile_hash)
         SELECT ?2+k,?3,printf('E%08d',?2+k),
                printf('%s %s %s', json_extract('[\"Nguyen\",\"Tran\",\"Le\",\"Pham\",\"Hoang\",\"Vo\",\"Dang\",\"Bui\"]', printf('$[%d]', abs(random())%8)),
                       json_extract('[\"Van\",\"Thi\",\"Minh\",\"Thanh\",\"Quoc\",\"Thu\"]', printf('$[%d]', abs(random())%6)),
                       lower(hex(randomblob(3)))),
                printf('%02d/2026', 1+abs(random())%12),
                printf('%d.%02d', abs(random())%100000, abs(random())%100),
                'employee:v1',?4,?5 FROM seq",
        params![k as i64, lo, q, rev, prof],
    )
    .unwrap();
    if !pending {
        complete(tx, lo, lo + k as i64 - 1);
    }
}

/// Dot's probe history: every item succeeded and verified; every 200th item first
/// needed reconciliation, was retried unspent and succeeded in generation 2.
fn complete(tx: &Transaction<'_>, lo: i64, hi: i64) {
    const SQL: [&str; 8] = [
        "INSERT INTO employee_work_attempt_v1(item_id,generation,epoch,worker_incarnation,claimed_at_ms,expires_at_ms,state) SELECT id,1,'hist','seed',0,60000,'processing' FROM employee_work_item_v1 WHERE id BETWEEN ?1 AND ?2",
        "INSERT INTO employee_save_v1(item_id,generation,request_digest,target_file_id,receipt) SELECT i.id,1,zeroblob(32),b.target_file_id,printf('op2:%032x',i.id*2) FROM employee_work_item_v1 i JOIN employee_batch_v1 b USING(queue_id) WHERE i.id BETWEEN ?1 AND ?2",
        "UPDATE employee_work_attempt_v1 SET state='needs_reconciliation' WHERE item_id%200=0 AND item_id BETWEEN ?1 AND ?2",
        "INSERT INTO employee_resolution_v2(item_id,generation,operation_id,actor,prior_state,decision,evidence,reason) SELECT item_id,1,operation_id,'coordinator','needs_reconciliation','retry_unspent',receipt,'portable grant fenced before redemption' FROM employee_save_v1 JOIN employee_operation_v2 USING(item_id) WHERE item_id%200=0 AND item_id BETWEEN ?1 AND ?2",
        "INSERT INTO employee_work_attempt_v1(item_id,generation,epoch,worker_incarnation,claimed_at_ms,expires_at_ms,state) SELECT id,2,'hist','seed2',0,60000,'processing' FROM employee_work_item_v1 WHERE id%200=0 AND id BETWEEN ?1 AND ?2",
        "INSERT INTO employee_save_v1(item_id,generation,request_digest,target_file_id,receipt) SELECT i.id,2,zeroblob(32),b.target_file_id,printf('op2:%032x',i.id*2+1) FROM employee_work_item_v1 i JOIN employee_batch_v1 b USING(queue_id) WHERE i.id%200=0 AND i.id BETWEEN ?1 AND ?2",
        "UPDATE employee_save_v1 SET permit_spent_at=CURRENT_TIMESTAMP,target_record_id=item_id,verified_at=CURRENT_TIMESTAMP WHERE (item_id%200<>0 OR generation=2) AND item_id BETWEEN ?1 AND ?2",
        "UPDATE employee_work_attempt_v1 SET state='succeeded' WHERE state='processing' AND item_id BETWEEN ?1 AND ?2",
    ];
    for s in SQL {
        if entropy() {
            // R7: random request digest and receipt at insertion (saves are immutable).
            let s = s
                .replace("zeroblob(32)", "randomblob(32)")
                .replace(
                    "printf('op2:%032x',i.id*2)",
                    "'op2:'||lower(hex(randomblob(16)))",
                )
                .replace(
                    "printf('op2:%032x',i.id*2+1)",
                    "'op2:'||lower(hex(randomblob(16)))",
                );
            tx.execute(&s, params![lo, hi]).unwrap();
            continue;
        }
        tx.execute(s, params![lo, hi]).unwrap();
    }
}

fn add_records(target: &Path, src: &Path, ranges: &[(i64, i64)]) {
    if ranges.is_empty() {
        return;
    }
    let t = Connection::open(target).unwrap();
    t.execute("ATTACH DATABASE ? AS src", [src.to_str().unwrap()])
        .unwrap();
    let tx = t.unchecked_transaction().unwrap();
    for (lo, hi) in ranges {
        tx.execute(
            "INSERT INTO records SELECT i.id,i.employee_id,json_array(i.name,i.start_month,i.amount),s.receipt,o.operation_id
             FROM src.employee_save_v1 s JOIN src.employee_work_item_v1 i ON i.id=s.item_id JOIN src.employee_operation_v2 o USING(item_id)
             WHERE s.verified_at IS NOT NULL AND i.id BETWEEN ?1 AND ?2 ORDER BY i.id",
            params![lo, hi],
        )
        .unwrap();
    }
    tx.commit().unwrap();
}

fn seed_d(dir: &Path, n: usize, busy: bool, dist: &str, ooo: bool) {
    fs::create_dir_all(dir).unwrap();
    let target = dir.join("target.sqlite");
    let tid = make_target(&target);
    let qdir = dir.join("q");
    create(&qdir, "bench", CAP).unwrap();
    let mut db = open(&qdir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&qdir, &mut db, EpochCheck::HashOnly, None).unwrap();
    let k = batch_size(n, dist);
    let fill = ROUND.max(k);
    let mut rot = fs::File::create(dir.join("rotations.csv")).unwrap();
    writeln!(rot, "seq,batches,items,segment_B,journal_B,copy_us,seal_us,commit_us,total_us,active_items_before,ledger_us").unwrap();
    let mut late: Vec<(i64, i64)> = Vec::new();
    let (mut next, mut j, mut done) = (1i64, 0usize, 0usize);
    let t0 = Instant::now();
    while done < n || !late.is_empty() {
        let tx = Transaction::new_unchecked(&db, TransactionBehavior::Immediate).unwrap();
        // Out-of-order: batches left open in the previous round finish now, after later ones.
        let mut finished = Vec::new();
        for (lo, hi) in late.drain(..) {
            complete(&tx, lo, hi);
            finished.push((lo, hi));
        }
        let mut in_round = 0;
        // The final round stays in active as the terminal tail, so nothing in it is left open.
        let last_round = done + fill >= n;
        while in_round + k <= fill && done < n {
            let q = format!("hist{j:07}");
            let pending = ooo && j % 10 == 3 && !last_round;
            insert_batch(&tx, &q, &target_for(busy, &tid, j), k, next, pending);
            if pending {
                late.push((next, next + k as i64 - 1));
            } else {
                finished.push((next, next + k as i64 - 1));
            }
            next += k as i64;
            j += 1;
            in_round += k;
            done += k;
        }
        tx.commit().unwrap();
        if busy {
            add_records(&target, &active_path(&qdir), &finished);
        }
        if done >= n && late.is_empty() {
            break; // the last round stays in active, terminal and not yet rotated
        }
        let before = active_items(&db).unwrap();
        while let Some(r) = c.rotate(&mut db, CAP, Fault::None).unwrap() {
            writeln!(
                rot,
                "{},{},{},{},{},{},{},{},{},{},{}",
                r.seq,
                r.batches,
                r.items,
                r.bytes,
                r.journal_bytes,
                r.copy_us,
                r.seal_us,
                r.commit_us,
                r.total_us,
                before,
                r.ledger_us
            )
            .unwrap();
        }
        // R2-E: no-op unless the store was created with F4D_AUTOVACUUM=incremental.
        c.reclaim(&mut db, vacuum_step()).unwrap();
    }
    let active = active_items(&db).unwrap();
    // R4: closed the controlled way, so a lineage-profile seed is at rest (no -wal/-shm)
    // before it is copied for each run.
    close_store(db).unwrap();
    eprintln!(
        "seeded D n={n} busy={busy} dist={dist} ooo={ooo}: next_id={next} active={active} in {:?}",
        t0.elapsed()
    );
    fs::write(
        dir.join("meta.txt"),
        format!(
            "n={n}\nlayout={}\ndist={dist}\nbatch={k}\norder={}\n",
            if busy { "busy" } else { "spread" },
            if ooo { "ooo" } else { "inorder" }
        ),
    )
    .unwrap();
}

fn seed_4(dir: &Path, n: usize, busy: bool, dist: &str) {
    fs::create_dir_all(dir).unwrap();
    let target = dir.join("target.sqlite");
    let id = make_target(&target);
    let mut q = make_format4(&dir.join("queue.sqlite"));
    let _ = lensweft_queue::Coordinator::start_epoch(&mut q).unwrap();
    let k = batch_size(n, dist);
    let tx = q.transaction().unwrap();
    for j in 0..n / k {
        let h = format!("hist{j:07}");
        tx.execute("INSERT INTO employee_batch_v1(queue_id,target_file_id,process_id,intent_id,period_id,source_sha256,request_sha256,item_count) VALUES(?1,?2,'synthetic','seed',?1,zeroblob(32),zeroblob(32),?3)",
            params![h, target_for(busy, &id, j), k as i64]).unwrap();
        tx.execute("WITH RECURSIVE seq(k) AS (SELECT 1 UNION ALL SELECT k+1 FROM seq WHERE k<?1) INSERT INTO employee_work_item_v1(id,queue_id,employee_id,name,start_month,amount,workflow_id,revision_hash,profile_hash) SELECT ?2+k,?3,printf('E%08d',?2+k),'Synthetic','01/2026','1.00','employee:v1',?4,?5 FROM seq",
            params![k as i64, (j * k) as i64, h, REV, PROF]).unwrap();
    }
    complete(&tx, 1, n as i64);
    tx.commit().unwrap();
    drop(q);
    if busy {
        add_records(&target, &dir.join("queue.sqlite"), &[(1, n as i64)]);
    }
    fs::write(
        dir.join("meta.txt"),
        format!(
            "n={n}\nlayout={}\ndist={dist}\nbatch={k}\norder=inorder\n",
            if busy { "busy" } else { "spread" }
        ),
    )
    .unwrap();
}

/// R7-B: list every file of the run directory with its size, plus the WAL frame count
/// and the page counts of the active store (all pages, free pages, page size).
fn dir_list(run: &Path, tag: &str, db: &Connection) {
    let mut v = Vec::new();
    let mut stack = vec![run.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let md = e.metadata().unwrap();
            if md.is_dir() {
                stack.push(e.path());
            } else {
                let name = e
                    .path()
                    .strip_prefix(run)
                    .unwrap()
                    .to_string_lossy()
                    .to_string();
                let name = if name.starts_with("segments/") {
                    "segments/*".to_string()
                } else {
                    name
                };
                v.push((name, md.len()));
            }
        }
    }
    let mut agg: std::collections::BTreeMap<String, (u64, u64)> = Default::default();
    for (n, b) in v {
        let e = agg.entry(n).or_default();
        e.0 += 1;
        e.1 += b;
    }
    let pages: i64 = db
        .query_row("PRAGMA page_count", [], |r| r.get(0))
        .unwrap_or(-1);
    let free: i64 = db
        .query_row("PRAGMA freelist_count", [], |r| r.get(0))
        .unwrap_or(-1);
    let psize: i64 = db
        .query_row("PRAGMA page_size", [], |r| r.get(0))
        .unwrap_or(-1);
    for (n, (c, b)) in agg {
        eprintln!("dirlist,{tag},{n},{c},{b}");
    }
    // F4D_DIRCOPY=<dir>: copy the active store and its -wal as they are now, for offline
    // attribution of every WAL frame to its table or index (scripts/r7_wal_attrib.py).
    if let Ok(to) = std::env::var("F4D_DIRCOPY") {
        let to = Path::new(&to);
        fs::create_dir_all(to).unwrap();
        for f in ["active.sqlite", "active.sqlite-wal"] {
            let _ = fs::copy(run.join(f), to.join(f));
        }
    }
    eprintln!("dirlist,{tag},active_pages,{pages},{}", pages * psize);
    eprintln!("dirlist,{tag},active_free_pages,{free},{}", free * psize);
}

fn drop_cache(path: &Path) {
    #[cfg(unix)]
    if let Ok(f) = fs::File::open(path) {
        use std::os::unix::io::AsRawFd;
        let _ = f.sync_all();
        // SAFETY: plain advisory call on an open file descriptor.
        unsafe {
            libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_DONTNEED);
        }
    }
    // R2-F Windows port (NOT TESTED on Windows): flush, then open the file once with
    // FILE_FLAG_NO_BUFFERING, which makes the cache manager purge the file's cached
    // pages. Whether this evicts as fully as posix_fadvise is itself a check for Luna.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if let Ok(f) = fs::File::open(path) {
            let _ = f.sync_all();
        }
        const FILE_FLAG_NO_BUFFERING: u32 = 0x2000_0000;
        let _ = fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_NO_BUFFERING)
            .open(path);
    }
}

/// Flush the fresh copy first (as drop_cache does), so neither mode times the
/// write-back of the copy made for this run, then read the file into the page cache.
fn warm(path: &Path) {
    if let Ok(f) = fs::File::open(path) {
        let _ = f.sync_all();
    }
    let _ = fs::read(path);
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![active_path(dir)];
    // R8 (D30): the key archive is part of the store.
    if karch::archive_path(dir).exists() {
        v.push(karch::archive_path(dir));
    }
    if let Ok(rd) = fs::read_dir(segment_dir(dir)) {
        v.extend(rd.map(|e| e.unwrap().path()));
    }
    v
}

fn meta(seed: &Path) -> String {
    let m = fs::read_to_string(seed.join("meta.txt")).unwrap();
    m.lines()
        .map(|l| l.split_once('=').unwrap().1)
        .collect::<Vec<_>>()
        .join(",")
}

fn fresh_run(seed: &Path, tag: &str) -> PathBuf {
    let run = seed.join(format!("run-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&run);
    fs::create_dir_all(segment_dir(&run)).unwrap();
    fs::copy(active_path(&seed.join("q")), active_path(&run)).unwrap();
    copy_archive(&seed.join("q"), &run);
    for e in fs::read_dir(segment_dir(&seed.join("q"))).unwrap() {
        let e = e.unwrap();
        fs::hard_link(e.path(), segment_dir(&run).join(e.file_name())).unwrap();
    }
    run
}

fn cache_files(dir: &Path, cache: &str) {
    for f in files(dir) {
        if cache == "cold" {
            drop_cache(&f)
        } else {
            warm(&f)
        }
    }
}

/// Round 2 lane A cost: epoch verification modes on one seeded store (unchanged
/// between modes), then the same with keyed attestation + anchor, then one rotation
/// with and without per-append anchoring and attestation. Prints CSV rows
/// `meta,cache,rep,kind,mode,total_us,hash_us,key_audit_us,binding_us,attest_us,relational_us,segments,segment_B,extra`.
pub fn epoch_r2(seed: &Path, cache: &str, rep: &str) {
    let m = meta(seed);
    let row = |mode: &str, r: &EpochReport, wall: u128| {
        println!(
            "{m},{cache},{rep},epoch,{mode},{wall},{},{},{},{},{},{},{},ledger_us={}",
            r.hash_us,
            r.key_audit_us,
            r.binding_us,
            r.attest_us,
            r.relational_us,
            r.segments,
            r.segment_bytes,
            r.ledger_us
        )
    };
    let run = fresh_run(seed, "r2");
    let mut db = open(&run).unwrap();
    for (mode, check) in [
        ("hash", EpochCheck::HashOnly),
        ("bound", EpochCheck::Bound),
        ("full", EpochCheck::FullRelational),
    ] {
        drop(db);
        cache_files(&run, cache);
        db = open(&run).unwrap();
        let t = Instant::now();
        let (_c, r) = DCoordinator::start_epoch(&run, &mut db, check, None).unwrap();
        row(mode, &r, t.elapsed().as_micros());
    }
    let anchor_dir = seed.join(format!("anchor-{}", std::process::id()));
    let _ = fs::remove_dir_all(&anchor_dir);
    fs::create_dir_all(&anchor_dir).unwrap();
    let integrity = Integrity {
        anchor: Some(Anchor {
            path: anchor_dir.join("anchor.json"),
        }),
        anchor_every_append: true,
        attestor: Some(Attestor::new("bench-key", &[0x5a; 32])),
        ..Integrity::default()
    };
    let t = Instant::now();
    enroll_attestation(&run, &mut db, integrity.attestor.as_ref().unwrap()).unwrap();
    println!(
        "{m},{cache},{rep},enroll,full,{},0,0,0,0,0,0,0,",
        t.elapsed().as_micros()
    );
    for (mode, check) in [
        ("bound+key+anchor", EpochCheck::Bound),
        ("full+key+anchor", EpochCheck::FullRelational),
    ] {
        drop(db);
        cache_files(&run, cache);
        db = open(&run).unwrap();
        let t = Instant::now();
        let (_c, r) =
            DCoordinator::start_epoch_with(&run, &mut db, check, integrity.clone()).unwrap();
        row(mode, &r, t.elapsed().as_micros());
    }
    drop(db);
    fs::remove_dir_all(&run).unwrap();
    // One rotation of the terminal tail: plain vs integrity (anchor every append + MAC).
    for (mode, integ) in [("plain", Integrity::default()), ("key+anchor", integrity)] {
        let _ = fs::remove_file(anchor_dir.join("anchor.json"));
        let run = fresh_run(seed, "rot");
        let mut db = open(&run).unwrap();
        if let Some(a) = integ.attestor.as_ref() {
            enroll_attestation(&run, &mut db, a).unwrap();
        }
        let (c, _) =
            DCoordinator::start_epoch_with(&run, &mut db, EpochCheck::HashOnly, integ).unwrap();
        drop(c);
        drop(db);
        cache_files(&run, cache);
        let mut db = open(&run).unwrap();
        let (c, _) = DCoordinator::start_epoch_with(
            &run,
            &mut db,
            EpochCheck::HashOnly,
            Integrity {
                anchor: Some(Anchor {
                    path: anchor_dir.join("anchor.json"),
                }),
                anchor_every_append: mode != "plain",
                attestor: (mode != "plain").then(|| Attestor::new("bench-key", &[0x5a; 32])),
                ..Integrity::default()
            },
        )
        .unwrap();
        match c.rotate(&mut db, CAP, Fault::None).unwrap() {
            Some(r) => println!(
                "{m},{cache},{rep},rotate,{mode},{},0,0,0,0,0,0,{},items={};copy_us={};seal_us={};commit_us={};anchor_us={}",
                r.total_us, r.bytes, r.items, r.copy_us, r.seal_us, r.commit_us, r.anchor_us
            ),
            None => println!("{m},{cache},{rep},rotate,{mode},0,0,0,0,0,0,0,0,none"),
        }
        drop(c);
        drop(db);
        fs::remove_dir_all(&run).unwrap();
        let _ = fs::remove_file(anchor_dir.join("anchor.json"));
    }
    fs::remove_dir_all(&anchor_dir).unwrap();
}

/// R2-C attribution: the separable parts of one admission on a seeded store, timed
/// one by one (target observation, whole-active-store audit, expected ledger root by
/// carried-key scan and by packed summary). Prints `meta,cache,rep,part,us`.
pub fn admit_parts(seed: &Path, cache: &str, rep: &str) {
    let target = seed.join("target.sqlite");
    let tid = file_identity(&target).unwrap();
    let run = fresh_run(seed, "ap");
    let mut db = open(&run).unwrap();
    let _ = DCoordinator::start_epoch(&run, &mut db, EpochCheck::HashOnly, None).unwrap();
    drop(db);
    for f in files(&run).iter().chain(std::iter::once(&target)) {
        if cache == "cold" {
            drop_cache(f)
        } else {
            warm(f)
        }
    }
    let db = open(&run).unwrap();
    let m = meta(seed);
    let t = Instant::now();
    let obs = observe(&target, &tid);
    println!(
        "{m},{cache},{rep},observe_target,{}",
        t.elapsed().as_micros()
    );
    let t = Instant::now();
    let inc = incomplete(&db).unwrap();
    println!(
        "{m},{cache},{rep},active_store_audit,{}",
        t.elapsed().as_micros()
    );
    let t = Instant::now();
    let scan = expected_ledger(&db, &tid).unwrap();
    println!(
        "{m},{cache},{rep},expected_root_scan,{}",
        t.elapsed().as_micros()
    );
    let t = Instant::now();
    let sum = expected_ledger_summary(&db, &tid).unwrap();
    println!(
        "{m},{cache},{rep},expected_root_summary,{}",
        t.elapsed().as_micros()
    );
    assert!(
        !inc && obs == Some(scan) && scan == sum,
        "admit-parts consistency"
    );
    drop(db);
    let _ = fs::remove_dir_all(&run);
}

/// Round 3, R3-1 (E1): the two-phase start against the one-phase references on one
/// seeded store. Rows `meta,cache,rep,mode,phase2_us,phase1_us,copy_us,p1_hash_us,
/// p1_relational_us,hash_us,key_audit_us,binding_us,relational_us,prechecked,segments`.
/// `phase2_us` is the epoch transaction (write lock held); `phase1_us` runs without it.
/// R9 (D23): observation parts on a seeded target, content restored afterwards.
/// Rows `meta,rep,step,us,extra`: full, par, inc cold rebuild, cache save (bytes),
/// inc load (persisted, no change), inc after k appended rows, expected root scan.
pub fn obs_parts(seed: &Path, rep: &str) {
    use lensweft_queue::format5::obs::{
        install_target_journal, observe_par, ObsMode, Observer, Persist,
    };
    let target = seed.join("target.sqlite");
    let tid = file_identity(&target).unwrap();
    let m = meta(seed);
    let work = seed.join(format!("obsparts-{}", std::process::id()));
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).unwrap();
    let bak = work.join("target.bak");
    fs::copy(&target, &bak).unwrap();
    install_target_journal(&Connection::open(&target).unwrap()).unwrap();
    warm(&target);
    let row = |step: &str, t: Instant, extra: String| {
        println!("{m},{rep},{step},{},{extra}", t.elapsed().as_micros())
    };
    let t = Instant::now();
    let full = observe(&target, &tid);
    row("full", t, String::new());
    let t = Instant::now();
    let par = observe_par(&target, &tid);
    row("par", t, String::new());
    assert_eq!(full, par);
    let cdir = work.join("cache");
    let p = || Persist::new(&cdir, &[0x3c; 32]);
    let o = Observer::new(ObsMode::Inc).with_persist(p());
    let t = Instant::now();
    assert_eq!(o.observe(&target, &tid), full);
    row("inc_rebuild", t, String::new());
    let t = Instant::now();
    o.save().unwrap();
    let bytes: u64 = fs::read_dir(&cdir)
        .unwrap()
        .map(|e| e.unwrap().metadata().unwrap().len())
        .sum();
    row("inc_save", t, format!("bytes={bytes}"));
    drop(o);
    for k in [0usize, 10, 1000] {
        let tc = Connection::open(&target).unwrap();
        for i in 0..k {
            tc.execute(
                "INSERT INTO records(business_key,payload,receipt,operation_id) VALUES(?1,'[\"x\"]',?2,'[\"bench\",\"e\"]')",
                params![format!("b{i}"), format!("r{rep}-{k}-{i}")],
            )
            .unwrap();
        }
        drop(tc);
        let want = observe(&target, &tid);
        let o = Observer::new(ObsMode::Inc).with_persist(p());
        let t = Instant::now();
        let got = o.observe(&target, &tid);
        row(
            &format!("inc_load_plus_{k}"),
            t,
            format!(
                "slice_rows={}",
                o.stats
                    .slice_rows
                    .load(std::sync::atomic::Ordering::Relaxed)
            ),
        );
        assert_eq!(got, want);
        let t = Instant::now();
        let again = o.observe(&target, &tid);
        row(&format!("inc_memory_after_{k}"), t, String::new());
        assert_eq!(again, want);
    }
    let _ = fs::remove_file(target.with_extension("sqlite-journal"));
    fs::copy(&bak, &target).unwrap();
    fs::remove_dir_all(&work).unwrap();
}

pub fn epoch2(seed: &Path, cache: &str, rep: &str) {
    let m = meta(seed);
    let run = fresh_run(seed, "e2");
    let row = |mode: &str, wall: u128, pre: Option<&Precheck>, r: &EpochReport| {
        let (p1, cp, ph, pr) = pre.map_or((0, 0, 0, 0), |p| {
            (p.total_us, p.copy_us, p.hash_us, p.relational_us)
        });
        println!(
            "{m},{cache},{rep},{mode},{wall},{p1},{cp},{ph},{pr},{},{},{},{},{},{}",
            r.hash_us, r.key_audit_us, r.binding_us, r.relational_us, r.prechecked, r.segments
        );
    };
    for (mode, check) in [
        ("hash", EpochCheck::HashOnly),
        ("full", EpochCheck::FullRelational),
    ] {
        cache_files(&run, cache);
        let mut db = open(&run).unwrap();
        let t = Instant::now();
        let (_c, r) = DCoordinator::start_epoch(&run, &mut db, check, None).unwrap();
        row(mode, t.elapsed().as_micros(), None, &r);
    }
    for (sname, source) in [
        ("live", PrecheckSource::Live),
        ("copy", PrecheckSource::Copy),
    ] {
        cache_files(&run, cache);
        let db = open(&run).unwrap();
        let pre = precheck_epoch(&run, &db, source).unwrap();
        drop(db);
        for (bname, bind) in [
            ("rehash", PrecheckBind::Rehash),
            ("stamp", PrecheckBind::Stamp),
        ] {
            if cache == "cold" {
                cache_files(&run, cache);
            }
            let mut db = open(&run).unwrap();
            let t = Instant::now();
            let (_c, r) = DCoordinator::start_epoch_prechecked(
                &run,
                &mut db,
                &pre,
                bind,
                Integrity::default(),
            )
            .unwrap();
            assert!(!r.precheck_discarded && r.precheck_rejected == 0);
            row(
                &format!("2p-{sname}-{bname}"),
                t.elapsed().as_micros(),
                Some(&pre),
                &r,
            );
        }
    }
    let _ = fs::remove_dir_all(&run);
}

/// Round 3, R3-1 (E2): backup (with and without the full relational verification of the
/// staged copy) and restore of one seeded store. Rows `meta,rep,op,total_us,part1_us,
/// part2_us,part3_us,segments,bytes`: backup parts are snapshot, segments, verify;
/// restore parts are check, verify, stage.
pub fn backup_bench(seed: &Path, rep: &str) {
    let m = meta(seed);
    let run = fresh_run(seed, "bk");
    let db = open(&run).unwrap();
    for verify in [false, true] {
        let dest = seed.join(format!("bk-{}-{verify}", std::process::id()));
        let _ = fs::remove_dir_all(&dest);
        let r = backup_store(&run, &db, &dest, verify, BackupFault::None).unwrap();
        println!(
            "{m},{rep},backup_verify={verify},{},{},{},{},{},{}",
            r.total_us, r.snapshot_us, r.segments_us, r.verify_us, r.segments, r.bytes
        );
        if verify {
            let to = seed.join(format!("rs-{}", std::process::id()));
            let _ = fs::remove_dir_all(&to);
            let (_, rr) = restore_store(&dest, &to, RestoreFault::None).unwrap();
            println!(
                "{m},{rep},restore,{},{},{},{},{},{}",
                rr.total_us, rr.check_us, rr.verify_us, rr.stage_us, r.segments, r.bytes
            );
            let _ = fs::remove_dir_all(&to);
        }
        let _ = fs::remove_dir_all(&dest);
    }
    drop(db);
    let _ = fs::remove_dir_all(&run);
}

/// R2-B: full-history verification measured on its own (no epoch start).
pub fn verify_full(seed: &Path, cache: &str, rep: &str) {
    let run = fresh_run(seed, "vf");
    cache_files(&run, cache);
    let db = open(&run).unwrap();
    let t = Instant::now();
    let r = verify_history_full(&run, &db).unwrap();
    let us = t.elapsed().as_micros();
    drop(db);
    let _ = fs::remove_dir_all(&run);
    println!(
        "{},{cache},{rep},{us},{},{},{},{},{},{},{}",
        meta(seed),
        r.segments,
        r.segment_bytes,
        r.hash_us,
        r.key_audit_us,
        r.binding_us,
        r.ledger_us,
        r.relational_us
    );
}

/// R7-D: read_bytes of /proc/self/io (block-layer bytes fetched for this process).
fn proc_read_bytes() -> i64 {
    fs::read_to_string("/proc/self/io")
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| {
                    l.strip_prefix("read_bytes: ")
                        .map(|v| v.trim().parse().ok())
                })
                .flatten()
        })
        .unwrap_or(-1)
}

pub fn run_d(seed: &Path, pre: i64, cache: &str, epoch_mode: &str, rep: &str) {
    let target = seed.join("target.sqlite");
    let tid = file_identity(&target).unwrap();
    let run = seed.join(format!("run-{}", std::process::id()));
    let _ = fs::remove_dir_all(&run);
    fs::create_dir_all(segment_dir(&run)).unwrap();
    fs::copy(active_path(&seed.join("q")), active_path(&run)).unwrap();
    copy_archive(&seed.join("q"), &run);
    for e in fs::read_dir(segment_dir(&seed.join("q"))).unwrap() {
        let e = e.unwrap();
        fs::hard_link(e.path(), segment_dir(&run).join(e.file_name())).unwrap();
    }
    let anchor_file = seed.join(format!("anchor-{}.json", std::process::id()));
    // Shape the active store (not timed): pre=0 rotates the terminal tail away,
    // pre=2000 tops it up to the cap with open work on another target.
    {
        let mut db = open(&run).unwrap();
        let (c, _) = DCoordinator::start_epoch(&run, &mut db, EpochCheck::HashOnly, None).unwrap();
        let have = active_items(&db).unwrap();
        if pre == 0 {
            while c.rotate(&mut db, CAP, Fault::None).unwrap().is_some() {}
        } else if pre > have {
            let tx = Transaction::new_unchecked(&db, TransactionBehavior::Immediate).unwrap();
            let mut left = (pre - have) as usize;
            let mut f = 0;
            while left > 0 {
                let k = left.min(1000);
                let next: i64 = tx
                    .query_row("SELECT next_item_id FROM d_state", [], |r| r.get(0))
                    .unwrap();
                insert_batch(
                    &tx,
                    &format!("fill{f}"),
                    &format!("other-fill-{f}"),
                    k,
                    next,
                    true,
                );
                left -= k;
                f += 1;
            }
            tx.commit().unwrap();
        }
        if pre > 0 && have > pre {
            // Seal the oldest terminal items so exactly `pre` remain (batch granularity).
            c.rotate(&mut db, have - pre, Fault::None).unwrap();
        }
        if pre == 0 {
            assert_eq!(active_items(&db).unwrap(), 0, "pre shaping");
        }
        // R4: shaped store closed the controlled way, so the measured open starts at rest
        // under every profile (with F4D_LINEAGE=1 a plain drop would leave the -wal).
        close_store(db).unwrap();
    }
    let check = match epoch_mode {
        "full" => EpochCheck::FullRelational,
        "bound" => EpochCheck::Bound,
        "hash" => EpochCheck::HashOnly,
        other => panic!("unknown epoch mode {other} (hash, bound, full)"),
    };
    // R4-A3 candidate profile (F4D_ANCHOR_INTENT=1): every append and start anchored
    // through the write-ahead intent, missing anchor refused. Provisioned untimed; the
    // anchor file sits beside the run directory so it is not counted as store storage.
    let integrity = if anchor_intent_on() {
        let _ = fs::remove_file(&anchor_file);
        let anchor = Anchor {
            path: anchor_file.clone(),
        };
        let db = open(&run).unwrap();
        provision_anchor(&db, &anchor).unwrap();
        close_store(db).unwrap();
        Integrity {
            anchor: Some(anchor),
            anchor_every_append: true,
            anchor_missing: AnchorMissing::Refuse,
            anchor_intent: true,
            ..Integrity::default()
        }
    } else {
        Integrity::default()
    };
    // R9 (D23): F4D_OBS_JOURNAL=1 installs the lab target journal (content restored
    // afterwards, same file so the same identity); with F4D_OBS=inc|check a MAC key
    // and a cache directory beside the run (outside the queue directory) are set up
    // and one untimed observation writes the persisted cache, as a previous clean
    // close would have. Untimed.
    // The backup sits beside the run directory (like the anchor), so it is not
    // counted as store storage.
    let obs_bak = seed.join(format!("target.obsbak-{}", std::process::id()));
    let obs_dir = seed.join(format!("obscache-{}", std::process::id()));
    // The production profile (F4D_OBS=inc) needs the target journal, which a production
    // Format 5 target carries from `format5::initialize_target`; the seed's target is
    // a plain fixture, so the journal is installed here, untimed.
    let journal = std::env::var("F4D_OBS_JOURNAL").as_deref() == Ok("1")
        || matches!(
            profile::effective("F4D_OBS").as_deref(),
            Some("inc") | Some("check")
        );
    if journal {
        fs::copy(&target, &obs_bak).unwrap();
        lensweft_queue::format5::obs::install_target_journal(&Connection::open(&target).unwrap())
            .unwrap();
        let mode = lensweft_queue::format5::obs::ObsMode::from_env();
        // The persisted observation cache is lab only (D38) and not part of the
        // production profile: without it the first admission after the start observes
        // the target in full. F4D_OBS_PERSIST_LAB=1 restores the Round 9 lab setup.
        if std::env::var("F4D_OBS_PERSIST_LAB").as_deref() == Ok("1")
            && matches!(
                mode,
                lensweft_queue::format5::obs::ObsMode::Inc
                    | lensweft_queue::format5::obs::ObsMode::Check
            )
        {
            let _ = fs::remove_dir_all(&obs_dir);
            fs::create_dir_all(&obs_dir).unwrap();
            let key = obs_dir.with_extension("key");
            fs::write(&key, [0x3c; 32]).unwrap();
            std::env::set_var("F4D_OBS_CACHE", &obs_dir);
            std::env::set_var("F4D_OBS_KEY", &key);
            let t = Instant::now();
            let o = lensweft_queue::format5::obs::Observer::new(mode);
            assert!(o.observe(&target, &tid).is_some());
            drop(o);
            eprintln!(
                "obsprewarm,{},{pre},{cache},{rep},{}",
                meta(seed),
                t.elapsed().as_micros()
            );
        }
    }
    for f in files(&run).iter().chain(std::iter::once(&target)).chain(
        fs::read_dir(&obs_dir)
            .map(|rd| rd.map(|e| e.unwrap().path()).collect::<Vec<_>>())
            .unwrap_or_default()
            .iter(),
    ) {
        if cache == "cold" {
            drop_cache(f)
        } else {
            warm(f)
        }
    }
    let mut db = open(&run).unwrap();
    let active_before = active_items(&db).unwrap();
    let ap = active_path(&run);
    let ttag = format!("{},{pre},{cache},{epoch_mode},{rep}", meta(seed));
    let s = trace::snap(&ap);
    let io0 = proc_read_bytes();
    let t = Instant::now();
    let (c, report) = DCoordinator::start_epoch_with(&run, &mut db, check, integrity).unwrap();
    let el = t.elapsed();
    let epoch = el.as_micros();
    // R7-D: bytes this process fetched from storage during the epoch (/proc/self/io).
    if std::env::var("F4D_EPOCH_IO").as_deref() == Ok("1") {
        eprintln!("epochio,{ttag},{},{epoch}", proc_read_bytes() - io0);
    }
    trace::rec(&ttag, "epoch", s, el, &ap);
    let b = OwnedBatch::new("new", &tid, "new", rows("N", 1000, "2.00"));
    let s = trace::snap(&ap);
    let t = Instant::now();
    let (out, spooled) = b
        .with(|b| c.admit_batch_detail(&mut db, &target, b))
        .unwrap();
    let el = t.elapsed();
    let admit = el.as_micros();
    trace::rec(&ttag, "admit", s, el, &ap);
    assert!(
        matches!(out, BatchOutcome::Admitted(ref a) if a.len() == 1000 && a.iter().all(|v| v.inserted)),
        "{out:?}"
    );
    let (mut claim_us, mut prep_us) = (-1i128, -1i128);
    let mut pending = None;
    if !spooled {
        let s = trace::snap(&ap);
        let t = Instant::now();
        let claim = c
            .claim_next(&mut db, "new", "worker", 60_000)
            .unwrap()
            .unwrap();
        let el = t.elapsed();
        claim_us = el.as_micros() as i128;
        trace::rec(&ttag, "claim", s, el, &ap);
        let s = trace::snap(&ap);
        let t = Instant::now();
        let permit = c
            .prepare_employee_save(&mut db, &claim.lease, &target)
            .unwrap();
        let el = t.elapsed();
        prep_us = el.as_micros() as i128;
        trace::rec(&ttag, "prepare", s, el, &ap);
        pending = Some((claim.lease, permit));
    } else {
        assert!(c
            .claim_next(&mut db, "new", "worker", 60_000)
            .unwrap()
            .is_none());
    }
    let keys: i64 = db
        .query_row("SELECT count(*) FROM d_batch_key", [], |r| r.get(0))
        .unwrap();
    let active_after = active_items(&db).unwrap();
    let active_b = fs::metadata(active_path(&run)).unwrap().len();
    let dir_b = dir_bytes(&run).unwrap();
    // R7-B: per-file breakdown of the open directory after admission (stderr, opt-in).
    if std::env::var("F4D_DIRLIST").as_deref() == Ok("1") {
        dir_list(
            &run,
            &format!("{},{pre},{cache},{epoch_mode},{rep}", meta(seed)),
            &db,
        );
    }
    // Take the pending permit only when the wait harness will use it, so F4D_CYCLES
    // still sees it otherwise.
    if let Ok(path) = std::env::var("F4D_WAIT") {
        let (lease, permit) = pending.take().expect("F4D_WAIT needs a prepared claim");
        cycles_wait(
            &c,
            &mut db,
            &run,
            &target,
            lease,
            permit,
            &format!("{},{pre},{cache},{epoch_mode},{rep}", meta(seed)),
            Path::new(&path),
        );
    }
    if let (Some((lease, permit)), Ok(path)) = (pending, std::env::var("F4D_CYCLES")) {
        cycles(
            &c,
            &mut db,
            &run,
            &target,
            lease,
            permit,
            &format!("{},{pre},{cache},{epoch_mode},{rep}", meta(seed)),
            Path::new(&path),
        );
    }
    // R4-5: the store closed the controlled way (lineage rotation when F4D_LINEAGE=1),
    // so the directory is measured at rest as well as open (dir_b above).
    let t = Instant::now();
    close_store(db).unwrap();
    let close_us = t.elapsed().as_micros();
    let rest_b = dir_bytes(&run).unwrap();
    println!(
        "{},{pre},{cache},{epoch_mode},{rep},{epoch},{admit},{claim_us},{prep_us},{spooled},{active_before},{active_after},{},{},{},{},{},{},{keys},{active_b},{dir_b},{},{},{:?},{},{rest_b},{close_us}",
        meta(seed),
        report.segments,
        report.segment_bytes,
        report.hash_us,
        report.key_audit_us,
        report.relational_us,
        report.total_us,
        report.binding_us,
        report.attest_us,
        c.ledger_mode(),
        report.ledger_us
    );
    {
        let s = &c.observer().stats;
        let g = |a: &std::sync::atomic::AtomicU64| a.load(std::sync::atomic::Ordering::Relaxed);
        eprintln!(
            "obs,{},{pre},{cache},{epoch_mode},{rep},{:?},journal={journal},full={},inc={},cold={},change={},slice={},loaded={},rejected={},delta_rows={},slice_rows={},divergence={}",
            meta(seed),
            c.observer().mode,
            g(&s.full),
            g(&s.inc),
            g(&s.fallback_cold),
            g(&s.fallback_change),
            g(&s.fallback_slice),
            g(&s.loaded),
            g(&s.load_rejected),
            g(&s.delta_rows),
            g(&s.slice_rows),
            g(&s.check_divergence)
        );
    }
    drop(c);
    if journal {
        let _ = fs::remove_file(target.with_extension("sqlite-journal"));
        fs::copy(&obs_bak, &target).unwrap();
        let _ = fs::remove_file(&obs_bak);
        let _ = fs::remove_dir_all(&obs_dir);
        let _ = fs::remove_file(obs_dir.with_extension("key"));
    }
    fs::remove_dir_all(&run).unwrap();
    let _ = fs::remove_file(&anchor_file);
}

/// Sustained loop after the measured first decision: dispatch and verify it, then
/// 49 more claim/prepare/dispatch/verify cycles, with maintenance every 10 cycles.
/// The target's content is restored afterwards (same file, so the same identity).
#[allow(clippy::too_many_arguments)]
fn cycles(
    c: &DCoordinator,
    db: &mut Connection,
    run: &Path,
    target: &Path,
    lease: Lease,
    permit: DPermit,
    tag: &str,
    out: &Path,
) {
    let bak = run.join("target.bak");
    fs::copy(target, &bak).unwrap();
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out)
        .unwrap();
    let ap = active_path(run);
    let mut rec = |i: usize, op: &str, t: Instant, s: trace::Snap| {
        let el = t.elapsed();
        writeln!(log, "{tag},{i},{op},{}", el.as_micros()).unwrap();
        trace::rec(&format!("{tag},cycle{i}"), op, s, el, &ap);
    };
    let (mut lease, mut permit) = (lease, Some(permit));
    for i in 0..50 {
        if permit.is_none() {
            let s = trace::snap(&ap);
            let t = Instant::now();
            let claim = c.claim_next(db, "new", "worker", 60_000).unwrap().unwrap();
            rec(i, "claim", t, s);
            lease = claim.lease;
            let s = trace::snap(&ap);
            let t = Instant::now();
            permit = Some(c.prepare_employee_save(db, &lease, target).unwrap());
            rec(i, "prepare", t, s);
        }
        let s = trace::snap(&ap);
        let t = Instant::now();
        permit.take().unwrap().dispatch(c, db, target).unwrap();
        rec(i, "dispatch", t, s);
        let s = trace::snap(&ap);
        let t = Instant::now();
        let v = c.verify_employee_save(db, &lease, target).unwrap();
        rec(i, "verify", t, s);
        assert!(matches!(v, SaveOutcome::Verified { .. }));
        if i % 10 == 9 {
            let s = trace::snap(&ap);
            let t = Instant::now();
            c.maintain(db, CAP).unwrap();
            rec(i, "maintain", t, s);
        }
    }
    let _ = fs::remove_file(target.with_extension("sqlite-journal"));
    fs::copy(&bak, target).unwrap();
}

/// R5 (D18) arrival-to-completion harness (replaces the sustained loop when F4D_WAIT is
/// set). Same protocols as Seat 7's supplementary harnesses, on one coordinator thread:
/// `F4D_WAIT_BURST` unset or 1: 25 maintenances, one claim arriving 100 us after each
/// maintenance starts (nominal arrival, monotonic clock); `F4D_WAIT_BURST=8`: 8
/// maintenances, 8 claims arriving together, each claim prepared, dispatched and verified
/// before the next one (FIFO), the last one dispatched at the next maintenance.
/// `F4D_WAIT_MODE=serial`: `maintain`, then the claims. `yield`: `maintain_yielding`; at
/// each safe yield point the claims that have arrived are served (with their worker
/// steps), the rest after the maintenance. Rows: tag,i,j,mode,maintain_us,arrival_us,
/// queue_us,service_us,e2e_us,rotations,promotions,success,served_inside.
/// `F4D_WAIT_STEPS=1`: also prints the worker steps between burst claims (stderr WSTEP).
#[allow(clippy::too_many_arguments)]
fn cycles_wait(
    c: &DCoordinator,
    db: &mut Connection,
    run: &Path,
    target: &Path,
    lease: Lease,
    permit: DPermit,
    tag: &str,
    out: &Path,
) {
    struct Waiter<'a> {
        c: &'a DCoordinator,
        target: &'a Path,
        arrival: Instant,
        burst: usize,
        next: usize,
        lease: Lease,
        permit: Option<DPermit>,
        recs: Vec<(usize, Instant, Instant, bool, bool)>,
        steps: bool,
    }
    impl Waiter<'_> {
        fn serve(&mut self, db: &mut Connection, inside: bool) {
            if self.next == self.burst {
                return;
            }
            let now = Instant::now();
            if now < self.arrival {
                if inside {
                    return;
                }
                std::thread::sleep(self.arrival - now);
            }
            while self.next < self.burst {
                let j = self.next;
                let b = Instant::now();
                let got = self.c.claim_next(db, "new", "worker", 60_000).unwrap();
                let e = Instant::now();
                self.recs.push((j, b, e, got.is_some(), inside));
                self.lease = got.unwrap().lease;
                let permit = self
                    .c
                    .prepare_employee_save(db, &self.lease, self.target)
                    .unwrap();
                if j + 1 < self.burst {
                    let t0 = Instant::now();
                    permit.dispatch(self.c, db, self.target).unwrap();
                    let t1 = Instant::now();
                    assert!(matches!(
                        self.c
                            .verify_employee_save(db, &self.lease, self.target)
                            .unwrap(),
                        SaveOutcome::Verified { .. }
                    ));
                    if self.steps {
                        eprintln!(
                            "WSTEP,{j},prepare_us,{},dispatch_us,{},verify_us,{}",
                            (t0 - e).as_micros(),
                            (t1 - t0).as_micros(),
                            t1.elapsed().as_micros()
                        );
                    }
                } else {
                    self.permit = Some(permit);
                }
                self.next += 1;
            }
        }
    }
    let bak = run.join("target.bak");
    fs::copy(target, &bak).unwrap();
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(out)
        .unwrap();
    let yielding = std::env::var("F4D_WAIT_MODE").as_deref() == Ok("yield");
    let mode = if yielding { "yield" } else { "serial" };
    let burst: usize = std::env::var("F4D_WAIT_BURST")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    let rounds = if burst > 1 { 8 } else { 25 };
    let mut w = Waiter {
        c,
        target,
        arrival: Instant::now(),
        burst,
        next: burst,
        lease,
        permit: Some(permit),
        recs: Vec::new(),
        steps: std::env::var("F4D_WAIT_STEPS").is_ok(),
    };
    for i in 0..rounds {
        w.permit.take().unwrap().dispatch(c, db, target).unwrap();
        assert!(matches!(
            c.verify_employee_save(db, &w.lease, target).unwrap(),
            SaveOutcome::Verified { .. }
        ));
        let start = Instant::now();
        w.arrival = start + Duration::from_micros(100);
        w.next = 0;
        w.recs.clear();
        let (rot, prom) = if yielding {
            c.maintain_yielding(db, CAP, &mut |db| {
                w.serve(db, true);
                Ok(())
            })
            .unwrap()
        } else {
            c.maintain(db, CAP).unwrap()
        };
        let m_us = start.elapsed().as_micros();
        w.serve(db, false);
        for &(j, b, e, ok, inside) in &w.recs {
            writeln!(
                log,
                "{tag},{i},{j},{mode},{m_us},{},{},{},{},{rot},{prom},{ok},{inside}",
                (w.arrival - start).as_micros(),
                b.saturating_duration_since(w.arrival).as_micros(),
                (e - b).as_micros(),
                e.saturating_duration_since(w.arrival).as_micros(),
            )
            .unwrap();
        }
    }
    let _ = fs::remove_file(target.with_extension("sqlite-journal"));
    fs::copy(&bak, target).unwrap();
}

pub fn run_4(seed: &Path, cache: &str, rep: &str) {
    let target = seed.join("target.sqlite");
    let tid = file_identity(&target).unwrap();
    let f = seed.join(format!("run-{}.sqlite", std::process::id()));
    let base = fs::copy(seed.join("queue.sqlite"), &f).unwrap();
    for p in [&f, &target] {
        if cache == "cold" {
            drop_cache(p)
        } else {
            warm(p)
        }
    }
    let mut q = Connection::open(&f).unwrap();
    let t = Instant::now();
    let c = lensweft_queue::Coordinator::start_epoch(&mut q).unwrap();
    let epoch = t.elapsed().as_micros();
    let b = OwnedBatch::new("new", &tid, "new", rows("N", 1000, "2.00"));
    let t = Instant::now();
    let out = b.with(|b| c.admit_batch(&mut q, &target, b)).unwrap();
    let admit = t.elapsed().as_micros();
    assert!(
        matches!(out, BatchOutcome::Admitted(ref a) if a.len() == 1000 && a.iter().all(|v| v.inserted))
    );
    let t = Instant::now();
    let claim = c
        .claim_next(&mut q, "new", "worker", 60_000)
        .unwrap()
        .unwrap();
    let claim_us = t.elapsed().as_micros();
    let t = Instant::now();
    let _p = c
        .prepare_employee_save(&mut q, &claim.lease, &target)
        .unwrap();
    let prep = t.elapsed().as_micros();
    drop(q);
    println!(
        "{},{cache},{rep},{epoch},{admit},{claim_us},{prep},{base},{}",
        meta(seed),
        fs::metadata(&f).unwrap().len()
    );
    fs::remove_file(&f).unwrap();
}

/// Storage breakdown of a seeded D directory, including Format 5 metadata and indexes.
fn stats(seed: &Path) {
    let q = seed.join("q");
    let db = Connection::open(active_path(&q)).unwrap();
    let rows: Vec<(String, i64)> = db
        .prepare("SELECT name, sum(pgsize) FROM dbstat GROUP BY name ORDER BY 2 DESC")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    let page: i64 = db.query_row("PRAGMA page_size", [], |r| r.get(0)).unwrap();
    let pages: i64 = db.query_row("PRAGMA page_count", [], |r| r.get(0)).unwrap();
    let free: i64 = db
        .query_row("PRAGMA freelist_count", [], |r| r.get(0))
        .unwrap();
    let keys: i64 = db
        .query_row("SELECT count(*) FROM d_batch_key", [], |r| r.get(0))
        .unwrap();
    let segs: i64 = db
        .query_row("SELECT count(*) FROM d_segment", [], |r| r.get(0))
        .unwrap();
    let mut seg_bytes = 0u64;
    for e in fs::read_dir(segment_dir(&q)).unwrap() {
        seg_bytes += e.unwrap().metadata().unwrap().len();
    }
    let f5: i64 = rows
        .iter()
        .filter(|(n, _)| n.starts_with("d_") || n.starts_with("sqlite_autoindex_d_"))
        .map(|r| r.1)
        .sum();
    println!(
        "{},{},{free},{page},{segs},{seg_bytes},{keys},{f5},{}",
        meta(seed),
        pages * page,
        dir_bytes(&q).unwrap()
    );
    for (name, bytes) in rows {
        eprintln!("  {name},{bytes}");
    }
}

/// Open-backlog scenario (Steward point 4): admit `batches` open 1,000-item batches,
/// time each admission, time the epoch with the spool in place, then drain the first
/// two active batches through real claim/prepare/dispatch/verify and time the
/// rotation and each FIFO promotion that the freed capacity allows.
fn backlog(dir: &Path, batches: usize) {
    fs::create_dir_all(dir).unwrap();
    let target = dir.join("target.sqlite");
    let tid = make_target(&target);
    let qdir = dir.join("q");
    create(&qdir, "backlog", CAP).unwrap();
    let mut db = open(&qdir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&qdir, &mut db, EpochCheck::HashOnly, None).unwrap();
    println!("event,index,us,detail");
    for i in 0..batches {
        let b = OwnedBatch::new(
            &format!("b{i:04}"),
            &tid,
            &format!("p{i:04}"),
            rows(&format!("B{i:04}-"), 1000, "1.00"),
        );
        let t = Instant::now();
        let (out, spooled) = b
            .with(|b| c.admit_batch_detail(&mut db, &target, b))
            .unwrap();
        println!(
            "admit,{i},{},{}",
            t.elapsed().as_micros(),
            if spooled { "spooled" } else { "active" }
        );
        assert!(matches!(out, BatchOutcome::Admitted(_)));
    }
    println!(
        "size,0,0,active_B={};dir_B={};active_items={}",
        fs::metadata(active_path(&qdir)).unwrap().len(),
        dir_bytes(&qdir).unwrap(),
        active_items(&db).unwrap()
    );
    drop(c);
    for (mode, check) in [
        ("hash", EpochCheck::HashOnly),
        ("full", EpochCheck::FullRelational),
    ] {
        for f in files(&qdir) {
            warm(&f);
        }
        let t = Instant::now();
        let (_c, r) = DCoordinator::start_epoch(&qdir, &mut db, check, None).unwrap();
        println!(
            "epoch,{mode},{},segments={};segment_B={}",
            t.elapsed().as_micros(),
            r.segments,
            r.segment_bytes
        );
    }
    let (c, _) = DCoordinator::start_epoch(&qdir, &mut db, EpochCheck::HashOnly, None).unwrap();
    let mut done = 0;
    for q in ["b0000", "b0001"] {
        while let Some(claim) = c.claim_next(&mut db, q, "w", 60_000).unwrap() {
            let t = Instant::now();
            let p = c
                .prepare_employee_save(&mut db, &claim.lease, &target)
                .unwrap();
            p.dispatch(&c, &mut db, &target).unwrap();
            let v = c
                .verify_employee_save(&mut db, &claim.lease, &target)
                .unwrap();
            assert!(matches!(v, SaveOutcome::Verified { .. }));
            if done % 100 == 0 {
                println!(
                    "cycle,{done},{},prepare+dispatch+verify",
                    t.elapsed().as_micros()
                );
            }
            done += 1;
        }
    }
    loop {
        let t = Instant::now();
        match c.rotate(&mut db, CAP, Fault::None).unwrap() {
            Some(r) => println!(
                "rotate,{},{},items={};segment_B={}",
                r.seq,
                t.elapsed().as_micros(),
                r.items,
                r.bytes
            ),
            None => break,
        }
    }
    loop {
        let t = Instant::now();
        match c.promote(&mut db).unwrap() {
            Some(q) => println!(
                "promote,{q},{},active_items={}",
                t.elapsed().as_micros(),
                active_items(&db).unwrap()
            ),
            None => break,
        }
    }
    let claim = c
        .claim_next(&mut db, "b0002", "w", 60_000)
        .unwrap()
        .expect("promoted batch is claimable");
    let lo: i64 = db
        .query_row(
            "SELECT item_lo FROM d_batch_key WHERE queue_id='b0002'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        claim.lease.item_id, lo,
        "promoted batch keeps its spooled identity range"
    );
    println!("check,0,0,promoted b0002 claimable at its reserved item {lo}");
}

/// Round 2, lane R2-D: starvation and progress with pinned batches and an open backlog.
///
/// `capacity <dir> <uniform|mixed> <pinned 0..2> <policy> <budget items> <backlog items>`
///
/// Admits `pinned` 1,000-item batches on targets 0.., then the whole backlog (1,000-item
/// batches, or alternating 1,000/10 for `mixed`) round-robin over 20 targets, so later
/// batches sit in the spool. Then one item of every pinned batch is claimed and reported
/// uncertain (it now needs an operator; for the quarantine policies the operator also
/// quarantines that batch). Rounds then drain every active batch through real
/// claim/prepare/dispatch/verify and call `maintain` (rotate + promote), until the
/// budget is reached, all runnable work is done, or a round makes no progress (stall).
/// Prints one CSV line.
fn capacity_run(dir: &Path, shape: &str, pinned: usize, policy: &str, budget: usize, total: usize) {
    const TARGETS: usize = 20;
    let p = match policy {
        "fifo" => CapacityPolicy::default(),
        "pinned" => CapacityPolicy {
            pinned_cap: 2000,
            ..Default::default()
        },
        "bypass" => CapacityPolicy {
            max_bypass: 8,
            ..Default::default()
        },
        "pinned+bypass" => CapacityPolicy {
            pinned_cap: 2000,
            max_bypass: 8,
            ..Default::default()
        },
        "quarantine" => CapacityPolicy {
            quarantine_cap: 2000,
            ..Default::default()
        },
        "quarantine+bypass" => CapacityPolicy {
            max_bypass: 8,
            quarantine_cap: 2000,
            ..Default::default()
        },
        other => panic!("policy {other}"),
    };
    fs::create_dir_all(dir).unwrap();
    let mut paths = std::collections::HashMap::new();
    let ids: Vec<String> = (0..TARGETS)
        .map(|t| {
            let path = dir.join(format!("target{t:02}.sqlite"));
            let id = make_target(&path);
            paths.insert(id.clone(), path);
            id
        })
        .collect();
    let qdir = dir.join("q");
    create(&qdir, "capacity", CAP).unwrap();
    let mut db = open(&qdir).unwrap();
    let (c, _) = DCoordinator::start_epoch(&qdir, &mut db, EpochCheck::HashOnly, None).unwrap();
    c.set_capacity_policy(&mut db, p).unwrap();
    let setup = Instant::now();
    let admit = |q: String, t: usize, n: usize, db: &mut Connection| {
        let b = OwnedBatch::new(&q, &ids[t], &q, rows(&format!("{q}-"), n, "1.00"));
        let out = b.with(|b| c.admit_batch(db, &paths[&ids[t]], b)).unwrap();
        assert!(matches!(out, BatchOutcome::Admitted(_)), "{q}: {out:?}");
    };
    for k in 0..pinned {
        admit(format!("pin{k}"), k, 1000, &mut db);
    }
    let (mut items, mut i, mut runnable) = (0usize, 0usize, 0usize);
    while items < total {
        let n = if shape == "mixed" && i % 2 == 1 {
            10
        } else {
            1000
        };
        let t = i % TARGETS;
        admit(format!("b{i:05}"), t, n, &mut db);
        if t >= pinned {
            runnable += n;
        }
        items += n;
        i += 1;
    }
    for k in 0..pinned {
        let q = format!("pin{k}");
        let claim = c.claim_next(&mut db, &q, "w", 3_600_000).unwrap().unwrap();
        c.report_uncertain(&mut db, &claim.lease).unwrap();
        if p.quarantine_cap > 0 {
            c.quarantine_batch(&mut db, &q, "bench", "R2-D starvation bench")
                .unwrap();
        }
    }
    c.maintain(&mut db, CAP).unwrap();
    let setup_s = setup.elapsed().as_secs_f64();
    // R2-D fairness stress (lab switch): complete at most this many items per round, oldest
    // active batch first, so the spool head has to compete for partly freed capacity.
    // Unset = drain every active batch each round (the published R2-D runs).
    let per_round: usize = std::env::var("F4D_DRAIN_PER_ROUND")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    let drain = Instant::now();
    let (mut done, mut rounds, mut raw_max, mut counted_max, mut bypass_max) =
        (0usize, 0usize, 0i64, 0i64, 0i64);
    let (mut last_head, mut head_wait, mut head_wait_max) = (None::<String>, 0usize, 0usize);
    let outcome = 'outer: loop {
        rounds += 1;
        let active: Vec<(String, String)> = db
            .prepare("SELECT queue_id, target_file_id FROM d_batch_key WHERE state='active' ORDER BY item_lo")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut progressed = 0;
        'round: for (q, tid) in &active {
            let target = &paths[tid];
            while let Some(claim) = c.claim_next(&mut db, q, "w", 600_000).unwrap() {
                c.prepare_employee_save(&mut db, &claim.lease, target)
                    .unwrap()
                    .dispatch(&c, &mut db, target)
                    .unwrap();
                let v = c
                    .verify_employee_save(&mut db, &claim.lease, target)
                    .unwrap();
                assert!(matches!(v, SaveOutcome::Verified { .. }));
                done += 1;
                progressed += 1;
                if done >= budget {
                    break 'outer "budget";
                }
                if progressed >= per_round {
                    break 'round;
                }
            }
        }
        let occ = occupancy(&db).unwrap();
        raw_max = raw_max.max(occ.raw);
        counted_max = counted_max.max(occ.counted);
        let (rot, prom) = c.maintain(&mut db, CAP).unwrap();
        let occ = occupancy(&db).unwrap();
        raw_max = raw_max.max(occ.raw);
        counted_max = counted_max.max(occ.counted);
        // Head wait: items completed elsewhere while the same runnable batch stayed at
        // the spool head. A head on a pinned target waits for the operator, not starvation.
        let head = head_bypassed(&db).unwrap();
        if let Some((h, b)) = &head {
            bypass_max = bypass_max.max(*b);
            let tid: String = db
                .query_row(
                    "SELECT target_file_id FROM d_batch_key WHERE queue_id=?1",
                    [h],
                    |r| r.get(0),
                )
                .unwrap();
            let runnable_head = !target_pinned(&db, &tid).unwrap();
            if runnable_head && last_head.as_deref() == Some(h.as_str()) {
                head_wait += progressed;
            } else {
                head_wait = 0;
            }
            head_wait_max = head_wait_max.max(head_wait);
        }
        last_head = head.map(|h| h.0);
        if done >= runnable {
            break "complete";
        }
        if progressed == 0 && rot == 0 && prom == 0 {
            break "stall";
        }
    };
    let drain_s = drain.elapsed().as_secs_f64();
    let bound = CAP + p.pinned_cap + p.quarantine_cap;
    println!(
        "{shape},{pinned},{policy},{budget},{items},{runnable},{done},{},{rounds},{outcome},{raw_max},{counted_max},{bound},{},{head_wait_max},{bypass_max},{setup_s:.1},{drain_s:.1},{:.1}",
        runnable.saturating_sub(done),
        raw_max <= bound,
        done as f64 / drain_s.max(1e-9)
    );
}

/// Round 2, lane R2-E: real concurrent claim/prepare while the coordinator rotates,
/// admits or verifies history. `contend <seed> <scenario> <secs> <workers> <label>`.
///
/// Copies a seed-d directory (active file copied, segments hard-linked), starts an
/// epoch, rotates the terminal tail away and admits one 900-item batch per worker on
/// that worker's own fresh target. Then, for `secs` seconds, `workers` threads (one
/// connection each) run claim/prepare/dispatch/verify while one background thread
/// (its own connection) runs the scenario in a loop:
///   idle        nothing
///   rotate      inject two terminal 1,000-item batches (one writer transaction), rotate
///               until nothing is eligible, then reclaim() (a no-op without auto_vacuum)
///   admit       admit_batch of a 1,000-item batch on the seed's target (Busy: full
///               target observation), which goes to the spool
///   verify      verify_history_full on the live store
///   verify-snap verify_history_full_snapshot (copy, then verify the copy)
///   precheck-live / precheck-copy  Round 3 phase 1 (`precheck_epoch`) from that source
///   backup      Round 3 `backup_store` (no verification) into a scratch directory
/// Prints raw samples: label,scenario,thread,op,t_ms,us,ok. Errors are samples with ok=0.
pub fn contend(seed: &Path, scenario: &str, secs: u64, workers: usize, label: &str) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Barrier;
    // R2-E lab switch F4D_ROTATE_UNIT: most items per rotated segment (default CAP).
    let rotate_unit: i64 = std::env::var("F4D_ROTATE_UNIT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(CAP);
    let run = seed.join(format!("contend-{}", std::process::id()));
    let _ = fs::remove_dir_all(&run);
    fs::create_dir_all(segment_dir(&run)).unwrap();
    fs::copy(active_path(&seed.join("q")), active_path(&run)).unwrap();
    copy_archive(&seed.join("q"), &run);
    for e in fs::read_dir(segment_dir(&seed.join("q"))).unwrap() {
        let e = e.unwrap();
        fs::hard_link(e.path(), segment_dir(&run).join(e.file_name())).unwrap();
    }
    let busy_target = seed.join("target.sqlite");
    let busy_tid = file_identity(&busy_target).unwrap();
    let mut db = open(&run).unwrap();
    let (c, _) = DCoordinator::start_epoch(&run, &mut db, EpochCheck::HashOnly, None).unwrap();
    while c.rotate(&mut db, CAP, Fault::None).unwrap().is_some() {}
    c.reclaim(&mut db, vacuum_step()).unwrap();
    let mut wt = Vec::new();
    for w in 0..workers {
        let path = run.join(format!("worker{w}.sqlite"));
        let tid = make_target(&path);
        let q = format!("w{w}");
        let b = OwnedBatch::new(&q, &tid, &q, rows(&format!("{q}-"), 900, "1.00"));
        let out = b.with(|b| c.admit_batch(&mut db, &path, b)).unwrap();
        assert!(matches!(out, BatchOutcome::Admitted(_)), "{out:?}");
        wt.push((q, path));
    }
    drop(db);
    let stop = AtomicBool::new(false);
    let barrier = Barrier::new(workers + 2);
    let t0 = Instant::now();
    let out = std::sync::Mutex::new(Vec::<String>::new());
    let rec = |thread: &str, op: &str, start: Instant, ok: bool| {
        let line = format!(
            "{label},{scenario},{thread},{op},{},{},{}",
            start.duration_since(t0).as_millis(),
            start.elapsed().as_micros(),
            ok as u8
        );
        out.lock().unwrap().push(line);
    };
    let rec_step = |thread: &str, op: &str, us: u128| {
        let line = format!(
            "{label},{scenario},{thread},{op},{},{us},1",
            t0.elapsed().as_millis()
        );
        out.lock().unwrap().push(line);
    };
    std::thread::scope(|s| {
        for (w, (q, path)) in wt.iter().enumerate() {
            let (c, stop, barrier, rec, run) = (&c, &stop, &barrier, &rec, &run);
            s.spawn(move || {
                let name = format!("worker{w}");
                let mut db = open(run).unwrap();
                barrier.wait();
                while !stop.load(Ordering::Relaxed) {
                    let t = Instant::now();
                    let claim = match c.claim_next(&mut db, q, "w", 600_000) {
                        Ok(Some(cl)) => cl,
                        Ok(None) => break,
                        Err(e) => {
                            eprintln!("{name} claim: {e:?}");
                            rec(&name, "claim", t, false);
                            continue;
                        }
                    };
                    rec(&name, "claim", t, true);
                    let t = Instant::now();
                    let p = c.prepare_employee_save(&mut db, &claim.lease, path);
                    rec(&name, "prepare", t, p.is_ok());
                    let p = match p {
                        Ok(p) => p,
                        Err(e) => {
                            eprintln!("{name} prepare: {e:?}");
                            break;
                        }
                    };
                    let t = Instant::now();
                    let d = p.dispatch(c, &mut db, path);
                    rec(&name, "dispatch", t, d.is_ok());
                    let t = Instant::now();
                    let v = c.verify_employee_save(&mut db, &claim.lease, path);
                    rec(
                        &name,
                        "verify",
                        t,
                        matches!(v, Ok(SaveOutcome::Verified { .. })),
                    );
                    if let Err(e) = &d {
                        eprintln!("{name} dispatch: {e:?}");
                    }
                    if let Err(e) = &v {
                        eprintln!("{name} verify: {e:?}");
                    }
                    if d.is_err() || v.is_err() {
                        break;
                    }
                }
            });
        }
        {
            let (c, stop, barrier, rec, run, rec_step) =
                (&c, &stop, &barrier, &rec, &run, &rec_step);
            let (busy_target, busy_tid) = (&busy_target, &busy_tid);
            s.spawn(move || {
                let mut db = open(run).unwrap();
                barrier.wait();
                let mut i = 0;
                while !stop.load(Ordering::Relaxed) {
                    let t = Instant::now();
                    match scenario {
                        "idle" => {
                            std::thread::sleep(std::time::Duration::from_millis(50));
                            continue;
                        }
                        "rotate" => {
                            // Feed the active store the way finished work does: two terminal
                            // 1,000-item batches per pass (one writer transaction), then rotate
                            // until nothing is eligible, then reclaim free pages.
                            let tx =
                                Transaction::new_unchecked(&db, TransactionBehavior::Immediate);
                            let ok = tx.and_then(|tx| {
                                for k in 0..2 {
                                    let lo: i64 = tx.query_row(
                                        "SELECT next_item_id FROM d_state WHERE id=1",
                                        [],
                                        |r| r.get(0),
                                    )?;
                                    let q = format!("inj{i:05}x{k}");
                                    insert_batch(
                                        &tx,
                                        &q,
                                        &target_for(false, "", i * 2 + k),
                                        1000,
                                        lo,
                                        false,
                                    );
                                }
                                tx.commit()
                            });
                            if let Err(e) = &ok {
                                eprintln!("bg inject: {e:?}");
                            }
                            rec("bg", "inject", t, ok.is_ok());
                            loop {
                                let t = Instant::now();
                                let r = c.rotate(&mut db, rotate_unit, Fault::None);
                                if let Err(e) = &r {
                                    eprintln!("bg rotate: {e:?}");
                                }
                                let more = matches!(r, Ok(Some(_)));
                                if r.is_err() || more {
                                    rec("bg", "rotate", t, r.is_ok());
                                }
                                if !more {
                                    break;
                                }
                            }
                            let t = Instant::now();
                            match c.reclaim(&mut db, vacuum_step()) {
                                Ok(v) if v.steps > 0 => {
                                    rec("bg", "reclaim", t, true);
                                    // For these two rows the `us` column carries a count, not a time.
                                    rec_step("bg", "reclaim_steps", v.steps as u128);
                                    rec_step("bg", "reclaim_pages", v.pages as u128);
                                    rec_step("bg", "reclaim_step_max", v.max_step_us);
                                }
                                Ok(_) => {}
                                Err(e) => {
                                    eprintln!("bg reclaim: {e:?}");
                                    rec("bg", "reclaim", t, false);
                                }
                            }
                        }
                        "admit" => {
                            let q = format!("f{i:05}");
                            let b = OwnedBatch::new(
                                &q,
                                busy_tid,
                                &q,
                                rows(&format!("{q}-"), 1000, "1.00"),
                            );
                            let r = b.with(|b| c.admit_batch(&mut db, busy_target, b));
                            if !matches!(r, Ok(BatchOutcome::Admitted(_))) {
                                eprintln!("bg admit: {r:?}");
                            }
                            rec("bg", "admit", t, matches!(r, Ok(BatchOutcome::Admitted(_))));
                        }
                        "verify" => {
                            let r = verify_history_full(run, &db);
                            rec("bg", "verify_full", t, r.is_ok());
                        }
                        "verify-snap" => {
                            let r = verify_history_full_snapshot(run, &db);
                            rec("bg", "verify_snap", t, r.is_ok());
                        }
                        "backup" => {
                            // R3-1 (E2): backup without verification, in a loop.
                            let dest = run.join(format!("bk-{i}"));
                            let r = backup_store(run, &db, &dest, false, BackupFault::None);
                            if let Err(e) = &r {
                                eprintln!("bg backup: {e:?}");
                            }
                            rec("bg", "backup", t, r.is_ok());
                            let _ = fs::remove_dir_all(&dest);
                        }
                        "precheck-live" | "precheck-copy" => {
                            // R3-1 (E1): phase 1 of the two-phase start in a loop.
                            let source = if scenario == "precheck-live" {
                                PrecheckSource::Live
                            } else {
                                PrecheckSource::Copy
                            };
                            let r = precheck_epoch(run, &db, source);
                            if let Err(e) = &r {
                                eprintln!("bg precheck: {e:?}");
                            }
                            rec("bg", scenario, t, r.is_ok());
                        }
                        other => panic!("scenario {other}"),
                    }
                    i += 1;
                }
            });
        }
        barrier.wait();
        std::thread::sleep(std::time::Duration::from_secs(secs));
        stop.store(true, Ordering::Relaxed);
    });
    for l in out.into_inner().unwrap() {
        println!("{l}");
    }
    let _ = fs::remove_dir_all(&run);
}

/// Round 6 (R6-B): save-verification lookup on a copy of a target under one index variant.
/// Prints CSV-like lines: variant metrics, plan, and a digest of every verification result.
pub fn target_lookup(pristine: &Path, variant: &str, work: &Path, n: usize) {
    use sha2::{Digest, Sha256};
    fs::create_dir_all(work).unwrap();
    let path = work.join(format!("target-{variant}.sqlite"));
    let _ = fs::remove_file(&path);
    fs::copy(pristine, &path).unwrap();
    let ddl: &[&str] = match variant {
        "none" => &[],
        "d23" => &[
            "CREATE INDEX records_operation ON records(operation_id)",
            "CREATE INDEX records_receipt ON records(receipt)",
            "CREATE INDEX records_business_key ON records(business_key)",
        ],
        "partial" => &[
            "CREATE INDEX records_operation ON records(operation_id)",
            "CREATE INDEX records_receipt ON records(receipt)",
            "CREATE INDEX records_business_key_legacy ON records(business_key) WHERE operation_id IS NULL",
        ],
        "unique" => &[
            "CREATE UNIQUE INDEX records_operation ON records(operation_id)",
            "CREATE UNIQUE INDEX records_receipt ON records(receipt)",
            "CREATE INDEX records_business_key_legacy ON records(business_key) WHERE operation_id IS NULL",
        ],
        v => panic!("variant {v}"),
    };
    let size0 = fs::metadata(&path).unwrap().len();
    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "synchronous", "FULL").unwrap();
    let t = Instant::now();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    for d in ddl {
        db.execute_batch(d).unwrap();
    }
    db.execute_batch("COMMIT").unwrap();
    let ddl_us = t.elapsed().as_micros();
    let size1 = fs::metadata(&path).unwrap().len();
    let total: i64 = db
        .query_row("SELECT max(id) FROM records", [], |r| r.get(0))
        .unwrap();
    const OP_Q: &str = "SELECT MIN(id) FROM records
                     WHERE operation_id=?1 OR receipt=?2 OR (operation_id IS NULL AND business_key=?3)
                     HAVING count(*)=1 AND MIN(operation_id)=?1 AND MIN(receipt)=?2
                         AND MIN(business_key)=?3 AND MIN(payload)=?4";
    const LEGACY_Q: &str = "SELECT MIN(id) FROM records WHERE business_key = ?1 OR receipt = ?3
             HAVING COUNT(*) = 1 AND MIN(business_key) = ?1 AND MIN(payload) = ?2 AND MIN(receipt) = ?3";
    let plan = |q: &str| -> String {
        let mut st = db.prepare(&format!("EXPLAIN QUERY PLAN {q}")).unwrap();
        let args: Vec<&str> = ["a", "b", "c", "d"][..st.parameter_count()].to_vec();
        let rows: Vec<String> = st
            .query_map(rusqlite::params_from_iter(args), |r| r.get::<_, String>(3))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        rows.join(" | ")
    };
    println!("plan,{variant},operation,\"{}\"", plan(OP_Q));
    println!("plan,{variant},legacy,\"{}\"", plan(LEGACY_Q));
    // Deterministic sample of existing rows.
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut sample = Vec::with_capacity(n);
    for _ in 0..n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let id = 1 + (x % total as u64) as i64;
        let row: (String, String, String, Option<String>) = db
            .query_row(
                "SELECT business_key,payload,receipt,operation_id FROM records WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        sample.push(row);
    }
    let pct = |v: &mut Vec<f64>, p: f64| -> f64 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[((v.len() as f64 - 1.0) * p).round() as usize]
    };
    let mut digest = Sha256::new();
    // Production shape: a fresh read-only connection per verification, then the query.
    let mut open_q = Vec::with_capacity(n);
    let mut query_only = Vec::with_capacity(n);
    let mut legacy = Vec::with_capacity(n);
    let reader =
        Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    for (k, p, rc, op) in &sample {
        let op = op.as_deref().unwrap_or("");
        let t = Instant::now();
        let r =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let got: Option<i64> = r
            .query_row(OP_Q, params![op, rc, k, p], |r| r.get(0))
            .optional()
            .unwrap();
        open_q.push(t.elapsed().as_secs_f64() * 1e3);
        digest.update(got.unwrap_or(-1).to_be_bytes());
        let t = Instant::now();
        let got2: Option<i64> = reader
            .query_row(OP_Q, params![op, rc, k, p], |r| r.get(0))
            .optional()
            .unwrap();
        query_only.push(t.elapsed().as_secs_f64() * 1e3);
        assert_eq!(got, got2);
        let t = Instant::now();
        let got3: Option<i64> = reader
            .query_row(LEGACY_Q, params![k, p, rc], |r| r.get(0))
            .optional()
            .unwrap();
        legacy.push(t.elapsed().as_secs_f64() * 1e3);
        digest.update(got3.unwrap_or(-1).to_be_bytes());
    }
    drop(reader);
    // Ambiguity: a second row with the same receipt, and a legacy duplicate business key;
    // both must make the verification of the original row refuse (no unique match).
    let (k0, p0, r0, o0) = sample[0].clone();
    let dup_receipt = db.execute(
        "INSERT INTO records(business_key,payload,receipt,operation_id) VALUES('dup-key','[]',?1,'dup-op')",
        [&r0],
    );
    let amb1: Option<i64> = db
        .query_row(
            OP_Q,
            params![o0.as_deref().unwrap_or(""), r0, k0, p0],
            |r| r.get(0),
        )
        .optional()
        .unwrap();
    let (k1, p1, r1, _) = sample[1].clone();
    db.execute(
        "INSERT INTO records(business_key,payload,receipt,operation_id) VALUES(?1,'[]','legacy-receipt',NULL)",
        [&k1],
    )
    .unwrap();
    let amb2: Option<i64> = db
        .query_row(LEGACY_Q, params![k1, p1, r1], |r| r.get(0))
        .optional()
        .unwrap();
    println!(
        "ambiguity,{variant},dup_receipt_insert={},op_verify_after_dup={:?},legacy_verify_after_dup={:?}",
        if dup_receipt.is_ok() { "accepted" } else { "refused" },
        amb1,
        amb2
    );
    db.execute(
        "DELETE FROM records WHERE receipt='legacy-receipt' OR operation_id='dup-op'",
        [],
    )
    .unwrap();
    // Write path: one durable transaction per record, as a dispatch does.
    let mut ins = Vec::new();
    for i in 0..300 {
        let t = Instant::now();
        db.execute(
            "INSERT INTO records(business_key,payload,receipt,operation_id) VALUES(?1,'[\"n\",\"2026-01\",\"1.00\"]',?2,?3)",
            params![format!("w-{i}"), format!("w-receipt-{variant}-{i}"), format!("[\"W\",\"w-{i}\"]")],
        )
        .unwrap();
        ins.push(t.elapsed().as_secs_f64() * 1e3);
    }
    // Index maintenance without fsync: 20,000 rows in one transaction.
    let t = Instant::now();
    db.execute_batch("BEGIN").unwrap();
    {
        let mut st = db
            .prepare("INSERT INTO records(business_key,payload,receipt,operation_id) VALUES(?1,'[]',?2,?3)")
            .unwrap();
        for i in 0..20_000 {
            st.execute(params![
                format!("b-{i}"),
                format!("b-receipt-{variant}-{i}"),
                format!("[\"B\",\"b-{i}\"]")
            ])
            .unwrap();
        }
    }
    db.execute_batch("COMMIT").unwrap();
    let bulk_ms = t.elapsed().as_secs_f64() * 1e3;
    let size2 = fs::metadata(&path).unwrap().len();
    println!(
        "result,{variant},rows={total},ddl_ms={:.1},size_before={size0},size_after={size1},amplification_pct={:.2},verify_open_p50={:.3},verify_open_p95={:.3},verify_open_max={:.3},verify_query_p50={:.3},verify_query_p95={:.3},legacy_p50={:.3},legacy_p95={:.3},insert_p50={:.3},insert_p95={:.3},insert_max={:.3},bulk20k_ms={:.1},size_after_writes={size2},result_digest={}",
        ddl_us as f64 / 1e3,
        (size1 as f64 / size0 as f64 - 1.0) * 100.0,
        pct(&mut open_q, 0.5),
        pct(&mut open_q, 0.95),
        pct(&mut open_q, 1.0),
        pct(&mut query_only, 0.5),
        pct(&mut query_only, 0.95),
        pct(&mut legacy, 0.5),
        pct(&mut legacy, 0.95),
        pct(&mut ins, 0.5),
        pct(&mut ins, 0.95),
        pct(&mut ins, 1.0),
        bulk_ms,
        digest
            .finalize()
            .iter()
            .take(8)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    drop(db);
    let _ = fs::remove_file(&path);
}

/// Round 6 (R6-A): cost floor of reading every row and column of every history segment.
pub fn rel_floor(seed: &Path) {
    let mut files: Vec<PathBuf> = fs::read_dir(segment_dir(&seed.join("q")))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("history-")
        })
        .collect();
    files.sort();
    let tables = [
        "employee_work_item_v1",
        "employee_operation_v2",
        "employee_work_attempt_v1",
        "employee_save_v1",
        "employee_resolution_v2",
        "employee_batch_v1",
    ];
    let mut open_ns = 0u128;
    let mut per = vec![0u128; tables.len()];
    let mut rows_n = vec![0u64; tables.len()];
    let all = Instant::now();
    for f in &files {
        let t = Instant::now();
        let db =
            Connection::open_with_flags(f, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        db.execute_batch("BEGIN").unwrap();
        open_ns += t.elapsed().as_nanos();
        for (i, tb) in tables.iter().enumerate() {
            let t = Instant::now();
            let mut st = db.prepare(&format!("SELECT * FROM {tb}")).unwrap();
            let nc = st.column_count();
            let mut rows = st.query([]).unwrap();
            let mut acc = 0usize;
            while let Some(r) = rows.next().unwrap() {
                for c in 0..nc {
                    acc += match r.get_ref(c).unwrap() {
                        rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => {
                            b.len()
                        }
                        _ => 1,
                    };
                }
                rows_n[i] += 1;
            }
            std::hint::black_box(acc);
            per[i] += t.elapsed().as_nanos();
        }
    }
    println!(
        "segments={} total_us={} open_us={}",
        files.len(),
        all.elapsed().as_micros(),
        open_ns / 1000
    );
    for (i, tb) in tables.iter().enumerate() {
        println!("{tb},{},{}", rows_n[i], per[i] / 1000);
    }
}

pub fn main(args: &[String]) {
    let a = |i: usize| args[i].as_str();
    match a(1) {
        "epoch-r2" => epoch_r2(Path::new(a(2)), a(3), a(4)),
        "epoch2" => epoch2(Path::new(a(2)), a(3), a(4)),
        "backup" => backup_bench(Path::new(a(2)), a(3)),
        "target-lookup" => target_lookup(
            Path::new(a(2)),
            a(3),
            Path::new(a(4)),
            a(5).parse().unwrap(),
        ),
        "rel-floor" => rel_floor(Path::new(a(2))),
        "verify-full" => verify_full(Path::new(a(2)), a(3), a(4)),
        "admit-parts" => admit_parts(Path::new(a(2)), a(3), a(4)),
        "seed-d" => seed_d(
            Path::new(a(2)),
            a(3).parse().unwrap(),
            a(4) == "busy",
            a(5),
            a(6) == "ooo",
        ),
        "seed-4" => seed_4(Path::new(a(2)), a(3).parse().unwrap(), a(4) == "busy", a(5)),
        "obs-parts" => obs_parts(Path::new(a(2)), a(3)),
        "run-d" => run_d(Path::new(a(2)), a(3).parse().unwrap(), a(4), a(5), a(6)),
        "run-4" => run_4(Path::new(a(2)), a(3), a(4)),
        "stats" => stats(Path::new(a(2))),
        "backlog" => backlog(Path::new(a(2)), a(3).parse().unwrap()),
        "contend" => contend(
            Path::new(a(2)),
            a(3),
            a(4).parse().unwrap(),
            a(5).parse().unwrap(),
            a(6),
        ),
        "capacity" => capacity_run(
            Path::new(a(2)),
            a(3),
            a(4).parse().unwrap(),
            a(5),
            a(6).parse().unwrap(),
            a(7).parse().unwrap(),
        ),
        other => panic!("unknown command {other}"),
    }
}

/// Whether the write-ahead anchor intent is on under the current profile.
fn anchor_intent_on() -> bool {
    profile::effective("F4D_ANCHOR_INTENT").as_deref() == Some("1")
}
