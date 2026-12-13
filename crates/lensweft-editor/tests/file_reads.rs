use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{decode, open, OpenedWorkflow, WorkflowDraft},
    Binding, Change, Command, EditError, Id, Input,
};
use serde_json::{json, Value};

const READS: [(&str, &str); 3] = [
    ("file.exists", "exists"),
    ("file.checksum", "sha256"),
    ("file.read_text", "text"),
];

fn document(action: &str, output: &str) -> Value {
    let ty = if action == "file.exists" {
        "Boolean"
    } else {
        "Text"
    };
    json!({
        "schema_version":1, "workflow_id":"demo", "name":"Documents", "revision":7,
        "variables":[
            {"id":"source","name":"Source","type":"FilePath","scope":"input"},
            {"id":"charset","name":"Charset","type":"Text","scope":"input"},
            {"id":"result","name":"Result","type":ty,"scope":"local"},
            {"id":"report","name":"Report","type":ty,"scope":"output"}
        ],
        "resources":[], "subflows":[], "layout":{"positions":{}},
        "body":[{"id":"read","kind":"action","action":action,"version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":r"C:\fixture\Đơn.txt"}}},
            "outputs":{(output):"result"}}]
    })
}

fn editable(doc: &Value) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(doc).unwrap()).unwrap() else {
        panic!("expected editable workflow")
    };
    draft
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn edit(action: &str, revision: u64, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("demo"),
        revision,
        node_id: id("read"),
        binding: Binding::Field {
            action: action.into(),
            version: 1,
            change,
        },
    }
}

#[test]
fn literal_and_rebound_reads_save_and_reopen_as_v1() {
    for (action, output) in READS {
        assert_eq!(availability(action, Some(1)), Availability::Unsupported);
        let mut expected = document(action, output);
        if action == "file.read_text" {
            expected["body"][0]["inputs"]["encoding"] =
                json!({"kind":"literal","value":{"type":"Text","value":"utf-8"}});
        }
        let mut draft = editable(&expected);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("read.lwflow");
        draft.save_as(&path).unwrap();
        let reopen = |expected: &Value| {
            let OpenedWorkflow::Editable(draft) = open(&path).unwrap() else {
                panic!("read-only")
            };
            assert_eq!(
                &serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
                expected
            );
            draft
        };
        let mut reopened = reopen(&expected);
        let path_edit = Change::Input {
            key: "path".into(),
            value: Some(Input::Variable(id("source"))),
        };
        let output_edit = Change::Output {
            key: output.into(),
            value: Some(id("report")),
        };
        reopened.dispatch(edit(action, 7, path_edit)).unwrap();
        reopened.dispatch(edit(action, 8, output_edit)).unwrap();
        reopened.save().unwrap();
        expected["revision"] = json!(9);
        expected["body"][0]["inputs"]["path"] = json!({"kind":"variable","id":"source"});
        expected["body"][0]["outputs"][output] = json!("report");
        reopen(&expected);
    }
}

#[test]
fn invalid_edits_leave_one_undo_per_successful_binding() {
    for (action, output) in READS {
        let mut doc = document(action, output);
        let mut draft = editable(&doc);
        let input = |key: &str, value| Change::Input {
            key: key.into(),
            value: Some(value),
        };
        let dest = |name| Change::Output {
            key: output.into(),
            value: Some(id(name)),
        };
        draft.dispatch(edit(action, 7, dest("report"))).unwrap();
        let before = draft.to_bytes().unwrap();
        for (change, error) in [
            (
                input("path", Input::Text("a".into())),
                EditError::InvalidBinding,
            ),
            (
                input("path", Input::Variable(id("charset"))),
                EditError::InvalidBinding,
            ),
            (
                input("path", Input::Variable(id("result"))),
                EditError::InvalidScope,
            ),
            (dest("charset"), EditError::InvalidScope),
            (dest("missing"), EditError::InvalidScope),
            (
                input("encoding", Input::Boolean(true)),
                EditError::InvalidBinding,
            ),
        ] {
            assert_eq!(draft.dispatch(edit(action, 8, change)), Err(error));
            assert_eq!(draft.to_bytes().unwrap(), before);
        }
        if action == "file.read_text" {
            draft
                .dispatch(edit(
                    action,
                    8,
                    input("encoding", Input::Variable(id("charset"))),
                ))
                .unwrap();
            assert_eq!(draft.editor().undo_depth(), 2);
            draft.dispatch(Command::Undo).unwrap();
            doc["revision"] = json!(11);
        } else {
            doc["revision"] = json!(9);
        }
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.dispatch(Command::Undo).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            doc
        );
    }
}

#[test]
fn unsupported_forms_preserve_original_bytes() {
    for (action, output) in READS {
        for (pointer, value) in [
            ("/body/0/version", json!(2)),
            ("/body/0/inputs", json!({})),
            ("/body/0/inputs/path/value/type", json!("Text")),
            (
                "/body/0/inputs/path",
                json!({"kind":"resource","id":"source"}),
            ),
            ("/body/0/outputs", json!({})),
            (
                "/variables/2/type",
                json!(if action == "file.exists" {
                    "Text"
                } else {
                    "Boolean"
                }),
            ),
            ("/variables/2/scope", json!("input")),
        ] {
            let mut doc = document(action, output);
            *doc.pointer_mut(pointer).unwrap() = value;
            assert_read_only(doc);
        }
    }
    let other = document("file.delete", "exists");
    assert_read_only(other);
}

fn assert_read_only(doc: Value) {
    let bytes = serde_json::to_vec_pretty(&doc).unwrap();
    let OpenedWorkflow::ReadOnly(view) = decode(&bytes).unwrap() else {
        panic!("unexpected editable workflow")
    };
    assert_eq!(view.original_bytes(), bytes);
}
