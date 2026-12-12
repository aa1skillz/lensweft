-- Explicit opt-in only. Existing exact item and operation mappings remain authoritative.
CREATE TABLE employee_batch_v1 (
    queue_id TEXT PRIMARY KEY NOT NULL,
    target_file_id TEXT NOT NULL,
    process_id TEXT NOT NULL,
    intent_id TEXT NOT NULL,
    period_id TEXT NOT NULL,
    source_sha256 BLOB NOT NULL CHECK(length(source_sha256)=32),
    request_sha256 BLOB NOT NULL CHECK(length(request_sha256)=32),
    item_count INTEGER NOT NULL CHECK(item_count BETWEEN 1 AND 1000),
    admitted_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    UNIQUE(target_file_id, process_id, intent_id, period_id)
) STRICT;

CREATE TRIGGER batch_no_update BEFORE UPDATE ON employee_batch_v1
BEGIN SELECT RAISE(ABORT, 'immutable batch'); END;
CREATE TRIGGER batch_no_delete BEFORE DELETE ON employee_batch_v1
BEGIN SELECT RAISE(ABORT, 'retained batch'); END;
CREATE TRIGGER batch_no_item_delete BEFORE DELETE ON employee_work_item_v1
BEGIN SELECT RAISE(ABORT, 'retained batch member'); END;

-- Older clients can retain an open connection across the format transition.
CREATE TRIGGER batch_member BEFORE INSERT ON employee_work_item_v1
WHEN employee_writer_protocol() < 4 OR
     (SELECT count(*) FROM employee_work_item_v1 WHERE queue_id=NEW.queue_id)
     >= COALESCE((SELECT item_count FROM employee_batch_v1 WHERE queue_id=NEW.queue_id),0)
BEGIN SELECT RAISE(ABORT, 'batch membership required'); END;
CREATE TRIGGER batch_claim BEFORE INSERT ON employee_work_attempt_v1
WHEN employee_writer_protocol() < 4
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;
CREATE TRIGGER batch_prepare BEFORE INSERT ON employee_save_v1
WHEN employee_writer_protocol() < 4
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;
CREATE TRIGGER batch_redeem BEFORE UPDATE ON employee_save_v1
WHEN employee_writer_protocol() < 4
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;
CREATE TRIGGER batch_resolution BEFORE INSERT ON employee_resolution_v2
WHEN employee_writer_protocol() < 4
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;
CREATE TRIGGER batch_epoch BEFORE INSERT ON employee_queue_coordinator_v1
WHEN employee_writer_protocol() < 4
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;

PRAGMA user_version=4;
