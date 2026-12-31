//! Previously approved #45 exact inert File Move authoring; no operations.
use lensweft_catalog::{availability, Availability};
use lensweft_editor::{
    workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft, MAX_WORKFLOW_BYTES},
    Action, Binding, Bindings, Change, Command, Id, Input, InsertionSlot, Scalar, Scope, Variable,
};
use serde_json::{json, Value};

mod own_result;

const MOVE: &str = "file.move";
const SOURCE: &str = "  mock/đÂ\u{301}\tA\n  ";
const TARGET: &str = "  mock/đÂ\u{301}\tB\n  ";

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn wire() -> Value {
    json!({
        "schema_version":1,"workflow_id":"move_inert","name":"Synthetic",
        "revision":9,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Same","type":"FilePath","scope":"input"},
            {"id":"target","name":"Same","type":"FilePath","scope":"input"},
            {"id":"result","name":"Same","type":"FilePath","scope":"local"},
            {"id":"output","name":"Same","type":"FilePath","scope":"output"},
            {"id":"wrong","name":"Same","type":"Text","scope":"output"}
        ],
        "body":[]
    })
}

fn open(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("typed inert move must reopen as an editable design");
    };
    draft
}

fn slot() -> InsertionSlot {
    InsertionSlot {
        workflow: id("move_inert"),
        revision: 9,
        scope: vec![],
        left: None,
        right: None,
    }
}

fn bindings(source: Input, destination: Input, file: &str) -> Bindings {
    Bindings {
        inputs: [
            ("source".into(), source),
            ("destination".into(), destination),
            ("collision".into(), Input::Text("fail".into())),
        ]
        .into(),
        outputs: [("file".into(), id(file))].into(),
    }
}

fn literal(output: &str) -> Bindings {
    bindings(
        Input::FilePath(SOURCE.into()),
        Input::FilePath(TARGET.into()),
        output,
    )
}

fn exact(b: Bindings) -> Action {
    Action::catalog(MOVE, 1, b).expect("exact previously approved inert File Move v1")
}

fn insert(action: Action) -> Command {
    Command::InsertAction {
        slot: slot(),
        node_id: id("move_step"),
        action,
    }
}

fn refuse(draft: &mut WorkflowDraft, command: Command) -> DraftEditError {
    let before = draft.to_bytes().unwrap();
    let state = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    let result = draft.dispatch_with_diagnostic(command).unwrap_err();
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), state);
    assert_eq!(draft.editor().undo_depth(), depth);
    result
}

#[test]
fn move_v1_retains_exact_inert_payload_scope_and_undo() {
    assert_eq!(availability(MOVE, Some(1)), Availability::Unsupported);
    for (source, source_wire) in [
        (
            Input::FilePath(SOURCE.into()),
            json!({"kind":"literal","value":{"type":"FilePath","value":SOURCE}}),
        ),
        (
            Input::Variable(id("source")),
            json!({"kind":"variable","id":"source"}),
        ),
    ] {
        for (target, target_wire) in [
            (
                Input::FilePath(TARGET.into()),
                json!({"kind":"literal","value":{"type":"FilePath","value":TARGET}}),
            ),
            (
                Input::Variable(id("target")),
                json!({"kind":"variable","id":"target"}),
            ),
        ] {
            for output in ["result", "output"] {
                let input = wire();
                let mut draft = open(&serde_json::to_vec(&input).unwrap());
                draft
                    .dispatch_with_diagnostic(insert(exact(bindings(
                        source.clone(),
                        target.clone(),
                        output,
                    ))))
                    .unwrap();
                let bytes = draft.to_bytes().unwrap();
                let saved: Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(
                    saved["body"][0],
                    json!({
                        "id":"move_step","kind":"action","action":MOVE,"version":1,
                        "inputs":{"source":source_wire,"destination":target_wire,
                            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}},
                        "outputs":{"file":output}
                    })
                );
                assert_eq!(saved["variables"], input["variables"]);
                assert_eq!(saved["resources"], input["resources"]);
                assert_eq!(open(&bytes).to_bytes().unwrap(), bytes);
                assert_eq!(draft.editor().undo_depth(), 1);
                refuse(
                    &mut draft,
                    Command::SetBinding {
                        workflow: id("move_inert"),
                        revision: 10,
                        node_id: id("move_step"),
                        binding: Binding::Field {
                            action: MOVE.into(),
                            version: 1,
                            change: Change::Output {
                                key: "file".into(),
                                value: Some(id(if output == "result" {
                                    "output"
                                } else {
                                    "result"
                                })),
                            },
                        },
                    },
                );
                draft.dispatch(Command::Undo).unwrap();
                assert!(draft.editor().document().body().is_empty());
                assert_eq!(draft.editor().undo_depth(), 0);
            }
        }
    }
}

#[test]
fn move_v1_refuses_nonexplicit_collision_alias_and_wrong_version() {
    let base = literal("result");
    let _ = exact(base.clone());
    for (key, wrong) in [
        ("source", Some(Input::FilePath(TARGET.into()))),
        ("destination", Some(Input::Variable(id("result")))),
        ("destination", Some(Input::Text(TARGET.into()))),
        ("destination", Some(Input::FilePath(" \t\n ".into()))),
        ("collision", None),
        ("collision", Some(Input::Text("replace".into()))),
        ("collision", Some(Input::Text("fail_if_exists".into()))),
        ("collision", Some(Input::Variable(id("source")))),
    ] {
        let mut b = base.clone();
        b.inputs.remove(key);
        if let Some(input) = wrong {
            b.inputs.insert(key.into(), input);
        }
        assert!(Action::catalog(MOVE, 1, b).is_err(), "{key}");
    }
    let reference = Input::Variable(id("source"));
    assert!(Action::catalog(MOVE, 1, bindings(reference.clone(), reference, "output")).is_err());
    assert!(Action::catalog(MOVE, 2, base).is_err());

    let mut draft = open(&serde_json::to_vec(&wire()).unwrap());
    for unsupported_output in ["source", "wrong", "missing"] {
        refuse(&mut draft, insert(exact(literal(unsupported_output))));
    }
    for wrong_input in ["result", "wrong", "missing"] {
        refuse(
            &mut draft,
            insert(exact(bindings(
                Input::Variable(id(wrong_input)),
                Input::FilePath(TARGET.into()),
                "output",
            ))),
        );
    }
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: slot(),
            node_id: id("move_step"),
            action: exact(literal("future")),
            variables: vec![Variable {
                id: id("future"),
                name: "Future".into(),
                ty: Scalar::FilePath,
                scope: Scope::Local,
            }],
        },
    );
}

#[test]
fn move_v1_checks_the_existing_wire_cap_before_publish() {
    let action = exact(literal("result"));
    let mut payload = wire();
    let size = serde_json::to_vec(&payload).unwrap().len();
    payload["name"] = "x"
        .repeat(MAX_WORKFLOW_BYTES - size + "Synthetic".len())
        .into();
    let bytes = serde_json::to_vec(&payload).unwrap();
    assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
    let mut draft = open(&bytes);
    assert_eq!(
        refuse(&mut draft, insert(action)),
        DraftEditError::WireTooLarge
    );
}
