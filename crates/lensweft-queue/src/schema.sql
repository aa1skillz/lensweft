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
    state TEXT NOT NULL CHECK (state IN ('processing', 'needs_reconciliation')),
    PRIMARY KEY (item_id, generation)
) STRICT;
