//! A reopened workflow offers the column names that its own steps were saved
//! with, finds each saved choice among them, and never guesses.
use std::rc::Rc;

use lensweft_editor::workflow::{
    column_identity::{
        authoring_provider::{
            recalls_columns, ColumnChange, ColumnSpec, NativeSortSchemaAttachment, SavedColumn,
            SchemaChange,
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

fn group(node: &str, from: &str, to: &str, columns: &[(u64, &str)]) -> Value {
    let keys: Vec<_> = columns.iter().map(|(s, n)| record(from, *s, n)).collect();
    json!({"kind":"action","id":node,"action":"data.group","version":1,
        "inputs":{"table":variable(from),"keys":literal("List", json!(keys)),
            "aggregations":literal("JSON", json!({"op":"count_rows","alias":"Orders"}))},
        "outputs":{"table":to}})
}

fn join(node: &str, left: &str, right: &str, to: [&str; 2]) -> Value {
    let pair = json!({"type":"Record","value":{
        "left":record(left, 3, "Customer"),"right":record(right, 9, "Id")}});
    json!({"kind":"action","id":node,"action":"data.join","version":1,
        "inputs":{"left":variable(left),"right":variable(right),
            "keys":literal("List", json!([pair])),"mode":literal("Text", json!("inner")),
            "cardinality":literal("Text", json!("one_to_one"))},
        "outputs":{"table":to[0],"unmatched":to[1]}})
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

    /// Replace the definition of a table by these names. A column keeps its
    /// identity if its present name is given as `old>new` or stays the same.
    fn redefine(&mut self, table: &str, names: &[&str]) {
        let document = self.draft.editor().document();
        let table = id(table);
        let schema = self
            .columns
            .describe_schema(document, &self.session, &table)
            .unwrap();
        let columns = names
            .iter()
            .map(|name| {
                let (old, new) = name.split_once('>').unwrap_or((name, name));
                let spec = ColumnSpec {
                    caption: new.into(),
                    kind: Scalar::Text,
                    nullable: false,
                    available: true,
                };
                match schema.columns().iter().find(|c| c.spec().caption == old) {
                    Some(column) => ColumnChange::Keep {
                        id: column.id().clone(),
                        spec,
                    },
                    None => ColumnChange::New(spec),
                }
            })
            .collect();
        let change = SchemaChange::Replace {
            expected: schema.revision().clone(),
            columns,
        };
        self.columns
            .change_described_schema(document, &self.session, &table, change)
            .unwrap();
    }
}

#[test]
fn every_table_of_a_chain_offers_the_names_its_steps_use() {
    let body = vec![
        filter("one", "input", "kept", &[(3, "Region")]),
        sort("two", "kept", "sorted", &[(8, "Item")]),
        group("three", "sorted", "grouped", &[(12, "Region")]),
        sort("four", "grouped", "last", &[(20, "Region")]),
    ];
    let mut now = recall(open(&["input", "kept", "sorted", "grouped", "last"], body));
    // Filter and Sort keep every column, so the source has Item as well.
    for table in ["input", "kept", "sorted"] {
        assert_eq!(now.names(table).unwrap(), ["Region", "Item"], "{table}");
        assert!(now.columns.only_recalled(&id(table)));
    }
    assert_eq!(now.names("grouped").unwrap(), ["Region", "Orders"]);
    assert!(!now.columns.only_recalled(&id("grouped")));
    assert_eq!(now.find(0), ["found Region"]);
    assert_eq!(now.find(1), ["found Item"]);
    assert_eq!(now.find(3), ["found Region"]);

    // More names, from a file or typed, leave the saved choices as they are.
    now.redefine("input", &["Note", "Region", "Item"]);
    assert_eq!(now.names("sorted").unwrap(), ["Note", "Region", "Item"]);
    assert_eq!(now.names("last").unwrap(), ["Region", "Orders"]);
    assert_eq!(now.find(1), ["found Item"]);
    assert!(!now.columns.only_recalled(&id("sorted")));

    // A renamed or removed column is missing. No other column replaces it.
    now.redefine("input", &["Note", "Region>Zone", "Item"]);
    assert_eq!(now.find(0), ["missing"]);
    assert_eq!(now.find(1), ["found Item"]);
    now.redefine("input", &["Note"]);
    assert_eq!(now.find(1), ["missing"]);
}

#[test]
fn a_joined_table_keeps_a_name_that_only_a_later_step_uses() {
    let body = vec![
        join("one", "input", "ids", ["joined", "rest"]),
        filter("two", "joined", "kept", &[(30, "City")]),
        sort("three", "input", "sorted", &[(4, "Price")]),
        sort("four", "ids", "last", &[(9, "Id")]),
    ];
    let tables = ["input", "ids", "joined", "rest", "kept", "sorted", "last"];
    let mut now = recall(open(&tables, body));
    assert_eq!(
        now.names("joined").unwrap(),
        ["Customer", "Price", "City"],
        "the key of the right table is not in the result"
    );
    assert!(now.columns.only_recalled(&id("joined")));
    assert!(!now.columns.only_recalled(&id("rest")));
    assert_eq!(now.find(1), ["found City"]);

    // Two workflow Inputs, and a Sort reads each. Both can be edited.
    let document = now.draft.editor().document();
    let visit = now
        .columns
        .begin_sort_visit(document, &now.session)
        .unwrap();
    for table in ["input", "ids"] {
        assert!(now
            .columns
            .sort_lease(document, &now.session, &visit, &id(table))
            .is_ok());
    }

    // The other side can still have it. After both are told, it is missing.
    now.redefine("input", &["Customer", "Price"]);
    now.redefine("input", &["Customer", "Price", "Note"]);
    assert_eq!(now.find(1), ["found City"]);
    now.redefine("ids", &["Id", "Street"]);
    assert_eq!(
        now.names("joined").unwrap(),
        ["Customer", "Price", "Note", "Street"]
    );
    assert_eq!(now.find(1), ["missing"]);
    now.redefine("ids", &["Id", "Street", "City"]);
    assert_eq!(now.find(1), ["found City"]);
}

#[test]
fn a_name_that_fits_two_columns_is_not_chosen() {
    let twins = filter(
        "one",
        "input",
        "kept",
        &[(3, "Same"), (4, "Same"), (5, "Item")],
    );
    let mut now = recall(open(&["input", "kept"], vec![twins]));
    assert_eq!(now.names("input").unwrap(), ["Same", "Same", "Item"]);
    assert_eq!(now.find(0), ["ambiguous", "ambiguous", "found Item"]);
    // One column of that name does not tell which of the two was meant.
    now.redefine("input", &["Same", "Item"]);
    assert_eq!(now.find(0), ["ambiguous", "ambiguous", "found Item"]);

    // The user adds a second column of a name that was clear before.
    let one = sort("one", "input", "sorted", &[(3, "Item")]);
    let mut now = recall(open(&["input", "sorted"], vec![one]));
    now.redefine("input", &["Item", "New>Item"]);
    assert_eq!(now.find(0), ["ambiguous"]);
}

#[test]
fn each_step_is_found_by_the_name_it_says() {
    // Undo can bring back a step from before a reopening, so the same tokens
    // can carry another name in another step.
    let body = vec![
        filter("one", "input", "kept", &[(3, "Region")]),
        sort("two", "input", "sorted", &[(3, "Item")]),
    ];
    let now = recall(open(&["input", "kept", "sorted"], body));
    assert_eq!(now.names("input").unwrap(), ["Region", "Item"]);
    assert_eq!(now.find(0), ["found Region"]);
    assert_eq!(now.find(1), ["found Item"]);
}

#[test]
fn a_step_saved_without_names_recalls_nothing() {
    let bare = sort("one", "input", "sorted", &[(3, ""), (4, "")]);
    let mut draft = open(&["input", "sorted"], vec![bare.clone()]);
    assert!(!recalls_columns(draft.editor().document(), &id("input")));
    assert!(draft.recall_saved_columns(&Rc::new(())).is_none());

    // Another step names a column of the table. That says nothing about these.
    let named = filter("two", "input", "kept", &[(3, "Region")]);
    let now = recall(open(&["input", "sorted", "kept"], vec![bare, named]));
    assert_eq!(now.names("input").unwrap(), ["Region"]);
    assert_eq!(now.find(0), ["missing", "missing"]);
}

#[test]
fn known_columns_are_never_replaced_by_recalled_ones() {
    let body = vec![
        sort("one", "input", "sorted", &[(3, "Region")]),
        sort("two", "ids", "last", &[(3, "Id")]),
    ];
    let mut draft = open(&["input", "ids", "sorted", "last"], body);
    let session = Rc::new(());
    let spec = ColumnSpec {
        caption: "Mine".into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    };
    let request = draft
        .stage_native_sort_define(&session, &id("input"), vec![spec])
        .unwrap();
    let (columns, _) = draft.apply_native_sort_define(&session, request).unwrap();
    assert!(
        draft.recall_saved_columns(&session).is_none(),
        "this draft has live columns"
    );
    let mut now = Session {
        draft,
        session,
        columns,
    };
    assert_eq!(now.names("ids"), None);
    let document = now.draft.editor().document();
    assert!(now.columns.add_recalled_columns(document, &now.session));
    assert!(!now.columns.add_recalled_columns(document, &now.session));
    assert_eq!(now.names("input").unwrap(), ["Mine"]);
    assert_eq!(now.names("sorted").unwrap(), ["Mine"]);
    assert_eq!(now.names("ids").unwrap(), ["Id"]);
    assert_eq!(now.find(0), ["missing"], "Region is not in the definition");
}
