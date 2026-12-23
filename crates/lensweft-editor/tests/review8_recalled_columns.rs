//! Review of the column names that a reopened workflow recalls. The fixtures
//! are those of `recalled_columns.rs`.
use std::rc::Rc;

use lensweft_editor::workflow::{
    column_identity::{
        authoring_provider::{
            ColumnSpec, MetadataError, NativeSortSchemaAttachment, SavedColumn, SchemaChange,
        },
        saved, ColumnRef,
    },
    predicate::saved_predicate_rules,
    sort_binding::saved_sort_keys,
    OpenedWorkflow, WorkflowDraft,
};
use lensweft_editor::{Action, Id, Input, Node, Scalar};
use serde_json::{json, Value};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

/// The five tokens of a column that an earlier session issued.
fn tokens(table: &str, serial: u64, name: &str) -> [(&'static str, String); 5] {
    let column = format!("column_session_7_{serial:016x}");
    let column = if name.is_empty() {
        column
    } else {
        format!("{column}:{name}")
    };
    [
        ("table_id", table.into()),
        ("provider_id", "session_7".into()),
        ("schema_id", format!("schema_session_7_{table}")),
        ("schema_revision", "revision_session_7".into()),
        ("column_id", column),
    ]
}

fn record(table: &str, serial: u64, name: &str) -> Value {
    let fields: serde_json::Map<_, _> = tokens(table, serial, name)
        .into_iter()
        .map(|(key, value)| (key.into(), json!({"type":"Text","value":value})))
        .collect();
    json!({"type":"Record","value":fields})
}

fn literal(kind: &str, value: Value) -> Value {
    json!({"kind":"literal","value":{"type":kind,"value":value}})
}

fn variable(table: &str) -> Value {
    json!({"kind":"variable","id":table})
}

fn filter(node: &str, from: &str, to: &str, columns: &[(u64, &str)]) -> Value {
    let rules: Vec<_> = columns
        .iter()
        .map(|(serial, name)| {
            let column: serde_json::Map<_, _> = tokens(from, *serial, name)
                .into_iter()
                .map(|(key, value)| (key.into(), value.into()))
                .collect();
            json!({"column":column,"op":"eq","text":"x"})
        })
        .collect();
    json!({"kind":"action","id":node,"action":"data.filter","version":1,
        "inputs":{"table":variable(from),"condition":literal("JSON", json!({"all":rules}))},
        "outputs":{"table":to}})
}

fn sort(node: &str, from: &str, to: &str, columns: &[(u64, &str)]) -> Value {
    let keys: Vec<_> = columns
        .iter()
        .map(|(serial, name)| {
            json!({"type":"Record","value":{
                "column":record(from, *serial, name),
                "direction":{"type":"Text","value":"asc"}}})
        })
        .collect();
    json!({"kind":"action","id":node,"action":"data.sort","version":1,
        "inputs":{"table":variable(from),"columns":literal("List", json!(keys))},
        "outputs":{"table":to}})
}

/// Open a workflow with these tables: `i…` are Inputs, the rest are Local.
fn open(tables: &[&str], body: Vec<Value>) -> Box<WorkflowDraft> {
    let variables: Vec<_> = tables
        .iter()
        .map(|table| {
            let scope = if table.starts_with('i') {
                "input"
            } else {
                "local"
            };
            json!({"id":table,"name":table,"type":"DataTable","scope":scope})
        })
        .collect();
    let wire = json!({
        "schema_version":1,"workflow_id":"recall","name":"Recall","revision":4,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,"body":body
    });
    let bytes = serde_json::to_vec(&wire).unwrap();
    match saved::decode_for_run(&bytes).unwrap() {
        OpenedWorkflow::Editable(draft) => Box::new(draft),
        OpenedWorkflow::ReadOnly(read) => panic!("read-only: {:?}", read.reason()),
    }
}

struct Session {
    // Live columns belong to a document that stays in its place.
    draft: Box<WorkflowDraft>,
    session: Rc<()>,
    columns: NativeSortSchemaAttachment,
}

fn recall(mut draft: Box<WorkflowDraft>) -> Session {
    let before = (draft.to_bytes().unwrap(), draft.editor().undo_depth());
    let session = Rc::new(());
    let columns = draft.recall_saved_columns(&session).expect("named columns");
    let after = (draft.to_bytes().unwrap(), draft.editor().undo_depth());
    assert_eq!(after, before, "recalling is no edit");
    Session {
        draft,
        session,
        columns,
    }
}

impl Session {
    fn names(&self, table: &str) -> Option<Vec<String>> {
        let document = self.draft.editor().document();
        let schema = self
            .columns
            .describe_schema(document, &self.session, &id(table))
            .ok()?;
        Some(
            schema
                .columns()
                .iter()
                .map(|c| c.spec().caption.clone())
                .collect(),
        )
    }

    /// What the keys of a saved Sort or Filter mean now.
    fn find(&self, step: usize) -> Vec<String> {
        let Node::Action { action, .. } = &self.draft.editor().document().body()[step] else {
            panic!("an action");
        };
        let Action::Catalog(node) = action else {
            panic!("a table step");
        };
        let keys: Vec<ColumnRef> = if action.id() == "data.sort" {
            let keys = saved_sort_keys(node).unwrap();
            keys.into_iter().map(|key| key.column).collect()
        } else {
            let Some(Input::Variable(table)) = node.bindings().inputs.get("table") else {
                panic!("a source");
            };
            let Some(Input::Json(rules)) = node.bindings().inputs.get("condition") else {
                panic!("rules");
            };
            let rules = saved_predicate_rules(rules, table).unwrap();
            rules.into_iter().map(|(column, _, _)| column).collect()
        };
        self.columns
            .find_saved_columns(&keys)
            .into_iter()
            .map(|found| match found {
                SavedColumn::Found(live) => format!("found {}", live.saved_name().unwrap()),
                SavedColumn::Missing => "missing".into(),
                SavedColumn::Ambiguous => "ambiguous".into(),
            })
            .collect()
    }
}

fn spec(name: &str) -> ColumnSpec {
    ColumnSpec {
        caption: name.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    }
}

/// The saved tokens tell two columns of one table and one schema revision
/// apart. That both have one name makes the name unclear, whether one step
/// uses them or two.
#[test]
fn two_columns_of_one_name_stay_unclear_when_two_steps_use_them() {
    let one_step = sort("one", "input", "sorted", &[(3, "Same"), (4, "Same")]);
    let now = recall(open(&["input", "sorted"], vec![one_step]));
    assert_eq!(now.find(0), ["ambiguous", "ambiguous"]);

    let two_steps = vec![
        sort("one", "input", "sorted", &[(3, "Same")]),
        sort("two", "input", "last", &[(4, "Same")]),
    ];
    let now = recall(open(&["input", "sorted", "last"], two_steps));
    assert_eq!(
        (now.names("input").unwrap().len(), now.find(0), now.find(1)),
        (2, vec!["ambiguous".into()], vec!["ambiguous".into()]),
        "two different columns became one"
    );
}

/// Both branches write one table and a later step names a column of it.
#[test]
fn a_table_that_two_steps_write_keeps_the_names_its_own_reader_saved() {
    let branches = json!({"kind":"if","id":"either",
        "condition":literal("Boolean", json!(true)),
        "then":[filter("yes", "input", "kept", &[(3, "Region")])],
        "else":[filter("no", "input", "kept", &[(3, "Region")])]});
    let body = vec![branches, sort("two", "kept", "sorted", &[(8, "Item")])];
    let now = recall(open(&["input", "kept", "sorted"], body));
    assert_eq!(now.find(1), ["found Item"], "{:?}", now.names("kept"));
}

/// Two workflow Inputs. Looking at the step on the first one must not decide
/// whether the step on the second one can be edited.
#[test]
fn recalling_one_input_does_not_shut_out_another_that_is_defined_later() {
    let steps = || {
        open(
            &["input", "ids", "sorted", "last"],
            vec![
                sort("one", "input", "sorted", &[(3, "Region")]),
                sort("two", "ids", "last", &[(9, "")]),
            ],
        )
    };
    let lease = |now: &mut Session| -> Result<(), MetadataError> {
        let document = now.draft.editor().document();
        let visit = now.columns.begin_sort_visit(document, &now.session)?;
        now.columns
            .sort_lease(document, &now.session, &visit, &id("ids"))
            .map(|_| ())
    };

    // Without a look at the first step.
    let mut draft = steps();
    let session = Rc::new(());
    let request = draft
        .stage_native_sort_define(&session, &id("ids"), vec![spec("Id")])
        .unwrap();
    let (columns, _) = draft.apply_native_sort_define(&session, request).unwrap();
    let mut direct = Session {
        draft,
        session,
        columns,
    };
    assert_eq!(lease(&mut direct), Ok(()));

    let mut looked = recall(steps());
    let document = looked.draft.editor().document();
    looked
        .columns
        .change_described_schema(
            document,
            &looked.session,
            &id("ids"),
            SchemaChange::Define(vec![spec("Id")]),
        )
        .unwrap();
    assert_eq!(lease(&mut looked), Ok(()), "after a look at the first step");
}
