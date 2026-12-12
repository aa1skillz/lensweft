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
) STRICT, WITHOUT ROWID;

-- REPLACE can skip DELETE triggers on a retained nonrecursive connection.
-- Reject both identities before conflict handling. WITHOUT ROWID removes
-- the hidden third conflict key.
CREATE TRIGGER batch_reserve BEFORE INSERT ON employee_batch_v1
WHEN employee_writer_protocol() < 6 OR EXISTS (
    SELECT 1 FROM employee_batch_v1
    WHERE queue_id=NEW.queue_id OR
          (target_file_id,process_id,intent_id,period_id)=
          (NEW.target_file_id,NEW.process_id,NEW.intent_id,NEW.period_id))
BEGIN SELECT RAISE(ABORT, 'reservation already bound or unsupported writer'); END;
CREATE TRIGGER batch_no_update BEFORE UPDATE ON employee_batch_v1
BEGIN SELECT RAISE(ABORT, 'immutable batch'); END;
CREATE TRIGGER batch_no_delete BEFORE DELETE ON employee_batch_v1
BEGIN SELECT RAISE(ABORT, 'retained batch'); END;
CREATE TRIGGER batch_no_item_delete BEFORE DELETE ON employee_work_item_v1
BEGIN SELECT RAISE(ABORT, 'retained batch member'); END;

-- A missing Save is meaningful only on this exact, guarded catalog.
-- The witness commits with the permit and survives quarantine and resolution.
ALTER TABLE employee_work_attempt_v1 ADD COLUMN prepared INTEGER NOT NULL DEFAULT 0
    CHECK(prepared IN (0,1));
CREATE TRIGGER batch_witness AFTER INSERT ON employee_save_v1
BEGIN
    UPDATE employee_work_attempt_v1 SET prepared=1
    WHERE item_id=NEW.item_id AND generation=NEW.generation AND prepared=0 AND state='processing';
    SELECT CASE WHEN changes()<>1 THEN RAISE(ABORT, 'attempt cannot prepare') END;
END;
CREATE TRIGGER batch_keep_attempt BEFORE DELETE ON employee_work_attempt_v1
BEGIN SELECT RAISE(ABORT, 'retained attempt'); END;
CREATE TRIGGER batch_keep_save BEFORE DELETE ON employee_save_v1
BEGIN SELECT RAISE(ABORT, 'retained permit'); END;
CREATE TRIGGER batch_keep_resolution BEFORE DELETE ON employee_resolution_v2
BEGIN SELECT RAISE(ABORT, 'retained resolution'); END;
CREATE TRIGGER batch_keep_operation BEFORE DELETE ON employee_operation_v2
BEGIN SELECT RAISE(ABORT, 'retained operation'); END;
-- Also reject REPLACE from a retained connection without recursive triggers.
CREATE TRIGGER batch_operation_insert BEFORE INSERT ON employee_operation_v2
WHEN EXISTS (SELECT 1 FROM employee_operation_v2 WHERE item_id=NEW.item_id OR operation_id=NEW.operation_id)
BEGIN SELECT RAISE(ABORT, 'retained operation'); END;
CREATE TRIGGER batch_fixed_operation BEFORE UPDATE ON employee_operation_v2
BEGIN SELECT RAISE(ABORT, 'immutable operation'); END;
CREATE TRIGGER batch_fixed_resolution BEFORE UPDATE ON employee_resolution_v2
BEGIN SELECT RAISE(ABORT, 'immutable resolution'); END;
CREATE TRIGGER batch_attempt_update BEFORE UPDATE ON employee_work_attempt_v1
WHEN employee_writer_protocol()<6 OR NEW.item_id<>OLD.item_id OR NEW.generation<>OLD.generation
  OR NEW.prepared<OLD.prepared OR NEW.epoch<>OLD.epoch OR NEW.worker_incarnation<>OLD.worker_incarnation
  OR (OLD.state<>'processing' AND NEW.state='processing')
BEGIN SELECT RAISE(ABORT, 'invalid attempt transition'); END;

-- Older clients can retain an open connection across the format transition.
CREATE TRIGGER batch_member BEFORE INSERT ON employee_work_item_v1
WHEN employee_writer_protocol() < 6 OR
     (SELECT count(*) FROM employee_work_item_v1 WHERE queue_id=NEW.queue_id)
     >= COALESCE((SELECT item_count FROM employee_batch_v1 WHERE queue_id=NEW.queue_id),0)
BEGIN SELECT RAISE(ABORT, 'batch membership required'); END;
CREATE TRIGGER batch_claim BEFORE INSERT ON employee_work_attempt_v1
WHEN employee_writer_protocol() < 6 OR EXISTS (
    SELECT 1 FROM employee_work_attempt_v1 WHERE item_id=NEW.item_id AND generation=NEW.generation)
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;
CREATE TRIGGER batch_prepare BEFORE INSERT ON employee_save_v1
WHEN employee_writer_protocol() < 6 OR EXISTS (
    SELECT 1 FROM employee_save_v1 WHERE receipt=NEW.receipt)
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;
CREATE TRIGGER batch_redeem BEFORE UPDATE ON employee_save_v1
WHEN employee_writer_protocol() < 6 OR OLD.item_id<>NEW.item_id OR OLD.generation<>NEW.generation
  OR OLD.receipt<>NEW.receipt OR OLD.request_digest<>NEW.request_digest
  OR OLD.target_file_id<>NEW.target_file_id OR OLD.intended_at<>NEW.intended_at
  OR (OLD.permit_spent_at IS NOT NULL AND OLD.permit_spent_at IS NOT NEW.permit_spent_at)
  OR OLD.verified_at IS NOT NULL
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;
CREATE TRIGGER batch_resolution BEFORE INSERT ON employee_resolution_v2
WHEN employee_writer_protocol() < 6 OR EXISTS (
    SELECT 1 FROM employee_resolution_v2 WHERE item_id=NEW.item_id AND generation=NEW.generation)
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;
CREATE TRIGGER batch_epoch BEFORE INSERT ON employee_queue_coordinator_v1
WHEN employee_writer_protocol() < 6
BEGIN SELECT RAISE(ABORT, 'batch writer required'); END;

PRAGMA user_version=4;
