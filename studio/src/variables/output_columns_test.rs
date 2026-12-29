use super::*;
use gpui::{TestAppContext, VisualTestContext, size};
use lensweft_editor::workflow::{WorkflowDraft, browser};
use lensweft_editor::{
    Action, Bindings, BrowserLocator, EditorSession, Input, Node, TargetRef, WorkflowDocument,
};
use std::{fs, path::Path};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn fixture() -> WorkflowDraft {
    let session = id("session");
    let extract = |step, target: &str, table| Node::Action {
        id: id(step),
        action: Action::catalog(
            browser::EXTRACT_TABLE_ID,
            1,
            Bindings {
                inputs: [
                    ("session".into(), Input::Variable(session.clone())),
                    (
                        "target".into(),
                        Input::TargetRef(
                            TargetRef::new(
                                "https://invoice.example.invalid".into(),
                                "invoice-tab".into(),
                                None,
                                BrowserLocator::TestId(target.into()),
                            )
                            .unwrap(),
                        ),
                    ),
                ]
                .into(),
                outputs: [("table".into(), id(table))].into(),
            },
        )
        .unwrap(),
    };
    let nodes = vec![
        Node::Action {
            id: id("launch"),
            action: Action::catalog(
                browser::LAUNCH_ID,
                1,
                Bindings {
                    inputs: [
                        ("profile".into(), Input::Text("synthetic".into())),
                        ("headless".into(), Input::Boolean(true)),
                    ]
                    .into(),
                    outputs: [("session".into(), session.clone())].into(),
                },
            )
            .unwrap(),
        },
        extract("extract", "invoice-lines", "invoice_rows"),
        extract("extract_local", "invoice-summary", "local_rows"),
        Node::Action {
            id: id("close"),
            action: Action::catalog(
                browser::CLOSE_ID,
                1,
                Bindings {
                    inputs: [("session".into(), Input::Variable(session.clone()))].into(),
                    outputs: Default::default(),
                },
            )
            .unwrap(),
        },
    ];
    let variables = [
        (
            "session",
            "Browser session",
            Scalar::BrowserSession,
            Scope::Local,
        ),
        (
            "invoice_rows",
            "Invoice rows",
            Scalar::DataTable,
            Scope::Output,
        ),
        (
            "sorted_rows",
            "Sorted rows",
            Scalar::DataTable,
            Scope::Output,
        ),
        (
            "local_rows",
            "Invoice summary",
            Scalar::DataTable,
            Scope::Local,
        ),
        (
            "input_rows",
            "Reference rows",
            Scalar::DataTable,
            Scope::Input,
        ),
        ("output_text", "Invoice status", Scalar::Text, Scope::Output),
    ]
    .map(|(key, name, ty, scope)| Variable {
        id: id(key),
        name: name.into(),
        ty,
        scope,
    });
    let document =
        WorkflowDocument::with_variables(id("invoice_workflow"), 0, nodes, variables.to_vec())
            .unwrap();
    WorkflowDraft::new("Invoice reconciliation", EditorSession::new(document))
}

fn mount(
    app: &mut TestAppContext,
    viewport: (f32, f32),
) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(viewport.0), px(viewport.1)));
    studio.update_in(cx, |s, w, _| {
        s.library_show_all = true;
        w.activate_window();
    });
    cx.run_until_parked();
    (studio, cx)
}

fn open(cx: &mut VisualTestContext, path: &Path) {
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![path.to_owned()]));
    cx.run_until_parked();
}

fn open_variables(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("view.variables");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(cx.debug_bounds("local-variables").is_some());
}

#[gpui::test]
fn output_columns_reproduce_missing_variables_route(app: &mut TestAppContext) {
    app.update(|cx| {
        super::super::bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    fs::write(&path, fixture().to_bytes().unwrap()).unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    open(cx, &path);
    open_variables(cx);

    studio.read_with(cx, |s, _| {
        assert!(s.begin_define_columns(&id("invoice_rows")).is_ok());
        assert!(s.begin_define_columns(&id("sorted_rows")).is_err());
    });
    assert!(cx.debug_bounds("define-columns-local_rows").is_some());
    assert!(cx.debug_bounds("define-columns-invoice_rows").is_none());
    cx.simulate_keystrokes("alt-i");
    cx.run_until_parked();
    assert!(cx.debug_bounds("define-columns-input_rows").is_some());
    assert!(cx.debug_bounds("define-columns-invoice_rows").is_none());
    cx.simulate_keystrokes("alt-o");
    cx.run_until_parked();
    assert!(cx.debug_bounds("variable-output").is_none());
    assert!(cx.debug_bounds("define-columns-invoice_rows").is_none());
}
