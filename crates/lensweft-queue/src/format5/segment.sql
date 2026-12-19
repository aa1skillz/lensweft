-- Immutable segment file. Same tables and columns as the active store, no
-- triggers: rows are written once by rotation and never changed afterwards.
CREATE TABLE employee_work_item_v1 (
    id INTEGER PRIMARY KEY,
    queue_id TEXT NOT NULL, employee_id TEXT NOT NULL,
    name TEXT NOT NULL, start_month TEXT NOT NULL, amount TEXT NOT NULL,
    workflow_id TEXT NOT NULL, revision_hash TEXT NOT NULL, profile_hash TEXT NOT NULL,
    state TEXT NOT NULL DEFAULT 'pending' CHECK (state = 'pending'),
    UNIQUE(queue_id, employee_id)
) STRICT;
CREATE TABLE employee_work_attempt_v1 (
    item_id INTEGER NOT NULL REFERENCES employee_work_item_v1(id),
    generation INTEGER NOT NULL CHECK (generation > 0),
    epoch TEXT NOT NULL, worker_incarnation TEXT NOT NULL,
    claimed_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('processing', 'needs_reconciliation', 'succeeded')),
    prepared INTEGER NOT NULL DEFAULT 0 CHECK(prepared IN (0,1)),
    PRIMARY KEY (item_id, generation)
) STRICT;
CREATE TABLE employee_save_v1 (
    item_id INTEGER NOT NULL, generation INTEGER NOT NULL,
    request_digest BLOB NOT NULL, target_file_id TEXT NOT NULL,
    receipt TEXT NOT NULL UNIQUE, intended_at TEXT NOT NULL,
    permit_spent_at TEXT, target_record_id INTEGER, verified_at TEXT,
    PRIMARY KEY(item_id, generation),
    FOREIGN KEY (item_id, generation) REFERENCES employee_work_attempt_v1(item_id, generation)
) STRICT;
CREATE TABLE employee_operation_v2 (
    item_id INTEGER PRIMARY KEY REFERENCES employee_work_item_v1(id),
    operation_id TEXT NOT NULL UNIQUE
) STRICT;
CREATE TABLE employee_resolution_v2 (
    item_id INTEGER NOT NULL, generation INTEGER NOT NULL, operation_id TEXT NOT NULL,
    actor TEXT NOT NULL, decided_at TEXT NOT NULL, prior_state TEXT NOT NULL,
    decision TEXT NOT NULL, evidence TEXT NOT NULL, reason TEXT NOT NULL,
    PRIMARY KEY(item_id,generation),
    FOREIGN KEY(item_id,generation) REFERENCES employee_work_attempt_v1(item_id,generation)
) STRICT;
CREATE TABLE employee_batch_v1 (
    queue_id TEXT PRIMARY KEY NOT NULL, target_file_id TEXT NOT NULL,
    process_id TEXT NOT NULL, intent_id TEXT NOT NULL, period_id TEXT NOT NULL,
    source_sha256 BLOB NOT NULL, request_sha256 BLOB NOT NULL,
    item_count INTEGER NOT NULL, admitted_at TEXT NOT NULL,
    UNIQUE(target_file_id, process_id, intent_id, period_id)
) STRICT, WITHOUT ROWID;
-- Self-description, checked against the manifest when the file is opened.
CREATE TABLE d_segment_header (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    seq INTEGER NOT NULL, kind TEXT NOT NULL, logical_queue TEXT NOT NULL,
    -- Round 2 (R2-A): commitment to the carried keys this file was sealed with.
    keys_sha256 BLOB
) STRICT;
