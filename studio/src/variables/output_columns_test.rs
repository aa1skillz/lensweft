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
    fixture_with_output(Scope::Local, "Invoice rows")
}

fn fixture_with_output(summary_scope: Scope, invoice_name: &str) -> WorkflowDraft {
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
            invoice_name,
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
            summary_scope,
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
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    (studio, cx)
}

fn open(cx: &mut VisualTestContext, path: &Path) {
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![path.to_owned()]));
    cx.run_until_parked();
}

fn show_output(cx: &mut VisualTestContext) {
    if cx.debug_bounds("lower-data").is_none() {
        click(cx, "toggle-properties");
    }
    if cx.debug_bounds("data-page").is_none() {
        click(cx, "lower-data");
    }
    click(cx, "data-item-invoice_rows");
}

fn manage_data(cx: &mut VisualTestContext) {
    click(cx, "data-manage");
    assert!(cx.debug_bounds("local-variables").is_some());
}

fn search(cx: &mut VisualTestContext, query: &str) {
    keys(cx, "ctrl-a");
    cx.simulate_input(query);
    cx.run_until_parked();
}

fn says(cx: &mut VisualTestContext, words: &str) -> bool {
    cx.update(|w, _| w.debug_a11y_tree_json().unwrap().contains(words))
}

fn keys(cx: &mut VisualTestContext, keystrokes: &str) {
    cx.simulate_keystrokes(keystrokes);
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

fn state(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<u8>, usize) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (draft.workflow_bytes(), draft.editor().undo_depth())
    })
}

fn bind_keys(app: &mut TestAppContext) {
    app.update(|cx| {
        super::super::bind_keys(cx);
        crate::input::bind_keys(cx);
    });
}

fn assert_sort(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    use lensweft_editor::workflow::typed_table::{TypedTableConfig, saved_typed_table};

    studio.read_with(cx, |s, _| {
        let body = s.document.editable().unwrap().document().body();
        assert_eq!(body[1].id(), &id("extract"));
        let Node::Action { action, .. } = &body[2] else {
            panic!("expected a Sort after Extract Table");
        };
        assert_eq!(action.id(), "data.sort");
        let Action::Catalog(sort) = action else {
            panic!("expected a Catalog Sort")
        };
        assert_eq!(
            sort.bindings().inputs.get("table"),
            Some(&Input::Variable(id("invoice_rows")))
        );
        assert_eq!(
            sort.bindings().outputs.get("table"),
            Some(&id("sorted_rows"))
        );
        let Some(TypedTableConfig::Sort(keys)) = saved_typed_table(sort) else {
            panic!("expected typed Sort keys");
        };
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].column.saved_name(), Some("Invoice number"));
    });
}

#[gpui::test]
fn output_columns_author_sort_and_reopen_at_1440(app: &mut TestAppContext) {
    use super::super::table_form::presses;

    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    let saved = dir.path().join("invoice-sorted.lwflow");
    fs::write(&path, fixture().to_bytes().unwrap()).unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    open(cx, &path);
    let before = state(&studio, cx);
    show_output(cx);
    assert!(says(cx, "Manage data → Output tables → Define columns"));
    assert!(!says(cx, "Run the workflow to see its columns and rows."));
    assert!(cx.debug_bounds("data-output-columns-route").is_some());
    click(cx, "data-item-sorted_rows");
    assert!(cx.debug_bounds("data-output-columns-route").is_none());
    click(cx, "data-item-invoice_rows");

    click(cx, "designer-canvas-steps");
    click(cx, "steps-row-insert/extract");
    assert!(cx.debug_bounds("insert-picker").is_some());
    search(cx, "Sort rows");
    assert!(cx.debug_bounds("picker-columns-needed").is_some());
    assert!(cx.debug_bounds("picker-sort-authorized").is_none());
    assert!(says(cx, "No columns defined for “Invoice rows”"));
    keys(cx, "escape");
    show_output(cx);
    manage_data(cx);

    assert!(cx.debug_bounds("define-columns-local_rows").is_some());
    keys(cx, "alt-t home space alt-l");
    cx.simulate_input("Staged declaration");
    studio.read_with(cx, |s, c| {
        assert_eq!(
            s.variables.as_ref().unwrap().name.read(c).value(),
            "Staged declaration"
        );
    });
    keys(cx, "alt-i");
    assert!(cx.debug_bounds("define-columns-input_rows").is_some());
    keys(cx, "alt-o");
    assert!(cx.debug_bounds("define-columns-invoice_rows").is_some());
    assert!(cx.debug_bounds("define-columns-sorted_rows").is_none());
    assert!(cx.debug_bounds("variable-lens-2").is_none());
    assert!(cx.debug_bounds("variable-type-0").is_none());
    assert!(cx.debug_bounds("add-variable").is_none());

    keys(cx, "down enter");
    assert!(cx.debug_bounds("define-columns-dialog").is_none());
    keys(cx, "home");

    keys(cx, "tab");
    cx.update(|w, c| {
        let form = studio.read(c).variables.as_ref().unwrap();
        assert!(form.schema_trigger.is_focused(w));
    });
    keys(cx, "enter");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    keys(cx, "enter");
    cx.simulate_input("Discarded");
    keys(cx, "escape");
    cx.update(|w, c| {
        let form = studio.read(c).variables.as_ref().unwrap();
        assert!(form.schema_trigger.is_focused(w));
    });
    studio.read_with(cx, |s, _| {
        assert!(
            s.begin_define_columns(&id("invoice_rows"))
                .unwrap()
                .columns
                .is_empty()
        );
    });

    keys(cx, "space");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    keys(cx, "enter");
    cx.simulate_input("Invoice number");
    keys(cx, "shift-tab shift-tab enter");
    assert!(cx.debug_bounds("define-columns-dialog").is_none());
    studio.read_with(cx, |s, _| {
        let schema = s.begin_define_columns(&id("invoice_rows")).unwrap();
        assert_eq!(schema.columns.len(), 1);
        assert_eq!(schema.columns[0].1.caption, "Invoice number");
        for sibling in ["local_rows", "input_rows"] {
            assert!(
                s.begin_define_columns(&id(sibling))
                    .unwrap()
                    .columns
                    .is_empty()
            );
        }
    });
    keys(cx, "alt-l");
    cx.update(|w, c| {
        let form = studio.read(c).variables.as_ref().unwrap();
        assert_eq!(form.ty, Scalar::Boolean);
        assert_eq!(form.name.read(c).value(), "Staged declaration");
        assert!(form.name.focus_handle(c).is_focused(w));
    });
    assert!(cx.debug_bounds("define-columns-local_rows").is_some());
    keys(cx, "alt-i");
    assert!(cx.debug_bounds("define-columns-input_rows").is_some());
    keys(cx, "escape");
    assert_eq!(state(&studio, cx), before);

    click(cx, "designer-canvas-steps");
    click(cx, "steps-row-insert/extract");
    search(cx, "Sort rows");
    assert!(cx.debug_bounds("picker-columns-needed").is_none());
    click(cx, "picker-sort-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
    studio.read_with(cx, |s, _| {
        let offered = s.readable_tables(s.picker.as_ref().unwrap());
        assert_eq!(
            offered
                .iter()
                .map(|(table, _)| table.clone())
                .collect::<Vec<_>>(),
            [id("invoice_rows")]
        );
    });
    assert_eq!(presses::all_columns(&studio, cx), ["Invoice number"]);
    for selector in ["sort-0-column", "table-form-result-variable"] {
        presses::press(cx, selector);
        keys(cx, "home enter");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
    }
    assert_eq!(state(&studio, cx), before);
    assert_eq!(presses::apply(&studio, cx), None);
    let authored = state(&studio, cx);
    assert_eq!(authored.1, before.1 + 1);
    assert_sort(&studio, cx);

    keys(cx, "ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    cx.run_until_parked();
    assert_eq!(fs::read(&saved).unwrap(), authored.0);
    assert!(cx.simulate_close());

    let (reopened, cx) = mount(app, (1440., 900.));
    open(cx, &saved);
    assert_eq!(state(&reopened, cx), (authored.0, 0));
    assert_sort(&reopened, cx);
    reopened.read_with(cx, |s, _| assert!(s.tabular_metadata.is_none()));
    show_output(cx);
    manage_data(cx);
    click(cx, "variable-output");
    assert!(cx.debug_bounds("define-columns-sorted_rows").is_none());
    click(cx, "define-columns-invoice_rows");
    assert!(cx.debug_bounds("schema-column-0").is_some());
    reopened.read_with(cx, |s, _| {
        let schema = s.begin_define_columns(&id("invoice_rows")).unwrap();
        assert_eq!(schema.columns.len(), 1);
        assert_eq!(schema.columns[0].1.caption, "Invoice number");
    });
    click(cx, "schema-cancel");
    assert_sort(&reopened, cx);
}

#[gpui::test]
fn output_columns_cancel_and_refuse_stale_same_wire_at_1280(app: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    fs::write(&path, fixture().to_bytes().unwrap()).unwrap();
    let (studio, cx) = mount(app, (1280., 720.));
    studio.update(cx, |s, c| {
        s.locale = crate::catalog::Locale::Vi;
        s.apply_theme(true, c);
    });
    open(cx, &path);
    let before = state(&studio, cx);
    click(cx, "designer-canvas-steps");
    click(cx, "steps-row-insert/launch");
    search(cx, "Sắp xếp hàng");
    assert!(cx.debug_bounds("picker-columns-needed").is_none());
    keys(cx, "escape");
    click(cx, "steps-row-insert/extract");
    for (query, offer) in [
        ("Sắp xếp hàng", "picker-sort-authorized"),
        ("Lọc hàng", "picker-filter-authorized"),
        ("Nhóm hàng", "picker-group-authorized"),
        ("Ánh xạ cột", "picker-map-columns-authorized"),
        ("Nối bảng", "picker-join-authorized"),
        ("Kiểm tra hàng", "picker-validate-authorized"),
    ] {
        search(cx, query);
        assert!(
            cx.debug_bounds("picker-columns-needed").is_some(),
            "{query}"
        );
        assert!(cx.debug_bounds(offer).is_none(), "{query}");
        assert!(
            cx.debug_bounds("picker-define-columns").is_some(),
            "{query}"
        );
        assert!(says(cx, "Chưa định nghĩa cột cho “Invoice rows”"));
        keys(cx, "down enter");
        assert!(
            cx.debug_bounds("define-columns-dialog").is_some(),
            "{query}"
        );
        keys(cx, "escape");
        studio.read_with(cx, |s, c| {
            assert_eq!(s.picker.as_ref().unwrap().value(c), query);
            assert!(s.tabular_metadata.is_none());
        });
    }
    keys(cx, "escape");
    show_output(cx);
    assert!(says(cx, "Quản lý dữ liệu → Bảng đầu ra → Định nghĩa cột"));
    manage_data(cx);
    click(cx, "variable-output");
    // A previous Add invocation cannot declare anything from Output tables.
    studio.update_in(cx, |s, w, c| s.add_variable(w, c));
    assert_eq!(state(&studio, cx), before);
    cx.simulate_resize(size(px(420.), px(570.)));
    cx.run_until_parked();
    let dialog = cx.debug_bounds("local-variables").unwrap();
    for control in [
        "variable-output",
        "define-columns-invoice_rows",
        "cancel-variable",
    ] {
        let bounds = cx.debug_bounds(control).unwrap();
        assert!(
            dialog.contains(&bounds.origin) && dialog.contains(&bounds.center()),
            "{control}"
        );
        assert!(
            bounds.right() <= dialog.right() && bounds.bottom() <= dialog.bottom(),
            "{control}"
        );
    }
    cx.simulate_resize(size(px(1280.), px(720.)));
    cx.run_until_parked();
    let trigger = studio.read_with(cx, |s, _| {
        s.variables.as_ref().unwrap().schema_trigger.clone()
    });
    click(cx, "define-columns-invoice_rows");
    click(cx, "schema-add");
    cx.simulate_input("Discarded");
    click(cx, "schema-cancel");
    assert_eq!(state(&studio, cx), before);

    click(cx, "define-columns-invoice_rows");
    click(cx, "schema-add");
    cx.simulate_input("Stale column");
    let OpenedWorkflow::Editable(same_wire) = decode(&before.0).unwrap() else {
        panic!("editable invoice fixture");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            crate::model::Document::Editable(Box::new(crate::model::Draft::new(same_wire))),
            "Same workflow in a new session",
            w,
            c,
        );
    });
    cx.run_until_parked();
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    studio.read_with(cx, |s, _| assert!(s.tabular_metadata.is_none()));
    click(cx, "schema-cancel");
    assert!(cx.debug_bounds("define-columns-invoice_rows").is_none());
    studio.update_in(cx, |s, w, c| {
        assert!(s.variables.as_ref().unwrap().list.is_focused(w));
        s.open_schema_columns(0, &id("invoice_rows"), &trigger, w, c);
    });
    assert!(cx.debug_bounds("define-columns-dialog").is_none());
    assert_eq!(state(&studio, cx), before);
}

fn sort_search(cx: &mut VisualTestContext, query: &str) {
    click(cx, "designer-canvas-steps");
    click(cx, "steps-row-insert/extract");
    search(cx, query);
}

#[gpui::test]
fn output_columns_direct_keeps_sort_and_repair_for_different_tables(app: &mut TestAppContext) {
    use super::super::table_form::presses;

    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    fs::write(&path, fixture().to_bytes().unwrap()).unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    open(cx, &path);
    let before = state(&studio, cx);
    show_output(cx);
    manage_data(cx);
    keys(cx, "alt-i");
    click(cx, "define-columns-input_rows");
    click(cx, "schema-add");
    cx.simulate_input("Reference number");
    click(cx, "schema-apply");
    keys(cx, "escape");

    sort_search(cx, "Sort rows");
    assert!(cx.debug_bounds("picker-sort-authorized").is_some());
    assert!(says(cx, "No columns defined for “Invoice rows”"));
    click(cx, "picker-define-columns");
    assert!(says(cx, "Invoice rows"));
    click(cx, "schema-add");
    cx.simulate_input("Discarded");
    click(cx, "schema-cancel");
    assert!(cx.debug_bounds("picker-sort-authorized").is_some());
    click(cx, "picker-define-columns");
    click(cx, "schema-add");
    cx.simulate_input("Invoice number");
    click(cx, "schema-nullable");
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("picker-sort-authorized").is_some());
    assert!(says(cx, "Table to read: Reference rows"));
    assert!(says(cx, "Sort rows needs a Text or Integer column"));
    click(cx, "picker-define-columns");
    click(cx, "schema-nullable");
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("picker-define-columns").is_none());
    assert!(says(cx, "Table to read: Invoice rows"));
    click(cx, "picker-table-choice");
    assert!(says(cx, "Table to read: Reference rows"));
    click(cx, "picker-table-choice");
    click(cx, "picker-sort-authorized");
    assert_eq!(presses::all_columns(&studio, cx), ["Invoice number"]);
    assert_eq!(state(&studio, cx), before);
}

#[gpui::test]
fn output_columns_direct_retries_a_schema_with_no_sort_key(app: &mut TestAppContext) {
    use super::super::table_form::presses;

    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    fs::write(&path, fixture().to_bytes().unwrap()).unwrap();
    let (studio, cx) = mount(app, (1280., 720.));
    open(cx, &path);
    let before = state(&studio, cx);
    sort_search(cx, "Sort rows");
    let (slot, search_focus, first_offer) = studio.read_with(cx, |s, c| {
        let picker = s.picker.as_ref().unwrap();
        (
            picker.target.slot.clone(),
            picker.phase.focus_handle(c),
            picker.columns_offer_epoch.borrow().clone().unwrap(),
        )
    });
    keys(cx, "down enter");
    for (name, setting) in [
        ("Invoice number", "schema-nullable"),
        ("Invoice date", "schema-type-2"),
        ("Paid", "schema-type-1"),
    ] {
        click(cx, "schema-add");
        cx.simulate_input(name);
        click(cx, setting);
    }
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("picker-sort-authorized").is_none());
    assert!(says(cx, "Sort rows needs a Text or Integer column"));
    assert!(says(cx, "Invoice rows"));
    assert_eq!(state(&studio, cx), before);
    cx.update(|w, c| {
        let picker = studio.read(c).picker.as_ref().unwrap();
        assert_eq!(picker.target.slot, slot);
        assert_eq!(picker.value(c), "Sort rows");
        assert!(search_focus.is_focused(w));
    });
    studio.update_in(cx, |s, w, c| s.begin_picker_columns(&first_offer, w, c));
    assert!(cx.debug_bounds("define-columns-dialog").is_none());

    keys(cx, "down enter");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    assert!(says(cx, "Invoice number") && says(cx, "Invoice date") && says(cx, "Paid"));
    keys(cx, "escape");
    assert!(cx.debug_bounds("picker-define-columns").is_some());
    keys(cx, "down space");
    click(cx, "schema-nullable");
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("picker-define-columns").is_none());
    assert_eq!(state(&studio, cx), before);
    keys(cx, "down enter");
    assert_eq!(presses::all_columns(&studio, cx), ["Invoice number"]);
    for selector in ["sort-0-column", "table-form-result-variable"] {
        presses::press(cx, selector);
        keys(cx, "home enter");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
    }
    assert_eq!(presses::apply(&studio, cx), None);
    assert_sort(&studio, cx);
    assert_eq!(state(&studio, cx).1, before.1 + 1);
    keys(cx, "ctrl-z");
    assert_eq!(state(&studio, cx).1, before.1);
    studio.read_with(cx, |s, _| {
        let body = s.document.editable().unwrap().document().body();
        assert_eq!(body, fixture().editor().document().body());
    });
}

#[gpui::test]
fn output_columns_direct_mouse_apply_and_sort(app: &mut TestAppContext) {
    use super::super::table_form::presses;

    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    fs::write(&path, fixture().to_bytes().unwrap()).unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    open(cx, &path);
    let before = state(&studio, cx);
    sort_search(cx, "Sort rows");
    let (slot, search_focus) = studio.read_with(cx, |s, c| {
        let picker = s.picker.as_ref().unwrap();
        (picker.target.slot.clone(), picker.phase.focus_handle(c))
    });

    click(cx, "picker-define-columns");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    assert!(says(cx, "Invoice rows"));
    click(cx, "schema-add");
    cx.simulate_input("Invoice number");
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("define-columns-dialog").is_none());
    assert!(cx.debug_bounds("picker-columns-needed").is_none());
    cx.update(|w, c| {
        let picker = studio.read(c).picker.as_ref().unwrap();
        assert_eq!(picker.target.slot, slot);
        assert_eq!(picker.value(c), "Sort rows");
        assert_eq!(picker.phase.focus_handle(c), search_focus);
        assert!(search_focus.is_rendered(w) && search_focus.is_focused(w));
    });
    assert_eq!(state(&studio, cx), before);

    click(cx, "picker-sort-authorized");
    assert_eq!(presses::all_columns(&studio, cx), ["Invoice number"]);
    for selector in ["sort-0-column", "table-form-result-variable"] {
        presses::press(cx, selector);
        keys(cx, "home enter");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        cx.run_until_parked();
    }
    assert_eq!(presses::apply(&studio, cx), None);
    assert_sort(&studio, cx);
    assert_eq!(state(&studio, cx).1, before.1 + 1);
    keys(cx, "ctrl-z");
    assert_eq!(state(&studio, cx).1, before.1);
    studio.read_with(cx, |s, _| {
        let body = s.document.editable().unwrap().document().body();
        assert_eq!(body[2].id(), &id("extract_local"));
    });
}

#[gpui::test]
fn output_columns_direct_keyboard_cancel_and_stale_document(app: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    fs::write(&path, fixture().to_bytes().unwrap()).unwrap();
    let (studio, cx) = mount(app, (1280., 720.));
    studio.update(cx, |s, c| {
        s.locale = crate::catalog::Locale::Vi;
        s.apply_theme(true, c);
    });
    open(cx, &path);
    let before = state(&studio, cx);
    sort_search(cx, "Sắp xếp hàng");
    assert!(cx.debug_bounds("picker-define-columns").is_some());
    let first_offer = studio.read_with(cx, |s, _| {
        s.picker
            .as_ref()
            .unwrap()
            .columns_offer_epoch
            .borrow()
            .clone()
            .unwrap()
    });
    keys(cx, "down enter");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    keys(cx, "enter");
    cx.simulate_input("Bỏ qua");
    keys(cx, "escape");
    assert_eq!(state(&studio, cx), before);
    assert!(cx.debug_bounds("picker-define-columns").is_some());
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.tabular_metadata.is_none());
        let picker = s.picker.as_ref().unwrap();
        assert_eq!(picker.value(c), "Sắp xếp hàng");
        assert!(picker.phase.focus_handle(c).is_focused(w));
    });

    studio.update_in(cx, |s, w, c| s.begin_picker_columns(&first_offer, w, c));
    assert!(cx.debug_bounds("define-columns-dialog").is_none());
    keys(cx, "tab tab space");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    click(cx, "schema-add");
    cx.simulate_input("Cột cũ");
    let OpenedWorkflow::Editable(same_wire) = decode(&before.0).unwrap() else {
        panic!("editable invoice fixture");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            crate::model::Document::Editable(Box::new(crate::model::Draft::new(same_wire))),
            "Same workflow in a new session",
            w,
            c,
        );
    });
    cx.run_until_parked();
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    click(cx, "schema-cancel");
    assert!(cx.debug_bounds("insert-picker").is_none());
    studio.read_with(cx, |s, _| assert!(s.tabular_metadata.is_none()));
    assert_eq!(state(&studio, cx), before);
}

#[gpui::test]
fn output_columns_direct_refuses_ambiguous_prior_outputs(app: &mut TestAppContext) {
    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    fs::write(
        &path,
        fixture_with_output(Scope::Output, "Invoice rows")
            .to_bytes()
            .unwrap(),
    )
    .unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    open(cx, &path);
    let before = state(&studio, cx);
    click(cx, "designer-canvas-steps");
    click(cx, "steps-row-insert/extract_local");
    search(cx, "Sort rows");
    assert!(cx.debug_bounds("picker-columns-needed").is_some());
    assert!(cx.debug_bounds("picker-define-columns").is_none());
    assert!(says(cx, "Several tables need columns."));
    keys(cx, "down enter");
    assert!(cx.debug_bounds("define-columns-dialog").is_none());
    assert_eq!(state(&studio, cx), before);
}

#[gpui::test]
fn output_columns_direct_refuses_a_painted_offer_after_slot_change(app: &mut TestAppContext) {
    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    fs::write(&path, fixture().to_bytes().unwrap()).unwrap();
    let (studio, cx) = mount(app, (1440., 900.));
    open(cx, &path);
    let before = state(&studio, cx);
    sort_search(cx, "Sort rows");
    studio.update_in(cx, |s, w, c| {
        let picker = s.picker.as_mut().unwrap();
        let offer = picker.columns_offer_epoch.borrow().clone().unwrap();
        // The old hit target is still rendered. Invoice rows is still a
        // prior Output behind the second Extract, but this is another gap.
        picker.target.slot.left = Some(id("extract_local"));
        picker.target.slot.right = Some(id("close"));
        s.begin_picker_columns(&offer, w, c);
        assert!(s.variables.is_none());
        assert!(s.tabular_metadata.is_none());
    });
    assert_eq!(state(&studio, cx), before);
}

#[gpui::test]
fn output_columns_direct_keeps_the_action_visible_with_a_long_table_name(app: &mut TestAppContext) {
    bind_keys(app);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoice.lwflow");
    let name = format!(
        "Invoice rows {}all periods",
        "with itemized totals for ".repeat(48)
    );
    fs::write(
        &path,
        fixture_with_output(Scope::Local, &name).to_bytes().unwrap(),
    )
    .unwrap();
    let (studio, cx) = mount(app, (1024., 768.));
    open(cx, &path);
    let before = state(&studio, cx);
    sort_search(cx, "Sort rows");
    let dialog = cx.debug_bounds("insert-picker").unwrap();
    let control = cx.debug_bounds("picker-define-columns").unwrap();
    assert!(control.bottom() <= dialog.bottom() && control.right() <= dialog.right());
    assert!(says(cx, &name));
    click(cx, "picker-define-columns");
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
    keys(cx, "escape");
    assert_eq!(state(&studio, cx), before);
}
