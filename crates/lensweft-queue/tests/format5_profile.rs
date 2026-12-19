//! The Format 5 production profile: the fixed table, the mandatory witness and the
//! deployment paths. Runs under every suite profile (it sets nothing in the environment
//! it reads back except through the lab switch it is testing).

use lensweft_queue::format5::profile::{production_value, PRODUCTION};

#[test]
fn production_table_is_the_strict_only_line() {
    let expect = [
        ("F4D_JOURNAL", "wal"),
        ("F4D_AUTOVACUUM", "incremental"),
        ("F4D_PAGE_SIZE", "2048"),
        ("F4D_LINEAGE", "1"),
        ("F4D_ANCHOR_INTENT", "1"),
        ("F4D_CKPT_FENCE", "1"),
        ("F4D_FENCE_AUTH", "1"),
        ("F4D_FENCE_WITNESS_REQUIRED", "1"),
        ("F4D_WAL_BOUND_PCT", "5"),
        ("F4D_SEG_ZSTD", "9"),
        ("F4D_KEY_ARCHIVE", "1"),
        ("F4D_KEY_AUDIT", "v2"),
        ("F4D_OBS", "inc"),
        ("F4D_EPOCH_PIPE", "1"),
        ("F4D_REL", "v2"),
        ("F4D_REL_THREADS", "4"),
        ("F4D_HASH_THREADS", "4"),
        ("F4D_SQLITE_MEMSTATUS", "0"),
    ];
    assert_eq!(PRODUCTION, &expect[..]);
}

#[test]
fn lab_only_and_rejected_switches_are_unset_in_production() {
    // D34 proof stores, D29 verified checkpoints, the persisted observation cache (D38)
    // and the sampled starts are not part of the production line.
    for name in [
        "F4D_KEY_PROOF_INSTALL",
        "F4D_OBS_CACHE",
        "F4D_OBS_KEY",
        "F4D_EPOCH_SLICE",
        "F4D_EPOCH_BOUND",
        "F4D_HASH_OVERLAP",
        "F4D_LEDGER",
        "F4D_CAPACITY",
        "F4D_FENCE_KEY_FILE",
        "F4D_FENCE_WITNESS",
        "F4D_FENCE_WITNESS_DIR",
    ] {
        assert_eq!(production_value(name), None, "{name}");
    }
}
