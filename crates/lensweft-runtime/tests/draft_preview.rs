// Keep these checks in the default workspace test run, not just --all-targets.
#[path = "../examples/draft_preview/engine.rs"]
mod engine;

use engine::{preview, Result};
use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;
use lensweft_wait::StopSignal;
use serde_json::{json, Value};

const STUDIO: &[u8] = include_bytes!("../../lensweft-editor/tests/fixtures/studio-v1.lwflow");

fn report(bytes: &[u8], target: Option<usize>) -> Result<Value> {
    preview(bytes, target, &StopSignal::default())
}

#[test]
fn existing_studio_fixture_preserves_large_revision_and_hides_source_strings() {
    assert_eq!(
        report(STUDIO, Some(2)).unwrap(),
        json!({
            "mode": "simulation", "grants": false, "revision": "9007199254740993",
            "trace": [[1,"else"]], "inactive": [2],
            "what_if": {"target": 2, "set": [[1,"then"]],
                "trace": [[1,"then"],[2,"masked-log"]], "added": [2], "removed": []}
        })
    );
}

fn log(id: &str) -> Value {
    json!({"kind":"action","id":id,"action":"system.log","version":1,
        "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"private"}}},"outputs":{}})
}

fn conditional(id: &str, value: bool, yes: Value, no: Value) -> Value {
    json!({"kind":"if","id":id,"condition":{"kind":"literal","value":{"type":"Boolean","value":value}},
        "then":[yes],"else":[no]})
}

fn nested() -> Value {
    let inside = conditional("inner", true, log("hidden"), log("target"));
    let outside = conditional("outer", false, inside, log("ordinary"));
    json!({"schema_version":1, "workflow_id":"demo", "revision":7, "name":"private",
        "variables":[],"resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[outside,log("tail")]})
}

#[test]
fn reach_changes_only_blocking_ancestors_and_keeps_shared_tail() {
    let wire = nested().to_string();
    let result = report(wire.as_bytes(), Some(4)).unwrap();
    assert_eq!(
        result,
        json!({
            "mode":"simulation", "grants":false,"revision":"7",
            "trace":[[1,"else"],[5,"masked-log"],[6,"masked-log"]],"inactive":[2,3,4],
            "what_if":{"target":4,"set":[[1,"then"],[2,"else"]],
                "trace":[[1,"then"],[2,"else"],[4,"masked-log"],[6,"masked-log"]],
                "added":[2,4],"removed":[5]}
        })
    );
    let reach_if = report(wire.as_bytes(), Some(2)).unwrap();
    assert_eq!(reach_if["what_if"]["set"], json!([[1, "then"]]));
    assert_eq!(reach_if["what_if"]["added"], json!([2, 3]));
    let same = report(wire.as_bytes(), Some(5)).unwrap();
    assert_eq!(same["what_if"]["set"], json!([]));
    assert_eq!(same["trace"], same["what_if"]["trace"]);
    assert_eq!(
        same["trace"],
        report(wire.as_bytes(), None).unwrap()["trace"]
    );
}

#[test]
fn no_partial_output_after_fencing_failure_stop_or_invalid_selection() {
    let mut source = nested();
    source["revision"] = json!(u64::MAX - 1);
    let wire = source.to_string();
    assert_eq!(
        report(wire.as_bytes(), Some(4)),
        Err("counterfactual edit refused")
    );
    assert!(report(wire.as_bytes(), Some(3)).is_ok());
    let stop = StopSignal::default();
    stop.stop();
    assert_eq!(preview(STUDIO, Some(2), &stop), Err("stopped"));
    for target in [0, 3, usize::MAX] {
        assert_eq!(report(STUDIO, Some(target)), Err("target outside draft"));
    }
}

#[test]
fn validate_inactive_content_and_reject_untrusted_or_oversized_input() {
    let mut doc = nested();
    doc["body"][0]["then"][0]["else"][0]["inputs"]["message"]["value"]["value"] = json!(" ");
    assert_eq!(
        report(doc.to_string().as_bytes(), Some(5)),
        Err("blank Log message")
    );
    assert_eq!(
        report(
            include_bytes!("../../../studio/samples/read-csv.lwflow"),
            None
        ),
        Err("action unsupported in simulation")
    );
    assert_eq!(
        report(br#"{"schema_version":2}"#, None),
        Err("read-only draft")
    );
    assert_eq!(report(b"private", None), Err("invalid draft"));
    let mut bytes = STUDIO.to_vec();
    bytes.resize(MAX_WORKFLOW_BYTES, b' ');
    assert!(report(&bytes, None).is_ok());
    bytes.push(b' ');
    assert_eq!(report(&bytes, None), Err("draft too large"));
}

const REPAIR: &[u8] = include_bytes!("../../../studio/samples/repair-text.lwflow");
const SOURCE: &str = "enter non-blank Source text; action unsupported in simulation";
const FIND: &str = "enter at least one character in Find; action unsupported in simulation";

#[test]
fn text_repairs_identify_fields_without_disclosing_data_or_enabling_simulation() {
    for target in [None, Some(2)] {
        assert_eq!(
            report(REPAIR, target),
            Err("enter non-blank Source text and at least one character in Find; action unsupported in simulation")
        );
        // The inactive Replace has an intentionally empty 'to'. A space is
        // also a valid Find pattern; neither is a missing required input.
        for (source, find, expected) in [
            ("\u{a0}\t", " ", SOURCE),
            ("private-source", "", FIND),
            ("private-source", " ", "action unsupported in simulation"),
        ] {
            let mut draft: Value = serde_json::from_slice(REPAIR).unwrap();
            let fields = &mut draft["body"][0]["else"][0]["inputs"];
            fields["text"]["value"]["value"] = json!(source);
            fields["from"]["value"]["value"] = json!(find);
            assert_eq!(report(draft.to_string().as_bytes(), target), Err(expected));
        }
    }
}

#[test]
fn never_join_text_repairs_across_nodes_or_preempt_an_earlier_blocker() {
    let mut draft: Value = serde_json::from_slice(REPAIR).unwrap();
    let mut source_only = draft["body"][0]["else"][0].clone();
    let mut find_only = source_only.clone();
    source_only["inputs"]["from"]["value"]["value"] = json!("private-pattern");
    find_only["id"] = json!("privateStep");
    find_only["inputs"]["text"]["value"]["value"] = json!("private-source");
    draft["body"] = json!([source_only, find_only]);
    assert_eq!(report(draft.to_string().as_bytes(), None), Err(SOURCE));
    draft["body"].as_array_mut().unwrap().reverse();
    assert_eq!(report(draft.to_string().as_bytes(), None), Err(FIND));
    let mut blank = log("first");
    blank["inputs"]["message"]["value"]["value"] = json!(" ");
    draft["body"].as_array_mut().unwrap().insert(0, blank);
    assert_eq!(
        report(draft.to_string().as_bytes(), None),
        Err("blank Log message")
    );
}
