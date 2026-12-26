use lensweft_editor::{
    workflow::{decode, OpenedWorkflow},
    Action, CatalogAction, Id, MessagePart, Node, Scalar, Scope, Variable, WorkflowDocument,
};
use serde_json::json;

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn log(step: &str, input: &str) -> Node {
    let part = MessagePart::Text(id(input));
    Node::Action {
        id: id(step),
        action: Action::Catalog(
            CatalogAction::log_parts(vec![part.clone(), MessagePart::Literal("x".into()), part])
                .unwrap(),
        ),
    }
}

#[test]
fn reads_by_id_once_per_step_in_document_order_without_mutation() {
    let input = |key| Variable {
        id: id(key),
        name: "Same".into(),
        ty: Scalar::Text,
        scope: Scope::Input,
    };
    let document = WorkflowDocument::with_variables(
        id("flow"),
        7,
        vec![
            log("z", "x"),
            Node::If {
                id: id("branch"),
                condition: true,
                then_body: vec![log("b", "y"), log("c", "x")],
                else_body: vec![log("a", "x")],
            },
            log("last", "x"),
        ],
        vec![input("x"), input("y"), input("unused")],
    )
    .unwrap();
    let before = document.clone();
    let steps = document.input_used_by(&id("x")).unwrap();
    assert_eq!(steps, [&id("z"), &id("c"), &id("a"), &id("last")]);
    assert_eq!(document.input_used_by(&id("y")).unwrap(), [&id("b")]);
    assert_eq!(document.input_used_by(&id("unused")), Some(vec![]));
    assert_eq!(document.input_used_by(&id("missing")), None);
    assert_eq!(document, before);
}

#[test]
fn call_reads_arguments_once_and_keeps_callee_declarations_separate() {
    let flow = json!({
        "schema_version": 1, "workflow_id": "flow", "name": "Flow", "revision": 1,
        "layout": {"positions": {}}, "resources": [],
        "variables": [
            {"id":"source","name":"Source","type":"Text","scope":"input"},
            {"id":"dest","name":"Result","type":"Text","scope":"local"}
        ],
        "body": [{"kind":"call","version":1,"id":"call","subflow":"tidy",
            "inputs":{"first":{"kind":"variable","id":"source"},
                      "second":{"kind":"variable","id":"source"}},
            "outputs":{"out":"dest"}}],
        "subflows": [{"id":"tidy","name":"Tidy","layout":{"positions":{}},
            "variables":[
                {"id":"first","name":"First","type":"Text","scope":"input"},
                {"id":"second","name":"Second","type":"Text","scope":"input"},
                {"id":"out","name":"Out","type":"Text","scope":"output"}
            ],
            "body":[{"id":"trim","kind":"action","action":"text.trim","version":1,
                "inputs":{"text":{"kind":"variable","id":"first"}},"outputs":{"text":"out"}}]
        }]
    });
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
    else {
        panic!("editable workflow")
    };
    let document = draft.editor().document();
    assert_eq!(
        document.input_used_by(&id("source")).unwrap(),
        [&id("call")]
    );
    assert_eq!(document.input_used_by(&id("dest")), None);
    assert_eq!(document.input_used_by(&id("first")), None);
    let callee = &document.subflow(&id("tidy")).unwrap().document;
    assert_eq!(callee.input_used_by(&id("first")).unwrap(), [&id("trim")]);
}
