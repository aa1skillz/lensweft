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

fn mount(app: &mut TestAppContext, body: Value) -> (Entity<Studio>, &mut VisualTestContext) {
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
        action: action @ Action::Catalog(node),
        ..
    }) = draft.selected_node()
    else {
        panic!("expected a selected catalog action");
    };
    let mut bindings = node.bindings().clone();
    bindings.inputs.insert(field.into(), value);
    let Ok(Action::Catalog(node)) = Action::catalog(action.id(), action.version(), bindings) else {
        panic!("expected valid saved bindings");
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
    studio.take_file_columns(id(table), source, Ok(names), cx);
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
fn column_name_issue_points_to_the_header_of_the_chosen_range(app: &mut TestAppContext) {
    let mut node = read("read", "/sales.xlsx", "raw");
    node["action"] = json!("excel.read_file");
    for (key, value) in [("sheet", "Data"), ("range", "B5:C6")] {
        node["inputs"][key] = json!({"kind":"literal","value":{"type":"Text","value":value}});
    }
    let (studio, cx) = mount(app, json!([node]));
    studio.update(cx, |s, c| {
        let issue = |s: &Studio, locale| {
            s.file_columns_issue(s.document.editable().unwrap(), &id("raw"), locale)
                .unwrap()
        };
        answer(s, "raw", &["Order", &"W".repeat(513)], c);
        assert!(issue(s, Locale::En).contains("header row (row 5)"));
        assert!(issue(s, Locale::Vi).contains("dòng tiêu đề (dòng 5)"));
        answer(s, "raw", &["Order", "line\nbreak"], c);
        assert!(issue(s, Locale::En).contains("header row (row 5)"));
        assert!(issue(s, Locale::Vi).contains("dòng tiêu đề (dòng 5)"));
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

const INVOICE_URL: &str = "https://invoices.example.invalid/invoices";
const PAYMENTS_URL: &str = "https://invoices.example.invalid/payments";

fn web_tables(extract_id: &str) -> Draft {
    use lensweft_editor::workflow::{WorkflowDraft, browser};
    use lensweft_editor::{Bindings, BrowserLocator, EditorSession, Scope, TargetRef, Variable};

    let step = |key, action, bindings| Node::Action {
        id: id(key),
        action: Action::catalog(action, 1, bindings).unwrap(),
    };
    let launch = |key, session| {
        step(
            key,
            browser::LAUNCH_ID,
            Bindings {
                inputs: [
                    ("profile".into(), Input::Text("Synthetic".into())),
                    ("headless".into(), Input::Boolean(true)),
                ]
                .into(),
                outputs: [("session".into(), id(session))].into(),
            },
        )
    };
    let navigate = |key, session, url: &str| {
        step(
            key,
            browser::NAVIGATE_ID,
            Bindings {
                inputs: [
                    ("session".into(), Input::Variable(id(session))),
                    ("url".into(), Input::Text(url.into())),
                ]
                .into(),
                outputs: Default::default(),
            },
        )
    };
    let extract = |key, session, tab: &str, target: &str, table| {
        let target = TargetRef::new(
            "https://invoices.example.invalid".into(),
            tab.into(),
            None,
            BrowserLocator::TestId(target.into()),
        )
        .unwrap();
        step(
            key,
            browser::EXTRACT_TABLE_ID,
            Bindings {
                inputs: [
                    ("session".into(), Input::Variable(id(session))),
                    ("target".into(), Input::TargetRef(target)),
                ]
                .into(),
                outputs: [("table".into(), id(table))].into(),
            },
        )
    };
    let body = vec![
        launch("launch", "session"),
        navigate(
            "earlier",
            "session",
            "https://invoices.example.invalid/home",
        ),
        navigate("navigate", "session", INVOICE_URL),
        launch("other_launch", "other_session"),
        navigate("other_navigation", "other_session", INVOICE_URL),
        extract(extract_id, "session", "invoice_tab", "invoice-lines", "raw"),
        navigate(
            "later",
            "session",
            "https://invoices.example.invalid/archive",
        ),
        extract(
            "sibling",
            "other_session",
            "summary_tab",
            "invoice-summary",
            "other",
        ),
    ];
    let variables = [
        (
            "session",
            "Invoice browser",
            Scalar::BrowserSession,
            Scope::Local,
        ),
        (
            "other_session",
            "Summary browser",
            Scalar::BrowserSession,
            Scope::Local,
        ),
        ("raw", "Invoice rows", Scalar::DataTable, Scope::Output),
        ("other", "Invoice summary", Scalar::DataTable, Scope::Output),
        ("sorted", "Sorted rows", Scalar::DataTable, Scope::Output),
    ]
    .map(|(key, name, ty, scope)| Variable {
        id: id(key),
        name: name.into(),
        ty,
        scope,
    });
    let doc = lensweft_editor::WorkflowDocument::with_variables(
        id("invoices"),
        1,
        body,
        variables.into(),
    )
    .unwrap();
    let mut draft = Draft::new(WorkflowDraft::new("Invoices", EditorSession::new(doc)));
    draft.selected = Some(id(extract_id));
    draft
}

#[test]
fn output_columns_source_distinguishes_replacement_extracts() {
    let before = web_tables("extract");
    let replacement = web_tables("replacement");
    let raw = id("raw");
    let other = id("other");
    assert!(Source::of(&before, &raw) != Source::of(&replacement, &raw));
    assert!(Source::of(&before, &other) == Source::of(&replacement, &other));
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn search(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &str, query: &str) {
    studio.update_in(cx, |s, w, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.select_steps(&id(step), false, false);
        let slot = draft.target_after_selection();
        s.open_picker(slot, None, true, w, c);
    });
    cx.run_until_parked();
    cx.simulate_input(query);
    cx.run_until_parked();
}

fn define_invoice_outputs(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("view.variables");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-o");
    cx.run_until_parked();
    assert!(cx.debug_bounds("local-variables").is_some());
    for (selector, name) in [
        ("define-columns-raw", "Invoice number"),
        ("define-columns-other", "Total"),
    ] {
        click(cx, selector);
        click(cx, "schema-add");
        cx.simulate_input(name);
        click(cx, "schema-apply");
    }
    click(cx, "cancel-variable");
}

#[gpui::test]
fn output_columns_follow_the_extracts_preceding_navigation(app: &mut TestAppContext) {
    use crate::studio::table_form::presses;
    use gpui::{px, size};

    app.update(|c| {
        crate::studio::bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (width, height) in [(1440., 900.), (1366., 768.), (1280., 720.)] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(width), px(height)));
        let (before, extract) = studio.update_in(cx, |s, w, c| {
            let draft = web_tables("extract");
            let before = draft.workflow_bytes();
            let extract = draft.node(&id("extract")).unwrap().clone();
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            w.activate_window();
            (before, extract)
        });
        define_invoice_outputs(cx);
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });

        let assert_sort_columns = |cx: &mut VisualTestContext, name| {
            search(&studio, cx, "extract", "data.sort");
            click(cx, "picker-sort-authorized");
            assert_eq!(presses::all_columns(&studio, cx), [name]);
            click(cx, "cancel-insert");
        };
        assert_sort_columns(cx, "Invoice number");

        let edit_url = |cx: &mut VisualTestContext, step| {
            studio.update(cx, |s, c| {
                s.document
                    .editable_mut()
                    .unwrap()
                    .select_steps(&id(step), false, false);
                set(s, "url", Input::Text(PAYMENTS_URL.into()));
                assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 1);
                c.notify();
            });
        };
        for step in ["other_navigation", "later", "earlier"] {
            edit_url(cx, step);
            assert_sort_columns(cx, "Invoice number");
            studio.update(cx, |s, c| {
                undo(s);
                c.notify();
            });
        }

        studio.update_in(cx, |s, w, c| {
            s.document
                .editable_mut()
                .unwrap()
                .select_steps(&id("navigate"), false, false);
            s.close_results(w, c);
            c.notify();
        });
        cx.run_until_parked();
        // The guide that repairs a step opens one field at a time.
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        studio.update(cx, |_, c| c.notify());
        cx.run_until_parked();
        click(cx, "file-edit-1");
        assert!(cx.debug_bounds("field-inline-1").is_some());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(PAYMENTS_URL);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let changed = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.no_open_form());
            assert_eq!(draft.node(&id("extract")), Some(&extract));
            let Some(Node::Action {
                action: Action::Catalog(navigate),
                ..
            }) = draft.node(&id("navigate"))
            else {
                panic!("expected the saved Navigate step");
            };
            assert_eq!(
                navigate.bindings().inputs["url"],
                Input::Text(PAYMENTS_URL.into())
            );
            assert_eq!(draft.editor().undo_depth(), 1);
            assert_eq!(given(s, "other"), ["Total"]);
            draft.workflow_bytes()
        });

        search(&studio, cx, "extract", "data.sort");
        assert!(
            cx.debug_bounds("picker-sort-authorized").is_none(),
            "Sort offered the invoice columns after changing the preceding page"
        );
        click(cx, "picker-define-columns");
        click(cx, "schema-add");
        cx.simulate_input("Payment number");
        click(cx, "schema-apply");
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), changed);
        });
        click(cx, "picker-sort-authorized");
        assert_eq!(presses::all_columns(&studio, cx), ["Payment number"]);
        click(cx, "cancel-insert");

        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert_eq!(s.document.editable().unwrap().editor().undo_depth(), 0);
        });
        assert_sort_columns(cx, "Invoice number");
    }
}

#[gpui::test]
fn output_columns_follow_the_saved_extract_target(app: &mut TestAppContext) {
    use crate::studio::table_form::presses;
    use gpui::{px, size};

    app.update(|c| {
        crate::studio::bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (width, height) in [(1440., 900.), (1280., 720.)] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(width), px(height)));
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(web_tables("extract"))),
                "",
                w,
                c,
            );
            w.activate_window();
        });
        define_invoice_outputs(cx);

        search(&studio, cx, "extract", "data.sort");
        click(cx, "picker-sort-authorized");
        assert_eq!(presses::all_columns(&studio, cx), ["Invoice number"]);
        click(cx, "cancel-insert");

        studio.update_in(cx, |s, w, c| s.close_results(w, c));
        cx.run_until_parked();
        // The guide that repairs a step opens one field at a time.
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        studio.update(cx, |_, c| c.notify());
        cx.run_until_parked();
        click(cx, "file-edit-1");
        click(cx, "browser-target-test-id");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("payment-lines");
        cx.run_until_parked();
        click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form());
            let draft = s.document.editable().unwrap();
            let Some(Node::Action {
                action: Action::Catalog(extract),
                ..
            }) = draft.node(&id("extract"))
            else {
                panic!("expected the original Extract web table step");
            };
            assert_eq!(extract.bindings().outputs["table"], id("raw"));
            let Input::TargetRef(target) = &extract.bindings().inputs["target"] else {
                panic!("expected a saved target");
            };
            assert_eq!(
                target.locator,
                lensweft_editor::BrowserLocator::TestId("payment-lines".into())
            );
            assert_eq!(draft.editor().undo_depth(), 1);
        });

        search(&studio, cx, "extract", "data.sort");
        studio.read_with(cx, |s, c| {
            let picker = s.picker.as_ref().expect("Add Action search stays open");
            assert!(picker.searching());
            assert_eq!(picker.value(c), "data.sort");
        });
        assert!(
            cx.debug_bounds("picker-sort-authorized").is_none(),
            "Add Sort must not offer the columns defined for the old target"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| assert!(s.no_open_form()));

        search(&studio, cx, "sibling", "data.filter");
        click(cx, "picker-filter-authorized");
        assert_eq!(presses::all_columns(&studio, cx), ["Total"]);
        studio.read_with(cx, |s, _| {
            let tables = s.readable_tables(s.picker.as_ref().unwrap());
            assert_eq!(
                tables.into_iter().map(|(id, _)| id).collect::<Vec<_>>(),
                [id("other")]
            );
        });
        click(cx, "cancel-insert");

        studio.update(cx, |s, c| {
            undo(s);
            c.notify();
        });
        search(&studio, cx, "extract", "data.sort");
        click(cx, "picker-sort-authorized");
        assert_eq!(presses::all_columns(&studio, cx), ["Invoice number"]);
        click(cx, "cancel-insert");
    }
}
