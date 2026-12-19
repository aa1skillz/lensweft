//! Verify exact persisted Date Parse authoring through existing Editor and v1 codec.
use lensweft_editor::{
    workflow::{
        decode, DraftEditError, OpenedWorkflow, WorkflowDraft, WorkflowError, MAX_WORKFLOW_BYTES,
    },
    Action, Binding, Bindings, Change, Command, EditError, EditorSession, Id, Input, InsertionSlot,
    Node, Scalar, Scope, Variable, WorkflowDocument,
};

const ACTION: &str = "date.parse";
const REV: u64 = 7;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn bindings() -> Bindings {
    Bindings {
        inputs: [
            ("text".into(), Input::Text("  opaque\t0007 ".into())),
            ("format".into(), Input::Text("exact-format".into())),
        ]
        .into(),
        outputs: [("date".into(), id("result"))].into(),
    }
}

fn action(bindings: Bindings) -> Action {
    Action::catalog(ACTION, 1, bindings).unwrap()
}

fn editor() -> EditorSession {
    let variables = [
        ("source_a", Scope::Input, Scalar::Text),
        ("source_b", Scope::Input, Scalar::Text),
        ("local", Scope::Local, Scalar::Text),
        ("result", Scope::Output, Scalar::Date),
    ]
    .map(|(name, scope, ty)| Variable {
        id: id(name),
        name: "Same label".into(),
        scope,
        ty,
    });
    EditorSession::new(
        WorkflowDocument::with_variables(
            id("workflow"),
            REV,
            vec![Node::Action {
                id: id("step"),
                action: action(bindings()),
            }],
            variables.into(),
        )
        .unwrap(),
    )
}

fn imported(name: &str) -> WorkflowDraft {
    let bytes = WorkflowDraft::new(name, editor()).to_bytes().unwrap();
    reopen(&bytes)
}

fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(draft) = decode(bytes).unwrap() else {
        panic!("expected the supported persisted Date Parse shape")
    };
    draft
}

fn set(revision: u64, binding: Binding) -> Command {
    Command::SetBinding {
        workflow: id("workflow"),
        revision,
        node_id: id("step"),
        binding,
    }
}

fn field(revision: u64, key: &str, value: Option<Input>) -> Command {
    set(
        revision,
        Binding::Field {
            action: ACTION.into(),
            version: 1,
            change: Change::Input {
                key: key.into(),
                value,
            },
        },
    )
}

fn oversized_escaped() -> Input {
    // Smaller than the raw byte limit, but not after ordinary JSON escaping.
    Input::Text("\"".repeat(MAX_WORKFLOW_BYTES / 2))
}

fn assert_refused_atomically(mut draft: WorkflowDraft, command: Command) {
    let original = draft.to_bytes().unwrap();
    let revision = draft.editor().document().revision();
    let history = draft.editor().history_state();
    let undo = draft.editor().undo_depth();
    let result = draft.dispatch(command);
    if result.is_ok() {
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!("unguarded Date Parse edit succeeded but bounded v1 wire is TooLarge");
    }
    assert_eq!(result, Err(EditError::InvalidBinding));
    assert_eq!(draft.editor().document().revision(), revision);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), undo);
    assert_eq!(draft.to_bytes().unwrap(), original);
}

#[test]
fn imported_date_format_refuses_escaped_wire_before_mutation() {
    assert_refused_atomically(
        imported("Date format synthetic"),
        field(REV, "format", Some(oversized_escaped())),
    );
}

#[test]
fn imported_date_timezone_refuses_escaped_wire_and_keeps_existing_undo() {
    let mut draft = imported("Date timezone synthetic");
    draft
        .dispatch(field(REV, "timezone", Some(Input::Text(String::new()))))
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    assert_refused_atomically(draft, field(REV + 1, "timezone", Some(oversized_escaped())));
}

#[test]
fn imported_date_catalog_replacement_refuses_escaped_wire_before_mutation() {
    let mut proposed = bindings();
    proposed.inputs.insert("text".into(), oversized_escaped());
    let Action::Catalog(proposed) = action(proposed) else {
        panic!("expected existing Catalog Date Parse")
    };
    assert_refused_atomically(
        imported("Date replace synthetic"),
        set(REV, Binding::Catalog(proposed)),
    );
}

#[test]
fn date_edit_counts_existing_metadata_not_only_scalar_bytes() {
    let empty = WorkflowDraft::new("", editor()).to_bytes().unwrap();
    let name = "x".repeat(MAX_WORKFLOW_BYTES - empty.len() - 40);
    let draft = imported(&name);
    let original = draft.to_bytes().unwrap();
    assert_eq!(MAX_WORKFLOW_BYTES - original.len(), 40);
    // Compact wire can still fit after the normal pretty encoding runs out
    // of room. Do not reject this valid edit solely by a rough length estimate.
    let mut compacting = imported(&name);
    compacting
        .dispatch(field(
            REV,
            "format",
            Some(Input::Text(char::from(34).to_string().repeat(60))),
        ))
        .unwrap();
    let compact = compacting.to_bytes().unwrap();
    assert_eq!(reopen(&compact).name(), name);
    assert!(compact.len() <= MAX_WORKFLOW_BYTES);
    let small = Input::Text(char::from(34).to_string().repeat(1024));
    assert_refused_atomically(draft, field(REV, "format", Some(small)));
}

#[test]
fn bounded_date_modes_reopen_and_keep_history_and_scope() {
    let mut draft = imported("Exact Date modes synthetic");
    let original = draft.to_bytes().unwrap();
    let head = draft.editor().history_state();
    // Current values are opaque; resubmitting the same bytes remains a no-op.
    draft
        .dispatch(field(
            REV,
            "format",
            Some(Input::Text("exact-format".into())),
        ))
        .unwrap();
    assert_eq!(draft.to_bytes().unwrap(), original);
    assert_eq!(draft.editor().history_state(), head);
    let expected = [
        Some(Input::Text(String::new())),
        Some(Input::Text("  Đơn 0007 \n".into())),
        Some(Input::Variable(id("source_b"))),
        None,
    ];
    for (i, timezone) in expected.into_iter().enumerate() {
        let revision = REV + i as u64;
        let command = field(revision, "timezone", timezone.clone());
        draft.dispatch(command.clone()).unwrap();
        assert_eq!(
            draft.dispatch(command),
            Err(EditError::StaleRevision {
                expected: revision,
                actual: revision + 1
            })
        );
        assert_eq!(draft.editor().undo_depth(), i + 1);
        let bytes = draft.to_bytes().unwrap();
        let reopened = reopen(&bytes);
        let [Node::Action {
            action: Action::Catalog(step),
            ..
        }] = reopened.editor().document().body()
        else {
            panic!("expected one Parse action")
        };
        assert_eq!(step.bindings().inputs.get("timezone"), timezone.as_ref());
        for (key, input) in bindings().inputs {
            assert_eq!(step.bindings().inputs.get(&key), Some(&input));
        }
        assert_eq!(step.bindings().outputs, bindings().outputs);
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
    }
    let before = draft.to_bytes().unwrap();
    assert!(draft
        .dispatch(field(
            REV + 4,
            "timezone",
            Some(Input::Variable(id("local")))
        ))
        .is_err());
    assert_eq!(draft.to_bytes().unwrap(), before);
    for _ in 0..4 {
        draft.dispatch(Command::Undo).unwrap();
    }
    assert_eq!(
        draft.editor().document().body(),
        reopen(&original).editor().document().body()
    );
    assert_eq!(draft.editor().history_state(), head);
    assert_eq!(draft.editor().undo_depth(), 0);
}

#[test]
fn bare_editor_date_binding_scope_has_not_changed() {
    let mut editor = editor();
    editor
        .dispatch(field(REV, "format", Some(oversized_escaped())))
        .unwrap();
    assert_eq!(editor.document().revision(), REV + 1);
    assert_eq!(editor.undo_depth(), 1);
}

#[test]
fn date_parse_initial_insertion_refuses_escaped_wire_without_publishing() {
    let mut draft = imported("Initial Date Parse synthetic");
    let original = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let mut proposed = bindings();
    proposed
        .inputs
        .insert("timezone".into(), oversized_escaped());
    let result = draft.dispatch_with_diagnostic(Command::InsertAction {
        slot: InsertionSlot {
            workflow: id("workflow"),
            revision: REV,
            scope: vec![],
            left: Some(id("step")),
            right: None,
        },
        node_id: id("date_insert"),
        action: action(proposed),
    });
    if result.is_ok() {
        assert!(matches!(draft.to_bytes(), Err(WorkflowError::TooLarge)));
        eprintln!("unguarded Date Parse insert succeeded but bounded v1 wire is TooLarge");
    }
    assert_eq!(result, Err(DraftEditError::WireTooLarge));
    assert_eq!(draft.editor().document().revision(), REV);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);
    assert_eq!(draft.to_bytes().unwrap(), original);
}
