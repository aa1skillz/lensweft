use std::fs;

use lensweft_editor::workflow::{
    decode, open, OpenedWorkflow, ReadOnlyReason, WorkflowDraft, WorkflowError, MAX_JSON_DEPTH,
    MAX_WORKFLOW_BYTES,
};
use lensweft_editor::{
    Action, Branch, BranchStep, Command, EditError, EditorSession, Id, InsertionSlot, Node,
    Orientation, WorkflowDocument,
};
use serde_json::{json, Value};
use tempfile::tempdir;

const STUDIO: &[u8] = include_bytes!("fixtures/studio-v1.lwflow");
const ADVANCED: &[u8] = include_bytes!("fixtures/advanced-v1.lwflow");
const FUTURE: &[u8] = include_bytes!("fixtures/future.lwflow");

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn editable(result: OpenedWorkflow) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = result else {
        panic!("expected an editable workflow");
    };
    draft
}

fn insert(draft: &WorkflowDraft) -> Command {
    let document = draft.editor().document();
    Command::InsertAction {
        slot: InsertionSlot {
            workflow: document.id().clone(),
            revision: document.revision(),
            scope: vec![BranchStep {
                parent: id("check"),
                branch: Branch::Then,
            }],
            left: Some(id("left")),
            right: None,
        },
        node_id: id("next"),
        action: Action::Log {
            message: "123".into(),
        },
    }
}

#[test]
fn opens_edits_saves_and_reopens_the_studio_fixture() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("workflow.lwflow");
    fs::write(&path, STUDIO).unwrap();
    let mut draft = editable(open(&path).unwrap());
    let original: Value = serde_json::from_slice(STUDIO).unwrap();
    assert_eq!(draft.name(), "Kiểm tra Studio");
    assert_eq!(draft.node_label(&id("check")), Some("Kiểm tra"));
    assert_eq!(draft.editor().orientation(), Orientation::Horizontal);
    assert_eq!(
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
        original
    );

    let command = insert(&draft);
    draft.dispatch(command.clone()).unwrap();
    assert!(matches!(
        draft.dispatch(command),
        Err(EditError::StaleRevision { .. })
    ));
    draft
        .dispatch(Command::SetOrientation(Orientation::Vertical))
        .unwrap();
    assert_eq!(draft.layout()["orientation"], "vertical");
    draft.save().unwrap();

    let mut expected = original.clone();
    expected["revision"] = json!(9007199254740994_u64);
    expected["layout"]["orientation"] = json!("vertical");
    expected["body"][0]["then"].as_array_mut().unwrap().push(json!({
        "kind": "action", "id": "next", "action": "system.log", "version": 1,
        "inputs": { "message": { "kind": "literal", "value": { "type": "Text", "value": "123" } } },
        "outputs": {}
    }));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        expected
    );

    let mut reopened = editable(open(&path).unwrap());
    assert_eq!(reopened.editor().document(), draft.editor().document());
    assert_eq!(reopened.editor().orientation(), Orientation::Vertical);
    assert_eq!(reopened.layout(), &expected["layout"]);
    assert_eq!(
        reopened.dispatch(Command::Undo),
        Err(EditError::NothingToUndo)
    );

    draft.dispatch(Command::Undo).unwrap();
    draft.save().unwrap();
    let mut undone = original;
    undone["revision"] = json!(9007199254740995_u64);
    undone["layout"]["orientation"] = json!("vertical");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        undone
    );
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn new_documents_save_as_and_keep_their_source_on_collision() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("new.lwflow");
    let other = dir.path().join("other.lwflow");
    let document = WorkflowDocument::new(id("new_draft"), 0, vec![]).unwrap();
    let mut draft = WorkflowDraft::new("Empty", EditorSession::new(document.clone()));
    assert!(matches!(draft.save(), Err(WorkflowError::NeedsPath)));
    draft.save_as(&source).unwrap();
    let reopened = editable(open(&source).unwrap());
    assert_eq!(reopened.editor().document(), &document);
    assert_eq!(reopened.editor().orientation(), Orientation::Vertical);
    assert_eq!(reopened.layout(), &json!({ "positions": {} }));

    fs::write(&other, ADVANCED).unwrap();
    assert!(matches!(
        draft.save_as(&other),
        Err(WorkflowError::DestinationExists)
    ));
    assert_eq!(draft.path(), reopened.path());
    assert_eq!(fs::read(&other).unwrap(), ADVANCED);
    draft.save().unwrap();
}

#[test]
fn unsupported_documents_stay_read_only_and_preserve_original_bytes() {
    for (bytes, expected) in [
        (
            ADVANCED,
            ReadOnlyReason::UnsupportedV1("variables, resources or subflows"),
        ),
        (FUTURE, ReadOnlyReason::UnsupportedSchema(2.into())),
    ] {
        let OpenedWorkflow::ReadOnly(workflow) = decode(bytes).unwrap() else {
            panic!("unsupported workflow must be read-only");
        };
        assert_eq!(workflow.reason(), &expected);
        assert_eq!(workflow.original_bytes(), bytes);
    }
}

#[test]
fn unsupported_v1_nodes_and_bindings_cannot_enter_the_editor() {
    let fixture: Value = serde_json::from_slice(STUDIO).unwrap();
    for (pointer, replacement) in [
        ("/body/0/then/0/action", json!("text.trim")),
        ("/body/0/then/0/version", json!(2)),
        ("/body/0/then/0/version", json!(18446744073709551616_u128)),
        ("/revision", json!(18446744073709551616_u128)),
        ("/body/0/then/0/inputs", json!({})),
        ("/body/0/then/0/disabled", json!(true)),
        (
            "/body/0/condition",
            json!({ "kind": "variable", "id": "var" }),
        ),
        ("/body/0", json!({ "id": "stop", "kind": "stop" })),
    ] {
        let mut value = fixture.clone();
        *value.pointer_mut(pointer).unwrap() = replacement;
        let bytes = serde_json::to_vec(&value).unwrap();
        let OpenedWorkflow::ReadOnly(workflow) = decode(&bytes).unwrap() else {
            panic!("unsupported change at {pointer} must be read-only");
        };
        assert!(matches!(
            workflow.reason(),
            ReadOnlyReason::UnsupportedV1(_)
        ));
        assert_eq!(workflow.original_bytes(), bytes);
    }

    let mut policy = fixture;
    policy["body"][0]["then"][0]["policy"] = json!({ "on_error": "pause" });
    assert!(matches!(
        decode(&serde_json::to_vec(&policy).unwrap()).unwrap(),
        OpenedWorkflow::ReadOnly(_)
    ));
}

#[test]
fn corrupt_overwrites_and_stale_writers_leave_disk_bytes_untouched() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("existing.lwflow");
    fs::write(&path, STUDIO).unwrap();
    let mut draft = editable(open(&path).unwrap());
    let command = insert(&draft);
    draft.dispatch(command).unwrap();

    for replacement in [ADVANCED, FUTURE, b"{ truncated JSON"] {
        fs::write(&path, replacement).unwrap();
        assert!(matches!(draft.save(), Err(WorkflowError::ExternalChange)));
        assert!(matches!(
            draft.save_as(&path),
            Err(WorkflowError::DestinationExists)
        ));
        assert_eq!(fs::read(&path).unwrap(), replacement);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    fs::write(&path, STUDIO).unwrap();
    let mut stale = editable(open(&path).unwrap());
    draft.save().unwrap();
    let saved = fs::read(&path).unwrap();
    assert!(matches!(stale.save(), Err(WorkflowError::ExternalChange)));
    assert_eq!(fs::read(&path).unwrap(), saved);
    fs::remove_file(&path).unwrap();
    assert!(matches!(draft.save(), Err(WorkflowError::ExternalChange)));
    assert!(!path.exists());
}

#[test]
fn layout_only_save_blocks_stale_writer_and_undo_stays_in_recovered_copy() {
    let dir = tempdir().unwrap();
    let source = dir.path().join("studio.lwflow");
    let copy = dir.path().join("Khôi phục.lwflow");
    let mut layout = editable(decode(STUDIO).unwrap());
    layout.save_as(&source).unwrap();
    let mut writer = editable(open(&source).unwrap());
    let original = writer.editor().document().clone();
    let message = "Nhánh đã sửa ☕";
    writer
        .dispatch(Command::SetBinding {
            workflow: original.id().clone(),
            revision: original.revision(),
            node_id: id("left"),
            binding: lensweft_editor::Binding::LogMessage(message.into()),
        })
        .unwrap();
    let edit = writer.editor().history_state();

    // Saving just the orientation changes the file, not the AST or revision.
    layout
        .dispatch(Command::SetOrientation(Orientation::Vertical))
        .unwrap();
    layout.save().unwrap();
    assert_eq!(layout.editor().document(), &original);
    assert!(!layout.editor().can_undo());
    let published = fs::read(&source).unwrap();
    assert!(matches!(writer.save(), Err(WorkflowError::ExternalChange)));
    assert_eq!(fs::read(&source).unwrap(), published);
    assert_eq!(writer.path(), layout.path());
    assert_eq!(writer.editor().history_state(), edit);

    let reopen = |path: &std::path::Path| {
        let draft = editable(open(path).unwrap());
        assert!(!draft.editor().can_undo());
        serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap()
    };
    let mut expected: Value = serde_json::from_slice(STUDIO).unwrap();
    let mut rotated = expected.clone();
    rotated["layout"]["orientation"] = json!("vertical");
    assert_eq!(reopen(&source), rotated);

    writer.save_as(&copy).unwrap();
    let mut edited = expected.clone();
    edited["revision"] = json!(original.revision() + 1);
    edited["body"][0]["then"][0]["inputs"]["message"]["value"]["value"] = json!(message);
    assert_eq!(reopen(&copy), edited);
    assert_eq!(writer.editor().undo_depth(), 1);
    writer.dispatch(Command::Undo).unwrap();
    assert!(!writer.editor().can_undo());
    writer.save().unwrap();
    expected["revision"] = json!(original.revision() + 2);
    assert_eq!(reopen(&copy), expected);
    assert_eq!(fs::read(source).unwrap(), published);
}

#[test]
fn corrupt_imports_are_errors() {
    for bytes in [
        b"" as &[u8],
        b"{\"schema_version\":1",
        b"{\"schema_version\":1,\"schema_versio\\u006e\":2}",
        b"{\"schema_version\":2,\"nested\":{\"id\":1,\"id\":2}}",
        b"{\"schema_version\":2,\"data\":\"\\ud800\"}",
        b"{\"schema_version\":2,\"data\":\"\xff\"}",
        b"{\"schema_version\":2} trailing",
        b"{\"schema_version\":1}",
        b"[]",
    ] {
        assert!(decode(bytes).is_err(), "accepted {bytes:?}");
    }

    let fixture: Value = serde_json::from_slice(STUDIO).unwrap();
    for (pointer, replacement) in [
        ("/revision", json!(-1)),
        ("/body/0/then/0/id", json!("check")),
        ("/body/0/condition/value/value", json!("false")),
        ("/body/0/then/0/inputs/message/value/value", json!(123)),
        ("/layout/groups/0/members/0", json!("missing")),
        ("/layout/horizontal_positions/check/x", json!("200")),
    ] {
        let mut value = fixture.clone();
        *value.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            matches!(
                decode(&serde_json::to_vec(&value).unwrap()),
                Err(WorkflowError::Invalid(_))
            ),
            "accepted {pointer}"
        );
    }
}

#[test]
fn byte_and_nesting_limits_apply_to_editable_and_read_only_documents() {
    assert!(matches!(
        decode(&vec![b' '; MAX_WORKFLOW_BYTES + 1]),
        Err(WorkflowError::TooLarge)
    ));
    let dir = tempdir().unwrap();
    let path = dir.path().join("oversize.lwflow");
    fs::File::create(&path)
        .unwrap()
        .set_len(MAX_WORKFLOW_BYTES as u64 + 1)
        .unwrap();
    assert!(matches!(open(&path), Err(WorkflowError::TooLarge)));

    let deep = format!(
        "{{\"schema_version\":2,\"data\":{}null{}}}",
        "[".repeat(MAX_JSON_DEPTH + 1),
        "]".repeat(MAX_JSON_DEPTH + 1)
    );
    assert!(matches!(
        decode(deep.as_bytes()),
        Err(WorkflowError::TooDeep)
    ));

    let oversized = Node::Action {
        id: id("oversize"),
        action: Action::Log {
            message: "x".repeat(MAX_WORKFLOW_BYTES),
        },
    };
    let document = WorkflowDocument::new(id("large"), 0, vec![oversized]).unwrap();
    let mut draft = WorkflowDraft::new("Large", EditorSession::new(document));
    let target = dir.path().join("not-created.lwflow");
    assert!(matches!(
        draft.save_as(&target),
        Err(WorkflowError::TooLarge)
    ));
    assert!(!target.exists());
}

#[test]
fn output_only_action_round_trips_at_the_depth_limit_without_admitting_deeper_inputs() {
    use lensweft_editor::{Bindings, Input};

    // The leaf sits at depth 62: outputs.text fits at 64. A variable
    // reference needs 65 and a typed literal needs 66. Nothing is executed.
    let mut node = json!({
        "kind":"action","id":"source","action":"clipboard.read","version":1,
        "inputs":{},"outputs":{"text":"dest"}
    });
    let levels = (MAX_JSON_DEPTH - 4) / 2;
    for i in (0..levels).rev() {
        let mut gate = json!({
            "kind":"if","id":format!("gate{i}"),
            "condition":{"kind":"literal","value":{"type":"Boolean","value":false}},
            "else":[]
        });
        gate["then"] = Value::Array(vec![node]);
        node = gate;
    }
    let mut wire = json!({
        "schema_version":1,"workflow_id":"boundary","name":"Nested","revision":0,
        "layout":{"positions":{}},"resources":[],"subflows":[],
        "variables":[
            {"id":"src","name":"Input","type":"Text","scope":"input"},
            {"id":"dest","name":"Output","type":"Text","scope":"local"}
        ]
    });
    wire["body"] = Value::Array(vec![node]);
    let dir = tempdir().unwrap();
    let path = dir.path().join("boundary.lwflow");
    let mut draft = editable(decode(&serde_json::to_vec(&wire).unwrap()).unwrap());
    draft.save_as(&path).unwrap();
    for input in [Input::Variable(id("src")), Input::Text("abc".into())] {
        let before = fs::read(&path).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&before).unwrap(), wire);
        let mut draft = editable(open(&path).unwrap());
        let doc = draft.editor().document();
        let revision = doc.revision();
        let command = Command::InsertAction {
            slot: InsertionSlot {
                workflow: doc.id().clone(),
                revision,
                scope: (0..levels)
                    .map(|i| BranchStep {
                        parent: id(&format!("gate{i}")),
                        branch: Branch::Then,
                    })
                    .collect(),
                left: Some(id("source")),
                right: None,
            },
            node_id: id("trim"),
            action: Action::catalog(
                "text.trim",
                1,
                Bindings {
                    inputs: [("text".into(), input)].into(),
                    outputs: [("text".into(), id("dest"))].into(),
                },
            )
            .unwrap(),
        };
        draft.dispatch(command).unwrap();
        assert!(matches!(draft.save(), Err(WorkflowError::TooDeep)));
        assert_eq!(fs::read(&path).unwrap(), before);
        draft.dispatch(Command::Undo).unwrap();
        draft.save().unwrap();
        wire["revision"] = json!(revision + 2);
    }
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap(),
        wire
    );
}

#[test]
fn compact_workflow_at_the_size_limit_can_still_be_saved() {
    let mut value: Value = serde_json::from_slice(STUDIO).unwrap();
    let message = "/body/0/then/0/inputs/message/value/value";
    *value.pointer_mut(message).unwrap() = json!("");
    let overhead = serde_json::to_vec(&value).unwrap().len();
    *value.pointer_mut(message).unwrap() = json!("x".repeat(MAX_WORKFLOW_BYTES - overhead));
    let bytes = serde_json::to_vec(&value).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);

    let draft = editable(decode(&bytes).unwrap());
    assert_eq!(draft.to_bytes().unwrap(), bytes);
}

#[test]
fn setting_a_literal_changes_only_the_value_and_revision_on_disk() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("literal.lwflow");
    fs::write(&path, STUDIO).unwrap();
    let mut draft = editable(open(&path).unwrap());
    let original = draft.editor().document().clone();
    let value = "  Cà phê ☕\r\nĐã nhận\n\t🍵  ";
    draft
        .dispatch(Command::SetBinding {
            workflow: original.id().clone(),
            revision: original.revision(),
            node_id: id("left"),
            binding: lensweft_editor::Binding::LogMessage(value.into()),
        })
        .unwrap();
    draft.save().unwrap();
    let mut expected: Value = serde_json::from_slice(STUDIO).unwrap();
    expected["body"][0]["then"][0]["inputs"]["message"]["value"]["value"] = json!(value);
    expected["revision"] = json!(original.revision() + 1);
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
        expected
    );
    let reopened = editable(open(&path).unwrap());
    assert_eq!(reopened.editor().document(), draft.editor().document());
    assert!(!reopened.editor().can_undo());
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), original.body());
    assert!(!draft.editor().can_undo());
}

#[test]
fn move_and_delete_round_trip_layout_bindings_and_undo_after_id_reuse() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("structural.lwflow");
    let mut original: Value = serde_json::from_slice(STUDIO).unwrap();
    original["revision"] = json!(0);
    original["variables"] = json!([
        {"id":"src","name":"Source","type":"Text","scope":"input"},
        {"id":"dest","name":"Result","type":"Text","scope":"local"}
    ]);
    original["body"][0]["then"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "id":"trim","kind":"action","label":"Trim input","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"variable","id":"src"}},"outputs":{"text":"dest"}
        }));
    original["layout"]["positions"]["trim"] = json!({"x":1,"y":2});
    original["layout"]["horizontal_positions"]["trim"] = json!({"x":3,"y":4});
    original["layout"]["groups"][0]["members"] = json!(["trim", "check", "trim", "left"]);
    fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
    let mut draft = editable(open(&path).unwrap());
    let scope = vec![BranchStep {
        parent: id("check"),
        branch: Branch::Then,
    }];
    let workflow = id("studio_demo");
    let target = InsertionSlot {
        workflow: workflow.clone(),
        revision: 0,
        scope: scope.clone(),
        left: None,
        right: Some(id("left")),
    };
    draft
        .dispatch(Command::MoveAction {
            node_id: id("trim"),
            slot: target.clone(),
        })
        .unwrap();
    let saved = draft.editor().history_state();
    draft.save().unwrap();
    let mut moved = original.clone();
    moved["body"][0]["then"].as_array_mut().unwrap().reverse();
    moved["revision"] = json!(1);
    let read = || {
        let reopened = editable(open(&path).unwrap());
        assert_eq!(reopened.editor().orientation(), Orientation::Horizontal);
        serde_json::from_slice::<Value>(&reopened.to_bytes().unwrap()).unwrap()
    };
    assert_eq!(read(), moved);
    let delete = |revision| Command::DeleteAction {
        node_id: id("trim"),
        workflow: workflow.clone(),
        revision,
        scope: scope.clone(),
    };
    assert!(matches!(
        draft.dispatch(delete(0)),
        Err(EditError::StaleRevision { .. })
    ));
    assert_eq!(draft.node_label(&id("trim")), Some("Trim input"));
    assert_eq!(draft.layout(), &original["layout"]);
    draft.dispatch(delete(1)).unwrap();
    assert_eq!(draft.node_label(&id("trim")), None);
    draft.save().unwrap();
    let mut deleted = moved.clone();
    deleted["revision"] = json!(2);
    deleted["body"][0]["then"].as_array_mut().unwrap().remove(0);
    for key in ["positions", "horizontal_positions"] {
        deleted["layout"][key]
            .as_object_mut()
            .unwrap()
            .remove("trim");
    }
    deleted["layout"]["groups"][0]["members"] = json!(["check", "left"]);
    assert_eq!(read(), deleted);
    draft
        .dispatch(Command::InsertAction {
            slot: InsertionSlot {
                revision: 2,
                ..target
            },
            node_id: id("trim"),
            action: Action::Log {
                message: "replacement".into(),
            },
        })
        .unwrap();
    assert_eq!(draft.node_label(&id("trim")), None);
    assert_eq!(draft.layout(), &deleted["layout"]);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.layout(), &deleted["layout"]);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().history_state(), saved);
    draft.save().unwrap();
    moved["revision"] = json!(5);
    assert_eq!(read(), moved);
    draft.dispatch(Command::Undo).unwrap();
    draft.save().unwrap();
    original["revision"] = json!(6);
    assert_eq!(read(), original);
}
