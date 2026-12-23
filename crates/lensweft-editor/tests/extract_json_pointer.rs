use lensweft_catalog::{resolve, Kind, Role, DATA_EXTRACT_JSON_ID as ACTION};
use lensweft_editor::{
    workflow::{decode, JsonLiteral, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, EditError, EditorSession, Id,
    Input, InsertionSlot, PriorTextTarget, Scalar, Scope, Variable, WorkflowDocument,
};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
}
fn var(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: "Same caption".into(),
        ty,
        scope,
    }
}
fn draft() -> WorkflowDraft {
    WorkflowDraft::new(
        "Extract pointer",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                1,
                vec![],
                vec![
                    var("parsed", Scalar::Json, Scope::Local),
                    var("output", Scalar::Json, Scope::Output),
                    var("other", Scalar::Json, Scope::Output),
                    var("wrong", Scalar::Text, Scope::Output),
                    var("host", Scalar::Text, Scope::Input),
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
fn literal(s: &str) -> Input {
    Input::Json(JsonLiteral::parse(s).unwrap())
}
fn extract(
    version: u32,
    value: Input,
    path: Input,
    destination: &str,
) -> Result<Action, EditError> {
    Action::catalog(
        ACTION,
        version,
        Bindings {
            inputs: [("value".into(), value), ("path".into(), path)].into(),
            outputs: [("value".into(), id(destination))].into(),
        },
    )
}
fn parse(destination: &str) -> Action {
    Action::catalog(
        "data.parse_json",
        1,
        Bindings {
            inputs: [(
                "text".into(),
                Input::Text(r#"{"a/b":{"~x":900719925474099312345},"n":null}"#.into()),
            )]
            .into(),
            outputs: [("value".into(), id(destination))].into(),
        },
    )
    .unwrap()
}
fn pointer(s: &str) -> Input {
    Input::Text(s.into())
}
fn reference(s: &str) -> Input {
    Input::Variable(id(s))
}
fn reject(d: &mut WorkflowDraft, command: Command, expected: EditError) {
    let wire = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let depth = d.editor().undo_depth();
    assert_eq!(d.dispatch(command), Err(expected));
    assert_eq!(d.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(d.editor().undo_depth(), depth);
}

#[test]
fn v1_opaque_bytes_stay_exact_and_v2_literal_preserves_canonical_json_wire() {
    let mut d = draft();
    let original = extract(
        1,
        literal(r#"{"v":9007199254740993.0100}"#),
        pointer("opaque $.x"),
        "output",
    )
    .unwrap();
    let cmd = insert(&d, vec![], None, None, "v1", original);
    d.dispatch(cmd).unwrap();
    let v1 = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&v1).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.to_bytes().unwrap(), v1);
    assert!(extract(1, reference("parsed"), pointer("/v"), "output").is_err());
    assert!(extract(2, literal("null"), pointer("opaque $.x"), "output").is_err());
    let v2 = extract(
        2,
        literal(r#"{"v":9007199254740993.0100,"n":null}"#),
        pointer("/v"),
        "other",
    )
    .unwrap();
    let cmd = insert(&d, vec![], Some("v1"), None, "v2", v2);
    d.dispatch(cmd).unwrap();
    let wire = d.to_bytes().unwrap();
    let json: serde_json::Value = serde_json::from_slice(&wire).unwrap();
    assert_eq!(json["body"][0]["version"], 1);
    assert_eq!(json["body"][1]["version"], 2);
    assert_eq!(json["body"][1]["inputs"]["value"]["value"]["type"], "JSON");
    assert_eq!(json["body"][1]["inputs"]["path"]["value"]["value"], "/v");
    assert!(std::str::from_utf8(&wire)
        .unwrap()
        .contains("9007199254740993.0100"));
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(d.editor().undo_depth(), 2);
}

#[test]
fn prior_json_projection_and_edit_use_real_order_and_preserve_undo() {
    let mut d = draft();
    let cmd = insert(&d, vec![], None, None, "parse", parse("parsed"));
    d.dispatch(cmd).unwrap();
    let entry = resolve(ACTION, Some(2)).unwrap();
    let Kind::Action(action) = &entry.kind else {
        panic!()
    };
    let field = action
        .fields
        .iter()
        .find(|f| f.role == Role::Input && f.key == "value")
        .unwrap();
    let at = gap(&d, vec![], Some("parse"), None);
    assert_eq!(
        d.editor()
            .prior_produced_structured_sources(PriorTextTarget::Insert(&at), ACTION, 2, field, None)
            .unwrap(),
        vec![&id("parsed")]
    );
    assert!(d
        .editor()
        .prior_produced_structured_sources(
            PriorTextTarget::Insert(&at),
            ACTION,
            2,
            field,
            Some(&id("parsed"))
        )
        .unwrap()
        .is_empty());
    let candidate = extract(2, reference("parsed"), pointer("/a~1b/~0x"), "output").unwrap();
    let cmd = insert(&d, vec![], Some("parse"), None, "extract", candidate);
    d.dispatch(cmd).unwrap();
    let before = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&before).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.to_bytes().unwrap(), before);
    let history = d.editor().history_state();
    let cmd = Command::SetBinding {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        node_id: id("extract"),
        binding: Binding::Field {
            action: ACTION.into(),
            version: 2,
            change: Change::Input {
                key: "path".into(),
                value: Some(pointer("/n")),
            },
        },
    };
    d.dispatch(cmd).unwrap();
    assert_eq!(d.editor().undo_depth(), 3);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(
        d.editor().document().body(),
        reopened.editor().document().body()
    );
}

#[test]
fn prior_json_refuses_forward_wrong_type_alias_and_unavailable_branch() {
    let mut d = draft();
    for (source, error) in [
        ("parsed", EditError::InvalidScope),
        ("wrong", EditError::InvalidBinding),
        ("missing", EditError::InvalidScope),
    ] {
        let candidate = extract(2, reference(source), pointer(""), "output").unwrap();
        let cmd = insert(&d, vec![], None, None, "extract", candidate);
        reject(&mut d, cmd, error);
    }
    assert!(extract(2, reference("parsed"), pointer(""), "parsed").is_err());
    assert!(extract(2, literal("null"), reference("host"), "output").is_err());
    assert!(WorkflowDocument::with_variables(
        id("flow"),
        1,
        vec![],
        vec![var("host", Scalar::Json, Scope::Input)]
    )
    .is_err());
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
        "then_parse",
        parse("parsed"),
    );
    d.dispatch(cmd).unwrap();
    let candidate = extract(2, reference("parsed"), pointer(""), "output").unwrap();
    let cmd = insert(&d, vec![], Some("if"), None, "extract", candidate.clone());
    reject(&mut d, cmd, EditError::InvalidScope);
    let other = insert(
        &d,
        branch(Branch::Else),
        None,
        None,
        "else_parse",
        parse("parsed"),
    );
    d.dispatch(other).unwrap();
    let cmd = insert(&d, vec![], Some("if"), None, "extract", candidate);
    d.dispatch(cmd).unwrap();
    let del = Command::DeleteAction {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: branch(Branch::Else),
        node_id: id("else_parse"),
    };
    reject(&mut d, del, EditError::InvalidScope);
}

#[test]
fn saved_extract_pointer_edit_all_uses_current_prior_source_and_one_undo() {
    let mut d = draft();
    let cmd = insert(&d, vec![], None, None, "parse", parse("parsed"));
    d.dispatch(cmd).unwrap();
    let cmd = insert(
        &d,
        vec![],
        Some("parse"),
        None,
        "extract",
        extract(2, reference("parsed"), pointer("/n"), "output").unwrap(),
    );
    d.dispatch(cmd).unwrap();
    let before = d.to_bytes().unwrap();
    let history = d.editor().history_state();
    let depth = d.editor().undo_depth();
    let old_revision = d.editor().document().revision();
    let row = resolve(ACTION, Some(2)).unwrap();
    let Kind::Action(desc) = &row.kind else {
        panic!()
    };
    let field = &desc.fields[0];
    let workflow = id("flow");
    let node = id("extract");
    let saved = PriorTextTarget::Saved {
        workflow: &workflow,
        revision: old_revision,
        node: &node,
    };
    assert_eq!(
        d.editor()
            .prior_produced_structured_sources(saved, ACTION, 2, field, Some(&id("other")))
            .unwrap(),
        vec![&id("parsed")]
    );
    let edit = |revision, source, path, destination| {
        let Action::Catalog(action) =
            extract(2, reference(source), pointer(path), destination).unwrap()
        else {
            panic!()
        };
        Command::SetBinding {
            workflow: id("flow"),
            revision,
            node_id: id("extract"),
            binding: Binding::Catalog(action),
        }
    };
    let cmd = edit(old_revision, "other", "/a~1b/~0x", "output");
    reject(&mut d, cmd, EditError::InvalidScope);
    d.dispatch(edit(old_revision, "parsed", "/a~1b/~0x", "other"))
        .unwrap();
    assert_eq!(d.editor().undo_depth(), depth + 1);
    let changed = d.to_bytes().unwrap();
    assert_ne!(changed, before);
    let OpenedWorkflow::Editable(reopened) = decode(&changed).unwrap() else {
        panic!()
    };
    assert_eq!(reopened.to_bytes().unwrap(), changed);
    assert!(d
        .editor()
        .prior_produced_structured_sources(saved, ACTION, 2, field, None)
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
