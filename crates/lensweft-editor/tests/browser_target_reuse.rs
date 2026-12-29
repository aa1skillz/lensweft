use lensweft_editor::{
    workflow::{
        browser::{
            PriorWaitTarget, TargetReuseAt, CLOSE_ID, EXTRACT_TABLE_ID, GET_TEXT_ID, LAUNCH_ID,
            NAVIGATE_ID, VERSION, WAIT_ID,
        },
        decode, DurationLiteral, OpenedWorkflow, WorkflowDraft,
    },
    Action, Binding, Bindings, Branch, BranchStep, BrowserLocator, Change, Command, EditError,
    EditorSession, Id, Input, InsertionSlot, Node, Scalar, Scope, TargetRef, Variable,
    WorkflowDocument,
};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn target(session: &str, locator: &str) -> TargetRef {
    TargetRef::new(
        "https://fixture.invalid".into(),
        format!("tab_{session}"),
        Some(format!("frame_{session}")),
        BrowserLocator::RoleName {
            role: "heading".into(),
            name: locator.into(),
        },
    )
    .unwrap()
}

fn step(name: &str, action: &str, session: &str, locator: &str) -> Node {
    let mut bindings = Bindings::default();
    if action == LAUNCH_ID {
        bindings.inputs = [
            ("profile".into(), Input::Text("fixture".into())),
            ("headless".into(), Input::Boolean(true)),
        ]
        .into();
        bindings.outputs.insert("session".into(), id(session));
    } else {
        bindings
            .inputs
            .insert("session".into(), Input::Variable(id(session)));
    }
    if matches!(action, WAIT_ID | GET_TEXT_ID | EXTRACT_TABLE_ID) {
        bindings
            .inputs
            .insert("target".into(), Input::TargetRef(target(session, locator)));
    }
    match action {
        NAVIGATE_ID => {
            bindings.inputs.insert(
                "url".into(),
                Input::Text("https://fixture.invalid/orders".into()),
            );
        }
        WAIT_ID => {
            bindings.inputs.insert(
                "timeout".into(),
                Input::Duration(DurationLiteral::from_wire("1000").unwrap()),
            );
        }
        GET_TEXT_ID => {
            bindings.outputs.insert("text".into(), id("text"));
        }
        EXTRACT_TABLE_ID => {
            bindings.outputs.insert("table".into(), id("table"));
        }
        _ => {}
    }
    Node::Action {
        id: id(name),
        action: Action::catalog(action, VERSION, bindings).unwrap(),
    }
}

fn fixture() -> WorkflowDraft {
    let variables = [
        ("a", Scalar::BrowserSession, Scope::Local),
        ("b", Scalar::BrowserSession, Scope::Local),
        ("c", Scalar::BrowserSession, Scope::Local),
        ("text", Scalar::Text, Scope::Output),
        ("table", Scalar::DataTable, Scope::Output),
    ]
    .map(|(name, ty, scope)| Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    });
    let body = [
        ("launch_a", LAUNCH_ID, "a", ""),
        ("nav_a", NAVIGATE_ID, "a", ""),
        ("launch_b", LAUNCH_ID, "b", ""),
        ("wait_a_orders", WAIT_ID, "a", "Orders"),
        ("wait_b_old", WAIT_ID, "b", "Invoices"),
        ("wait_a_total", WAIT_ID, "a", "Total"),
        ("nav_b", NAVIGATE_ID, "b", ""),
        ("wait_b_new", WAIT_ID, "b", "Invoices"),
        ("get_a", GET_TEXT_ID, "a", "Current"),
        ("nav_a_again", NAVIGATE_ID, "a", ""),
        ("extract_b", EXTRACT_TABLE_ID, "b", "Current"),
        ("wait_a_new", WAIT_ID, "a", "Summary"),
        ("close_a", CLOSE_ID, "a", ""),
        ("close_b", CLOSE_ID, "b", ""),
    ]
    .into_iter()
    .map(|(name, action, session, locator)| step(name, action, session, locator))
    .collect();
    let doc = WorkflowDocument::with_variables(id("workflow"), 7, body, variables.into()).unwrap();
    WorkflowDraft::new("Browser reuse test", EditorSession::new(doc))
}

fn gap_before(editor: &EditorSession, right: Option<&str>) -> InsertionSlot {
    let doc = editor.document();
    let body = doc.body();
    let index = right.map_or(body.len(), |right| {
        body.iter()
            .position(|step| step.id().as_str() == right)
            .unwrap()
    });
    InsertionSlot {
        workflow: doc.id().clone(),
        revision: doc.revision(),
        scope: vec![],
        left: index.checked_sub(1).map(|left| body[left].id().clone()),
        right: right.map(id),
    }
}

fn saved<'a>(editor: &'a EditorSession, node: &'a Id) -> TargetReuseAt<'a> {
    TargetReuseAt::Saved {
        workflow: editor.document().id(),
        revision: editor.document().revision(),
        node,
    }
}

fn offer_ids(
    editor: &EditorSession,
    at: TargetReuseAt<'_>,
    action: &str,
    session: &str,
) -> Vec<Id> {
    editor
        .prior_wait_targets(at, action, VERSION, &id(session))
        .unwrap()
        .into_iter()
        .map(|offer| offer.node.clone())
        .collect()
}

#[test]
fn add_offers_only_earlier_waits_after_the_selected_sessions_last_navigation() {
    let draft = fixture();
    let editor = draft.editor();
    for (right, session, expected) in [
        (Some("launch_a"), "a", &[][..]),
        (Some("wait_a_orders"), "a", &[]),
        (Some("get_a"), "a", &["wait_a_total", "wait_a_orders"]),
        (Some("wait_b_new"), "b", &[]),
        (Some("get_a"), "b", &["wait_b_new"]),
        (Some("get_a"), "c", &[]),
        (Some("extract_b"), "a", &[]),
        (Some("close_a"), "a", &["wait_a_new"]),
        (Some("close_b"), "a", &[]),
        (Some("close_b"), "b", &["wait_b_new"]),
        (None, "b", &[]),
    ] {
        let slot = gap_before(editor, right);
        for action in [GET_TEXT_ID, EXTRACT_TABLE_ID] {
            assert_eq!(
                offer_ids(editor, TargetReuseAt::Insert(&slot), action, session),
                expected.iter().map(|name| id(name)).collect::<Vec<_>>(),
                "gap before {right:?}, session {session}, action {action}",
            );
        }
    }
}

#[test]
fn saved_offers_use_the_step_position_and_the_staged_session() {
    let draft = fixture();
    let editor = draft.editor();
    let get_node = id("get_a");
    let extract_node = id("extract_b");
    let get = saved(editor, &get_node);
    let extract = saved(editor, &extract_node);
    assert_eq!(
        offer_ids(editor, get, GET_TEXT_ID, "a"),
        [id("wait_a_total"), id("wait_a_orders")]
    );
    assert_eq!(offer_ids(editor, get, GET_TEXT_ID, "b"), [id("wait_b_new")]);
    assert_eq!(
        offer_ids(editor, extract, EXTRACT_TABLE_ID, "b"),
        [id("wait_b_new")]
    );
    assert!(offer_ids(editor, extract, EXTRACT_TABLE_ID, "a").is_empty());
}

#[test]
fn acceptance_rechecks_the_exact_source_step_and_complete_target() {
    let draft = fixture();
    let before = draft.to_bytes().unwrap();
    let editor = draft.editor();
    let slot = gap_before(editor, Some("get_a"));
    let at = TargetReuseAt::Insert(&slot);
    let session = id("b");
    let offer = editor
        .prior_wait_targets(at, GET_TEXT_ID, VERSION, &session)
        .unwrap()[0];
    assert_eq!(offer.target, &target("b", "Invoices"));
    assert_eq!(
        editor.recheck_prior_wait_target(at, GET_TEXT_ID, VERSION, &session, offer),
        Ok(target("b", "Invoices"))
    );
    let mut different_frame = offer.target.clone();
    different_frame.frame = Some("another_frame".into());
    for (session, candidate) in [
        (&id("a"), offer),
        (
            &session,
            PriorWaitTarget {
                node: &id("wait_b_old"),
                ..offer
            },
        ),
        (
            &session,
            PriorWaitTarget {
                target: &different_frame,
                ..offer
            },
        ),
    ] {
        assert_eq!(
            editor.recheck_prior_wait_target(at, GET_TEXT_ID, VERSION, session, candidate),
            Err(EditError::InvalidBinding)
        );
    }
    assert_eq!(draft.to_bytes().unwrap(), before);
    assert_eq!(editor.undo_depth(), 0);
}

#[test]
fn stale_add_and_saved_coordinates_fail_after_a_target_edit_and_undo() {
    let mut draft = fixture();
    let doc = draft.editor().document();
    let workflow = doc.id().clone();
    let revision = doc.revision();
    let slot = gap_before(draft.editor(), Some("get_a"));
    let get_node = id("get_a");
    let prior = target("a", "Total");
    let source = id("wait_a_total");
    let offered = PriorWaitTarget {
        node: &source,
        target: &prior,
    };
    let at_add = TargetReuseAt::Insert(&slot);
    let at_saved = TargetReuseAt::Saved {
        workflow: &workflow,
        revision,
        node: &get_node,
    };
    let session = id("a");
    let copy = draft
        .editor()
        .recheck_prior_wait_target(at_saved, GET_TEXT_ID, VERSION, &session, offered)
        .unwrap();
    draft
        .dispatch(Command::SetBinding {
            workflow: workflow.clone(),
            revision,
            node_id: source.clone(),
            binding: Binding::Field {
                action: WAIT_ID.into(),
                version: VERSION,
                change: Change::Input {
                    key: "target".into(),
                    value: Some(Input::TargetRef(target("a", "Updated"))),
                },
            },
        })
        .unwrap();

    let editor = draft.editor();
    for at in [at_add, at_saved] {
        assert_eq!(
            editor.recheck_prior_wait_target(at, GET_TEXT_ID, VERSION, &session, offered),
            Err(EditError::StaleRevision {
                expected: revision,
                actual: revision + 1,
            })
        );
    }
    assert_eq!(
        editor.recheck_prior_wait_target(
            saved(editor, &get_node),
            GET_TEXT_ID,
            VERSION,
            &session,
            offered,
        ),
        Err(EditError::InvalidBinding)
    );
    assert_eq!(copy, prior);

    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(
        draft
            .editor()
            .recheck_prior_wait_target(at_saved, GET_TEXT_ID, VERSION, &session, offered,),
        Err(EditError::StaleRevision {
            expected: revision,
            actual: revision + 2,
        })
    );
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("Browser workflow must reopen for editing");
    };
    let editor = reopened.editor();
    assert_eq!(
        editor.recheck_prior_wait_target(
            saved(editor, &get_node),
            GET_TEXT_ID,
            VERSION,
            &session,
            offered,
        ),
        Ok(copy)
    );
}

#[test]
fn query_rejects_invalid_workflow_anchors_scope_action_and_session() {
    let draft = fixture();
    let editor = draft.editor();
    let valid = gap_before(editor, Some("get_a"));
    let foreign = InsertionSlot {
        workflow: id("other"),
        ..valid.clone()
    };
    let nonadjacent = InsertionSlot {
        right: Some(id("extract_b")),
        ..valid.clone()
    };
    let nested = InsertionSlot {
        scope: vec![BranchStep {
            parent: id("branch"),
            branch: Branch::Then,
        }],
        ..valid.clone()
    };
    let get_node = id("get_a");
    for (at, action, version, session, expected) in [
        (
            TargetReuseAt::Insert(&foreign),
            GET_TEXT_ID,
            VERSION,
            "a",
            EditError::WrongWorkflow,
        ),
        (
            TargetReuseAt::Insert(&nonadjacent),
            GET_TEXT_ID,
            VERSION,
            "a",
            EditError::InvalidAnchors,
        ),
        (
            TargetReuseAt::Insert(&nested),
            GET_TEXT_ID,
            VERSION,
            "a",
            EditError::InvalidScope,
        ),
        (
            saved(editor, &get_node),
            EXTRACT_TABLE_ID,
            VERSION,
            "a",
            EditError::InvalidBinding,
        ),
        (
            TargetReuseAt::Insert(&valid),
            WAIT_ID,
            VERSION,
            "a",
            EditError::InvalidBinding,
        ),
        (
            TargetReuseAt::Insert(&valid),
            GET_TEXT_ID,
            VERSION + 1,
            "a",
            EditError::InvalidBinding,
        ),
        (
            TargetReuseAt::Insert(&valid),
            GET_TEXT_ID,
            VERSION,
            "text",
            EditError::InvalidScope,
        ),
    ] {
        assert_eq!(
            editor.prior_wait_targets(at, action, version, &id(session)),
            Err(expected)
        );
    }
}
