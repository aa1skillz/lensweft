//! Canonical Text Compare authoring plus typed If reference; no execution or I/O.
use lensweft_catalog::{text_compare_fields, TEXT_COMPARE_ID, TEXT_COMPARE_MAX_BYTES};
use lensweft_editor::workflow::{decode, DraftEditError, OpenedWorkflow, WorkflowDraft};
use lensweft_editor::{
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, EditError, EditorSession, Id,
    IfV2Condition, IfV2Target, Input, InsertionSlot, PriorTextTarget, Scalar, Scope, Variable,
    WorkflowDocument,
};

mod own_result;

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}

fn declaration(s: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(s),
        name: "Same caption".into(),
        ty,
        scope,
    }
}

fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Text Compare and typed If",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                1,
                vec![],
                vec![
                    declaration("input_text", Scalar::Text, Scope::Input),
                    declaration("prior_text", Scalar::Text, Scope::Local),
                    declaration("text_output", Scalar::Text, Scope::Output),
                    declaration("flag", Scalar::Boolean, Scope::Output),
                    declaration("other_flag", Scalar::Boolean, Scope::Local),
                    declaration("readonly_flag", Scalar::Boolean, Scope::Input),
                ],
            )
            .unwrap(),
        ),
    )
}

fn compare(
    left: Input,
    right: Input,
    operator: Input,
    destination: &str,
) -> Result<Action, EditError> {
    Action::catalog(
        TEXT_COMPARE_ID,
        1,
        Bindings {
            inputs: [
                ("left".into(), left),
                ("right".into(), right),
                ("operator".into(), operator),
            ]
            .into(),
            outputs: [("result".into(), id(destination))].into(),
        },
    )
}

fn exact_compare(destination: &str) -> Action {
    compare(
        Input::Text("Đơn".into()),
        Input::Text("đơn".into()),
        Input::Text("ne".into()),
        destination,
    )
    .unwrap()
}

fn slot(
    draft: &WorkflowDraft,
    scope: Vec<BranchStep>,
    left: Option<&str>,
    right: Option<&str>,
) -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision: draft.editor().document().revision(),
        scope,
        left: left.map(id),
        right: right.map(id),
    }
}

fn insert(
    draft: &mut WorkflowDraft,
    node: &str,
    action: Action,
    slot: InsertionSlot,
) -> Result<(), DraftEditError> {
    draft.dispatch_with_diagnostic(Command::InsertAction {
        slot,
        node_id: id(node),
        action,
    })
}

fn assert_no_change(draft: &mut WorkflowDraft, command: Command, error: EditError) {
    let before = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    assert_eq!(
        draft.dispatch_with_diagnostic(command),
        Err(DraftEditError::Edit(error))
    );
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
}

#[test]
fn exact_text_compare_fields_and_bounds_remain_inert() {
    let exact_bytes = "é".repeat(TEXT_COMPARE_MAX_BYTES / 2);
    assert_eq!(exact_bytes.len(), TEXT_COMPARE_MAX_BYTES);
    for op in ["eq", "ne", "contains", "starts_with", "ends_with"] {
        assert!(compare(
            Input::Text(exact_bytes.clone()),
            Input::Text(String::new()),
            Input::Text(op.into()),
            "flag"
        )
        .is_ok());
    }
    for (left, right, op) in [
        (
            Input::Text(format!("{exact_bytes}x")),
            Input::Text(String::new()),
            Input::Text("eq".into()),
        ),
        (
            Input::Text(String::new()),
            Input::Text(format!("{exact_bytes}x")),
            Input::Text("eq".into()),
        ),
        (
            Input::Text(String::new()),
            Input::Text(String::new()),
            Input::Text("EQ".into()),
        ),
        (
            Input::Text(String::new()),
            Input::Text(String::new()),
            Input::Variable(id("input_text")),
        ),
        (
            Input::Boolean(false),
            Input::Text(String::new()),
            Input::Text("eq".into()),
        ),
    ] {
        assert_eq!(
            compare(left, right, op, "flag"),
            Err(EditError::InvalidBinding)
        );
    }
    let binding = match exact_compare("flag") {
        Action::Catalog(node) => node.bindings().clone(),
        _ => unreachable!(),
    };
    assert!(Action::catalog(TEXT_COMPARE_ID, 2, binding.clone()).is_err());
    let mut extra = binding;
    extra.outputs.insert("extra".into(), id("other_flag"));
    assert_eq!(
        Action::catalog(TEXT_COMPARE_ID, 1, extra),
        Err(EditError::InvalidBinding)
    );

    let mut draft = draft();
    for (destination, error) in [
        ("readonly_flag", EditError::InvalidScope),
        ("undeclared", EditError::InvalidScope),
        ("text_output", EditError::InvalidBinding),
    ] {
        let here = slot(&draft, vec![], None, None);
        assert_no_change(
            &mut draft,
            Command::InsertAction {
                slot: here,
                node_id: id("compare"),
                action: exact_compare(destination),
            },
            error,
        );
    }
    let here = slot(&draft, vec![], None, None);
    own_result::is_made_in_one_edit(
        &draft,
        Command::InsertActionWithLocals {
            slot: here,
            node_id: id("compare"),
            action: exact_compare("unborn"),
            variables: vec![Variable {
                name: "Fresh inline Boolean fixture".into(),
                ..declaration("unborn", Scalar::Boolean, Scope::Local)
            }],
        },
    );
}

#[test]
fn text_compare_consumes_exact_prior_text_and_produces_a_real_typed_if_reference() {
    let mut draft = draft();
    let candidate = compare(
        Input::Variable(id("prior_text")),
        Input::Variable(id("input_text")),
        Input::Text("contains".into()),
        "flag",
    )
    .unwrap();
    let here = slot(&draft, vec![], None, None);
    assert_no_change(
        &mut draft,
        Command::InsertAction {
            slot: here.clone(),
            node_id: id("compare"),
            action: candidate.clone(),
        },
        EditError::InvalidScope,
    );

    let trim = Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), Input::Text(" Đơn ".into()))].into(),
            outputs: [("text".into(), id("prior_text"))].into(),
        },
    )
    .unwrap();
    insert(&mut draft, "trim", trim, here).unwrap();
    let after_trim = slot(&draft, vec![], Some("trim"), None);
    let [left, right, operator, result] = text_compare_fields().unwrap();
    for field in [left, right] {
        let choices = draft
            .editor()
            .prior_produced_text_sources(
                PriorTextTarget::Insert(&after_trim),
                TEXT_COMPARE_ID,
                1,
                field,
                None,
            )
            .unwrap();
        assert_eq!(choices, vec![&id("prior_text")]);
    }
    for field in [operator, result] {
        assert_eq!(
            draft.editor().prior_produced_text_sources(
                PriorTextTarget::Insert(&after_trim),
                TEXT_COMPARE_ID,
                1,
                field,
                None,
            ),
            Err(EditError::InvalidBinding)
        );
    }
    insert(&mut draft, "compare", candidate, after_trim).unwrap();
    let after_compare = slot(&draft, vec![], Some("compare"), None);
    assert_eq!(
        draft
            .editor()
            .if_v2_sources(IfV2Target::Insert(&after_compare))
            .unwrap(),
        vec![&id("flag"), &id("readonly_flag")]
    );
    assert_eq!(
        draft
            .editor()
            .prior_produced_text_sources(
                PriorTextTarget::Insert(&after_compare),
                TEXT_COMPARE_ID,
                1,
                left,
                None,
            )
            .unwrap(),
        vec![&id("prior_text")]
    );
    draft
        .dispatch(Command::InsertIfV2 {
            slot: after_compare,
            node_id: id("decision"),
            condition: IfV2Condition::Variable(id("flag")),
        })
        .unwrap();
    let wire = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("typed workflow must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);

    let revision = draft.editor().document().revision();
    assert_no_change(
        &mut draft,
        Command::SetBinding {
            workflow: id("flow"),
            revision,
            node_id: id("compare"),
            binding: Binding::Field {
                action: TEXT_COMPARE_ID.into(),
                version: 1,
                change: Change::Output {
                    key: "result".into(),
                    value: Some(id("other_flag")),
                },
            },
        },
        EditError::InvalidScope,
    );
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().undo_depth(), 2);
    assert_eq!(draft.editor().document().body().len(), 2);
}

#[test]
fn compare_boolean_is_available_after_both_arms_only_and_rechecks_a_deleted_writer() {
    let mut draft = draft();
    let here = slot(&draft, vec![], None, None);
    draft
        .dispatch(Command::InsertIf {
            slot: here,
            node_id: id("fork"),
            condition: false,
        })
        .unwrap();
    let arm = |branch| {
        vec![BranchStep {
            parent: id("fork"),
            branch,
        }]
    };
    let left = slot(&draft, arm(Branch::Then), None, None);
    insert(
        &mut draft,
        "left_compare",
        exact_compare("other_flag"),
        left,
    )
    .unwrap();
    let after_fork = slot(&draft, vec![], Some("fork"), None);
    let use_result = |slot| Command::InsertIfV2 {
        slot,
        node_id: id("reading"),
        condition: IfV2Condition::Variable(id("other_flag")),
    };
    assert_no_change(&mut draft, use_result(after_fork), EditError::InvalidScope);
    let right = slot(&draft, arm(Branch::Else), None, None);
    insert(
        &mut draft,
        "right_compare",
        exact_compare("other_flag"),
        right,
    )
    .unwrap();
    let after_fork = slot(&draft, vec![], Some("fork"), None);
    draft.dispatch(use_result(after_fork)).unwrap();
    let revision = draft.editor().document().revision();
    assert_no_change(
        &mut draft,
        Command::DeleteAction {
            workflow: id("flow"),
            revision,
            scope: arm(Branch::Then),
            node_id: id("left_compare"),
        },
        EditError::InvalidScope,
    );
}
