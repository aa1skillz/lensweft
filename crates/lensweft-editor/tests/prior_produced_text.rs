use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, EditError, EditorSession, Id,
    Input, InsertionSlot, PriorTextTarget, Scalar, Scope, Variable, WorkflowDocument,
};
use std::collections::BTreeMap;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}
fn var(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    }
}
fn draft() -> WorkflowDraft {
    let variables = vec![
        var("source", Scalar::Text, Scope::Input),
        var("trimmed", Scalar::Text, Scope::Output),
        var("local", Scalar::Text, Scope::Local),
        var("result", Scalar::Text, Scope::Output),
        var("other", Scalar::Text, Scope::Output),
        var("wrong", Scalar::Boolean, Scope::Output),
        var("format_values", Scalar::Record, Scope::Input),
    ];
    let document = WorkflowDocument::with_variables(id("flow"), 1, vec![], variables).unwrap();
    WorkflowDraft::new("Trim and replace", EditorSession::new(document))
}
fn slot(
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
fn text_action(name: &str, source: &str, destination: &str) -> Action {
    let mut inputs = BTreeMap::from([("text".into(), Input::Variable(id(source)))]);
    if name == "text.replace" {
        inputs.insert("from".into(), Input::Text("/".into()));
        inputs.insert("to".into(), Input::Text("-".into()));
    }
    let key = if name == "text.sanitize_filename" {
        "name"
    } else {
        "text"
    };
    Action::catalog(
        name,
        1,
        Bindings {
            inputs,
            outputs: BTreeMap::from([(key.into(), id(destination))]),
        },
    )
    .unwrap()
}
fn insert(
    d: &mut WorkflowDraft,
    scope: Vec<BranchStep>,
    left: Option<&str>,
    right: Option<&str>,
    node: &str,
    action: Action,
) -> Result<(), EditError> {
    d.dispatch(Command::InsertAction {
        slot: slot(d, scope, left, right),
        node_id: id(node),
        action,
    })
}
fn set(d: &WorkflowDraft, node: &str, action: &str, change: Change) -> Command {
    Command::SetBinding {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        node_id: id(node),
        binding: Binding::Field {
            action: action.into(),
            version: 1,
            change,
        },
    }
}
fn reject(d: &mut WorkflowDraft, command: Command, err: EditError) {
    let before = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let undo = d.editor().undo_depth();
    assert_eq!(d.dispatch(command), Err(err));
    assert_eq!(d.to_bytes().unwrap(), before);
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(d.editor().undo_depth(), undo);
}
fn insertion(
    d: &WorkflowDraft,
    scope: Vec<BranchStep>,
    left: Option<&str>,
    right: Option<&str>,
    node: &str,
    action: Action,
) -> Command {
    Command::InsertAction {
        slot: slot(d, scope, left, right),
        node_id: id(node),
        action,
    }
}

#[test]
fn authored_trim_then_replace_accepts_previous_output_and_local_with_lossless_reopen_and_undo() {
    for intermediate in ["trimmed", "local"] {
        let mut d = draft();
        insert(
            &mut d,
            vec![],
            None,
            None,
            "trim",
            text_action("text.trim", "source", intermediate),
        )
        .unwrap();
        let before = d.editor().document().body().to_vec();
        let initial_history = d.editor().history_state();
        insert(
            &mut d,
            vec![],
            Some("trim"),
            None,
            "replace",
            text_action("text.replace", intermediate, "result"),
        )
        .unwrap();
        let saved = d.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
            panic!("authored prior reference must reopen")
        };
        assert_eq!(reopened.to_bytes().unwrap(), saved);
        assert_eq!(reopened.editor().document().body().len(), 2);
        assert_eq!(reopened.editor().undo_depth(), 0);
        assert_eq!(d.editor().undo_depth(), 2);
        d.dispatch(Command::Undo).unwrap();
        assert_eq!(d.editor().document().body(), before);
        assert_eq!(d.editor().history_state(), initial_history);
    }
}

#[test]
fn rejects_forward_same_node_missing_wrong_type_and_unsupported_consumer_atomically() {
    let mut d = draft();
    for (source, destination, expected) in [
        ("trimmed", "result", EditError::InvalidScope),
        ("result", "result", EditError::InvalidScope),
        ("missing", "result", EditError::InvalidScope),
        ("wrong", "result", EditError::InvalidBinding),
    ] {
        let cmd = insertion(
            &d,
            vec![],
            None,
            None,
            "replace",
            text_action("text.replace", source, destination),
        );
        reject(&mut d, cmd, expected);
    }
    insert(
        &mut d,
        vec![],
        None,
        None,
        "trim",
        text_action("text.trim", "source", "trimmed"),
    )
    .unwrap();
    let alias = insertion(
        &d,
        vec![],
        Some("trim"),
        None,
        "next",
        text_action("text.replace", "trimmed", "trimmed"),
    );
    reject(&mut d, alias, EditError::InvalidScope);
    // Sanitize and Regex are now exact admitted Text consumers. Retain
    // the unsupported-consumer negative with still-opaque Text Format.
    let format = Action::catalog(
        "text.format",
        1,
        Bindings {
            inputs: [
                ("template".into(), Input::Variable(id("trimmed"))),
                ("values".into(), Input::Variable(id("format_values"))),
            ]
            .into(),
            outputs: [("text".into(), id("result"))].into(),
        },
    )
    .unwrap();
    let unsupported = insertion(&d, vec![], Some("trim"), None, "next", format);
    reject(&mut d, unsupported, EditError::InvalidScope);
    let cmd = insertion(
        &d,
        vec![],
        None,
        Some("trim"),
        "forward",
        text_action("text.replace", "trimmed", "result"),
    );
    reject(&mut d, cmd, EditError::InvalidScope);
}

#[test]
fn saved_binding_and_producer_edits_recheck_live_order_before_one_atomic_undo() {
    let mut d = draft();
    insert(
        &mut d,
        vec![],
        None,
        None,
        "trim",
        text_action("text.trim", "source", "trimmed"),
    )
    .unwrap();
    insert(
        &mut d,
        vec![],
        Some("trim"),
        None,
        "replace",
        text_action("text.replace", "source", "result"),
    )
    .unwrap();
    let before = d.editor().document().body().to_vec();
    let history = d.editor().history_state();
    let bind = set(
        &d,
        "replace",
        "text.replace",
        Change::Input {
            key: "text".into(),
            value: Some(Input::Variable(id("trimmed"))),
        },
    );
    d.dispatch(bind.clone()).unwrap();
    assert_eq!(d.editor().undo_depth(), 3);
    let actual = d.editor().document().revision();
    reject(
        &mut d,
        bind,
        EditError::StaleRevision {
            expected: actual - 1,
            actual,
        },
    );
    let rebind = set(
        &d,
        "trim",
        "text.trim",
        Change::Output {
            key: "text".into(),
            value: Some(id("other")),
        },
    );
    reject(&mut d, rebind, EditError::InvalidScope);
    let del = Command::DeleteAction {
        workflow: id("flow"),
        revision: actual,
        scope: vec![],
        node_id: id("trim"),
    };
    reject(&mut d, del, EditError::InvalidScope);
    let mov = Command::MoveAction {
        slot: slot(&d, vec![], Some("replace"), None),
        node_id: id("trim"),
    };
    reject(&mut d, mov, EditError::InvalidScope);
    let self_read = set(
        &d,
        "replace",
        "text.replace",
        Change::Input {
            key: "text".into(),
            value: Some(Input::Variable(id("result"))),
        },
    );
    reject(&mut d, self_read, EditError::InvalidScope);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().document().body(), before);
    assert_eq!(d.editor().history_state(), history);
}

#[test]
fn prior_outputs_require_definite_assignment_on_every_branch_path_and_join() {
    let mut d = draft();
    let branch = |branch| {
        vec![BranchStep {
            parent: id("if"),
            branch,
        }]
    };
    d.dispatch(Command::InsertIf {
        slot: slot(&d, vec![], None, None),
        node_id: id("if"),
        condition: true,
    })
    .unwrap();
    insert(
        &mut d,
        branch(Branch::Then),
        None,
        None,
        "then_trim",
        text_action("text.trim", "source", "trimmed"),
    )
    .unwrap();
    let unavailable = insertion(
        &d,
        branch(Branch::Else),
        None,
        None,
        "else_consumer",
        text_action("text.replace", "trimmed", "result"),
    );
    reject(&mut d, unavailable, EditError::InvalidScope);
    let joined = insertion(
        &d,
        vec![],
        Some("if"),
        None,
        "join",
        text_action("text.replace", "trimmed", "result"),
    );
    reject(&mut d, joined, EditError::InvalidScope);
    insert(
        &mut d,
        branch(Branch::Then),
        Some("then_trim"),
        None,
        "then_consumer",
        text_action("text.replace", "trimmed", "other"),
    )
    .unwrap();
    insert(
        &mut d,
        branch(Branch::Else),
        None,
        None,
        "else_trim",
        text_action("text.trim", "source", "trimmed"),
    )
    .unwrap();
    insert(
        &mut d,
        vec![],
        Some("if"),
        None,
        "join",
        text_action("text.replace", "trimmed", "result"),
    )
    .unwrap();
    let saved = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.to_bytes().unwrap(), saved);
    let del = Command::DeleteAction {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: branch(Branch::Else),
        node_id: id("else_trim"),
    };
    reject(&mut d, del, EditError::InvalidScope);
}

fn prior_text_field(
    action: &str,
    role: lensweft_catalog::Role,
    key: &str,
) -> &'static lensweft_catalog::Field {
    let entry = lensweft_catalog::resolve(action, Some(1)).unwrap();
    let lensweft_catalog::Kind::Action(descriptor) = &entry.kind else {
        panic!("not an Action");
    };
    descriptor
        .fields
        .iter()
        .find(|field| field.role == role && field.key == key)
        .unwrap()
}

#[test]
fn picker_projects_only_prior_text_at_the_exact_gap_or_saved_node() {
    use lensweft_catalog::Role;
    let mut d = draft();
    for (node, left, destination) in [
        ("local_writer", None, "local"),
        ("prior_writer", Some("local_writer"), "trimmed"),
        ("result_writer", Some("prior_writer"), "result"),
    ] {
        insert(
            &mut d,
            vec![],
            left,
            None,
            node,
            text_action("text.trim", "source", destination),
        )
        .unwrap();
    }
    insert(
        &mut d,
        vec![],
        Some("result_writer"),
        None,
        "saved",
        text_action("text.replace", "source", "result"),
    )
    .unwrap();
    let before = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let undo = d.editor().undo_depth();
    let field = prior_text_field("text.replace", Role::Input, "text");
    let picker = |slot: InsertionSlot, output: Option<&Id>| {
        d.editor().prior_produced_text_sources(
            PriorTextTarget::Insert(&slot),
            "text.replace",
            1,
            field,
            output,
        )
    };
    assert!(picker(slot(&d, vec![], None, Some("local_writer")), None)
        .unwrap()
        .is_empty());
    assert_eq!(
        picker(
            slot(&d, vec![], Some("local_writer"), Some("prior_writer")),
            None
        )
        .unwrap(),
        vec![&id("local")]
    );
    assert_eq!(
        picker(
            slot(&d, vec![], Some("result_writer"), Some("saved")),
            Some(&id("local"))
        )
        .unwrap(),
        vec![&id("trimmed"), &id("result")],
    );
    assert_eq!(
        picker(slot(&d, vec![], Some("local_writer"), Some("saved")), None),
        Err(EditError::InvalidAnchors)
    );
    let workflow = id("flow");
    let node = id("saved");
    let rev = d.editor().document().revision();
    let saved = PriorTextTarget::Saved {
        workflow: &workflow,
        revision: rev,
        node: &node,
    };
    let offered = d
        .editor()
        .prior_produced_text_sources(saved, "text.replace", 1, field, None)
        .unwrap();
    // Stable declaration order, not writer order or labels. The saved
    // destination was assigned earlier by another node, but cannot self-read.
    assert_eq!(offered, vec![&id("trimmed"), &id("local")]);
    assert_eq!(
        d.editor().prior_produced_text_sources(
            saved,
            "text.trim",
            1,
            prior_text_field("text.trim", Role::Input, "text"),
            None
        ),
        Err(EditError::InvalidBinding),
    );
    assert_eq!(
        d.editor().prior_produced_text_sources(
            saved,
            "text.replace",
            1,
            prior_text_field("text.replace", Role::Output, "text"),
            None
        ),
        Err(EditError::InvalidBinding),
    );
    assert_eq!(
        d.editor()
            .prior_produced_text_sources(saved, "text.replace", 2, field, None),
        Err(EditError::InvalidBinding),
    );
    assert_eq!(d.to_bytes().unwrap(), before);
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(d.editor().undo_depth(), undo);
    let chosen = (*offered[0]).clone();
    let change = set(
        &d,
        "saved",
        "text.replace",
        Change::Input {
            key: "text".into(),
            value: Some(Input::Variable(chosen)),
        },
    );
    d.dispatch(change).unwrap();
    assert_eq!(d.editor().undo_depth(), undo + 1);
    assert_eq!(
        d.editor()
            .prior_produced_text_sources(saved, "text.replace", 1, field, None),
        Err(EditError::StaleRevision {
            expected: rev,
            actual: rev + 1
        }),
    );
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().undo_depth(), undo);
    assert_eq!(d.editor().history_state(), history);
}

#[test]
fn picker_shares_branch_intersection_and_clobber_with_authoritative_admission() {
    use lensweft_catalog::Role;
    let mut d = draft();
    let field = prior_text_field("text.replace", Role::Input, "text");
    let branch = |branch| {
        vec![BranchStep {
            parent: id("choice"),
            branch,
        }]
    };
    let offered = |d: &WorkflowDraft, scope, left: Option<&str>, right: Option<&str>| {
        d.editor()
            .prior_produced_text_sources(
                PriorTextTarget::Insert(&slot(d, scope, left, right)),
                "text.replace",
                1,
                field,
                None,
            )
            .map(|ids| ids.into_iter().cloned().collect::<Vec<_>>())
    };
    insert(
        &mut d,
        vec![],
        None,
        None,
        "prefix",
        text_action("text.trim", "source", "local"),
    )
    .unwrap();
    d.dispatch(Command::InsertIf {
        slot: slot(&d, vec![], Some("prefix"), None),
        node_id: id("choice"),
        condition: true,
    })
    .unwrap();
    insert(
        &mut d,
        branch(Branch::Then),
        None,
        None,
        "taken",
        text_action("text.trim", "source", "trimmed"),
    )
    .unwrap();
    assert_eq!(
        offered(&d, branch(Branch::Then), Some("taken"), None).unwrap(),
        vec![id("trimmed"), id("local")]
    );
    assert_eq!(
        offered(&d, branch(Branch::Else), None, None).unwrap(),
        vec![id("local")]
    );
    assert_eq!(
        offered(&d, vec![], Some("choice"), None).unwrap(),
        vec![id("local")]
    );
    let denied = insertion(
        &d,
        vec![],
        Some("choice"),
        None,
        "downstream",
        text_action("text.replace", "trimmed", "result"),
    );
    reject(&mut d, denied, EditError::InvalidScope);
    insert(
        &mut d,
        branch(Branch::Else),
        None,
        None,
        "untaken",
        text_action("text.replace", "source", "trimmed"),
    )
    .unwrap();
    assert_eq!(
        offered(&d, vec![], Some("choice"), None).unwrap(),
        vec![id("trimmed"), id("local")]
    );
    insert(
        &mut d,
        branch(Branch::Else),
        Some("untaken"),
        None,
        "clobber",
        Action::catalog(
            "text.format",
            1,
            Bindings {
                inputs: [
                    ("template".into(), Input::Text("opaque template".into())),
                    ("values".into(), Input::Variable(id("format_values"))),
                ]
                .into(),
                outputs: [("text".into(), id("trimmed"))].into(),
            },
        )
        .unwrap(),
    )
    .unwrap();
    // A non-admitted writer in an untaken branch kills provenance at the join.
    // Sanitize is now admitted; opaque Text Format remains non-admitted.
    assert_eq!(
        offered(&d, vec![], Some("choice"), None).unwrap(),
        vec![id("local")]
    );
    let denied = insertion(
        &d,
        vec![],
        Some("choice"),
        None,
        "downstream",
        text_action("text.replace", "trimmed", "result"),
    );
    reject(&mut d, denied, EditError::InvalidScope);
    assert_eq!(
        offered(
            &d,
            vec![BranchStep {
                parent: id("prefix"),
                branch: Branch::Then
            }],
            None,
            None
        ),
        Err(EditError::InvalidScope),
    );
    let mut foreign = slot(&d, vec![], Some("choice"), None);
    foreign.workflow = id("another_flow");
    assert_eq!(
        d.editor().prior_produced_text_sources(
            PriorTextTarget::Insert(&foreign),
            "text.replace",
            1,
            field,
            None
        ),
        Err(EditError::WrongWorkflow),
    );
    insert(
        &mut d,
        vec![],
        Some("choice"),
        None,
        "downstream",
        text_action("text.replace", "local", "result"),
    )
    .unwrap();
}

#[test]
fn r4_prior_source_advisories_follow_exact_live_pool_and_first_failure() {
    use lensweft_catalog::Role;
    use lensweft_editor::PriorSourceAvailability as A;
    let mut d = draft();
    for (node, left, dest) in [
        ("before", None, "trimmed"),
        ("later", Some("before"), "local"),
    ] {
        insert(
            &mut d,
            vec![],
            left,
            None,
            node,
            text_action("text.trim", "source", dest),
        )
        .unwrap();
    }
    let at = slot(&d, vec![], Some("before"), Some("later"));
    let exact = prior_text_field("text.replace", Role::Input, "text");
    let target = PriorTextTarget::Insert(&at);
    let history = d.editor().history_state();
    let bytes = d.to_bytes().unwrap();
    let choices = d
        .editor()
        .prior_source_advisories(target, "text.replace", 1, exact, Some(&id("result")))
        .unwrap();
    let reasons: Vec<_> = choices
        .iter()
        .map(|r| (r.variable.id.as_str(), r.availability))
        .collect();
    assert_eq!(
        reasons,
        [
            ("source", A::WorkflowInputSeparate),
            ("trimmed", A::AvailablePrior),
            ("local", A::NotProvenBefore),
            ("result", A::OwnDestination),
            ("other", A::NoDeclaredWriter),
            (
                "wrong",
                A::WrongType {
                    expected: Scalar::Text,
                    actual: Scalar::Boolean
                }
            ),
            (
                "format_values",
                A::WrongType {
                    expected: Scalar::Text,
                    actual: Scalar::Record
                }
            ),
        ]
    );
    let old_pool = d
        .editor()
        .prior_produced_text_sources(target, "text.replace", 1, exact, Some(&id("result")))
        .unwrap();
    assert_eq!(
        choices
            .iter()
            .filter(|r| r.availability == A::AvailablePrior)
            .map(|r| &r.variable.id)
            .collect::<Vec<_>>(),
        old_pool
    );
    // Same key with opposite role and wrong version must not acquire advisory capability.
    assert_eq!(
        d.editor().prior_source_advisories(
            target,
            "text.replace",
            1,
            prior_text_field("text.replace", Role::Output, "text"),
            None
        ),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(
        d.editor()
            .prior_source_advisories(target, "text.replace", 2, exact, None),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(d.to_bytes().unwrap(), bytes);
    assert_eq!(d.editor().history_state(), history);
    // Saved destination is excluded even if earlier action assigned it.
    let now = slot(&d, vec![], Some("later"), None);
    d.dispatch(Command::InsertAction {
        slot: now,
        node_id: id("replace"),
        action: text_action("text.replace", "trimmed", "local"),
    })
    .unwrap();
    assert!(matches!(
        d.editor()
            .prior_source_advisories(target, "text.replace", 1, exact, None),
        Err(EditError::StaleRevision { .. })
    ));
    let workflow = id("flow");
    let saved = id("replace");
    let at_saved = PriorTextTarget::Saved {
        workflow: &workflow,
        revision: d.editor().document().revision(),
        node: &saved,
    };
    let rows = d
        .editor()
        .prior_source_advisories(at_saved, "text.replace", 1, exact, None)
        .unwrap();
    assert_eq!(
        rows.iter()
            .find(|r| r.variable.id == id("local"))
            .unwrap()
            .availability,
        A::OwnDestination
    );
    assert_eq!(
        rows.iter()
            .find(|r| r.variable.id == id("trimmed"))
            .unwrap()
            .availability,
        A::AvailablePrior
    );
}

#[test]
fn r4_prior_source_advisories_never_infer_branch_proof_or_promote_shape_only_output() {
    use lensweft_catalog::Role;
    use lensweft_editor::PriorSourceAvailability as A;
    let mut d = draft();
    let branch = |branch| {
        vec![BranchStep {
            parent: id("if"),
            branch,
        }]
    };
    d.dispatch(Command::InsertIf {
        slot: slot(&d, vec![], None, None),
        node_id: id("if"),
        condition: true,
    })
    .unwrap();
    insert(
        &mut d,
        branch(Branch::Then),
        None,
        None,
        "then_trim",
        text_action("text.trim", "source", "trimmed"),
    )
    .unwrap();
    let exact = prior_text_field("text.replace", Role::Input, "text");
    let at = slot(&d, vec![], Some("if"), None);
    let rows = d
        .editor()
        .prior_source_advisories(PriorTextTarget::Insert(&at), "text.replace", 1, exact, None)
        .unwrap();
    assert_eq!(
        rows.iter()
            .find(|r| r.variable.id == id("trimmed"))
            .unwrap()
            .availability,
        A::NotProvenBefore
    );
    insert(
        &mut d,
        branch(Branch::Else),
        None,
        None,
        "else_trim",
        text_action("text.trim", "source", "trimmed"),
    )
    .unwrap();
    let at = slot(&d, vec![], Some("if"), None);
    let rows = d
        .editor()
        .prior_source_advisories(PriorTextTarget::Insert(&at), "text.replace", 1, exact, None)
        .unwrap();
    assert_eq!(
        rows.iter()
            .find(|r| r.variable.id == id("trimmed"))
            .unwrap()
            .availability,
        A::AvailablePrior
    );
    // Wrong workflow remains an actual proof refusal, not a fabricated row reason.
    let mut foreign = at.clone();
    foreign.workflow = id("foreign");
    assert_eq!(
        d.editor().prior_source_advisories(
            PriorTextTarget::Insert(&foreign),
            "text.replace",
            1,
            exact,
            None
        ),
        Err(EditError::WrongWorkflow)
    );
}

#[test]
fn sanitize_prior_source_and_name_are_exact_in_insert_saved_picker_and_undo() {
    use lensweft_catalog::Role;
    for (first, second) in [
        ("text.sanitize_filename", "text.trim"),
        ("text.trim", "text.sanitize_filename"),
    ] {
        let mut d = draft();
        let forward = insertion(
            &d,
            vec![],
            None,
            None,
            "consumer",
            text_action(second, "trimmed", "result"),
        );
        reject(&mut d, forward, EditError::InvalidScope);
        insert(
            &mut d,
            vec![],
            None,
            None,
            "producer",
            text_action(first, "source", "trimmed"),
        )
        .unwrap();
        let initial = d.editor().document().body().to_vec();
        let history = d.editor().history_state();
        let gap = slot(&d, vec![], Some("producer"), None);
        let field = prior_text_field(second, Role::Input, "text");
        assert_eq!(
            d.editor()
                .prior_produced_text_sources(PriorTextTarget::Insert(&gap), second, 1, field, None)
                .unwrap(),
            vec![&id("trimmed")]
        );
        assert!(d
            .editor()
            .prior_produced_text_sources(
                PriorTextTarget::Insert(&gap),
                second,
                1,
                field,
                Some(&id("trimmed"))
            )
            .unwrap()
            .is_empty());
        let alias = insertion(
            &d,
            vec![],
            Some("producer"),
            None,
            "consumer",
            text_action(second, "trimmed", "trimmed"),
        );
        reject(&mut d, alias, EditError::InvalidScope);
        insert(
            &mut d,
            vec![],
            Some("producer"),
            None,
            "consumer",
            text_action(second, "source", "result"),
        )
        .unwrap();
        let saved_history = d.editor().history_state();
        let saved_body = d.editor().document().body().to_vec();
        let workflow = id("flow");
        let consumer = id("consumer");
        let revision = d.editor().document().revision();
        let saved = PriorTextTarget::Saved {
            workflow: &workflow,
            revision,
            node: &consumer,
        };
        assert_eq!(
            d.editor()
                .prior_produced_text_sources(saved, second, 1, field, None)
                .unwrap(),
            vec![&id("trimmed")]
        );
        let update = set(
            &d,
            "consumer",
            second,
            Change::Input {
                key: "text".into(),
                value: Some(Input::Variable(id("trimmed"))),
            },
        );
        d.dispatch(update.clone()).unwrap();
        let bytes = d.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("exact prior-produced Sanitize Text binding must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        let live_revision = d.editor().document().revision();
        let delete = Command::DeleteAction {
            workflow: workflow.clone(),
            revision: live_revision,
            scope: vec![],
            node_id: id("producer"),
        };
        reject(&mut d, delete, EditError::InvalidScope);
        let move_after = Command::MoveAction {
            slot: slot(&d, vec![], Some("consumer"), None),
            node_id: id("producer"),
        };
        reject(&mut d, move_after, EditError::InvalidScope);
        reject(
            &mut d,
            update,
            EditError::StaleRevision {
                expected: revision,
                actual: live_revision,
            },
        );
        d.dispatch(Command::Undo).unwrap();
        assert_eq!(d.editor().document().body(), saved_body);
        assert_eq!(d.editor().history_state(), saved_history);
        d.dispatch(Command::Undo).unwrap();
        assert_eq!(d.editor().document().body(), initial);
        assert_eq!(d.editor().history_state(), history);
    }
}

#[test]
fn sanitize_requires_both_branch_assignments_before_a_join() {
    let mut d = draft();
    d.dispatch(Command::InsertIf {
        slot: slot(&d, vec![], None, None),
        node_id: id("choice"),
        condition: false,
    })
    .unwrap();
    let branch = |branch| {
        vec![BranchStep {
            parent: id("choice"),
            branch,
        }]
    };
    insert(
        &mut d,
        branch(Branch::Then),
        None,
        None,
        "suggest",
        text_action("text.sanitize_filename", "source", "trimmed"),
    )
    .unwrap();
    let join = insertion(
        &d,
        vec![],
        Some("choice"),
        None,
        "joined",
        text_action("text.trim", "trimmed", "result"),
    );
    reject(&mut d, join, EditError::InvalidScope);
    insert(
        &mut d,
        branch(Branch::Else),
        None,
        None,
        "other_name",
        text_action("text.sanitize_filename", "source", "trimmed"),
    )
    .unwrap();
    insert(
        &mut d,
        vec![],
        Some("choice"),
        None,
        "joined",
        text_action("text.trim", "trimmed", "result"),
    )
    .unwrap();
    let bytes = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("same definite assignment on both branches must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    let delete = Command::DeleteAction {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: branch(Branch::Else),
        node_id: id("other_name"),
    };
    reject(&mut d, delete, EditError::InvalidScope);
}
