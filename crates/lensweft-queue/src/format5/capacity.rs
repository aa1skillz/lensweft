//! Round 2 lane D (D-P1-1): active capacity with pinned work.
//!
//! v1 counted every active item against `active_cap` and promoted only the
//! oldest spooled batch. A batch that can never become terminal without an
//! operator (an unresolved reconciliation, or a save whose permit was never
//! verified and is not superseded by a successful retry) keeps its items in
//! the active store, so the spool head can wait forever (finding D-P1-1).
//!
//! Three proposals, all off by default (v1 behaviour), set per store in
//! `d_state` (Round 3; `d_capacity_policy` in Round 2):
//!
//! * bounded pinned capacity (`pinned_cap`): items of pinned batches stop
//!   counting against `active_cap`, up to `pinned_cap` items. The active store
//!   stays bounded by `active_cap + pinned_cap + quarantine_cap`.
//! * dependency-aware fairness (`max_bypass > 0`): when the spool head does not
//!   fit, a younger batch may be promoted if it fits, no older spooled batch has
//!   the same target and its target holds no pinned work. A runnable head is
//!   passed at most `max_bypass` times; then capacity is reserved for it. A head
//!   whose own target holds pinned work waits for the operator and is passed
//!   without counting.
//! * explicit capacity quarantine (`quarantine_cap`): an operator sets one
//!   pinned batch aside with a reason; its items stop counting, up to
//!   `quarantine_cap` items.
//!
//! None of them changes a row of work: no attempt is resolved, no permit is
//! spent or voided, no lease is ended, nothing is replayed. Pinned rows stay in
//! the active store, so target blocking, attention, history, lease and fencing
//! checks read exactly what they read in v1. Identities were reserved at
//! admission and do not depend on promotion order.

use super::DError;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::{BTreeMap, BTreeSet};

/// Lab knobs, persisted in `d_state` (Round 3; `d_capacity_policy` in Round 2). All zero = v1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CapacityPolicy {
    pub pinned_cap: i64,
    pub max_bypass: i64,
    pub quarantine_cap: i64,
}

impl CapacityPolicy {
    /// `F4D_CAPACITY=pinned=N,bypass=M,quarantine=Q` (lab only); missing keys are 0.
    pub fn from_env() -> Option<Self> {
        let s = super::profile::var("F4D_CAPACITY").ok()?;
        let mut p = Self::default();
        for kv in s.split(',').filter(|x| !x.is_empty()) {
            let (k, v) = kv.split_once('=')?;
            let v: i64 = v.parse().ok()?;
            match k {
                "pinned" => p.pinned_cap = v,
                "bypass" => p.max_bypass = v,
                "quarantine" => p.quarantine_cap = v,
                _ => return None,
            }
        }
        Some(p)
    }
}

pub fn capacity_policy(db: &Connection) -> rusqlite::Result<CapacityPolicy> {
    db.query_row(
        "SELECT pinned_cap, max_bypass, quarantine_cap FROM d_state WHERE id=1",
        [],
        |r| {
            Ok(CapacityPolicy {
                pinned_cap: r.get(0)?,
                max_bypass: r.get(1)?,
                quarantine_cap: r.get(2)?,
            })
        },
    )
}

pub(crate) fn write_policy(db: &Connection, p: CapacityPolicy) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE d_state SET pinned_cap=?1, max_bypass=?2, quarantine_cap=?3 WHERE id=1",
        params![p.pinned_cap, p.max_bypass, p.quarantine_cap],
    )?;
    Ok(())
}

/// A batch is pinned when one of its items needs an operator before the batch
/// can become terminal: an unresolved reconciliation, or a save whose permit is
/// unverified and not superseded by a successful (or permit-free abandoned)
/// retry. An attempt still `processing` is in flight, not pinned.
const PINNED_ITEM: &str = "
  SELECT 1 FROM employee_work_item_v1 i
  JOIN employee_work_attempt_v1 a ON a.item_id=i.id
  LEFT JOIN employee_save_v1 s USING(item_id,generation)
  LEFT JOIN employee_resolution_v2 r USING(item_id,generation)
  WHERE i.queue_id=b.queue_id AND a.state<>'processing' AND (
    (a.state='needs_reconciliation' AND r.decision IS NULL)
    OR (s.item_id IS NOT NULL AND s.verified_at IS NULL AND NOT EXISTS (
      SELECT 1 FROM employee_work_attempt_v1 successor
      LEFT JOIN employee_resolution_v2 decision USING(item_id,generation)
      WHERE successor.item_id=i.id AND successor.generation=2 AND r.decision='retry_unspent'
        AND (successor.state='succeeded' OR
             (successor.prepared=0 AND decision.decision='abandoned_unresolved')))))";

/// Pinned active batches: (queue id, target, item count).
pub fn pinned_batches(db: &Connection) -> rusqlite::Result<Vec<(String, String, i64)>> {
    let sql = format!(
        "SELECT b.queue_id, b.target_file_id, b.item_count FROM employee_batch_v1 b
         WHERE EXISTS ({PINNED_ITEM}) ORDER BY b.queue_id"
    );
    let mut stmt = db.prepare_cached(&sql)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect();
    rows
}

/// Active capacity as admission and promotion see it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Occupancy {
    pub cap: i64,
    /// Every active item (what v1 counted).
    pub raw: i64,
    /// Items of pinned batches not under quarantine.
    pub pinned: i64,
    /// Items of quarantined batches still in the active store.
    pub quarantined: i64,
    /// Items not counted against `cap`.
    pub exempt: i64,
    /// `raw - exempt`: compared with `cap`.
    pub counted: i64,
}

pub fn occupancy(db: &Connection) -> rusqlite::Result<Occupancy> {
    let p = capacity_policy(db)?;
    let (cap, raw): (i64, i64) = db.query_row(
        "SELECT active_cap, (SELECT count(*) FROM employee_work_item_v1) FROM d_state WHERE id=1",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let quarantined: i64 = db.query_row(
        "SELECT COALESCE(sum(b.item_count),0) FROM d_capacity_quarantine q
         JOIN employee_batch_v1 b USING(queue_id)",
        [],
        |r| r.get(0),
    )?;
    let pinned = if p.pinned_cap > 0 {
        pinned_batches(db)?
            .into_iter()
            .filter(|(q, _, _)| !is_quarantined(db, q).unwrap_or(false))
            .map(|(_, _, n)| n)
            .sum()
    } else {
        0
    };
    let exempt = quarantined + pinned.min(p.pinned_cap);
    Ok(Occupancy {
        cap,
        raw,
        pinned,
        quarantined,
        exempt,
        counted: raw - exempt,
    })
}

fn is_quarantined(db: &Connection, queue: &str) -> rusqlite::Result<bool> {
    db.prepare_cached("SELECT 1 FROM d_capacity_quarantine WHERE queue_id=?1")?
        .exists([queue])
}

/// Does any pinned batch sit on this target?
pub fn target_pinned(db: &Connection, target: &str) -> rusqlite::Result<bool> {
    let sql = format!(
        "SELECT 1 FROM employee_batch_v1 b WHERE b.target_file_id=?1 AND EXISTS ({PINNED_ITEM})"
    );
    db.prepare_cached(&sql)?.exists([target])
}

/// How far promotion looked past the spool head in Round 2 (`LIMIT 256`).
pub const BYPASS_WINDOW: usize = 256;

/// Round 3 candidate lookahead bound (R3-5): 4096 spooled rows including the head.
/// Measured on this host: about 0.5 us per blocked row inside the promotion writer
/// transaction, so about 2 ms at the bound; an unbounded scan behind a 20,000-row
/// blocked prefix took 13 ms median, close to the 15 ms claim budget.
pub const BYPASS_WINDOW_R3: usize = 4096;

/// Round 3 (R3-5) lookahead bound, in spooled rows seen including the head.
///
/// `F4D_BYPASS_WINDOW` selects it in the lab: a number is a hard bound (`256` is the R2
/// behaviour); `0` or `unbounded` scans the whole spool. Rows whose target already has
/// an older spooled batch cost one set lookup and no query, so the scan is linear in
/// the blocked prefix. Default: `BYPASS_WINDOW_R3`. When the bound stops the scan,
/// the decision is `Wait { lookahead_exhausted: true }`, never a silent wait.
pub fn bypass_window() -> Option<usize> {
    match super::profile::var("F4D_BYPASS_WINDOW").ok().as_deref() {
        None => Some(BYPASS_WINDOW_R3),
        Some("0") | Some("unbounded") => None,
        Some(v) => Some(v.parse().unwrap_or(BYPASS_WINDOW_R3).max(1)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpoolEntry {
    pub queue_id: String,
    pub item_lo: i64,
    pub items: i64,
    pub target: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice {
    /// Promote the head (v1 behaviour when it fits).
    Head(SpoolEntry),
    /// Promote a younger batch; the head was passed (and counted when runnable).
    Bypass {
        chosen: SpoolEntry,
        head: SpoolEntry,
        counted: bool,
    },
    /// Nothing fits, or capacity is reserved for a head that reached `max_bypass`.
    /// `lookahead_exhausted` is set when the scan stopped at the lookahead bound with
    /// spooled rows left unseen: a runnable batch may exist beyond it (R3-5).
    Wait {
        reserved_for_head: bool,
        lookahead_exhausted: bool,
    },
}

fn spool_window(db: &Connection, limit: usize) -> rusqlite::Result<Vec<SpoolEntry>> {
    let mut stmt = db.prepare_cached(
        "SELECT queue_id, item_lo, item_count, target_file_id FROM d_batch_key INDEXED BY d_batch_key_state
         WHERE state='spooled' ORDER BY segment_seq, item_lo LIMIT ?1",
    )?;
    let rows = stmt
        .query_map([limit as i64], |r| {
            Ok(SpoolEntry {
                queue_id: r.get(0)?,
                item_lo: r.get(1)?,
                items: r.get(2)?,
                target: r.get(3)?,
            })
        })?
        .collect();
    rows
}

/// Which spooled batch to promote next under the store's policy.
pub fn choose_promotion(db: &Connection) -> Result<Choice, DError> {
    let p = capacity_policy(db)?;
    let occ = occupancy(db)?;
    let room = occ.cap - occ.counted;
    let window = spool_window(db, 1)?;
    let Some(head) = window.first().cloned() else {
        return Ok(Choice::Wait {
            reserved_for_head: false,
            lookahead_exhausted: false,
        });
    };
    if p.max_bypass == 0 {
        return Ok(if head.items <= room {
            Choice::Head(head)
        } else {
            Choice::Wait {
                reserved_for_head: false,
                lookahead_exhausted: false,
            }
        });
    }
    let mut pinned_target: BTreeMap<String, bool> = BTreeMap::new();
    let mut pinned = |t: &str| -> rusqlite::Result<bool> {
        if let Some(v) = pinned_target.get(t) {
            return Ok(*v);
        }
        let v = target_pinned(db, t)?;
        pinned_target.insert(t.to_owned(), v);
        Ok(v)
    };
    let head_waits_for_operator = pinned(&head.target)?;
    if head.items <= room && !head_waits_for_operator {
        return Ok(Choice::Head(head));
    }
    let bypassed = bypass_count(db, &head.queue_id)?;
    if !head_waits_for_operator && bypassed >= p.max_bypass {
        return Ok(Choice::Wait {
            reserved_for_head: true,
            lookahead_exhausted: false,
        });
    }
    let mut older_targets: BTreeSet<String> = BTreeSet::new();
    older_targets.insert(head.target.clone());
    let bound = bypass_window();
    let mut stmt = db.prepare_cached(
        "SELECT queue_id, item_lo, item_count, target_file_id FROM d_batch_key INDEXED BY d_batch_key_state
         WHERE state='spooled' ORDER BY segment_seq, item_lo",
    )?;
    let mut rows = stmt.query([])?;
    rows.next()?; // the head
    let mut scanned = 0usize;
    while let Some(r) = rows.next()? {
        // The bound counts rows including the head, as the R2 `LIMIT 256` window did.
        if bound.is_some_and(|b| scanned + 1 >= b) {
            return Ok(Choice::Wait {
                reserved_for_head: false,
                lookahead_exhausted: true,
            });
        }
        scanned += 1;
        let target: String = r.get(3)?;
        if older_targets.contains(&target) {
            continue; // an older spooled batch of this target goes first
        }
        let items: i64 = r.get(2)?;
        if items <= room && !pinned(&target)? {
            return Ok(Choice::Bypass {
                chosen: SpoolEntry {
                    queue_id: r.get(0)?,
                    item_lo: r.get(1)?,
                    items,
                    target,
                },
                head: head.clone(),
                counted: !head_waits_for_operator,
            });
        }
        older_targets.insert(target);
    }
    Ok(Choice::Wait {
        reserved_for_head: false,
        lookahead_exhausted: false,
    })
}

fn bypass_count(db: &Connection, head: &str) -> rusqlite::Result<i64> {
    Ok(db
        .query_row(
            "SELECT head_queue_id, head_bypassed FROM d_state WHERE id=1 AND head_queue_id IS NOT NULL",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?
        .filter(|(q, _)| q == head)
        .map_or(0, |(_, n)| n))
}

/// Record the promotion decision (inside the promotion transaction).
pub(crate) fn record_choice(db: &Connection, c: &Choice) -> rusqlite::Result<()> {
    match c {
        Choice::Head(_) => {
            db.execute(
                "UPDATE d_state SET head_queue_id=NULL, head_bypassed=NULL WHERE id=1",
                [],
            )?;
        }
        Choice::Bypass {
            head,
            counted: true,
            ..
        } => {
            let n = bypass_count(db, &head.queue_id)? + 1;
            db.execute(
                "UPDATE d_state SET head_queue_id=?1, head_bypassed=?2 WHERE id=1",
                params![head.queue_id, n],
            )?;
        }
        _ => {}
    }
    Ok(())
}

/// Bypass count of the current spool head (0 when none is recorded for it).
pub fn head_bypassed(db: &Connection) -> rusqlite::Result<Option<(String, i64)>> {
    let head = spool_window(db, 1)?.into_iter().next();
    Ok(match head {
        Some(h) => {
            let n = bypass_count(db, &h.queue_id)?;
            Some((h.queue_id, n))
        }
        None => None,
    })
}

/// Validate and record an explicit capacity quarantine (inside a write transaction).
pub(crate) fn quarantine_rows(
    db: &Connection,
    queue: &str,
    operator: &str,
    reason: &str,
    now_ms: i64,
    lease_live: impl Fn(&str, i64) -> bool,
) -> Result<i64, DError> {
    let refuse = |m: &str| Err(DError::Capacity(format!("{queue}: {m}")));
    if operator.is_empty() || operator.len() > 128 || reason.is_empty() || reason.len() > 512 {
        return refuse("operator and reason are required");
    }
    let p = capacity_policy(db)?;
    let Some(n) = db
        .query_row(
            "SELECT b.item_count FROM employee_batch_v1 b JOIN d_batch_key k USING(queue_id)
             WHERE b.queue_id=?1 AND k.state='active'",
            [queue],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    else {
        return refuse("not an active batch");
    };
    if is_quarantined(db, queue)? {
        return refuse("already quarantined");
    }
    if !pinned_batches(db)?.iter().any(|(q, _, _)| q == queue) {
        return refuse("batch is not pinned (no operator-needed work)");
    }
    // A live lease belongs to a worker: never take capacity from under it.
    let mut stmt = db.prepare(
        "SELECT a.epoch, a.expires_at_ms FROM employee_work_attempt_v1 a JOIN employee_work_item_v1 i ON i.id=a.item_id
         WHERE i.queue_id=?1 AND a.state='processing'",
    )?;
    let live = stmt
        .query_map([queue], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .any(|(epoch, exp)| lease_live(&epoch, exp));
    if live {
        return refuse("a lease on this batch is still live");
    }
    let used: i64 = db.query_row(
        "SELECT COALESCE(sum(b.item_count),0) FROM d_capacity_quarantine q JOIN employee_batch_v1 b USING(queue_id)",
        [],
        |r| r.get(0),
    )?;
    if used + n > p.quarantine_cap {
        return refuse("quarantine budget exceeded");
    }
    db.execute(
        "INSERT INTO d_capacity_quarantine VALUES (?1, ?2, ?3, ?4, ?5)",
        params![queue, n, operator, reason, now_ms],
    )?;
    Ok(n)
}

/// Explicit quarantines currently in force: (queue id, items, operator, reason).
pub fn capacity_quarantines(
    db: &Connection,
) -> rusqlite::Result<Vec<(String, i64, String, String)>> {
    let mut stmt = db.prepare(
        "SELECT queue_id, item_count, operator, reason FROM d_capacity_quarantine ORDER BY queue_id",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect();
    rows
}
