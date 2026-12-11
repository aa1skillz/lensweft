-- This table keeps immutable admission rows, including the legacy pending marker.
-- Effective processing state lives in the attempt table.
CREATE TABLE IF NOT EXISTS employee_work_item_v1 (
    id INTEGER PRIMARY KEY,
    queue_id TEXT NOT NULL, employee_id TEXT NOT NULL,
    name TEXT NOT NULL, start_month TEXT NOT NULL, amount TEXT NOT NULL,
    workflow_id TEXT NOT NULL, revision_hash TEXT NOT NULL, profile_hash TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state = 'pending'),
    UNIQUE(queue_id, employee_id)
) STRICT;

CREATE INDEX IF NOT EXISTS employee_work_item_queue_order_v1
    ON employee_work_item_v1(queue_id, id);

CREATE TABLE IF NOT EXISTS employee_queue_coordinator_v1 (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    epoch TEXT NOT NULL
) STRICT;

CREATE TABLE IF NOT EXISTS employee_work_attempt_v1 (
    item_id INTEGER NOT NULL REFERENCES employee_work_item_v1(id),
    generation INTEGER NOT NULL CHECK (generation > 0),
    epoch TEXT NOT NULL,
    worker_incarnation TEXT NOT NULL,
    claimed_at_ms INTEGER NOT NULL CHECK (claimed_at_ms >= 0),
    expires_at_ms INTEGER NOT NULL CHECK (expires_at_ms > claimed_at_ms),
    state TEXT NOT NULL CHECK (state IN ('processing', 'needs_reconciliation', 'succeeded')),
    PRIMARY KEY (item_id, generation)
) STRICT;

-- One logical employee Save per immutable admitted item. The digest covers its
-- exact strings and publication binding. The row ID is the typed fixture checkpoint.
CREATE TABLE IF NOT EXISTS employee_save_v1 (
    item_id INTEGER NOT NULL, generation INTEGER NOT NULL CHECK(generation IN (1,2)),
    request_digest BLOB NOT NULL CHECK(length(request_digest) = 32),
    target_file_id TEXT NOT NULL,
    receipt TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
    intended_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    permit_spent_at TEXT,
    target_record_id INTEGER,
    verified_at TEXT,
    PRIMARY KEY(item_id, generation),
    CHECK ((verified_at IS NULL) = (target_record_id IS NULL)),
    CHECK (verified_at IS NULL OR permit_spent_at IS NOT NULL),
    FOREIGN KEY (item_id, generation) REFERENCES employee_work_attempt_v1(item_id, generation)
) STRICT;

CREATE TRIGGER IF NOT EXISTS employee_work_item_immutable_v1
BEFORE UPDATE ON employee_work_item_v1
BEGIN SELECT RAISE(ABORT, 'immutable admission'); END;

-- A restore-wide barrier, independent of item/attempt outcome. Initialization
-- and epoch restart must never clear it, including after successful reconciliation.
CREATE TABLE IF NOT EXISTS employee_queue_restore_quarantine_v1 (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    quarantined_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
) STRICT;

-- Each upstream queue is one stable submission batch, with one row per employee.
-- Existing items without a mapping retain the legacy business-key verifier.
CREATE TABLE IF NOT EXISTS employee_operation_v2 (
    item_id INTEGER PRIMARY KEY REFERENCES employee_work_item_v1(id),
    operation_id TEXT NOT NULL UNIQUE
) STRICT;

CREATE TRIGGER IF NOT EXISTS employee_map_submission_v2
AFTER INSERT ON employee_work_item_v1
BEGIN
    INSERT INTO employee_operation_v2 VALUES(NEW.id, json_array(NEW.queue_id, NEW.employee_id));
END;

-- A pre-operation binary uses the unversioned receipt default. Fail closed.
CREATE TRIGGER IF NOT EXISTS employee_require_operation_writer_v2
BEFORE INSERT ON employee_save_v1
WHEN EXISTS(SELECT 1 FROM employee_operation_v2 WHERE item_id=NEW.item_id)
 AND NEW.receipt NOT GLOB 'op2:*'
BEGIN SELECT RAISE(ABORT, 'operation-aware dispatcher required'); END;

-- A retry decision is also the durable pending successor. claim_next consumes
-- that slot by inserting attempt 2. Both attempts and receipts remain readable.
CREATE TABLE IF NOT EXISTS employee_resolution_v2 (
    item_id INTEGER NOT NULL,
    generation INTEGER NOT NULL,
    operation_id TEXT NOT NULL,
    actor TEXT NOT NULL,
    decided_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    prior_state TEXT NOT NULL CHECK(prior_state='needs_reconciliation'),
    decision TEXT NOT NULL CHECK(decision IN ('retry_unspent','verified','abandoned_unresolved')),
    evidence TEXT NOT NULL,
    reason TEXT NOT NULL,
    PRIMARY KEY(item_id,generation),
    CHECK(decision!='retry_unspent' OR generation=1),
    FOREIGN KEY(item_id,generation) REFERENCES employee_work_attempt_v1(item_id,generation)
) STRICT;

CREATE TRIGGER IF NOT EXISTS employee_protocol_prepare_v2
BEFORE INSERT ON employee_save_v1
WHEN employee_writer_protocol() < 2
BEGIN SELECT RAISE(ABORT, 'operation-aware writer required'); END;

CREATE TRIGGER IF NOT EXISTS employee_protocol_checkpoint_v2
BEFORE UPDATE ON employee_save_v1
WHEN employee_writer_protocol() < 2
BEGIN SELECT RAISE(ABORT, 'operation-aware writer required'); END;

CREATE TRIGGER IF NOT EXISTS employee_protocol_attempt_v2
BEFORE UPDATE ON employee_work_attempt_v1
WHEN employee_writer_protocol() < 2
BEGIN SELECT RAISE(ABORT, 'operation-aware writer required'); END;

CREATE TRIGGER IF NOT EXISTS employee_protocol_prepare_v3
BEFORE INSERT ON employee_save_v1
WHEN employee_writer_protocol() < 3
BEGIN SELECT RAISE(ABORT, 'resolution-aware writer required'); END;

CREATE TRIGGER IF NOT EXISTS employee_protocol_checkpoint_v3
BEFORE UPDATE ON employee_save_v1
WHEN employee_writer_protocol() < 3
BEGIN SELECT RAISE(ABORT, 'resolution-aware writer required'); END;

CREATE TRIGGER IF NOT EXISTS employee_protocol_attempt_v3
BEFORE UPDATE ON employee_work_attempt_v1
WHEN employee_writer_protocol() < 3
BEGIN SELECT RAISE(ABORT, 'resolution-aware writer required'); END;

CREATE TRIGGER IF NOT EXISTS employee_protocol_resolution_v3
BEFORE INSERT ON employee_resolution_v2
WHEN employee_writer_protocol() < 3
BEGIN SELECT RAISE(ABORT, 'resolution-aware writer required'); END;
