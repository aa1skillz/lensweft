//! A reopened workflow offers the column names that its own steps were saved
//! with, finds each saved choice among them, and never guesses.
use std::rc::Rc;

use lensweft_editor::workflow::{
    column_identity::{
        authoring_provider::{
            recalls_columns, ColumnChange, ColumnSpec, NativeSortSchemaAttachment, SavedColumn,
            SavedTableTarget, SchemaChange, SortSavedStage,
        },
        saved, ColumnRef, SortDirection, SortKey,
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
    open_with(tables, body, Vec::new())
}

/// The same, with the list and the item of a loop.
fn open_with_loop(tables: &[&str], body: Vec<Value>) -> Box<WorkflowDraft> {
    let texts = vec![
        json!({"id":"parts","name":"parts","type":"List","scope":"local"}),
        json!({"id":"part","name":"part","type":"Text","scope":"local"}),
    ];
    open_with(tables, body, texts)
}

fn open_with(tables: &[&str], body: Vec<Value>, others: Vec<Value>) -> Box<WorkflowDraft> {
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
        .chain(others)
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
        assert!(now.columns.told_by_steps(&id(table)));
    }
    assert_eq!(now.names("grouped").unwrap(), ["Region", "Orders"]);
    // The Group tells all columns of its result, but its key has the name that
    // the workflow gave.
    assert!(now.columns.told_by_steps(&id("grouped")));
    assert_eq!(now.find(0), ["found Region"]);
    assert_eq!(now.find(1), ["found Item"]);
    assert_eq!(now.find(3), ["found Region"]);

    // More names, from a file or typed, leave the saved choices as they are.
    now.redefine("input", &["Note", "Region", "Item"]);
    assert_eq!(now.names("sorted").unwrap(), ["Note", "Region", "Item"]);
    assert_eq!(now.names("last").unwrap(), ["Region", "Orders"]);
    assert_eq!(now.find(1), ["found Item"]);
    assert!(!now.columns.told_by_steps(&id("sorted")));

    // A renamed or removed column is missing. No other column replaces it.
    now.redefine("input", &["Note", "Region>Zone", "Item"]);
    assert_eq!(now.find(0), ["missing"]);
    assert_eq!(now.find(1), ["found Item"]);
    now.redefine("input", &["Note"]);
    assert_eq!(now.find(1), ["missing"]);
}

/// A Join of version 2 by Customer and Id. It adds these columns, or all.
fn typed_join(columns: Option<&[(u64, &str)]>) -> Value {
    let column = |table: &str, serial, name: &str| -> Value {
        let fields = tokens(table, serial, name).into_iter();
        let fields: serde_json::Map<_, _> = fields
            .map(|(key, value)| (key.into(), value.into()))
            .collect();
        fields.into()
    };
    let text = json!({"kind":"text","ignore_case":false});
    let added = match columns {
        Some(columns) => columns
            .iter()
            .map(|(n, name)| column("ids", *n, name))
            .collect(),
        None => json!("all"),
    };
    let options = json!({
        "pairs":[{"left":column("input", 3, "Customer"),"right":column("ids", 9, "Id"),
            "compare":{"left":text,"right":text,"ignore_spaces":false}}],
        "alone":"keep","several":"refuse","columns":added});
    json!({"kind":"action","id":"one","action":"data.join","version":2,
        "inputs":{"left":variable("input"),"right":variable("ids"),
            "options":literal("JSON", options)},
        "outputs":{"table":"joined","unmatched":"rest"}})
}

/// The right table can have more columns, but a Join that names those it adds
/// adds no other.
#[test]
fn a_join_that_names_its_columns_says_all_of_its_result() {
    let tables = ["input", "ids", "joined", "rest", "kept"];
    let session = |columns| {
        let later = filter("two", "joined", "kept", &[(30, "City")]);
        let mut now = recall(open(&tables, vec![typed_join(columns), later]));
        // Now the left table is told as a whole. The right one is not.
        now.redefine("input", &["Customer", "Price", "Note"]);
        now
    };
    let all = session(None);
    assert_eq!(
        all.names("joined").unwrap(),
        ["Customer", "Price", "Note", "City"]
    );
    assert_eq!(all.find(1), ["found City"]);
    let some = session(Some(&[(11, "Phone")]));
    assert_eq!(some.names("ids").unwrap(), ["Id", "Phone"]);
    assert_eq!(
        some.names("joined").unwrap(),
        ["Customer", "Price", "Note", "Phone"]
    );
    assert_eq!(some.find(1), ["missing"]);
    for now in [&all, &some] {
        assert_eq!(now.names("rest").unwrap(), ["Customer", "Price", "Note"]);
    }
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
    assert!(now.columns.told_by_steps(&id("joined")));
    assert!(!now.columns.told_by_steps(&id("rest")));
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
    assert!(now
        .columns
        .add_recalled_columns(document, &now.session, None));
    assert!(!now
        .columns
        .add_recalled_columns(document, &now.session, None));
    assert_eq!(now.names("input").unwrap(), ["Mine"]);
    assert_eq!(now.names("sorted").unwrap(), ["Mine"]);
    assert_eq!(now.names("ids").unwrap(), ["Id"]);
    assert_eq!(now.find(0), ["missing"], "Region is not in the definition");
}

/// Several steps write `kept`. The column that its reader was saved with stays
/// known, whatever the writers tell.
#[test]
fn a_reader_keeps_its_saved_column_whoever_writes_the_table() {
    let from = |node: &str, table: &str, name: &str| filter(node, table, "kept", &[(3, name)]);
    let branches = |then: Vec<Value>, other: Vec<Value>| {
        json!({"kind":"if","id":"either","condition":literal("Boolean", json!(true)),
            "then":then,"else":other})
    };
    let each = |body: Vec<Value>| {
        json!({"kind":"for_each","id":"each","label":"Each","disabled":false,
            "items":"parts","item":"part","body":body})
    };
    let split = json!({"kind":"action","id":"split","action":"text.split","version":1,
        "inputs":{"text":literal("Text", json!("a,b")),"delimiter":literal("Text", json!(","))},
        "outputs":{"parts":"parts"}});
    let read = json!({"kind":"action","id":"read","action":"csv.read","version":1,
        "inputs":{"path":literal("FilePath", json!("/data/orders.csv"))},
        "outputs":{"table":"kept"}});
    let reader = || sort("reader", "kept", "sorted", &[(8, "Item")]);
    let same = || from("one", "input", "Region");
    let other = || from("two", "ids", "Zone");
    let third = || from("three", "input", "Region");
    let cases = [
        (
            "two equal",
            vec![branches(vec![same()], vec![third()]), reader()],
        ),
        (
            "two unlike",
            vec![branches(vec![same()], vec![other()]), reader()],
        ),
        (
            "three writers",
            vec![same(), branches(vec![other()], vec![third()]), reader()],
        ),
        ("a file read before", vec![read.clone(), same(), reader()]),
        ("a file read after", vec![same(), read, reader()]),
        (
            "a loop",
            vec![split.clone(), same(), each(vec![third()]), reader()],
        ),
        (
            "a loop that reads first",
            vec![split, same(), each(vec![reader(), other()])],
        ),
    ];
    for (case, body) in cases {
        let step = body.len() - 1;
        let looped = case == "a loop that reads first";
        let mut now = recall(open_with_loop(&["input", "ids", "kept", "sorted"], body));
        assert!(now.columns.told_by_steps(&id("kept")), "{case}");
        let names = now.names("kept").unwrap();
        assert!(names.contains(&"Item".into()), "{case}: {names:?}");
        if !looped {
            assert_eq!(now.find(step), ["found Item"], "{case}");
        }
        // The result of the reader has the column too.
        assert!(now.names("sorted").unwrap().contains(&"Item".into()));

        // Another look at the columns issues no new identities.
        let issued = |now: &Session| -> Vec<String> {
            let document = now.draft.editor().document();
            let table = now
                .columns
                .describe_schema(document, &now.session, &id("kept"))
                .unwrap();
            table.columns().iter().map(|c| c.saved_id()).collect()
        };
        let first = issued(&now);
        let document = now.draft.editor().document();
        now.columns
            .add_recalled_columns(document, &now.session, None);
        assert_eq!(issued(&now), first, "{case}");
    }
}

/// The user says which columns the only source has. Then the workflow adds
/// none to the result, unless a file is read into the same table.
#[test]
fn a_known_source_decides_unless_a_file_is_read_into_the_table() {
    let read = json!({"kind":"action","id":"read","action":"csv.read","version":1,
        "inputs":{"path":literal("FilePath", json!("/data/orders.csv"))},
        "outputs":{"table":"kept"}});
    let kept = || filter("one", "input", "kept", &[(3, "Region")]);
    let reader = || sort("two", "kept", "sorted", &[(8, "Item")]);
    let tables = ["input", "kept", "sorted"];

    let mut now = recall(open(&tables, vec![kept(), reader()]));
    now.redefine("input", &["Region"]);
    assert_eq!(now.find(1), ["missing"]);
    assert!(!now.columns.told_by_steps(&id("kept")));

    let mut now = recall(open(&tables, vec![kept(), read, reader()]));
    now.redefine("input", &["Region"]);
    assert_eq!(now.names("kept").unwrap(), ["Region", "Item"]);
    assert_eq!(now.find(2), ["found Item"]);
    assert!(now.columns.told_by_steps(&id("kept")));
}

/// Each reopening gives the same columns new identities. Only identities of
/// one schema tell two columns apart.
#[test]
fn a_column_saved_in_two_sessions_is_still_one() {
    let mut later = sort("two", "input", "last", &[(9, "Same")]);
    let old = later.to_string().replace("session_7", "session_8");
    later = serde_json::from_str(&old).unwrap();
    let first = sort("one", "input", "sorted", &[(3, "Same")]);
    let now = recall(open(&["input", "sorted", "last"], vec![first, later]));
    assert_eq!(now.names("input").unwrap(), ["Same"]);
    assert_eq!(now.find(0), ["found Same"]);
    assert_eq!(now.find(1), ["found Same"]);
}

/// The steps name more columns than one definition can hold.
#[test]
fn the_step_being_edited_never_loses_a_name() {
    let names: Vec<_> = (0..544).map(|n| format!("C{n}")).collect();
    let mut tables = vec!["input".to_owned()];
    let mut body = Vec::new();
    for (step, names) in names.chunks(16).enumerate() {
        let keys: Vec<_> = names
            .iter()
            .enumerate()
            .map(|(key, name)| ((step * 16 + key) as u64 + 1, name.as_str()))
            .collect();
        tables.push(format!("t{step}"));
        body.push(filter(
            &format!("s{step}"),
            "input",
            &tables[step + 1],
            &keys,
        ));
    }
    let tables: Vec<_> = tables.iter().map(String::as_str).collect();
    let mut draft = open(&tables, body);
    let session = Rc::new(());
    let columns = draft
        .recall_columns_for_step(&session, Some(&id("s33")))
        .unwrap();
    let mut now = Session {
        draft,
        session,
        columns,
    };
    assert_eq!(now.names("input").unwrap().len(), 512);
    assert!(now.find(33).iter().all(|found| found.starts_with("found")));
    for step in [32, 0, 33] {
        let edited = id(&format!("s{step}"));
        let document = now.draft.editor().document();
        now.columns
            .add_recalled_columns(document, &now.session, Some(&edited));
        assert!(!now.columns.lacks_names_of(document, &edited));
        let found = now.find(step);
        assert!(found.iter().all(|f| f.starts_with("found")), "{step}");
    }
}

fn csv(to: &str) -> Value {
    json!({"kind":"action","id":"read","action":"csv.read","version":1,
        "inputs":{"path":literal("FilePath", json!("/data/orders.csv"))},
        "outputs":{"table":to}})
}

fn define(draft: &mut WorkflowDraft, session: &Rc<()>, table: &str) -> NativeSortSchemaAttachment {
    let note = ColumnSpec {
        caption: "Note".into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    };
    let request = draft
        .stage_native_sort_define(session, &id(table), vec![note])
        .unwrap();
    draft.apply_native_sort_define(session, request).unwrap().0
}

/// Every table with its issued columns.
fn issued(now: &Session, tables: &[&str]) -> Vec<Option<Vec<String>>> {
    let document = now.draft.editor().document();
    let schema = |table: &&str| {
        let columns = &now.columns;
        let schema = columns.describe_schema(document, &now.session, &id(table));
        let columns = schema.ok()?.columns().iter();
        Some(columns.map(|c| c.saved_id()).collect())
    };
    tables.iter().map(schema).collect()
}

/// More names than fit, so a look puts those of its step first. After Cancel
/// the next look must not know of that.
#[test]
fn a_cancelled_look_does_not_change_which_names_fit() {
    let names: Vec<_> = (0..544).map(|n| format!("C{n}")).collect();
    let mut tables = vec!["input".to_owned(), "ids".to_owned()];
    let mut body = Vec::new();
    for (step, names) in names.chunks(16).enumerate() {
        let key = |(key, name): (usize, &String)| ((step * 16 + key) as u64 + 1, name.clone());
        let keys: Vec<_> = names.iter().enumerate().map(key).collect();
        let keys: Vec<_> = keys.iter().map(|(n, name)| (*n, name.as_str())).collect();
        let to = format!("t{step}");
        body.push(filter(&format!("s{step}"), "input", &to, &keys));
        tables.push(to);
    }
    let tables: Vec<_> = tables.iter().map(String::as_str).collect();
    let mut draft = open(&tables, body);
    let session = Rc::new(());
    let columns = define(&mut draft, &session, "ids");
    let mut now = Session {
        draft,
        session,
        columns,
    };
    let document = now.draft.editor().document();
    let before = now.columns.before_look();
    now.columns
        .add_recalled_columns(document, &now.session, Some(&id("s33")));
    assert!(now.names("input").unwrap().contains(&"C543".into()));
    now.columns.cancel_look(before);
    assert_eq!(now.names("input"), None);
    let document = now.draft.editor().document();
    now.columns
        .add_recalled_columns(document, &now.session, None);
    assert_eq!(now.names("input").unwrap(), names[..512]);
}

/// A step or a file can bring the name into a table with two writers, so no
/// single source is said to have it.
#[test]
fn a_name_of_a_table_with_two_writers_is_not_said_of_a_source() {
    let first = || sort("one", "input", "kept", &[(3, "Region")]);
    let other = sort("two", "ids", "kept", &[(4, "Zone")]);
    for second in [other, csv("kept")] {
        let reader = sort("reader", "kept", "sorted", &[(8, "Item")]);
        let tables = ["input", "ids", "kept", "sorted"];
        let now = recall(open(&tables, vec![first(), second, reader]));
        assert_eq!(now.names("input").unwrap(), ["Region"]);
        assert!(now.names("kept").unwrap().contains(&"Item".into()));
        assert_eq!(now.find(2), ["found Item"]);
    }
}

/// The user says all columns of the only source, but a file is read into the
/// result as well. The result can have a column that only its reader names.
#[test]
fn a_file_read_into_a_result_can_bring_a_column() {
    for (file, found) in [(true, "found Item"), (false, "missing")] {
        let mut body = vec![
            sort("one", "input", "kept", &[(3, "Region")]),
            sort("reader", "kept", "sorted", &[(8, "Item")]),
        ];
        if file {
            body.push(csv("kept"));
        }
        let mut now = recall(open(&["input", "kept", "sorted"], body));
        now.redefine("input", &["Region", "Note"]);
        assert_eq!(now.find(1), [found]);
        assert_eq!(now.columns.told_by_steps(&id("kept")), file);
    }
}

/// Tables that feed each other come out the same however often and after
/// whatever other change they are worked out.
#[test]
fn tables_that_feed_themselves_come_to_rest() {
    let back = |from: &str| sort("back", from, "kept", &[(20, "Price")]);
    let joined = |left: &str, right: &str| join("one", left, right, ["made", "rest"]);
    let split = json!({"kind":"action","id":"split","action":"text.split","version":1,
        "inputs":{"text":literal("Text", json!("a,b")),"delimiter":literal("Text", json!(","))},
        "outputs":{"parts":"parts"}});
    let each = |body: Vec<Value>| {
        json!({"kind":"for_each","id":"each","label":"Each","disabled":false,
            "items":"parts","item":"part","body":body})
    };
    let prices = || filter("prices", "input", "cheap", &[(10, "Price"), (11, "Unit")]);
    let cases = [
        (
            "left",
            vec![csv("kept"), joined("kept", "input"), back("made"), prices()],
            1,
        ),
        (
            "right",
            vec![csv("kept"), joined("input", "kept"), back("made"), prices()],
            2,
        ),
        (
            "group",
            vec![
                csv("kept"),
                group("one", "kept", "made", &[(5, "Price")]),
                back("made"),
                prices(),
            ],
            1,
        ),
        (
            "in a loop",
            vec![
                split,
                csv("kept"),
                each(vec![joined("kept", "input"), back("made")]),
                prices(),
            ],
            1,
        ),
    ];
    let tables = ["input", "ids", "kept", "made", "rest", "cheap"];
    for (case, body, most) in cases {
        let mut now = recall(open_with_loop(&tables, body));
        let first = issued(&now, &tables);
        for table in ["kept", "made"] {
            let names = now.names(table).unwrap();
            for name in &names {
                let count = names.iter().filter(|other| *other == name).count();
                assert!(count <= most, "{case}: {table} {names:?}");
            }
        }
        let document = now.draft.editor().document();
        let session = &now.session;
        assert!(!now.columns.add_recalled_columns(document, session, None));
        assert_eq!(issued(&now, &tables), first, "{case}");
        let ids = ColumnSpec {
            caption: "Code".into(),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        };
        let change = SchemaChange::Define(vec![ids]);
        let document = now.draft.editor().document();
        now.columns
            .change_described_schema(document, &now.session, &id("ids"), change)
            .unwrap();
        let after = issued(&now, &tables);
        assert_eq!((&after[0], &after[2..]), (&first[0], &first[2..]), "{case}");
        // A column that the source loses is not kept by the loop of tables.
        now.redefine("input", &["Customer", "Id", "Price"]);
        for table in ["kept", "made"] {
            let names = now.names(table).unwrap();
            assert!(!names.contains(&"Unit".into()), "{case}: {table} {names:?}");
        }
    }
}

/// Naming a column for the other of two tables that feed each other moves no
/// column in either of them.
#[test]
fn a_name_keeps_its_place_whichever_table_of_a_loop_it_is_learned_for() {
    let tables = ["input", "kept", "made", "rest", "cheap"];
    let mut now = recall(open(
        &tables,
        vec![
            csv("kept"),
            join("one", "kept", "input", ["made", "rest"]),
            sort("back", "made", "kept", &[(20, "Price")]),
            filter("notes", "kept", "cheap", &[(30, "Note")]),
        ],
    ));
    let first = issued(&now, &tables);
    let names = now.names("made").unwrap();
    assert!(names.contains(&"Note".into()), "{names:?}");
    let document = now.draft.editor().document();
    let made = now
        .columns
        .describe_schema(document, &now.session, &id("made"));
    let made = made.unwrap().columns().to_vec();
    let note = made.iter().find(|c| c.spec().caption == "Note").unwrap();
    let captions = now.columns.column_captions();
    let (column, _) = captions
        .iter()
        .find(|(column, _)| column.matches_column_id(note.id().as_str()))
        .unwrap();
    let keys = [SortKey {
        column: column.clone(),
        direction: SortDirection::Asc,
    }];
    let target = SavedTableTarget {
        workflow: document.id().clone(),
        revision: document.revision(),
        node_id: id("back"),
    };
    let visit = now
        .columns
        .begin_sort_visit(document, &now.session)
        .unwrap();
    let lease = now
        .columns
        .sort_lease(document, &now.session, &visit, &id("made"))
        .unwrap();
    let stage = SortSavedStage {
        target: target.clone(),
        destination: &id("kept"),
        ordered_keys: &keys,
    };
    let (draft, session) = (&mut now.draft, &now.session);
    let staged = now
        .columns
        .stage_saved_sort_controls(draft, session, &visit, &lease, stage)
        .unwrap();
    now.columns
        .apply_saved_sort_controls(draft, session, &visit, &lease, &target, staged)
        .unwrap();
    assert_eq!(now.find(2), ["found Note"]);
    assert_eq!(issued(&now, &tables), first);
}

/// Definitions of the user can be given again after any edit. A step that was
/// saved with older identities finds its columns by name.
#[test]
fn given_columns_are_issued_anew_and_saved_steps_find_them() {
    let session = Rc::new(());
    let mut draft = open(
        &["input", "sorted"],
        vec![sort("sort", "input", "sorted", &[(3, "Amount")])],
    );
    let before = draft.to_bytes().unwrap();
    let text = |caption: &str| ColumnSpec {
        caption: caption.into(),
        kind: Scalar::Text,
        nullable: false,
        available: true,
    };
    let columns = [text("Order"), text("Amount"), text("Khách hàng")];
    let (input, gone) = (id("input"), id("gone"));

    // A table that is not there any more gives nothing.
    let nothing = draft.define_columns_again(&session, [(&gone, &columns[..])]);
    assert!(nothing.is_none());
    let live = draft
        .define_columns_again(&session, [(&gone, &columns[..]), (&input, &columns[..])])
        .unwrap();
    let captions = |table: &Id| {
        let document = draft.editor().document();
        let schema = live.describe_schema(document, &session, table).unwrap();
        let columns = schema.columns().iter();
        columns
            .map(|c| c.spec().caption.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(captions(&input), ["Order", "Amount", "Khách hàng"]);
    assert_eq!(captions(&id("sorted")), captions(&input));
    assert!(!live.told_by_steps(&input));
    let Node::Action {
        action: Action::Catalog(step),
        ..
    } = &draft.editor().document().body()[0]
    else {
        panic!("the Sort step");
    };
    let keys = saved_sort_keys(step).unwrap();
    let saved: Vec<_> = keys.into_iter().map(|key| key.column).collect();
    assert!(matches!(
        live.find_saved_columns(&saved)[..],
        [SavedColumn::Found(_)]
    ));
    assert_eq!(draft.to_bytes().unwrap(), before);
    // One owner at a time.
    let second = draft.define_columns_again(&session, [(&input, &columns[..])]);
    assert!(second.is_none());
    drop(live);
    let again = draft.define_columns_again(&session, [(&input, &columns[..])]);
    assert!(again.is_some());
}
