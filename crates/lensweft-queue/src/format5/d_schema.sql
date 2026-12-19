-- EXPERIMENTAL Format 5 (Option D test-lab). Applied after the verbatim Format 4
-- schema.sql + batch.sql. Production builds refuse this file (user_version 5).

-- Rotation is the only writer allowed to move retained rows out of the active store.
DROP TRIGGER batch_no_delete;
DROP TRIGGER batch_no_item_delete;
DROP TRIGGER batch_keep_attempt;
DROP TRIGGER batch_keep_save;
DROP TRIGGER batch_keep_resolution;
DROP TRIGGER batch_keep_operation;
CREATE TRIGGER batch_no_delete BEFORE DELETE ON employee_batch_v1 WHEN d_rotation()=0
BEGIN SELECT RAISE(ABORT, 'retained batch'); END;
CREATE TRIGGER batch_no_item_delete BEFORE DELETE ON employee_work_item_v1 WHEN d_rotation()=0
BEGIN SELECT RAISE(ABORT, 'retained batch member'); END;
CREATE TRIGGER batch_keep_attempt BEFORE DELETE ON employee_work_attempt_v1 WHEN d_rotation()=0
BEGIN SELECT RAISE(ABORT, 'retained attempt'); END;
CREATE TRIGGER batch_keep_save BEFORE DELETE ON employee_save_v1 WHEN d_rotation()=0
BEGIN SELECT RAISE(ABORT, 'retained permit'); END;
CREATE TRIGGER batch_keep_resolution BEFORE DELETE ON employee_resolution_v2 WHEN d_rotation()=0
BEGIN SELECT RAISE(ABORT, 'retained resolution'); END;
CREATE TRIGGER batch_keep_operation BEFORE DELETE ON employee_operation_v2 WHEN d_rotation()=0
BEGIN SELECT RAISE(ABORT, 'retained operation'); END;

-- Round 3 (R3-2): one singleton row replaces d_identity, d_alloc, d_attest,
-- d_verify_cursor, d_capacity_policy and d_spool_head (five fewer B-tree root pages).
-- The row is inserted by create(). Rules kept from Round 2: identity and the ledger
-- choice are fixed; the allocator and the epoch counter never move backwards; the row
-- is never deleted; an attestation, once written, is never cleared.
CREATE TABLE d_state (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    logical_queue TEXT NOT NULL,
    active_cap INTEGER NOT NULL CHECK (active_cap BETWEEN 1 AND 1000000),
    ledger_summary INTEGER NOT NULL CHECK (ledger_summary IN (0, 1)),
    next_item_id INTEGER NOT NULL CHECK (next_item_id >= 1),
    epoch_counter INTEGER NOT NULL CHECK (epoch_counter >= 0),
    pinned_cap INTEGER NOT NULL DEFAULT 0 CHECK (pinned_cap BETWEEN 0 AND 1000000),
    max_bypass INTEGER NOT NULL DEFAULT 0 CHECK (max_bypass BETWEEN 0 AND 1000000),
    quarantine_cap INTEGER NOT NULL DEFAULT 0 CHECK (quarantine_cap BETWEEN 0 AND 1000000),
    head_queue_id TEXT,
    head_bypassed INTEGER CHECK (head_bypassed >= 0),
    verify_through INTEGER CHECK (verify_through >= 0),
    anchor_pending INTEGER NOT NULL DEFAULT 0 CHECK (anchor_pending IN (0, 1)),
    lineage BLOB CHECK (lineage IS NULL OR length(lineage) = 16),
    -- R5 (R-L1 closure): the lineage generation this state was written under, and
    -- whether a lineage rotation is between its steps A and C (writers wait).
    lineage_gen INTEGER NOT NULL DEFAULT 0 CHECK (lineage_gen >= 0),
    lineage_rotating INTEGER NOT NULL DEFAULT 0 CHECK (lineage_rotating IN (0, 1)),
    attest_key_id TEXT,
    attest_epoch INTEGER,
    attest_segments INTEGER,
    attest_head BLOB CHECK (length(attest_head) = 32),
    attest_mac BLOB CHECK (length(attest_mac) = 32),
    CHECK ((head_queue_id IS NULL) = (head_bypassed IS NULL)),
    CHECK ((attest_mac IS NULL) = (attest_key_id IS NULL) AND (attest_mac IS NULL) = (attest_epoch IS NULL)
       AND (attest_mac IS NULL) = (attest_segments IS NULL) AND (attest_mac IS NULL) = (attest_head IS NULL))
) STRICT;
-- R4-2: lineage nonce of the main file. Alone on its own page; changed only by a
-- lineage rotation (rotate_lineage). See lib.rs, "R4-2 lineage binding".
CREATE TABLE d_lineage (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    nonce BLOB NOT NULL CHECK (length(nonce) = 16)
) STRICT;
-- R5 (R-L1 closure): lineage generation of the main file. Alone on its own page;
-- changed only by step A of a lineage rotation, never by step C, so a -wal that
-- carries step C cannot also carry the generation it is checked against.
CREATE TABLE d_gen (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    g INTEGER NOT NULL CHECK (g >= 0)
) STRICT;
CREATE TRIGGER d_gen_monotonic BEFORE UPDATE ON d_gen
WHEN NEW.g < OLD.g OR NEW.id <> OLD.id
BEGIN SELECT RAISE(ABORT, 'lineage generation moved backwards'); END;
CREATE TRIGGER d_gen_keep BEFORE DELETE ON d_gen
BEGIN SELECT RAISE(ABORT, 'lineage generation retained'); END;
CREATE TRIGGER d_state_identity BEFORE UPDATE ON d_state
WHEN NEW.id <> OLD.id OR NEW.logical_queue <> OLD.logical_queue OR NEW.active_cap <> OLD.active_cap
  OR NEW.ledger_summary <> OLD.ledger_summary
BEGIN SELECT RAISE(ABORT, 'identity is fixed'); END;
CREATE TRIGGER d_state_monotonic BEFORE UPDATE ON d_state
WHEN NEW.next_item_id < OLD.next_item_id OR NEW.epoch_counter < OLD.epoch_counter
BEGIN SELECT RAISE(ABORT, 'allocator moved backwards'); END;
CREATE TRIGGER d_state_attested BEFORE UPDATE ON d_state
WHEN OLD.attest_mac IS NOT NULL AND NEW.attest_mac IS NULL
BEGIN SELECT RAISE(ABORT, 'attestation retained'); END;
CREATE TRIGGER d_state_keep BEFORE DELETE ON d_state
BEGIN SELECT RAISE(ABORT, 'state retained'); END;

-- Manifest: one row per immutable file. History segments hold sealed terminal
-- batches; spool segments hold admitted batches waiting for active capacity.
-- keys_sha256 (Round 2, R2-A): commitment to every carried key the file holds, ledger
-- digests included. Part of the chain head and of the segment's own header.
CREATE TABLE d_segment (
    seq INTEGER PRIMARY KEY CHECK (seq >= 1),
    kind TEXT NOT NULL CHECK (kind IN ('history', 'spool')),
    file_sha256 BLOB NOT NULL CHECK (length(file_sha256) = 32),
    bytes INTEGER NOT NULL CHECK (bytes > 0),
    batch_count INTEGER NOT NULL CHECK (batch_count >= 1),
    item_count INTEGER NOT NULL CHECK (item_count >= 1),
    retired INTEGER NOT NULL DEFAULT 0 CHECK (retired IN (0, 1)),
    prev_head BLOB NOT NULL CHECK (length(prev_head) = 32),
    head BLOB NOT NULL CHECK (length(head) = 32),
    keys_sha256 BLOB NOT NULL CHECK (length(keys_sha256) = 32)
) STRICT;
CREATE TRIGGER d_segment_append BEFORE INSERT ON d_segment
WHEN NEW.seq <> 1 + COALESCE((SELECT max(seq) FROM d_segment), 0)
  OR NEW.prev_head IS NOT COALESCE((SELECT head FROM d_segment ORDER BY seq DESC LIMIT 1), zeroblob(32))
BEGIN SELECT RAISE(ABORT, 'manifest is append-only'); END;
CREATE TRIGGER d_segment_fixed BEFORE UPDATE ON d_segment
WHEN NEW.seq<>OLD.seq OR NEW.kind<>OLD.kind OR NEW.file_sha256<>OLD.file_sha256 OR NEW.bytes<>OLD.bytes
  OR NEW.batch_count<>OLD.batch_count OR NEW.item_count<>OLD.item_count OR NEW.head<>OLD.head
  OR NEW.prev_head<>OLD.prev_head OR NEW.keys_sha256<>OLD.keys_sha256 OR NEW.retired<OLD.retired OR (NEW.retired=1 AND OLD.kind<>'spool')
BEGIN SELECT RAISE(ABORT, 'manifest row is immutable'); END;
CREATE TRIGGER d_segment_keep BEFORE DELETE ON d_segment
BEGIN SELECT RAISE(ABORT, 'manifest is append-only'); END;


-- Carried keys: every batch ever admitted, in every state. Uniqueness of the
-- submission ID and the business scope covers active, spooled and sealed batches.
CREATE TABLE d_batch_key (
    queue_id TEXT PRIMARY KEY NOT NULL,
    target_file_id TEXT NOT NULL,
    process_id TEXT NOT NULL,
    intent_id TEXT NOT NULL,
    period_id TEXT NOT NULL,
    source_sha256 BLOB NOT NULL CHECK (length(source_sha256) = 32),
    request_sha256 BLOB NOT NULL CHECK (length(request_sha256) = 32),
    item_count INTEGER NOT NULL CHECK (item_count BETWEEN 1 AND 1000),
    item_lo INTEGER NOT NULL CHECK (item_lo >= 1),
    item_hi INTEGER NOT NULL CHECK (item_hi = item_lo + item_count - 1),
    state TEXT NOT NULL CHECK (state IN ('active', 'spooled', 'sealed')),
    segment_seq INTEGER,
    ledger_count INTEGER,
    ledger_sha256 BLOB,
    CHECK ((state = 'active') = (segment_seq IS NULL)),
    CHECK ((state = 'sealed') = (ledger_sha256 IS NOT NULL)),
    CHECK ((ledger_sha256 IS NULL) = (ledger_count IS NULL)),
    UNIQUE (target_file_id, process_id, intent_id, period_id)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX d_batch_key_lo ON d_batch_key(item_lo);
-- Round 3 (R3-2): one index on (state, segment_seq, item_lo) replaces the Round 2
-- partial indexes d_batch_key_active, d_batch_key_spooled and d_batch_key_segment
-- (two fewer root pages). It serves the active-key audit (state='active'), the spool
-- window in FIFO order (state='spooled' ORDER BY segment_seq, item_lo: a spooled key
-- always names the newest manifest row, so spool order is admission order) and the
-- keys of one segment (state IN ('spooled','sealed') AND segment_seq=?).
CREATE INDEX d_batch_key_state ON d_batch_key(state, segment_seq, item_lo);
CREATE INDEX d_batch_key_sealed_target ON d_batch_key(target_file_id) WHERE state = 'sealed';
CREATE TRIGGER d_key_insert BEFORE INSERT ON d_batch_key
WHEN NEW.item_lo <> (SELECT next_item_id FROM d_state WHERE id = 1)
  OR NEW.state = 'sealed'
  OR (NEW.state = 'spooled' AND NOT EXISTS (SELECT 1 FROM d_segment WHERE seq = NEW.segment_seq AND kind = 'spool' AND retired = 0))
  OR (NEW.state = 'spooled' AND NEW.segment_seq IS NOT (SELECT max(seq) FROM d_segment))
BEGIN SELECT RAISE(ABORT, 'batch key must take the next identity range'); END;
CREATE TRIGGER d_key_reserve AFTER INSERT ON d_batch_key
BEGIN UPDATE d_state SET next_item_id = NEW.item_hi + 1 WHERE id = 1; END;
CREATE TRIGGER d_key_update BEFORE UPDATE ON d_batch_key
WHEN NEW.queue_id<>OLD.queue_id OR NEW.target_file_id<>OLD.target_file_id OR NEW.process_id<>OLD.process_id
  OR NEW.intent_id<>OLD.intent_id OR NEW.period_id<>OLD.period_id OR NEW.source_sha256<>OLD.source_sha256
  OR NEW.request_sha256<>OLD.request_sha256 OR NEW.item_count<>OLD.item_count OR NEW.item_lo<>OLD.item_lo
  OR NOT ((OLD.state = 'spooled' AND NEW.state = 'active' AND NEW.segment_seq IS NULL)
       OR (OLD.state = 'active' AND NEW.state = 'sealed' AND d_rotation() = 1
           AND EXISTS (SELECT 1 FROM d_segment WHERE seq = NEW.segment_seq AND kind = 'history')))
BEGIN SELECT RAISE(ABORT, 'invalid batch key transition'); END;
CREATE TRIGGER d_key_keep BEFORE DELETE ON d_batch_key
BEGIN SELECT RAISE(ABORT, 'carried key retained'); END;

-- An active item must sit inside its own reserved range.
CREATE TRIGGER d_item_range BEFORE INSERT ON employee_work_item_v1
WHEN NOT EXISTS (SELECT 1 FROM d_batch_key WHERE queue_id = NEW.queue_id AND state = 'active'
                 AND NEW.id BETWEEN item_lo AND item_hi)
BEGIN SELECT RAISE(ABORT, 'item outside its reserved identity range'); END;

PRAGMA application_id = 1280788021;
PRAGMA user_version = 5;





-- Capacity policy (pinned_cap, max_bypass, quarantine_cap) and the spool-head bypass
-- bookkeeping (head_queue_id, head_bypassed) now live in d_state; see capacity.rs.
-- Explicit capacity quarantine: an operator sets a pinned active batch aside so its items
-- stop counting against active_cap. Rows stay in place: blocking, attention, leases,
-- fencing and history are unchanged. Removed by the operator or when the batch rotates.
CREATE TABLE d_capacity_quarantine (
    queue_id TEXT PRIMARY KEY NOT NULL,
    item_count INTEGER NOT NULL CHECK (item_count >= 1),
    operator TEXT NOT NULL CHECK (length(operator) BETWEEN 1 AND 128),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 512),
    at_ms INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE TRIGGER d_capacity_quarantine_fixed BEFORE UPDATE ON d_capacity_quarantine
BEGIN SELECT RAISE(ABORT, 'capacity quarantine rows are not edited'); END;
