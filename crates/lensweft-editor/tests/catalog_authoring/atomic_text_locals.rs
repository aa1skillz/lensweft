use super::*;

fn bounded_atomic_local_seed(command: Command, overflow: usize) -> WorkflowDraft {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;
    let mut sample = draft();
    sample.dispatch(command).unwrap();
    let compact = serde_json::to_vec(&wire(&sample)).unwrap().len();
    let mut seed = wire(&draft());
    let padding = "p".repeat(MAX_WORKFLOW_BYTES - compact + overflow);
    let name = seed["name"].as_str().unwrap().to_owned() + &padding;
    seed["name"] = json!(name);
    editable(&serde_json::to_vec(&seed).unwrap())
}

const TEXT_LOCAL_CASES: [(&str, &str, Scalar, &str); 3] = [
    ("text.trim", "text", Scalar::Text, "Text"),
    ("text.split", "parts", Scalar::List, "List"),
    ("text.sanitize_filename", "name", Scalar::Text, "Text"),
];

fn text_existing_create_local(action: &str, output: &str, ty: Scalar) -> Command {
    let mut inputs =
        std::collections::BTreeMap::from([("text".into(), Input::Text("  Đơn 0007  ".into()))]);
    if action == "text.split" {
        inputs.insert("delimiter".into(), Input::Text(" ".into()));
    }
    let action = Action::catalog(
        action,
        1,
        Bindings {
            inputs,
            outputs: [(output.into(), id("fresh_text"))].into(),
        },
    )
    .unwrap();
    insert_with_local(
        action,
        Variable {
            id: id("fresh_text"),
            name: "Results".into(),
            scope: Scope::Local,
            ty,
        },
    )
}

#[test]
fn existing_text_atomic_locals_refuse_unsaveable_node_and_declaration() {
    use lensweft_editor::workflow::{DraftEditError, WorkflowError};
    let mut stock_published = Vec::new();
    for (id, output, ty, _) in TEXT_LOCAL_CASES {
        let request = || text_existing_create_local(id, output, ty);
        let mut d = bounded_atomic_local_seed(request(), 1);
        let before = d.to_bytes().unwrap();
        let doc = d.editor().document().clone();
        let history = d.editor().history_state();
        let result = d.dispatch_with_diagnostic(request());
        if result.is_ok() {
            assert!(matches!(d.to_bytes(), Err(WorkflowError::TooLarge)), "{id}");
            let Node::If { then_body, .. } = &d.editor().document().body()[0] else {
                panic!("{id}")
            };
            assert_eq!(then_body.len(), 1, "{id}");
            assert_eq!(
                d.editor().document().variables().last().unwrap().ty,
                ty,
                "{id}"
            );
            assert_eq!(d.editor().undo_depth(), 1, "{id}");
            stock_published.push(id);
        } else {
            assert_eq!(result, Err(DraftEditError::WireTooLarge), "{id}");
            assert_eq!(d.editor().document(), &doc, "{id}");
            assert_eq!(d.editor().history_state(), history, "{id}");
            assert_eq!(d.editor().undo_depth(), 0, "{id}");
            assert_eq!(d.to_bytes().unwrap(), before, "{id}");
        }
    }
    assert!(
        stock_published.is_empty(),
        "published node and typed Local then failed persistence: {stock_published:?}"
    );
}

#[test]
fn existing_text_atomic_locals_exact_fit_reopens_and_one_undo_removes_both() {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;
    for (id, output, ty, type_label) in TEXT_LOCAL_CASES {
        let request = || text_existing_create_local(id, output, ty);
        let mut d = bounded_atomic_local_seed(request(), 0);
        let mut before = wire(&d);
        let history = d.editor().history_state();
        d.dispatch_with_diagnostic(request()).unwrap();
        let saved = d.to_bytes().unwrap();
        assert_eq!(saved.len(), MAX_WORKFLOW_BYTES, "{id}");
        let reopened = editable(&saved);
        assert_eq!(reopened.editor().document(), d.editor().document(), "{id}");
        let doc = wire(&reopened);
        let step = &doc["body"][0]["then"][0];
        assert_eq!(step["action"], id);
        assert_eq!(step["outputs"][output], "fresh_text");
        assert_eq!(
            doc["variables"].as_array().unwrap().last().unwrap(),
            &json!({"id":"fresh_text","name":"Results","scope":"local","type":type_label})
        );
        assert_eq!(d.editor().undo_depth(), 1, "{id}");
        d.dispatch(Command::Undo).unwrap();
        before["revision"] = json!(9);
        assert_eq!(wire(&d), before, "{id}");
        assert_eq!(d.editor().history_state(), history, "{id}");
        assert_eq!(d.editor().undo_depth(), 0, "{id}");
    }
}
