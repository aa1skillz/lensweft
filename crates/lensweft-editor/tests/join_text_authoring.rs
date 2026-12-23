use lensweft_catalog::{resolve, Kind, Role, TEXT_JOIN_ID};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, EditError, EditorSession, Id,
    Input, InsertionSlot, PriorTextTarget, Scalar, Scope, Variable, WorkflowDocument,
};
fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn reference(s: &str) -> Input {
    Input::Variable(id(s))
}
fn text(s: &str) -> Input {
    Input::Text(s.into())
}
fn variable(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: "Same caption".into(),
        ty,
        scope,
    }
}
fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Join",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                1,
                vec![],
                vec![
                    variable("parts", Scalar::List, Scope::Local),
                    variable("other", Scalar::List, Scope::Output),
                    variable("delimiter", Scalar::Text, Scope::Local),
                    variable("out", Scalar::Text, Scope::Output),
                    variable("wrong", Scalar::Json, Scope::Local),
                    variable("host", Scalar::Text, Scope::Input),
                ],
            )
            .unwrap(),
        ),
    )
}
fn gap(
    d: &WorkflowDraft,
    scope: Vec<BranchStep>,
    left: Option<&str>,
    right: Option<&str>,
) -> InsertionSlot {
    InsertionSlot {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope,
        left: left.map(id),
        right: right.map(id),
    }
}
fn insert(
    d: &WorkflowDraft,
    scope: Vec<BranchStep>,
    left: Option<&str>,
    right: Option<&str>,
    node: &str,
    action: Action,
) -> Command {
    Command::InsertAction {
        slot: gap(d, scope, left, right),
        node_id: id(node),
        action,
    }
}
fn split(destination: &str) -> Action {
    Action::catalog(
        "text.split",
        1,
        Bindings {
            inputs: [
                ("text".into(), text("::Đơn::::2026::")),
                ("delimiter".into(), text("::")),
            ]
            .into(),
            outputs: [("parts".into(), id(destination))].into(),
        },
    )
    .unwrap()
}
fn join(parts: Input, delimiter: Input, destination: &str) -> Result<Action, EditError> {
    Action::catalog(
        TEXT_JOIN_ID,
        1,
        Bindings {
            inputs: [("parts".into(), parts), ("delimiter".into(), delimiter)].into(),
            outputs: [("text".into(), id(destination))].into(),
        },
    )
}
fn reject(d: &mut WorkflowDraft, command: Command, error: EditError) {
    let wire = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let depth = d.editor().undo_depth();
    assert_eq!(d.dispatch(command), Err(error));
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(d.editor().undo_depth(), depth);
}
#[test]
fn join_required_prior_list_and_exact_text_delimiter_roundtrip_edit_and_undo() {
    let mut d = draft();
    let cmd = insert(&d, vec![], None, None, "split", split("parts"));
    d.dispatch(cmd).unwrap();
    let trim = Action::catalog(
        "text.trim",
        1,
        Bindings {
            inputs: [("text".into(), text(" :: "))].into(),
            outputs: [("text".into(), id("delimiter"))].into(),
        },
    )
    .unwrap();
    let cmd = insert(&d, vec![], Some("split"), None, "trim", trim);
    d.dispatch(cmd).unwrap();
    let entry = resolve(TEXT_JOIN_ID, Some(1)).unwrap();
    let Kind::Action(action) = &entry.kind else {
        panic!()
    };
    let field = action
        .fields
        .iter()
        .find(|field| field.key == "parts" && field.role == Role::VariableInput)
        .unwrap();
    let at = gap(&d, vec![], Some("trim"), None);
    assert_eq!(
        d.editor()
            .prior_produced_structured_sources(
                PriorTextTarget::Insert(&at),
                TEXT_JOIN_ID,
                1,
                field,
                None
            )
            .unwrap(),
        vec![&id("parts")]
    );
    let cmd = insert(
        &d,
        vec![],
        Some("trim"),
        None,
        "join",
        join(reference("parts"), reference("delimiter"), "out").unwrap(),
    );
    d.dispatch(cmd).unwrap();
    let wire = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let history = d.editor().history_state();
    let edit = Command::SetBinding {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        node_id: id("join"),
        binding: Binding::Field {
            action: TEXT_JOIN_ID.into(),
            version: 1,
            change: Change::Input {
                key: "delimiter".into(),
                value: Some(text("")),
            },
        },
    };
    d.dispatch(edit).unwrap();
    assert_eq!(d.editor().undo_depth(), 4);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(
        d.editor().document().body(),
        reopened.editor().document().body()
    );
}
#[test]
fn join_refuses_forward_wrong_list_alias_literal_and_one_branch_producer() {
    assert!(join(text("[]"), text(","), "out").is_err());
    assert!(join(reference("parts"), text(&"x".repeat(8193)), "out").is_err());
    assert!(join(reference("parts"), reference("out"), "out").is_err());
    assert!(WorkflowDocument::with_variables(
        id("flow"),
        1,
        vec![],
        vec![variable("host", Scalar::List, Scope::Input)]
    )
    .is_err());
    let mut d = draft();
    for (name, error) in [
        ("parts", EditError::InvalidScope),
        ("wrong", EditError::InvalidBinding),
        ("missing", EditError::InvalidScope),
    ] {
        let cmd = insert(
            &d,
            vec![],
            None,
            None,
            "join",
            join(reference(name), text(","), "out").unwrap(),
        );
        reject(&mut d, cmd, error);
    }
    let cmd = Command::InsertIf {
        slot: gap(&d, vec![], None, None),
        node_id: id("if"),
        condition: true,
    };
    d.dispatch(cmd).unwrap();
    let branch = |branch| {
        vec![BranchStep {
            parent: id("if"),
            branch,
        }]
    };
    let cmd = insert(
        &d,
        branch(Branch::Then),
        None,
        None,
        "then_split",
        split("parts"),
    );
    d.dispatch(cmd).unwrap();
    let cmd = insert(
        &d,
        vec![],
        Some("if"),
        None,
        "join",
        join(reference("parts"), text(","), "out").unwrap(),
    );
    reject(&mut d, cmd, EditError::InvalidScope);
    let cmd = insert(
        &d,
        branch(Branch::Else),
        None,
        None,
        "else_split",
        split("parts"),
    );
    d.dispatch(cmd).unwrap();
    let cmd = insert(
        &d,
        vec![],
        Some("if"),
        None,
        "join",
        join(reference("parts"), text(","), "out").unwrap(),
    );
    d.dispatch(cmd).unwrap();
    let delimiter = Command::SetBinding {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        node_id: id("join"),
        binding: Binding::Field {
            action: TEXT_JOIN_ID.into(),
            version: 1,
            change: Change::Input {
                key: "delimiter".into(),
                value: Some(reference("delimiter")),
            },
        },
    };
    reject(&mut d, delimiter, EditError::InvalidScope);
}

#[test]
fn saved_join_edit_all_pins_prior_list_and_keeps_invalid_edit_atomic() {
    let mut d = draft();
    for (left, node, destination) in [
        (None, "split", "parts"),
        (Some("split"), "split_other", "other"),
    ] {
        let cmd = insert(&d, vec![], left, None, node, split(destination));
        d.dispatch(cmd).unwrap();
    }
    let cmd = insert(
        &d,
        vec![],
        Some("split_other"),
        None,
        "join",
        join(reference("parts"), text(","), "out").unwrap(),
    );
    d.dispatch(cmd).unwrap();
    let before = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let depth = d.editor().undo_depth();
    let revision = d.editor().document().revision();
    let row = resolve(TEXT_JOIN_ID, Some(1)).unwrap();
    let Kind::Action(desc) = &row.kind else {
        panic!()
    };
    let field = &desc.fields[0];
    let workflow = id("flow");
    let node = id("join");
    let saved = PriorTextTarget::Saved {
        workflow: &workflow,
        revision,
        node: &node,
    };
    assert_eq!(
        d.editor()
            .prior_produced_structured_sources(saved, TEXT_JOIN_ID, 1, field, Some(&id("out")))
            .unwrap(),
        vec![&id("parts"), &id("other")]
    );
    let edit = |revision, source, delimiter| {
        let Action::Catalog(action) = join(reference(source), text(delimiter), "out").unwrap()
        else {
            panic!()
        };
        Command::SetBinding {
            workflow: id("flow"),
            revision,
            node_id: id("join"),
            binding: Binding::Catalog(action),
        }
    };
    let cmd = edit(revision, "wrong", "");
    reject(&mut d, cmd, EditError::InvalidBinding);
    d.dispatch(edit(revision, "other", "")).unwrap();
    assert_eq!(d.editor().undo_depth(), depth + 1);
    let changed = d.to_bytes().unwrap();
    assert_ne!(changed, before);
    let OpenedWorkflow::Editable(reopened) = decode(&changed).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.to_bytes().unwrap(), changed);
    assert!(d
        .editor()
        .prior_produced_structured_sources(saved, TEXT_JOIN_ID, 1, field, None)
        .is_err());
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().history_state(), history);
    let OpenedWorkflow::Editable(original) = decode(&before).unwrap() else {
        panic!()
    };
    assert_eq!(
        d.editor().document().body(),
        original.editor().document().body()
    );
}
