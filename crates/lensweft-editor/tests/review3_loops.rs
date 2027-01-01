//! Independent review: loop edits on a file that carries layout, labels and
//! groups, with the loop inside an If and an If inside the loop.
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Branch, BranchStep, Command, EditError, Id, InsertionSlot, Scalar, Scope, Variable,
};
use serde_json::{json, Value};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn text(value: &str) -> Value {
    json!({"kind":"literal","value":{"type":"Text","value":value}})
}

fn split(node: &str, output: &str) -> Value {
    json!({"kind":"action","id":node,"action":"text.split","version":1,
        "inputs":{"text":text("a,b"),"delimiter":text(",")},"outputs":{"parts":output}})
}

fn trim(node: &str, source: &str, output: &str) -> Value {
    json!({"kind":"action","id":node,"action":"text.trim","version":1,
        "inputs":{"text":{"kind":"variable","id":source}},"outputs":{"text":output}})
}

fn check(node: &str, then: Value, other: Value) -> Value {
    json!({"kind":"if","version":2,"id":node,
        "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
        "then":then,"else":other})
}

fn variable(name: &str, ty: &str) -> Value {
    json!({"id":name,"name":name,"type":ty,"scope":"local"})
}

/// gate.then holds: split, loop(check(trim), inner loop(trim)), split.
fn draft() -> WorkflowDraft {
    let wire = json!({"schema_version":1,"workflow_id":"flow","name":"Review","revision":4,
        "resources":[],"subflows":[],
        "layout":{"positions":{"each":{"x":10,"y":20},"clean":{"x":1,"y":2},"tail":{"x":3,"y":4}}},
        "variables":[variable("parts","List"),variable("word","Text"),variable("other","List"),
            variable("letter","Text"),variable("one","Text"),variable("two","Text")],
        "body":[check("gate", json!([
            split("split","parts"),
            {"kind":"for_each","id":"each","label":"My loop","items":"parts","item":"word","body":[
                check("check", json!([trim("clean","word","one")]), json!([trim("again","word","one")])),
                {"kind":"for_each","id":"inner","items":"parts","item":"letter","body":[
                    trim("deep","word","two"), trim("deeper","letter","two")]}]},
            split("tail","other")]), json!([]))]});
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable fixture")
    };
    draft
}

fn wire(d: &WorkflowDraft) -> Value {
    serde_json::from_slice(&d.to_bytes().unwrap()).unwrap()
}

/// The exact file bytes, apart from the revision number that only advances.
fn bytes(d: &WorkflowDraft) -> String {
    let revision = d.editor().document().revision();
    String::from_utf8(d.to_bytes().unwrap()).unwrap().replacen(
        &format!("\"revision\": {revision}"),
        "\"revision\": 0",
        1,
    )
}

fn gate() -> Vec<BranchStep> {
    vec![BranchStep {
        parent: id("gate"),
        branch: Branch::Then,
    }]
}

fn slot(d: &WorkflowDraft, left: Option<&str>, right: Option<&str>) -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: gate(),
        left: left.map(id),
        right: right.map(id),
    }
}

fn copy(d: &WorkflowDraft, ty: Scalar, scope: Scope) -> Command {
    let nodes = ["each", "check", "clean", "again", "inner", "deep", "deeper"];
    Command::DuplicateForEach {
        slot: slot(d, Some("each"), Some("tail")),
        node_id: id("each"),
        nodes: nodes
            .iter()
            .map(|old| (id(old), id(&format!("{old}_2"))))
            .collect(),
        items: ["word", "letter"]
            .iter()
            .map(|old| {
                let item = Variable {
                    id: id(&format!("{old}_2")),
                    name: format!("{old} 2"),
                    ty,
                    scope,
                };
                (id(old), item)
            })
            .collect(),
    }
}

#[test]
fn review3_every_loop_edit_in_an_if_arm_is_one_undo_that_restores_the_file_bytes() {
    let mut d = draft();
    let original = bytes(&d);
    let edits: [fn(&WorkflowDraft) -> Command; 5] = [
        |d| copy(d, Scalar::Text, Scope::Local),
        |d| Command::RenameForEachItem {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            node_id: id("inner"),
            name: "Ký tự".into(),
        },
        |d| Command::MoveForEach {
            slot: slot(d, Some("tail"), None),
            node_id: id("each_2"),
        },
        |d| Command::SetForEachItems {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            node_id: id("each_2"),
            items: id("other"),
        },
        |d| Command::DeleteForEach {
            workflow: id("flow"),
            revision: d.editor().document().revision(),
            scope: gate(),
            node_id: id("each"),
        },
    ];
    let mut states = vec![original];
    for (step, edit) in edits.iter().enumerate() {
        let command = edit(&d);
        d.dispatch(command).unwrap();
        assert_eq!(d.editor().undo_depth(), step + 1, "one undo per edit");
        assert!(
            matches!(
                decode(&d.to_bytes().unwrap()).unwrap(),
                OpenedWorkflow::Editable(_)
            ),
            "edit {step} must reopen for editing"
        );
        states.push(bytes(&d));
    }
    for step in (0..edits.len()).rev() {
        d.dispatch(Command::Undo).unwrap();
        assert_eq!(bytes(&d), states[step], "undo of edit {step}");
    }
}

#[test]
fn review3_copy_follows_items_through_ifs_and_inner_loops() {
    let mut d = draft();
    let command = copy(&d, Scalar::Text, Scope::Local);
    d.dispatch(command).unwrap();
    let wire = wire(&d);
    let copy = &wire["body"][0]["then"][2];
    assert_eq!(copy["item"], "word_2");
    let read = |at: &str| copy.pointer(at).unwrap()["inputs"]["text"]["id"].clone();
    assert_eq!(read("/body/0/then/0"), "word_2");
    assert_eq!(read("/body/0/else/0"), "word_2");
    // The inner loop reads the item of its own outer copy, not the original's.
    assert_eq!(read("/body/1/body/0"), "word_2");
    assert_eq!(read("/body/1/body/1"), "letter_2");
    assert_eq!(copy["body"][1]["items"], "parts");
}

#[test]
fn review3_copy_refuses_items_that_a_loop_cannot_declare() {
    let mut d = draft();
    let before = bytes(&d);
    for (ty, scope) in [
        (Scalar::List, Scope::Local),
        (Scalar::Boolean, Scope::Local),
        (Scalar::Text, Scope::Output),
    ] {
        let command = copy(&d, ty, scope);
        assert!(d.dispatch(command).is_err());
        assert_eq!(bytes(&d), before);
        assert_eq!(d.editor().undo_depth(), 0);
    }
    // A stale coordinate changes nothing either.
    let stale = copy(&d, Scalar::Text, Scope::Local);
    let fresh = copy(&d, Scalar::Text, Scope::Local);
    d.dispatch(fresh).unwrap();
    assert!(matches!(
        d.dispatch(stale),
        Err(EditError::StaleRevision { .. })
    ));
}

#[test]
fn neither_loop_can_be_written_by_a_step_in_either_body() {
    use lensweft_editor::{Binding, Change};
    let mut d = draft();
    let before = d.to_bytes().unwrap();
    let targets: Vec<_> = d
        .editor()
        .document()
        .destinations()
        .map(|v| v.id.as_str())
        .collect();
    assert!(targets.contains(&"one") && targets.contains(&"two"));
    assert!(!targets.contains(&"word") && !targets.contains(&"letter"));
    for step in ["clean", "deep"] {
        for item in ["word", "letter"] {
            let command = Command::SetBinding {
                workflow: id("flow"),
                revision: 4,
                node_id: id(step),
                binding: Binding::Field {
                    action: "text.trim".into(),
                    version: 1,
                    change: Change::Output {
                        key: "text".into(),
                        value: Some(id(item)),
                    },
                },
            };
            assert!(d.dispatch(command).is_err());
            assert_eq!(d.to_bytes().unwrap(), before);
        }
    }
}
