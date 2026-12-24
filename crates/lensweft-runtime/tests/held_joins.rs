//! What a run holds when its budget is full of joined rows. One test in this file,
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

use serde_json::{json, Value as Json};
use tables::*;

fn join(node: &str, to: &str) -> Json {
    step(
        node,
        "data.join",
        json!({"left":from("a"),"right":from("b"),"keys":pairs("a", "b", &[("key", "other")]),
            "mode":literal("Text", json!("inner")),
            "cardinality":literal("Text", json!("one_to_one"))}),
        json!({"table":to,"unmatched":"rest"}),
    )
}

#[test]
fn a_budget_full_of_joins_holds_no_more_than_it_says() {
    held::fill("join", &|to| join(to, to));
}
