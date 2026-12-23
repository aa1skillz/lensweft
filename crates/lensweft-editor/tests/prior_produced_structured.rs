use lensweft_catalog::{resolve, Kind, Role};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Binding, Bindings, Branch, BranchStep, Change, Command, EditError, EditorSession, Id,
    Input, InsertionSlot, PriorTextTarget, Scalar, Scope, Variable, WorkflowDocument,
};

fn id(s: &str) -> Id {
    Id::new(s).unwrap()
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
        "Structured",
        EditorSession::new(
            WorkflowDocument::with_variables(
                id("flow"),
                1,
                vec![],
                vec![
                    variable("host", Scalar::Text, Scope::Input),
                    variable("source", Scalar::Text, Scope::Output),
                    variable("separator", Scalar::Text, Scope::Local),
                    variable("unassigned", Scalar::Text, Scope::Local),
                    variable("json", Scalar::Json, Scope::Output),
                    variable("list", Scalar::List, Scope::Output),
                    variable("result", Scalar::Text, Scope::Output),
                ],
            )
            .unwrap(),
        ),
    )
}

fn gap(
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
    draft: &WorkflowDraft,
    scope: Vec<BranchStep>,
    left: Option<&str>,
    right: Option<&str>,
    node: &str,
    action: Action,
) -> Command {
    Command::InsertAction {
        slot: gap(draft, scope, left, right),
        node_id: id(node),
        action,
    }
}

fn action(name: &str, source: Input, delimiter: Option<Input>, destination: &str) -> Action {
    let mut inputs = std::collections::BTreeMap::from([("text".into(), source)]);
    if let Some(delimiter) = delimiter {
        inputs.insert("delimiter".into(), delimiter);
    }
    let output = match name {
        "data.parse_json" => "value",
        "text.split" => "parts",
        _ => "text",
    };
    Action::catalog(
        name,
        1,
        Bindings {
            inputs,
            outputs: [(output.into(), id(destination))].into(),
        },
    )
    .unwrap()
}

fn reference(name: &str) -> Input {
    Input::Variable(id(name))
}

fn reject(draft: &mut WorkflowDraft, command: Command, expected: EditError) {
    let wire = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    assert_eq!(draft.dispatch(command), Err(expected));
    assert_eq!(draft.to_bytes().unwrap(), wire);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
}

fn field(name: &str, key: &str, role: Role) -> &'static lensweft_catalog::Field {
    let entry = resolve(name, Some(1)).unwrap();
    let Kind::Action(action) = &entry.kind else {
        panic!()
    };
    action
        .fields
        .iter()
        .find(|field| field.key == key && field.role == role)
        .unwrap()
}

#[test]
fn exact_structured_consumers_insert_edit_reopen_and_undo_with_prior_text() {
    let mut d = draft();
    let trim = insert(
        &d,
        vec![],
        None,
        None,
        "trim",
        action("text.trim", reference("host"), None, "source"),
    );
    d.dispatch(trim).unwrap();
    let delimiter = insert(
        &d,
        vec![],
        Some("trim"),
        None,
        "delimiter",
        action("text.trim", Input::Text(" :: ".into()), None, "separator"),
    );
    d.dispatch(delimiter).unwrap();
    for (name, key) in [
        ("data.parse_json", "text"),
        ("text.split", "text"),
        ("text.split", "delimiter"),
    ] {
        let at = gap(&d, vec![], Some("delimiter"), None);
        let exact = field(name, key, Role::Input);
        assert_eq!(
            d.editor()
                .prior_produced_text_sources(PriorTextTarget::Insert(&at), name, 1, exact, None)
                .unwrap(),
            vec![&id("source"), &id("separator")],
        );
    }
    let parse = insert(
        &d,
        vec![],
        Some("delimiter"),
        None,
        "parse",
        action("data.parse_json", reference("source"), None, "json"),
    );
    d.dispatch(parse).unwrap();
    let split = insert(
        &d,
        vec![],
        Some("parse"),
        None,
        "split",
        action(
            "text.split",
            reference("source"),
            Some(reference("separator")),
            "list",
        ),
    );
    d.dispatch(split).unwrap();
    let wire = d.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("authored structured consumers must reopen")
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    let at = gap(&d, vec![], Some("split"), None);
    assert_eq!(
        d.editor()
            .prior_produced_text_sources(
                PriorTextTarget::Insert(&at),
                "text.trim",
                1,
                field("text.trim", "text", Role::Input),
                None
            )
            .unwrap(),
        vec![&id("source"), &id("separator")]
    );
    let history = d.editor().history_state();
    let command = Command::SetBinding {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        node_id: id("split"),
        binding: Binding::Field {
            action: "text.split".into(),
            version: 1,
            change: Change::Input {
                key: "delimiter".into(),
                value: Some(Input::Text(":".into())),
            },
        },
    };
    d.dispatch(command).unwrap();
    assert_eq!(d.editor().undo_depth(), 5);
    d.dispatch(Command::Undo).unwrap();
    assert_eq!(d.editor().history_state(), history);
    assert_eq!(
        d.editor().document().body(),
        reopened.editor().document().body()
    );
}

#[test]
fn structured_reads_reject_forward_missing_wrong_type_and_incomplete_branches() {
    let mut d = draft();
    for (source, err) in [
        ("source", EditError::InvalidScope),
        ("unassigned", EditError::InvalidScope),
        ("list", EditError::InvalidBinding),
        ("missing", EditError::InvalidScope),
    ] {
        let command = insert(
            &d,
            vec![],
            None,
            None,
            "parse",
            action("data.parse_json", reference(source), None, "json"),
        );
        reject(&mut d, command, err);
    }
    let if_cmd = Command::InsertIf {
        slot: gap(&d, vec![], None, None),
        node_id: id("if"),
        condition: true,
    };
    d.dispatch(if_cmd).unwrap();
    let branch = |branch| {
        vec![BranchStep {
            parent: id("if"),
            branch,
        }]
    };
    let producer = insert(
        &d,
        branch(Branch::Then),
        None,
        None,
        "then_trim",
        action("text.trim", reference("host"), None, "source"),
    );
    d.dispatch(producer).unwrap();
    let bad = insert(
        &d,
        branch(Branch::Else),
        None,
        None,
        "else_split",
        action(
            "text.split",
            reference("host"),
            Some(reference("source")),
            "list",
        ),
    );
    reject(&mut d, bad, EditError::InvalidScope);
    let joined = insert(
        &d,
        vec![],
        Some("if"),
        None,
        "parse",
        action("data.parse_json", reference("source"), None, "json"),
    );
    reject(&mut d, joined, EditError::InvalidScope);
    let other = insert(
        &d,
        branch(Branch::Else),
        None,
        None,
        "else_trim",
        action("text.trim", reference("host"), None, "source"),
    );
    d.dispatch(other).unwrap();
    let joined = insert(
        &d,
        vec![],
        Some("if"),
        None,
        "parse",
        action("data.parse_json", reference("source"), None, "json"),
    );
    d.dispatch(joined).unwrap();
    let stale = gap(&d, vec![], Some("parse"), None);
    let invalid = Command::DeleteAction {
        workflow: id("flow"),
        revision: d.editor().document().revision(),
        scope: branch(Branch::Else),
        node_id: id("else_trim"),
    };
    reject(&mut d, invalid, EditError::InvalidScope);
    let bad = insert(
        &d,
        vec![],
        Some("parse"),
        None,
        "split",
        action(
            "text.split",
            reference("host"),
            Some(reference("json")),
            "list",
        ),
    );
    reject(&mut d, bad, EditError::InvalidBinding);
    let good = insert(
        &d,
        vec![],
        Some("parse"),
        None,
        "split",
        action(
            "text.split",
            reference("host"),
            Some(reference("source")),
            "list",
        ),
    );
    d.dispatch(good).unwrap();
    assert!(d
        .editor()
        .prior_produced_text_sources(
            PriorTextTarget::Insert(&stale),
            "text.split",
            1,
            field("text.split", "delimiter", Role::Input),
            None
        )
        .is_err());
    let bad = insert(
        &d,
        vec![],
        Some("split"),
        None,
        "trim",
        action("text.trim", reference("list"), None, "result"),
    );
    reject(&mut d, bad, EditError::InvalidBinding);
}
