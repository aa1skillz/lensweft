//! Which columns count for a table when its step, the draft or the file
//! changes. The answer of a file is given to the real step that takes it, so
//! no scoped read is needed. `run_files_test.rs` reads real files.
use super::*;
use crate::model::Document;
use gpui::{Entity, TestAppContext, VisualTestContext};
use lensweft_editor::{
    Binding, Input,
    workflow::{OpenedWorkflow, column_identity::saved::decode_for_run},
};
use serde_json::{Value, json};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn read(step: &str, path: &str, table: &str) -> Value {
    json!({"id":step,"kind":"action","action":"csv.read","version":1,
        "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":path}}},
        "outputs":{"table":table}})
}

/// A Sort that was saved with the name of its column.
fn sort(table: &str, name: &str) -> Value {
    let text = |value: &str| json!({"type":"Text","value":value});
    let column = format!("column_session_7_0000000000000003:{name}");
    let column = json!({"type":"Record","value":{"table_id":text(table),
        "provider_id":text("session_7"),"schema_id":text("schema_session_7"),
        "schema_revision":text("revision_session_7"),"column_id":text(&column)}});
    let keys = json!([{"type":"Record","value":{"column":column,"direction":text("asc")}}]);
    json!({"id":"sort","kind":"action","action":"data.sort","version":1,
        "inputs":{"table":{"kind":"variable","id":table},
            "columns":{"kind":"literal","value":{"type":"List","value":keys}}},
        "outputs":{"table":"sorted"}})
}

fn mount<'a>(
    app: &'a mut TestAppContext,
    body: Value,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    app.update(|c| {
        crate::studio::bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    open(&studio, cx, body);
    (studio, cx)
}

fn open(studio: &Entity<Studio>, cx: &mut VisualTestContext, body: Value) {
    let table = |name: &str| json!({"id":name,"name":name,"type":"DataTable","scope":"local"});
    let wire = json!({
        "schema_version":1,"workflow_id":"given","name":"Given","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[table("raw"),table("other"),table("sorted")],"body":body
    });
    let bytes = serde_json::to_vec(&wire).unwrap();
    let OpenedWorkflow::Editable(draft) = decode_for_run(&bytes).unwrap() else {
        panic!("editable fixture");
    };
    let mut draft = Draft::new(draft);
    draft.selected = Some(id("read"));
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
    });
}

/// Change one input of the selected step, as its form does.
fn set(studio: &mut Studio, field: &str, value: Input) {
    let draft = studio.document.editable_mut().unwrap();
    let Some(Node::Action {
        action: Action::Catalog(node),
        ..
    }) = draft.selected_node()
    else {
        panic!("the read step is selected");
    };
    let mut bindings = node.bindings().clone();
    bindings.inputs.insert(field.into(), value);
    let Ok(Action::Catalog(node)) = Action::catalog("csv.read", 1, bindings) else {
        panic!("a valid read step");
    };
    let target = draft.binding_target().unwrap();
    assert!(matches!(
        draft.set_saved_step(&target, Binding::Catalog(node)),
        Ok(true)
    ));
}

fn undo(studio: &mut Studio) {
    let draft = studio.document.editable_mut().unwrap();
    assert!(draft.undo().is_ok());
}

/// The file that the step names now has been read.
fn answer(studio: &mut Studio, table: &str, names: &[&str], cx: &mut Context<Studio>) {
    let source = Source::of(studio.document.editable().unwrap(), &id(table));
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    studio.take_file_columns(id(table), source, names, cx);
}

fn given(studio: &Studio, table: &str) -> Vec<String> {
    let columns = studio.given_now(&id(table)).unwrap_or_default();
    columns.iter().map(|c| c.caption.clone()).collect()
}

/// What a new form of a step would offer.
fn live(studio: &mut Studio, table: &str) -> Vec<String> {
    studio.restore_columns();
    if !studio.columns_are_live() {
        return Vec::new();
    }
    let attached = studio.tabular_metadata.as_ref().unwrap();
    let document = studio.document.editable().unwrap().document();
    let schema =
        attached
            .attachment
            .describe_schema(document, &studio.document_session, &id(table));
    schema.map_or(Vec::new(), |schema| {
        let columns = schema.columns().iter();
        columns.map(|c| c.spec().caption.clone()).collect()
    })
}

fn reads(studio: &Studio) -> bool {
    studio.given_columns.reading.contains_key(&id("raw"))
}

/// Type these columns in "Define columns" and apply them.
fn define(studio: &Entity<Studio>, cx: &mut VisualTestContext, names: &[&str]) {
    studio.update_in(cx, |s, w, c| {
        let request = s.define_columns_of(&id("raw"), w, c);
        let revision = s.begin_define_columns(&id("raw")).unwrap().revision;
        let specs = names.iter().map(|name| ColumnSpec {
            caption: (*name).into(),
            kind: Scalar::Text,
            nullable: false,
            available: true,
        });
        let change = match revision {
            None => SchemaChange::Define(specs.collect()),
            Some(expected) => SchemaChange::Replace {
                expected,
                columns: specs.map(ColumnChange::New).collect(),
            },
        };
        s.apply_define_columns(&request, change, c).unwrap();
    });
}

#[gpui::test]
fn columns_belong_to_one_file_and_one_way_to_read_it(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([read("read", "/orders.csv", "raw")]));
    studio.update(cx, |s, c| {
        let before = s.document.editable().unwrap().workflow_bytes();
        answer(s, "raw", &["Order", "Amount"], c);
        assert_eq!(live(s, "raw"), ["Order", "Amount"]);
        assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        assert!(!s.only_recalled([&id("raw")]));

        // Another file: nothing is known before it is read.
        set(s, "path", Input::FilePath("/payments.csv".into()));
        assert_eq!(live(s, "raw"), Vec::<String>::new());
        answer(s, "raw", &["Paid"], c);
        assert_eq!(live(s, "raw"), ["Paid"]);
        undo(s);
        assert_eq!(live(s, "raw"), ["Order", "Amount"]);

        // Another separator gives other columns.
        set(s, "delimiter", Input::Text(";".into()));
        assert_eq!(live(s, "raw"), Vec::<String>::new());
        undo(s);
        assert_eq!(live(s, "raw"), ["Order", "Amount"]);

        // The same file can no longer be read, or its header is of no use.
        for names in [&[][..], &[""], &["line\nbreak"]] {
            answer(s, "raw", &["Order"], c);
            answer(s, "raw", names, c);
            assert_eq!(given(s, "raw"), Vec::<String>::new());
            assert_eq!(live(s, "raw"), Vec::<String>::new());
        }
    });
}

#[gpui::test]
fn only_a_file_that_the_user_chose_is_read(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([read("read", "/orders.csv", "raw")]));
    studio.update(cx, |s, c| {
        // The path came with the workflow, or was typed.
        s.learn_file_columns(&id("read"), None, c);
        assert!(!reads(s));
        s.learn_file_columns(&id("read"), Some("/another.csv".into()), c);
        assert!(!reads(s), "the step does not name the chosen file");
        s.learn_file_columns(&id("read"), Some("/orders.csv".into()), c);
        assert!(reads(s));
        answer(s, "raw", &["Order"], c);
        s.given_columns.reading.clear();
        s.learn_file_columns(&id("read"), None, c);
        assert!(!reads(s), "its columns are known");
        // The file was chosen, and has to be read in another way now.
        set(s, "delimiter", Input::Text(";".into()));
        s.learn_file_columns(&id("read"), None, c);
        assert!(reads(s));
    });
    let stopped = studio.read_with(cx, |s, _| {
        s.given_columns.reading[&id("raw")].stop.control()
    });
    open(&studio, cx, json!([read("read", "/orders.csv", "raw")]));
    assert!(stopped.check().is_err(), "another workflow stops the read");
    studio.update(cx, |s, c| {
        s.learn_file_columns(&id("read"), None, c);
        assert!(!reads(s) && given(s, "raw").is_empty());
    });
}

#[gpui::test]
fn columns_of_the_user_stay_and_a_file_never_replaces_them(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([read("read", "/orders.csv", "raw")]));
    studio.update(cx, |s, c| answer(s, "raw", &["Order"], c));
    define(&studio, cx, &["Order", "Total"]);
    studio.update_in(cx, |s, w, c| {
        s.learn_file_columns(&id("read"), Some("/orders.csv".into()), c);
        assert!(!reads(s));
        answer(s, "raw", &["Late"], c);
        assert_eq!(given(s, "raw"), ["Order", "Total"]);
        s.close_variables(w, c);
        // An edit elsewhere, and a look at another file and back.
        set(s, "path", Input::FilePath("/payments.csv".into()));
        s.learn_file_columns(&id("read"), Some("/payments.csv".into()), c);
        assert!(reads(s));
        undo(s);
        assert_eq!(live(s, "raw"), ["Order", "Total"]);
    });
}

#[gpui::test]
fn undo_in_define_columns_goes_back_to_the_file(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, json!([read("read", "/orders.csv", "raw")]));
    studio.update(cx, |s, c| answer(s, "raw", &["Order"], c));
    define(&studio, cx, &["Order", "Total"]);
    studio.update_in(cx, |s, w, c| {
        let request = s.define_columns_of(&id("raw"), w, c);
        assert!(s.begin_define_columns(&id("raw")).unwrap().can_undo);
        s.undo_define_columns(&request, c).unwrap();
        assert_eq!(given(s, "raw"), ["Order"]);
        s.learn_file_columns(&id("read"), Some("/orders.csv".into()), c);
        assert!(reads(s), "nobody has typed columns any more");
    });
}

/// The answer of a file waits while a form uses the live columns. Then it
/// changes its own table only.
#[gpui::test]
fn a_late_answer_waits_and_leaves_the_other_tables_alone(app: &mut TestAppContext) {
    let body = json!([
        read("read", "/orders.csv", "raw"),
        read("second", "/other.csv", "other"),
        sort("other", "Region"),
    ]);
    let (studio, cx) = mount(app, body);
    studio.update_in(cx, |s, w, c| {
        s.recall_columns(&id("other"), None);
        s.looked = None; // An edit has used them.
        assert_eq!(live(s, "other"), ["Region"]);
        let lease = s.tabular_metadata.as_ref().unwrap().lease.clone();
        s.open_variables(w, c);
        answer(s, "raw", &["Order"], c);
        let now = &s.tabular_metadata.as_ref().unwrap().lease;
        assert!(Rc::ptr_eq(&lease, now), "the open form keeps its columns");
        s.close_variables(w, c);
        assert_eq!(live(s, "raw"), ["Order"]);
        assert_eq!(live(s, "other"), ["Region"]);
        assert_eq!(live(s, "sorted"), ["Region"]);
        assert!(s.only_recalled([&id("other")]) && !s.only_recalled([&id("raw")]));
    });
}
