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
    item_id INTEGER PRIMARY KEY, generation INTEGER NOT NULL,
    request_digest BLOB NOT NULL CHECK(length(request_digest) = 32),
    target_file_id TEXT NOT NULL,
    receipt TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
    intended_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    permit_spent_at TEXT,
    target_record_id INTEGER,
    verified_at TEXT,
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
