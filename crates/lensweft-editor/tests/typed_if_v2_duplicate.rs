//! Metadata-free Typed If duplication through the exact persisted Draft gateway.
use lensweft_editor::{
    workflow::{decode, DuplicateIfV2Error, OpenedWorkflow, WorkflowDraft},
    Branch, BranchStep, Command, EditError, Id, InsertionSlot,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn log(s: &str) -> Value {
    json!({
        "kind":"action","id":s,"action":"system.log","version":1,
        "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"synthetic"}}},
        "outputs":{}
    })
}

fn compare(s: &str) -> Value {
    json!({
        "kind":"action","id":s,"action":"text.compare","version":1,
        "inputs":{
            "left":{"kind":"literal","value":{"type":"Text","value":"left"}},
            "right":{"kind":"literal","value":{"type":"Text","value":"right"}},
            "operator":{"kind":"literal","value":{"type":"Text","value":"ne"}}
        },
        "outputs":{"result":"flag"}
    })
}

fn condition() -> Value {
    json!({"kind":"literal","value":{"type":"Boolean","value":false}})
}

fn fixture(reference: bool) -> Value {
    let chosen = if reference {
        json!({"kind":"variable","id":"flag"})
    } else {
        condition()
    };
    json!({
        "schema_version":1,"workflow_id":"structure","name":"Narrow typed duplicate","revision":1,
        "resources":[],"subflows":[],"variables":[
            {"id":"flag","name":"Exact declared Boolean","type":"Boolean","scope":"output"}
        ],
        "layout":{"positions":{"prior":{"x":5,"y":7}},
            "horizontal_positions":{"right":{"x":8,"y":1}},
            "groups":[{"id":"retained_group","name":"Other nodes","members":["prior","right","prior"]}]},
        "body":[
            compare("prior"),
            {"kind":"if","id":"source","version":2,"condition":chosen,
             "then":[log("then_log")],
             "else":[{"kind":"if","id":"legacy","condition":condition(),
                      "then":[log("nested_log")],"else":[]}]},
            log("right")
        ]
    })
}

fn draft(wire: &Value) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(wire).unwrap()).unwrap()
    else {
        panic!("exact inert fixture")
    };
    draft
}

fn snapshot(draft: &WorkflowDraft) -> Value {
    serde_json::from_slice(&draft.to_bytes().unwrap()).unwrap()
}

fn adjacent() -> InsertionSlot {
    InsertionSlot {
        workflow: id("structure"),
        revision: 1,
        scope: vec![],
        left: Some(id("source")),
        right: Some(id("right")),
    }
}

fn map() -> [(Id, Id); 4] {
    [
        (id("source"), id("copy")),
        (id("then_log"), id("then_copy")),
        (id("legacy"), id("legacy_copy")),
        (id("nested_log"), id("nested_copy")),
    ]
}

fn refuse(
    draft: &mut WorkflowDraft,
    slot: InsertionSlot,
    source: &str,
    ids: &[(Id, Id)],
    expected: DuplicateIfV2Error,
) {
    let original = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    assert_eq!(
        draft.duplicate_metadata_free_if_v2(slot, &id(source), ids),
        Err(expected)
    );
    assert_eq!(draft.to_bytes().unwrap(), original);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
}

#[test]
fn duplicate_metadata_free_root_if_preserves_literal_or_exact_boolean_ref_and_one_undo() {
    for reference in [false, true] {
        let original = fixture(reference);
        let mut value = draft(&original);
        let origin = value.editor().history_state();
        value
            .duplicate_metadata_free_if_v2(adjacent(), &id("source"), &map())
            .unwrap();
        assert_eq!(value.editor().undo_depth(), 1);
        let mut clone = original["body"][1].clone();
        clone["id"] = json!("copy");
        clone["then"][0]["id"] = json!("then_copy");
        clone["else"][0]["id"] = json!("legacy_copy");
        clone["else"][0]["then"][0]["id"] = json!("nested_copy");
        let mut expected = original.clone();
        expected["revision"] = json!(2);
        expected["body"].as_array_mut().unwrap().insert(2, clone);
        assert_eq!(snapshot(&value), expected);
        let canonical = value.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&canonical).unwrap() else {
            panic!("copied workflow must remain editable")
        };
        assert_eq!(reopened.to_bytes().unwrap(), canonical);
        value.dispatch(Command::Undo).unwrap();
        assert_eq!(value.editor().history_state(), origin);
        assert_eq!(value.editor().undo_depth(), 0);
        let mut restored = original;
        restored["revision"] = json!(3);
        assert_eq!(snapshot(&value), restored);
    }
}

#[test]
fn duplicate_refuses_stale_wrong_scope_anchor_and_inexact_colliding_node_map() {
    let mut value = draft(&fixture(true));
    let mut stale = adjacent();
    stale.revision = 0;
    refuse(
        &mut value,
        stale,
        "source",
        &map(),
        EditError::StaleRevision {
            expected: 0,
            actual: 1,
        }
        .into(),
    );

    let mut foreign = adjacent();
    foreign.workflow = id("foreign");
    refuse(
        &mut value,
        foreign,
        "source",
        &map(),
        EditError::WrongWorkflow.into(),
    );

    let mut other = adjacent();
    other.left = Some(id("prior"));
    other.right = Some(id("source"));
    refuse(
        &mut value,
        other,
        "source",
        &map(),
        EditError::InvalidAnchors.into(),
    );

    let mut nested = adjacent();
    nested.scope = vec![BranchStep {
        parent: id("source"),
        branch: Branch::Then,
    }];
    refuse(
        &mut value,
        nested,
        "source",
        &map(),
        EditError::InvalidScope.into(),
    );

    let mut order = map();
    order.swap(1, 2);
    refuse(
        &mut value,
        adjacent(),
        "source",
        &order,
        DuplicateIfV2Error::InvalidNodeMap,
    );
    refuse(
        &mut value,
        adjacent(),
        "source",
        &map()[..3],
        DuplicateIfV2Error::InvalidNodeMap,
    );
    for collision in ["copy", "source", "flag", "structure", "retained_group"] {
        let mut ids = map();
        ids[3].1 = id(collision);
        refuse(
            &mut value,
            adjacent(),
            "source",
            &ids,
            DuplicateIfV2Error::InvalidNodeMap,
        );
    }

    // Even after an old occurrence is deleted, its active Undo ticket
    // reserves the old ID. Never reuse that dormant metadata namespace.
    value
        .dispatch(Command::DeleteAction {
            workflow: id("structure"),
            revision: 1,
            scope: vec![],
            node_id: id("right"),
        })
        .unwrap();
    let mut live = adjacent();
    live.revision = 2;
    live.right = None;
    let mut ids = map();
    ids[3].1 = id("right");
    refuse(
        &mut value,
        live,
        "source",
        &ids,
        DuplicateIfV2Error::InvalidNodeMap,
    );
}

#[test]
fn duplicate_refuses_actual_occurrence_metadata_and_unsupported_subtrees_without_copy() {
    for marker in [
        "label",
        "disabled",
        "positions",
        "horizontal_positions",
        "group",
    ] {
        let mut input = fixture(false);
        match marker {
            "label" => input["body"][1]["else"][0]["label"] = json!("Authored ancestry"),
            "disabled" => input["body"][1]["then"][0]["disabled"] = json!(false),
            "positions" | "horizontal_positions" => {
                input["layout"][marker]["nested_log"] = json!({"x":2,"y":1});
            }
            "group" => input["layout"]["groups"][0]["members"]
                .as_array_mut()
                .unwrap()
                .push(json!("legacy")),
            _ => unreachable!(),
        }
        let mut value = draft(&input);
        refuse(
            &mut value,
            adjacent(),
            "source",
            &map(),
            DuplicateIfV2Error::SourceMetadata,
        );
    }

    let mut nested = fixture(false);
    nested["body"][1]["else"][0]["version"] = json!(2);
    refuse(
        &mut draft(&nested),
        adjacent(),
        "source",
        &map(),
        DuplicateIfV2Error::UnsupportedSubtree,
    );

    let mut writer = fixture(true);
    writer["body"][1]["then"][0] = compare("then_log");
    refuse(
        &mut draft(&writer),
        adjacent(),
        "source",
        &map(),
        DuplicateIfV2Error::UnsupportedSubtree,
    );
}
