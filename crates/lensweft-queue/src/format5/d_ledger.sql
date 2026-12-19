-- EXPERIMENTAL, Round 3: created only when the store is created with
-- F4D_LEDGER=summary|check (d_state.ledger_summary = 1). Off in the Round 3 candidate.
-- Round 2 (R2-C, A9): cumulative sealed ledger per target. Derived from the
-- carried keys (ledger_count > 0), merged in the sealing transaction, rebuilt and
-- compared at every Bound/FullRelational epoch. `packed` holds, sorted by bucket,
-- exactly the bytes ledger_root hashes per bucket: u64be len || bucket || i64be count || digest.
CREATE TABLE d_target_ledger (
    target_file_id TEXT PRIMARY KEY NOT NULL,
    batches INTEGER NOT NULL CHECK (batches >= 1),
    items INTEGER NOT NULL CHECK (items >= 1),
    through_seq INTEGER NOT NULL CHECK (through_seq >= 1),
    packed BLOB NOT NULL,
    packed_sha256 BLOB NOT NULL CHECK (length(packed_sha256) = 32)
) STRICT;
CREATE TRIGGER d_target_ledger_keep BEFORE DELETE ON d_target_ledger
BEGIN SELECT RAISE(ABORT, 'target ledger summaries are never deleted'); END;
CREATE TRIGGER d_target_ledger_forward BEFORE UPDATE ON d_target_ledger
WHEN NEW.target_file_id <> OLD.target_file_id OR NEW.through_seq <= OLD.through_seq
  OR NEW.batches < OLD.batches OR NEW.items < OLD.items
BEGIN SELECT RAISE(ABORT, 'target ledger summaries only move forward'); END;
