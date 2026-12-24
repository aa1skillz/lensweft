//! Review of the column names that a reopened workflow recalls. The fixtures
//! are those of `recalled_columns.rs`.
use std::rc::Rc;

use lensweft_editor::workflow::{
    column_identity::{
        authoring_provider::{
            ColumnChange, ColumnSpec, MetadataError, NativeSortSchemaAttachment, SavedColumn,
            SavedTableTarget, SchemaChange, SortSavedStage,
        },
        saved, ColumnRef, SortDirection, SortKey,
    },
    predicate::saved_predicate_rules,
    sort_binding::saved_sort_keys,
    OpenedWorkflow, WorkflowDraft,
};
use lensweft_editor::{Action, Binding, CatalogAction, Command, Id, Input, Node, Scalar, Variable};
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

fn join(node: &str, [left, right]: [&str; 2], keys: [(u64, &str); 2], to: [&str; 2]) -> Value {
    let pair = json!({"type":"Record","value":{
        "left":record(left, keys[0].0, keys[0].1),
        "right":record(right, keys[1].0, keys[1].1)}});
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

impl Session {
    fn issued(&self, table: &str) -> Vec<String> {
        let document = self.draft.editor().document();
        let schema = self
            .columns
            .describe_schema(document, &self.session, &id(table))
            .unwrap();
        schema.columns().iter().map(|c| c.saved_id()).collect()
    }

    /// The user gives a table exactly these columns. Each one is new.
    fn define_anew(&mut self, table: &str, names: &[&str]) {
        let document = self.draft.editor().document();
        let table = id(table);
        let schema = self
            .columns
            .describe_schema(document, &self.session, &table)
            .unwrap();
        let change = SchemaChange::Replace {
            expected: schema.revision().clone(),
            columns: names
                .iter()
                .map(|name| ColumnChange::New(spec(name)))
                .collect(),
        };
        self.columns
            .change_described_schema(document, &self.session, &table, change)
            .unwrap();
    }
}

fn either(yes: Value, no: Value) -> Value {
    json!({"kind":"if","id":"either","condition":literal("Boolean", json!(true)),
        "then":[yes],"else":[no]})
}

/// The user adds a step on Region, removes the column, types it again (or
/// presses Undo) and adds another step. The schema stays the same one, but its
/// revision and the identity of Region are new. There never were two columns
/// of that name at one time.
#[test]
fn a_column_removed_and_added_again_between_two_steps_is_still_one() {
    // First that the issuer really does so.
    let any = sort("one", "input", "sorted", &[(3, "Region")]);
    let mut now = recall(open(&["input", "sorted"], vec![any]));
    let tokens = |now: &Session| {
        let document = now.draft.editor().document();
        let table = now
            .columns
            .describe_schema(document, &now.session, &id("input"))
            .unwrap();
        [
            table.id().as_str().to_owned(),
            table.revision().as_str().to_owned(),
            table.columns()[0].saved_id(),
        ]
    };
    let first = tokens(&now);
    now.define_anew("input", &["Note"]);
    now.define_anew("input", &["Region"]);
    let second = tokens(&now);
    assert_eq!(first[0], second[0], "one schema");
    assert!(first[1] != second[1] && first[2] != second[2]);

    // Two steps that were saved before and after.
    let later = sort("two", "input", "last", &[(9, "Region")])
        .to_string()
        .replace("revision_session_7", "revision_session_7_later");
    let body = vec![
        sort("one", "input", "sorted", &[(3, "Region")]),
        serde_json::from_str(&later).unwrap(),
    ];
    let now = recall(open(&["input", "sorted", "last"], body));
    assert_eq!(
        (now.names("input").unwrap(), now.find(0), now.find(1)),
        (
            vec!["Region".into()],
            vec!["found Region".into()],
            vec!["found Region".into()]
        ),
        "one column at any time, so the name is clear"
    );
}

/// Both branches read tables whose columns the user has defined since, and
/// they differ. The reader keeps the name it was saved with, as documented.
#[test]
fn a_reader_of_two_defined_sources_can_still_be_edited() {
    let body = vec![
        either(
            filter("yes", "input", "kept", &[(3, "Region")]),
            filter("no", "ids", "kept", &[(4, "Zone")]),
        ),
        sort("two", "kept", "sorted", &[(8, "Item")]),
    ];
    let mut now = recall(open(&["input", "ids", "kept", "sorted"], body));
    assert_eq!(now.find(1), ["found Item"]);
    now.define_anew("input", &["Region", "Item"]);
    now.define_anew("ids", &["Zone", "Item"]);
    // What "Edit table step" does.
    let document = now.draft.editor().document();
    now.columns
        .add_recalled_columns(document, &now.session, Some(&id("two")));
    assert_eq!(now.find(1), ["found Item"], "{:?}", now.names("kept"));
}

/// A change of one table issues no new identities for another, also where a
/// table has several writers or a loop reads it before it is written again.
#[test]
fn an_unrelated_change_keeps_every_identity() {
    let body = vec![
        either(
            filter("yes", "input", "kept", &[(3, "Region")]),
            filter("no", "ids", "kept", &[(4, "Zone")]),
        ),
        sort("early", "kept", "sorted", &[(8, "Item")]),
        filter("again", "input", "kept", &[(3, "Region")]),
        group("sum", "sorted", "grouped", &[(12, "Item")]),
        sort("else", "iother", "last", &[(20, "Price")]),
    ];
    let tables = [
        "input", "ids", "kept", "sorted", "grouped", "iother", "last",
    ];
    let mut now = recall(open(&tables, body));
    let all = |now: &Session| ["input", "ids", "kept", "sorted", "grouped"].map(|t| now.issued(t));
    let before = all(&now);
    for names in [&["Price", "Note"][..], &["Price"], &["Other"]] {
        now.define_anew("iother", names);
        assert_eq!(all(&now), before, "{names:?}");
    }
}

/// After a recall every Input may lend its columns. A table that no step can
/// read, and a definition that has changed, still may not.
#[test]
fn a_recall_lends_no_unreadable_table_and_no_old_schema() {
    let body = vec![sort("one", "input", "sorted", &[(3, "Region")])];
    let mut now = recall(open(&["input", "ids", "sorted", "unwritten"], body));
    let document = now.draft.editor().document();
    let visit = now
        .columns
        .begin_sort_visit(document, &now.session)
        .unwrap();
    for table in ["ids", "unwritten", "nowhere"] {
        assert!(
            now.columns
                .sort_lease(document, &now.session, &visit, &id(table))
                .is_err(),
            "{table}"
        );
    }
    let table = id("input");
    let lease = now
        .columns
        .sort_lease(document, &now.session, &visit, &table)
        .unwrap();
    now.define_anew("input", &["Other"]);
    let document = now.draft.editor().document();
    assert!(now
        .columns
        .authenticated_schema(document, &now.session, &visit, &table, &lease)
        .is_err());
    let visit = now
        .columns
        .begin_sort_visit(document, &now.session)
        .unwrap();
    assert!(now
        .columns
        .authenticated_schema(document, &now.session, &visit, &table, &lease)
        .is_err());
}

/// `orders` is read from a file and joined with the prices. The sorted result
/// replaces it.
fn replaced_by_its_join() -> Session {
    let body = vec![
        json!({"kind":"action","id":"read","action":"csv.read","version":1,
            "inputs":{"path":literal("FilePath", json!("/data/orders.csv"))},
            "outputs":{"table":"orders"}}),
        join(
            "join",
            ["orders", "iprices"],
            [(4, "Item"), (9, "Code")],
            ["joined", "left"],
        ),
        sort("back", "joined", "orders", &[(20, "Price")]),
        filter("some", "iprices", "cheap", &[(10, "Price")]),
        sort("last", "orders", "sorted", &[(30, "Price")]),
    ];
    let tables = ["iprices", "orders", "joined", "left", "cheap", "sorted"];
    recall(open(&tables, body))
}

/// A table that is replaced by its own Join has the price once, not once for
/// each round of the derivation.
#[test]
fn a_table_replaced_by_its_own_join_does_not_grow() {
    let now = replaced_by_its_join();
    for table in ["orders", "joined"] {
        let names = now.names(table).expect("known columns");
        let prices = names.iter().filter(|name| *name == "Price").count();
        assert!(
            prices <= 2,
            "{table}: {} columns, {prices} Price",
            names.len()
        );
    }
}

/// Every saved choice of such a workflow is still found.
#[test]
fn a_table_replaced_by_its_own_join_can_still_be_edited() {
    let now = replaced_by_its_join();
    assert_eq!(
        [now.find(2), now.find(4)],
        [["found Price"], ["found Price"]]
    );
}

/// A change of a table that has nothing to do with it does not make it grow.
#[test]
fn an_unrelated_change_does_not_make_a_joined_table_grow() {
    let mut now = replaced_by_its_join();
    let count = |now: &Session| now.names("joined").map(|names| names.len());
    let before = count(&now);
    for names in [&["Zone"][..], &["Zone", "Note"], &["Note"]] {
        now.define_anew("cheap", names);
        assert_eq!(count(&now), before, "{names:?}");
    }
}

/// A step names two columns that were once called Price. The table has no
/// Price any more: the choice is missing, and does not fit more than one.
#[test]
fn a_name_that_no_column_has_is_missing_and_not_unclear() {
    let body = vec![sort(
        "one",
        "input",
        "sorted",
        &[(3, "Price"), (4, "Price"), (5, "Region")],
    )];
    let mut now = recall(open(&["input", "sorted"], body));
    now.define_anew("input", &["Region"]);
    assert_eq!(now.find(0), ["missing", "missing", "found Region"]);
}

/// A step names two columns that were both called Price, and the table has one
/// Price now. Which of the two it is, nobody can tell: neither key takes it.
#[test]
fn two_saved_columns_of_one_name_do_not_both_become_the_only_one_left() {
    let two = &[(3, "Price"), (4, "Price")];
    let mut now = recall(open(
        &["input", "sorted"],
        vec![sort("one", "input", "sorted", two)],
    ));
    now.define_anew("input", &["Price", "Region"]);
    assert_eq!(now.find(0), ["ambiguous", "ambiguous"]);
}

/// The user said what the file brings before a step put a Join back into the
/// table. Each of those columns and each of the prices is there once.
#[test]
fn a_defined_table_replaced_by_its_own_join_has_each_column_once() {
    let mut now = replaced_by_its_join();
    let own = now.names("orders").unwrap();
    for names in [
        &["Code", "Price"][..],
        &["Code", "Price", "Unit"],
        &["Code"],
    ] {
        now.define_anew("iprices", names);
        for table in ["orders", "joined"] {
            let mut found = now.names(table).unwrap();
            let all = found.len();
            found.sort();
            found.dedup();
            assert_eq!(found.len(), all, "{table}: {found:?}, at first {own:?}");
        }
    }
}

/// The saved bytes without the revision, which only ever goes up, and every
/// name that a reopened form would offer.
fn state(draft: &WorkflowDraft, tables: &[&str]) -> (Value, Vec<Option<Vec<String>>>) {
    let bytes = draft.to_bytes().unwrap();
    let mut wire: Value = serde_json::from_slice(&bytes).unwrap();
    wire["revision"] = json!(0);
    let OpenedWorkflow::Editable(again) = saved::decode_for_run(&bytes).unwrap() else {
        panic!("editable");
    };
    let mut again = Box::new(again);
    let session = Rc::new(());
    let names = match again.recall_saved_columns(&session) {
        Some(columns) => {
            let now = Session {
                draft: again,
                session,
                columns,
            };
            tables.iter().map(|table| now.names(table)).collect()
        }
        None => vec![None; tables.len()],
    };
    (wire, names)
}

fn delete(draft: &WorkflowDraft, node: &str) -> Command {
    Command::DeleteAction {
        workflow: id("recall"),
        revision: draft.editor().document().revision(),
        scope: vec![],
        node_id: id(node),
    }
}

fn text_split(node: &str, text: &str) -> Value {
    json!({"kind":"action","id":node,"action":"text.split","version":1,
        "inputs":{"text":literal("Text", json!(text)),"delimiter":literal("Text", json!(","))},
        "outputs":{"parts":"parts"}})
}

/// Undo and Redo of a table, loop, variable and binding edit give the same
/// file and the same names of columns again.
#[test]
fn redo_gives_the_same_file_and_the_same_column_names() {
    let tables = ["input", "iother", "kept", "sorted", "last"];
    let mut wire: Value = {
        let body = vec![
            filter("first", "input", "kept", &[(3, "Region")]),
            sort("second", "kept", "sorted", &[(4, "Item")]),
            sort("third", "iother", "last", &[(5, "Price")]),
            sort("fourth", "iother", "last", &[(6, "Unit")]),
        ];
        serde_json::from_slice(&open(&tables, body).to_bytes().unwrap()).unwrap()
    };
    let more = [
        json!({"id":"parts","name":"parts","type":"List","scope":"local"}),
        json!({"id":"part","name":"part","type":"Text","scope":"local"}),
    ];
    wire["variables"].as_array_mut().unwrap().extend(more);
    let each = json!({"kind":"for_each","id":"each","label":"Each","disabled":false,"items":"parts",
        "item":"part","body":[sort("inside", "input", "last", &[(7, "Zone")])]});
    wire["body"].as_array_mut().unwrap().extend([
        text_split("split", "a,b"),
        text_split("again", "c,d"),
        each,
    ]);
    let opened = saved::decode_for_run(&serde_json::to_vec(&wire).unwrap()).unwrap();
    let OpenedWorkflow::Editable(mut draft) = opened else {
        panic!("editable");
    };
    let other: CatalogAction = {
        let body = draft.editor().document().body();
        let Node::Action {
            action: Action::Catalog(node),
            ..
        } = &body[5]
        else {
            panic!("a split");
        };
        (**node).clone()
    };
    let edits: [&dyn Fn(&WorkflowDraft) -> Command; 6] = [
        &|d| delete(d, "second"),
        &|d| Command::SetBinding {
            workflow: id("recall"),
            revision: d.editor().document().revision(),
            node_id: id("split"),
            binding: Binding::Catalog(Box::new(other.clone())),
        },
        &|d| Command::AddVariable {
            workflow: id("recall"),
            revision: d.editor().document().revision(),
            variable: Variable {
                id: id("fresh"),
                name: "Fresh".into(),
                ..d.editor().document().variables()[2].clone()
            },
        },
        &|d| Command::RenameForEachItem {
            workflow: id("recall"),
            revision: d.editor().document().revision(),
            node_id: id("each"),
            name: "Piece".into(),
        },
        &|d| Command::DeleteForEach {
            workflow: id("recall"),
            revision: d.editor().document().revision(),
            scope: vec![],
            node_id: id("each"),
        },
        &|d| delete(d, "first"),
    ];
    let mut states = vec![state(&draft, &tables)];
    for edit in edits {
        let command = edit(&draft);
        draft.dispatch(command).unwrap();
        states.push(state(&draft, &tables));
    }
    assert!(states.windows(2).all(|two| two[0].0 != two[1].0));
    assert_ne!(states[0].1, states[6].1, "the names follow the edits");
    for _ in 0..2 {
        assert!(!draft.can_redo());
        for before in states.iter().rev().skip(1) {
            draft.dispatch(Command::Undo).unwrap();
            assert_eq!(&state(&draft, &tables), before);
        }
        for after in &states[1..] {
            draft.redo().unwrap();
            assert_eq!(&state(&draft, &tables), after);
        }
    }
}

/// Apply in "Edit table step" and "Define columns" while something can be
/// redone. The first ends the Redo. The second is no edit, and Redo then ends
/// its live columns.
#[test]
fn redo_never_goes_over_an_applied_table_step_or_old_columns() {
    let tables = ["input", "iother", "sorted", "last"];
    let body = vec![
        sort("one", "input", "sorted", &[(3, "Region"), (4, "Item")]),
        sort("two", "iother", "last", &[(5, "Price")]),
    ];
    let mut draft = open(&tables, body);
    let first = state(&draft, &tables);
    let command = delete(&draft, "two");
    draft.dispatch(command).unwrap();
    let deleted = state(&draft, &tables);
    draft.dispatch(Command::Undo).unwrap();
    assert!(draft.can_redo());

    let mut now = recall(draft);
    now.define_anew("iother", &["Price", "Unit"]);
    assert!(now.draft.can_redo(), "a definition is no edit");
    now.draft.redo().unwrap();
    assert_eq!(state(&now.draft, &tables), deleted);
    assert_eq!(now.names("iother"), None, "columns of the draft before");
    now.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(state(&now.draft, &tables), first);
    assert_eq!(now.names("iother"), None);
    assert!(now.draft.can_redo());

    let mut now = recall(now.draft);
    let own = now.issued("input");
    let captions = now.columns.column_captions();
    let (item, _) = captions
        .iter()
        .find(|(column, name)| name == "Item" && own.iter().any(|o| column.matches_column_id(o)))
        .unwrap();
    let keys = [SortKey {
        column: item.clone(),
        direction: SortDirection::Asc,
    }];
    let document = now.draft.editor().document();
    let target = SavedTableTarget {
        workflow: document.id().clone(),
        revision: document.revision(),
        node_id: id("one"),
    };
    let visit = now
        .columns
        .begin_sort_visit(document, &now.session)
        .unwrap();
    let lease = now
        .columns
        .sort_lease(document, &now.session, &visit, &id("input"))
        .unwrap();
    let stage = SortSavedStage {
        target: target.clone(),
        destination: &id("sorted"),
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
    let applied = state(&now.draft, &tables);
    assert_ne!(applied, first);
    assert!(!now.draft.can_redo(), "the old delete is over");
    assert!(now.draft.redo().is_err());
    assert_eq!(state(&now.draft, &tables), applied);
    now.draft.dispatch(Command::Undo).unwrap();
    assert_eq!(state(&now.draft, &tables), first);
    // Either there is no Redo of this Apply, or it is exact.
    if now.draft.can_redo() {
        now.draft.redo().unwrap();
        assert_eq!(state(&now.draft, &tables), applied);
    } else {
        assert!(now.draft.redo().is_err());
        assert_eq!(state(&now.draft, &tables), first);
    }
}
