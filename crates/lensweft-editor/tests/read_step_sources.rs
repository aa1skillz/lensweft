//! What a new step can read: the tables of earlier steps, and computed paths.
use lensweft_catalog::{resolve, Field, Kind};
use lensweft_editor::{
    workflow::column_identity::definable_table, Action, Bindings, Branch, BranchStep,
    EditorSession, Id, Input, InsertionSlot, Node, PriorTextTarget, Scalar, Scope, Variable,
    WorkflowDocument,
};

const READERS: [&str; 5] = [
    "csv.read",
    "excel.read_file",
    "file.read_text",
    "file.exists",
    "file.info",
];

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn variable(name: &str, ty: Scalar, scope: Scope) -> Variable {
    Variable {
        id: id(name),
        name: name.into(),
        ty,
        scope,
    }
}

fn step(node: &str, action: &str, inputs: &[(&str, Input)], output: (&str, &str)) -> Node {
    let bindings = Bindings {
        inputs: inputs
            .iter()
            .map(|(name, value)| ((*name).into(), value.clone()))
            .collect(),
        outputs: [(output.0.into(), id(output.1))].into(),
    };
    Node::Action {
        id: id(node),
        action: Action::catalog(action, 1, bindings).unwrap(),
    }
}

fn file(path: &str) -> Input {
    Input::FilePath(path.into())
}

/// A CSV file and a sheet are read, then a list of paths in a loop.
fn session() -> EditorSession {
    let body = vec![
        step(
            "csv",
            "csv.read",
            &[("path", file("/a.csv"))],
            ("table", "rows"),
        ),
        step(
            "xlsx",
            "excel.read_file",
            &[
                ("path", file("/a.xlsx")),
                ("sheet", Input::Text("Data".into())),
            ],
            ("table", "cells"),
        ),
        step(
            "list",
            "text.split",
            &[
                ("text", Input::Text("/a/b".into())),
                ("delimiter", Input::Text(",".into())),
            ],
            ("parts", "files"),
        ),
        Node::ForEach {
            id: id("every"),
            items: id("files"),
            item: id("one"),
            cells: vec![],
            body: vec![step(
                "note",
                "file.read_text",
                &[("path", Input::Variable(id("one")))],
                ("text", "text"),
            )],
        },
    ];
    let variables = vec![
        variable("typed", Scalar::Text, Scope::Input),
        variable("given", Scalar::DataTable, Scope::Input),
        variable("rows", Scalar::DataTable, Scope::Local),
        variable("cells", Scalar::DataTable, Scope::Output),
        variable("unwritten", Scalar::DataTable, Scope::Local),
        variable("files", Scalar::List, Scope::Local),
        variable("one", Scalar::Text, Scope::Local),
        variable("text", Scalar::Text, Scope::Local),
    ];
    EditorSession::new(WorkflowDocument::with_variables(id("flow"), 0, body, variables).unwrap())
}

/// The gap after `left`, before `right`.
fn slot(left: &str, right: &str, scope: Vec<BranchStep>) -> InsertionSlot {
    let node = |name: &str| (!name.is_empty()).then(|| id(name));
    InsertionSlot {
        workflow: id("flow"),
        revision: 0,
        scope,
        left: node(left),
        right: node(right),
    }
}

fn inside() -> Vec<BranchStep> {
    vec![BranchStep {
        parent: id("every"),
        branch: Branch::Body,
    }]
}

fn names(found: Vec<&Id>) -> Vec<&str> {
    found.into_iter().map(Id::as_str).collect()
}

#[test]
fn a_new_table_step_is_offered_the_closest_earlier_table_first() {
    let session = session();
    for (slot, expected) in [
        (slot("", "csv", vec![]), &[][..]),
        (slot("csv", "xlsx", vec![]), &["rows"]),
        (slot("xlsx", "list", vec![]), &["cells", "rows"]),
        (slot("", "note", inside()), &["cells", "rows"]),
    ] {
        assert_eq!(names(session.prior_tables(&slot).unwrap()), expected);
    }
}

#[test]
fn only_tables_from_outside_have_columns_to_define() {
    let session = session();
    for (name, expected) in [
        ("given", true),
        ("rows", true),
        ("cells", true),
        ("unwritten", false),
        ("text", false),
        ("none", false),
    ] {
        assert_eq!(
            definable_table(session.document(), &id(name)),
            expected,
            "{name}"
        );
    }
}

#[test]
fn a_loop_item_and_earlier_text_can_be_the_path_of_every_reader() {
    let session = session();
    for action in READERS {
        let Kind::Action(entry) = &resolve(action, Some(1)).unwrap().kind else {
            panic!("an action")
        };
        let path = entry
            .fields
            .iter()
            .find(|Field { key, .. }| *key == "path")
            .unwrap();
        for (slot, expected) in [
            (slot("list", "every", vec![]), &[][..]),
            (slot("", "note", inside()), &["one"]),
            (slot("note", "", inside()), &["one", "text"]),
            // Neither the item nor its text exists after the loop.
            (slot("every", "", vec![]), &[]),
        ] {
            let target = PriorTextTarget::Insert(&slot);
            let found = session.prior_produced_text_sources(target, action, 1, path, None);
            assert_eq!(names(found.unwrap()), expected, "{action}");
        }
    }
}
