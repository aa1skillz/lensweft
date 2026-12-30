use lensweft_editor::{
    workflow::{
        browser::{CLOSE_ID, EXTRACT_TABLE_ID, GET_TEXT_ID, LAUNCH_ID, VERSION},
        column_identity::{
            authoring_provider::{
                ColumnSpec, NativeSortSchemaAttachment, SavedTableTarget, TypedTableStage,
                TypedTableTarget,
            },
            saved::open_for_authoring,
            SortDirection,
        },
        decode,
        typed_table::{CellCompare, TypedSortKey, TypedTableConfig},
        DraftEditError, OpenedWorkflow, WorkflowDraft,
    },
    Action, Binding, Bindings, BrowserLocator, CatalogAction, Change, Command, EditError,
    EditorSession, Id, Input, InsertionSlot, MessagePart, Node, Scalar, Scope, TargetRef, Variable,
    WorkflowDocument,
};
use std::rc::Rc;

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn browser_step(
    node: &str,
    action: &str,
    inputs: impl IntoIterator<Item = (&'static str, Input)>,
    output: Option<(&str, &str)>,
) -> Node {
    Node::Action {
        id: id(node),
        action: Action::catalog(
            action,
            VERSION,
            Bindings {
                inputs: inputs
                    .into_iter()
                    .map(|(key, value)| (key.into(), value))
                    .collect(),
                outputs: output
                    .into_iter()
                    .map(|(key, destination)| (key.into(), id(destination)))
                    .collect(),
            },
        )
        .unwrap(),
    }
}

fn invoice() -> WorkflowDraft {
    let session = || Input::Variable(id("session"));
    let target = |name: &str| {
        Input::TargetRef(
            TargetRef::new(
                "https://invoice.example.invalid".into(),
                "invoice-tab".into(),
                None,
                BrowserLocator::TestId(name.into()),
            )
            .unwrap(),
        )
    };
    let body = vec![
        browser_step(
            "launch",
            LAUNCH_ID,
            [
                ("profile", Input::Text("fixture".into())),
                ("headless", Input::Boolean(true)),
            ],
            Some(("session", "session")),
        ),
        browser_step(
            "heading",
            GET_TEXT_ID,
            [("session", session()), ("target", target("heading"))],
            Some(("text", "invoice_heading")),
        ),
        browser_step(
            "extract",
            EXTRACT_TABLE_ID,
            [("session", session()), ("target", target("line-items"))],
            Some(("table", "invoice_rows")),
        ),
        browser_step("close", CLOSE_ID, [("session", session())], None),
    ];
    let variables = [
        ("session", Scalar::BrowserSession, Scope::Local),
        ("invoice_heading", Scalar::Text, Scope::Local),
        ("invoice_rows", Scalar::DataTable, Scope::Output),
        ("sorted_rows", Scalar::DataTable, Scope::Local),
        ("other_heading", Scalar::Text, Scope::Local),
    ]
    .map(|(name, ty, scope)| Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    });
    let document =
        WorkflowDocument::with_variables(id("invoice"), 0, body, variables.into()).unwrap();
    WorkflowDraft::new("Invoice fixture", EditorSession::new(document))
}

fn gap(draft: &WorkflowDraft, left: &str, right: Option<&str>) -> InsertionSlot {
    let document = draft.editor().document();
    InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: vec![],
        left: Some(id(left)),
        right: right.map(id),
    }
}

fn add_log(slot: InsertionSlot, part: MessagePart) -> Command {
    Command::InsertAction {
        slot,
        node_id: id("log"),
        action: Action::Catalog(CatalogAction::log_parts(vec![part]).unwrap()),
    }
}

fn set_binding(draft: &WorkflowDraft, node: &str, binding: Binding) -> Command {
    let document = draft.editor().document();
    Command::SetBinding {
        workflow: document.id().clone(),
        revision: document.revision(),
        node_id: id(node),
        binding,
    }
}

fn refuse(draft: &mut WorkflowDraft, command: Command, error: EditError) {
    let bytes = draft.to_bytes().unwrap();
    let history = draft.editor().history_state();
    let depth = draft.editor().undo_depth();
    let redo = draft.can_redo();
    assert_eq!(
        draft.dispatch_step_edit(command),
        Err(DraftEditError::Edit(error))
    );
    assert_eq!(draft.to_bytes().unwrap(), bytes);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), depth);
    assert_eq!(draft.can_redo(), redo);
}

fn unavailable(consumer: &str, source: &str) -> EditError {
    EditError::UnavailableBinding {
        node: id(consumer),
        variable: id(source),
    }
}

#[test]
fn log_add_and_edit_select_the_browser_text_by_id_even_after_close() {
    let mut draft = invoice();
    let base = draft.editor().document().body().to_vec();
    let slot = gap(&draft, "close", None);
    let sources: Vec<_> = draft
        .editor()
        .log_insert_sources(&slot)
        .unwrap()
        .into_iter()
        .cloned()
        .collect();
    // A table can supply Row count. The symbolic BrowserSession and
    // unwritten declarations have no entry in either picker.
    assert_eq!(sources, [id("invoice_heading"), id("invoice_rows")]);
    let text = MessagePart::Text(sources[0].clone());
    draft.dispatch(add_log(slot.clone(), text.clone())).unwrap();
    assert_eq!(draft.editor().undo_depth(), 1);
    let added = draft.editor().document().body().to_vec();

    let saved_sources = draft.editor().log_sources(&id("log")).unwrap();
    assert_eq!(saved_sources, sources.iter().collect::<Vec<_>>());
    let binding = Binding::Catalog(
        CatalogAction::log_parts(vec![MessagePart::Literal("Invoice: ".into()), text]).unwrap(),
    );
    draft.dispatch(set_binding(&draft, "log", binding)).unwrap();
    assert_eq!(draft.editor().undo_depth(), 2);
    let bytes = draft.to_bytes().unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("the typed Log should reopen for authoring");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);

    assert_eq!(
        draft.editor().log_insert_sources(&slot),
        Err(EditError::StaleRevision {
            expected: slot.revision,
            actual: draft.editor().document().revision(),
        })
    );
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), added);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), base);
}

#[test]
fn log_guards_refuse_forward_wrong_type_and_stranded_bindings_atomically() {
    let mut draft = invoice();
    let before_read = gap(&draft, "launch", Some("heading"));
    assert!(draft
        .editor()
        .log_insert_sources(&before_read)
        .unwrap()
        .is_empty());
    let text = MessagePart::Text(id("invoice_heading"));
    refuse(
        &mut draft,
        add_log(before_read, text.clone()),
        unavailable("log", "invoice_heading"),
    );

    let end = gap(&draft, "close", None);
    for wrong in [
        MessagePart::Text(id("session")),
        MessagePart::Text(id("invoice_rows")),
        MessagePart::RowCount(id("invoice_heading")),
    ] {
        refuse(
            &mut draft,
            add_log(end.clone(), wrong),
            EditError::InvalidBinding,
        );
    }

    draft.dispatch(add_log(end, text)).unwrap();
    let move_log = Command::MoveSteps {
        slot: gap(&draft, "launch", Some("heading")),
        nodes: vec![id("log")],
    };
    refuse(&mut draft, move_log, unavailable("log", "invoice_heading"));

    let change_producer = set_binding(
        &draft,
        "heading",
        Binding::Field {
            action: GET_TEXT_ID.into(),
            version: VERSION,
            change: Change::Output {
                key: "text".into(),
                value: Some(id("other_heading")),
            },
        },
    );
    refuse(
        &mut draft,
        change_producer,
        unavailable("log", "invoice_heading"),
    );
}

fn apply_sort(
    draft: &mut WorkflowDraft,
    attachment: &mut NativeSortSchemaAttachment,
    session: &Rc<()>,
    source: &Id,
    target: TypedTableTarget,
    direction: SortDirection,
) {
    let visit = attachment
        .begin_typed_table_visit(draft, session, source)
        .unwrap();
    let lease = attachment
        .typed_table_lease(draft, session, &visit)
        .unwrap();
    let schema = attachment
        .typed_table_schema(draft, session, &visit, &lease)
        .unwrap();
    let column = schema.typed_column_choices().unwrap()[0]
        .reference()
        .clone();
    let request = TypedTableStage {
        target: target.clone(),
        destination: id("sorted_rows"),
        declare: vec![],
        config: TypedTableConfig::Sort(vec![TypedSortKey {
            column,
            direction,
            compare: CellCompare::Text { ignore_case: false },
        }]),
    };
    let staged = attachment
        .stage_typed_table(draft, session, &visit, &lease, request)
        .unwrap();
    attachment
        .apply_typed_table(draft, session, &visit, &lease, &target, staged)
        .unwrap();
}

#[test]
fn extract_table_feeds_guarded_sort_add_and_edit_with_existing_column_proof() {
    let mut draft = invoice();
    let base = draft.editor().document().body().to_vec();
    let before_extract = gap(&draft, "heading", Some("extract"));
    assert!(draft
        .editor()
        .prior_tables(&before_extract)
        .unwrap()
        .is_empty());
    let slot = gap(&draft, "close", None);
    let tables = draft.editor().prior_tables(&slot).unwrap();
    assert_eq!(tables, [&id("invoice_rows")]);
    let source = tables[0].clone();

    let session = Rc::new(());
    let request = draft
        .stage_native_sort_define(
            &session,
            &source,
            vec![ColumnSpec {
                caption: "Invoice number".into(),
                kind: Scalar::Text,
                nullable: false,
                available: true,
            }],
        )
        .unwrap();
    let (mut attachment, _) = draft.apply_native_sort_define(&session, request).unwrap();
    let node_id = id("sort");
    apply_sort(
        &mut draft,
        &mut attachment,
        &session,
        &source,
        TypedTableTarget::Insert {
            slot: slot.clone(),
            node_id: node_id.clone(),
        },
        SortDirection::Asc,
    );
    assert_eq!(draft.editor().undo_depth(), 1);
    let added = draft.editor().document().body().to_vec();
    let tables = draft.editor().tables_before(&node_id).unwrap();
    assert_eq!(tables, [&source]);

    let saved = SavedTableTarget {
        workflow: slot.workflow,
        revision: draft.editor().document().revision(),
        node_id: node_id.clone(),
    };
    apply_sort(
        &mut draft,
        &mut attachment,
        &session,
        &source,
        TypedTableTarget::Saved(saved),
        SortDirection::Desc,
    );
    assert_eq!(draft.editor().undo_depth(), 2);
    let Node::Action {
        action: Action::Catalog(sort),
        ..
    } = draft.editor().document().body().last().unwrap()
    else {
        panic!("expected the saved Sort");
    };
    assert_eq!(sort.bindings().inputs["table"], Input::Variable(source));

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    draft.save_as(&path).unwrap();
    let OpenedWorkflow::Editable(reopened) = open_for_authoring(path).unwrap() else {
        panic!("the typed table workflow should reopen for authoring");
    };
    assert_eq!(reopened.to_bytes().unwrap(), draft.to_bytes().unwrap());

    let move_sort = Command::MoveSteps {
        slot: gap(&draft, "heading", Some("extract")),
        nodes: vec![node_id],
    };
    refuse(&mut draft, move_sort, unavailable("sort", "invoice_rows"));
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), added);
    draft.dispatch(Command::Undo).unwrap();
    assert_eq!(draft.editor().document().body(), base);
}
