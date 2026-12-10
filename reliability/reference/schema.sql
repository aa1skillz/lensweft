-- Portable executable specification for the one-effect item slice only.
-- Use a new DB in a test directory. Production owns schema/migrations in Rust.
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS queue (
 id TEXT PRIMARY KEY, revision TEXT NOT NULL, profile_hash TEXT NOT NULL,
 paused INTEGER NOT NULL DEFAULT 0 CHECK(paused IN (0,1))
);
CREATE TABLE IF NOT EXISTS item (
 id TEXT PRIMARY KEY, queue_id TEXT NOT NULL REFERENCES queue(id),
 business_key TEXT NOT NULL, payload TEXT NOT NULL, payload_hash TEXT NOT NULL,
 revision TEXT NOT NULL, profile_hash TEXT NOT NULL,
 status TEXT NOT NULL CHECK(status IN ('pending','processing','retry_wait','on_hold','succeeded','business_failed','system_failed','needs_reconciliation','cancelled','expired')),
 priority INTEGER NOT NULL CHECK(priority BETWEEN -100 AND 100), available_at INTEGER NOT NULL, expires_at INTEGER,
 seq INTEGER NOT NULL UNIQUE, attempts INTEGER NOT NULL DEFAULT 0 CHECK(attempts >= 0), max_attempts INTEGER NOT NULL CHECK(max_attempts >= 1),
 generation INTEGER NOT NULL DEFAULT 0, owner TEXT, lease_until INTEGER,
 error_code TEXT, result_ref TEXT,
 UNIQUE(queue_id,business_key),
 CHECK((status='processing' AND owner IS NOT NULL AND lease_until IS NOT NULL) OR (status!='processing' AND owner IS NULL AND lease_until IS NULL))
);
CREATE INDEX IF NOT EXISTS item_ready ON item(queue_id,status,priority DESC,available_at,seq);
CREATE TABLE IF NOT EXISTS operation (
 id TEXT PRIMARY KEY, item_id TEXT NOT NULL REFERENCES item(id),
 request_hash TEXT NOT NULL,
 state TEXT NOT NULL CHECK(state IN ('intent','uncertain','verified_applied','verified_not_applied')),
 generation INTEGER NOT NULL, evidence_ref TEXT,
 UNIQUE(item_id)
);
CREATE TABLE IF NOT EXISTS event (
 seq INTEGER PRIMARY KEY AUTOINCREMENT, item_id TEXT NOT NULL REFERENCES item(id),
 type TEXT NOT NULL, generation INTEGER NOT NULL, code TEXT, operation_id TEXT
);
