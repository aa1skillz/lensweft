use super::{factory_rows::factory_fields, *};
use crate::catalog::action_factory::{ActionIdentity, FieldIdentity};
use gpui::{TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn action(id: &'static str, version: u32) -> ActionIdentity<'static> {
    ActionIdentity { id, version }
}

fn request(
    action: ActionIdentity<'static>,
    role: &'static FieldRole,
    key: &'static str,
) -> FieldIdentity<'static> {
    FieldIdentity { action, role, key }
}

fn directed(fields: &[&'static Field]) -> Vec<(&'static FieldRole, &'static str)> {
    fields
        .iter()
        .map(|field| (&field.role, field.key))
        .collect()
}

#[test]
fn factory_wiring_accepts_only_exact_directed_canonical_fields() {
    let trim = action("text.trim", 1);
    let replace = action("text.replace", 1);
    let date = action("date.boundary", 1);
    let fields = factory_fields(replace, None).unwrap();
    assert_eq!(
        directed(&fields),
        [
            (&FieldRole::Input, "text"),
            (&FieldRole::Input, "from"),
            (&FieldRole::Input, "to"),
            (&FieldRole::Output, "text"),
        ]
    );
    let input = factory_fields(replace, Some(request(replace, &FieldRole::Input, "text"))).unwrap();
    let output =
        factory_fields(replace, Some(request(replace, &FieldRole::Output, "text"))).unwrap();
    assert_eq!(directed(&input), [(&FieldRole::Input, "text")]);
    assert_eq!(directed(&output), [(&FieldRole::Output, "text")]);
    assert!(std::ptr::eq(input[0], fields[0]));
    assert!(std::ptr::eq(output[0], fields[3]));
    assert_eq!(
        directed(&factory_fields(trim, None).unwrap()),
        [(&FieldRole::Input, "text"), (&FieldRole::Output, "text")]
    );
    let date_fields = factory_fields(date, None).unwrap();
    assert_eq!(
        directed(&date_fields),
        [
            (&FieldRole::Input, "value"),
            (&FieldRole::Input, "which"),
            (&FieldRole::Output, "date"),
        ]
    );
    assert_eq!(
        date_fields[1].choices,
        lensweft_catalog::Choices::Known(&["start_of_month", "end_of_month"])
    );
    for stale in [
        request(trim, &FieldRole::Input, "text"),
        request(action("text.replace", 2), &FieldRole::Input, "text"),
        request(replace, &FieldRole::Output, "from"),
        request(replace, &FieldRole::Input, "renamed"),
    ] {
        assert!(factory_fields(replace, Some(stale)).is_none(), "{stale:?}");
    }
    assert!(factory_fields(action("text.replace", 2), None).is_none());
    assert!(factory_fields(action("system.log", 1), None).is_none());
    assert!(factory_fields(action("browser.wait", 1), None).is_none());
}

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, cx| Studio::with_preferences(w, cx, Err(())));
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.run_until_parked();
    (studio, cx)
}

fn fixture(path: &Path) -> Value {
    let wire = json!({
        "schema_version":1, "workflow_id":"factory_wiring", "name":"Factory wiring",
        "revision":1, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Same","type":"Text","scope":"input"},
            {"id":"trimmed","name":"Trimmed","type":"Text","scope":"output"},
            {"id":"rewritten","name":"Rewritten","type":"Text","scope":"output"},
            {"id":"source_date","name":"Source date","type":"Date","scope":"input"},
            {"id":"boundary","name":"Boundary","type":"Date","scope":"output"}
        ],
        "body":[
            {"id":"trim","kind":"action","action":"text.trim","version":1,
             "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"  0007  "}}},
             "outputs":{"text":"trimmed"}},
            {"id":"replace","kind":"action","action":"text.replace","version":1,
             "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"A/X"}},
                "from":{"kind":"literal","value":{"type":"Text","value":"/"}},
                "to":{"kind":"literal","value":{"type":"Text","value":""}}
             },
             "outputs":{"text":"rewritten"}},
            {"id":"date","kind":"action","action":"date.boundary","version":1,
             "inputs":{
                "value":{"kind":"literal","value":{"type":"Date","value":"2000-02-20"}},
                "which":{"kind":"literal","value":{"type":"Text","value":"start_of_month"}}
             },
             "outputs":{"date":"boundary"}}
        ]
    });
    fs::write(path, serde_json::to_vec_pretty(&wire).unwrap()).unwrap();
    wire
}

fn open(cx: &mut VisualTestContext, path: &Path) {
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![path.to_owned()]));
    cx.run_until_parked();
}

fn select(cx: &mut VisualTestContext, pos: usize) {
    cx.simulate_keystrokes("alt-o home");
    for _ in 0..pos {
        cx.simulate_keystrokes("down");
    }
    cx.simulate_keystrokes("enter alt-3");
    cx.run_until_parked();
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("properties-scroll").is_some());
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn binding_form(studio: &Studio) -> &BindingForm {
    let Phase::Bindings(form) = &studio.picker.as_ref().expect("binding picker").phase else {
        panic!("Factory did not open a mounted binding form");
    };
    form
}

fn snapshot(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Value, usize) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            serde_json::from_slice(&draft.workflow_bytes()).unwrap(),
            draft.editor().undo_depth(),
        )
    })
}

#[gpui::test]
fn factory_wiring_mounted_trim_replace_and_date_keep_directed_order(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.lwflow");
    let seed = fixture(&path);
    open(cx, &path);

    select(cx, 0);
    click(cx, "file-edit-0");
    studio.read_with(cx, |s, app| {
        let form = binding_form(s);
        assert_eq!(form.entry.id, "text.trim");
        assert_eq!(form.entry.version, 1);
        let [row] = form.rows.as_slice() else {
            panic!("one canonical row")
        };
        assert_eq!(
            (&row.field.role, row.field.key),
            (&FieldRole::Input, "text")
        );
        assert_eq!(row.literal().unwrap().read(app).value(), "  0007  ");
    });
    cx.simulate_keystrokes("escape");

    select(cx, 1);
    click(cx, "file-edit-3");
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!(form.entry.id, "text.replace");
        let [row] = form.rows.as_slice() else {
            panic!("one canonical row")
        };
        assert_eq!(
            (&row.field.role, row.field.key),
            (&FieldRole::Output, "text")
        );
        assert!(row.literal().is_none());
        assert_eq!(row.selected().unwrap().0.as_str(), "rewritten");
    });
    cx.simulate_keystrokes("escape");
    click(cx, "edit-all-fields");
    studio.read_with(cx, |s, _| {
        let rows: Vec<_> = binding_form(s).rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&rows),
            [
                (&FieldRole::Input, "text"),
                (&FieldRole::Input, "from"),
                (&FieldRole::Input, "to"),
                (&FieldRole::Output, "text"),
            ]
        );
    });
    cx.simulate_keystrokes("escape");

    select(cx, 2);
    click(cx, "file-edit-0");
    studio.read_with(cx, |s, app| {
        let form = binding_form(s);
        assert_eq!(form.entry.id, "date.boundary");
        let [row] = form.rows.as_slice() else {
            panic!("one canonical row")
        };
        assert_eq!(
            (&row.field.role, row.field.key),
            (&FieldRole::Input, "value")
        );
        assert_eq!(row.literal().unwrap().read(app).value(), "2000-02-20");
        assert!(
            row.choices.is_empty(),
            "even a present Date input cannot add Variable mode"
        );
    });
    cx.simulate_keystrokes("escape");
    click(cx, "file-edit-1");
    assert!(cx.debug_bounds("date-boundary-choice").is_some());
    studio.read_with(cx, |s, _| {
        let [row] = binding_form(s).rows.as_slice() else {
            panic!("one canonical row")
        };
        assert_eq!(row.field.key, "which");
        assert!(row.literal().is_none());
        assert_eq!(row.month_boundary(), Some(MonthBoundary::Start));
    });
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("ctrl-k");
    cx.simulate_input("edit.insert_after");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("date.boundary");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, app| {
        let form = binding_form(s);
        let [value, which, output] = form.rows.as_slice() else {
            panic!("canonical Date rows in descriptor order");
        };
        assert_eq!(value.field.key, "value");
        assert_eq!(value.literal().unwrap().read(app).value(), "");
        assert!(value.choices.is_empty());
        assert_eq!(which.field.key, "which");
        assert_eq!(which.month_boundary(), None, "never default month choice");
        assert_eq!(
            (&output.field.role, output.field.key),
            (&FieldRole::Output, "date")
        );
    });
    cx.simulate_input("2024-02-29");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::Source(
                "Choose start or end of month",
                "Chọn đầu hoặc cuối tháng"
            )))
        );
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), (seed, 0));
}

#[gpui::test]
fn factory_wiring_mounted_replace_preserves_validation_transaction_undo_and_wire(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.lwflow");
    let saved = dir.path().join("saved.lwflow");
    let mut expected = fixture(&source);
    let seed = fs::read(&source).unwrap();
    open(cx, &source);
    select(cx, 1);

    click(cx, "file-edit-1");
    cx.simulate_keystrokes("ctrl-a backspace");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FindRequired))
        );
    });
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 0));
    cx.simulate_keystrokes("escape");

    let update_to = |cx: &mut VisualTestContext| {
        click(cx, "file-edit-2");
        cx.simulate_input("  0017  ");
        click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    };
    update_to(cx);
    assert_eq!(snapshot(&studio, cx).1, 1);
    cx.simulate_keystrokes("ctrl-z");
    expected["revision"] = json!(3);
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 0));
    update_to(cx);

    expected["revision"] = json!(4);
    expected["body"][1]["inputs"]["to"]["value"]["value"] = json!("  0017  ");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 1));
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    cx.run_until_parked();
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&saved).unwrap()).unwrap(),
        expected
    );

    open(cx, &source);
    assert_eq!(fs::read(&source).unwrap(), seed);
    open(cx, &saved);
    select(cx, 1);
    click(cx, "file-edit-2");
    studio.read_with(cx, |s, app| {
        let [row] = binding_form(s).rows.as_slice() else {
            panic!("one canonical row")
        };
        assert_eq!(row.literal().unwrap().read(app).value(), "  0017  ");
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), (expected, 0));
}

#[gpui::test]
fn factory_wiring_mounted_stale_date_choice_refuses_without_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.lwflow");
    fixture(&path);
    open(cx, &path);
    select(cx, 2);
    click(cx, "file-edit-1");
    cx.simulate_keystrokes("space");
    studio.update(cx, |s, app| {
        assert_eq!(
            binding_form(s).rows[0].month_boundary(),
            Some(MonthBoundary::End)
        );
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        let target = draft.target_after_selection();
        draft
            .insert(&target, &LOG, "same shape, newer revision")
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
        app.notify();
    });
    let before = snapshot(&studio, cx);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), before);
}

#[test]
fn factory_split_rejects_a_noncanonical_single_row() {
    let split = Filter::default()
        .results("text.split")
        .into_iter()
        .find(|entry| (entry.id, entry.version) == ("text.split", 1))
        .expect("existing Split authoring entry");
    let fields = form_fields(split, FormMode::All).unwrap();
    let shape: Vec<_> = fields
        .iter()
        .map(|field| (&field.role, field.key, &field.ty))
        .collect();
    assert_eq!(
        shape,
        [
            (&FieldRole::Input, "text", &FieldType::Text),
            (&FieldRole::Input, "delimiter", &FieldType::Text),
            (&FieldRole::Output, "parts", &FieldType::List),
        ]
    );
    assert!(fields.iter().all(|field| field.required));
    for &field in &fields {
        let exact = form_fields(split, FormMode::Single(field)).unwrap();
        assert_eq!(exact.len(), 1);
        assert!(std::ptr::eq(exact[0], field));
    }
    // Identical label, role, key and type do not turn a detached field into
    // the canonical descriptor captured by the current Properties control.
    static DETACHED_DELIMITER: Field = Field {
        key: "delimiter",
        role: FieldRole::Input,
        ty: FieldType::Text,
        required: true,
        choices: lensweft_catalog::Choices::Unspecified,
    };
    assert!(form_fields(split, FormMode::Single(&DETACHED_DELIMITER)).is_none());
    assert!(factory_fields(action("text.split", 2), None).is_none());
}

#[gpui::test]
fn factory_split_mounted_properties_preserve_list_destination_and_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("split.lwflow");
    let saved = dir.path().join("split-edited.lwflow");
    let original = include_bytes!("../../samples/test-portable-split.lwflow");
    fs::write(&source, original).unwrap();
    open(cx, &source);
    select(cx, 0);
    let (before, undo) = snapshot(&studio, cx);
    assert_eq!(undo, 0);

    click(cx, "edit-all-fields");
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!((form.entry.id, form.entry.version), ("text.split", 1));
        let fields: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&fields),
            [
                (&FieldRole::Input, "text"),
                (&FieldRole::Input, "delimiter"),
                (&FieldRole::Output, "parts"),
            ]
        );
        let canonical = factory_fields(action("text.split", 1), None).unwrap();
        assert!(
            fields
                .iter()
                .zip(canonical)
                .all(|(&row, field)| std::ptr::eq(row, field))
        );
        let output = &form.rows[2];
        assert_eq!(output.field.ty, FieldType::List);
        assert!(output.literal().is_none());
        assert_eq!(output.selected().unwrap().0.as_str(), "segments");
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), (before.clone(), 0));

    click(cx, "file-edit-1");
    cx.simulate_keystrokes("ctrl-a backspace");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::SplitDelimiterRequired))
        );
    });
    assert_eq!(snapshot(&studio, cx), (before.clone(), 0));
    cx.simulate_keystrokes("escape");

    let apply_space = |cx: &mut VisualTestContext| {
        click(cx, "file-edit-1");
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(" ");
        click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        let (actual, undo) = snapshot(&studio, cx);
        assert_eq!(undo, 1);
        let mut expected = before.clone();
        assert_ne!(actual["revision"], before["revision"]);
        expected["revision"] = actual["revision"].clone();
        expected["body"][0]["inputs"]["delimiter"]["value"]["value"] = json!(" ");
        assert_eq!(actual, expected);
        actual
    };
    apply_space(cx);
    cx.simulate_keystrokes("ctrl-z");
    let (undone, undo) = snapshot(&studio, cx);
    assert_eq!(undo, 0);
    let mut expected = before.clone();
    expected["revision"] = undone["revision"].clone();
    assert_eq!(undone, expected);

    let edited = apply_space(cx);
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    cx.run_until_parked();
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(&saved).unwrap()).unwrap(),
        edited
    );
    open(cx, &source);
    assert_eq!(fs::read(&source).unwrap(), original);
    open(cx, &saved);
    select(cx, 0);
    click(cx, "file-edit-1");
    studio.read_with(cx, |s, app| {
        let form = binding_form(s);
        let [row] = form.rows.as_slice() else {
            panic!("one canonical delimiter row")
        };
        assert_eq!(
            (&row.field.role, row.field.key),
            (&FieldRole::Input, "delimiter")
        );
        assert_eq!(row.literal().unwrap().read(app).value(), " ");
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), (edited, 0));
}

#[test]
fn factory_sanitize_and_lookup_require_the_directed_canonical_row() {
    static DETACHED_NAME: Field = Field {
        key: "name",
        role: FieldRole::Output,
        ty: FieldType::Text,
        required: true,
        choices: lensweft_catalog::Choices::Unspecified,
    };
    static DETACHED_KEY: Field = Field {
        key: "key",
        role: FieldRole::Input,
        ty: FieldType::Record,
        required: true,
        choices: lensweft_catalog::Choices::Unspecified,
    };
    for (id, detached) in [
        ("text.sanitize_filename", &DETACHED_NAME),
        ("data.lookup", &DETACHED_KEY),
    ] {
        let entry = Filter::default()
            .results(id)
            .into_iter()
            .find(|entry| (entry.id, entry.version) == (id, 1))
            .unwrap();
        let identity = action(id, 1);
        let projected = factory_fields(identity, None).unwrap();
        for mode in [FormMode::Insert, FormMode::All] {
            let actual = form_fields(entry, mode).unwrap();
            assert_eq!(actual.len(), projected.len());
            assert!(
                actual
                    .iter()
                    .zip(&projected)
                    .all(|(&row, &canonical)| std::ptr::eq(row, canonical))
            );
        }
        let canonical = projected
            .into_iter()
            .find(|field| (&field.role, field.key) == (&detached.role, detached.key))
            .unwrap();
        let actual = form_fields(entry, FormMode::Single(canonical)).unwrap();
        assert_eq!(actual.len(), 1);
        assert!(std::ptr::eq(actual[0], canonical));
        assert!(form_fields(entry, FormMode::Single(detached)).is_none());
        assert!(factory_fields(action(id, 2), None).is_none());
    }
}

#[gpui::test]
fn factory_sanitize_and_lookup_mount_without_widening_binding_modes(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("factory-expanded.lwflow");
    let mut wire = fixture(&path);
    wire["variables"].as_array_mut().unwrap().extend([
        json!({"id":"lookup_table","name":"Table","type":"DataTable","scope":"input"}),
        json!({"id":"primary","name":"Same key","type":"Record","scope":"input"}),
        json!({"id":"alternate","name":"Same key","type":"Record","scope":"input"}),
        json!({"id":"local_key","name":"Same key","type":"Record","scope":"local"}),
        json!({"id":"record_hit","name":"Result","type":"Record","scope":"local"}),
    ]);
    wire["body"] = json!([
        {"id":"sanitize","kind":"action","action":"text.sanitize_filename","version":1,
         "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"raw/name"}}},
         "outputs":{"name":"rewritten"}},
        {"id":"lookup","kind":"action","action":"data.lookup","version":1,
         "inputs":{"table":{"kind":"variable","id":"lookup_table"},
                   "key":{"kind":"variable","id":"primary"}},
         "outputs":{"record":"record_hit"}}
    ]);
    fs::write(&path, serde_json::to_vec_pretty(&wire).unwrap()).unwrap();
    open(cx, &path);
    select(cx, 0);
    let (san_before, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 0);
    click(cx, "edit-all-fields");
    studio.read_with(cx, |s, app| {
        let form = binding_form(s);
        assert_eq!(
            (form.entry.id, form.entry.version),
            ("text.sanitize_filename", 1)
        );
        let [text, name] = form.rows.as_slice() else {
            panic!("canonical required Text source and name destination")
        };
        assert_eq!(
            (&text.field.role, text.field.key, &text.field.ty),
            (&FieldRole::Input, "text", &FieldType::Text)
        );
        assert!(!text.choices.is_empty() && text.text_modes.is_none());
        assert_eq!(text.literal().unwrap().read(app).value(), "raw/name");
        assert_eq!(
            (&name.field.role, name.field.key, &name.field.ty),
            (&FieldRole::Output, "name", &FieldType::Text)
        );
        assert!(name.literal().is_none());
        assert_eq!(name.selected().unwrap().0.as_str(), "rewritten");
    });
    cx.simulate_keystrokes("escape");
    click(cx, "file-edit-0");
    cx.simulate_keystrokes("ctrl-a backspace");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::SourceRequired))
        );
    });
    assert_eq!(snapshot(&studio, cx), (san_before.clone(), 0));
    cx.simulate_keystrokes("escape");
    click(cx, "file-edit-0");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("  Đơn/0007 ");
    click(cx, "commit-insert");
    let (san_after, depth) = snapshot(&studio, cx);
    let mut expected = san_before.clone();
    expected["revision"] = san_after["revision"].clone();
    expected["body"][0]["inputs"]["text"]["value"]["value"] = json!("  Đơn/0007 ");
    assert_eq!((san_after, depth), (expected, 1));
    cx.simulate_keystrokes("ctrl-z");
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = san_before;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));

    select(cx, 1);
    let (lookup_before, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 0);
    click(cx, "edit-all-fields");
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!((form.entry.id, form.entry.version), ("data.lookup", 1));
        let shape: Vec<_> = form
            .rows
            .iter()
            .map(|row| (&row.field.role, row.field.key, &row.field.ty))
            .collect();
        assert_eq!(
            shape,
            [
                (&FieldRole::Input, "table", &FieldType::DataTable),
                (&FieldRole::Input, "key", &FieldType::Record),
                (&FieldRole::Output, "record", &FieldType::Record),
            ]
        );
        assert!(form.rows.iter().all(|row| row.literal().is_none()));
        let [table, key, record] = form.rows.as_slice() else {
            unreachable!()
        };
        assert_eq!(table.selected().unwrap().0.as_str(), "lookup_table");
        assert_eq!(
            key.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["primary", "alternate"]
        );
        assert_eq!(key.selected().unwrap().0.as_str(), "primary");
        assert_eq!(record.selected().unwrap().0.as_str(), "record_hit");
    });
    cx.simulate_keystrokes("escape");
    click(cx, "file-edit-1");
    cx.simulate_keystrokes("space");
    studio.read_with(cx, |s, _| {
        let [key] = binding_form(s).rows.as_slice() else {
            unreachable!()
        };
        assert_eq!(key.selected().unwrap().0.as_str(), "alternate");
    });
    click(cx, "commit-insert");
    let (lookup_after, depth) = snapshot(&studio, cx);
    let mut expected = lookup_before.clone();
    expected["revision"] = lookup_after["revision"].clone();
    expected["body"][1]["inputs"]["key"]["id"] = json!("alternate");
    assert_eq!((lookup_after, depth), (expected, 1));
    cx.simulate_keystrokes("ctrl-z");
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = lookup_before;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
}

#[cfg(debug_assertions)]
fn parse_factory_picker(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("a");
    assert!(cx.debug_bounds("insert-picker").is_some());
    cx.simulate_input("data.parse_json");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn seed_parse_factory(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    outputs: bool,
    locale: Locale,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let mut variables = vec![
        json!({"id":"source","name":"Same","type":"Text","scope":"input"}),
        json!({"id":"wrong_destination","name":"Same","type":"Text","scope":"output"}),
    ];
    if outputs {
        variables.extend([
            json!({"id":"json_local","name":"Same","type":"JSON","scope":"local"}),
            json!({"id":"json_output","name":"Same","type":"JSON","scope":"output"}),
        ]);
    }
    let wire = json!({
        "schema_version":1, "workflow_id":"factory_parse", "name":"Factory Parse",
        "revision":3, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":variables, "body":[]
    });
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("synthetic v1 workflow should be editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Factory Parse",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_parse_json_picker_inserts_opaque_text_and_keeps_specialized_properties(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    seed_parse_factory(&studio, cx, true, Locale::En);
    let (seed, _) = snapshot(&studio, cx);
    let literal = "  { not JSON Đơn  ";
    parse_factory_picker(cx);
    studio.read_with(cx, |s, app| {
        let form = binding_form(s);
        assert!(form.entry.factory_insert_only() && !form.editing());
        let [source, output] = form.rows.as_slice() else {
            panic!("expected exactly the canonical Parse JSON inputs and outputs");
        };
        assert_eq!(
            (&source.field.role, source.field.key, &source.field.ty),
            (&FieldRole::Input, "text", &FieldType::Text)
        );
        assert_eq!(
            (&output.field.role, output.field.key, &output.field.ty),
            (&FieldRole::Output, "value", &FieldType::JSON)
        );
        assert!(source.literal().is_some() && source.choices.is_empty());
        assert!(source.variable_focus().is_none());
        assert_eq!(source.literal().unwrap().read(app).value(), "");
        assert!(output.selected().is_none() && output.new_local.is_none());
        assert_eq!(
            output
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["json_local", "json_output"]
        );
    });
    cx.simulate_input(literal);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::En.label(SELECT_JSON_DESTINATION))
        );
    });
    assert_eq!(snapshot(&studio, cx), (seed.clone(), 0));
    click(cx, "parse-json-destination");
    click(cx, "parse-json-destination");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            binding_form(s).rows[1].selected().unwrap().0.as_str(),
            "json_output"
        );
    });
    assert_eq!(snapshot(&studio, cx), (seed.clone(), 0));
    click(cx, "commit-insert");
    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], seed["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let step = &inserted["body"][0];
    assert_eq!(step["action"], "data.parse_json");
    assert_eq!(step["version"], 1);
    assert_eq!(step["inputs"]["text"]["value"]["value"], literal);
    assert_eq!(step["outputs"]["value"], "json_output");
    studio.read_with(cx, |s, _| {
        assert!(s.picker.is_none());
        let draft = s.document.editable().unwrap();
        let wire = draft.workflow_bytes();
        let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
            panic!("the actual authored workflow should reopen from v1 bytes");
        };
        assert_eq!(reopened.editor().document().body(), draft.document().body());
        let Some(Node::Action { action, .. }) = draft.selected_node() else {
            panic!("new Parse JSON should be selected");
        };
        assert!(crate::catalog::binding_entry(action).is_none());
    });
    select(cx, 0);
    assert!(cx.debug_bounds("json-literal-syntax").is_some());
    assert!(cx.debug_bounds("edit-json-text").is_some());
    assert!(cx.debug_bounds("file-edit-0").is_none());
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = seed;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_parse_json_refuses_missing_and_stale_destination_without_editing(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    seed_parse_factory(&studio, cx, false, Locale::Vi);
    let missing_seed = snapshot(&studio, cx);
    parse_factory_picker(cx);
    assert!(cx.debug_bounds("parse-json-destination").is_none());
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(NO_JSON_DESTINATION))
        );
    });
    assert_eq!(snapshot(&studio, cx), missing_seed);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), missing_seed);

    seed_parse_factory(&studio, cx, true, Locale::Vi);
    let stale_seed = snapshot(&studio, cx);
    parse_factory_picker(cx);
    cx.simulate_input("  null  ");
    click(cx, "parse-json-destination");
    // Retire the captured slot deterministically without changing the workflow or its Undo stack.
    studio.update_in(cx, |s, _, c| {
        s.picker.as_mut().unwrap().target.slot.revision -= 1;
        c.notify();
    });
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), stale_seed);
    click(cx, "cancel-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    assert_eq!(snapshot(&studio, cx), stale_seed);
}

#[test]
fn authored_business_exception_cannot_enter_studio_portable_run_routes() {
    use crate::studio::{portable_draft, portable_split_draft};
    use lensweft_editor::{Bindings, EditorSession, WorkflowDocument, workflow::WorkflowDraft};
    let flow = Id::new("business_no_run").unwrap();
    let node = Node::Action {
        id: Id::new("business_step").unwrap(),
        action: Action::catalog(
            "queue.raise_business",
            1,
            Bindings {
                inputs: [("code".into(), Input::Text("INERT_FIXTURE".into()))].into(),
                outputs: Default::default(),
            },
        )
        .unwrap(),
    };
    let document = WorkflowDocument::with_variables(flow, 1, vec![node], vec![]).unwrap();
    assert!(!portable_draft::eligible(&document));
    assert!(!portable_split_draft::eligible(&document));
    let wire = WorkflowDraft::new("Synthetic Business", EditorSession::new(document))
        .to_bytes()
        .unwrap();
    assert_eq!(
        portable_draft::test_literal_draft(&wire),
        Err(portable_draft::PreviewError::Unsupported)
    );
    assert_eq!(
        portable_split_draft::test_literal_split(&wire),
        Err(portable_draft::PreviewError::Unsupported)
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn business_picker_inserts_two_inputs_no_output_and_keeps_optional_message(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version": 1, "workflow_id": "business_insert", "name": "Synthetic Business",
        "revision": 3, "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id": "source_a", "name": "Same", "type": "Text", "scope": "input"},
            {"id": "source_b", "name": "Same", "type": "Text", "scope": "input"},
            {"id": "local", "name": "Same", "type": "Text", "scope": "local"}
        ], "body": []
    });
    for (language, message_mode) in [(Locale::En, 0), (Locale::Vi, 1), (Locale::En, 2)] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic v1 Business document");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Business",
                w,
                c,
            );
            s.locale = language;
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let original = snapshot(&studio, cx);
        cx.simulate_keystrokes("a");
        cx.simulate_input(if language == Locale::En {
            "queue.raise_business"
        } else {
            "bao ngoai le nghiep vu"
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.entry.factory_insert_only() && !form.editing());
            let rows: Vec<_> = form.rows.iter().map(|row| row.field).collect();
            assert_eq!(
                directed(&rows),
                [(&FieldRole::Input, "code"), (&FieldRole::Input, "message")]
            );
            assert!(form.rows.iter().all(|row| row.new_local.is_none()));
            assert!(form.rows[1].literal().is_none());
            for row in &form.rows {
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["source_a", "source_b"]
                );
            }
        });
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), original);
        let opaque = "  Đơn 0007  ";
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            let code = form.rows[0].literal().unwrap();
            w.focus(&code.focus_handle(c), c);
            form.reveal_focus(w, c);
        });
        cx.simulate_input(opaque);
        if message_mode > 0 {
            click(cx, "ea-text-mode-1");
            studio.read_with(cx, |s, app| {
                let message = binding_form(s).rows[1].literal().unwrap();
                assert_eq!(message.read(app).value(), "");
            });
        }
        if message_mode == 2 {
            click(cx, "ea-text-mode-1");
            assert!(studio.read_with(cx, |s, _| binding_form(s).rows[1].literal().is_none()));
            // Variable mode without a selected live ID still refuses Apply.
            click(cx, "commit-insert");
            assert_eq!(snapshot(&studio, cx), original);
            click(cx, "ea-text-variable-1");
        }
        assert_eq!(snapshot(&studio, cx), original);
        click(cx, "commit-insert");
        let (wire, undo) = snapshot(&studio, cx);
        assert_eq!(undo, 1);
        assert_eq!(wire["variables"], fixture["variables"]);
        let step = &wire["body"][0];
        assert_eq!(step["action"], "queue.raise_business");
        assert_eq!(step["version"], 1);
        assert_eq!(
            step["inputs"]["code"],
            json!({"kind":"literal", "value":{"type":"Text","value":opaque}})
        );
        if message_mode == 2 {
            assert_eq!(
                step["inputs"]["message"],
                json!({"kind":"variable","id":"source_a"})
            );
        } else if message_mode == 1 {
            assert_eq!(
                step["inputs"]["message"],
                json!({"kind":"literal","value":{"type":"Text","value":""}})
            );
        } else {
            assert!(step["inputs"].get("message").is_none());
        }
        assert!(
            step.get("outputs")
                .is_none_or(|value| value.as_object().is_some_and(|outputs| outputs.is_empty()))
        );
        let raw = serde_json::to_vec(&wire).unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&raw).unwrap() else {
            panic!("the Business draft must reopen");
        };
        assert!(!crate::studio::portable_draft::eligible(
            reopened.editor().document()
        ));
        assert!(!crate::studio::portable_split_draft::eligible(
            reopened.editor().document()
        ));
        select(cx, 0);
        assert!(cx.debug_bounds("file-edit-0").is_none());
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        let mut expected = original.0;
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
    }
}

#[test]
fn authored_environment_action_never_enters_studio_run_routes() {
    use crate::studio::{portable_draft, portable_split_draft};
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};
    use lensweft_runtime::simulation::{Plan, Problem};
    use sha2::{Digest, Sha256};

    // Reuse even the CSV fixture identity and selected node: exact wire
    // mismatch must refuse before any file chooser, I/O or authorization.
    let flow = Id::new("local_csv").unwrap();
    let step = Id::new("read").unwrap();
    let output = Id::new("text_out").unwrap();
    let document = WorkflowDocument::with_variables(
        flow,
        1,
        vec![Node::Action {
            id: step.clone(),
            action: Action::catalog(
                "system.environment",
                1,
                Bindings {
                    inputs: [("name".into(), Input::Text("SYNTHETIC_NEVER_READ".into()))].into(),
                    outputs: [("value".into(), output.clone())].into(),
                },
            )
            .unwrap(),
        }],
        vec![Variable {
            id: output,
            name: "Text out".into(),
            ty: Scalar::Text,
            scope: Scope::Output,
        }],
    )
    .unwrap();
    let Err(diagnostics) = Plan::diagnose(&document, &[]) else {
        panic!("F5 cannot start this action");
    };
    assert!(diagnostics.iter().any(|d| matches!(&d.problem,
        Problem::Unsupported(id, "system.environment") if id == &step)));
    assert!(!portable_draft::eligible(&document));
    assert!(!portable_split_draft::eligible(&document));
    let workflow = WorkflowDraft::new("Synthetic no-run fixture", EditorSession::new(document));
    let wire = workflow.to_bytes().unwrap();
    assert_eq!(
        portable_draft::test_literal_draft(&wire),
        Err(portable_draft::PreviewError::Unsupported)
    );
    assert_eq!(
        portable_split_draft::test_literal_split(&wire),
        Err(portable_draft::PreviewError::Unsupported)
    );
    assert!(
        crate::wave_k_presentation::LabSession::from_editor_witness(
            wire.clone(),
            Sha256::digest(&wire).into()
        )
        .is_none()
    );
    #[cfg(target_os = "linux")]
    {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(step);
        assert!(!crate::studio::csv_step::eligible(&draft));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn environment_picker_authors_stable_text_bindings_without_permission(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version": 1, "workflow_id": "environment_factory", "name": "Synthetic environment",
        "revision": 3, "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id":"name_a", "name":"Same", "type":"Text", "scope":"input"},
            {"id":"name_b", "name":"Same", "type":"Text", "scope":"input"},
            {"id":"out_a", "name":"Same", "type":"Text", "scope":"local"},
            {"id":"out_b", "name":"Same", "type":"Text", "scope":"output"}
        ], "body":[]
    });
    for language in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(flow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic authoring fixture");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(flow))),
                "Environment",
                w,
                c,
            );
            s.locale = language;
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        cx.simulate_keystrokes("a");
        cx.simulate_input(if language == Locale::En {
            "system.environment"
        } else {
            "doc bien moi truong duoc phep"
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.entry.factory_insert_only() && !form.editing());
            assert!(form_fields(form.entry, FormMode::All).is_none());
            assert!(form_fields(form.entry, FormMode::Single(form.rows[0].field)).is_none());
            let fields: Vec<_> = form.rows.iter().map(|row| row.field).collect();
            assert_eq!(
                directed(&fields),
                [(&FieldRole::Input, "name"), (&FieldRole::Output, "value")]
            );
            assert!(form.rows[1].new_local.is_none() && form.rows[1].selected().is_none());
            assert_eq!(
                form.rows[0]
                    .choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["name_a", "name_b"]
            );
            assert_eq!(
                form.rows[1]
                    .choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["out_a", "out_b"]
            );
        });
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        let opaque = "  SYNTHETIC_É_0007  ";
        studio.update_in(cx, |s, w, c| {
            let f = binding_form(s);
            w.focus(&f.rows[0].literal().unwrap().focus_handle(c), c);
            f.reveal_focus(w, c);
        });
        cx.simulate_input(opaque);
        let use_reference = language == Locale::Vi;
        if use_reference {
            click(cx, "ea-text-mode-0");
            click(cx, "ea-text-variable-0");
            click(cx, "ea-text-variable-0");
        }
        studio.update_in(cx, |s, w, c| {
            let f = binding_form(s);
            w.focus(&f.rows[1].focus, c);
            f.reveal_focus(w, c);
        });
        cx.simulate_keystrokes("space space");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let (wire, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        assert_eq!(wire["variables"], fixture["variables"]);
        assert_eq!(wire["resources"], fixture["resources"]);
        let node = &wire["body"][0];
        assert_eq!(node["action"], "system.environment");
        assert_eq!(node["version"], 1);
        assert_eq!(
            node["inputs"]["name"],
            if use_reference {
                json!({"kind":"variable","id":"name_b"})
            } else {
                json!({"kind":"literal","value":{"type":"Text","value":opaque}})
            }
        );
        assert_eq!(node["outputs"]["value"], "out_b");
        let OpenedWorkflow::Editable(reopened) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("reopen")
        };
        assert!(!crate::studio::portable_draft::eligible(
            reopened.editor().document()
        ));
        select(cx, 0);
        assert!(cx.debug_bounds("file-edit-0").is_none());
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        let mut expected = before.0;
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn legacy_read_text_single_preserves_only_the_exact_live_imported_blank(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1, "workflow_id":"legacy_file_path",
        "name":"Legacy path", "revision":3, "resources":[], "subflows":[],
        "layout":{"positions":{}},
        "variables":[{"id":"out","name":"Saved","type":"Text","scope":"output"}],
        "body":[{"kind":"action","id":"step","action":"file.read_text","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":" \t\u{2003} "}}},
            "outputs":{"text":"out"}}]
    });
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("an exact blank imported FilePath must remain editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Legacy path",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    let open = |cx: &mut VisualTestContext| {
        let focus = studio.read_with(cx, |s, _| s.file_focus[0].clone());
        cx.update(|w, app| w.focus(&focus, app));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert_eq!(binding_form(s).rows[0].field.key, "path");
        });
    };
    let before = snapshot(&studio, cx);
    let bytes_and_dirty = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.is_dirty())
        })
    };
    let original = bytes_and_dirty(cx);
    assert!(!original.1);
    open(cx);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    cx.update(|w, app| assert!(studio.read(app).file_focus[0].is_focused(w)));
    assert_eq!(snapshot(&studio, cx), before);
    assert_eq!(bytes_and_dirty(cx), original);

    open(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(" ");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::PathRequired))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    assert_eq!(bytes_and_dirty(cx), original);
    cx.simulate_keystrokes("escape");

    open(cx);
    studio.update(cx, |s, _| {
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        draft
            .insert(
                &draft.target_after_selection(),
                &crate::catalog::LOG,
                "temporary",
            )
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
    });
    let changed = snapshot(&studio, cx);
    let changed_bytes = bytes_and_dirty(cx);
    assert_ne!(changed.0["revision"], before.0["revision"]);
    assert_eq!(changed.0["body"], before.0["body"]);
    assert_eq!(changed.1, before.1);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        );
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), changed);
    assert_eq!(bytes_and_dirty(cx), changed_bytes);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn date_parse_initial_factory_keeps_unset_empty_opaque_and_referenced_timezone(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1, "workflow_id":"factory_date_parse", "name":"Synthetic Date Parse",
        "revision":3, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"date_text","name":"Same","type":"Text","scope":"input"},
            {"id":"date_format","name":"Same","type":"Text","scope":"input"},
            {"id":"timezone_input","name":"Same","type":"Text","scope":"input"},
            {"id":"wrong_timezone","name":"Same","type":"Text","scope":"local"},
            {"id":"wrong_date","name":"Same","type":"Date","scope":"input"},
            {"id":"target_date","name":"Same","type":"Date","scope":"output"}
        ], "body":[]
    });
    let focus_value = |cx: &mut VisualTestContext, index: usize| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            let input = form.rows[index].literal().unwrap().clone();
            w.focus(&input.focus_handle(c), c);
            form.reveal_focus(w, c);
        });
        cx.run_until_parked();
    };
    let focus_choice = |cx: &mut VisualTestContext, index: usize| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[index].focus, c);
            form.reveal_focus(w, c);
        });
        cx.run_until_parked();
    };
    for (timezone_mode, timezone_text) in [(0, ""), (1, ""), (1, "  opaque timezone  "), (2, "")] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("synthetic Date Parse workflow must be editable")
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Parse",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let original = snapshot(&studio, cx);
        cx.simulate_keystrokes("a");
        cx.simulate_input("date.parse");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let f = binding_form(s);
            assert!(f.entry.factory_insert_only() && !f.editing());
            assert!(!f.rows[2].field.required);
            assert!(f.rows[2].literal().is_none() && f.rows[2].selected().is_none());
            assert!(f.rows[3].new_local.is_none());
            assert_eq!(
                f.rows[3]
                    .choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["target_date"]
            );
        });
        focus_value(cx, 0);
        cx.simulate_input("  opaque source 0007  ");
        focus_value(cx, 1);
        cx.simulate_input("  opaque format  ");
        focus_choice(cx, 2);
        for _ in 0..timezone_mode {
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
        }
        if timezone_mode == 1 {
            focus_value(cx, 2);
            cx.simulate_input(timezone_text);
        }
        if timezone_mode == 2 {
            studio.update_in(cx, |s, w, c| {
                let form = binding_form(s);
                w.focus(form.rows[2].variable_focus().unwrap(), c);
                form.reveal_focus(w, c);
            });
            for _ in 0..3 {
                cx.simulate_keystrokes("space");
                cx.run_until_parked();
            }
        }
        focus_choice(cx, 3);
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), original);
        click(cx, "commit-insert");
        let (inserted, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        assert_eq!(inserted["variables"], original.0["variables"]);
        let step = &inserted["body"][0];
        assert_eq!(step["action"], "date.parse");
        assert_eq!(step["outputs"]["date"], "target_date");
        assert_eq!(
            step["inputs"]["text"],
            json!({"kind":"literal","value":{"type":"Text","value":"  opaque source 0007  "}})
        );
        assert_eq!(
            step["inputs"]["format"],
            json!({"kind":"literal","value":{"type":"Text","value":"  opaque format  "}})
        );
        match timezone_mode {
            0 => assert!(step["inputs"].get("timezone").is_none()),
            1 => assert_eq!(
                step["inputs"]["timezone"],
                json!({"kind":"literal","value":{"type":"Text","value":timezone_text}})
            ),
            _ => assert_eq!(
                step["inputs"]["timezone"],
                json!({"kind":"variable","id":"timezone_input"})
            ),
        }
        assert!(matches!(
            decode(&serde_json::to_vec(&inserted).unwrap()).unwrap(),
            OpenedWorkflow::Editable(_)
        ));
        select(cx, 0);
        // The historical donor already had a dedicated saved Timezone route.
        // This candidate restores only initial authoring, not that saved route.
        assert!(cx.debug_bounds("edit-date-timezone").is_none());
        assert!(cx.debug_bounds("file-edit-0").is_none());
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        let mut expected = original.0;
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
    }
}
