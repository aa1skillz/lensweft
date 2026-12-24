//! What a run holds when its budget is full of groups. One test in this file,
//! because the memory of the whole process is measured.
#![cfg(target_os = "linux")]
#[path = "support/held.rs"]
mod held;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/review9.rs"]
mod review9;
#[allow(dead_code, reason = "shared by several test files")]
#[path = "support/tables.rs"]
mod tables;

#[test]
fn a_budget_full_of_groups_holds_no_more_than_it_says() {
    held::fill("group", &|to| {
        tables::group(to, "a", &["key", "short"], "count", to)
    });
}
