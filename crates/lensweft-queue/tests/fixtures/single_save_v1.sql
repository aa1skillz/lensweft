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
