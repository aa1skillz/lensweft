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

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_split_edit_all_refuses_joint_overflow_and_retries_exact_fit_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    const OLD_SOURCE: &str = "  before e\u{301}  ";
    const NEXT_SOURCE: &str = "  second e\u{301}  ";
    const FIT_SOURCE: &str = "  secon e\u{301}  ";
    const OLD_OUTPUT: &str = "a";
    const NEXT_OUTPUT: &str = "long_parts";
    assert_eq!(OLD_SOURCE.len(), NEXT_SOURCE.len());
    assert_eq!(FIT_SOURCE.len() + 1, NEXT_SOURCE.len());

    let (studio, cx) = setup(cx);
    for (locale, message) in [
        (
            Locale::En,
            "This edit would exceed the workflow size limit. Remove some content and try again.",
        ),
        (
            Locale::Vi,
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        ),
    ] {
        let mut seed = json!({
            "schema_version":1,"workflow_id":"split_whole_wire_ui","name":"Synthetic Split",
            "revision":7,"resources":[],"subflows":[],
            "layout":{"positions":{},"groups":[{"id":"padding","name":"p","members":[]}]},
            "variables":[
                {"id":OLD_OUTPUT,"name":"Same","type":"List","scope":"local"},
                {"id":NEXT_OUTPUT,"name":"Same","type":"List","scope":"output"},
                {"id":"separator","name":"Text input","type":"Text","scope":"input"}
            ],
            "body":[{"id":"split","kind":"action","action":"text.split","version":1,
                "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":OLD_SOURCE}},
                    "delimiter":{"kind":"variable","id":"separator"}
                },
                "outputs":{"parts":OLD_OUTPUT}
            }]
        });
        let reopen = |raw: &[u8]| {
            let OpenedWorkflow::Editable(workflow) = decode(raw).unwrap() else {
                panic!("editable saved Split fixture");
            };
            workflow
        };
        let initial = reopen(&serde_json::to_vec(&seed).unwrap())
            .to_bytes()
            .unwrap();
        let canonical: Value = serde_json::from_slice(&initial).unwrap();
        let framing = serde_json::to_vec(&canonical).unwrap().len() - 1;
        let growth = NEXT_OUTPUT.len() - OLD_OUTPUT.len();
        seed["layout"]["groups"][0]["name"] =
            json!("p".repeat(MAX_WORKFLOW_BYTES + 1 - growth - framing));
        let install = |cx: &mut VisualTestContext, raw: &[u8]| {
            let workflow = reopen(raw);
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "Synthetic Split",
                    w,
                    c,
                );
            });
            cx.run_until_parked();
            select(cx, 0);
        };
        install(cx, &serde_json::to_vec(&seed).unwrap());
        let before = snapshot(&studio, cx);
        let projected = |input: &str| {
            let mut wire = before.0.clone();
            wire["revision"] = json!(8);
            wire["body"][0]["inputs"]["text"]["value"]["value"] = json!(input);
            wire["body"][0]["outputs"]["parts"] = json!(NEXT_OUTPUT);
            wire
        };
        // At the cap, the canonical encoder omits its optional terminal newline.
        assert_eq!(
            serde_json::to_vec(&projected(NEXT_SOURCE)).unwrap().len(),
            MAX_WORKFLOW_BYTES + 1
        );
        let staged = |cx: &mut VisualTestContext, source: &str, parts: &str| {
            studio.read_with(cx, |s, app| {
                let form = binding_form(s);
                assert!(form.editing());
                assert_eq!((form.entry.id, form.entry.version), ("text.split", 1));
                let [text, delimiter, output] = form.rows.as_slice() else {
                    panic!("existing whole Split Edit All form");
                };
                assert_eq!(
                    directed(&[text.field, delimiter.field, output.field]),
                    [
                        (&FieldRole::Input, "text"),
                        (&FieldRole::Input, "delimiter"),
                        (&FieldRole::Output, "parts"),
                    ]
                );
                assert_eq!(text.literal().unwrap().read(app).value(), source);
                assert_eq!(delimiter.selected().unwrap().0.as_str(), "separator");
                assert_eq!(output.selected().unwrap().0.as_str(), parts);
            });
        };
        let type_source = |cx: &mut VisualTestContext, text: &str| {
            studio.update_in(cx, |s, w, app| {
                let form = binding_form(s);
                w.focus(&form.rows[0].literal().unwrap().focus_handle(app), app);
                form.reveal_focus(w, app);
                app.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(text);
            cx.run_until_parked();
        };
        click(cx, "edit-all-fields");
        staged(cx, OLD_SOURCE, OLD_OUTPUT);
        type_source(cx, NEXT_SOURCE);
        studio.update_in(cx, |s, w, app| {
            let form = binding_form(s);
            w.focus(&form.rows[2].focus, app);
            form.reveal_focus(w, app);
            app.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        staged(cx, NEXT_SOURCE, NEXT_OUTPUT);
        assert_eq!(snapshot(&studio, cx), before, "staging must not write");

        click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().and_then(|picker| picker.error)),
            Some(message),
            "joint Split Edit All overflow must report the real limit and retain staging"
        );
        staged(cx, NEXT_SOURCE, NEXT_OUTPUT);
        assert_eq!(snapshot(&studio, cx), before);

        type_source(cx, FIT_SOURCE);
        staged(cx, FIT_SOURCE, NEXT_OUTPUT);
        click(cx, "commit-insert");
        let saved = projected(FIT_SOURCE);
        assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
        let raw = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        assert_eq!(raw.len(), MAX_WORKFLOW_BYTES);
        assert_eq!(reopen(&raw).to_bytes().unwrap(), raw);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut prior = before.0;
        prior["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (prior, 0));

        install(cx, &raw);
        assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
        click(cx, "edit-all-fields");
        staged(cx, FIT_SOURCE, NEXT_OUTPUT);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), (saved, 0));
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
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
    assert!(cx.debug_bounds("parse-json-destination").is_some());
    assert!(cx.debug_bounds("parse-json-first-local-name").is_none());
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

#[cfg(debug_assertions)]
#[gpui::test]
fn parse_json_factory_discloses_first_local_staging_and_cancel_leaves_no_orphan(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    let note = "parse-json-first-local-commit-note";
    let name = "parse-json-first-local-name";
    let literal = "  { unresolved authoring input  ";
    for locale in [Locale::En, Locale::Vi] {
        seed_parse_factory(&studio, cx, false, locale);
        let before = snapshot(&studio, cx);
        parse_factory_picker(cx);
        assert!(
            cx.debug_bounds(note).is_some(),
            "first Local needs an explicit commit boundary"
        );
        assert!(cx.debug_bounds(name).is_none());
        cx.simulate_input(literal);
        click(cx, "parse-json-destination");
        assert!(cx.debug_bounds(note).is_some());
        assert!(cx.debug_bounds(name).is_some());
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = binding_form(s);
            let local = form.rows[1].active_local().expect("existing Local mode");
            assert!(local.name.focus_handle(c).is_focused(w));
            assert!(local.name.read(c).value().is_empty());
            assert_eq!(local.declaration.ty, Scalar::Json);
            assert_eq!(local.declaration.scope, Scope::Local);
        });
        assert_eq!(snapshot(&studio, cx), before);

        // Already-declared “Same” names are carried by unrelated Text
        // declarations; even a differently cased claim must not create an ID.
        cx.simulate_input("sAmE");
        click(cx, "commit-insert");
        let refused = Msg::Source(
            "Enter a unique local variable name without control characters.",
            "Nhập tên biến cục bộ duy nhất và không chứa ký tự điều khiển.",
        );
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = binding_form(s);
            let local = form.rows[1].active_local().unwrap();
            assert_eq!(local.name.read(c).value(), "sAmE");
            assert!(local.name.focus_handle(c).is_focused(w));
            assert_eq!(form.rows[0].literal().unwrap().read(c).value(), literal);
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(refused))
            );
        });
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "cancel-insert");
        assert!(cx.debug_bounds(note).is_none());
        assert_eq!(snapshot(&studio, cx), before);

        // Equal wire and revision do not keep a prospective declaration alive
        // after the mounted document session has been replaced.
        parse_factory_picker(cx);
        cx.simulate_input(literal);
        click(cx, "parse-json-destination");
        cx.simulate_input("Retired Local");
        seed_parse_factory(&studio, cx, false, locale);
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            let picker = s.picker.as_ref().unwrap();
            assert_eq!(picker.error, Some(locale.label(Msg::FormStale)));
            assert!(
                !binding_form(s)
                    .inert_insert_pin
                    .as_ref()
                    .unwrap()
                    .matches(s)
            );
        });
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "cancel-insert");

        parse_factory_picker(cx);
        cx.simulate_input(literal);
        click(cx, "parse-json-destination");
        let destination = studio.read_with(cx, |s, c| {
            let local = binding_form(s).rows[1].active_local().unwrap();
            assert!(local.name.read(c).value().is_empty());
            local.declaration.id.as_str().to_owned()
        });
        cx.simulate_input("Parsed payload");
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let (created, depth) = snapshot(&studio, cx);
        assert_eq!(depth, before.1 + 1);
        let variables = created["variables"].as_array().unwrap();
        assert_eq!(
            &variables[..variables.len() - 1],
            before.0["variables"].as_array().unwrap()
        );
        assert_eq!(
            variables.last().unwrap(),
            &json!({"id":destination,"name":"Parsed payload","type":"JSON","scope":"local"})
        );
        assert_eq!(created["body"].as_array().unwrap().len(), 1);
        assert_eq!(created["body"][0]["outputs"]["value"], destination);
        assert_eq!(
            created["body"][0]["inputs"]["text"]["value"]["value"],
            literal
        );
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) =
            lensweft_editor::workflow::decode(&bytes).unwrap()
        else {
            panic!("the inert transaction round-trips in memory");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        let mut old_wire = before.0;
        old_wire["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (old_wire, before.1));

        seed_parse_factory(&studio, cx, true, locale);
        let populated = snapshot(&studio, cx);
        parse_factory_picker(cx);
        assert!(cx.debug_bounds("parse-json-destination").is_some());
        assert!(cx.debug_bounds(note).is_none());
        assert!(cx.debug_bounds(name).is_none());
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), populated);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_parse_json_existing_destination_reports_encoded_capacity_and_retries(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::{
        Command, InsertionSlot,
        workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode},
    };

    let (studio, cx) = setup(cx);
    // These are deliberately opaque Text input, not validated JSON values.
    const FIT: &str = r#"  { "quantity":9007199254740993.0100  "#;
    let overflow = format!("{FIT}\"");
    let small = json!({
        "schema_version":1, "workflow_id":"parse_existing_limit", "name":"Synthetic",
        "revision":7, "resources":[], "subflows":[],
        "layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
        "variables":[{"id":"json_out","name":"Existing JSON","type":"JSON","scope":"output"}],
        "body":[]
    });
    let editable = |wire: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
            panic!("synthetic Parse JSON draft must be editable");
        };
        workflow
    };
    let insert = |source: &str| Command::InsertAction {
        slot: InsertionSlot {
            workflow: Id::new("parse_existing_limit").unwrap(),
            revision: 7,
            scope: Vec::new(),
            left: None,
            right: None,
        },
        node_id: Id::new("read_7").unwrap(),
        action: Action::catalog(
            "data.parse_json",
            1,
            Bindings {
                inputs: [("text".into(), Input::Text(source.to_owned()))].into(),
                outputs: [("value".into(), Id::new("json_out").unwrap())].into(),
            },
        )
        .unwrap(),
    };
    let mut seed_draft = editable(&serde_json::to_vec(&small).unwrap());
    let mut seed_wire: Value = serde_json::from_slice(&seed_draft.to_bytes().unwrap()).unwrap();
    seed_draft.dispatch_with_diagnostic(insert(FIT)).unwrap();
    let projection: Value = serde_json::from_slice(&seed_draft.to_bytes().unwrap()).unwrap();
    let occupied = serde_json::to_vec(&projection).unwrap().len();
    seed_wire["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - occupied));
    let seed = serde_json::to_vec(&seed_wire).unwrap();

    // Use the actual Editor and serializer, not a guessed envelope or a raw
    // literal byte limit, to prove which side of the boundary each input is on.
    let mut proof = editable(&seed);
    let incumbent = proof.to_bytes().unwrap();
    assert_eq!(
        proof.dispatch_with_diagnostic(insert(&overflow)),
        Err(lensweft_editor::workflow::DraftEditError::WireTooLarge)
    );
    assert!(proof.to_bytes().unwrap() == incumbent);
    proof.dispatch_with_diagnostic(insert(FIT)).unwrap();
    let expected = proof.to_bytes().unwrap();
    assert_eq!(expected.len(), MAX_WORKFLOW_BYTES);

    for locale in [Locale::En, Locale::Vi] {
        let workflow = editable(&seed);
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let history = studio.read_with(cx, |s, _| {
            s.document.editable().unwrap().editor().history_state()
        });
        parse_factory_picker(cx);
        cx.simulate_input(&overflow);
        click(cx, "parse-json-destination");
        studio.read_with(cx, |s, c| {
            let form = binding_form(s);
            assert_eq!((form.entry.id, form.entry.version), ("data.parse_json", 1));
            assert!(!form.editing());
            let [source, destination] = form.rows.as_slice() else {
                panic!("canonical saved declaration Insert");
            };
            assert_eq!(source.literal().unwrap().read(c).value(), overflow);
            assert!(source.choices.is_empty() && destination.new_local.is_none());
            assert_eq!(destination.selected().unwrap().0.as_str(), "json_out");
        });
        click(cx, "commit-insert");
        studio.read_with(cx, |s, c| {
            let picker = s
                .picker
                .as_ref()
                .expect("recoverable refusal keeps the form");
            let form = binding_form(s);
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 0);
            assert_eq!(draft.editor().history_state(), history);
            assert!(draft.workflow_bytes() == incumbent);
            assert_eq!(form.rows[0].literal().unwrap().read(c).value(), overflow);
            assert_eq!(form.rows[1].selected().unwrap().0.as_str(), "json_out");
            assert_eq!(
                picker.error,
                Some(locale.label(Msg::Source(
                    "This edit would exceed the workflow size limit. Remove some content and try again.",
                    "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
                ))),
                "{locale:?}: real encoded capacity is not a stale insertion"
            );
        });
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[0].literal().unwrap().focus_handle(c), c);
            form.reveal_focus(w, c);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(FIT);
        click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            assert!(s.picker.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 1);
            let encoded = draft.workflow_bytes();
            assert!(
                encoded == expected,
                "preserve opaque text and original output ID"
            );
            assert!(editable(&encoded).to_bytes().unwrap() == encoded);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), 0);
            assert_eq!(draft.editor().history_state(), history);
            let mut undo: Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
            assert_eq!(undo["revision"], json!(9));
            undo["revision"] = json!(7);
            assert!(undo == seed_wire);
        });
    }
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

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_date_format_insert_keeps_typed_date_and_explicit_locale_modes(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version":1, "workflow_id":"factory_date_format", "name":"Synthetic Date Format",
        "revision":4, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"format_input","name":"Same","type":"Text","scope":"input"},
            {"id":"locale_input","name":"Same","type":"Text","scope":"input"},
            {"id":"wrong_date","name":"Same","type":"Date","scope":"input"},
            {"id":"wrong_dest","name":"Same","type":"Date","scope":"output"},
            {"id":"local_text","name":"Same","type":"Text","scope":"local"},
            {"id":"output_text","name":"Same","type":"Text","scope":"output"}
        ], "body":[]
    });
    let reset = |cx: &mut VisualTestContext, locale| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic Date Format draft is editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Format",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
    };
    let open = |cx: &mut VisualTestContext, library| {
        if library {
            // The preceding select() visits Outline. Replacing the draft
            // resets its cursor, not the selected tab. Use the Actions-tab
            // handler to mount the real Library and restore Search focus.
            studio.update_in(cx, |s, w, c| s.choose_outline(false, w, c));
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let search = s.library_search.focus_handle(c);
                assert!(s.show_panel(Panel::Actions, w) && !s.outline);
                assert!(search.is_rendered(w) && search.is_focused(w));
            });
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("Định dạng ngày");
            cx.run_until_parked();
            let row = cx
                .debug_bounds("library-date.format")
                .expect("localized Date Format Insert must be rendered in Library");
            studio.read_with(cx, |s, c| {
                assert_eq!(s.library_search.value(c), "Định dạng ngày");
                assert!(s.library_results(c).iter().any(|entry| {
                    (entry.id, entry.version) == ("date.format", 1) && entry.can_insert()
                }));
                assert!(s.library_scroll.bounds().contains(&row.center()));
            });
            click(cx, "library-date.format");
        } else {
            cx.simulate_keystrokes("a");
            cx.simulate_input("date.format");
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("picker-date.format").is_some(),
                "Date Format Insert is not offered"
            );
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
    };
    let cycle = |cx: &mut VisualTestContext, index: usize, variable: bool, held_control: bool| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            let row = &form.rows[index];
            let focus = if variable {
                row.variable_focus().unwrap()
            } else {
                &row.focus
            };
            w.focus(focus, c);
            form.reveal_focus(w, c);
        });
        cx.run_until_parked();
        let key = gpui::Keystroke::parse("space").unwrap();
        let state = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let row = &binding_form(s).rows[index];
                (
                    row.text_modes.as_ref().unwrap().mode,
                    row.selected().map(|(id, _)| id.clone()),
                )
            })
        };
        let before = state(cx);
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: key.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        if held_control {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: key.clone(),
                is_held: true,
                prefer_character_input: false,
            });
            cx.run_until_parked();
            assert!(
                state(cx) == before,
                "Date Format choices must stage only on release"
            );
        }
        cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
        cx.run_until_parked();
        assert!(
            state(cx) != before,
            "a completed release must advance the exact choice"
        );
    };
    let opaque_format = "  opaque format 0007  ";
    let opaque_locale = "  opaque locale  ";
    for (kind, locale) in [
        (0, Locale::En),
        (1, Locale::En),
        (2, Locale::En),
        (3, Locale::Vi),
    ] {
        cx.simulate_resize(if kind == 3 {
            size(px(911.), px(640.))
        } else {
            size(px(1320.), px(820.))
        });
        reset(cx, locale);
        let original = snapshot(&studio, cx);
        open(cx, kind == 3);
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert_eq!((form.entry.id, form.entry.version), ("date.format", 1));
            assert!(form.entry.factory_insert_only() && !form.editing());
            assert!(saved_form_fields(form.entry, FormMode::All).is_none());
            let fields: Vec<_> = form.rows.iter().map(|row| row.field).collect();
            assert_eq!(
                directed(&fields),
                [
                    (&FieldRole::Input, "value"),
                    (&FieldRole::Input, "format"),
                    (&FieldRole::Input, "locale"),
                    (&FieldRole::Output, "text"),
                ]
            );
            assert_eq!(fields[0].ty, FieldType::Any);
            assert!(form.rows[0].literal().is_some() && form.rows[0].choices.is_empty());
            assert!(form.rows[2].literal().is_none() && form.rows[2].selected().is_none());
            assert!(form.rows[3].new_local.is_none());
            for (i, expected) in [
                (1, ["format_input", "locale_input"]),
                (2, ["format_input", "locale_input"]),
                (3, ["local_text", "output_text"]),
            ] {
                assert_eq!(
                    form.rows[i]
                        .choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    expected
                );
            }
        });

        if kind == 0 {
            date_add_type(&studio, cx, 0, "2023-02-29");
            date_add_type(&studio, cx, 1, opaque_format);
            date_add_advance(&studio, cx, 3, "local_text");
            click(cx, "commit-insert");
            assert_eq!(snapshot(&studio, cx), original);
            studio.read_with(cx, |s, _| {
                assert!(s.picker.as_ref().unwrap().error.is_some())
            });
        }
        date_add_type(&studio, cx, 0, "2024-02-29");
        if kind == 3 {
            cycle(cx, 1, false, true);
            cycle(cx, 1, true, true);
        } else {
            date_add_type(&studio, cx, 1, opaque_format);
        }
        if kind != 0 {
            cycle(cx, 2, false, true);
        }
        if kind == 2 {
            date_add_type(&studio, cx, 2, opaque_locale);
        }
        if kind == 3 {
            cycle(cx, 2, false, true);
            cycle(cx, 2, true, true);
            cycle(cx, 2, true, true);
        }
        let selected_output = if kind == 0 {
            "local_text"
        } else {
            date_add_advance(&studio, cx, 3, "local_text");
            date_add_advance(&studio, cx, 3, "output_text");
            "output_text"
        };
        assert_eq!(snapshot(&studio, cx), original);
        click(cx, "commit-insert");
        let (inserted, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        assert_eq!(inserted["variables"], original.0["variables"]);
        assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
        let step = &inserted["body"][0];
        assert_eq!(step["action"], "date.format");
        assert_eq!(step["version"], 1);
        assert_eq!(
            step["inputs"]["value"],
            json!({"kind":"literal","value":{"type":"Date","value":"2024-02-29"}})
        );
        assert_eq!(
            step["inputs"]["format"],
            if kind == 3 {
                json!({"kind":"variable","id":"format_input"})
            } else {
                json!({"kind":"literal","value":{"type":"Text","value":opaque_format}})
            }
        );
        match kind {
            0 => assert!(step["inputs"].get("locale").is_none()),
            1 | 2 => assert_eq!(
                step["inputs"]["locale"],
                json!({"kind":"literal","value":{"type":"Text","value":if kind == 1 { "" } else { opaque_locale }}})
            ),
            _ => assert_eq!(
                step["inputs"]["locale"],
                json!({"kind":"variable","id":"locale_input"})
            ),
        }
        assert_eq!(step["outputs"], json!({"text":selected_output}));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("Date Format wire must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        select(cx, 0);
        assert!(
            cx.debug_bounds("file-edit-0").is_none()
                && cx.debug_bounds("edit-all-fields").is_none()
        );
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        let mut expected = original.0;
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
    }

    // Existing test harness rotates only the owner token, so the old mounted
    // controls can be exercised without a native dialog or replacing the bytes.
    cx.simulate_resize(size(px(1320.), px(820.)));
    reset(cx, Locale::En);
    let unchanged = snapshot(&studio, cx);
    open(cx, false);
    date_add_type(&studio, cx, 0, "2024-02-29");
    date_add_type(&studio, cx, 1, opaque_format);
    date_add_advance(&studio, cx, 3, "local_text");
    studio.update(cx, |s, c| {
        s.document_session = Rc::new(());
        c.notify();
    });
    cx.run_until_parked();
    click(cx, "date-format-destination");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            binding_form(s).rows[3].selected().unwrap().0.as_str(),
            "local_text"
        );
    });
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert_eq!(
            picker.error,
            Some(picker.filter.locale.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), unchanged);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), unchanged);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[test]
fn saved_date_parse_format_routes_only_the_exact_typed_format_field() {
    let id = |name| Id::new(name).unwrap();
    let variables = [
        ("first", Scope::Input, Scalar::Text),
        ("wrong_scope", Scope::Local, Scalar::Text),
        ("wrong_type", Scope::Input, Scalar::Date),
        ("out", Scope::Output, Scalar::Date),
    ]
    .map(|(name, scope, ty)| Variable {
        id: id(name),
        name: "Same".into(),
        scope,
        ty,
    });
    let parse = |value| {
        Action::catalog(
            "date.parse",
            1,
            Bindings {
                inputs: [
                    ("text".into(), Input::Text("opaque".into())),
                    ("format".into(), value),
                ]
                .into(),
                outputs: [("date".into(), id("out"))].into(),
            },
        )
        .unwrap()
    };
    let parse_action = parse(Input::Variable(id("first")));
    let (saved, field) =
        crate::saved_date_parse::saved_date_parse_format(&parse_action, &variables).unwrap();
    let [source, canonical, timezone, output] = crate::catalog::date_parse_v1_fields().unwrap();
    assert!(std::ptr::eq(canonical, field));
    assert!(!saved.can_insert() && !saved.factory_insert_only());
    assert!(crate::catalog::binding_entry(&parse_action).is_none());
    assert!(form_fields(saved, FormMode::Insert).is_none());
    assert!(form_fields(saved, FormMode::All).is_none());
    for extra in [source, timezone, output] {
        assert!(form_fields(saved, FormMode::Single(extra)).is_none());
    }
    let lookalike: &'static Field = Box::leak(Box::new(Field {
        role: FieldRole::Input,
        key: "format",
        ty: FieldType::Text,
        required: true,
        choices: lensweft_catalog::Choices::Unspecified,
    }));
    assert!(form_fields(saved, FormMode::Single(lookalike)).is_none());
    assert!(std::ptr::eq(
        form_fields(saved, FormMode::Single(field)).unwrap()[0],
        field
    ));
    for blocked in ["missing", "wrong_scope", "wrong_type"] {
        assert!(
            crate::saved_date_parse::saved_date_parse_format(
                &parse(Input::Variable(id(blocked))),
                &variables
            )
            .is_none()
        );
    }
    let offered = crate::catalog::Filter::default().results("date.parse");
    let picker = offered.iter().find(|row| row.id == "date.parse").unwrap();
    assert!(picker.can_insert() && picker.factory_insert_only());
    assert!(form_fields(picker, FormMode::Single(field)).is_none());
    assert!(form_fields(picker, FormMode::All).is_none());
}

#[cfg(debug_assertions)]
fn complete_saved_date_input_enter(cx: &mut VisualTestContext) {
    // GPUI's simulate_keystrokes dispatches KeyDown only; this control now opens
    // on a real KeyUp. Keep the older mode/focus assertions on a complete press.
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_date_parse_format_switches_modes_and_restores_the_same_keyboard_trigger(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let original_wire = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"saved_date_parse_format","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"source_a","name":"Same","type":"Text","scope":"input"},
            {"id":"format_b","name":"Same","type":"Text","scope":"input"},
            {"id":"no_local","name":"Same","type":"Text","scope":"local"},
            {"id":"no_output","name":"Same","type":"Text","scope":"output"},
            {"id":"no_date","name":"Same","type":"Date","scope":"input"},
            {"id":"date_out","name":"Date result","type":"Date","scope":"output"}
        ],
        "body":[{"id":"step","kind":"action","action":"date.parse","version":1,
            "inputs":{
                "text":{"kind":"variable","id":"source_a"},
                "format":{"kind":"literal","value":{"type":"Text","value":"  original  "}},
                "timezone":{"kind":"literal","value":{"type":"Text","value":""}}
            },"outputs":{"date":"date_out"}}]
    }))
    .unwrap();
    let (studio, cx) = setup(cx);
    let reopen = |cx: &mut VisualTestContext, wire: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
            panic!("the synthetic v1 Date Parse draft must reopen");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Parse",
                w,
                c,
            );
        });
        cx.run_until_parked();
    };
    reopen(cx, &original_wire);
    select(cx, 0);
    let baseline = snapshot(&studio, cx);
    assert_eq!(baseline.1, 0);
    assert!(cx.debug_bounds("edit-date-timezone").is_none());
    assert!(cx.debug_bounds("file-edit-0").is_none());
    assert!(cx.debug_bounds("edit-all-fields").is_none());

    let trigger = "edit-date-parse-format";
    let assert_trigger_focus = |cx: &mut VisualTestContext| {
        assert!(cx.debug_bounds(trigger).is_some());
        cx.update(|window, app| {
            let handle = &studio.read(app).file_focus[1];
            assert!(handle.is_rendered(window) && handle.is_focused(window));
        });
    };
    let stage_reference = |cx: &mut VisualTestContext| {
        click(cx, "ea-text-mode-0");
        studio.read_with(cx, |s, _| {
            let row = &binding_form(s).rows[0];
            assert!(
                row.selected().is_none(),
                "Variable mode does not silently choose"
            );
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["source_a", "format_b"]
            );
        });
        click(cx, "ea-text-variable-0");
        click(cx, "ea-text-variable-0");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                binding_form(s).rows[0].selected().unwrap().0.as_str(),
                "format_b"
            );
        });
    };

    click(cx, trigger);
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), baseline, "same Value is no-op");
    assert_trigger_focus(cx);
    complete_saved_date_input_enter(cx);
    stage_reference(cx);
    assert_eq!(snapshot(&studio, cx), baseline, "selection is only staged");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), baseline, "Cancel changes nothing");
    assert_trigger_focus(cx);

    complete_saved_date_input_enter(cx);
    stage_reference(cx);
    click(cx, "commit-insert");
    let mut referenced = baseline.0.clone();
    referenced["revision"] = json!(8);
    referenced["body"][0]["inputs"]["format"] = json!({"kind":"variable","id":"format_b"});
    assert_eq!(snapshot(&studio, cx), (referenced.clone(), 1));
    assert_trigger_focus(cx);

    complete_saved_date_input_enter(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            binding_form(s).rows[0].selected().unwrap().0.as_str(),
            "format_b"
        );
    });
    click(cx, "ea-text-mode-0");
    studio.update_in(cx, |s, window, app| {
        let form = binding_form(s);
        let input = form.rows[0].literal().unwrap().clone();
        window.focus(&input.focus_handle(app), app);
        form.reveal_focus(window, app);
    });
    cx.simulate_input("  exact 0007  ");
    cx.run_until_parked();
    click(cx, "commit-insert");
    let mut literal = referenced.clone();
    literal["revision"] = json!(9);
    literal["body"][0]["inputs"]["format"] =
        json!({"kind":"literal","value":{"type":"Text","value":"  exact 0007  "}});
    assert_eq!(snapshot(&studio, cx), (literal, 2));
    assert_trigger_focus(cx);

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    referenced["revision"] = json!(10);
    assert_eq!(
        snapshot(&studio, cx),
        (referenced.clone(), 1),
        "one Undo restores the prior mode"
    );

    // Only a synthetic negative: retire the exact document session while the
    // form remains painted. The replacement must not receive its staged edit.
    click(cx, trigger);
    click(cx, "ea-text-mode-0");
    studio.update_in(cx, |s, _, _| {
        s.document_session = Rc::new(());
    });
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (referenced.clone(), 1));
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    let saved = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), referenced);
    reopen(cx, &original_wire);
    assert_eq!(snapshot(&studio, cx), baseline);
    reopen(cx, &saved);
    select(cx, 0);
    assert_eq!(snapshot(&studio, cx), (referenced, 0));
    assert!(cx.debug_bounds(trigger).is_some());
}

#[test]
fn saved_date_parse_source_uses_only_the_exact_canonical_input() {
    use crate::saved_date_parse::{SavedDateParseInput, saved_date_parse_binding};
    let id = |name| Id::new(name).unwrap();
    let variables = [
        ("source", Scope::Input, Scalar::Text),
        ("local", Scope::Local, Scalar::Text),
        ("output_text", Scope::Output, Scalar::Text),
        ("input_date", Scope::Input, Scalar::Date),
        ("out", Scope::Output, Scalar::Date),
    ]
    .map(|(name, scope, ty)| Variable {
        id: id(name),
        name: "Same".into(),
        scope,
        ty,
    });
    let parse = |source| {
        Action::catalog(
            "date.parse",
            1,
            Bindings {
                inputs: [
                    ("text".into(), source),
                    ("format".into(), Input::Text("opaque".into())),
                ]
                .into(),
                outputs: [("date".into(), id("out"))].into(),
            },
        )
        .unwrap()
    };
    let action = parse(Input::Variable(id("source")));
    let route = |action: &Action, variables: &[Variable]| {
        saved_date_parse_binding(action, variables, SavedDateParseInput::Source)
    };
    let (saved, field) = route(&action, &variables).unwrap();
    let [source, format, timezone, destination] = crate::catalog::date_parse_v1_fields().unwrap();
    assert!(std::ptr::eq(source, field));
    assert!(!saved.can_insert() && !saved.factory_insert_only());
    assert!(crate::catalog::binding_entry(&action).is_none());
    assert!(form_fields(saved, FormMode::Insert).is_none());
    assert!(form_fields(saved, FormMode::All).is_none());
    for sibling in [format, timezone, destination] {
        assert!(form_fields(saved, FormMode::Single(sibling)).is_none());
    }
    let (format_proxy, _) =
        crate::saved_date_parse::saved_date_parse_format(&action, &variables).unwrap();
    assert!(!std::ptr::eq(saved, format_proxy));
    assert!(form_fields(format_proxy, FormMode::Single(field)).is_none());
    assert!(std::ptr::eq(
        form_fields(saved, FormMode::Single(field)).unwrap()[0],
        field
    ));
    let picker = crate::catalog::Filter::default().results("date.parse");
    let roster = picker.iter().find(|row| row.id == "date.parse").unwrap();
    assert!(form_fields(roster, FormMode::Single(field)).is_none());
    for blocked in ["missing", "local", "output_text", "input_date", "out"] {
        assert!(route(&parse(Input::Variable(id(blocked))), &variables).is_none());
    }
    let mut duplicate = variables.to_vec();
    duplicate.push(variables[0].clone());
    assert!(route(&action, &duplicate).is_none());
    assert!(route(&parse(Input::Text(String::new())), &variables).is_some());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_date_parse_source_rebind_keeps_format_timezone_and_destination(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let original_wire = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"saved_date_parse_source","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"text_a","name":"Same","type":"Text","scope":"input"},
            {"id":"text_b","name":"Same","type":"Text","scope":"input"},
            {"id":"local_text","name":"Same","type":"Text","scope":"local"},
            {"id":"output_text","name":"Same","type":"Text","scope":"output"},
            {"id":"input_date","name":"Same","type":"Date","scope":"input"},
            {"id":"out","name":"Same","type":"Date","scope":"output"}
        ],
        "body":[{"id":"step","kind":"action","action":"date.parse","version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"  source 0007  "}},
                "format":{"kind":"literal","value":{"type":"Text","value":"  unchanged  "}},
                "timezone":{"kind":"literal","value":{"type":"Text","value":""}}
            },"outputs":{"date":"out"}}]
    }))
    .unwrap();
    let (studio, cx) = setup(cx);
    let reopen = |cx: &mut VisualTestContext, wire: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
            panic!("the synthetic v1 Date Parse draft must reopen");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Parse",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    reopen(cx, &original_wire);
    let baseline = snapshot(&studio, cx);
    assert_eq!(baseline.1, 0);
    let trigger = "edit-date-parse-source";
    assert!(cx.debug_bounds("edit-date-parse-format").is_some());
    for outside_scope in [
        "saved-date-parse-destination-passive",
        "edit-date-parse-destination",
        "edit-date-parse-timezone",
        "edit-date-timezone",
        "edit-all-fields",
    ] {
        assert!(cx.debug_bounds(outside_scope).is_none(), "{outside_scope}");
    }
    click(cx, trigger);
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        baseline,
        "same opaque Source is a no-op"
    );
    cx.update(|window, app| {
        let handle = &studio.read(app).file_focus[0];
        assert!(handle.is_rendered(window) && handle.is_focused(window));
    });

    let stage_second = |cx: &mut VisualTestContext| {
        click(cx, "ea-text-mode-0");
        studio.read_with(cx, |s, _| {
            let [row] = binding_form(s).rows.as_slice() else {
                panic!("only Source is editable in the modal");
            };
            assert_eq!(
                (&row.field.role, row.field.key),
                (&FieldRole::Input, "text")
            );
            assert!(row.selected().is_none() && row.new_local.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["text_a", "text_b"]
            );
        });
        click(cx, "ea-text-variable-0");
        click(cx, "ea-text-variable-0");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                binding_form(s).rows[0].selected().unwrap().0.as_str(),
                "text_b"
            );
        });
    };
    complete_saved_date_input_enter(cx);
    stage_second(cx);
    assert_eq!(snapshot(&studio, cx), baseline);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), baseline, "Cancel publishes nothing");

    click(cx, trigger);
    stage_second(cx);
    click(cx, "commit-insert");
    let mut expected = baseline.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["text"] = json!({"kind":"variable","id":"text_b"});
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 1));
    cx.update(|window, app| {
        let handle = &studio.read(app).file_focus[0];
        assert!(handle.is_rendered(window) && handle.is_focused(window));
    });
    let saved = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), expected);

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut restored = baseline.0.clone();
    restored["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (restored, 0));
    reopen(cx, &saved);
    assert_eq!(snapshot(&studio, cx), (expected, 0));
    assert!(cx.debug_bounds(trigger).is_some());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_map_columns_insert_keeps_same_key_rows_and_has_no_saved_authority(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let seed = json!({
        "schema_version":1, "workflow_id":"factory_map", "name":"Factory Map",
        "revision":3, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"table_a","name":"Same","type":"DataTable","scope":"input"},
            {"id":"table_b","name":"Same","type":"DataTable","scope":"input"},
            {"id":"mapping_a","name":"Same","type":"Record","scope":"input"},
            {"id":"mapping_b","name":"Same","type":"Record","scope":"input"},
            {"id":"mapping_local","name":"Same","type":"Record","scope":"local"},
            {"id":"table_local","name":"Same","type":"DataTable","scope":"local"},
            {"id":"table_output","name":"Same","type":"DataTable","scope":"output"}
        ], "body":[]
    });
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("synthetic v1 Map Columns workflow");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Factory Map",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
    });
    cx.run_until_parked();

    let open_form = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("a");
        cx.simulate_input("data.map_columns");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    };
    let original = snapshot(&studio, cx);
    open_form(cx);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert!(form.entry.factory_insert_only() && !form.editing());
        let rows: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&rows),
            [
                (&FieldRole::Input, "table"),
                (&FieldRole::Input, "mapping"),
                (&FieldRole::Output, "table"),
            ]
        );
        assert!(
            form.rows
                .iter()
                .all(|row| row.input.is_none() && row.new_local.is_none())
        );
        let choices = |i: usize| {
            form.rows[i]
                .choices
                .iter()
                .map(|(id, label)| (id.as_str(), label.as_str()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            choices(0),
            [("table_a", "Same · table_a"), ("table_b", "Same · table_b")]
        );
        assert_eq!(
            choices(1),
            [
                ("mapping_a", "Same · mapping_a"),
                ("mapping_b", "Same · mapping_b")
            ]
        );
        assert_eq!(
            choices(2),
            [
                ("table_local", "Same · table_local"),
                ("table_output", "Same · table_output")
            ]
        );
    });
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, "map-insert-table-input");
    click(cx, "cancel-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    assert_eq!(snapshot(&studio, cx), original);
    open_form(cx);
    for (index, selector) in [
        "map-insert-table-input",
        "map-insert-mapping-input",
        "map-insert-table-destination",
    ]
    .into_iter()
    .enumerate()
    {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[index].focus, c);
            form.reveal_focus(w, c);
        });
        cx.run_until_parked();
        click(cx, selector);
        click(cx, selector);
    }
    click(cx, "commit-insert");
    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], original.0["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let step = &inserted["body"][0];
    assert_eq!(step["action"], "data.map_columns");
    assert_eq!(step["version"], 1);
    assert_eq!(
        step["inputs"],
        json!({
            "table":{"kind":"variable","id":"table_b"},
            "mapping":{"kind":"variable","id":"mapping_b"}
        })
    );
    assert_eq!(step["outputs"], json!({"table":"table_output"}));
    let saved = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), inserted);
    let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
        panic!("the exact authored Map workflow reopens from memory")
    };
    select(cx, 0);
    assert!(cx.debug_bounds("edit-map-columns-table").is_none());
    // The saved Mapping Single has its own presentation; the Insert entry still cannot edit.
    assert!(cx.debug_bounds("edit-map-columns-mapping").is_some());
    assert!(cx.debug_bounds("edit-map-columns-destination").is_some());
    let insert = Filter::default()
        .results("data.map_columns")
        .into_iter()
        .find(|entry| entry.id == "data.map_columns" && entry.version == 1)
        .unwrap();
    let [source, mapping, destination] = crate::catalog::map_columns_v1_fields().unwrap();
    assert!(insert.factory_insert_only());
    for field in [source, mapping, destination] {
        assert!(saved_form_fields(insert, FormMode::Single(field)).is_none());
    }
    assert!(saved_form_fields(insert, FormMode::All).is_none());
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(!portable_draft::eligible(draft.document()));
        assert!(!portable_split_draft::eligible(draft.document()));
    });
    assert!(cx.debug_bounds("file-edit-0").is_none());
    assert!(cx.debug_bounds("edit-all-fields").is_none());

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = original.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(reopened))),
            "Factory Map",
            w,
            c,
        );
    });
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), (inserted, 0));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_map_columns_edits_only_the_pinned_existing_table_destination(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let original = json!({
        "schema_version":1, "workflow_id":"saved_map", "name":"Synthetic",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Same","type":"DataTable","scope":"input"},
            {"id":"mapping","name":"Same","type":"Record","scope":"input"},
            {"id":"old_table","name":"Same","type":"DataTable","scope":"local"},
            {"id":"new_table","name":"Same","type":"DataTable","scope":"output"},
            {"id":"other_output","name":"Same","type":"Text","scope":"output"}
        ],
        "body":[{"id":"step","kind":"action","action":"data.map_columns","version":1,
            "inputs":{"table":{"kind":"variable","id":"source"},
                      "mapping":{"kind":"variable","id":"mapping"}},
            "outputs":{"table":"old_table"}}]
    });
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let reopen = |cx: &mut VisualTestContext, wire: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
            panic!("synthetic Map workflow must reopen from memory");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::En;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Map Columns",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    reopen(cx, &serde_json::to_vec(&original).unwrap());
    let baseline = snapshot(&studio, cx);
    assert_eq!(baseline.1, 0);
    let trigger = "edit-map-columns-destination";
    let choice = "map-saved-table-destination";
    assert!(cx.debug_bounds("edit-map-columns-table").is_none());
    assert!(cx.debug_bounds("edit-map-columns-mapping").is_none());
    assert!(cx.debug_bounds("file-edit-0").is_none());
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    let assert_trigger_focus = |cx: &mut VisualTestContext| {
        cx.update(|window, app| {
            let handle = &studio.read(app).file_focus[0];
            assert!(handle.is_rendered(window) && handle.is_focused(window));
        });
    };

    click(cx, trigger);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let (entry, destination) = saved_map_destination::current(draft).unwrap();
        let [source, mapping, _] = crate::catalog::map_columns_v1_fields().unwrap();
        assert!(!std::ptr::eq(source, destination));
        assert_eq!(source.key, destination.key);
        assert!(saved_form_fields(entry, FormMode::Single(source)).is_none());
        assert!(saved_form_fields(entry, FormMode::Single(mapping)).is_none());
        let detached = Box::leak(Box::new(Field {
            role: FieldRole::Output,
            key: "table",
            ty: FieldType::DataTable,
            required: true,
            choices: lensweft_catalog::Choices::Unspecified,
        }));
        assert!(saved_form_fields(entry, FormMode::Single(detached)).is_none());
        assert!(saved_form_fields(entry, FormMode::All).is_none());
        assert!(saved_form_fields(entry, FormMode::Insert).is_none());
        let form = binding_form(s);
        assert!(form.saved_field_pin.is_some());
        let [row] = form.rows.as_slice() else {
            panic!("one destination row");
        };
        assert!(std::ptr::eq(row.field, destination));
        assert!(row.input.is_none() && row.new_local.is_none());
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, label)| (id.as_str(), label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("old_table", "Same · old_table"),
                ("new_table", "Same · new_table")
            ],
        );
        assert_eq!(row.selected().unwrap().0.as_str(), "old_table");
    });
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        baseline,
        "same destination is a no-op"
    );
    assert_trigger_focus(cx);

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    click(cx, choice);
    assert!(cx.debug_bounds("map-saved-table-scope").is_some());
    assert_eq!(snapshot(&studio, cx), baseline, "no implicit Apply");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(
        snapshot(&studio, cx),
        baseline,
        "Cancel preserves wire/history"
    );
    assert_trigger_focus(cx);

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    click(cx, choice);
    studio.update_in(cx, |s, _, _| s.document_session = Rc::new(()));
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        baseline,
        "a stale session cannot apply"
    );
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    click(cx, trigger);
    click(cx, choice);
    click(cx, "commit-insert");
    let mut edited = baseline.0.clone();
    edited["revision"] = json!(8);
    edited["body"][0]["outputs"]["table"] = json!("new_table");
    assert_eq!(snapshot(&studio, cx), (edited.clone(), 1));
    assert_trigger_focus(cx);
    let saved = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = baseline.0;
    undone["revision"] = json!(9);
    assert_eq!(
        snapshot(&studio, cx),
        (undone, 0),
        "one Undo restores just the old destination"
    );
    reopen(cx, &saved);
    assert_eq!(snapshot(&studio, cx), (edited, 0));
    assert!(cx.debug_bounds(trigger).is_some());

    let mut no_alternative = original;
    no_alternative["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|row| row["id"] != "new_table");
    reopen(cx, &serde_json::to_vec(&no_alternative).unwrap());
    assert!(
        cx.debug_bounds(trigger).is_none(),
        "no editable alternative"
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn notify_picker_authors_only_two_text_fields_with_roundtrip_and_undo(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version": 1, "workflow_id": "notify_factory", "name": "Synthetic notification",
        "revision": 3, "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id":"text_a", "name":"Same", "type":"Text", "scope":"input"},
            {"id":"text_b", "name":"Same", "type":"Text", "scope":"input"},
            {"id":"not_input", "name":"Same", "type":"Text", "scope":"local"}
        ], "body":[]
    });
    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(flow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic authoring fixture");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(flow))),
                "Notification authoring",
                w,
                c,
            );
            s.locale = locale;
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        let open = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("a");
            cx.simulate_input(if locale == Locale::En {
                "system.notify"
            } else {
                "hien thong bao"
            });
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        };
        open(cx);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);
        open(cx);
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.entry.factory_insert_only() && !form.editing());
            assert!(form_fields(form.entry, FormMode::All).is_none());
            assert!(form_fields(form.entry, FormMode::Single(form.rows[0].field)).is_none());
            assert!(form_fields(form.entry, FormMode::Single(form.rows[1].field)).is_none());
            let fields: Vec<_> = form.rows.iter().map(|row| row.field).collect();
            assert_eq!(
                directed(&fields),
                [(&FieldRole::Input, "title"), (&FieldRole::Input, "message")]
            );
            for row in &form.rows {
                assert!(row.new_local.is_none());
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["text_a", "text_b"]
                );
            }
        });
        let title = "  Synthetic title Đơn 0007  ";
        let message = "  Synthetic message; never sent  ";
        for (index, value) in [(0, title), (1, message)] {
            studio.update_in(cx, |s, w, c| {
                let f = binding_form(s);
                w.focus(&f.rows[index].literal().unwrap().focus_handle(c), c);
                f.reveal_focus(w, c);
            });
            cx.simulate_input(value);
        }
        let reference = locale == Locale::Vi;
        if reference {
            click(cx, "ea-text-mode-1");
            click(cx, "ea-text-variable-1");
            click(cx, "ea-text-variable-1");
        }
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let (wire, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        assert_eq!(wire["variables"], fixture["variables"]);
        assert_eq!(wire["resources"], fixture["resources"]);
        let step = &wire["body"][0];
        assert_eq!(step["action"], "system.notify");
        assert_eq!(step["version"], 1);
        assert_eq!(
            step["inputs"]["title"],
            json!({"kind":"literal","value":{"type":"Text","value":title}})
        );
        assert_eq!(
            step["inputs"]["message"],
            if reference {
                json!({"kind":"variable","id":"text_b"})
            } else {
                json!({"kind":"literal","value":{"type":"Text","value":message}})
            }
        );
        assert!(
            step.get("outputs")
                .is_none_or(|v| v.as_object().is_some_and(|m| m.is_empty()))
        );
        let raw = serde_json::to_vec(&wire).unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&raw).unwrap() else {
            panic!("exact reopen")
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
        let mut expected = before.0;
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_date_parse_edits_only_an_existing_writable_date_destination(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let wire = json!({
        "schema_version":1,"workflow_id":"saved_date_parse_destination","name":"Synthetic",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"text_in","name":"Same","type":"Text","scope":"input"},
            {"id":"out_a","name":"Same","type":"Date","scope":"local"},
            {"id":"out_b","name":"Same","type":"Date","scope":"output"},
            {"id":"wrong_date","name":"Same","type":"Date","scope":"input"},
            {"id":"wrong_text","name":"Same","type":"Text","scope":"output"}
        ],
        "body":[{"id":"step","kind":"action","action":"date.parse","version":1,
            "inputs":{
                "text":{"kind":"variable","id":"text_in"},
                "format":{"kind":"literal","value":{"type":"Text","value":"  unchanged  "}},
                "timezone":{"kind":"literal","value":{"type":"Text","value":""}}
            },"outputs":{"date":"out_a"}}]
    });
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let reopen = |cx: &mut VisualTestContext, bytes: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
            panic!("synthetic Date Parse workflow must reopen from memory");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Parse",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    let trigger = "edit-date-parse-destination";
    let choice = "date-parse-saved-destination";
    let mut singleton = wire.clone();
    singleton["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|row| row["id"] != "out_b");
    reopen(cx, &serde_json::to_vec(&singleton).unwrap());
    assert!(cx.debug_bounds("edit-date-parse-format").is_some());
    assert!(
        cx.debug_bounds(trigger).is_none(),
        "one eligible Date is not a choice"
    );

    reopen(cx, &serde_json::to_vec(&wire).unwrap());
    let before = snapshot(&studio, cx);
    assert_eq!(before.1, 0);
    assert!(
        cx.debug_bounds(trigger).is_some(),
        "saved Date Parse must offer its exact writable alternative"
    );
    for existing in ["edit-date-parse-source", "edit-date-parse-format"] {
        assert!(cx.debug_bounds(existing).is_some());
    }
    for excluded in [
        "edit-date-parse-timezone",
        "edit-date-timezone",
        "edit-all-fields",
    ] {
        assert!(cx.debug_bounds(excluded).is_none());
    }
    let selected = |cx: &mut VisualTestContext, id| {
        studio.read_with(cx, |s, _| {
            assert_eq!(binding_form(s).rows[0].selected().unwrap().0.as_str(), id)
        })
    };
    let restored_focus = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let focus = &studio.read(app).file_focus[2];
            assert!(focus.is_rendered(w) && focus.is_focused(w));
        });
    };
    click(cx, trigger);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        let [row] = form.rows.as_slice() else {
            panic!("only one canonical Date destination row");
        };
        let [source, format, timezone, date] = crate::catalog::date_parse_v1_fields().unwrap();
        assert!(std::ptr::eq(date, row.field));
        assert!(form.saved_field_pin.is_some());
        assert!(row.input.is_none() && row.new_local.is_none());
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["out_a", "out_b"]
        );
        for sibling in [source, format, timezone] {
            assert!(saved_form_fields(form.entry, FormMode::Single(sibling)).is_none());
        }
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        assert!(saved_form_fields(form.entry, FormMode::Insert).is_none());
    });
    selected(cx, "out_a");
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "unchanged destination is a no-op"
    );
    restored_focus(cx);
    click(cx, trigger);
    cx.update(|w, app| {
        let row = &binding_form(studio.read(app)).rows[0];
        assert!(row.focus.is_rendered(w) && row.focus.is_focused(w));
    });
    let keystroke = gpui::Keystroke::parse("space").unwrap();
    for is_held in [false, true, true] {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        selected(cx, "out_a");
        assert_eq!(snapshot(&studio, cx), before);
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    cx.run_until_parked();
    selected(cx, "out_b");
    assert_eq!(snapshot(&studio, cx), before, "release stages only");
    click(cx, choice);
    selected(cx, "out_a");
    click(cx, choice);
    selected(cx, "out_b");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), before, "Cancel publishes nothing");
    restored_focus(cx);

    click(cx, trigger);
    click(cx, choice);
    studio.update_in(cx, |s, _, _| s.document_session = Rc::new(()));
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "retired session cannot apply"
    );
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();

    click(cx, trigger);
    click(cx, choice);
    click(cx, "commit-insert");
    let mut edited = before.0.clone();
    edited["revision"] = json!(8);
    edited["body"][0]["outputs"]["date"] = json!("out_b");
    assert_eq!(snapshot(&studio, cx), (edited.clone(), 1));
    restored_focus(cx);
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, 0));
    reopen(cx, &bytes);
    assert_eq!(snapshot(&studio, cx), (edited, 0));
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[gpui::test]
fn saved_read_text_encoding_keeps_input_identity_during_value_preview(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1, "workflow_id":"saved_encoding_modes", "name":"Synthetic",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"path_ref","name":"Path","type":"FilePath","scope":"input"},
            {"id":"encoding_a","name":"Encoding","type":"Text","scope":"input"},
            {"id":"wrong_scope","name":"Encoding","type":"Text","scope":"local"},
            {"id":"encoding_b","name":"Encoding","type":"Text","scope":"input"},
            {"id":"wrong_scalar","name":"Encoding","type":"Boolean","scope":"input"},
            {"id":"body_text","name":"Read text","type":"Text","scope":"output"}
        ],
        "body":[{"id":"read","kind":"action","action":"file.read_text","version":1,
            "inputs":{"path":{"kind":"variable","id":"path_ref"},"encoding":{"kind":"variable","id":"encoding_b"}},
            "outputs":{"text":"body_text"}}]
    });
    let mount = |cx: &mut VisualTestContext, value: &Value| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(value).unwrap()).unwrap()
        else {
            panic!("the saved Read Text workflow must reopen exactly");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        select(cx, 0);
    };
    let selected = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let [row] = binding_form(s).rows.as_slice() else {
                panic!("expected only saved Encoding properties");
            };
            assert_eq!(row.field.key, "encoding");
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["encoding_a", "encoding_b"]
            );
            row.selected().map(|(id, _)| id.as_str().to_owned())
        })
    };
    // Focus the real mounted control shared by both variants, then send a
    // public keyboard event; do not rely on a candidate-only debug selector.
    let toggle = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let focus = binding_form(studio.read(app)).rows[0].focus.clone();
            assert!(focus.is_rendered(w));
            w.focus(&focus, app);
        });
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
    };
    mount(cx, &wire);
    let before = snapshot(&studio, cx);
    click(cx, "file-edit-1");
    assert_eq!(selected(cx).as_deref(), Some("encoding_b"));
    toggle(cx);
    assert_eq!(selected(cx), None);
    cx.update(|w, app| {
        let input = binding_form(studio.read(app)).rows[0]
            .literal()
            .unwrap()
            .focus_handle(app);
        assert!(input.is_rendered(w));
        w.focus(&input, app);
    });
    cx.simulate_input("UTF-16LE");
    toggle(cx);
    assert_eq!(
        selected(cx).as_deref(),
        Some("encoding_b"),
        "leaving a literal preview must not silently stage a different existing encoding ID"
    );
    toggle(cx);
    studio.read_with(cx, |s, app| {
        assert_eq!(
            binding_form(s).rows[0].literal().unwrap().read(app).value(),
            "UTF-16LE"
        );
    });
    toggle(cx);
    assert_eq!(selected(cx).as_deref(), Some("encoding_b"));
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, "file-edit-1");
    click(cx, "ea-text-variable-0");
    assert_eq!(selected(cx).as_deref(), Some("encoding_a"));
    click(cx, "commit-insert");
    let rebound = snapshot(&studio, cx);
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["encoding"] = json!({"kind":"variable","id":"encoding_a"});
    assert_eq!(rebound, (expected, before.1 + 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let undone = snapshot(&studio, cx);
    let mut restored = before.0.clone();
    restored["revision"] = undone.0["revision"].clone();
    assert_eq!(undone, (restored, before.1));

    // An explicit blank Value still omits this optional field; untouched
    // FilePath and output bindings remain the same. No new encoding tokens.
    click(cx, "file-edit-1");
    toggle(cx);
    click(cx, "commit-insert");
    let omitted = snapshot(&studio, cx);
    let mut expected = undone.0;
    expected["revision"] = omitted.0["revision"].clone();
    assert!(
        expected["body"][0]["inputs"]
            .as_object_mut()
            .unwrap()
            .remove("encoding")
            .is_some()
    );
    assert_eq!(omitted, (expected, before.1 + 1));
    mount(cx, &rebound.0);
    click(cx, "file-edit-1");
    assert_eq!(selected(cx).as_deref(), Some("encoding_a"));
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), (rebound.0, 0));
    mount(cx, &omitted.0);
    click(cx, "file-edit-1");
    assert_eq!(selected(cx), None);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), (omitted.0, 0));
}

#[gpui::test]
fn saved_read_text_encoding_literal_capacity_is_not_stale_and_keeps_retry_focus(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let large_encoding = "x".repeat(80);
    let mut seed = json!({
        "schema_version":1,"workflow_id":"read_text_capacity","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
        "variables":[
            {"id":"path_a","name":"Path","type":"FilePath","scope":"input"},
            {"id":"saved_text","name":"Result","type":"Text","scope":"output"}
        ],
        "body":[{"id":"read","kind":"action","action":"file.read_text","version":1,
            "inputs":{
                "path":{"kind":"variable","id":"path_a"},
                "encoding":{"kind":"literal","value":{"type":"Text","value":"aa"}}
            },
            "outputs":{"text":"saved_text"}}]
    });
    let compact_frame = serde_json::to_vec(&seed).unwrap().len();
    seed["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - compact_frame - 2));
    let encoding = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let mut over_budget = seed.clone();
    over_budget["revision"] = json!(8);
    over_budget["body"][0]["inputs"]["encoding"] = encoding(&large_encoding);
    assert!(serde_json::to_vec(&over_budget).unwrap().len() > MAX_WORKFLOW_BYTES);
    drop(over_budget);

    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("the near-limit workflow must remain editable");
    };
    let before_bytes = draft.to_bytes().unwrap();
    assert_eq!(before_bytes.len(), MAX_WORKFLOW_BYTES - 1);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(draft))),
            "Synthetic",
            w,
            c,
        );
        s.locale = Locale::Vi;
        w.focus(&s.search_trigger, c);
    });
    select(cx, 0);
    let before = snapshot(&studio, cx);
    let history = studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().editor().history_state()
    });
    click(cx, "file-edit-1");
    cx.update(|w, app| {
        let [row] = binding_form(studio.read(app)).rows.as_slice() else {
            panic!("expected exact saved Read Text Encoding Single");
        };
        assert_eq!(
            (&row.field.role, row.field.key),
            (&FieldRole::Input, "encoding")
        );
        let focus = row.literal().unwrap().focus_handle(app);
        assert!(focus.is_rendered(w));
        w.focus(&focus, app);
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(&large_encoding);
    cx.run_until_parked();
    assert!(snapshot(&studio, cx) == before);
    click(cx, "commit-insert");
    assert!(
        snapshot(&studio, cx) == before,
        "no revision or Undo on refusal"
    );
    cx.update(|w, app| {
        let s = studio.read(app);
        let document = s.document.editable().unwrap();
        assert_eq!(document.editor().history_state(), history);
        assert!(document.workflow_bytes() == before_bytes);
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some("Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại."),
            "only the Encoder's size limit refused this valid Encoding"
        );
        let [row] = binding_form(s).rows.as_slice() else { unreachable!() };
        let literal = row.literal().unwrap();
        assert!(literal.focus_handle(app).is_focused(w));
        assert_eq!(literal.read(app).value(), large_encoding);
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("bb");
    cx.run_until_parked();
    assert!(snapshot(&studio, cx) == before);
    click(cx, "commit-insert");
    let (saved, depth) = snapshot(&studio, cx);
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["encoding"] = encoding("bb");
    assert!(saved == expected, "only the saved Encoding should change");
    assert_eq!(depth, before.1 + 1);
    let saved_bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&saved_bytes).unwrap() else {
        panic!("the fitting edit must reopen");
    };
    assert!(reopened.to_bytes().unwrap() == saved_bytes);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (restored, depth) = snapshot(&studio, cx);
    expected = before.0;
    expected["revision"] = json!(9);
    assert!(
        restored == expected,
        "one Undo restores the previous Encoding"
    );
    assert_eq!(depth, before.1);
}

#[gpui::test]
fn saved_read_text_output_capacity_keeps_retry_focus(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let long_id = format!("choice_{}", "x".repeat(80));
    let mut seed = json!({
        "schema_version":1,"workflow_id":"file_reference_capacity","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
        "variables":[
            {"id":"path_a","name":"Source","type":"FilePath","scope":"input"},
            {"id":"dest_a","name":"Result","type":"Text","scope":"local"},
            {"id":long_id,"name":"Result","type":"Text","scope":"output"},
            {"id":"dest_b","name":"Result","type":"Text","scope":"output"},
            {"id":"dest_input","name":"Result","type":"Text","scope":"input"},
            {"id":"dest_bool","name":"Result","type":"Boolean","scope":"output"}
        ],
        "body":[{"id":"file","kind":"action","action":"file.read_text","version":1,
            "inputs":{"path":{"kind":"variable","id":"path_a"},
                      "encoding":{"kind":"literal","value":{"type":"Text","value":"utf-8"}}},
            "outputs":{"text":"dest_a"}}]
    });
    let compact_frame = serde_json::to_vec(&seed).unwrap().len();
    seed["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - compact_frame - 2));
    let OpenedWorkflow::Editable(mut draft) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("the near-limit Read Text fixture is valid workflow data");
    };
    let before_bytes = draft.to_bytes().unwrap();
    assert_eq!(before_bytes.len(), MAX_WORKFLOW_BYTES - 1);
    let history = draft.editor().history_state();

    // Stock and candidate must share this exact typed Editor refusal; exercise
    // the newly preserved reason through the actual Properties row below.
    assert_eq!(
        draft.dispatch_with_diagnostic(lensweft_editor::Command::SetBinding {
            workflow: Id::new("file_reference_capacity").unwrap(),
            revision: 7,
            node_id: Id::new("file").unwrap(),
            binding: Binding::Field {
                action: "file.read_text".into(),
                version: 1,
                change: Change::Output {
                    key: "text".into(),
                    value: Some(Id::new(&long_id).unwrap()),
                },
            },
        }),
        Err(DraftEditError::WireTooLarge)
    );
    assert!(draft.to_bytes().unwrap() == before_bytes);
    assert_eq!(draft.editor().history_state(), history);
    assert_eq!(draft.editor().undo_depth(), 0);

    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(draft))),
            "Synthetic",
            w,
            c,
        );
        s.locale = Locale::En;
        w.focus(&s.search_trigger, c);
    });
    select(cx, 0);
    let before = snapshot(&studio, cx);
    click(cx, "file-edit-2");
    cx.update(|window, app| {
        let [row] = binding_form(studio.read(app)).rows.as_slice() else {
            panic!("only the existing Read Text destination is mounted");
        };
        assert_eq!(
            (&row.field.role, row.field.key),
            (&FieldRole::Output, "text")
        );
        assert_eq!(row.selected().unwrap().0.as_str(), "dest_a");
        assert!(row.input.is_none() && row.new_local.is_none());
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["dest_a", long_id.as_str(), "dest_b"]
        );
        assert!(row.focus.is_rendered(window));
        let focus = row.focus.clone();
        window.focus(&focus, app);
    });
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    assert!(snapshot(&studio, cx) == before);
    click(cx, "commit-insert");
    assert!(
        snapshot(&studio, cx) == before,
        "failed retry never changed the draft"
    );
    cx.update(|window, app| {
        let s = studio.read(app);
        let draft = s.document.editable().unwrap();
        assert!(draft.workflow_bytes() == before_bytes);
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(
                "This edit would exceed the workflow size limit. Remove some content and try again."
            ),
            "the previous-length draft stayed valid; this wasn't stale"
        );
        let row = &binding_form(s).rows[0];
        assert_eq!(row.selected().unwrap().0.as_str(), long_id);
        assert!(row.focus.is_rendered(window) && row.focus.is_focused(window));
    });

    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    assert!(snapshot(&studio, cx) == before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["text"] = json!("dest_b");
    let (saved, depth) = snapshot(&studio, cx);
    assert!(saved == expected, "the Path and Encoding remain exact");
    assert_eq!(depth, before.1 + 1);
    let saved_wire = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&saved_wire).unwrap() else {
        panic!("the fitting destination must reopen from memory");
    };
    assert!(reopened.to_bytes().unwrap() == saved_wire);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut original = before.0;
    original["revision"] = json!(9);
    assert!(
        undone == original,
        "one Undo restores the exact old binding"
    );
    assert_eq!(depth, before.1);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_format_insert_only_preserves_stable_ids_and_saved_read_only_properties(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1, "workflow_id":"factory_format", "name":"Factory Format",
        "revision":3, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"template","name":"Same","type":"Text","scope":"input"},
            {"id":"record_a","name":"Same","type":"Record","scope":"input"},
            {"id":"record_b","name":"Same","type":"Record","scope":"input"},
            {"id":"record_local","name":"Same","type":"Record","scope":"local"},
            {"id":"text_local","name":"Same","type":"Text","scope":"local"},
            {"id":"text_output","name":"Same","type":"Text","scope":"output"}
        ], "body":[]
    });
    let load = |cx: &mut VisualTestContext, fixture: &Value| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(fixture).unwrap()).unwrap()
        else {
            panic!("synthetic v1 Format workflow");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Factory Format",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let original = snapshot(&studio, cx);
        cx.simulate_keystrokes("a");
        cx.simulate_input("text.format");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        original
    };
    let mut missing = wire.clone();
    missing["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|variable| !(variable["scope"] == "input" && variable["type"] == "Record"));
    let before = load(cx, &missing);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::Source(
                "Values: add a Record in Variables → Workflow input (Esc to close).",
                "Giá trị: thêm Record trong Biến → Đầu vào quy trình (Esc để đóng).",
            )))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let original = load(cx, &wire);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert!(form.entry.factory_insert_only() && !form.editing());
        let rows: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        for &field in &rows {
            assert!(saved_form_fields(form.entry, FormMode::Single(field)).is_none());
        }
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        assert_eq!(
            directed(&rows),
            [
                (&FieldRole::Input, "template"),
                (&FieldRole::Input, "values"),
                (&FieldRole::Output, "text"),
            ]
        );
        assert!(form.rows[1].literal().is_none());
        assert!(form.rows[2].new_local.is_none());
        let choices = |index: usize| {
            form.rows[index]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(choices(0), ["template"]);
        assert_eq!(choices(1), ["record_a", "record_b"]);
        assert_eq!(choices(2), ["text_local", "text_output"]);
    });
    cx.simulate_input("  [opaque Đơn 0007]  ");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, "ea-text-mode-0");
    click(cx, "ea-text-variable-0");
    // The extra Format field can clip a pointer target. Exercise actual keyboard dispatch
    // on each selected row and use the existing form scroll reveal before activation.
    for (row, selector) in [(1, "format-values-input"), (2, "format-text-destination")] {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[row].focus, c);
            form.reveal_focus(w, c);
            c.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds(selector).is_some());
        cx.simulate_keystrokes("space space");
    }
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, "commit-insert");
    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], original.0["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let step = &inserted["body"][0];
    assert_eq!(step["action"], "text.format");
    assert_eq!(step["version"], 1);
    assert_eq!(
        step["inputs"]["template"],
        json!({"kind":"variable","id":"template"})
    );
    assert_eq!(
        step["inputs"]["values"],
        json!({"kind":"variable","id":"record_b"})
    );
    assert_eq!(step["outputs"]["text"], "text_output");
    let raw = serde_json::to_vec(&inserted).unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&raw).unwrap() else {
        panic!("Format insertion reopens as an editable draft");
    };
    assert!(!crate::studio::portable_draft::eligible(
        reopened.editor().document()
    ));
    select(cx, 0);
    // Alternative destinations have a distinct saved offer; the Insert entry
    // above still owns neither saved Single nor Edit All.
    assert!(cx.debug_bounds("edit-text-format-output").is_some());
    assert!(cx.debug_bounds("edit-text-format-template").is_some());
    assert!(cx.debug_bounds("edit-text-format-values").is_some());
    assert!(cx.debug_bounds("file-edit-0").is_none());
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = original.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));

    let mut singleton = inserted;
    singleton["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|variable| variable["id"] != "text_local");
    let OpenedWorkflow::Editable(workflow) =
        decode(&serde_json::to_vec(&singleton).unwrap()).unwrap()
    else {
        panic!("the Format with a single writable Text destination reopens");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Factory Format",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    assert!(cx.debug_bounds("saved-format-output-passive").is_some());
    assert!(cx.debug_bounds("edit-text-format-template").is_some());
    assert!(cx.debug_bounds("edit-text-format-values").is_some());
    for selector in ["edit-text-format-output", "file-edit-0", "edit-all-fields"] {
        assert!(cx.debug_bounds(selector).is_none(), "{selector}");
    }
    assert_eq!(snapshot(&studio, cx), (singleton, 0));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_format_values_rebinds_only_existing_record_input_through_save_and_undo(
    cx: &mut TestAppContext,
) {
    exercise_saved_format_values_record_rebind(cx, true);
}

#[gpui::test]
fn saved_format_values_rebinds_only_existing_record_input_in_memory(cx: &mut TestAppContext) {
    exercise_saved_format_values_record_rebind(cx, false);
}

fn exercise_saved_format_values_record_rebind(cx: &mut TestAppContext, disk_roundtrip: bool) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let mut wire = json!({
        "schema_version": 1, "workflow_id": "saved_format_values", "name": "Synthetic Format",
        "revision": 9, "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id":"record_a","name":"Same","type":"Record","scope":"input"},
            {"id":"record_b","name":"Same","type":"Record","scope":"input"},
            {"id":"record_c","name":"Same · record_b","type":"Record","scope":"input"},
            {"id":"denied_local","name":"Wrong scope","type":"Record","scope":"local"},
            {"id":"denied_type","name":"Wrong type","type":"Text","scope":"input"},
            {"id":"destination","name":"Result","type":"Text","scope":"output"}
        ],
        "body": [{
            "kind":"action", "id":"format", "action":"text.format", "version":1,
            "inputs": {
                "template":{"kind":"literal","value":{"type":"Text","value":"  {opaque} e\u{301}  "}},
                "values":{"kind":"variable","id":"record_b"}
            },
            "outputs":{"text":"destination"}
        }]
    });
    let replace = |cx: &mut VisualTestContext, wire: &Value| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(wire).unwrap()).unwrap()
        else {
            panic!("existing saved Format contract");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved Format Record",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    replace(cx, &wire);
    let original = snapshot(&studio, cx);
    let trigger = "edit-text-format-values";
    let apply = "commit-insert";
    let choice = "format-record-input-choice";
    let expect_choice = |cx: &mut VisualTestContext, id: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing() && !form.entry.can_insert());
            let [row] = form.rows.as_slice() else {
                panic!("only the exact saved Record Input field");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "values")]);
            assert_eq!(row.field.ty, FieldType::Record);
            assert!(row.input.is_none() && row.new_local.is_none() && row.text_modes.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["record_a", "record_b", "record_c"]
            );
            assert_eq!(row.selected().unwrap().0.as_str(), id);
        });
    };

    assert!(cx.debug_bounds("edit-all-fields").is_none());
    click(cx, trigger);
    expect_choice(cx, "record_b");
    click(cx, apply);
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, trigger);
    let retired = studio.read_with(cx, |s, _| binding_form(s).rows[0].focus.clone());
    click(cx, choice);
    expect_choice(cx, "record_c");
    cx.update(|window, _| {
        let tree: Value = serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
        assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
            node["aria"]["role"] == "Button"
                && node["aria"]["label"]
                    .as_str()
                    .is_some_and(|name| name.contains("Same · record_b · record_c"))
        }));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, trigger);
    studio.update_in(cx, |s, w, c| s.cycle_binding_choice(0, &retired, w, c));
    expect_choice(cx, "record_b");
    click(cx, choice);
    click(cx, choice);
    expect_choice(cx, "record_a"); // never pass through Unset
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, apply);
    let (edited, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    let mut expected = original.0;
    expected["revision"] = edited["revision"].clone();
    expected["body"][0]["inputs"]["values"] = json!({"kind":"variable","id":"record_a"});
    assert_eq!(edited, expected);

    if disk_roundtrip {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved-format-values.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        cx.run_until_parked();
        let raw = fs::read(&path).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), edited);
        open(cx, &path);
        select(cx, 0);
        assert_eq!(snapshot(&studio, cx), (edited.clone(), 0));
        click(cx, trigger);
        expect_choice(cx, "record_a");
        click(cx, choice);
        expect_choice(cx, "record_b");
        click(cx, apply);
        assert_eq!(snapshot(&studio, cx).1, 1);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
        assert_eq!(fs::read(path).unwrap(), raw);
    } else {
        replace(cx, &edited);
        assert_eq!(snapshot(&studio, cx), (edited.clone(), 0));
        click(cx, trigger);
        expect_choice(cx, "record_a");
        click(cx, choice);
        expect_choice(cx, "record_b");
        click(cx, apply);
        assert_eq!(snapshot(&studio, cx).1, 1);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
    }

    wire["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|value| !matches!(value["id"].as_str(), Some("record_a" | "record_c")));
    replace(cx, &wire);
    assert!(cx.debug_bounds("saved-format-values-passive").is_some());
    assert!(cx.debug_bounds(trigger).is_none());
}

fn assert_saved_format_destination_capacity(
    cx: &mut TestAppContext,
    locale: Locale,
    compact: bool,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_resize(if compact {
        size(px(911.), px(640.))
    } else {
        size(px(1320.), px(820.))
    });
    let long = format!("long_{}", "x".repeat(74));
    let mut fixture = json!({
        "schema_version":1, "workflow_id":"saved_format_destination_capacity", "name":"Text",
        "revision":7, "resources":[], "subflows":[],
        "layout":{"positions":{},"groups":[{"id":"padding","name":"p","members":[]}]},
        "variables":[
            {"id":"base","name":"Result","type":"Text","scope":"local"},
            {"id":long,"name":"Long result","type":"Text","scope":"output"},
            {"id":"fit_1","name":"Short result","type":"Text","scope":"output"},
            {"id":"values","name":"Record input","type":"Record","scope":"input"},
            {"id":"readonly","name":"Not writable","type":"Text","scope":"input"}
        ],
        "body":[{"id":"format","kind":"action","action":"text.format","version":1,
            "inputs":{
                "template":{"kind":"literal","value":{"type":"Text","value":"  {opaque} e\u{301}  "}},
                "values":{"kind":"variable","id":"values"}
            },
            "outputs":{"text":"base"}
        }]
    });
    let editable = |wire: &Value| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(wire).unwrap()).unwrap()
        else {
            panic!("the canonical Format workflow must be editable");
        };
        workflow
    };
    let compact_wire: Value =
        serde_json::from_slice(&editable(&fixture).to_bytes().unwrap()).unwrap();
    let framing = serde_json::to_vec(&compact_wire).unwrap().len() - 1;
    fixture["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - framing - 2));
    let workflow = editable(&fixture);
    assert_eq!(workflow.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES - 1);
    studio.update_in(cx, |s, w, app| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Text",
            w,
            app,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    cx.update(|w, _| assert_eq!(Studio::compact(w), compact));
    let trigger = "edit-text-format-output";
    let chooser = "format-text-destination-choice";
    let before = snapshot(&studio, cx);
    let staged = |cx: &mut VisualTestContext, expected: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing() && !form.entry.can_insert());
            assert!(form.saved_field_pin.is_some());
            assert_eq!((form.entry.id, form.entry.version), ("text.format", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one saved Format output field");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Output, "text")]);
            assert_eq!(row.field.ty, FieldType::Text);
            assert!(row.input.is_none() && row.new_local.is_none() && row.text_modes.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["base", long.as_str(), "fit_1"]
            );
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
        });
    };

    click(cx, trigger);
    staged(cx, "base");
    click(cx, chooser);
    staged(cx, &long);
    click(cx, "commit-insert");
    assert!(
        snapshot(&studio, cx) == before,
        "capacity leaves bytes and Undo unchanged"
    );
    staged(cx, &long);
    let expected = match locale {
        Locale::En => {
            "This edit would exceed the workflow size limit. Remove some content and try again."
        }
        Locale::Vi => {
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại."
        }
    };
    cx.update(|w, app| {
        let s = studio.read(app);
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(expected),
            "a valid writable ID rejected by the encoder is not a stale target"
        );
        assert!(binding_form(s).rows[0].focus.is_focused(w));
    });

    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    staged(cx, "fit_1");
    click(cx, "commit-insert");
    let (saved, depth) = snapshot(&studio, cx);
    let mut exact = before.0.clone();
    exact["revision"] = json!(8);
    exact["body"][0]["outputs"]["text"] = json!("fit_1");
    assert!(
        saved == exact && depth == 1,
        "only the directed output changes"
    );
    let raw = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    assert_eq!(
        raw.len(),
        MAX_WORKFLOW_BYTES,
        "exact-fit output saves on the wire"
    );
    assert!(serde_json::from_slice::<Value>(&raw).unwrap() == exact);

    click(cx, trigger);
    staged(cx, "fit_1");
    click(cx, chooser);
    staged(cx, "base");
    click(cx, chooser);
    staged(cx, &long);
    studio.update(cx, |s, c| {
        // A legitimate Editor history change retires this painted revision.
        s.document.editable_mut().unwrap().undo().unwrap();
        c.notify();
    });
    cx.run_until_parked();
    let stale = snapshot(&studio, cx);
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert!(
        stale == (undone, 0),
        "one Undo restores the earlier directed binding"
    );
    click(cx, chooser);
    staged(cx, &long); // The retired painted row cannot stage another ID.
    click(cx, "commit-insert");
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(locale.label(Msg::FormStale))
    );
    assert!(snapshot(&studio, cx) == stale);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(snapshot(&studio, cx) == stale);

    // The real encoder/decoder round trip is in memory; no Save As or file IO.
    let OpenedWorkflow::Editable(reopened) = decode(&raw).unwrap() else {
        panic!("the saved exact-fit Format output must reopen");
    };
    assert!(reopened.to_bytes().unwrap() == raw);
    assert_eq!(reopened.editor().undo_depth(), 0);
}

#[gpui::test]
fn saved_format_destination_capacity_retries_the_exact_writable_id_en_wide(
    cx: &mut TestAppContext,
) {
    assert_saved_format_destination_capacity(cx, Locale::En, false);
}

#[gpui::test]
fn saved_format_destination_capacity_retries_the_exact_writable_id_vi_compact(
    cx: &mut TestAppContext,
) {
    assert_saved_format_destination_capacity(cx, Locale::Vi, true);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_format_template_values_and_output_round_trip_and_undo_independently_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_resize(size(px(1320.), px(820.)));
    let literal = "  {opaque}\r\nDữ liệu e\u{301}  ";
    let seed = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"saved_format_all_three","name":"Synthetic Format",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"template_a","name":"Mẫu","type":"Text","scope":"input"},
            {"id":"template_b","name":"Mẫu","type":"Text","scope":"input"},
            {"id":"record_a","name":"Record","type":"Record","scope":"input"},
            {"id":"record_b","name":"Record","type":"Record","scope":"input"},
            {"id":"dest_a","name":"Đích","type":"Text","scope":"local"},
            {"id":"dest_b","name":"Đích","type":"Text","scope":"output"},
            {"id":"record_local","name":"Record","type":"Record","scope":"local"}
        ],
        "body":[{"kind":"action","id":"format","action":"text.format","version":1,
            "inputs":{
                "template":{"kind":"literal","value":{"type":"Text","value":literal}},
                "values":{"kind":"variable","id":"record_a"}
            },
            "outputs":{"text":"dest_a"}
        }]
    }))
    .unwrap();
    let install = |cx: &mut VisualTestContext, bytes: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
            panic!("canonical saved Format must be editable");
        };
        studio.update_in(cx, |s, w, app| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("format").unwrap());
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(draft)),
                "Synthetic Format",
                w,
                app,
            );
        });
        cx.run_until_parked();
    };
    let encode = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };

    install(cx, &seed);
    select(cx, 0);
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    let base = snapshot(&studio, cx);
    assert_eq!(base.1, 0);
    let check_row =
        |cx: &mut VisualTestContext, role: &FieldRole, key: &str, expected: Option<&str>| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                assert!(form.editing() && !form.entry.can_insert());
                assert_eq!((form.entry.id, form.entry.version), ("text.format", 1));
                let [row] = form.rows.as_slice() else {
                    panic!("exact saved Single field");
                };
                assert_eq!(directed(&[row.field]), [(role, key)]);
                assert_eq!(row.selected().map(|(id, _)| id.as_str()), expected);
                let keys: Vec<_> = row.choices.iter().map(|(id, _)| id.as_str()).collect();
                let expected_choices = match key {
                    "template" => ["template_a", "template_b"],
                    "values" => ["record_a", "record_b"],
                    "text" => ["dest_a", "dest_b"],
                    _ => unreachable!(),
                };
                assert_eq!(keys, expected_choices);
            });
        };
    let verify_search_focus = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, app| {
            let filter = binding_form(studio.read(app))
                .destination_filter
                .as_ref()
                .unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
        });
    };
    let submit_query = |cx: &mut VisualTestContext, name: &str| {
        cx.simulate_input(name);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    };

    let stage_template = |cx: &mut VisualTestContext| {
        click(cx, "edit-text-format-template");
        studio.read_with(cx, |s, app| {
            let row = &binding_form(s).rows[0];
            assert_eq!(row.literal().unwrap().read(app).value(), literal);
        });
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        click(cx, "ea-text-mode-0");
        check_row(cx, &FieldRole::Input, "template", None);
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "exact Format Template search must be mounted"
        );
        assert!(cx.debug_bounds("binding-destination-filter").is_none());
        cx.simulate_keystrokes("tab tab");
        verify_search_focus(cx);
        submit_query(cx, "template_b");
        check_row(cx, &FieldRole::Input, "template", None);
        click(cx, "binding-source-match-template_b");
        check_row(cx, &FieldRole::Input, "template", Some("template_b"));
        assert_eq!(snapshot(&studio, cx), base);
    };
    stage_template(cx);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), base);
    stage_template(cx);
    click(cx, "commit-insert");
    let mut template = base.0.clone();
    template["revision"] = json!(8);
    template["body"][0]["inputs"]["template"] = json!({"kind":"variable","id":"template_b"});
    assert_eq!(snapshot(&studio, cx), (template.clone(), 1));

    click(cx, "edit-text-format-template");
    check_row(cx, &FieldRole::Input, "template", Some("template_b"));
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (template.clone(), 1));

    click(cx, "edit-text-format-values");
    check_row(cx, &FieldRole::Input, "values", Some("record_a"));
    assert!(cx.debug_bounds("binding-source-filter").is_some());
    assert!(cx.debug_bounds("binding-destination-filter").is_none());
    click(cx, "format-record-input-choice");
    check_row(cx, &FieldRole::Input, "values", Some("record_b"));
    assert_eq!(snapshot(&studio, cx), (template.clone(), 1));
    click(cx, "commit-insert");
    let mut values = template.clone();
    values["revision"] = json!(9);
    values["body"][0]["inputs"]["values"] = json!({"kind":"variable","id":"record_b"});
    assert_eq!(snapshot(&studio, cx), (values.clone(), 2));

    let open_output = |cx: &mut VisualTestContext, incumbent: &str, query: &str| {
        click(cx, "edit-text-format-output");
        check_row(cx, &FieldRole::Output, "text", Some(incumbent));
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        assert!(
            cx.debug_bounds("binding-destination-filter").is_some(),
            "exact Format Output search must be mounted"
        );
        cx.simulate_keystrokes("tab");
        verify_search_focus(cx);
        submit_query(cx, query);
        check_row(cx, &FieldRole::Output, "text", Some(incumbent));
    };
    open_output(cx, "dest_a", "dest_b");
    click(cx, "binding-destination-match-dest_b");
    check_row(cx, &FieldRole::Output, "text", Some("dest_b"));
    assert_eq!(snapshot(&studio, cx), (values.clone(), 2));
    click(cx, "commit-insert");
    let mut all = values.clone();
    all["revision"] = json!(10);
    all["body"][0]["outputs"]["text"] = json!("dest_b");
    assert_eq!(snapshot(&studio, cx), (all.clone(), 3));
    let saved = encode(cx);
    assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), all);

    let old_session = studio.read_with(cx, |s, _| s.document_session.clone());
    for (revision, depth, mut state) in
        [(11, 2, values), (12, 1, template), (13, 0, base.0.clone())]
    {
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        state["revision"] = json!(revision);
        assert_eq!(snapshot(&studio, cx), (state, depth));
    }

    install(cx, &saved);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&s.document_session, &old_session));
    });
    assert_eq!(snapshot(&studio, cx), (all.clone(), 0));
    assert_eq!(encode(cx), saved);
    select(cx, 0);

    open_output(cx, "dest_b", "dest_a");
    let retired_session = studio.read_with(cx, |s, _| s.document_session.clone());
    let retired_target = studio.read_with(cx, |s, _| binding_form(s).edit.clone().unwrap());
    install(cx, &saved);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&s.document_session, &retired_session));
        assert!(s.document.editable().unwrap().binding_target().as_ref() == Some(&retired_target));
    });
    click(cx, "binding-destination-match-dest_a");
    check_row(cx, &FieldRole::Output, "text", Some("dest_b"));
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), (all, 0));
    assert_eq!(encode(cx), saved);
    click(cx, "cancel-insert");
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_format_values_search_stages_only_existing_record_inputs_on_release_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let mut variables = (0..12)
        .map(|i| {
            json!({
                "id":format!("record_{i:02}"),
                "name":"Khóa bản ghi",
                "type":"Record",
                "scope":"input"
            })
        })
        .collect::<Vec<_>>();
    variables.extend([
        json!({"id":"record_local","name":"Khóa bản ghi","type":"Record","scope":"local"}),
        json!({"id":"record_output","name":"Khóa bản ghi","type":"Record","scope":"output"}),
        json!({"id":"wrong_type","name":"Khóa bản ghi","type":"Text","scope":"input"}),
        json!({"id":"result","name":"Khóa bản ghi","type":"Text","scope":"output"}),
    ]);
    let seed = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"saved_format_record_search","name":"Synthetic Format",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,
        "body":[{"kind":"action","id":"format","action":"text.format","version":1,
            "inputs":{
                "template":{"kind":"literal","value":{"type":"Text","value":"  {opaque}\r\nDữ liệu e\u{301}  "}},
                "values":{"kind":"variable","id":"record_00"}
            },
            "outputs":{"text":"result"}
        }]
    }))
    .unwrap();
    let install = |cx: &mut VisualTestContext, bytes: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
            panic!("already-authored Format with exact declared Record inputs");
        };
        studio.update_in(cx, |s, w, app| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("format").unwrap());
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(draft)),
                "Synthetic Format",
                w,
                app,
            );
        });
        cx.run_until_parked();
    };
    let encode = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    install(cx, &seed);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    let row = |cx: &mut VisualTestContext, id: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing() && !form.entry.can_insert());
            assert_eq!((form.entry.id, form.entry.version), ("text.format", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one exact saved Format Values row");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "values")]);
            assert_eq!(row.field.ty, FieldType::Record);
            assert!(row.field.required);
            assert!(row.literal().is_none() && row.new_local.is_none() && row.text_modes.is_none());
            assert_eq!(row.selected().unwrap().0.as_str(), id);
            assert_eq!(row.choices.len(), 12);
            for (index, (choice, _)) in row.choices.iter().enumerate() {
                assert_eq!(choice.as_str(), format!("record_{index:02}").as_str());
            }
        });
    };
    let query_focused = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let filter = binding_form(studio.read(app))
                .destination_filter
                .as_ref()
                .unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
        });
    };
    let result_focused = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let index = form.rows[0]
                .choices
                .iter()
                .position(|(id, _)| id.as_str() == "record_11")
                .unwrap();
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(filter.result_focus[index].is_rendered(w));
            assert!(filter.result_focus[index].is_focused(w));
        });
    };
    let chosen = "binding-source-match-record_11";
    let search = |cx: &mut VisualTestContext| {
        click(cx, "edit-text-format-values");
        row(cx, "record_00");
        assert!(cx.debug_bounds("binding-destination-filter").is_none());
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "saved Format Values has no direct Record Workflow Input search"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        query_focused(cx);
        for query in ["record_local", "record_output", "wrong_type"] {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(query);
            cx.run_until_parked();
            assert!(cx.debug_bounds("binding-source-filter-empty").is_some());
        }
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("KHOA BAN GHI RECORD_11");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        row(cx, "record_00");
        assert!(cx.debug_bounds(chosen).is_some());
        assert!(cx.debug_bounds("binding-source-match-record_10").is_none());
        assert_eq!(snapshot(&studio, cx), before);
    };

    search(cx);
    click(cx, chosen);
    row(cx, "record_11");
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    search(cx);
    let retired_session = studio.read_with(cx, |s, _| s.document_session.clone());
    let retired_target = studio.read_with(cx, |s, _| binding_form(s).edit.clone().unwrap());
    let raw_before = encode(cx);
    install(cx, &raw_before);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&s.document_session, &retired_session));
        assert!(s.document.editable().unwrap().binding_target().as_ref() == Some(&retired_target));
    });
    click(cx, chosen);
    row(cx, "record_00");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    select(cx, 0);

    search(cx);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    result_focused(cx);
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    query_focused(cx);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    result_focused(cx);
    let space = gpui::Keystroke::parse("space").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.run_until_parked();
    row(cx, "record_00");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
    cx.run_until_parked();
    row(cx, "record_11");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");

    let mut saved = before.0.clone();
    saved["revision"] = json!(8);
    saved["body"][0]["inputs"]["values"] = json!({"kind":"variable","id":"record_11"});
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
    let raw = encode(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, 0));

    install(cx, &raw);
    select(cx, 0);
    assert_eq!(encode(cx), raw);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, "edit-text-format-values");
    row(cx, "record_11");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_regex_picker_inserts_opaque_pattern_without_generic_edit_authority(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1, "workflow_id":"factory_regex", "name":"Factory Regex",
        "revision":3, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"text_in","name":"Same","type":"Text","scope":"input"},
            {"id":"pattern_in","name":"Same","type":"Text","scope":"input"},
            {"id":"text_out","name":"Same","type":"Text","scope":"output"},
            {"id":"list_local","name":"Same","type":"List","scope":"local"},
            {"id":"list_out","name":"Same","type":"List","scope":"output"}
        ], "body":[]
    });
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("synthetic Regex workflow should be editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Factory Regex",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
    });
    cx.run_until_parked();
    let original = snapshot(&studio, cx);
    cx.simulate_keystrokes("a");
    cx.simulate_input("text.regex");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert!(form.entry.factory_insert_only() && !form.editing());
        let rows: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&rows),
            [
                (&FieldRole::Input, "text"),
                (&FieldRole::Input, "pattern"),
                (&FieldRole::Output, "matches"),
            ]
        );
        assert!(form.rows[0].literal().is_some() && form.rows[1].literal().is_some());
        assert!(form.rows[2].new_local.is_none() && form.rows[2].selected().is_none());
        let choice_ids = |i: usize| {
            form.rows[i]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(choice_ids(0), ["text_in", "pattern_in"]);
        assert_eq!(choice_ids(1), ["text_in", "pattern_in"]);
        assert_eq!(choice_ids(2), ["list_local", "list_out"]);
    });
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), original);
    let focus_row = |cx: &mut VisualTestContext, index: usize| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[index].focus, c);
            form.reveal_focus(w, c);
            c.notify();
        });
        cx.run_until_parked();
    };
    focus_row(cx, 0);
    cx.simulate_keystrokes("space tab space");
    studio.update_in(cx, |s, w, c| {
        let form = binding_form(s);
        let input = form.rows[1].literal().unwrap();
        w.focus(&input.focus_handle(c), c);
        form.reveal_focus(w, c);
        c.notify();
    });
    let pattern = "  (] Đơn 0007  ";
    cx.simulate_input(pattern);
    // Round-trip Pattern's separate staged variable without touching Source's draft.
    focus_row(cx, 1);
    cx.simulate_keystrokes("space tab space space");
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "text_in");
        assert_eq!(form.rows[1].selected().unwrap().0.as_str(), "pattern_in");
    });
    focus_row(cx, 1);
    cx.simulate_keystrokes("space");
    studio.read_with(cx, |s, c| {
        let form = binding_form(s);
        assert_eq!(form.rows[1].literal().unwrap().read(c).value(), pattern);
        assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "text_in");
    });
    focus_row(cx, 2);
    assert!(cx.debug_bounds("regex-insert-matches").is_some());
    cx.simulate_keystrokes("space space");
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, "commit-insert");
    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], original.0["variables"]);
    let step = &inserted["body"][0];
    assert_eq!(
        (step["action"].as_str(), step["version"].as_u64()),
        (Some("text.regex"), Some(1))
    );
    assert_eq!(
        step["inputs"]["text"],
        json!({"kind":"variable","id":"text_in"})
    );
    assert_eq!(
        step["inputs"]["pattern"],
        json!({"kind":"literal","value":{"type":"Text","value":pattern}})
    );
    assert_eq!(step["outputs"]["matches"], "list_out");
    let raw = serde_json::to_vec(&inserted).unwrap();
    let OpenedWorkflow::Editable(reopened) = decode(&raw).unwrap() else {
        panic!("Regex authoring reopens an editable draft");
    };
    assert!(!crate::studio::portable_draft::eligible(
        reopened.editor().document()
    ));
    select(cx, 0);
    // Dedicated saved inputs do not widen the initial Factory offer.
    assert!(cx.debug_bounds("edit-regex-source").is_some());
    assert!(cx.debug_bounds("edit-regex-pattern").is_some());
    assert!(cx.debug_bounds("edit-regex-matches-destination").is_some());
    assert!(cx.debug_bounds("file-edit-0").is_none());
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = original.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
}

#[cfg(debug_assertions)]
fn seed_saved_regex(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
    wire: &[u8],
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
        panic!("existing inert Regex workflow must be authorable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Saved Regex synthetic",
            w,
            c,
        );
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn saved_regex_fixture() -> Value {
    json!({
        "schema_version": 1, "workflow_id": "saved_regex", "name": "Synthetic Regex",
        "revision": 3, "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id":"input_a","name":"Same","type":"Text","scope":"input"},
            {"id":"input_b","name":"Same","type":"Text","scope":"input"},
            {"id":"local_text","name":"Wrong scope","type":"Text","scope":"local"},
            {"id":"read_only_record","name":"Read only","type":"Record","scope":"input"},
            {"id":"a","name":"Same","type":"List","scope":"local"},
            {"id":"b","name":"Same","type":"List","scope":"local"},
            {"id":"c","name":"Same · b","type":"List","scope":"local"},
            {"id":"list_out","name":"Output","type":"List","scope":"output"}
        ],
        "body": [{
            "kind":"action", "id":"regex", "action":"text.regex", "version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"  Opaque e\u{301}  "}},
                "pattern":{"kind":"variable","id":"input_b"}
            },
            "outputs":{"matches":"b"}
        }]
    })
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_replace_source_search_keeps_same_key_output_and_stale_workflow_isolated_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let vars = (0..9)
        .map(
            |i| json!({"id":format!("source_{i:02}"),"name":"Nguồn","type":"Text","scope":"input"}),
        )
        .chain([
            json!({"id":"wrong_scope","name":"Nguồn","type":"Text","scope":"local"}),
            json!({"id":"wrong_type","name":"Nguồn","type":"Record","scope":"input"}),
            json!({"id":"result","name":"Nguồn","type":"Text","scope":"output"}),
        ])
        .collect::<Vec<_>>();
    let seed = json!({
        "schema_version":1,"workflow_id":"replace_source_direct","name":"Saved Replace",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":vars,
        "body":[{"kind":"action","id":"replace","action":"text.replace","version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"  e\u{301}/0007  "}},
                "from":{"kind":"literal","value":{"type":"Text","value":"/"}},
                "to":{"kind":"literal","value":{"type":"Text","value":""}}
            },
            "outputs":{"text":"result"}
        }]
    });
    let install = |cx: &mut VisualTestContext, wire: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
            panic!("expected editable canonical Replace");
        };
        studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("replace").unwrap());
            s.locale = Locale::Vi;
            s.replace_document(Document::Editable(Box::new(draft)), "Saved Replace", w, c);
        });
        cx.run_until_parked();
    };
    let seed_wire = serde_json::to_vec(&seed).unwrap();
    install(cx, &seed_wire);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    let bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };

    click(cx, "file-edit-3");
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        let [row] = form.rows.as_slice() else {
            panic!("one exact same-key Output");
        };
        assert_eq!(directed(&[row.field]), [(&FieldRole::Output, "text")]);
        assert_eq!(row.selected().unwrap().0.as_str(), "result");
        assert!(row.text_modes.is_none());
        assert!(matches!(
            form.destination_filter.as_ref().map(|filter| filter.target),
            Some(SavedFilterTarget::ReplaceDestination)
        ));
    });
    assert!(cx.debug_bounds("binding-destination-filter").is_some());
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    click(cx, "cancel-insert");

    let assert_source = |cx: &mut VisualTestContext, expected: Option<&str>| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing());
            assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one exact same-key Input");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "text")]);
            assert!(row.choices.iter().map(|(id, _)| id.as_str()).eq([
                "source_00",
                "source_01",
                "source_02",
                "source_03",
                "source_04",
                "source_05",
                "source_06",
                "source_07",
                "source_08"
            ]));
            assert_eq!(row.selected().map(|(id, _)| id.as_str()), expected);
        });
    };
    let stage = |cx: &mut VisualTestContext, blank: bool| {
        click(cx, "file-edit-0");
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        if blank {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("   ");
        }
        click(cx, "ea-text-mode-0");
        assert_source(cx, None);
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "saved Replace Source needs direct existing Workflow Input selection"
        );
        cx.simulate_keystrokes("tab tab");
        cx.run_until_parked();
        cx.update(|w, app| {
            let filter = binding_form(studio.read(app))
                .destination_filter
                .as_ref()
                .unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
        });
        cx.simulate_input("NGUON SOURCE_08");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_source(cx, None);
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "binding-source-match-source_08");
        assert_source(cx, Some("source_08"));
    };
    stage(cx, true);
    click(cx, "ea-text-mode-0");
    click(cx, "commit-insert");
    cx.update(|w, app| {
        let s = studio.read(app);
        let row = &binding_form(s).rows[0];
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::SourceRequired))
        );
        assert!(row.literal().unwrap().focus_handle(app).is_focused(w));
        assert_eq!(row.literal().unwrap().read(app).value(), "   ");
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "ea-text-mode-0");
    assert_source(cx, Some("source_08"));
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    stage(cx, false);
    let old_session = studio.read_with(cx, |s, _| s.document_session.clone());
    let old_target = studio.read_with(cx, |s, _| binding_form(s).edit.clone().unwrap());
    install(cx, &seed_wire);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&s.document_session, &old_session));
        assert!(s.document.editable().unwrap().binding_target().as_ref() == Some(&old_target));
    });
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    click(cx, "cancel-insert");
    select(cx, 0);

    stage(cx, false);
    click(cx, "commit-insert");
    let mut saved = before.0.clone();
    saved["revision"] = json!(8);
    saved["body"][0]["inputs"]["text"] = json!({"kind":"variable","id":"source_08"});
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
    let raw = bytes(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, 0));
    install(cx, &raw);
    assert_eq!(bytes(cx), raw);
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_replace_output_direct_search_preserves_same_key_input_and_retired_draft_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let variables = (0..12)
        .map(|i| {
            json!({
                "id":format!("dest_{i:02}"),
                "name":"Kết quả",
                "type":"Text",
                "scope":if i % 2 == 0 {"local"} else {"output"}
            })
        })
        .chain([
            json!({"id":"source","name":"Kết quả","type":"Text","scope":"input"}),
            json!({"id":"wrong_scope","name":"Kết quả","type":"Text","scope":"input"}),
            json!({"id":"wrong_type","name":"Kết quả","type":"List","scope":"output"}),
        ])
        .collect::<Vec<_>>();
    let seed = json!({
        "schema_version":1,"workflow_id":"replace_output_direct","name":"Saved Replace",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,
        "body":[{"kind":"action","id":"replace","action":"text.replace","version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"   e\u{301}/0007  "}},
                "from":{"kind":"literal","value":{"type":"Text","value":"/"}},
                "to":{"kind":"literal","value":{"type":"Text","value":""}}
            },
            "outputs":{"text":"dest_00"}
        }]
    });
    let install = |cx: &mut VisualTestContext, wire: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
            panic!("expected editable canonical Replace with an existing Text destination");
        };
        studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("replace").unwrap());
            s.locale = Locale::Vi;
            s.replace_document(Document::Editable(Box::new(draft)), "Saved Replace", w, c);
        });
        cx.run_until_parked();
    };
    let seed_wire = serde_json::to_vec(&seed).unwrap();
    install(cx, &seed_wire);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    let bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };

    click(cx, "file-edit-0");
    studio.read_with(cx, |s, _| {
        let [row] = binding_form(s).rows.as_slice() else {
            panic!("one separately directed Source");
        };
        assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "text")]);
    });
    click(cx, "ea-text-mode-0");
    assert!(cx.debug_bounds("binding-destination-filter").is_none());
    click(cx, "cancel-insert");
    click(cx, "edit-all-fields");
    assert!(cx.debug_bounds("binding-destination-filter").is_none());
    click(cx, "cancel-insert");

    let assert_output = |cx: &mut VisualTestContext, selected: &str, count: usize| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing());
            assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one separately directed Output");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Output, "text")]);
            assert_eq!(row.field.ty, FieldType::Text);
            assert!(
                row.field.required
                    && row.literal().is_none()
                    && row.new_local.is_none()
                    && row.text_modes.is_none()
            );
            assert_eq!(row.choices.len(), count);
            assert_eq!(row.selected().unwrap().0.as_str(), selected);
        });
    };
    let query = |cx: &mut VisualTestContext| {
        click(cx, "file-edit-3");
        assert_output(cx, "dest_00", 12);
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        assert!(
            cx.debug_bounds("binding-destination-filter").is_some(),
            "saved Replace Output needs direct selection of a writable Text ID"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, app| {
            let filter = binding_form(studio.read(app))
                .destination_filter
                .as_ref()
                .unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
        });
        for ineligible in ["wrong_scope", "wrong_type"] {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(ineligible);
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("binding-destination-filter-empty")
                    .is_some()
            );
        }
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("KET QUA DEST_11");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_output(cx, "dest_00", 12);
        assert_eq!(snapshot(&studio, cx), before);
        cx.update(|w, _| {
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label.contains("Kết quả · dest_11"))
            }));
        });
    };
    query(cx);
    click(cx, "binding-destination-match-dest_11");
    assert_output(cx, "dest_11", 12);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    query(cx);
    let old_session = studio.read_with(cx, |s, _| s.document_session.clone());
    let old_target = studio.read_with(cx, |s, _| binding_form(s).edit.clone().unwrap());
    install(cx, &seed_wire);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&s.document_session, &old_session));
        assert!(s.document.editable().unwrap().binding_target().as_ref() == Some(&old_target));
    });
    click(cx, "binding-destination-match-dest_11");
    assert_output(cx, "dest_00", 12);
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    click(cx, "cancel-insert");
    select(cx, 0);

    query(cx);
    click(cx, "binding-destination-match-dest_11");
    assert_output(cx, "dest_11", 12);
    click(cx, "commit-insert");
    let mut saved = before.0.clone();
    saved["revision"] = json!(8);
    saved["body"][0]["outputs"]["text"] = json!("dest_11");
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
    let raw = bytes(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, 0));
    install(cx, &raw);
    assert_eq!(bytes(cx), raw);
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());

    let mut singleton = seed.clone();
    singleton["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|variable| {
            !variable["id"].as_str().unwrap().starts_with("dest_") || variable["id"] == "dest_00"
        });
    install(cx, &serde_json::to_vec(&singleton).unwrap());
    select(cx, 0);
    click(cx, "file-edit-3");
    assert_output(cx, "dest_00", 1);
    assert!(cx.debug_bounds("binding-destination-filter").is_none());
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (singleton, 0));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn replace_insert_named_local_retries_at_wire_limit_then_reopens_for_saved_edit(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    const SOURCE: &str = "  Đơn 0007  ";
    const SHORT_SOURCE: &str = "  Đơn 007  ";
    const LONG_NAME: &str = "ResultsX";
    const FIT_NAME: &str = "Results";
    assert_eq!(SOURCE.len(), SHORT_SOURCE.len() + 1);
    assert_eq!(LONG_NAME.len(), FIT_NAME.len() + 1);
    let (studio, cx) = setup(cx);
    let seed = json!({
        "schema_version":1,"workflow_id":"replace_named_local","name":"Synthetic Replace",
        "revision":1,"resources":[],"subflows":[],
        "layout":{"positions":{},"groups":[{"id":"padding","name":"p","members":[]}]},
        "variables":[{"id":"dest","name":"Taken","type":"Text","scope":"local"}],
        "body":[]
    });
    let install = |cx: &mut VisualTestContext, raw: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(raw).unwrap() else {
            panic!("canonical synthetic Replace workflow");
        };
        studio.update_in(cx, |s, w, app| {
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic Replace",
                w,
                app,
            );
            w.focus(&s.search_trigger, app);
        });
        cx.run_until_parked();
    };
    let edit_name = |cx: &mut VisualTestContext, name: &str| {
        studio.update_in(cx, |s, w, app| {
            let form = binding_form(s);
            let local = form.rows[3].active_local().unwrap();
            w.focus(&local.name.focus_handle(app), app);
            form.reveal_focus(w, app);
            app.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(name);
        cx.run_until_parked();
    };
    let open_local = |cx: &mut VisualTestContext, name: &str| {
        cx.simulate_keystrokes("a");
        cx.simulate_input("text.replace");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(!form.editing() && !form.entry.factory_insert_only());
            assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
            let fields: Vec<_> = form.rows.iter().map(|row| row.field).collect();
            assert_eq!(
                directed(&fields),
                [
                    (&FieldRole::Input, "text"),
                    (&FieldRole::Input, "from"),
                    (&FieldRole::Input, "to"),
                    (&FieldRole::Output, "text"),
                ]
            );
        });
        cx.simulate_input(SOURCE);
        cx.simulate_keystrokes("tab");
        cx.simulate_input("00");
        cx.simulate_keystrokes("tab tab space");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let output = &binding_form(s).rows[3];
            assert_eq!(output.selected().unwrap().0.as_str(), "dest");
            assert!(output.active_local().is_none());
        });
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let local = form.rows[3].active_local().unwrap();
            assert_eq!(
                (local.declaration.scope, local.declaration.ty),
                (Scope::Local, Scalar::Text)
            );
            assert!(local.name.focus_handle(app).is_focused(w));
        });
        cx.simulate_input(name);
        cx.run_until_parked();
    };
    let staged = |cx: &mut VisualTestContext, expected: &str| {
        studio.read_with(cx, |s, app| {
            let form = binding_form(s);
            assert_eq!(form.rows[0].literal().unwrap().read(app).value(), SOURCE);
            assert_eq!(form.rows[1].literal().unwrap().read(app).value(), "00");
            assert_eq!(form.rows[2].literal().unwrap().read(app).value(), "");
            let local = form.rows[3].active_local().unwrap();
            assert_eq!(local.name.read(app).value(), expected);
            local.declaration.id.clone()
        })
    };
    let encode = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };

    // Calibrate the real Factory-generated node/Local footprint on a small valid draft.
    install(cx, &serde_json::to_vec(&seed).unwrap());
    let initial = snapshot(&studio, cx);
    open_local(cx, "Taken");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), initial);
    cx.update(|w, app| {
        let s = studio.read(app);
        let local = binding_form(s).rows[3].active_local().unwrap();
        assert!(local.name.focus_handle(app).is_focused(w));
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some("Nhập tên biến cục bộ duy nhất và không chứa ký tự điều khiển.")
        );
    });
    edit_name(cx, LONG_NAME);
    let local_id = staged(cx, LONG_NAME);
    click(cx, "commit-insert");
    let (normal, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(normal["body"][0]["outputs"]["text"], local_id.as_str());
    assert_eq!(normal["body"][0]["inputs"]["to"]["value"]["value"], "");
    assert_eq!(
        normal["variables"].as_array().unwrap().last().unwrap(),
        &json!({"id":local_id.as_str(),"name":LONG_NAME,"scope":"local","type":"Text"})
    );

    let compact = serde_json::to_vec(&normal).unwrap().len();
    let padding = "p".repeat(MAX_WORKFLOW_BYTES + 2 - compact);
    let mut near = seed.clone();
    near["layout"]["groups"][0]["name"] = json!(padding);
    let mut expected = normal.clone();
    expected["layout"]["groups"][0]["name"] = near["layout"]["groups"][0]["name"].clone();
    assert_eq!(
        serde_json::to_vec(&expected).unwrap().len(),
        MAX_WORKFLOW_BYTES + 1
    );
    install(cx, &serde_json::to_vec(&near).unwrap());
    let before = snapshot(&studio, cx);
    open_local(cx, LONG_NAME);
    assert_eq!(staged(cx, LONG_NAME), local_id);
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().and_then(|picker| picker.error)),
        Some(
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại."
        ),
        "capacity must keep the original staged Local and both changes unpublished"
    );
    assert_eq!(staged(cx, LONG_NAME), local_id);
    assert_eq!(snapshot(&studio, cx), before);

    edit_name(cx, FIT_NAME);
    assert_eq!(staged(cx, FIT_NAME), local_id);
    click(cx, "commit-insert");
    expected["variables"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap()["name"] = json!(FIT_NAME);
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 1));
    let saved = encode(cx);
    assert_eq!(saved.len(), MAX_WORKFLOW_BYTES);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut before_undo = before.0;
    before_undo["revision"] = json!(3);
    assert_eq!(snapshot(&studio, cx), (before_undo, 0));

    // Reopen the exact saved bytes; editing the Action must still target the same Local.
    install(cx, &saved);
    select(cx, 0);
    assert_eq!(encode(cx), saved);
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 0));
    click(cx, "file-edit-0");
    studio.read_with(cx, |s, app| {
        let [row] = binding_form(s).rows.as_slice() else {
            panic!("expected the exact saved Source");
        };
        assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "text")]);
        assert_eq!(row.literal().unwrap().read(app).value(), SOURCE);
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(SHORT_SOURCE);
    click(cx, "commit-insert");
    let mut edited = expected.clone();
    edited["revision"] = json!(3);
    edited["body"][0]["inputs"]["text"]["value"]["value"] = json!(SHORT_SOURCE);
    assert_eq!(snapshot(&studio, cx), (edited, 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    expected["revision"] = json!(4);
    assert_eq!(snapshot(&studio, cx), (expected, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_replace_replacement_search_preserves_explicit_empty_and_exact_reference_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let vars = (0..10)
        .map(|i| {
            json!({"id":format!("replacement_{i:02}"),"name":"Thay thế","type":"Text","scope":"input"})
        })
        .chain([
            json!({"id":"wrong_scope","name":"Thay thế","type":"Text","scope":"local"}),
            json!({"id":"wrong_type","name":"Thay thế","type":"Record","scope":"input"}),
            json!({"id":"writable","name":"Thay thế","type":"Text","scope":"output"}),
        ])
        .collect::<Vec<_>>();
    let empty = json!({"kind":"literal","value":{"type":"Text","value":""}});
    let seed = json!({
        "schema_version":1,"workflow_id":"replace_replacement_search","name":"Saved Replace",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":vars,
        "body":[{"kind":"action","id":"replace","action":"text.replace","version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"e\u{301}/0007"}},
                "from":{"kind":"literal","value":{"type":"Text","value":"/"}},
                "to":empty
            },
            "outputs":{"text":"writable"}
        }]
    });
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("expected authored Replace with explicit empty replacement");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Saved Replace",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    let before = snapshot(&studio, cx);
    // Source, Find, and Replacement have separate staged Variable searches.
    for (selector, source_search) in [("file-edit-0", true), ("file-edit-1", true)] {
        click(cx, selector);
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        click(cx, "ea-text-mode-0");
        assert_eq!(
            cx.debug_bounds("binding-source-filter").is_some(),
            source_search
        );
        click(cx, "cancel-insert");
    }
    assert_eq!(snapshot(&studio, cx), before);
    let bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let open_replacement = |cx: &mut VisualTestContext| click(cx, "file-edit-2");
    let assert_choice = |cx: &mut VisualTestContext, expected: Option<&str>| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing());
            assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
            let [row] = form.rows.as_slice() else {
                panic!("expected one canonical Replacement");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "to")]);
            assert!(row.field.required && row.choices.len() == 10);
            assert_eq!(row.selected().map(|(id, _)| id.as_str()), expected);
        });
    };
    let assert_empty = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, app| {
            let row = &binding_form(s).rows[0];
            assert_eq!(row.literal().unwrap().read(app).value(), "");
        });
        assert!(cx.debug_bounds("binding-source-filter").is_none());
    };
    let stage = |cx: &mut VisualTestContext| {
        open_replacement(cx);
        assert_empty(cx);
        click(cx, "ea-text-mode-0");
        assert_choice(cx, None);
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "saved Replacement needs a direct existing Workflow Input picker"
        );
        cx.simulate_keystrokes("tab tab");
        cx.run_until_parked();
        cx.update(|w, app| {
            let filter = binding_form(studio.read(app))
                .destination_filter
                .as_ref()
                .unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
        });
        cx.simulate_input("wrong_scope");
        cx.run_until_parked();
        assert!(cx.debug_bounds("binding-source-filter-empty").is_some());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("THAY THE REPLACEMENT_09");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_choice(cx, None);
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "binding-source-match-replacement_09");
        assert_choice(cx, Some("replacement_09"));
        click(cx, "ea-text-mode-0");
        assert_empty(cx);
        click(cx, "ea-text-mode-0");
        assert_choice(cx, Some("replacement_09"));
    };
    open_replacement(cx);
    assert_empty(cx);
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    stage(cx);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    stage(cx);
    click(cx, "commit-insert");
    let mut saved = before.0.clone();
    saved["revision"] = json!(8);
    saved["body"][0]["inputs"]["to"] = json!({"kind":"variable","id":"replacement_09"});
    assert_eq!(snapshot(&studio, cx), (saved.clone(), before.1 + 1));

    let raw = bytes(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);
    let remount = |cx: &mut VisualTestContext, raw: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(raw).unwrap() else {
            panic!("canonical Replace bytes must remain editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved Replace",
                w,
                c,
            );
        });
        cx.run_until_parked();
    };
    remount(cx, &raw);
    assert_eq!(bytes(cx), raw);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    select(cx, 0);
    open_replacement(cx);
    assert_choice(cx, Some("replacement_09"));
    click(cx, "ea-text-mode-0");
    assert_empty(cx);
    click(cx, "commit-insert");
    let mut cleared = before.0;
    cleared["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (cleared, 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    saved["revision"] = json!(10);
    assert_eq!(snapshot(&studio, cx), (saved, 0));

    // The same wire and model target do not restore the retired form visit.
    open_replacement(cx);
    click(cx, "ea-text-mode-0");
    assert_empty(cx);
    let before_swap = snapshot(&studio, cx);
    let same_wire = bytes(cx);
    let target = studio.read_with(cx, |s, _| binding_form(s).edit.clone().unwrap());
    remount(cx, &same_wire);
    studio.update_in(cx, |s, _, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("replace").unwrap());
        assert!(draft.binding_target().as_ref() == Some(&target));
        c.notify();
    });
    cx.run_until_parked();
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before_swap);
    assert_eq!(bytes(cx), same_wire);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_replace_find_search_stages_exact_workflow_input_and_preserves_siblings_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let wire = json!({
        "schema_version":1,"workflow_id":"replace_find_search","name":"Synthetic Replace",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"find_a","name":"Tìm kiếm","scope":"input","type":"Text"},
            {"id":"find_b","name":"Tìm kiếm","scope":"input","type":"Text"},
            {"id":"wrong_scope","name":"Tìm kiếm","scope":"local","type":"Text"},
            {"id":"wrong_type","name":"Tìm kiếm","scope":"input","type":"Record"},
            {"id":"result","name":"Result","scope":"output","type":"Text"}
        ],
        "body":[{
            "id":"replace","kind":"action","action":"text.replace","version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"  Source e\u{301}  "}},
                "from":{"kind":"variable","id":"find_a"},
                "to":{"kind":"literal","value":{"type":"Text","value":""}}
            },
            "outputs":{"text":"result"}
        }]
    });
    let install = |cx: &mut VisualTestContext, bytes: &[u8]| {
        let OpenedWorkflow::Editable(doc) = decode(bytes).unwrap() else {
            panic!("canonical saved Replace");
        };
        studio.update_in(cx, |s, w, app| {
            let mut draft = Draft::new(doc);
            draft.selected = Some(Id::new("replace").unwrap());
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(draft)),
                "Saved Replace Find",
                w,
                app,
            );
        });
        cx.run_until_parked();
    };
    let seed = serde_json::to_vec(&wire).unwrap();
    install(cx, &seed);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    let mode = "ea-text-mode-0";
    // Already-admitted Source and Replacement remain searchable as their own rows.
    for (other, key) in [("file-edit-0", "text"), ("file-edit-2", "to")] {
        click(cx, other);
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        click(cx, mode);
        assert!(cx.debug_bounds("ea-text-variable-0").is_some());
        assert!(cx.debug_bounds("binding-source-filter").is_some());
        assert!(cx.debug_bounds("binding-destination-filter").is_none());
        studio.read_with(cx, |s, _| {
            let [row] = binding_form(s).rows.as_slice() else {
                panic!("one saved Text input");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, key)]);
        });
        click(cx, "cancel-insert");
    }
    assert_eq!(snapshot(&studio, cx), before);

    let stage = |cx: &mut VisualTestContext, id: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing());
            assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one exact Find field");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "from")]);
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["find_a", "find_b"]
            );
            assert_eq!(row.selected().unwrap().0.as_str(), id);
        });
    };
    let find = "file-edit-1";
    click(cx, find);
    stage(cx, "find_a");
    assert!(
        cx.debug_bounds("binding-source-filter").is_some(),
        "exact Find needs direct input selection"
    );
    let search_select = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("tab tab");
        cx.run_until_parked();
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            assert!(
                form.destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(app)
                    .is_focused(w)
            );
        });
        cx.simulate_input("wrong_scope");
        cx.run_until_parked();
        assert!(cx.debug_bounds("binding-source-filter-empty").is_some());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("TIM KIEM FIND_B");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        stage(cx, "find_a");
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "Enter in the query cannot stage or apply"
        );
        assert!(cx.debug_bounds("binding-source-match-find_a").is_none());
        cx.update(|w, _| {
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label.contains("Tìm kiếm · find_b"))
            }));
        });
        click(cx, "binding-source-match-find_b");
        stage(cx, "find_b");
    };
    search_select(cx);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, find);
    search_select(cx);
    let old_session = studio.read_with(cx, |s, _| s.document_session.clone());
    let old_target = studio.read_with(cx, |s, _| binding_form(s).edit.clone().unwrap());
    install(cx, &seed);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&s.document_session, &old_session));
        assert!(s.document.editable().unwrap().binding_target().as_ref() == Some(&old_target));
    });
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    click(cx, "cancel-insert");
    select(cx, 0);

    click(cx, find);
    search_select(cx);
    click(cx, mode); // Required Find Value is independent of the staged Input ID.
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    cx.update(|w, app| {
        let s = studio.read(app);
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FindRequired))
        );
        let literal = binding_form(s).rows[0].literal().unwrap();
        assert!(literal.focus_handle(app).is_focused(w));
        assert_eq!(literal.read(app).value(), "");
    });
    click(cx, mode);
    stage(cx, "find_b");
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["from"]["id"] = json!("find_b");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));

    let bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let raw = bytes(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), expected);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, before.1));
    install(cx, &raw);
    assert_eq!(bytes(cx), raw);
    assert_eq!(snapshot(&studio, cx), (expected, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_regex_source_and_pattern_keep_disjoint_modes_and_reject_same_wire_replacement_in_memory(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    let seed = serde_json::to_vec(&saved_regex_fixture()).unwrap();
    seed_saved_regex(&studio, cx, Locale::Vi, &seed);
    select(cx, 0);
    let initial = snapshot(&studio, cx);
    let source = "edit-regex-source";
    let pattern = "edit-regex-pattern";
    let mode = "ea-text-mode-0";
    let variable = "ea-text-variable-0";
    let apply = "commit-insert";
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    assert!(cx.debug_bounds("file-edit-0").is_none());
    assert!(cx.debug_bounds("edit-regex-matches-destination").is_some());

    click(cx, source);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert!(form.editing() && !form.entry.can_insert());
        assert_eq!(
            directed(&[form.rows[0].field]),
            [(&FieldRole::Input, "text")]
        );
        assert_eq!(
            form.rows[0]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["input_a", "input_b"]
        );
    });
    click(cx, mode);
    click(cx, apply);
    assert_eq!(
        snapshot(&studio, cx),
        initial,
        "Variable mode cannot default to the first ID"
    );
    click(cx, variable);
    click(cx, variable);
    click(cx, mode);
    studio.read_with(cx, |s, c| {
        let row = &binding_form(s).rows[0];
        assert_eq!(
            row.literal().unwrap().read(c).value(),
            "  Opaque e\u{301}  "
        );
    });
    click(cx, mode);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            binding_form(s).rows[0].selected().unwrap().0.as_str(),
            "input_b"
        );
    });
    click(cx, apply);
    let (source_wire, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    let mut expected = initial.0;
    expected["revision"] = source_wire["revision"].clone();
    expected["body"][0]["inputs"]["text"] = json!({"kind":"variable","id":"input_b"});
    assert_eq!(source_wire, expected);

    click(cx, pattern);
    studio.read_with(cx, |s, _| {
        let row = &binding_form(s).rows[0];
        assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "pattern")]);
        assert_eq!(row.selected().unwrap().0.as_str(), "input_b");
    });
    click(cx, mode);
    let exact = "  (] e\u{301}  ";
    let focus_literal = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[0].literal().unwrap().focus_handle(c), c);
            form.reveal_focus(w, c);
        });
    };
    focus_literal(cx);
    cx.simulate_input(exact);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), (source_wire.clone(), 1));

    click(cx, pattern);
    click(cx, mode);
    focus_literal(cx);
    cx.simulate_input(exact);
    click(cx, apply);
    let (saved, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 2);
    expected["revision"] = saved["revision"].clone();
    expected["body"][0]["inputs"]["pattern"] =
        json!({"kind":"literal","value":{"type":"Text","value":exact}});
    assert_eq!(
        saved, expected,
        "opaque malformed-style Regex Text stays inert"
    );

    // Exercise the canonical persisted codec without involving any path service.
    let bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let raw = bytes(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);
    seed_saved_regex(&studio, cx, Locale::Vi, &raw);
    select(cx, 0);
    assert_eq!(bytes(cx), raw);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));

    click(cx, pattern);
    click(cx, apply);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, pattern);
    click(cx, mode);
    click(cx, variable);
    click(cx, apply);
    assert_eq!(snapshot(&studio, cx).1, 1);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);

    // Same wire/document/step/revision but a new process-local document session.
    click(cx, pattern);
    click(cx, mode);
    click(cx, variable);
    let (wire_before_swap, _) = snapshot(&studio, cx);
    let target = studio.read_with(cx, |s, _| binding_form(s).edit.clone().unwrap());
    let same_wire = bytes(cx);
    seed_saved_regex(&studio, cx, Locale::Vi, &same_wire);
    assert_eq!(bytes(cx), same_wire);
    studio.update_in(cx, |s, _, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("regex").unwrap());
        assert!(draft.binding_target().as_ref() == Some(&target));
        c.notify();
    });
    cx.run_until_parked();
    click(cx, apply);
    assert_eq!(snapshot(&studio, cx), (wire_before_swap, 0));
    assert_eq!(bytes(cx), same_wire);
    assert!(!cx.did_prompt_for_paths());
    assert!(!cx.did_prompt_for_new_path());
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_regex_pattern_search_stages_only_on_result_release_in_memory(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut fixture = saved_regex_fixture();
    fixture["variables"]
        .as_array_mut()
        .unwrap()
        .extend((0..10).map(
        |i| json!({"id":format!("pattern_{i:02}"),"name":"Mẫu lấy","scope":"input","type":"Text"}),
    ));
    let seed = serde_json::to_vec(&fixture).unwrap();
    seed_saved_regex(&studio, cx, Locale::Vi, &seed);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    let bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let mode = "ea-text-mode-0";
    let trigger = "edit-regex-pattern";
    let result = "binding-source-match-pattern_09";

    click(cx, "edit-regex-source");
    click(cx, mode);
    studio.read_with(cx, |s, _| {
        let [row] = binding_form(s).rows.as_slice() else {
            panic!("one separately directed Regex Source");
        };
        assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "text")]);
        assert!(row.text_modes.is_some() && row.choices.len() == 12);
    });
    assert!(cx.debug_bounds("binding-source-filter").is_some());
    click(cx, "cancel-insert");
    assert!(cx.debug_bounds("edit-regex-matches-destination").is_some());
    assert!(cx.debug_bounds("edit-all-fields").is_none());

    let staged = |cx: &mut VisualTestContext, expected: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing() && !form.entry.can_insert());
            assert_eq!((form.entry.id, form.entry.version), ("text.regex", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one exact Regex Pattern Single");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "pattern")]);
            assert_eq!(row.field.ty, FieldType::Text);
            assert!(row.field.required);
            let expected_choices: Vec<_> = ["input_a".to_owned(), "input_b".to_owned()]
                .into_iter()
                .chain((0..10).map(|i| format!("pattern_{i:02}")))
                .collect();
            assert!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .eq(expected_choices.iter().map(String::as_str))
            );
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
        });
    };
    let check_query_focus = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let filter = binding_form(studio.read(app))
                .destination_filter
                .as_ref()
                .unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
        });
    };
    let search = |cx: &mut VisualTestContext| {
        click(cx, trigger);
        staged(cx, "input_b");
        assert!(cx.debug_bounds("binding-destination-filter").is_none());
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "saved Regex Pattern has no direct Workflow Input search"
        );
        cx.simulate_keystrokes("tab tab");
        cx.run_until_parked();
        check_query_focus(cx);
        for query in ["local_text", "read_only_record", "list_out"] {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(query);
            cx.run_until_parked();
            assert!(cx.debug_bounds("binding-source-filter-empty").is_some());
        }
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("MAU LAY PATTERN_09");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds(result).is_some());
        assert!(cx.debug_bounds("binding-source-match-pattern_08").is_none());
        staged(cx, "input_b");
        assert_eq!(snapshot(&studio, cx), before);
    };
    let check_result_focus = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let [row] = form.rows.as_slice() else {
                panic!("one current Pattern row");
            };
            let index = row
                .choices
                .iter()
                .position(|(id, _)| id.as_str() == "pattern_09")
                .unwrap();
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(filter.result_focus[index].is_rendered(w));
            assert!(filter.result_focus[index].is_focused(w));
        });
    };
    let keyboard_stage = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        check_result_focus(cx);
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        check_query_focus(cx);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        check_result_focus(cx);

        let space = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        staged(cx, "input_b");
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        cx.run_until_parked();
        staged(cx, "pattern_09");
        assert_eq!(snapshot(&studio, cx), before);
    };

    search(cx);
    keyboard_stage(cx);
    click(cx, mode);
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    let opaque = "  (] e\u{301}  ";
    let check_literal = |cx: &mut VisualTestContext, expected: &str| {
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let text = form.rows[0].literal().unwrap();
            assert!(text.focus_handle(app).is_focused(w));
            assert_eq!(text.read(app).value(), expected);
        });
    };
    check_literal(cx, "");
    cx.simulate_input(opaque);
    check_literal(cx, opaque);
    click(cx, mode);
    staged(cx, "pattern_09");
    click(cx, mode);
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    check_literal(cx, opaque);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    search(cx);
    let retired_session = studio.read_with(cx, |s, _| s.document_session.clone());
    let retired_target = studio.read_with(cx, |s, _| binding_form(s).edit.clone().unwrap());
    let raw_before = bytes(cx);
    seed_saved_regex(&studio, cx, Locale::Vi, &raw_before);
    studio.update_in(cx, |s, _, c| {
        assert!(!Rc::ptr_eq(&s.document_session, &retired_session));
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("regex").unwrap());
        assert!(draft.binding_target().as_ref() == Some(&retired_target));
        c.notify();
    });
    cx.run_until_parked();
    click(cx, result);
    staged(cx, "input_b");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    select(cx, 0);

    search(cx);
    keyboard_stage(cx);
    click(cx, "commit-insert");
    let mut saved = before.0.clone();
    saved["revision"] = json!(4);
    saved["body"][0]["inputs"]["pattern"] = json!({"kind":"variable","id":"pattern_09"});
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
    let raw = bytes(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(5);
    assert_eq!(snapshot(&studio, cx), (undone, 0));

    seed_saved_regex(&studio, cx, Locale::Vi, &raw);
    select(cx, 0);
    assert_eq!(bytes(cx), raw);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, trigger);
    staged(cx, "pattern_09");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_regex_source_and_pattern_direct_search_keep_two_distinct_transactions_in_memory(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    let mut fixture = saved_regex_fixture();
    fixture["variables"]
        .as_array_mut()
        .unwrap()
        .extend((0..10).map(
        |i| json!({"id":format!("direct_{i:02}"),"name":"Đầu vào","scope":"input","type":"Text"}),
    ));
    let seed = serde_json::to_vec(&fixture).unwrap();
    seed_saved_regex(&studio, cx, Locale::Vi, &seed);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    assert!(cx.debug_bounds("edit-regex-matches-destination").is_some());
    let mode = "ea-text-mode-0";
    let staged = |cx: &mut VisualTestContext, key: &str, expected: Option<&str>| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing() && !form.entry.can_insert());
            assert_eq!((form.entry.id, form.entry.version), ("text.regex", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one exact saved Regex input");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, key)]);
            assert!(row.field.required && row.field.ty == FieldType::Text);
            assert!(row.text_modes.is_some() && row.choices.len() == 12);
            assert!(!row.choices.iter().any(|(id, _)| {
                matches!(id.as_str(), "local_text" | "read_only_record" | "list_out")
            }));
            assert_eq!(row.selected().map(|(id, _)| id.as_str()), expected);
        });
    };
    let query_focus = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let filter = binding_form(studio.read(app))
                .destination_filter
                .as_ref()
                .unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
        });
    };
    let result_focus = |cx: &mut VisualTestContext, id: &str| {
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let index = form.rows[0]
                .choices
                .iter()
                .position(|(choice, _)| choice.as_str() == id)
                .unwrap();
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(filter.result_focus[index].is_rendered(w));
            assert!(filter.result_focus[index].is_focused(w));
            filter.result_focus[index].clone()
        })
    };
    let search = |cx: &mut VisualTestContext, key: &str, query: &str| {
        let (trigger, incumbent) = if key == "text" {
            ("edit-regex-source", None)
        } else {
            ("edit-regex-pattern", Some("input_b"))
        };
        click(cx, trigger);
        if key == "text" {
            studio.read_with(cx, |s, app| {
                let row = &binding_form(s).rows[0];
                assert_eq!(
                    row.literal().unwrap().read(app).value(),
                    "  Opaque e\u{301}  "
                );
            });
            assert!(cx.debug_bounds("binding-source-filter").is_none());
            click(cx, mode);
        }
        staged(cx, key, incumbent);
        assert!(cx.debug_bounds("binding-destination-filter").is_none());
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "saved Regex {key} has no direct Workflow Input search"
        );
        cx.simulate_keystrokes("tab tab");
        cx.run_until_parked();
        query_focus(cx);
        cx.simulate_input(query);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        staged(cx, key, incumbent);
    };
    let space = gpui::Keystroke::parse("space").unwrap();
    let press = |cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.run_until_parked();
    };
    let release = |cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: space.clone(),
        });
        cx.run_until_parked();
    };

    search(cx, "text", "DAU VAO DIRECT_09");
    assert!(cx.debug_bounds("binding-source-match-direct_09").is_some());
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    let old_paint = result_focus(cx, "direct_09");
    press(cx);
    staged(cx, "text", None);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);
    // Identical destination ID/query in a different directed input is not the old key press.
    search(cx, "pattern", "DAU VAO DIRECT_09");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    assert!(result_focus(cx, "direct_09") != old_paint);
    release(cx);
    staged(cx, "pattern", Some("input_b"));
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");

    search(cx, "text", "DAU VAO DIRECT_09");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    result_focus(cx, "direct_09");
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    query_focus(cx);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    result_focus(cx, "direct_09");
    press(cx);
    staged(cx, "text", None);
    release(cx);
    staged(cx, "text", Some("direct_09"));
    click(cx, mode);
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    studio.read_with(cx, |s, app| {
        let row = &binding_form(s).rows[0];
        assert_eq!(
            row.literal().unwrap().read(app).value(),
            "  Opaque e\u{301}  "
        );
    });
    click(cx, mode);
    staged(cx, "text", Some("direct_09"));
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");

    let mut source_only = before.0.clone();
    source_only["revision"] = json!(4);
    source_only["body"][0]["inputs"]["text"] = json!({"kind":"variable","id":"direct_09"});
    assert_eq!(snapshot(&studio, cx), (source_only.clone(), 1));

    search(cx, "pattern", "DAU VAO DIRECT_08");
    click(cx, "binding-source-match-direct_08");
    staged(cx, "pattern", Some("direct_08"));
    assert_eq!(snapshot(&studio, cx), (source_only.clone(), 1));
    click(cx, "commit-insert");
    let mut saved = source_only.clone();
    saved["revision"] = json!(5);
    saved["body"][0]["inputs"]["pattern"] = json!({"kind":"variable","id":"direct_08"});
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 2));
    let raw = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    source_only["revision"] = json!(6);
    assert_eq!(snapshot(&studio, cx), (source_only, 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut original = before.0;
    original["revision"] = json!(7);
    assert_eq!(snapshot(&studio, cx), (original, 0));

    seed_saved_regex(&studio, cx, Locale::Vi, &raw);
    select(cx, 0);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, "edit-regex-source");
    staged(cx, "text", Some("direct_09"));
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, "edit-regex-pattern");
    staged(cx, "pattern", Some("direct_08"));
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert_eq!(
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes()),
        raw
    );
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
fn assert_saved_regex_input_rejects_retired_query_release(
    cx: &mut TestAppContext,
    key: &'static str,
    opener: &'static str,
    expected_target: SavedFilterTarget,
) {
    use gpui::EntityInputHandler;

    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = setup(cx);
    cx.update(|w, _| w.activate_window());
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
    };
    let mut seed = saved_regex_fixture();
    seed["body"][0]["inputs"]["pattern"] =
        json!({"kind":"literal","value":{"type":"Text","value":"  [opaque e\u{301}  "}});
    seed["body"][0]["inputs"][key] = json!({"kind":"variable","id":"input_a"});
    let install = |cx: &mut VisualTestContext, raw: &[u8]| {
        seed_saved_regex(&studio, cx, Locale::Vi, raw);
        draw(cx);
        select(cx, 0);
    };
    install(cx, &serde_json::to_vec(&seed).unwrap());
    let before = snapshot(&studio, cx);
    click(cx, opener);
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    let query = cx.update(|w, app| {
        let s = studio.read(app);
        let form = binding_form(s);
        assert!(form.destination_filter_current(s));
        let filter = form.destination_filter.as_ref().unwrap();
        assert!(filter.target == expected_target);
        assert!(filter.input.focus_handle(app).is_focused(w));
        filter.input.clone()
    });
    cx.simulate_input("input_b");
    cx.simulate_keystrokes("tab");
    draw(cx);
    let selector = "binding-source-match-input_b";
    let center = cx
        .debug_bounds(selector)
        .expect("current exact Regex input match")
        .center();
    let member = |cx: &mut VisualTestContext, raw_query: &str| {
        assert!(
            cx.debug_bounds(selector)
                .expect("same exact result is painted")
                .contains(&center)
        );
        cx.update(|_, app| {
            let s = studio.read(app);
            let form = binding_form(s);
            assert!(form.destination_filter_current(s));
            assert_eq!((form.entry.id, form.entry.version), ("text.regex", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one exact saved Regex input");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, key)]);
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(
                form.scroll.bounds().contains(&center) && filter.scroll.bounds().contains(&center)
            );
            assert_eq!(filter.input.read(app).value(), raw_query);
            let visible = filter.visible_indices(row, app);
            let [only] = visible.as_slice() else {
                panic!("one exact match survives each query");
            };
            assert_eq!(row.choices[*only].0.as_str(), "input_b");
        });
    };
    let selected = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            binding_form(s).rows[0].selected().unwrap().0.clone()
        })
    };
    member(cx, "input_b");
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    });
    assert_eq!(selected(cx).as_str(), "input_a");
    // Like the existing JSON witness: let the native input callback edit and
    // return to the same spelling while the result remains under the pointer.
    // Final text, result ID, geometry, revision, action and session all match.
    for raw_query in ["INPUT_B", "input_b"] {
        studio.update_in(cx, |_, w, c| {
            query.update(c, |field, c| {
                let len = field.value().encode_utf16().count();
                field.replace_text_in_range(Some(0..len), raw_query, w, c);
            });
        });
        draw(cx);
        member(cx, raw_query);
    }
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
    });
    draw(cx);
    assert_eq!(
        selected(cx).as_str(),
        "input_a",
        "retired saved Regex {key} query press must not stage a surviving result",
    );
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, selector);
    assert_eq!(selected(cx).as_str(), "input_b");
    assert_eq!(snapshot(&studio, cx), before, "fresh click stages only");
    click(cx, "commit-insert");
    let mut saved = before.0.clone();
    saved["revision"] = json!(4);
    saved["body"][0]["inputs"][key]["id"] = json!("input_b");
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
    let encode = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let bytes = encode(cx);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    let mut original = before.0;
    original["revision"] = json!(5);
    assert_eq!(snapshot(&studio, cx), (original, 0));

    install(cx, &bytes);
    assert_eq!(encode(cx), bytes);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, opener);
    assert_eq!(selected(cx).as_str(), "input_b");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_regex_source_rejects_retired_query_release_and_applies_fresh_id_in_memory(
    cx: &mut TestAppContext,
) {
    assert_saved_regex_input_rejects_retired_query_release(
        cx,
        "text",
        "edit-regex-source",
        SavedFilterTarget::RegexSource,
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_regex_pattern_rejects_retired_query_release_and_applies_fresh_id_in_memory(
    cx: &mut TestAppContext,
) {
    assert_saved_regex_input_rejects_retired_query_release(
        cx,
        "pattern",
        "edit-regex-pattern",
        SavedFilterTarget::RegexPattern,
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_regex_matches_rebinds_writable_list_and_round_trips_in_memory(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let mut fixture = saved_regex_fixture();
    seed_saved_regex(
        &studio,
        cx,
        Locale::En,
        &serde_json::to_vec(&fixture).unwrap(),
    );
    select(cx, 0);
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    assert!(cx.debug_bounds("file-edit-0").is_none());
    let original = snapshot(&studio, cx);
    let trigger = "edit-regex-matches-destination";
    let choice = "regex-list-destination-choice";
    assert!(
        cx.debug_bounds(trigger).is_some(),
        "saved Regex Matches has no writable List Properties control"
    );
    click(cx, trigger);
    let check = |cx: &mut VisualTestContext, expected: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing() && !form.entry.can_insert());
            let [row] = form.rows.as_slice() else {
                panic!("exact saved Regex Matches Single");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Output, "matches")]);
            assert_eq!(row.field.ty, FieldType::List);
            assert!(row.field.required && row.input.is_none() && row.new_local.is_none());
            assert!(row.text_modes.is_none() && form.destination_filter.is_some());
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["a", "b", "c", "list_out"]
            );
        });
    };
    check(cx, "b");
    let retired = studio.read_with(cx, |s, _| binding_form(s).rows[0].focus.clone());
    click(cx, choice);
    check(cx, "c");
    cx.update(|w, _| {
        let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
            node["aria"]["role"] == "Button"
                && node["aria"]["label"]
                    .as_str()
                    .is_some_and(|label| label.contains("Same · b · c"))
        }));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, trigger);
    studio.update_in(cx, |s, w, c| s.cycle_binding_choice(0, &retired, w, c));
    check(cx, "b");
    // The exact rendered chooser owns one real key release, not key down/repeat.
    cx.update(|w, app| {
        let row = &binding_form(studio.read(app)).rows[0];
        assert!(row.focus.is_focused(w) && row.focus.is_rendered(w));
    });
    let space = gpui::Keystroke::parse("space").unwrap();
    for (from, to) in [("b", "c"), ("c", "list_out")] {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        check(cx, from);
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: space.clone(),
        });
        cx.run_until_parked();
        check(cx, to);
    }
    click(cx, "commit-insert");
    let (bound, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    let mut expected = original.0;
    expected["revision"] = bound["revision"].clone();
    expected["body"][0]["outputs"]["matches"] = json!("list_out");
    assert_eq!(bound, expected);
    let encode = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let raw = encode(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), bound);
    click(cx, trigger);
    click(cx, choice);
    check(cx, "a"); // wraps to a real ID, never to Unset
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), (bound, 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    expected["revision"] = undone["revision"].clone();
    expected["body"][0]["outputs"]["matches"] = json!("b");
    assert_eq!((undone, depth), (expected, 0));

    seed_saved_regex(&studio, cx, Locale::En, &raw);
    select(cx, 0);
    assert_eq!(encode(cx), raw);
    let reopened = snapshot(&studio, cx);
    assert_eq!(reopened.1, 0);
    click(cx, trigger);
    check(cx, "list_out");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), reopened);
    assert_eq!(encode(cx), raw);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());

    fixture["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|value| !matches!(value["id"].as_str(), Some("a" | "c" | "list_out")));
    seed_saved_regex(
        &studio,
        cx,
        Locale::En,
        &serde_json::to_vec(&fixture).unwrap(),
    );
    select(cx, 0);
    assert!(cx.debug_bounds("saved-regex-matches-passive").is_some());
    assert!(cx.debug_bounds(trigger).is_none());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_regex_matches_search_stages_only_the_exact_writable_list_before_apply_in_memory(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    let mut fixture = saved_regex_fixture();
    fixture["variables"].as_array_mut().unwrap().extend(
        (0..12)
            .map(|i| {
                json!({
                    "id":format!("list_pick_{i:02}"),
                    "name":"Kết quả",
                    "type":"List",
                    "scope":if i % 2 == 0 {"local"} else {"output"}
                })
            })
            .chain([
                json!({"id":"scope_refused","name":"Kết quả","type":"Text","scope":"input"}),
                json!({"id":"type_refused","name":"Kết quả","type":"Record","scope":"output"}),
            ]),
    );
    let seed = serde_json::to_vec(&fixture).unwrap();
    seed_saved_regex(&studio, cx, Locale::Vi, &seed);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    let trigger = "edit-regex-matches-destination";
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    let staged = |cx: &mut VisualTestContext, expected: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(form.editing() && !form.entry.can_insert());
            assert_eq!((form.entry.id, form.entry.version), ("text.regex", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one exact saved Regex Matches destination");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Output, "matches")]);
            assert!(row.field.required && row.field.ty == FieldType::List);
            assert!(row.input.is_none() && row.new_local.is_none() && row.text_modes.is_none());
            assert_eq!(row.choices.len(), 16);
            assert!(
                !row.choices
                    .iter()
                    .any(|(id, _)| { matches!(id.as_str(), "scope_refused" | "type_refused") })
            );
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
        });
    };
    let query = |cx: &mut VisualTestContext, text: &str| {
        cx.update(|w, app| {
            let filter = binding_form(studio.read(app))
                .destination_filter
                .as_ref()
                .unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(text);
        cx.run_until_parked();
    };
    let open = |cx: &mut VisualTestContext| {
        click(cx, trigger);
        staged(cx, "b");
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        assert!(
            cx.debug_bounds("binding-destination-filter").is_some(),
            "saved Regex Matches has no direct writable List search"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
    };
    let result = "binding-destination-match-list_pick_11";
    open(cx);
    for ineligible in ["scope_refused", "type_refused"] {
        query(cx, ineligible);
        assert!(
            cx.debug_bounds("binding-destination-filter-empty")
                .is_some()
        );
        staged(cx, "b");
    }
    query(cx, "KET QUA");
    assert!(
        cx.debug_bounds("binding-destination-filter-results")
            .is_some()
    );
    assert!(cx.debug_bounds(result).is_none()); // Beyond the first eight matches.
    query(cx, "KET QUA list_pick_11");
    assert!(cx.debug_bounds(result).is_some());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    staged(cx, "b");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, result);
    staged(cx, "list_pick_11");
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    open(cx);
    query(cx, "list_pick_11");
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.update(|w, app| {
        let form = binding_form(studio.read(app));
        let row = &form.rows[0];
        let index = row
            .choices
            .iter()
            .position(|(id, _)| id.as_str() == "list_pick_11")
            .unwrap();
        let focus = &form.destination_filter.as_ref().unwrap().result_focus[index];
        assert!(focus.is_rendered(w) && focus.is_focused(w));
    });
    let space = gpui::Keystroke::parse("space").unwrap();
    for held in [false, true] {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: held,
            prefer_character_input: false,
        });
    }
    cx.run_until_parked();
    staged(cx, "b");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
    cx.run_until_parked();
    staged(cx, "list_pick_11");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(4);
    expected["body"][0]["outputs"]["matches"] = json!("list_pick_11");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 1));
    let bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let raw = bytes(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), expected);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(5);
    assert_eq!(snapshot(&studio, cx), (undone, 0));
    seed_saved_regex(&studio, cx, Locale::Vi, &raw);
    select(cx, 0);
    click(cx, trigger);
    staged(cx, "list_pick_11");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (expected, 0));
    assert_eq!(bytes(cx), raw);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_format_template_home_end_edit_the_current_opaque_line(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let raw = format!(
        "first\r\none e\u{301}\r\ntwo 🧪\r\nthree target\r\n{}last",
        "still below the visible lines\r\n".repeat(22),
    );
    let wire = json!({
        "schema_version":1, "workflow_id":"saved_format_template_line_navigation", "name":"Text",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Template","type":"Text","scope":"input"},
            {"id":"read_only_record","name":"Record","type":"Record","scope":"input"},
            {"id":"result","name":"Result","type":"Text","scope":"output"}
        ],
        "body":[{"id":"format","kind":"action","action":"text.format","version":1,
            "inputs":{
                "template":{"kind":"literal","value":{"type":"Text","value":raw}},
                "values":{"kind":"variable","id":"read_only_record"}
            },
            "outputs":{"text":"result"}
        }]
    });
    let trigger = "edit-text-format-template";
    let locale = Locale::Vi;
    let OpenedWorkflow::Editable(document) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("exact pre-existing saved Text literals must reopen");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(document))),
            "Synthetic multiline Text",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    let before = snapshot(&studio, cx);

    let stage = |cx: &mut VisualTestContext, value: &str| {
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let [row] = form.rows.as_slice() else {
                panic!("one saved directed literal field");
            };
            assert!(form.editing() && !form.entry.can_insert());
            assert_eq!((form.entry.id, form.entry.version), ("text.format", 1));
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "template")]);
            let editor = row.literal().unwrap();
            assert!(editor.focus_handle(app).is_focused(w));
            assert_eq!(editor.read(app).value(), value);
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let exact_label = label(row.field, locale);
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "TextInput" && node["aria"]["label"] == exact_label
            }));
        });
    };
    click(cx, trigger);
    stage(cx, &raw); // Real initial focus; no test-only focus or caret call.
    cx.simulate_keystrokes("down down down end");
    cx.simulate_input("]");
    cx.run_until_parked();
    let end_local = raw.replacen("three target\r\n", "three target]\r\n", 1);
    stage(cx, &end_local); // Stock End appends to last, not this logical line.
    cx.simulate_keystrokes("home");
    cx.simulate_input("[");
    cx.run_until_parked();
    let range_local = end_local.replacen("three target]", "[three target]", 1);
    stage(cx, &range_local);
    cx.simulate_keystrokes("ctrl-end");
    cx.simulate_input(">");
    cx.simulate_keystrokes("ctrl-home");
    cx.simulate_input("<");
    cx.run_until_parked();
    let edited_text = format!("<{range_local}>");
    stage(cx, &edited_text);
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, "commit-insert");
    let (edited, depth) = snapshot(&studio, cx);
    let mut expected = before.0.clone();
    expected["revision"] = edited["revision"].clone();
    expected["body"][0]["inputs"]["template"] =
        json!({"kind":"literal","value":{"type":"Text","value":edited_text}});
    assert_eq!((edited, depth), (expected.clone(), before.1 + 1));
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("the applied Template's canonical workflow bytes must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);

    click(cx, trigger);
    stage(cx, &edited_text);
    cx.simulate_keystrokes("down down down end");
    cx.simulate_input("?");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = before.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, before.1));
}

#[gpui::test]
fn saved_format_template_opens_with_passive_output_and_rejects_a_retired_mode(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version":1, "workflow_id":"format_saved_template_single", "name":"Text",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"first","name":"Template","type":"Text","scope":"input"},
            {"id":"second","name":"Template","type":"Text","scope":"input"},
            {"id":"values","name":"Record","type":"Record","scope":"input"},
            {"id":"result","name":"Template","type":"Text","scope":"output"}
        ],
        "body":[{"id":"format","kind":"action","action":"text.format","version":1,
            "inputs":{"template":{"kind":"literal","value":{"type":"Text","value":"  {opaque} Cafe\u{301}  "}},
                "values":{"kind":"variable","id":"values"}},
            "outputs":{"text":"result"}
        }]
    });
    let OpenedWorkflow::Editable(workflow) =
        decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
    else {
        panic!("expected already-authored Template with one exact output");
    };
    studio.update_in(cx, |s, w, app| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Text",
            w,
            app,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    let before = snapshot(&studio, cx);
    assert!(cx.debug_bounds("saved-format-output-passive").is_some());
    for absent in [
        "edit-text-format-output",
        "edit-text-format-values",
        "file-edit-0",
        "edit-all-fields",
    ] {
        assert!(cx.debug_bounds(absent).is_none(), "{absent}");
    }

    let trigger = "edit-text-format-template";
    assert!(
        cx.debug_bounds(trigger).is_some(),
        "the existing Template opens even while its exact output is passive"
    );
    click(cx, trigger);
    let retired = studio.read_with(cx, |s, app| {
        let form = binding_form(s);
        assert!(form.editing() && !form.entry.can_insert());
        let [row] = form.rows.as_slice() else {
            panic!("only the saved Template may be edited");
        };
        assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "template")]);
        assert_eq!(row.field.ty, FieldType::Text);
        assert_eq!(
            row.literal().unwrap().read(app).value(),
            "  {opaque} Cafe\u{301}  "
        );
        assert!(row.new_local.is_none());
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        row.focus.clone()
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| assert!(s.picker.is_none()));
    cx.update(|w, app| assert!(studio.read(app).file_focus[1].is_focused(w)));

    click(cx, trigger);
    studio.update_in(cx, |s, w, c| s.cycle_binding_choice(0, &retired, w, c));
    studio.read_with(cx, |s, app| {
        let row = &binding_form(s).rows[0];
        assert!(row.focus != retired);
        assert_eq!(
            row.literal().unwrap().read(app).value(),
            "  {opaque} Cafe\u{301}  "
        );
        assert!(row.selected().is_none());
    });
    click(cx, "ea-text-mode-0");
    click(cx, "ea-text-variable-0");
    click(cx, "ea-text-variable-0");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            binding_form(s).rows[0].selected().unwrap().0.as_str(),
            "second"
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["template"] = json!({"kind":"variable","id":"second"});
    assert_eq!(snapshot(&studio, cx), (expected, 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, 0));
}

#[cfg(debug_assertions)]
fn exercise_saved_format_template_size_retry(
    cx: &mut TestAppContext,
    locale: Locale,
    compact: bool,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    const OVER_LIMIT_ID: &str = "long_workflow_input_id_format_template_over_budget";

    let (studio, cx) = setup(cx);
    cx.simulate_resize(if compact {
        size(px(911.), px(640.))
    } else {
        size(px(1320.), px(820.))
    });
    let template = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let fixture = json!({
        "schema_version":1, "workflow_id":"format_template_wire_retry", "name":"Text",
        "revision":7, "resources":[], "subflows":[],
        "layout":{"positions":{},"groups":[{"id":"padding","name":"p","members":[]}]},
        "variables":[
            {"id":OVER_LIMIT_ID,"name":"Template input","type":"Text","scope":"input"},
            {"id":"wrong_scope","name":"Private text","type":"Text","scope":"local"},
            {"id":"values","name":"Record input","type":"Record","scope":"input"},
            {"id":"result","name":"Result","type":"Text","scope":"output"}
        ],
        "body":[{"id":"format","kind":"action","action":"text.format","version":1,
            "inputs":{"template":template("x"),"values":{"kind":"variable","id":"values"}},
            "outputs":{"text":"result"}
        }]
    });
    let editable = |bytes: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
            panic!("expected editable Format Template fixture");
        };
        workflow
    };
    let canonical_small = editable(&serde_json::to_vec(&fixture).unwrap())
        .to_bytes()
        .unwrap();
    let mut seed: Value = serde_json::from_slice(&canonical_small).unwrap();
    let frame = serde_json::to_vec(&seed).unwrap().len() - 1; // subtract the one-byte padding seed
    seed["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - 1 - frame));
    let body = serde_json::to_vec(&seed).unwrap();
    assert!(body.len() == MAX_WORKFLOW_BYTES - 1);
    let workflow = editable(&body);
    let incumbent = workflow.to_bytes().unwrap();
    assert_eq!(incumbent.len(), MAX_WORKFLOW_BYTES);
    assert!(incumbent.strip_suffix(b"\n") == Some(body.as_slice()));

    let projected = |binding: Value| {
        let mut value = seed.clone();
        value["revision"] = json!(8);
        value["body"][0]["inputs"]["template"] = binding;
        serde_json::to_vec(&value).unwrap()
    };
    let escaped = "\"\"";
    assert_eq!(projected(template(escaped)).len(), MAX_WORKFLOW_BYTES + 2);
    assert!(projected(json!({"kind":"variable","id":OVER_LIMIT_ID})).len() > MAX_WORKFLOW_BYTES);
    let exact = projected(template("ok"));
    assert_eq!(exact.len(), MAX_WORKFLOW_BYTES);

    studio.update_in(cx, |s, w, app| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Text",
            w,
            app,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    cx.update(|w, _| assert_eq!(Studio::compact(w), compact));
    let snapshot = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().undo_depth())
        })
    };
    assert!(snapshot(cx).0 == incumbent && snapshot(cx).1 == 0);
    let expected_message = match locale {
        Locale::En => {
            "This edit would exceed the workflow size limit. Remove some content and try again."
        }
        Locale::Vi => {
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại."
        }
    };

    click(cx, "edit-text-format-template");
    studio.read_with(cx, |s, app| {
        let form = binding_form(s);
        assert!(form.editing() && !form.entry.can_insert());
        assert_eq!((form.entry.id, form.entry.version), ("text.format", 1));
        let [row] = form.rows.as_slice() else {
            panic!("exact Template field only");
        };
        assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "template")]);
        assert_eq!(row.literal().unwrap().read(app).value(), "x");
        assert!(row.new_local.is_none() && row.selected().is_none());
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            [OVER_LIMIT_ID]
        );
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(escaped);
    click(cx, "commit-insert");
    assert!(snapshot(cx) == (incumbent.clone(), 0));
    cx.update(|w, app| {
        let s = studio.read(app);
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(expected_message),
            "saved Template literal capacity is not a stale edit"
        );
        let input = binding_form(s).rows[0].literal().unwrap();
        assert_eq!(input.read(app).value(), escaped);
        assert!(input.focus_handle(app).is_focused(w));
    });

    click(cx, "ea-text-mode-0");
    click(cx, "ea-text-variable-0");
    click(cx, "commit-insert");
    assert!(snapshot(cx) == (incumbent.clone(), 0));
    cx.update(|w, app| {
        let s = studio.read(app);
        let row = &binding_form(s).rows[0];
        assert_eq!(s.picker.as_ref().unwrap().error, Some(expected_message));
        assert!(row.literal().is_none());
        assert_eq!(row.selected().unwrap().0.as_str(), OVER_LIMIT_ID);
        assert!(row.variable_focus().unwrap().is_focused(w));
    });
    click(cx, "ea-text-mode-0");
    studio.read_with(cx, |s, app| {
        let row = &binding_form(s).rows[0];
        assert_eq!(row.literal().unwrap().read(app).value(), escaped);
        assert!(row.selected().is_none());
    });
    cx.simulate_keystrokes("shift-tab ctrl-a");
    cx.simulate_input("ok");
    click(cx, "commit-insert");
    let (saved, depth) = snapshot(cx);
    assert!(saved == exact && depth == 1);
    assert!(
        !saved.ends_with(b"\n"),
        "an exact-cap compact frame omits LF"
    );
    let reopened = editable(&saved);
    assert!(reopened.to_bytes().unwrap() == saved);
    assert_eq!(reopened.editor().undo_depth(), 0);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(cx);
    seed["revision"] = json!(9);
    assert!(serde_json::from_slice::<Value>(&undone).unwrap() == seed && depth == 0);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_format_template_size_diagnostic_retries_literal_and_variable_en(cx: &mut TestAppContext) {
    exercise_saved_format_template_size_retry(cx, Locale::En, false);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_format_template_size_diagnostic_retries_literal_and_variable_vi(cx: &mut TestAppContext) {
    exercise_saved_format_template_size_retry(cx, Locale::Vi, true);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_replace_and_sanitize_required_destinations_wrap_without_an_unset_state(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    for (locale, compact, action, output, selector) in [
        (Locale::En, false, "text.replace", "text", "file-edit-3"),
        (
            Locale::Vi,
            true,
            "text.sanitize_filename",
            "name",
            "file-edit-1",
        ),
    ] {
        cx.simulate_resize(if compact {
            size(px(911.), px(640.))
        } else {
            size(px(1320.), px(820.))
        });
        let mut inputs = json!({
            "text":{"kind":"literal","value":{"type":"Text","value":"  Draft/0007  "}}
        });
        if action == "text.replace" {
            inputs["from"] = json!({"kind":"literal","value":{"type":"Text","value":"/"}});
            inputs["to"] = json!({"kind":"literal","value":{"type":"Text","value":""}});
        }
        let wire = json!({
            "schema_version":1, "workflow_id":"saved_text_result", "name":"Synthetic text result",
            "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
            "variables":[
                {"id":"input","name":"Same","type":"Text","scope":"input"},
                {"id":"another_type","name":"Same","type":"Boolean","scope":"output"},
                {"id":"local_result","name":"Same","type":"Text","scope":"local"},
                {"id":"workflow_result","name":"Same","type":"Text","scope":"output"}
            ],
            "body":[{
                "id":"step","kind":"action","action":action,"version":1,
                "inputs":inputs,"outputs":{(output):"workflow_result"}
            }]
        });
        let install = |cx: &mut VisualTestContext, wire: &Value| {
            let OpenedWorkflow::Editable(draft) =
                decode(&serde_json::to_vec(wire).unwrap()).unwrap()
            else {
                panic!("valid saved Text action and its existing writable output")
            };
            studio.update_in(cx, |s, w, c| {
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(draft))),
                    "Saved result",
                    w,
                    c,
                );
                s.locale = locale;
            });
            cx.run_until_parked();
            select(cx, 0);
        };
        let open_output = |cx: &mut VisualTestContext| click(cx, selector);
        let selected = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                assert_eq!((form.entry.id, form.entry.version), (action, 1));
                assert!(form.editing());
                let [row] = form.rows.as_slice() else {
                    panic!("one saved destination")
                };
                assert_eq!(
                    (&row.field.role, row.field.key),
                    (&FieldRole::Output, output)
                );
                assert!(row.field.required && row.new_local.is_none() && row.literal().is_none());
                row.selected().map(|(id, _)| id.as_str().to_owned())
            })
        };
        let advance = |cx: &mut VisualTestContext| {
            studio.update_in(cx, |s, w, c| {
                let form = binding_form(s);
                let focus = &form.rows[0].focus;
                assert!(focus.is_rendered(w));
                w.focus(focus, c);
                form.reveal_focus(w, c);
            });
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
        };
        install(cx, &wire);
        let before = snapshot(&studio, cx);
        assert_eq!(before, (wire.clone(), 0));
        open_output(cx);
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert_eq!(
                form.rows[0]
                    .choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["local_result", "workflow_result"]
            );
        });
        assert_eq!(selected(cx).as_deref(), Some("workflow_result"));
        advance(cx);
        assert_eq!(
            selected(cx).as_deref(),
            Some("local_result"),
            "{action}: wrapping a saved required output must not stage Unset"
        );
        advance(cx);
        assert_eq!(selected(cx).as_deref(), Some("workflow_result"));
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        open_output(cx);
        advance(cx);
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);
        open_output(cx);
        advance(cx);
        click(cx, "commit-insert");
        let (actual, undo) = snapshot(&studio, cx);
        let mut expected = wire.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"][output] = json!("local_result");
        assert_eq!((actual, undo), (expected.clone(), 1));

        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let reopened: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(reopened, expected);
        select(cx, 0);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut original = wire.clone();
        original["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (original, 0));
        install(cx, &reopened);
        assert_eq!(snapshot(&studio, cx), (expected, 0));

        let mut one = wire;
        one["variables"]
            .as_array_mut()
            .unwrap()
            .retain(|var| var["id"] != "local_result");
        install(cx, &one);
        open_output(cx);
        advance(cx);
        assert_eq!(selected(cx).as_deref(), Some("workflow_result"));
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), (one, 0));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_confirm_v2_insert_reuses_typed_form_without_prompt_or_saved_edit(
    cx: &mut TestAppContext,
) {
    use lensweft_catalog::{Availability, SYSTEM_CONFIRM_AUTHORING_VERSION, SYSTEM_CONFIRM_ID};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1, "workflow_id":"factory_confirm", "name":"Factory Confirm",
        "revision":3, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"message_input","name":"Same","type":"Text","scope":"input"},
            {"id":"message_local","name":"Same","type":"Text","scope":"local"},
            {"id":"bool_input","name":"Same","type":"Boolean","scope":"input"},
            {"id":"bool_local","name":"Same","type":"Boolean","scope":"local"},
            {"id":"bool_output","name":"Same","type":"Boolean","scope":"output"},
            {"id":"text_output","name":"Same","type":"Text","scope":"output"}
        ], "body":[]
    });
    let install = |cx: &mut VisualTestContext| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("synthetic workflow remains editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Factory Confirm",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
    };
    let open = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("a");
        cx.simulate_input(SYSTEM_CONFIRM_ID);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    };
    let input = |cx: &mut VisualTestContext, index: usize, value: &str| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[index].literal().unwrap().focus_handle(c), c);
            form.reveal_focus(w, c);
            c.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(value);
        cx.run_until_parked();
    };
    let select_output = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[2].focus, c);
            form.reveal_focus(w, c);
            c.notify();
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("confirm-approval-destination").is_some());
        cx.simulate_keystrokes("space space");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert_eq!(
                binding_form(s).rows[2].selected().unwrap().0.as_str(),
                "bool_output"
            );
        });
    };

    install(cx);
    let original = snapshot(&studio, cx);
    open(cx);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!(
            (form.entry.id, form.entry.version),
            (SYSTEM_CONFIRM_ID, SYSTEM_CONFIRM_AUTHORING_VERSION)
        );
        assert!(form.entry.factory_insert_only() && !form.editing());
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        let rows: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&rows),
            [
                (&FieldRole::Input, "message"),
                (&FieldRole::Input, "timeout"),
                (&FieldRole::Output, "approved"),
            ]
        );
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        assert!(
            rows.iter()
                .all(|field| saved_form_fields(form.entry, FormMode::Single(field)).is_none())
        );
        assert!(
            form.rows[0]
                .text_modes
                .as_ref()
                .is_some_and(|m| !m.allow_unset)
        );
        let choices = |index: usize| {
            form.rows[index]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(choices(0), ["message_input"]);
        assert!(choices(1).is_empty());
        assert!(form.rows[1].literal().is_some());
        assert_eq!(choices(2), ["bool_local", "bool_output"]);
        assert!(form.rows[2].selected().is_none() && form.rows[2].new_local.is_none());
    });
    assert_eq!(
        lensweft_catalog::availability(SYSTEM_CONFIRM_ID, Some(SYSTEM_CONFIRM_AUTHORING_VERSION)),
        Availability::Unsupported
    );
    assert!(std::ptr::eq(
        lensweft_catalog::lookup(SYSTEM_CONFIRM_ID).unwrap(),
        lensweft_catalog::resolve(SYSTEM_CONFIRM_ID, Some(1)).unwrap()
    ));

    input(cx, 0, "  [opaque Việt 07]  ");
    for invalid in [None, Some("0"), Some("1.5")] {
        if let Some(value) = invalid {
            input(cx, 1, value);
        }
        click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(s.locale.label(typed_editors::CONFIRM_TIMEOUT_REQUIRED))
            );
        });
        assert_eq!(snapshot(&studio, cx), original);
    }
    input(cx, 1, "25");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::SelectBoolean))
        );
    });
    assert_eq!(snapshot(&studio, cx), original);
    select_output(cx);

    // Replace the document with exactly the same wire and revision. The old form can
    // still be painted, but the session pin must refuse the retained Apply gesture.
    install(cx);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), original);
    click(cx, "cancel-insert");
    studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
    cx.run_until_parked();

    open(cx);
    let message = "  [opaque Việt 07]  ";
    input(cx, 0, message);
    input(cx, 1, "25");
    select_output(cx);
    click(cx, "commit-insert");
    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], original.0["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let step = &inserted["body"][0];
    assert_eq!(step["action"], SYSTEM_CONFIRM_ID);
    assert_eq!(step["version"], SYSTEM_CONFIRM_AUTHORING_VERSION);
    assert_eq!(
        step["inputs"]["message"],
        json!({"kind":"literal","value":{"type":"Text","value":message}})
    );
    assert_eq!(
        step["inputs"]["timeout"],
        json!({"kind":"literal","value":{"type":"Duration","value":25}})
    );
    assert_eq!(step["outputs"]["approved"], "bool_output");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let lensweft_editor::Node::Action { action, .. } = draft.selected_node().unwrap() else {
            panic!("inserted Confirm is selected");
        };
        assert!(crate::catalog::binding_entry(action).is_none());
        assert!(!crate::studio::portable_draft::eligible(draft.document()));
        assert!(!crate::studio::portable_split_draft::eligible(
            draft.document()
        ));
    });

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = original.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_rename_v2_insert_binds_existing_paths_and_requires_explicit_fail(
    cx: &mut TestAppContext,
) {
    use lensweft_catalog::{Availability, FILE_RENAME_AUTHORING_VERSION, FILE_RENAME_ID};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version":1, "workflow_id":"factory_rename", "name":"Factory Rename",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"source", "name":"Same", "type":"FilePath", "scope":"input"},
            {"id":"wrong_source", "name":"Same", "type":"Text", "scope":"input"},
            {"id":"local", "name":"Same", "type":"FilePath", "scope":"local"},
            {"id":"out", "name":"Same", "type":"FilePath", "scope":"output"},
            {"id":"wrong_out", "name":"Same", "type":"Text", "scope":"output"}
        ], "body":[]
    });
    let install = |cx: &mut VisualTestContext| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic workflow remains editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Factory Rename",
                w,
                c,
            );
        });
        cx.run_until_parked();
    };
    let open_library = |cx: &mut VisualTestContext| {
        if !cx.update(|w, app| studio.read(app).show_panel(Panel::Actions, w)) {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        cx.update(|w, app| {
            let focus = studio.read(app).library_search.focus_handle(app);
            w.focus(&focus, app);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(FILE_RENAME_ID);
        cx.run_until_parked();
        click(cx, "library-file.rename");
    };
    let choose = |cx: &mut VisualTestContext, index: usize, selector: &'static str| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[index].focus, c);
            form.reveal_focus(w, c);
            c.notify();
        });
        // TestApp does not paint the scroll reveal from run_until_parked alone.
        // Consume the real scheduled frames before checking the live control.
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
        assert!(cx.debug_bounds(selector).is_some(), "unpainted {selector}");
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            assert!(form.rows[index].focus.is_rendered(w));
            assert!(form.rows[index].focus.is_focused(w));
        });
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
    };
    let name = |cx: &mut VisualTestContext, raw: &str| {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(&form.rows[1].literal().unwrap().focus_handle(c), c);
            form.reveal_focus(w, c);
            c.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(raw);
        cx.run_until_parked();
    };
    let stage = |cx: &mut VisualTestContext| {
        choose(cx, 0, "rename-source-input");
        name(cx, "  e\u{301} Đ  ");
        choose(cx, 2, "rename-collision-policy");
        choose(cx, 3, "rename-file-destination");
        choose(cx, 3, "rename-file-destination");
    };

    install(cx);
    let before = snapshot(&studio, cx);
    open_library(cx);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!(
            (form.entry.id, form.entry.version),
            (FILE_RENAME_ID, FILE_RENAME_AUTHORING_VERSION)
        );
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        assert!(form.entry.factory_insert_only() && !form.editing());
        let fields: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&fields),
            [
                (&FieldRole::Input, "source"),
                (&FieldRole::Input, "name"),
                (&FieldRole::Input, "collision"),
                (&FieldRole::Output, "file"),
            ]
        );
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        // The Insert contract and generic Edit All remain unchanged. Only the
        // exact saved source, basename and destination get a directed Single.
        for field in fields {
            assert_eq!(
                saved_form_fields(form.entry, FormMode::Single(field)).is_some(),
                field.key != "collision",
            );
        }
        let choices = |index: usize| {
            form.rows[index]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(choices(0), ["source"]);
        assert!(form.rows[0].literal().is_none() && form.rows[0].selected().is_none());
        assert!(choices(1).is_empty() && form.rows[1].literal().is_some());
        assert!(choices(2).is_empty() && form.rows[2].literal().is_none());
        assert_eq!(form.rows[2].index, 0, "collision is not defaulted");
        assert_eq!(choices(3), ["local", "out"]);
        assert!(form.rows[3].selected().is_none() && form.rows[3].new_local.is_none());
    });

    choose(cx, 0, "rename-source-input");
    name(cx, "  e\u{301} Đ  ");
    choose(cx, 3, "rename-file-destination");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(CHOOSE_FILE_COLLISION))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    choose(cx, 2, "rename-collision-policy");
    name(cx, "not/a basename");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    name(cx, "  e\u{301} Đ  ");

    // Same wire and revision do not give a retained form authority over a new visit.
    install(cx);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    open_library(cx);
    stage(cx);
    click(cx, "commit-insert");

    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], before.0["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let action = &inserted["body"][0];
    assert_eq!(action["action"], FILE_RENAME_ID);
    assert_eq!(action["version"], FILE_RENAME_AUTHORING_VERSION);
    assert_eq!(
        action["inputs"]["source"],
        json!({"kind":"variable","id":"source"})
    );
    assert_eq!(
        action["inputs"]["name"],
        json!({"kind":"literal","value":{"type":"Text","value":"  e\u{301} Đ  "}})
    );
    assert_eq!(
        action["inputs"]["collision"],
        json!({"kind":"literal","value":{"type":"Text","value":"fail"}})
    );
    assert_eq!(action["outputs"]["file"], "out");
    assert_eq!(
        lensweft_catalog::availability(FILE_RENAME_ID, Some(FILE_RENAME_AUTHORING_VERSION)),
        Availability::Unsupported
    );
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(
            matches!(draft.selected_node(), Some(Node::Action { action, .. })
            if crate::catalog::binding_entry(action).is_none())
        );
        assert!(!portable_draft::eligible(draft.document()));
        assert!(!portable_split_draft::eligible(draft.document()));
    });
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = before.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_pdf_extract_insert_keeps_typed_page_order_and_one_undo_without_io(
    cx: &mut TestAppContext,
) {
    use lensweft_catalog::{Availability, availability};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version":1, "workflow_id":"factory_pdf_extract", "name":"Factory PDF Extract",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"input_path", "name":"Same", "type":"FilePath", "scope":"input"},
            {"id":"local_file", "name":"Same", "type":"FilePath", "scope":"local"},
            {"id":"out_file", "name":"Same", "type":"FilePath", "scope":"output"},
            {"id":"list_result", "name":"Same", "type":"List", "scope":"output"}
        ], "body":[]
    });
    let install = |cx: &mut VisualTestContext| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic workflow mounts");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Factory PDF Extract",
                w,
                c,
            );
        });
        cx.run_until_parked();
    };
    let open_library = |cx: &mut VisualTestContext| {
        if !cx.update(|w, app| studio.read(app).show_panel(Panel::Actions, w)) {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        cx.update(|w, app| {
            let focus = studio.read(app).library_search.focus_handle(app);
            w.focus(&focus, app);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("pdf.extract_pages");
        cx.run_until_parked();
        click(cx, "library-pdf.extract_pages");
    };
    // The stock Rename witness proved TestApp must consume scheduled frames
    // to actually paint the form's scroll reveal. Confirm rendered focus.
    let focus_row = |cx: &mut VisualTestContext, index: usize, literal: bool| {
        let focus = studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            let row = &form.rows[index];
            let focus = if literal {
                row.literal().unwrap().focus_handle(c)
            } else {
                row.focus.clone()
            };
            w.focus(&focus, c);
            form.reveal_focus(w, c);
            c.notify();
            focus
        });
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
        cx.update(|w, _| {
            assert!(focus.is_rendered(w), "unpainted row {index}");
            assert!(focus.is_focused(w), "unfocused row {index}");
        });
    };
    let fill = |cx: &mut VisualTestContext, index: usize, raw: &str| {
        focus_row(cx, index, true);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(raw);
        cx.run_until_parked();
    };
    let choose = |cx: &mut VisualTestContext, index: usize, selector: &'static str| {
        focus_row(cx, index, false);
        assert!(cx.debug_bounds(selector).is_some(), "missing {selector}");
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
    };
    let path = "  synthetic source Đ  ";
    let destination = "  synthetic target e\u{301}  ";

    install(cx);
    let before = snapshot(&studio, cx);
    open_library(cx);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!(
            (form.entry.id, form.entry.version),
            ("pdf.extract_pages", 1)
        );
        assert!(form.entry.factory_insert_only() && !form.editing());
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        let rows: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&rows),
            [
                (&FieldRole::Input, "path"),
                (&FieldRole::Input, "pages"),
                (&FieldRole::Input, "destination"),
                (&FieldRole::Input, "collision"),
                (&FieldRole::Output, "file"),
            ]
        );
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        assert!(
            rows.iter()
                .all(|field| saved_form_fields(form.entry, FormMode::Single(field)).is_none())
        );
        assert!(
            form.rows[..3]
                .iter()
                .all(|row| row.choices.is_empty() && row.literal().is_some())
        );
        assert_eq!(form.rows[3].index, 0);
        assert!(form.rows[3].literal().is_none());
        assert_eq!(
            form.rows[4]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["local_file", "out_file"]
        );
        assert!(form.rows[4].new_local.is_none() && form.rows[4].selected().is_none());
    });

    fill(cx, 0, path);
    fill(cx, 1, "7\n7");
    fill(cx, 2, destination);
    choose(cx, 4, "pdf-extract-file-destination");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(typed_editors::PDF_PAGE_LINES_REQUIRED))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);

    fill(cx, 1, "7\n2\n1000000");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(CHOOSE_FILE_COLLISION))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);

    choose(cx, 3, "pdf-extract-collision-policy");
    fill(cx, 2, path);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(PDF_DISTINCT_PATHS_REQUIRED))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    fill(cx, 2, destination);

    install(cx);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");

    open_library(cx);
    fill(cx, 0, path);
    fill(cx, 1, "7\n2\n1000000");
    fill(cx, 2, destination);
    choose(cx, 3, "pdf-extract-collision-policy");
    choose(cx, 4, "pdf-extract-file-destination");
    choose(cx, 4, "pdf-extract-file-destination");
    click(cx, "commit-insert");

    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], before.0["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let step = &inserted["body"][0];
    assert_eq!(step["action"], "pdf.extract_pages");
    assert_eq!(step["version"], 1);
    assert_eq!(step["outputs"], json!({"file":"out_file"}));
    assert_eq!(
        step["inputs"],
        json!({
            "path":{"kind":"literal","value":{"type":"FilePath","value":path}},
            "pages":{"kind":"literal","value":{"type":"List","value":[
                {"type":"Integer","value":"7"},{"type":"Integer","value":"2"},{"type":"Integer","value":"1000000"}
            ]}},
            "destination":{"kind":"literal","value":{"type":"FilePath","value":destination}},
            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
        })
    );
    assert_eq!(
        availability("pdf.extract_pages", Some(1)),
        Availability::Unsupported
    );
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(
            matches!(draft.selected_node(), Some(Node::Action { action, .. })
            if crate::catalog::binding_entry(action).is_none())
        );
        assert!(!portable_draft::eligible(draft.document()));
        assert!(!portable_split_draft::eligible(draft.document()));
    });
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = before.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_pdf_split_insert_keeps_typed_folder_and_list_destination_without_io(
    cx: &mut TestAppContext,
) {
    use lensweft_catalog::{Availability, availability};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version":1, "workflow_id":"factory_pdf_split", "name":"Factory PDF Split",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"input_path", "name":"Same", "type":"FilePath", "scope":"input"},
            {"id":"wrong_file", "name":"Same", "type":"FilePath", "scope":"output"},
            {"id":"local_list", "name":"Same", "type":"List", "scope":"local"},
            {"id":"out_list", "name":"Same", "type":"List", "scope":"output"}
        ], "body":[]
    });
    let install = |cx: &mut VisualTestContext| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic workflow mounts");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Factory PDF Split",
                w,
                c,
            );
        });
        cx.run_until_parked();
    };
    let open_library = |cx: &mut VisualTestContext| {
        if !cx.update(|w, app| studio.read(app).show_panel(Panel::Actions, w)) {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        cx.update(|w, app| {
            let focus = studio.read(app).library_search.focus_handle(app);
            w.focus(&focus, app);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("pdf.split");
        cx.run_until_parked();
        click(cx, "library-pdf.split");
    };
    // The stock Rename witness proved TestApp must consume scheduled frames
    // to actually paint the form's scroll reveal. Confirm rendered focus.
    let focus_row = |cx: &mut VisualTestContext, index: usize, literal: bool| {
        let focus = studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            let row = &form.rows[index];
            let focus = if literal {
                row.literal().unwrap().focus_handle(c)
            } else {
                row.focus.clone()
            };
            w.focus(&focus, c);
            form.reveal_focus(w, c);
            c.notify();
            focus
        });
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
        cx.update(|w, _| {
            assert!(focus.is_rendered(w), "unpainted row {index}");
            assert!(focus.is_focused(w), "unfocused row {index}");
        });
    };
    let fill = |cx: &mut VisualTestContext, index: usize, raw: &str| {
        focus_row(cx, index, true);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(raw);
        cx.run_until_parked();
    };
    let choose = |cx: &mut VisualTestContext, index: usize, selector: &'static str| {
        focus_row(cx, index, false);
        assert!(cx.debug_bounds(selector).is_some(), "missing {selector}");
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
    };
    let path = "  synthetic source Đ  ";
    let destination = "  synthetic target e\u{301}  ";

    install(cx);
    let before = snapshot(&studio, cx);
    open_library(cx);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!((form.entry.id, form.entry.version), ("pdf.split", 1));
        assert!(form.entry.factory_insert_only() && !form.editing());
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        let rows: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&rows),
            [
                (&FieldRole::Input, "path"),
                (&FieldRole::Input, "pages"),
                (&FieldRole::Input, "folder"),
                (&FieldRole::Input, "collision"),
                (&FieldRole::Output, "files"),
            ]
        );
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        assert!(
            rows.iter()
                .all(|field| saved_form_fields(form.entry, FormMode::Single(field)).is_none())
        );
        assert!(
            form.rows[..3]
                .iter()
                .all(|row| row.choices.is_empty() && row.literal().is_some())
        );
        assert_eq!(form.rows[3].index, 0);
        assert!(form.rows[3].literal().is_none());
        assert_eq!(
            form.rows[4]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["local_list", "out_list"]
        );
        assert!(form.rows[4].new_local.is_none() && form.rows[4].selected().is_none());
    });

    fill(cx, 0, path);
    fill(cx, 1, "7\n7");
    fill(cx, 2, destination);
    choose(cx, 4, "pdf-split-list-destination");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(typed_editors::PDF_PAGE_LINES_REQUIRED))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);

    fill(cx, 1, "7\n2\n1000000");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(CHOOSE_FILE_COLLISION))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);

    choose(cx, 3, "pdf-split-collision-policy");
    fill(cx, 2, "  ");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(typed_editors::PDF_FOLDER_REQUIRED))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    fill(cx, 2, destination);

    install(cx);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");

    open_library(cx);
    fill(cx, 0, path);
    fill(cx, 1, "7\n2\n1000000");
    fill(cx, 2, destination);
    choose(cx, 3, "pdf-split-collision-policy");
    choose(cx, 4, "pdf-split-list-destination");
    choose(cx, 4, "pdf-split-list-destination");
    click(cx, "commit-insert");

    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], before.0["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let step = &inserted["body"][0];
    assert_eq!(step["action"], "pdf.split");
    assert_eq!(step["version"], 1);
    assert_eq!(step["outputs"], json!({"files":"out_list"}));
    assert_eq!(
        step["inputs"],
        json!({
            "path":{"kind":"literal","value":{"type":"FilePath","value":path}},
            "pages":{"kind":"literal","value":{"type":"List","value":[
                {"type":"Integer","value":"7"},{"type":"Integer","value":"2"},{"type":"Integer","value":"1000000"}
            ]}},
            "folder":{"kind":"literal","value":{"type":"FolderPath","value":destination}},
            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
        })
    );
    assert_eq!(
        availability("pdf.split", Some(1)),
        Availability::Unsupported
    );
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(
            matches!(draft.selected_node(), Some(Node::Action { action, .. })
            if crate::catalog::binding_entry(action).is_none())
        );
        assert!(!portable_draft::eligible(draft.document()));
        assert!(!portable_split_draft::eligible(draft.document()));
        // Canonical workflow round trip only; no File, Open, Save or chooser.
        let encoded = draft.workflow_bytes();
        let OpenedWorkflow::Editable(reopened) = decode(&encoded).unwrap() else {
            panic!("Split workflow remains editable after in-memory reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), encoded);
    });
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = before.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_zip_insert_keeps_ordered_opaque_paths_and_one_undo_without_io(cx: &mut TestAppContext) {
    use lensweft_catalog::{Availability, availability};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version":1, "workflow_id":"factory_zip", "name":"Factory ZIP",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"input_path", "name":"Same", "type":"FilePath", "scope":"input"},
            {"id":"local_file", "name":"Same", "type":"FilePath", "scope":"local"},
            {"id":"out_file", "name":"Same", "type":"FilePath", "scope":"output"},
            {"id":"list_result", "name":"Same", "type":"List", "scope":"output"}
        ], "body":[]
    });
    let install = |cx: &mut VisualTestContext| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic workflow mounts");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Factory ZIP",
                w,
                c,
            );
        });
        cx.run_until_parked();
    };
    let open_library = |cx: &mut VisualTestContext| {
        if !cx.update(|w, app| studio.read(app).show_panel(Panel::Actions, w)) {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        cx.update(|w, app| {
            let focus = studio.read(app).library_search.focus_handle(app);
            w.focus(&focus, app);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("file.zip");
        cx.run_until_parked();
        click(cx, "library-file.zip");
    };
    let focus_row = |cx: &mut VisualTestContext, index: usize, literal: bool| {
        let focus = studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            let row = &form.rows[index];
            let focus = if literal {
                row.literal().unwrap().focus_handle(c)
            } else {
                row.focus.clone()
            };
            w.focus(&focus, c);
            form.reveal_focus(w, c);
            c.notify();
            focus
        });
        // Observe actual TestApp scroll and focus after scheduled frames.
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
        cx.update(|w, _| {
            assert!(focus.is_rendered(w), "unpainted row {index}");
            assert!(focus.is_focused(w), "unfocused row {index}");
        });
    };
    let fill = |cx: &mut VisualTestContext, index: usize, raw: &str| {
        focus_row(cx, index, true);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(raw);
        cx.run_until_parked();
    };
    let choose = |cx: &mut VisualTestContext, index: usize, selector: &'static str| {
        focus_row(cx, index, false);
        assert!(cx.debug_bounds(selector).is_some(), "missing {selector}");
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
    };

    let sources = ["  synthetic B  ", "source \n e\u{301}", "synthetic A"];
    let notation = serde_json::to_string(&sources).unwrap();
    let target = "  synthetic target  ";
    install(cx);
    let before = snapshot(&studio, cx);
    open_library(cx);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!((form.entry.id, form.entry.version), ("file.zip", 1));
        assert!(form.entry.factory_insert_only() && !form.editing());
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        let fields: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&fields),
            [
                (&FieldRole::Input, "files"),
                (&FieldRole::Input, "destination"),
                (&FieldRole::Input, "collision"),
                (&FieldRole::Output, "file"),
            ]
        );
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        assert!(
            fields
                .iter()
                .all(|field| saved_form_fields(form.entry, FormMode::Single(field)).is_none())
        );
        assert!(
            form.rows[..2]
                .iter()
                .all(|row| row.choices.is_empty() && row.literal().is_some())
        );
        assert_eq!(form.rows[2].index, 0);
        assert!(form.rows[2].literal().is_none());
        assert_eq!(
            form.rows[3]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["local_file", "out_file"]
        );
        assert!(form.rows[3].new_local.is_none() && form.rows[3].selected().is_none());
    });

    fill(cx, 0, r#"["duplicate","duplicate"]"#);
    fill(cx, 1, target);
    choose(cx, 3, "zip-file-destination");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(typed_editors::ZIP_FILE_LIST_REQUIRED))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);

    fill(cx, 0, &notation);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(CHOOSE_FILE_COLLISION))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);

    choose(cx, 2, "zip-collision-policy");
    fill(cx, 1, sources[0]);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(FILE_COLLECTION_DESTINATION_REQUIRED))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    fill(cx, 1, target);

    install(cx);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");

    open_library(cx);
    fill(cx, 0, &notation);
    fill(cx, 1, target);
    choose(cx, 2, "zip-collision-policy");
    choose(cx, 3, "zip-file-destination");
    choose(cx, 3, "zip-file-destination");
    click(cx, "commit-insert");

    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], before.0["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let step = &inserted["body"][0];
    assert_eq!(step["action"], "file.zip");
    assert_eq!(step["version"], 1);
    assert_eq!(step["outputs"], json!({"file":"out_file"}));
    assert_eq!(
        step["inputs"],
        json!({
            "files":{"kind":"literal","value":{"type":"List","value":[
                {"type":"FilePath","value":sources[0]},
                {"type":"FilePath","value":sources[1]},
                {"type":"FilePath","value":sources[2]}
            ]}},
            "destination":{"kind":"literal","value":{"type":"FilePath","value":target}},
            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
        })
    );
    assert_eq!(availability("file.zip", Some(1)), Availability::Unsupported);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(
            matches!(draft.selected_node(), Some(Node::Action { action, .. })
            if crate::catalog::binding_entry(action).is_none())
        );
        assert!(!portable_draft::eligible(draft.document()));
        assert!(!portable_split_draft::eligible(draft.document()));
    });
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = before.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_pdf_merge_insert_requires_two_ordered_opaque_paths_without_io(cx: &mut TestAppContext) {
    use lensweft_catalog::{Availability, availability};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let fixture = json!({
        "schema_version":1, "workflow_id":"factory_pdf_merge", "name":"Factory PDF Merge",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"input_path", "name":"Same", "type":"FilePath", "scope":"input"},
            {"id":"local_file", "name":"Same", "type":"FilePath", "scope":"local"},
            {"id":"out_file", "name":"Same", "type":"FilePath", "scope":"output"},
            {"id":"list_result", "name":"Same", "type":"List", "scope":"output"}
        ], "body":[]
    });
    let install = |cx: &mut VisualTestContext| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic workflow mounts");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Factory PDF Merge",
                w,
                c,
            );
        });
        cx.run_until_parked();
    };
    let open = |cx: &mut VisualTestContext| {
        if !cx.update(|w, app| studio.read(app).show_panel(Panel::Actions, w)) {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.actions");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        cx.update(|w, app| {
            let focus = studio.read(app).library_search.focus_handle(app);
            w.focus(&focus, app);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("pdf.merge");
        cx.run_until_parked();
        click(cx, "library-pdf.merge");
    };
    let focus_row = |cx: &mut VisualTestContext, index: usize, literal: bool| {
        let focus = studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            let row = &form.rows[index];
            let focus = if literal {
                row.literal().unwrap().focus_handle(c)
            } else {
                row.focus.clone()
            };
            w.focus(&focus, c);
            form.reveal_focus(w, c);
            c.notify();
            focus
        });
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
        cx.update(|w, _| {
            assert!(focus.is_rendered(w), "unpainted row {index}");
            assert!(focus.is_focused(w), "unfocused row {index}");
        });
    };
    let fill = |cx: &mut VisualTestContext, index: usize, raw: &str| {
        focus_row(cx, index, true);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(raw);
        cx.run_until_parked();
    };
    let choose = |cx: &mut VisualTestContext, index: usize, selector: &'static str| {
        focus_row(cx, index, false);
        assert!(cx.debug_bounds(selector).is_some(), "missing {selector}");
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
    };

    let sources = ["  inert B  ", "inert A \n e\u{301}"];
    let notation = serde_json::to_string(&sources).unwrap();
    let singleton = serde_json::to_string(&sources[..1]).unwrap();
    let target = "  inert merged result  ";
    install(cx);
    let before = snapshot(&studio, cx);
    open(cx);
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!((form.entry.id, form.entry.version), ("pdf.merge", 1));
        assert_eq!(s.locale.label(form.entry.title), "Gộp PDF");
        assert!(form.entry.factory_insert_only() && !form.editing());
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        let fields: Vec<_> = form.rows.iter().map(|row| row.field).collect();
        assert_eq!(
            directed(&fields),
            [
                (&FieldRole::Input, "files"),
                (&FieldRole::Input, "path"),
                (&FieldRole::Input, "collision"),
                (&FieldRole::Output, "file"),
            ]
        );
        assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        assert!(
            fields
                .iter()
                .all(|field| saved_form_fields(form.entry, FormMode::Single(field)).is_none())
        );
        assert!(
            form.rows[..2]
                .iter()
                .all(|row| row.choices.is_empty() && row.literal().is_some())
        );
        assert_eq!(form.rows[2].index, 0);
        assert!(form.rows[2].literal().is_none());
        assert_eq!(
            form.rows[3]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["local_file", "out_file"]
        );
        assert!(form.rows[3].new_local.is_none() && form.rows[3].selected().is_none());
    });

    let error = |cx: &mut VisualTestContext, expected: Msg| {
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(s.locale.label(expected))
            );
        });
        assert_eq!(snapshot(&studio, cx), before);
    };
    fill(cx, 1, target);
    choose(cx, 3, "pdf-merge-file-destination");
    for rejected in [singleton.as_str(), r#"["same","same"]"#] {
        fill(cx, 0, rejected);
        click(cx, "commit-insert");
        error(cx, typed_editors::PDF_MERGE_FILE_LIST_REQUIRED);
    }
    fill(cx, 0, &notation);
    click(cx, "commit-insert");
    error(cx, CHOOSE_FILE_COLLISION);

    choose(cx, 2, "pdf-merge-collision-policy");
    fill(cx, 1, sources[0]);
    click(cx, "commit-insert");
    error(cx, FILE_COLLECTION_DESTINATION_REQUIRED);
    fill(cx, 1, target);
    install(cx);
    click(cx, "commit-insert");
    error(cx, Msg::FormStale);
    click(cx, "cancel-insert");

    open(cx);
    fill(cx, 0, &notation);
    fill(cx, 1, target);
    choose(cx, 2, "pdf-merge-collision-policy");
    choose(cx, 3, "pdf-merge-file-destination");
    choose(cx, 3, "pdf-merge-file-destination");
    click(cx, "commit-insert");

    let (inserted, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(inserted["variables"], before.0["variables"]);
    assert_eq!(inserted["body"].as_array().unwrap().len(), 1);
    let step = &inserted["body"][0];
    assert_eq!(step["action"], "pdf.merge");
    assert_eq!(step["version"], 1);
    assert_eq!(step["outputs"], json!({"file":"out_file"}));
    assert_eq!(
        step["inputs"],
        json!({
            "files":{"kind":"literal","value":{"type":"List","value":[
                {"type":"FilePath","value":sources[0]},
                {"type":"FilePath","value":sources[1]}
            ]}},
            "path":{"kind":"literal","value":{"type":"FilePath","value":target}},
            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
        })
    );
    assert_eq!(
        availability("pdf.merge", Some(1)),
        Availability::Unsupported
    );
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(
            matches!(draft.selected_node(), Some(Node::Action { action, .. })
            if crate::catalog::binding_entry(action).is_none())
        );
        assert!(!portable_draft::eligible(draft.document()));
        assert!(!portable_split_draft::eligible(draft.document()));
        let encoded = draft.workflow_bytes();
        let OpenedWorkflow::Editable(reopened) = decode(&encoded).unwrap() else {
            panic!("authored inert Merge must round-trip in memory");
        };
        assert_eq!(reopened.to_bytes().unwrap(), encoded);
    });
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (undone, depth) = snapshot(&studio, cx);
    let mut expected = before.0;
    expected["revision"] = undone["revision"].clone();
    assert_eq!((undone, depth), (expected, 0));
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
}

fn saved_parse_output_fixture(reference: bool, alternative: bool) -> Vec<u8> {
    let mut vars = vec![
        json!({"id":"data","name":"Same","type":"JSON","scope":"local"}),
        json!({"id":"source","name":"Same","type":"Text","scope":"input"}),
        json!({"id":"wrong_kind","name":"Same","type":"Record","scope":"output"}),
    ];
    if alternative {
        vars.extend([
            json!({"id":"b","name":"Same","type":"JSON","scope":"output"}),
            json!({"id":"c","name":"Same · b","type":"JSON","scope":"local"}),
        ]);
    }
    let source = if reference {
        json!({"kind":"variable","id":"source"})
    } else {
        json!({"kind":"literal","value":{"type":"Text","value":"  0007 · not evaluated  "}})
    };
    serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"parse_saved_output","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},"variables":vars,
        "body":[{
            "kind":"action","id":"parse","action":"data.parse_json","version":1,
            "inputs":{"text":source},"outputs":{"value":if reference && alternative {"b"} else {"data"}}
        }]
    })).unwrap()
}

fn install_saved_parse_output(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
    wire: &[u8],
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let OpenedWorkflow::Editable(model) = decode(wire).unwrap() else {
        panic!("admitted saved Parse JSON");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(model))),
            "Synthetic",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn saved_parse_source_fixture(reference: bool, alternative: bool) -> Vec<u8> {
    let mut seed: Value =
        serde_json::from_slice(&saved_parse_output_fixture(reference, true)).unwrap();
    let declarations = seed["variables"].as_array_mut().unwrap();
    if alternative {
        declarations.push(json!({"id":"alt_source","name":"Same","type":"Text","scope":"input"}));
    }
    declarations.extend([
        json!({"id":"wrong_local","name":"Same","type":"Text","scope":"local"}),
        json!({"id":"wrong_type","name":"Same","type":"Record","scope":"input"}),
    ]);
    serde_json::to_vec(&seed).unwrap()
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_source_stays_passive_without_alternative_and_refuses_retired_session(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    install_saved_parse_output(
        &studio,
        cx,
        Locale::En,
        &saved_parse_source_fixture(false, true),
    );
    select(cx, 0);
    assert!(cx.debug_bounds("edit-json-text").is_some());
    assert!(cx.debug_bounds("saved-parse-json-source").is_none());
    assert!(cx.debug_bounds("edit-saved-parse-json-source").is_none());

    install_saved_parse_output(
        &studio,
        cx,
        Locale::En,
        &saved_parse_source_fixture(true, false),
    );
    select(cx, 0);
    assert!(cx.debug_bounds("saved-parse-json-source").is_some());
    assert!(cx.debug_bounds("edit-saved-parse-json-source").is_none());
    assert!(cx.debug_bounds("edit-json-text").is_none());
    assert_eq!(snapshot(&studio, cx).1, 0);

    let wire = saved_parse_source_fixture(true, true);
    install_saved_parse_output(&studio, cx, Locale::En, &wire);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    click(cx, "edit-saved-parse-json-source");
    cx.simulate_keystrokes("tab");
    cx.simulate_input("alt_source");
    cx.run_until_parked();
    click(cx, "binding-source-match-alt_source");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            binding_form(s).rows[0].selected().unwrap().0.as_str(),
            "alt_source"
        )
    });
    let old_session = studio.read_with(cx, |s, _| s.document_session.clone());
    install_saved_parse_output(&studio, cx, Locale::En, &wire);
    studio.update_in(cx, |s, _, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("parse").unwrap());
        assert!(!Rc::ptr_eq(&old_session, &s.document_session));
        c.notify();
    });
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::En.label(Msg::FormStale))
        )
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_source_and_output_make_two_independent_edits_in_memory(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
    };

    for locale in [Locale::En, Locale::Vi] {
        let mut wire: Value =
            serde_json::from_slice(&saved_parse_output_fixture(true, true)).unwrap();
        wire["variables"] = json!([
            {"id":"source_a","name":"Cùng tên","type":"Text","scope":"input"},
            {"id":"source_b","name":"Cùng tên","type":"Text","scope":"input"},
            {"id":"json_a","name":"Cùng tên","type":"JSON","scope":"local"},
            {"id":"json_b","name":"Cùng tên","type":"JSON","scope":"output"},
            {"id":"not_readable","name":"Cùng tên","type":"Text","scope":"local"},
            {"id":"not_writable_json","name":"Cùng tên","type":"Record","scope":"output"}
        ]);
        wire["body"][0]["inputs"]["text"]["id"] = json!("source_a");
        wire["body"][0]["outputs"]["value"] = json!("json_a");
        install_saved_parse_output(&studio, cx, locale, &serde_json::to_vec(&wire).unwrap());
        select(cx, 0);
        let original = snapshot(&studio, cx);

        let stage = |cx: &mut VisualTestContext, input: bool| {
            let (opener, filter_name, result, id, incumbent) = if input {
                (
                    "edit-saved-parse-json-source",
                    "binding-source-filter",
                    "binding-source-match-source_b",
                    "source_b",
                    "source_a",
                )
            } else {
                (
                    "edit-saved-parse-json-destination",
                    "binding-destination-filter",
                    "binding-destination-match-json_b",
                    "json_b",
                    "json_a",
                )
            };
            click(cx, opener);
            assert!(cx.debug_bounds(filter_name).is_some());
            let prior = snapshot(&studio, cx);
            let selected = |cx: &mut VisualTestContext| {
                studio.read_with(cx, |s, _| {
                    let form = binding_form(s);
                    let [row] = form.rows.as_slice() else {
                        unreachable!()
                    };
                    assert_eq!(
                        (&row.field.role, row.field.key),
                        if input {
                            (&FieldRole::Input, "text")
                        } else {
                            (&FieldRole::Output, "value")
                        }
                    );
                    assert!(row.literal().is_none() && row.new_local.is_none());
                    row.selected().unwrap().0.clone()
                })
            };
            assert_eq!(selected(cx).as_str(), incumbent);
            cx.simulate_keystrokes("tab");
            draw(cx);
            cx.update(|w, app| {
                let form = binding_form(studio.read(app));
                let filter = form.destination_filter.as_ref().unwrap();
                assert!(filter.input.focus_handle(app).is_focused(w));
            });
            cx.simulate_input(id);
            draw(cx);
            cx.simulate_keystrokes("enter");
            draw(cx);
            assert_eq!(
                selected(cx).as_str(),
                incumbent,
                "query and Enter do not stage"
            );
            assert_eq!(snapshot(&studio, cx), prior);

            cx.simulate_keystrokes("tab");
            draw(cx);
            let target = cx
                .debug_bounds(result)
                .expect("exact same-name result by directed ID")
                .center();
            cx.update(|w, app| {
                let s = studio.read(app);
                let form = binding_form(s);
                let filter = form.destination_filter.as_ref().unwrap();
                assert!(form.destination_filter_current(s));
                assert!(
                    form.scroll.bounds().contains(&target)
                        && filter.scroll.bounds().contains(&target)
                );
                let hits = filter.visible_indices(&form.rows[0], app);
                let [one] = hits.as_slice() else {
                    unreachable!()
                };
                assert_eq!(form.rows[0].choices[*one].0.as_str(), id);
                assert!(filter.result_focus[*one].is_focused(w));
            });
            click(cx, result);
            assert_eq!(selected(cx).as_str(), id);
            assert_eq!(snapshot(&studio, cx), prior, "direct selection only stages");
        };

        stage(cx, true);
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), original);
        stage(cx, true);
        click(cx, "commit-insert");
        let source_only = snapshot(&studio, cx);
        let mut expected = original.0.clone();
        expected["revision"] = source_only.0["revision"].clone();
        expected["body"][0]["inputs"]["text"]["id"] = json!("source_b");
        assert_eq!(source_only, (expected.clone(), original.1 + 1));

        stage(cx, false);
        click(cx, "commit-insert");
        let both = snapshot(&studio, cx);
        expected["revision"] = both.0["revision"].clone();
        expected["body"][0]["outputs"]["value"] = json!("json_b");
        assert_eq!(both, (expected.clone(), original.1 + 2));

        let bytes = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
        };
        let persisted = bytes(cx);
        assert_eq!(
            serde_json::from_slice::<Value>(&persisted).unwrap(),
            expected
        );

        cx.simulate_keystrokes("ctrl-z");
        draw(cx);
        let undone = snapshot(&studio, cx);
        let mut source_before_output = source_only.0;
        source_before_output["revision"] = undone.0["revision"].clone();
        assert_eq!(undone, (source_before_output, source_only.1));

        // Undo the independently committed Source too, before remounting both bytes.
        cx.simulate_keystrokes("ctrl-z");
        draw(cx);
        let twice = snapshot(&studio, cx);
        let mut original_wire = original.0;
        original_wire["revision"] = twice.0["revision"].clone();
        assert_eq!(twice, (original_wire, original.1));

        install_saved_parse_output(&studio, cx, locale, &persisted);
        draw(cx);
        assert_eq!(bytes(cx), persisted);
        assert_eq!(snapshot(&studio, cx), (expected, 0));
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_destination_changes_only_output_for_literal_and_imported_source(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    let selector = "edit-saved-parse-json-destination";
    for (locale, reference, incumbent, alternative) in [
        (Locale::En, false, "data", "b"),
        (Locale::Vi, true, "b", "c"),
    ] {
        if reference {
            cx.simulate_resize(size(px(352.), px(420.)));
        }
        install_saved_parse_output(
            &studio,
            cx,
            locale,
            &saved_parse_output_fixture(reference, true),
        );
        select(cx, 0);
        assert_eq!(cx.debug_bounds("edit-json-text").is_some(), !reference);
        assert!(cx.debug_bounds("saved-parse-json-destination").is_some());
        let before = snapshot(&studio, cx);
        let selected = |s: &Studio, expected: &str| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("only a directed saved destination");
            };
            assert!(form.editing());
            assert_eq!(
                (&row.field.role, row.field.key, &row.field.ty),
                (&FieldRole::Output, "value", &FieldType::JSON)
            );
            assert!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .eq(["data", "b", "c"])
            );
            let labels = row
                .choices
                .iter()
                .map(|(_, label)| label)
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(
                labels.len(),
                3,
                "the same name and forged caption cannot collapse IDs"
            );
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
            assert!(
                row.literal().is_none()
                    && row.variable_focus().is_none()
                    && row.new_local.is_none()
            );
        };
        click(cx, selector);
        studio.read_with(cx, |s, _| selected(s, incumbent));
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, selector);
        cx.simulate_keystrokes("space");
        studio.read_with(cx, |s, _| selected(s, alternative));
        cx.simulate_keystrokes("escape");
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, selector);
        click(cx, "parse-json-destination");
        studio.read_with(cx, |s, _| selected(s, alternative));
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let authored = snapshot(&studio, cx);
        assert_eq!(authored.1, 1);
        assert_eq!(authored.0["body"][0]["outputs"]["value"], alternative);
        assert_eq!(
            authored.0["body"][0]["inputs"],
            before.0["body"][0]["inputs"]
        );
        assert_eq!(authored.0["variables"], before.0["variables"]);

        // Preserve the canonical v1 round-trip oracle without an OS chooser
        // or on-disk fixture. Physical Save As/Open is a separate scope.
        studio.read_with(cx, |s, _| {
            use lensweft_editor::workflow::{OpenedWorkflow, decode};
            let bytes = s.document.editable().unwrap().workflow_bytes();
            let OpenedWorkflow::Editable(copy) = decode(&bytes).unwrap() else {
                panic!("saved destination must round-trip through canonical v1");
            };
            assert_eq!(copy.to_bytes().unwrap(), bytes);
            assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), authored.0);
        });
        cx.simulate_keystrokes("ctrl-z");
        let (mut undone, depth) = snapshot(&studio, cx);
        undone["revision"] = before.0["revision"].clone();
        assert_eq!((undone, depth), before);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_destination_singleton_and_replaced_session_are_nonmutating(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    install_saved_parse_output(
        &studio,
        cx,
        Locale::En,
        &saved_parse_output_fixture(true, false),
    );
    select(cx, 0);
    assert!(cx.debug_bounds("saved-parse-json-destination").is_some());
    assert!(
        cx.debug_bounds("edit-saved-parse-json-destination")
            .is_none()
    );
    assert!(cx.debug_bounds("edit-json-text").is_none());

    let fixture = saved_parse_output_fixture(true, true);
    install_saved_parse_output(&studio, cx, Locale::En, &fixture);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    let session = studio.read_with(cx, |s, _| s.document_session.clone());
    click(cx, "edit-saved-parse-json-destination");
    click(cx, "parse-json-destination");
    assert_eq!(snapshot(&studio, cx), before);
    install_saved_parse_output(&studio, cx, Locale::En, &fixture);
    studio.update_in(cx, |s, _, c| {
        s.document.editable_mut().unwrap().selected = Some(Id::new("parse").unwrap());
        c.notify();
    });
    let replacement = snapshot(&studio, cx);
    assert_eq!(replacement, before);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&s.document_session, &session))
    });
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), replacement);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::En.label(Msg::FormStale))
        )
    });
    cx.simulate_keystrokes("escape");
    studio.read_with(cx, |s, _| assert!(s.picker.is_none()));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_exposes_a_search_control_on_its_existing_output(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    install_saved_parse_output(
        &studio,
        cx,
        Locale::En,
        &saved_parse_output_fixture(true, true),
    );
    select(cx, 0);
    click(cx, "edit-saved-parse-json-destination");
    assert!(cx.debug_bounds("parse-json-destination").is_some());
    assert!(
        cx.debug_bounds("binding-destination-filter").is_some(),
        "the existing exact saved destination should expose searchable alternatives"
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_parse_json_filters_exclusively_existing_destinations_before_explicit_apply(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    for locale in [Locale::En, Locale::Vi] {
        let mut seed: Value =
            serde_json::from_slice(&saved_parse_output_fixture(true, true)).unwrap();
        seed["variables"] = json!([
            {"id":"source","name":"Source","type":"Text","scope":"input"},
            {"id":"data","name":"Incumbent","type":"JSON","scope":"local"},
            {"id":"first_json","name":"Dữ liệu một","type":"JSON","scope":"local"},
            {"id":"final_json","name":"Dư\u{303} liê\u{323}u hai","type":"JSON","scope":"output"},
            {"id":"wrong_scope","name":"Read only match","type":"Text","scope":"input"},
            {"id":"wrong_type","name":"Wrong type match","type":"Record","scope":"output"}
        ]);
        seed["body"][0]["inputs"]["text"] = json!({"kind":"variable","id":"source"});
        seed["body"][0]["outputs"]["value"] = json!("data");
        let raw = serde_json::to_vec(&seed).unwrap();
        install_saved_parse_output(&studio, cx, locale, &raw);
        select(cx, 0);
        let before = snapshot(&studio, cx);
        let opener = "edit-saved-parse-json-destination";
        let chooser = "parse-json-destination";
        let staged = |cx: &mut VisualTestContext, id: &str, query: &str| {
            studio.read_with(cx, |s, c| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one directed saved destination");
                };
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Output, "value", &FieldType::JSON)
                );
                assert!(row.literal().is_none() && row.new_local.is_none());
                assert!(
                    row.choices
                        .iter()
                        .map(|(candidate, _)| candidate.as_str())
                        .eq(["data", "first_json", "final_json"])
                );
                assert_eq!(row.selected().unwrap().0.as_str(), id);
                assert_eq!(
                    form.destination_filter
                        .as_ref()
                        .unwrap()
                        .input
                        .read(c)
                        .value(),
                    query
                );
            });
        };
        let query = |cx: &mut VisualTestContext, text: &str| {
            // The wrapper grows below its first child when matches appear.
            // Click within the existing 36 px single-line native input.
            let filter = cx.debug_bounds("binding-destination-filter").unwrap();
            cx.simulate_click(
                gpui::point(filter.center().x, filter.origin.y + px(18.)),
                Default::default(),
            );
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let filter = binding_form(s).destination_filter.as_ref().unwrap();
                assert!(filter.input.focus_handle(c).is_focused(w));
            });

            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(text);
            cx.run_until_parked();
        };
        click(cx, opener);
        staged(cx, "data", "");
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let filter = binding_form(s).destination_filter.as_ref().unwrap();
            assert!(filter.input.focus_handle(c).is_focused(w));
        });
        cx.simulate_input("DU LIEU");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("binding-destination-filter-results")
                .is_some()
        );
        staged(cx, "data", "DU LIEU");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        staged(cx, "data", "DU LIEU");
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "filter and Enter do not apply"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        staged(cx, "data", "DU LIEU");
        cx.update(|w, c| {
            let s = studio.read(c);
            let filter = binding_form(s).destination_filter.as_ref().unwrap();
            assert!(filter.result_focus[1].is_focused(w));
        });
        // The native same focused button stages exactly once, on release.
        let space = gpui::Keystroke::parse("space").unwrap();
        for held in [false, true] {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: space.clone(),
                is_held: held,
                prefer_character_input: false,
            });
        }
        cx.run_until_parked();
        staged(cx, "data", "DU LIEU");
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        cx.run_until_parked();
        staged(cx, "first_json", "DU LIEU");
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "binding-destination-match-final_json");
        staged(cx, "final_json", "DU LIEU");
        click(cx, chooser);
        staged(cx, "first_json", "DU LIEU");

        for ineligible in ["wrong_scope", "wrong_type"] {
            query(cx, ineligible);
            assert!(
                cx.debug_bounds("binding-destination-filter-empty")
                    .is_some()
            );
            click(cx, chooser);
            staged(cx, "first_json", ineligible);
        }
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, opener);
        staged(cx, "data", "");

        // A still-visible match cannot stage into a same-wire replacement.
        query(cx, "final_json");
        let session = studio.read_with(cx, |s, _| s.document_session.clone());
        install_saved_parse_output(&studio, cx, locale, &raw);
        studio.update_in(cx, |s, _, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("parse").unwrap());
            c.notify();
        });
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert!(!Rc::ptr_eq(&s.document_session, &session))
        });
        click(cx, "binding-destination-match-final_json");
        staged(cx, "data", "final_json");
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::FormStale))
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| assert!(s.picker.is_none()));

        click(cx, opener);
        query(cx, "final_json");
        staged(cx, "data", "final_json");
        assert!(
            cx.debug_bounds("binding-destination-match-first_json")
                .is_none()
        );
        click(cx, "binding-destination-match-final_json");
        staged(cx, "final_json", "final_json");
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["value"] = json!("final_json");
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn compact_saved_parse_json_enter_stages_focused_exact_match_before_explicit_apply(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    for locale in [Locale::En, Locale::Vi] {
        cx.simulate_resize(size(px(1320.), px(820.)));
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        let raw = saved_parse_output_fixture(true, true);
        install_saved_parse_output(&studio, cx, locale, &raw);
        select(cx, 0);
        let before = snapshot(&studio, cx);
        click(cx, "edit-saved-parse-json-destination");
        cx.simulate_keystrokes("tab");
        cx.simulate_resize(size(px(352.), px(420.)));
        cx.run_until_parked();
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            assert!(
                form.destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(app)
                    .is_focused(w)
            );
        });
        cx.simulate_input("c");
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        let result = cx.debug_bounds("binding-destination-match-c").unwrap();
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let filter = form.destination_filter.as_ref().unwrap();
            let row = &form.rows[0];
            let matches = filter.visible_indices(row, app);
            let [index] = matches.as_slice() else {
                panic!("filter must expose exactly one currently eligible typed writer");
            };
            assert_eq!(row.choices[*index].0.as_str(), "c");
            assert!(filter.result_focus[*index].is_focused(w) && filter.result_focus[*index].is_rendered(w));
            let fields = form.scroll.bounds();
            let result_list = filter.scroll.bounds();
            assert!(fields.contains(&result.center()) && result_list.contains(&result.center()),
                "{locale:?}: result is painted but not hittable: {result:?}; fields {fields:?}; list {result_list:?}");
            assert_eq!(row.selected().unwrap().0.as_str(), "b", "Tab must not select");
        });

        // Exact focused match activation is an explicit Enter gesture and
        // cannot leak through to the form's separate Apply action.
        let enter = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: enter.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        let staged = |cx: &mut VisualTestContext| {
            cx.update(|w, app| {
                let form = binding_form(studio.read(app));
                let row = &form.rows[0];
                assert_eq!(row.selected().unwrap().0.as_str(), "c");
                let filter = form.destination_filter.as_ref().unwrap();
                assert!(filter.result_focus[row.index - 1].is_focused(w));
            });
            assert_eq!(snapshot(&studio, cx), before, "staging is not Apply");
        };
        staged(cx);
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: enter.clone(),
            is_held: true,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke: enter });
        cx.run_until_parked();
        staged(cx);
        for _ in 0..4 {
            if cx.update(|w, app| {
                studio
                    .read(app)
                    .picker
                    .as_ref()
                    .unwrap()
                    .submit
                    .is_focused(w)
            }) {
                break;
            }
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
        }
        cx.update(|w, app| {
            let submit = &studio.read(app).picker.as_ref().unwrap().submit;
            assert!(submit.is_focused(w) && submit.is_rendered(w));
        });
        let apply = cx.debug_bounds("commit-insert").unwrap();
        assert!(
            cx.debug_bounds("insert-picker")
                .unwrap()
                .contains(&apply.center())
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["value"] = json!("c");
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn compact_saved_parse_json_pointer_stages_exact_match_before_explicit_apply(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    for locale in [Locale::En, Locale::Vi] {
        cx.simulate_resize(size(px(1320.), px(820.)));
        cx.update(|w, _| w.activate_window());
        cx.run_until_parked();
        let raw = saved_parse_output_fixture(true, true);
        install_saved_parse_output(&studio, cx, locale, &raw);
        select(cx, 0);
        let before = snapshot(&studio, cx);
        click(cx, "edit-saved-parse-json-destination");
        cx.simulate_keystrokes("tab");
        cx.simulate_resize(size(px(352.), px(420.)));
        cx.run_until_parked();
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            assert!(
                form.destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(app)
                    .is_focused(w)
            );
        });
        cx.simulate_input("c");
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        let result = cx.debug_bounds("binding-destination-match-c").unwrap();
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let filter = form.destination_filter.as_ref().unwrap();
            let row = &form.rows[0];
            let matches = filter.visible_indices(row, app);
            let [index] = matches.as_slice() else {
                panic!("filter must expose exactly one currently eligible typed writer");
            };
            assert_eq!(row.choices[*index].0.as_str(), "c");
            assert!(filter.result_focus[*index].is_focused(w) && filter.result_focus[*index].is_rendered(w));
            let fields = form.scroll.bounds();
            let result_list = filter.scroll.bounds();
            assert!(fields.contains(&result.center()) && result_list.contains(&result.center()),
                "{locale:?}: result is painted but not hittable: {result:?}; fields {fields:?}; list {result_list:?}");
            assert_eq!(row.selected().unwrap().0.as_str(), "b", "Tab must not select");
        });

        cx.simulate_click(result.center(), Default::default());
        cx.run_until_parked();
        let staged = |cx: &mut VisualTestContext| {
            cx.update(|w, app| {
                let form = binding_form(studio.read(app));
                let row = &form.rows[0];
                assert_eq!(row.selected().unwrap().0.as_str(), "c");
                let filter = form.destination_filter.as_ref().unwrap();
                assert!(filter.result_focus[row.index - 1].is_focused(w));
            });
            assert_eq!(snapshot(&studio, cx), before, "staging is not Apply");
        };
        staged(cx);
        let apply = cx.debug_bounds("commit-insert").unwrap();
        assert!(
            cx.debug_bounds("insert-picker")
                .unwrap()
                .contains(&apply.center())
        );
        cx.simulate_click(apply.center(), Default::default());
        cx.run_until_parked();
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["value"] = json!("c");
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
    }
}

#[cfg(debug_assertions)]
fn csv_write_seed(table: bool, output: bool) -> Value {
    let mut variables = vec![
        json!({"id":"wrong_table_scope","name":"Rows","type":"DataTable","scope":"local"}),
        json!({"id":"file_input","name":"Same path","type":"FilePath","scope":"input"}),
        json!({"id":"wrong_text","name":"Same path","type":"Text","scope":"output"}),
    ];
    if table {
        variables.push(json!({"id":"rows_input","name":"Rows","type":"DataTable","scope":"input"}));
    }
    if output {
        variables.extend([
            json!({"id":"file_local","name":"Same path","type":"FilePath","scope":"local"}),
            json!({"id":"file_output","name":"Same path","type":"FilePath","scope":"output"}),
        ]);
    }
    json!({
        "schema_version":1,"workflow_id":"inert_csv_write","name":"Synthetic CSV configuration",
        "revision":7,"variables":variables,"resources":[],"subflows":[],"body":[],
        "layout":{"positions":{}},
    })
}

#[cfg(debug_assertions)]
fn mount_csv_write_seed(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
    seed: &Value,
) {
    let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
        lensweft_editor::workflow::decode(&serde_json::to_vec(seed).unwrap()).unwrap()
    else {
        panic!("synthetic CSV source mounts editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Factory CSV Write",
            w,
            c,
        );
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn open_csv_write_authoring(studio: &Entity<Studio>, cx: &mut VisualTestContext, locale: Locale) {
    if locale == Locale::En {
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Actions, w) {
                s.toggle_panel(Panel::Actions, w, c);
            }
            w.focus(&s.library_search.focus_handle(c), c);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Write CSV");
        cx.run_until_parked();
        click(cx, "library-csv.write");
    } else {
        studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
        cx.simulate_keystrokes("a");
        assert!(cx.debug_bounds("insert-picker").is_some());
        cx.simulate_input("ghi csv");
        cx.run_until_parked();
        click(cx, "picker-csv.write");
    }
}

#[cfg(debug_assertions)]
fn focus_csv_write_row(studio: &Entity<Studio>, cx: &mut VisualTestContext, index: usize) {
    let focus = studio.update_in(cx, |s, w, c| {
        let form = binding_form(s);
        let focus = form.rows[index].focus.clone();
        w.focus(&focus, c);
        form.reveal_focus(w, c);
        c.notify();
        focus
    });
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.simulate_next_frame(app);
            w.refresh();
            w.draw(app).clear(app);
        });
    }
    cx.update(|w, _| assert!(focus.is_rendered(w) && focus.is_focused(w)));
}

#[cfg(debug_assertions)]
fn csv_write_factory_round_trip(cx: &mut TestAppContext, locale: Locale) {
    let (studio, cx) = setup(cx);
    let seed = csv_write_seed(true, true);
    mount_csv_write_seed(&studio, cx, locale, &seed);
    let before = snapshot(&studio, cx);
    open_csv_write_authoring(&studio, cx, locale);
    assert!(cx.debug_bounds("csv-write-authoring-only").is_some());
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!((form.entry.id, form.entry.version), ("csv.write", 1));
        assert!(form.entry.factory_insert_only() && !form.editing());
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        let [table, path, collision, output] = form.rows.as_slice() else {
            panic!("only table, path, explicit collision and output; delimiter must stay omitted");
        };
        assert_eq!(
            directed(&[table.field, path.field, collision.field, output.field]),
            [
                (&FieldRole::Input, "table"),
                (&FieldRole::Input, "path"),
                (&FieldRole::Input, "collision"),
                (&FieldRole::Output, "file"),
            ]
        );
        assert!(form.rows.iter().all(|r| r.new_local.is_none()));
        assert_eq!(
            table
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["rows_input"]
        );
        assert_eq!(
            path.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["file_input"]
        );
        assert_eq!(
            output
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["file_local", "file_output"]
        );
        assert_ne!(output.choices[0].1, output.choices[1].1);
        assert_eq!(collision.index, 0);
        assert!(form_fields(form.entry, FormMode::All).is_none());
        assert!(form_fields(form.entry, FormMode::Single(output.field)).is_none());
    });

    focus_csv_write_row(&studio, cx, 0);
    click(cx, "csv-write-table");
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);
    open_csv_write_authoring(&studio, cx, locale);
    focus_csv_write_row(&studio, cx, 0);
    click(cx, "csv-write-table");

    let raw = "  inert/Dữ\u{301} liệu\tZ\n.csv  ";
    let path = if locale == Locale::En {
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            let input = form.rows[1]
                .literal()
                .expect("opaque FilePath Value editor");
            w.focus(&input.focus_handle(c), c);
            form.reveal_focus(w, c);
        });
        cx.simulate_input(raw);
        cx.run_until_parked();
        json!({"kind":"literal","value":{"type":"FilePath","value":raw}})
    } else {
        focus_csv_write_row(&studio, cx, 1);
        click(cx, "ea-text-mode-1");
        studio.update_in(cx, |s, w, c| {
            let form = binding_form(s);
            w.focus(form.rows[1].variable_focus().unwrap(), c);
            form.reveal_focus(w, c);
        });
        cx.run_until_parked();
        click(cx, "ea-text-variable-1");
        json!({"kind":"variable","id":"file_input"})
    };
    focus_csv_write_row(&studio, cx, 3);
    click(cx, "csv-write-destination");
    let output = if locale == Locale::En {
        "file_local"
    } else {
        click(cx, "csv-write-destination");
        "file_output"
    };
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert!(s.picker.as_ref().unwrap().error.is_some());
        assert_eq!(binding_form(s).rows[2].index, 0);
    });
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "unselected collision rule must not insert"
    );

    focus_csv_write_row(&studio, cx, 2);
    let space = gpui::Keystroke::parse("space").unwrap();
    for held in [false, true, true] {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: held,
            prefer_character_input: false,
        });
    }
    studio.read_with(cx, |s, _| assert_eq!(binding_form(s).rows[2].index, 0));
    cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
    cx.run_until_parked();
    studio.read_with(cx, |s, _| assert_eq!(binding_form(s).rows[2].index, 1));
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    assert!(!cx.did_prompt_for_paths());
    let (wire, depth) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    assert_eq!(wire["revision"], 8);
    assert_eq!(wire["variables"], before.0["variables"]);
    assert_eq!(wire["resources"], before.0["resources"]);
    let step = &wire["body"][0];
    assert_eq!(step["action"], "csv.write");
    assert_eq!(step["version"], 1);
    assert_eq!(
        step["inputs"],
        json!({
            "table":{"kind":"variable","id":"rows_input"},
            "path": path, "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
        })
    );
    assert_eq!(step["outputs"], json!({"file":output}));
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let [Node::Action { action, .. }] = draft.document().body() else {
            panic!("one inert authored step");
        };
        assert!(!crate::studio::portable_draft::eligible(draft.document()));
        assert!(crate::catalog::binding_entry(action).is_none());
    });
    assert_eq!(
        lensweft_catalog::availability("csv.write", Some(1)),
        lensweft_catalog::Availability::Unsupported
    );

    assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) =
        lensweft_editor::workflow::decode(&bytes).unwrap()
    else {
        panic!("the approved authored wire reopens in memory");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (mut restored, depth) = snapshot(&studio, cx);
    assert_eq!(restored["revision"], 9);
    restored["revision"] = before.0["revision"].clone();
    assert_eq!((restored, depth), before);
    assert!(!cx.has_pending_prompt() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn c75_csv_write_en_library_roundtrips_exact_opaque_path_and_explicit_fail(
    cx: &mut TestAppContext,
) {
    csv_write_factory_round_trip(cx, Locale::En);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn c75_csv_write_vi_picker_uses_existing_typed_input_and_output_ids(cx: &mut TestAppContext) {
    csv_write_factory_round_trip(cx, Locale::Vi);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn c75_csv_write_refuses_wrong_declaration_type_or_scope_in_search(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    for (has_table, has_path, expected) in [
        (false, true, "No DataTable workflow input"),
        (true, false, "No writable FilePath destination"),
    ] {
        mount_csv_write_seed(
            &studio,
            cx,
            Locale::En,
            &csv_write_seed(has_table, has_path),
        );
        let before = snapshot(&studio, cx);
        open_csv_write_authoring(&studio, cx, Locale::En);
        assert!(cx.debug_bounds("csv-write-authoring-only").is_none());
        assert!(cx.debug_bounds("csv-write-destination").is_none());
        assert!(cx.debug_bounds("commit-insert").is_none());
        cx.update(|w, _| {
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let alert_id = format!("{:?}", gpui::ElementId::from("picker-error"));
            assert!(
                tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["element_id"].as_str() == Some(alert_id.as_str())
                        && node["aria"]["role"] == "Alert"
                        && node["aria"]["label"] == expected
                }),
                "the real mounted CSV declaration refusal must be exposed: {expected}"
            );
        });
        studio.read_with(cx, |s, _| {
            let picker = s.picker.as_ref().unwrap();
            assert!(picker.searching());
            assert_eq!(picker.error, Some(expected));
        });
        assert_eq!(snapshot(&studio, cx), before);
        assert!(!cx.did_prompt_for_paths());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn c75_csv_write_refuses_an_equal_wire_replacement_before_row_admission(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let seed = csv_write_seed(true, true);
    mount_csv_write_seed(&studio, cx, Locale::En, &seed);
    open_csv_write_authoring(&studio, cx, Locale::En);
    let before = snapshot(&studio, cx);
    mount_csv_write_seed(&studio, cx, Locale::En, &seed);
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(Msg::FormStale))
        );
        assert!(
            !binding_form(s)
                .inert_insert_pin
                .as_ref()
                .unwrap()
                .matches(s)
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_extract_json_destination_rebind_preserves_opaque_inputs_and_one_undo(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = setup(cx);
    let wire = br#"{
        "schema_version":1,"workflow_id":"extract_search","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"incumbent","name":"Incumbent","type":"JSON","scope":"local"},
            {"id":"left_json","name":"D\u1eef li\u1ec7u","type":"JSON","scope":"local"},
            {"id":"right_json","name":"D\u1eef li\u1ec7u","type":"JSON","scope":"output"},
            {"id":"wrong_json","name":"D\u1eef li\u1ec7u","type":"Record","scope":"output"},
            {"id":"input_json","name":"D\u1eef li\u1ec7u","type":"Text","scope":"input"}
        ],
        "body":[{
            "kind":"action","id":"extract","action":"data.extract_json","version":1,
            "inputs":{
                "value":{"kind":"literal","value":{"type":"JSON","value":{"n":9007199254740993.0100}}},
                "path":{"kind":"literal","value":{"type":"Text","value":"  opaque $.location  "}}
            },
            "outputs":{"value":"incumbent"}
        }]
    }"#;
    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(model) = decode(wire).unwrap() else {
            panic!("exact synthetic saved Extract");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(model))),
                "Synthetic",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        let opener = "edit-extract-json-destination";
        let choice = "extract-json-destination-choice";
        for existing in ["edit-typed-json-literal", "edit-extract-json-path"] {
            assert!(cx.debug_bounds(existing).is_some(), "{existing}");
        }
        assert!(
            cx.debug_bounds(opener).is_some(),
            "saved Extract output must have a native opener"
        );
        let staged = |cx: &mut VisualTestContext, id: &str| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one directed Extract output; no fallback search");
                };
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Output, "value", &FieldType::JSON)
                );
                assert!(row.choices.iter().map(|(id, _)| id.as_str()).eq([
                    "incumbent",
                    "left_json",
                    "right_json"
                ]));
                assert!(row.literal().is_none() && row.new_local.is_none());
                assert_eq!(row.selected().unwrap().0.as_str(), id);
            });
        };

        click(cx, opener);
        staged(cx, "incumbent");
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, opener);
        click(cx, choice);
        staged(cx, "left_json");
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, opener);
        let session = studio.read_with(cx, |s, _| s.document_session.clone());
        studio.update(cx, |s, c| {
            let original = s.document.editable().unwrap();
            let OpenedWorkflow::Editable(model) = decode(&original.workflow_bytes()).unwrap()
            else {
                panic!("equal synthetic Extract replacement");
            };
            let mut replacement = Draft::new(model);
            replacement.selected = original.selected.clone();
            s.document = Document::Editable(Box::new(replacement));
            s.document_session = Rc::new(());
            c.notify();
        });
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert!(!Rc::ptr_eq(&session, &s.document_session))
        });
        click(cx, choice);
        staged(cx, "incumbent");
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::FormStale))
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| assert!(s.picker.is_none()));

        click(cx, opener);
        click(cx, choice);
        click(cx, choice);
        staged(cx, "right_json");
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["value"] = json!("right_json");
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
        studio.read_with(cx, |s, _| {
            let bytes = s.document.editable().unwrap().workflow_bytes();
            assert!(
                std::str::from_utf8(&bytes)
                    .unwrap()
                    .contains("9007199254740993.0100")
            );
            let OpenedWorkflow::Editable(copy) = decode(&bytes).unwrap() else {
                panic!("canonical in-memory wire only");
            };
            assert_eq!(copy.to_bytes().unwrap(), bytes);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_extract_json_search_stages_exact_destination_without_rewriting_literal_or_path(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = setup(cx);
    let wire = br#"{
        "schema_version":1,"workflow_id":"extract_search","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"incumbent","name":"Incumbent","type":"JSON","scope":"local"},
            {"id":"left_json","name":"D\u1eef li\u1ec7u","type":"JSON","scope":"local"},
            {"id":"right_json","name":"D\u1eef li\u1ec7u","type":"JSON","scope":"output"},
            {"id":"wrong_json","name":"D\u1eef li\u1ec7u","type":"Record","scope":"output"},
            {"id":"input_json","name":"D\u1eef li\u1ec7u","type":"Text","scope":"input"}
        ],
        "body":[{
            "kind":"action","id":"extract","action":"data.extract_json","version":1,
            "inputs":{
                "value":{"kind":"literal","value":{"type":"JSON","value":{"n":9007199254740993.0100}}},
                "path":{"kind":"literal","value":{"type":"Text","value":"  opaque $.location  "}}
            },
            "outputs":{"value":"incumbent"}
        }]
    }"#;
    let opener = "edit-extract-json-destination";
    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(model) = decode(wire).unwrap() else {
            panic!("exact synthetic Extract JSON");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(model))),
                "Synthetic",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        select(cx, 0);

        let before = snapshot(&studio, cx);
        let staged = |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one exact directed Extract output");
                };
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Output, "value", &FieldType::JSON)
                );
                assert!(row.choices.iter().map(|(id, _)| id.as_str()).eq([
                    "incumbent",
                    "left_json",
                    "right_json"
                ]));
                assert!(row.literal().is_none() && row.new_local.is_none());
                assert_eq!(row.selected().unwrap().0.as_str(), expected);
            });
        };
        // Both existing input-specific editors still mount (without destination search).
        for input in ["edit-typed-json-literal", "edit-extract-json-path"] {
            click(cx, input);
            assert!(cx.debug_bounds("typed-json-editor").is_some());
            assert!(cx.debug_bounds("binding-destination-filter").is_none());
            click(cx, "typed-json-cancel");
            assert_eq!(snapshot(&studio, cx), before);
        }

        let search = |cx: &mut VisualTestContext| {
            click(cx, opener);
            assert!(cx.debug_bounds("extract-json-destination-choice").is_some());
            assert!(
                cx.debug_bounds("binding-destination-filter").is_some(),
                "the verified saved Extract output must expose its bounded destination search"
            );
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let filter = binding_form(s).destination_filter.as_ref().unwrap();
                assert!(filter.input.focus_handle(c).is_focused(w));
            });
            cx.simulate_input("DU LIEU");
            cx.run_until_parked();
            for id in [
                "binding-destination-match-left_json",
                "binding-destination-match-right_json",
            ] {
                assert!(cx.debug_bounds(id).is_some(), "{id}");
            }
            for id in [
                "binding-destination-match-incumbent",
                "binding-destination-match-wrong_json",
                "binding-destination-match-input_json",
            ] {
                assert!(cx.debug_bounds(id).is_none(), "{id}");
            }
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            staged(cx, "incumbent");
            assert_eq!(snapshot(&studio, cx), before);
        };
        search(cx);
        click(cx, "binding-destination-match-right_json");
        staged(cx, "right_json");
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        // An equal-wire replacement retires a staged chooser even when the
        // workflow id, revision, declarations and node id are identical.
        search(cx);
        let old_session = studio.read_with(cx, |s, _| s.document_session.clone());
        studio.update(cx, |s, c| {
            let original = s.document.editable().unwrap();
            let OpenedWorkflow::Editable(model) = decode(&original.workflow_bytes()).unwrap()
            else {
                panic!("equal synthetic Extract replacement");
            };
            let mut replacement = Draft::new(model);
            replacement.selected = original.selected.clone();
            s.document = Document::Editable(Box::new(replacement));
            s.document_session = Rc::new(());
            c.notify();
        });
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert!(!Rc::ptr_eq(&old_session, &s.document_session))
        });
        click(cx, "binding-destination-match-right_json");
        staged(cx, "incumbent");
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::FormStale))
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        search(cx);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let filter = binding_form(s).destination_filter.as_ref().unwrap();
            assert!(filter.result_focus[1].is_focused(w));
        });
        let space = gpui::Keystroke::parse("space").unwrap();
        for is_held in [false, true] {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: space.clone(),
                is_held,
                prefer_character_input: false,
            });
        }
        cx.run_until_parked();
        staged(cx, "incumbent");
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        cx.run_until_parked();
        staged(cx, "left_json");
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");

        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["value"] = json!("left_json");
        assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
        // Real canonical encoder/decoder in RAM; never a durable Save As/Open claim.
        studio.read_with(cx, |s, _| {
            let bytes = s.document.editable().unwrap().workflow_bytes();
            assert!(
                std::str::from_utf8(&bytes)
                    .unwrap()
                    .contains("9007199254740993.0100")
            );
            assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
            let OpenedWorkflow::Editable(copy) = decode(&bytes).unwrap() else {
                panic!("exact v1 in-memory reopen");
            };
            assert_eq!(copy.to_bytes().unwrap(), bytes);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn v11_extract_json_insert_keeps_exact_lexemes_and_existing_writable_destination(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let palette = |cx: &mut VisualTestContext, command: &str| {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input(command);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    };
    palette(cx, "workspace.manager");
    click(cx, "manager-create-workflow");
    let baseline = snapshot(&studio, cx);
    assert!(baseline.0["body"].as_array().unwrap().is_empty());
    assert!(baseline.0["variables"].as_array().unwrap().is_empty());
    assert_eq!(baseline.1, 0);

    let offer = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, app| w.focus(&s.focus, app));
        cx.simulate_keystrokes("a");
        assert!(cx.debug_bounds("insert-picker").is_some());
        cx.simulate_input("data.extract_json");
        cx.run_until_parked();
        // Exact prior Factory52 offer. The Batch V stock tree lacks this row.
        click(cx, "picker-data.extract_json");
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert!(!form.editing() && form.entry.factory_insert_only());
            assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
            assert_eq!(
                (form.entry.id, form.entry.version),
                ("data.extract_json", 1)
            );
            let [value, path, output] = form.rows.as_slice() else {
                panic!("exact Extract literal/literal/output fields");
            };
            assert_eq!(
                directed(&[value.field, path.field, output.field]),
                [
                    (&FieldRole::Input, "value"),
                    (&FieldRole::Input, "path"),
                    (&FieldRole::Output, "value")
                ]
            );
            assert!(value.choices.is_empty() && path.choices.is_empty());
            assert!(value.literal().is_some() && path.literal().is_some());
            assert!(output.literal().is_none() && output.new_local.is_none());
            assert!(saved_form_fields(form.entry, FormMode::Single(output.field)).is_none());
            assert!(saved_form_fields(form.entry, FormMode::All).is_none());
        });
    };
    let fill = |cx: &mut VisualTestContext, index: usize, value: &str| {
        let focus = studio.update_in(cx, |s, w, app| {
            let form = binding_form(s);
            let focus = form.rows[index].literal().unwrap().focus_handle(app);
            w.focus(&focus, app);
            form.reveal_focus(w, app);
            app.notify();
            focus
        });
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
        cx.update(|w, _| assert!(focus.is_rendered(w) && focus.is_focused(w)));
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(value);
        cx.run_until_parked();
    };
    let path = "  $.é[0]  ";
    let value = r#"{"n":9007199254740993.0100,"name":"a\nb","signed":-0}"#;
    offer(cx);
    fill(cx, 0, value);
    fill(cx, 1, path);
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(s.locale.label(NO_JSON_DESTINATION))
        );
    });
    assert_eq!(snapshot(&studio, cx), baseline);
    click(cx, "cancel-insert");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), baseline);

    palette(cx, "view.variables");
    cx.simulate_keystrokes("alt-l");
    cx.run_until_parked();
    assert!(cx.debug_bounds("local-variables").is_some());
    cx.simulate_input("Extract result");
    click(cx, "variable-type-5");
    click(cx, "add-variable");
    let declared = snapshot(&studio, cx);
    let vars = declared.0["variables"].as_array().unwrap();
    assert_eq!(vars.len(), 1);
    assert_eq!(vars[0]["type"], "JSON");
    assert_eq!(vars[0]["scope"], "local");
    let selected = vars[0]["id"].as_str().unwrap();
    assert_eq!(declared.1, 1);

    offer(cx);
    fill(cx, 0, r#"{"n":1,"n":2}"#);
    fill(cx, 1, path);
    studio.read_with(cx, |s, _| {
        assert!(binding_form(s).rows[2].selected().is_none());
    });
    focus_csv_write_row(&studio, cx, 2);
    click(cx, "extract-json-insert-destination");
    studio.read_with(cx, |s, _| {
        let row = &binding_form(s).rows[2];
        assert_eq!(row.choices.len(), 1);
        assert_eq!(row.selected().unwrap().0.as_str(), selected);
    });
    assert_eq!(snapshot(&studio, cx), declared);
    for (case, invalid, reason) in [
        (
            "duplicate key",
            r#"{"private_marker":1,"private_marker":2}"#,
            Msg::Source(
                "Use valid JSON with unique object keys.",
                "Dùng JSON hợp lệ với các khóa không trùng lặp.",
            ),
        ),
        (
            "inexact numeric spelling",
            r#"{"private_marker":1E3}"#,
            Msg::Source(
                "A number cannot be saved with its exact spelling. Review it before applying.",
                "Không thể lưu nguyên cách viết của một số. Hãy kiểm tra lại số trước khi áp dụng.",
            ),
        ),
        (
            "malformed JSON",
            r#"{"private_marker":}"#,
            Msg::Source("Enter a valid JSON value", "Nhập giá trị JSON hợp lệ"),
        ),
    ] {
        fill(cx, 0, invalid);
        click(cx, "commit-insert");
        assert_eq!(
            snapshot(&studio, cx),
            declared,
            "{case}: Apply must not mutate"
        );
        cx.update(|w, c| {
            let s = studio.read(c);
            let [value, path_row, result] = binding_form(s).rows.as_slice() else {
                unreachable!()
            };
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(s.locale.label(reason)),
                "{case}: refusal explains the exact local cause without revealing source"
            );
            let input = value.literal().unwrap();
            assert_eq!(input.read(c).value(), invalid);
            assert!(input.focus_handle(c).is_focused(w));
            assert_eq!(path_row.literal().unwrap().read(c).value(), path);
            assert_eq!(result.selected().unwrap().0.as_str(), selected);
        });
    }
    fill(cx, 0, value);
    click(cx, "commit-insert");
    let authored = snapshot(&studio, cx);
    assert_eq!(authored.1, declared.1 + 1);
    assert_eq!(authored.0["variables"], declared.0["variables"]);
    let steps = authored.0["body"].as_array().unwrap();
    assert_eq!(steps.len(), 1);
    let action = &steps[0];
    assert_eq!(action["action"], "data.extract_json");
    assert_eq!(action["version"], 1);
    assert_eq!(action["inputs"]["value"]["kind"], "literal");
    assert_eq!(action["inputs"]["value"]["value"]["type"], "JSON");
    assert_eq!(
        action["inputs"]["value"]["value"]["value"],
        serde_json::from_str::<Value>(value).unwrap()
    );
    assert_eq!(action["inputs"]["path"]["value"]["value"], path);
    assert_eq!(action["outputs"]["value"], selected);

    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
    let persisted = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let persisted_text = std::str::from_utf8(&persisted).unwrap();
    assert!(persisted_text.contains("9007199254740993.0100"));
    let stored_signed = persisted_text
        .split_once(r#""signed":"#)
        .expect("the authored member must be persisted")
        .1
        .trim_start()
        .split(['\n', ',', '}'])
        .next()
        .unwrap()
        .trim();
    assert_eq!(stored_signed, "-0");
    assert_eq!(
        serde_json::from_slice::<Value>(&persisted).unwrap(),
        authored.0
    );
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let undone = snapshot(&studio, cx);
    let mut original = declared.0;
    original["revision"] = undone.0["revision"].clone();
    assert_eq!(undone, (original, declared.1));
    let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) =
        lensweft_editor::workflow::decode(&persisted).unwrap()
    else {
        panic!("authored Extract literal must reopen in memory");
    };
    assert_eq!(reopened.to_bytes().unwrap(), persisted);
    assert_eq!(reopened.editor().undo_depth(), 0);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_set_variable_text_output_rebind_keeps_its_same_key_literal_and_one_undo(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let opener = "edit-set-variable-text-destination";
    let choice = "saved-set-variable-destination-choice";
    let original_literal = "  007\r\nĐơn · e\u{0301}  ";
    for (locale, incumbent, alternative) in [
        (Locale::En, "text_local", "text_output"),
        (Locale::Vi, "text_output", "text_local"),
    ] {
        let wire = json!({
            "schema_version":1,"workflow_id":"saved_set_text","name":"Synthetic","revision":7,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"text_local","name":"Same","type":"Text","scope":"local"},
                {"id":"text_output","name":"Same","type":"Text","scope":"output"},
                {"id":"text_input","name":"Same","type":"Text","scope":"input"},
                {"id":"flag","name":"Same","type":"Boolean","scope":"local"},
                {"id":"json_dest","name":"Same","type":"JSON","scope":"output"}
            ],
            "body":[{"id":"step","kind":"action","action":"var.set","version":1,
                "inputs":{"value":{"kind":"literal","value":{"type":"Text","value":original_literal}}},
                "outputs":{"value":incumbent}}]
        });
        let install = |cx: &mut VisualTestContext, wire: &Value| {
            let bytes = serde_json::to_vec(wire).unwrap();
            let OpenedWorkflow::Editable(model) = decode(&bytes).unwrap() else {
                panic!("canonical synthetic saved Set Variable");
            };
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(model))),
                    "Synthetic",
                    w,
                    c,
                );
                w.focus(&s.search_trigger, c);
            });
            cx.run_until_parked();
            select(cx, 0);
        };
        install(cx, &wire);
        let before = snapshot(&studio, cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(
                matches!(draft.selected_node(), Some(Node::Action { action, .. })
                if (action.id(), action.version()) == ("var.set", 1)
                    && crate::catalog::binding_entry(action).is_none())
            );
        });
        assert!(
            cx.debug_bounds(opener).is_some(),
            "saved Set Variable needs its native output-only opener"
        );
        let staged = |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, c| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one canonical writable Text output")
                };
                let [_, output] = lensweft_editor::set_variable_text_fields().unwrap();
                assert!(std::ptr::eq(row.field, output));
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Output, "value", &FieldType::Any)
                );
                assert!(
                    row.literal().is_none()
                        && row.variable_focus().is_none()
                        && row.new_local.is_none()
                );
                let filter = form
                    .destination_filter
                    .as_ref()
                    .expect("saved output search");
                assert!(filter.input.read(c).value().is_empty());
                assert!(filter.visible_indices(row, c).is_empty());
                assert!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .eq(["text_local", "text_output"])
                );
                assert_ne!(row.choices[0].1, row.choices[1].1);
                assert_eq!(row.selected().unwrap().0.as_str(), expected);
            });
        };
        click(cx, opener);
        staged(cx, incumbent);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, opener);
        click(cx, choice);
        staged(cx, alternative);
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, opener);
        let session = studio.read_with(cx, |s, _| s.document_session.clone());
        studio.update(cx, |s, c| {
            let original = s.document.editable().unwrap();
            let OpenedWorkflow::Editable(model) = decode(&original.workflow_bytes()).unwrap()
            else {
                panic!("same wire, different session");
            };
            let mut replacement = Draft::new(model);
            replacement.selected = original.selected.clone();
            s.document = Document::Editable(Box::new(replacement));
            s.document_session = Rc::new(());
            c.notify();
        });
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert!(!Rc::ptr_eq(&session, &s.document_session))
        });
        click(cx, choice);
        staged(cx, incumbent);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::FormStale))
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| assert!(s.picker.is_none()));

        click(cx, opener);
        click(cx, choice);
        staged(cx, alternative);
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["value"] = json!(alternative);
        assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
        studio.read_with(cx, |s, _| {
            let bytes = s.document.editable().unwrap().workflow_bytes();
            let OpenedWorkflow::Editable(copy) = decode(&bytes).unwrap() else {
                panic!("canonical in-memory bytes");
            };
            assert_eq!(copy.to_bytes().unwrap(), bytes);
            assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));

        let mut singleton = wire;
        singleton["variables"]
            .as_array_mut()
            .unwrap()
            .retain(|v| v["id"] != alternative);
        install(cx, &singleton);
        assert!(
            cx.debug_bounds("saved-set-variable-text-destination")
                .is_some()
        );
        assert!(cx.debug_bounds(opener).is_none());
        assert!(cx.debug_bounds("binding-destination-filter").is_none());
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_set_variable_text_search_stages_existing_ids_without_editing_same_key_literal(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let opener = "edit-set-variable-text-destination";
    for (locale, incumbent, alternative, match_selector, result_slot) in [
        (
            Locale::En,
            "text_local",
            "text_output",
            "binding-destination-match-text_output",
            1,
        ),
        (
            Locale::Vi,
            "text_output",
            "text_local",
            "binding-destination-match-text_local",
            0,
        ),
    ] {
        let wire = json!({
            "schema_version":1,"workflow_id":"saved_set_text_search","name":"Synthetic","revision":7,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"text_local","name":"Same","type":"Text","scope":"local"},
                {"id":"text_output","name":"Same","type":"Text","scope":"output"},
                {"id":"text_input","name":"Same","type":"Text","scope":"input"},
                {"id":"flag","name":"Same","type":"Boolean","scope":"local"},
                {"id":"json_dest","name":"Same","type":"JSON","scope":"output"}
            ],
            "body":[{"id":"step","kind":"action","action":"var.set","version":1,
                "inputs":{"value":{"kind":"literal","value":{"type":"Text","value":"  007\r\nĐơn · e\u{0301}  "}}},
                "outputs":{"value":incumbent}}]
        });
        let bytes = serde_json::to_vec(&wire).unwrap();
        let OpenedWorkflow::Editable(model) = decode(&bytes).unwrap() else {
            panic!("canonical synthetic saved Set Variable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(model))),
                "Synthetic",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        let staged = |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, _| {
                let [row] = binding_form(s).rows.as_slice() else {
                    panic!("one exact directed Set Variable output");
                };
                let [_, output] = lensweft_editor::set_variable_text_fields().unwrap();
                assert!(std::ptr::eq(row.field, output));
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Output, "value", &FieldType::Any)
                );
                assert!(row.literal().is_none() && row.variable_focus().is_none());
                assert!(row.new_local.is_none());
                assert!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .eq(["text_local", "text_output"])
                );
                assert_ne!(row.choices[0].1, row.choices[1].1);
                assert_eq!(row.selected().unwrap().0.as_str(), expected);
            });
        };

        // This private base deliberately has no editable same-key input.
        assert!(cx.debug_bounds("edit-set-variable-text").is_none());
        assert!(cx.debug_bounds("binding-destination-filter").is_none());

        let open_search = |cx: &mut VisualTestContext| {
            click(cx, opener);
            assert!(
                cx.debug_bounds("saved-set-variable-destination-choice")
                    .is_some()
            );
            staged(cx, incumbent);
            assert!(
                cx.debug_bounds("binding-destination-filter").is_some(),
                "saved exact Text destination has no search control"
            );
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let filter = binding_form(s).destination_filter.as_ref().unwrap();
                assert!(filter.input.focus_handle(c).is_focused(w));
            });
            cx.simulate_input("same");
            cx.run_until_parked();
            for id in [
                "binding-destination-match-text_local",
                "binding-destination-match-text_output",
            ] {
                assert!(cx.debug_bounds(id).is_some(), "{id}");
            }
            for id in [
                "binding-destination-match-text_input",
                "binding-destination-match-flag",
                "binding-destination-match-json_dest",
            ] {
                assert!(cx.debug_bounds(id).is_none(), "{id}");
            }
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            staged(cx, incumbent);
            assert_eq!(snapshot(&studio, cx), before);
        };

        open_search(cx);
        click(cx, match_selector);
        staged(cx, alternative);
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        open_search(cx);
        let original_session = studio.read_with(cx, |s, _| s.document_session.clone());
        studio.update(cx, |s, c| {
            let original = s.document.editable().unwrap();
            let OpenedWorkflow::Editable(model) = decode(&original.workflow_bytes()).unwrap()
            else {
                panic!("equal synthetic Set Variable replacement");
            };
            let mut replacement = Draft::new(model);
            replacement.selected = original.selected.clone();
            s.document = Document::Editable(Box::new(replacement));
            s.document_session = Rc::new(());
            c.notify();
        });
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert!(!Rc::ptr_eq(&original_session, &s.document_session))
        });
        click(cx, match_selector);
        staged(cx, incumbent);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::FormStale))
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        open_search(cx);
        for _ in 0..=result_slot {
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
        }
        cx.update(|w, c| {
            let s = studio.read(c);
            let filter = binding_form(s).destination_filter.as_ref().unwrap();
            assert!(filter.result_focus[result_slot].is_focused(w));
        });
        let space = gpui::Keystroke::parse("space").unwrap();
        for held in [false, true] {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: space.clone(),
                is_held: held,
                prefer_character_input: false,
            });
        }
        cx.run_until_parked();
        staged(cx, incumbent);
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        cx.run_until_parked();
        staged(cx, alternative);
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["value"] = json!(alternative);
        assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
        // The canonical encoder/decoder is real; this does not cover Save As or Open.
        studio.read_with(cx, |s, _| {
            let bytes = s.document.editable().unwrap().workflow_bytes();
            assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
            let OpenedWorkflow::Editable(copy) = decode(&bytes).unwrap() else {
                panic!("canonical v1 in-memory reopen");
            };
            assert_eq!(copy.to_bytes().unwrap(), bytes);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn file_write_text_saved_path_is_opaque_and_refuses_blank_before_any_edit(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    for (locale, reference) in [(Locale::En, false), (Locale::Vi, true)] {
        let prior_path = if reference {
            json!({"kind":"variable","id":"source"})
        } else {
            json!({"kind":"literal","value":{"type":"FilePath","value":"  opaque/prior.out  "}})
        };
        let mut wire = json!({
            "schema_version":1,"workflow_id":"saved_file_write","name":"Synthetic File Write",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"source","name":"InertPrivatePathName","type":"FilePath","scope":"input"},
                {"id":"text_input","name":"Shared","type":"Text","scope":"input"},
                {"id":"result","name":"Shared","type":"FilePath","scope":"output"}
            ],
            "body":[{"id":"write","kind":"action","action":"file.write_text","version":1,
                "inputs":{
                    "path":prior_path,
                    "text":{"kind":"variable","id":"text_input"},
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail_if_exists"}},
                    "encoding":{"kind":"literal","value":{"type":"Text","value":"utf-8"}}
                },
                "outputs":{"file":"result"}
            }]
        });
        if !reference {
            wire["body"][0]["inputs"]
                .as_object_mut()
                .unwrap()
                .remove("encoding");
        }
        wire["variables"].as_array_mut().unwrap().extend([
            json!({"id":"source_two","name":"InertPrivatePathName","type":"FilePath","scope":"input"}),
            json!({"id":"private_file","name":"Shared","type":"FilePath","scope":"local"}),
        ]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("exact pre-existing File Write authoring must mount editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic File Write",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        assert!(
            cx.debug_bounds("file-write-saved-edit-path").is_some(),
            "existing File Write Text requires its exact saved Path Properties affordance"
        );
        assert!(cx.debug_bounds("file-write-saved-result-passive").is_some());
        assert!(cx.debug_bounds("file-write-saved-edit-text").is_some());
        assert!(
            cx.debug_bounds("file-write-saved-edit-destination")
                .is_some()
        );
        for forbidden in ["file-write-saved-edit-result", "edit-all-fields"] {
            assert!(cx.debug_bounds(forbidden).is_none(), "{forbidden}");
        }
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
            let tree = w
                .debug_a11y_tree_json()
                .expect("painted File Write Properties tree");
            assert!(
                !tree.contains("opaque/prior.out") && !tree.contains("InertPrivatePathName"),
                "path bytes and source chooser caption remain outside passive Properties"
            );
        });
        let open_editor = |cx: &mut VisualTestContext| {
            click(cx, "file-write-saved-edit-path");
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                assert!(!form.entry.can_insert() && form.editing());
                let [row] = form.rows.as_slice() else {
                    panic!("File Write must expose a single Path row");
                };
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Input, "path", &FieldType::FilePath)
                );
                assert!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .eq(["source", "source_two"]),
                    "neither writable destination nor Text declaration is an input"
                );
                assert_ne!(row.choices[0].1, row.choices[1].1);
                assert_eq!(
                    row.selected().map(|(id, _)| id.as_str()),
                    reference.then_some("source")
                );
                assert!(row.new_local.is_none() && row.text_modes.is_some());
            });
        };
        let set_path = |cx: &mut VisualTestContext, input: &str| {
            studio.update_in(cx, |s, w, c| {
                let form = binding_form(s);
                w.focus(&form.rows[0].literal().unwrap().focus_handle(c), c);
                form.reveal_focus(w, c);
            });
            cx.simulate_keystrokes("ctrl-a backspace");
            if !input.is_empty() {
                cx.simulate_input(input);
            }
            cx.run_until_parked();
        };
        open_editor(cx);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        open_editor(cx);
        if reference {
            click(cx, "ea-text-mode-0");
        }
        set_path(cx, " \t\n ");
        click(cx, "commit-insert");
        let focused = studio.read_with(cx, |s, c| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::PathRequired))
            );
            binding_form(s).rows[0].literal().unwrap().focus_handle(c)
        });
        cx.update(|w, _| assert!(focused.is_focused(w)));
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);

        open_editor(cx);
        let path_wire = if reference {
            click(cx, "ea-text-variable-0");
            studio.read_with(cx, |s, _| {
                let row = &binding_form(s).rows[0];
                assert_eq!(row.selected().unwrap().0.as_str(), "source_two");
            });
            json!({"kind":"variable","id":"source_two"})
        } else {
            let exact = "  inert/Đo\u{301}t/\tA\n  ";
            set_path(cx, exact);
            click(cx, "ea-text-mode-0");
            click(cx, "ea-text-variable-0");
            click(cx, "ea-text-mode-0");
            studio.read_with(cx, |s, c| {
                assert_eq!(
                    binding_form(s).rows[0].literal().unwrap().read(c).value(),
                    exact
                );
            });
            json!({"kind":"literal","value":{"type":"FilePath","value":exact}})
        };
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["path"] = path_wire;
        assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));

        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("only the authored workflow bytes are reopened");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        cx.simulate_keystrokes("alt-1 ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_required_table_never_cycles_to_an_unset_destination(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    for (locale, multiple) in [(Locale::En, false), (Locale::Vi, true)] {
        let incumbent = if multiple {
            "table_output"
        } else {
            "table_local"
        };
        let mut vars = vec![
            json!({"id":"source","name":"Path declaration","type":"FilePath","scope":"input"}),
            json!({"id":"table_local","name":"Rows","type":"DataTable","scope":"local"}),
            json!({"id":"wrong_scope","name":"Rows","type":"DataTable","scope":"input"}),
            json!({"id":"wrong_type","name":"Rows","type":"Text","scope":"output"}),
        ];
        if multiple {
            vars.push(
                json!({"id":"table_output","name":"Rows","type":"DataTable","scope":"output"}),
            );
        }
        let seed = json!({
            "schema_version":1,"workflow_id":"csv_table_required","name":"Saved CSV draft",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":vars,
            "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
                "inputs":{"path":{"kind":"variable","id":"source"},
                    "delimiter":{"kind":"literal","value":{"type":"Text","value":"\t"}}},
                "outputs":{"table":incumbent}}]
        });
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("expected inert editable CSV");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved CSV draft",
                w,
                c,
            );
        });
        select(cx, 0);
        let unchanged = snapshot(&studio, cx);
        let open = |cx: &mut VisualTestContext| {
            click(cx, "file-edit-3");
            let focus = studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                assert!(form.editing());
                assert_eq!((form.entry.id, form.entry.version), ("csv.read", 1));
                let [row] = form.rows.as_slice() else {
                    panic!("saved Table Single");
                };
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Output, "table", &FieldType::DataTable)
                );
                assert_eq!(row.selected().unwrap().0.as_str(), incumbent);
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    if multiple {
                        vec!["table_local", "table_output"]
                    } else {
                        vec!["table_local"]
                    }
                );
                assert!(row.new_local.is_none());
                row.focus.clone()
            });
            cx.update(|w, app| w.focus(&focus, app));
        };
        let choose = |cx: &mut VisualTestContext, expected: &str| {
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
            assert_eq!(
                studio
                    .read_with(cx, |s, _| {
                        binding_form(s).rows[0]
                            .selected()
                            .map(|choice| choice.0.as_str().to_owned())
                    })
                    .as_deref(),
                Some(expected),
                "an existing required DataTable selection must not cycle to an impossible blank"
            );
        };

        open(cx);
        choose(cx, "table_local");
        cx.simulate_keystrokes("escape");
        assert_eq!(snapshot(&studio, cx), unchanged);
        open(cx);
        choose(cx, "table_local");
        if multiple {
            choose(cx, "table_output");
            choose(cx, "table_local");
        }
        click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        if multiple {
            let (edited, count) = snapshot(&studio, cx);
            let mut expected = unchanged.0.clone();
            expected["revision"] = json!(8);
            expected["body"][0]["outputs"]["table"] = json!("table_local");
            assert_eq!((edited, count), (expected, 1));
            studio.read_with(cx, |s, _| {
                let bytes = s.document.editable().unwrap().workflow_bytes();
                let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
                    panic!("saved CSV binding should reopen");
                };
                assert_eq!(reopened.to_bytes().unwrap(), bytes);
            });
            cx.simulate_keystrokes("ctrl-z");
            cx.run_until_parked();
            let mut expected = unchanged.0;
            expected["revision"] = json!(9);
            assert_eq!(snapshot(&studio, cx), (expected, 0));
        } else {
            assert_eq!(snapshot(&studio, cx), unchanged);
        }
    }
}

fn assert_csv_saved_capacity_alert(window: &Window, expected: &str) {
    let tree: Value = serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
    let alert_id = format!("{:?}", gpui::ElementId::from("picker-error"));
    assert!(
        tree["nodes"].as_object().unwrap().values().any(|node| {
            node["element_id"].as_str() == Some(alert_id.as_str())
                && node["aria"]["role"] == "Alert"
                && node["aria"]["label"] == expected
        }),
        "the mounted workflow size refusal is exposed as the actual Alert"
    );
}

fn check_saved_csv_option_capacity(cx: &mut TestAppContext, reference_mode: bool) {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let long = format!("encoding_{}", "x".repeat(80));
    let escaped = "\"".repeat(48);
    let text = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let reference = |id: &str| json!({"kind":"variable","id":id});
    let (key, selector, locale, delimiter, encoding, oversized_wire, oversized, fitting) =
        if reference_mode {
            (
                "encoding",
                "file-edit-2",
                Locale::Vi,
                text("\t"),
                reference("enc_a"),
                reference(&long),
                Input::Variable(Id::new(long.as_str()).unwrap()),
                reference("enc_b"),
            )
        } else {
            (
                "delimiter",
                "file-edit-1",
                Locale::En,
                text("A"),
                text("utf-8"),
                text(&escaped),
                Input::Text(escaped.clone()),
                text("B"),
            )
        };
    let mut seed = json!({
        "schema_version":1,"workflow_id":"csv_option_retry","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
        "variables":[
            {"id":"path","name":"Source","type":"FilePath","scope":"input"},
            {"id":"enc_a","name":"Same","type":"Text","scope":"input"},
            {"id":long,"name":"Same","type":"Text","scope":"input"},
            {"id":"enc_b","name":"Same","type":"Text","scope":"input"},
            {"id":"local_decoy","name":"Same","type":"Text","scope":"local"},
            {"id":"boolean_decoy","name":"Same","type":"Boolean","scope":"input"},
            {"id":"rows","name":"Rows","type":"DataTable","scope":"output"}
        ],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":reference("path"),"delimiter":delimiter,"encoding":encoding},
            "outputs":{"table":"rows"}}]
    });
    let overhead = serde_json::to_vec(&seed).unwrap().len();
    seed["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - overhead - 2));
    let mut overflow = seed.clone();
    overflow["revision"] = json!(8);
    overflow["body"][0]["inputs"][key] = oversized_wire;
    assert!(serde_json::to_vec(&overflow).unwrap().len() > MAX_WORKFLOW_BYTES);
    drop(overflow);

    let OpenedWorkflow::Editable(mut draft) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("the inert CSV workflow must reopen");
    };
    let original = draft.to_bytes().unwrap();
    let original_history = draft.editor().history_state();
    assert_eq!(original.len(), MAX_WORKFLOW_BYTES - 1);
    // Stock and candidate must both contain D118. Use the
    // actual encoder and same ID/literal independently of which UI is mounted.
    assert_eq!(
        draft.dispatch_with_diagnostic(lensweft_editor::Command::SetBinding {
            workflow: Id::new("csv_option_retry").unwrap(),
            revision: 7,
            node_id: Id::new("read").unwrap(),
            binding: Binding::Field {
                action: "csv.read".into(),
                version: 1,
                change: Change::Input {
                    key: key.into(),
                    value: Some(oversized),
                },
            },
        }),
        Err(DraftEditError::WireTooLarge),
        "the same existing selected binding exceeds the v1 encoder"
    );
    assert!(draft.to_bytes().unwrap() == original);
    assert_eq!(draft.editor().history_state(), original_history);
    assert_eq!(draft.editor().undo_depth(), 0);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(draft))),
            "Synthetic",
            w,
            c,
        );
        s.locale = locale;
        w.focus(&s.search_trigger, c);
    });
    select(cx, 0);
    let before = snapshot(&studio, cx);
    click(cx, selector);
    cx.update(|w, app| {
        let [row] = binding_form(studio.read(app)).rows.as_slice() else {
            panic!("expected the exact saved option in Single");
        };
        assert_eq!(
            (
                &row.field.role,
                row.field.key,
                &row.field.ty,
                row.field.required
            ),
            (&FieldRole::Input, key, &FieldType::Text, false)
        );
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["enc_a", long.as_str(), "enc_b"]
        );
        let focus = if reference_mode {
            assert_eq!(row.selected().unwrap().0.as_str(), "enc_a");
            assert!(
                row.variable_focus().is_none(),
                "existing generic reference control"
            );
            row.focus.clone()
        } else {
            row.literal().unwrap().focus_handle(app)
        };
        assert!(focus.is_rendered(w));
        w.focus(&focus, app);
    });
    if reference_mode {
        cx.simulate_keystrokes("space");
    } else {
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(&escaped);
    }
    cx.run_until_parked();
    assert!(snapshot(&studio, cx) == before);
    click(cx, "commit-insert");
    assert!(snapshot(&studio, cx) == before);
    cx.update(|w, app| {
        let s = studio.read(app);
        assert_eq!(s.document.editable().unwrap().editor().history_state(), original_history);
        let expected = match locale {
            Locale::En => "This edit would exceed the workflow size limit. Remove some content and try again.",
            Locale::Vi => "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        };
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(expected),
            "{key} had a valid staged choice; only the workflow size limit blocked it"
        );
        assert_csv_saved_capacity_alert(w, expected);
        let row = &binding_form(s).rows[0];
        if reference_mode {
            assert_eq!(row.selected().unwrap().0.as_str(), long);
            assert!(row.focus.is_focused(w), "retry stays on the live Text declaration chooser");
        } else {
            let input = row.literal().unwrap();
            assert_eq!(input.read(app).value(), escaped);
            assert!(input.focus_handle(app).is_focused(w), "retry stays in the same literal Text input");
        }
    });
    if reference_mode {
        cx.simulate_keystrokes("space");
    } else {
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("B");
    }
    cx.run_until_parked();
    assert!(snapshot(&studio, cx) == before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"][key] = fitting;
    let (saved, depth) = snapshot(&studio, cx);
    assert!(
        saved == expected,
        "the in-place retry changes only the selected CSV option"
    );
    assert_eq!(depth, before.1 + 1);
    let saved_bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&saved_bytes).unwrap() else {
        panic!("the fitting CSV edit must reopen");
    };
    assert!(reopened.to_bytes().unwrap() == saved_bytes);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    expected = before.0;
    expected["revision"] = json!(9);
    let (undone, depth) = snapshot(&studio, cx);
    assert!(undone == expected);
    assert_eq!(depth, before.1);
}

#[gpui::test]
fn saved_csv_delimiter_capacity_is_not_stale_and_retries_as_literal(cx: &mut TestAppContext) {
    check_saved_csv_option_capacity(cx, false);
}

#[gpui::test]
fn saved_csv_encoding_capacity_is_not_stale_and_retries_by_stable_id(cx: &mut TestAppContext) {
    check_saved_csv_option_capacity(cx, true);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_output_capacity_retries_the_same_chooser_in_an_inert_tabular_workflow(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    const CURRENT: &str = "aa";
    const OVERFLOW: &str = "csv_output_with_longer_stable_id";
    const FITS: &str = "bbb";
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let editable = |wire: &Value| {
        let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(wire).unwrap()).unwrap()
        else {
            panic!("exact already-authored tabular workflow");
        };
        draft
    };
    let mut seed = json!({
        "schema_version":1,"workflow_id":"tabular_saved_dest","name":"Inert table authoring",
        "revision":7,"resources":[],"subflows":[],
        "layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
        "variables":[
            {"id":"csv_path","name":"Declared path","type":"FilePath","scope":"input"},
            {"id":CURRENT,"name":"Rows","type":"DataTable","scope":"local"},
            {"id":OVERFLOW,"name":"Rows","type":"DataTable","scope":"output"},
            {"id":FITS,"name":"Rows","type":"DataTable","scope":"output"},
            {"id":"map_input","name":"Independent rows","type":"DataTable","scope":"input"},
            {"id":"lookup_input","name":"Independent rows","type":"DataTable","scope":"input"},
            {"id":"mapping","name":"Mapping","type":"Record","scope":"input"},
            {"id":"key","name":"Key","type":"Record","scope":"input"},
            {"id":"map_result","name":"Mapped","type":"DataTable","scope":"output"},
            {"id":"lookup_result","name":"Matched","type":"Record","scope":"local"}
        ],
        "body":[
            {"id":"read","kind":"action","action":"csv.read","version":1,
                "inputs":{"path":{"kind":"variable","id":"csv_path"},
                    "delimiter":{"kind":"literal","value":{"type":"Text","value":"\t"}}},
                "outputs":{"table":CURRENT}},
            {"id":"map","kind":"action","action":"data.map_columns","version":1,
                "inputs":{"table":{"kind":"variable","id":"map_input"},
                    "mapping":{"kind":"variable","id":"mapping"}},
                "outputs":{"table":"map_result"}},
            {"id":"lookup","kind":"action","action":"data.lookup","version":1,
                "inputs":{"table":{"kind":"variable","id":"lookup_input"},
                    "key":{"kind":"variable","id":"key"}},
                "outputs":{"record":"lookup_result"}}
        ]
    });
    let canonical_size = serde_json::to_vec(&seed).unwrap().len();
    // At the cap, the v1 encoder uses compact JSON and includes its final newline.
    seed["layout"]["groups"][0]["name"] =
        json!("p".repeat(MAX_WORKFLOW_BYTES - 2 - canonical_size));
    let mut workflow = editable(&seed);
    assert_eq!(workflow.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES - 1);
    let history = workflow.editor().history_state();
    let wire = workflow.to_bytes().unwrap();
    assert_eq!(
        workflow.dispatch_with_diagnostic(lensweft_editor::Command::SetBinding {
            workflow: Id::new("tabular_saved_dest").unwrap(),
            revision: 7,
            node_id: Id::new("read").unwrap(),
            binding: Binding::Field {
                action: "csv.read".into(),
                version: 1,
                change: Change::Output {
                    key: "table".into(),
                    value: Some(Id::new(OVERFLOW).unwrap()),
                },
            },
        }),
        Err(lensweft_editor::workflow::DraftEditError::WireTooLarge)
    );
    assert!(workflow.to_bytes().unwrap() == wire);
    assert_eq!(workflow.editor().history_state(), history);
    assert_eq!(workflow.editor().undo_depth(), 0);
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Inert table authoring",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    let before = snapshot(&studio, cx);
    click(cx, "file-edit-3");
    let staged = |cx: &mut VisualTestContext, expected| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("saved table destination Single");
            };
            assert_eq!(
                (&row.field.role, row.field.key, &row.field.ty),
                (&FieldRole::Output, "table", &FieldType::DataTable)
            );
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                [CURRENT, OVERFLOW, FITS, "map_result"]
            );
            assert!(row.new_local.is_none() && row.literal().is_none());
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
            row.focus.clone()
        })
    };
    let chooser = staged(cx, CURRENT);
    studio.update_in(cx, |s, w, c| {
        w.focus(&chooser, c);
        binding_form(s).reveal_focus(w, c);
    });
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    staged(cx, OVERFLOW);
    click(cx, "commit-insert");
    cx.update(|w, app| {
        let s = studio.read(app);
        let expected = "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.";
        assert_eq!(
            s.picker.as_ref().and_then(|picker| picker.error),
            Some(expected),
            "the valid selected declaration is rejected for size, rather than accepted or reported stale"
        );
        assert_eq!(s.document.editable().unwrap().editor().history_state(), history);
        assert!(chooser.is_focused(w), "retry stays on this live Table chooser");
        assert_csv_saved_capacity_alert(w, expected);
    });
    staged(cx, OVERFLOW);
    assert!(snapshot(&studio, cx) == before);
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    staged(cx, FITS);
    click(cx, "commit-insert");

    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["table"] = json!(FITS);
    assert!(snapshot(&studio, cx) == (expected, 1));
    studio.read_with(cx, |s, _| {
        let bytes = s.document.editable().unwrap().workflow_bytes();
        assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES);
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("exact-fit tabular workflow remains reopenable");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
    });
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert!(snapshot(&studio, cx) == (undone, 0));
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_lookup_key_search_selects_only_existing_workflow_input_record_ids(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1,"workflow_id":"lookup_key_search","name":"Lookup",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"table","name":"Input table","type":"DataTable","scope":"input"},
            {"id":"primary","name":"Incumbent","type":"Record","scope":"input"},
            {"id":"alternate","name":"Khóa hồ sơ","type":"Record","scope":"input"},
            {"id":"last","name":"Khóa hồ sơ","type":"Record","scope":"input"},
            {"id":"private","name":"Khóa hồ sơ","type":"Record","scope":"local"},
            {"id":"record_out","name":"Khóa hồ sơ","type":"Record","scope":"output"},
            {"id":"wrong_type","name":"Khóa hồ sơ","type":"Text","scope":"input"}
        ],
        "body":[{"id":"lookup","kind":"action","action":"data.lookup","version":1,
            "inputs":{"table":{"kind":"variable","id":"table"},
                      "key":{"kind":"variable","id":"primary"}},
            "outputs":{"record":"record_out"}
        }]
    });
    let raw = serde_json::to_vec(&wire).unwrap();
    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(workflow) = decode(&raw).unwrap() else {
            panic!("exact saved Lookup Record input");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved Lookup",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        assert_eq!(before, (wire.clone(), 0));
        let staged = |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, _| {
                let [row] = binding_form(s).rows.as_slice() else {
                    panic!("one exact saved Lookup Key");
                };
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Input, "key", &FieldType::Record)
                );
                assert!(row.literal().is_none() && row.new_local.is_none());
                assert!(row.choices.iter().map(|(id, _)| id.as_str()).eq([
                    "primary",
                    "alternate",
                    "last"
                ]));
                assert_ne!(row.choices[1].1, row.choices[2].1);
                assert_eq!(row.selected().unwrap().0.as_str(), expected);
            });
        };

        click(cx, "file-edit-0");
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        let search = |cx: &mut VisualTestContext| {
            click(cx, "file-edit-1");
            assert!(
                cx.debug_bounds("binding-source-filter").is_some(),
                "saved Lookup Key has no direct search"
            );
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let filter = binding_form(s).destination_filter.as_ref().unwrap();
                assert!(filter.input.focus_handle(c).is_focused(w));
            });
            cx.simulate_input("khoa ho so");
            cx.run_until_parked();
            for id in [
                "binding-source-match-alternate",
                "binding-source-match-last",
            ] {
                assert!(cx.debug_bounds(id).is_some(), "{id}");
            }
            for id in [
                "binding-source-match-primary",
                "binding-source-match-private",
                "binding-source-match-record_out",
                "binding-source-match-wrong_type",
            ] {
                assert!(cx.debug_bounds(id).is_none(), "{id}");
            }
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            staged(cx, "primary");
            assert_eq!(snapshot(&studio, cx), before);
        };

        search(cx);
        click(cx, "binding-source-match-last");
        staged(cx, "last");
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        search(cx);
        studio.update(cx, |s, c| {
            let original = s.document.editable().unwrap();
            let OpenedWorkflow::Editable(model) = decode(&original.workflow_bytes()).unwrap()
            else {
                panic!("equal-wire Lookup replacement");
            };
            let mut replacement = Draft::new(model);
            replacement.selected = original.selected.clone();
            s.document = Document::Editable(Box::new(replacement));
            s.document_session = Rc::new(());
            c.notify();
        });
        cx.run_until_parked();
        click(cx, "binding-source-match-last");
        staged(cx, "primary");
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::FormStale))
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        search(cx);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let filter = binding_form(s).destination_filter.as_ref().unwrap();
            assert!(filter.result_focus[1].is_focused(w));
        });
        let space = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        staged(cx, "primary");
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        cx.run_until_parked();
        staged(cx, "alternate");
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");

        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["key"]["id"] = json!("alternate");
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
        studio.read_with(cx, |s, _| {
            let bytes = s.document.editable().unwrap().workflow_bytes();
            let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
                panic!("authored Lookup Record reference should reopen");
            };
            assert_eq!(reopened.to_bytes().unwrap(), bytes);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_lookup_table_search_stages_only_existing_workflow_input_datatable_ids(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1,"workflow_id":"lookup_table_search","name":"Lookup Table",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"table_a","name":"Dữ liệu","type":"DataTable","scope":"input"},
            {"id":"table_b","name":"Dữ liệu","type":"DataTable","scope":"input"},
            {"id":"local_rows","name":"Dữ liệu","type":"DataTable","scope":"local"},
            {"id":"output_rows","name":"Dữ liệu","type":"DataTable","scope":"output"},
            {"id":"key","name":"Dữ liệu","type":"Record","scope":"input"},
            {"id":"wrong_type","name":"Dữ liệu","type":"Text","scope":"input"},
            {"id":"matched_a","name":"Matching record","type":"Record","scope":"output"},
            {"id":"matched_b","name":"Matching record","type":"Record","scope":"local"}
        ],
        "body":[{"id":"lookup","kind":"action","action":"data.lookup","version":1,
            "inputs":{"table":{"kind":"variable","id":"table_a"},
                      "key":{"kind":"variable","id":"key"}},
            "outputs":{"record":"matched_a"}
        }]
    });
    let raw = serde_json::to_vec(&wire).unwrap();
    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(workflow) = decode(&raw).unwrap() else {
            panic!("existing saved Lookup Workflow Input DataTable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved Lookup",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        assert_eq!(before, (wire.clone(), 0));
        let check_table = |cx: &mut VisualTestContext, wanted| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("exact saved Lookup Table Single");
                };
                assert!(form.editing());
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Input, "table", &FieldType::DataTable)
                );
                assert!(row.literal().is_none() && row.new_local.is_none());
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["table_a", "table_b"]
                );
                assert_ne!(row.choices[0].1, row.choices[1].1);
                assert_eq!(row.selected().unwrap().0.as_str(), wanted);
            });
        };

        // An equally populated writable Record chooser is not a Table input filter.
        click(cx, "file-edit-2");
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        let open_search = |cx: &mut VisualTestContext, query: &str| {
            click(cx, "file-edit-0");
            check_table(cx, "table_a");
            assert!(
                cx.debug_bounds("binding-source-filter").is_some(),
                "saved Lookup Table needs a direct search for existing DataTable Workflow Inputs"
            );
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            cx.update(|window, app| {
                let s = studio.read(app);
                let filter = binding_form(s).destination_filter.as_ref().unwrap();
                assert!(filter.input.focus_handle(app).is_focused(window));
            });
            cx.simulate_input(query);
            cx.run_until_parked();
            assert!(cx.debug_bounds("binding-source-match-table_b").is_some());
            for excluded in [
                "binding-source-match-local_rows",
                "binding-source-match-output_rows",
                "binding-source-match-key",
                "binding-source-match-wrong_type",
                "binding-source-match-matched_a",
            ] {
                assert!(cx.debug_bounds(excluded).is_none(), "{excluded}");
            }
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            check_table(cx, "table_a");
            assert_eq!(snapshot(&studio, cx), before);
        };
        open_search(cx, "du lieu");
        assert!(cx.debug_bounds("binding-source-match-table_a").is_some());
        click(cx, "binding-source-match-table_b");
        check_table(cx, "table_b");
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        open_search(cx, "table_b");
        assert!(cx.debug_bounds("binding-source-match-table_a").is_none());
        click(cx, "binding-source-match-table_b");
        check_table(cx, "table_b");
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["table"]["id"] = json!("table_b");
        assert_eq!(snapshot(&studio, cx), (expected, 1));
        studio.read_with(cx, |s, _| {
            let bytes = s.document.editable().unwrap().workflow_bytes();
            let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
                panic!("authored Lookup Table must reopen with both existing siblings");
            };
            assert_eq!(reopened.to_bytes().unwrap(), bytes);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, 0));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_lookup_record_result_search_selects_only_writable_ids_and_reopens(
    cx: &mut TestAppContext,
) {
    exercise_saved_lookup_record_result_search(cx, true);
}

#[gpui::test]
fn saved_lookup_record_result_search_selects_only_writable_ids_in_memory(cx: &mut TestAppContext) {
    exercise_saved_lookup_record_result_search(cx, false);
}

fn exercise_saved_lookup_record_result_search(cx: &mut TestAppContext, disk_roundtrip: bool) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1,"workflow_id":"lookup_result_search","name":"Lookup Result",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"table","name":"Input table","type":"DataTable","scope":"input"},
            {"id":"result_input","name":"Kết quả","type":"Record","scope":"input"},
            {"id":"result_a","name":"Kết quả","type":"Record","scope":"local"},
            {"id":"result_b","name":"Kết quả","type":"Record","scope":"output"},
            {"id":"wrong_kind","name":"Kết quả","type":"DataTable","scope":"local"}
        ],
        "body":[{"id":"lookup","kind":"action","action":"data.lookup","version":1,
            "inputs":{"table":{"kind":"variable","id":"table"},
                      "key":{"kind":"variable","id":"result_input"}},
            "outputs":{"record":"result_a"}
        }]
    });
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("existing inert Lookup with typed declarations");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::Vi;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Saved Lookup Result",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
    });
    cx.run_until_parked();
    select(cx, 0);
    let before = snapshot(&studio, cx);
    assert_eq!(before, (wire, 0));
    let check = |cx: &mut VisualTestContext, selected, scope: Msg| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("one exact saved Lookup Result");
            };
            assert!(form.editing());
            assert_eq!(
                (&row.field.role, row.field.key, &row.field.ty),
                (&FieldRole::Output, "record", &FieldType::Record)
            );
            assert!(row.literal().is_none() && row.new_local.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["result_a", "result_b"]
            );
            assert_ne!(row.choices[0].1, row.choices[1].1);
            assert_eq!(row.selected().unwrap().0.as_str(), selected);
            assert_eq!(row.selected_lookup_scope(), Some(Locale::Vi.label(scope)));
        });
    };
    let search = |cx: &mut VisualTestContext, query: &str| {
        click(cx, "file-edit-2");
        check(cx, "result_a", Msg::BindingLocal);
        assert!(
            cx.debug_bounds("binding-destination-filter").is_some(),
            "saved Lookup Record needs direct search for existing writable destinations"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let filter = binding_form(s).destination_filter.as_ref().unwrap();
            assert!(filter.input.focus_handle(c).is_focused(w));
        });
        cx.simulate_input(query);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("binding-destination-match-result_b")
                .is_some()
        );
        assert!(
            cx.debug_bounds("binding-destination-match-result_input")
                .is_none()
        );
        assert!(
            cx.debug_bounds("binding-destination-match-wrong_kind")
                .is_none()
        );
        check(cx, "result_a", Msg::BindingLocal);
        assert_eq!(snapshot(&studio, cx), before);
    };

    search(cx, "ket qua");
    assert!(
        cx.debug_bounds("binding-destination-match-result_a")
            .is_some()
    );
    click(cx, "binding-destination-match-result_b");
    check(cx, "result_b", Msg::BindingOutput);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    search(cx, "result_b");
    assert!(
        cx.debug_bounds("binding-destination-match-result_a")
            .is_none()
    );
    click(cx, "binding-destination-match-result_b");
    check(cx, "result_b", Msg::BindingOutput);
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["record"] = json!("result_b");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 1));

    if disk_roundtrip {
        // Only the freshly created synthetic workflow is read or written.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lookup-result.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        cx.run_until_parked();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);

        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, 0));
        open(cx, &path);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(Locale::Vi.label(Msg::Discard));
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), (expected, 0));
        assert_eq!(fs::read(path).unwrap(), bytes);
    } else {
        let bytes = serde_json::to_vec(&expected).unwrap();
        let OpenedWorkflow::Editable(workflow) = decode(&bytes).unwrap() else {
            panic!("the saved Lookup wire remains editable");
        };
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, 0));
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved Lookup Result",
                w,
                c,
            );
        });
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), (expected, 0));
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn saved_date_parse_destination_disambiguates_existing_ids_in_memory(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let fixture = json!({
        "schema_version":1,"workflow_id":"date_output_caption","name":"Date Parse",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Source","type":"Text","scope":"input"},
            {"id":"a","name":"Same","type":"Date","scope":"output"},
            {"id":"b","name":"Same","type":"Date","scope":"local"},
            {"id":"imitator","name":"Same · a","type":"Date","scope":"output"},
            {"id":"reserved","name":"Same · a · [a]","type":"Date","scope":"output"},
            {"id":"wrong_scope","name":"Ineligible Date","type":"Date","scope":"input"},
            {"id":"wrong_type","name":"Ineligible Text","type":"Text","scope":"output"}
        ],
        "body":[{"id":"step","kind":"action","action":"date.parse","version":1,"inputs":{
            "text":{"kind":"variable","id":"source"},
            "format":{"kind":"literal","value":{"type":"Text","value":"  opaque  "}},
            "timezone":{"kind":"literal","value":{"type":"Text","value":""}}
        },"outputs":{"date":"a"}}]
    });
    let OpenedWorkflow::Editable(workflow) =
        decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
    else {
        panic!("the original Date Parse fixture must remain editable");
    };
    let install = |cx: &mut VisualTestContext, workflow| {
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Parse",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    install(cx, workflow);
    let before = snapshot(&studio, cx);
    let show = "edit-date-parse-destination";
    let choice = "date-parse-saved-destination";
    let selected = |cx: &mut VisualTestContext, expected: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("only the exact saved Date output");
            };
            assert_eq!(
                (&row.field.role, row.field.key),
                (&FieldRole::Output, "date")
            );
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
            let captions = row
                .choices
                .iter()
                .map(|(id, caption)| (id.as_str(), caption.as_str()))
                .collect::<Vec<_>>();
            assert_eq!(
                captions,
                [
                    ("a", "Same · a · [a] (1)"),
                    ("b", "Same · b"),
                    ("imitator", "Same · a · [imitator]"),
                    ("reserved", "Same · a · [a]")
                ]
            );
        });
    };

    let assert_rendered_caption = |cx: &mut VisualTestContext, caption: &str| {
        cx.update(|window, _| {
            let tree: Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label.contains(caption))
            }));
        });
    };

    assert!(cx.debug_bounds("edit-date-parse-timezone").is_none());
    click(cx, show);
    selected(cx, "a");
    assert_rendered_caption(cx, "Same · a · [a] (1)");
    assert!(
        cx.debug_bounds("date-parse-saved-destination-scope")
            .is_some()
    );
    click(cx, choice);
    selected(cx, "b");
    click(cx, choice);
    selected(cx, "imitator");
    assert_rendered_caption(cx, "Same · a · [imitator]");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, show);
    selected(cx, "a");
    click(cx, choice);
    click(cx, choice);
    selected(cx, "imitator");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["date"] = json!("imitator");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), 1));

    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("the in-memory canonical Date Parse wire must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut restored = before.0;
    restored["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (restored, 0));
    install(cx, reopened);
    assert_eq!(snapshot(&studio, cx), (expected, 0));
    click(cx, show);
    selected(cx, "imitator");
    cx.simulate_keystrokes("escape");
    assert_eq!(
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes()),
        bytes
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_json_search_rejects_a_pointer_release_after_the_same_result_repaints(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
    };
    for (locale, action, opener) in [
        (
            Locale::En,
            "data.parse_json",
            "edit-saved-parse-json-destination",
        ),
        (
            Locale::Vi,
            "data.extract_json",
            "edit-extract-json-destination",
        ),
    ] {
        let mut wire: Value =
            serde_json::from_slice(&saved_parse_output_fixture(true, true)).unwrap();
        wire["variables"] = json!([
            {"id":"source","name":"Same","type":"Text","scope":"input"},
            {"id":"data","name":"Incumbent","type":"JSON","scope":"local"},
            {"id":"other_json","name":"Same","type":"JSON","scope":"output"},
            {"id":"local_json","name":"Same","type":"JSON","scope":"local"},
            {"id":"wrong_type","name":"Same","type":"Record","scope":"output"}
        ]);
        wire["body"][0]["outputs"]["value"] = json!("data");
        if action == "data.extract_json" {
            wire["body"][0]["action"] = json!(action);
            wire["body"][0]["inputs"] = json!({
                "value":{"kind":"literal","value":{"type":"JSON","value":{"i":1}}},
                "path":{"kind":"literal","value":{"type":"Text","value":"  $.opaque  "}}
            });
        }
        install_saved_parse_output(&studio, cx, locale, &serde_json::to_vec(&wire).unwrap());
        select(cx, 0);
        let before = snapshot(&studio, cx);
        click(cx, opener);
        cx.simulate_keystrokes("tab");
        draw(cx);
        let query = cx.update(|w, app| {
            let s = studio.read(app);
            let form = binding_form(s);
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(form.destination_filter_current(s));
            assert!(filter.input.focus_handle(app).is_focused(w));
            filter.input.clone()
        });
        cx.simulate_input("other_json");
        cx.simulate_keystrokes("tab");
        draw(cx);

        let selector = "binding-destination-match-other_json";
        let center = cx
            .debug_bounds(selector)
            .expect("one exact result")
            .center();
        let member = |cx: &mut VisualTestContext, text: &str| {
            assert!(
                cx.debug_bounds(selector)
                    .expect("same exact result is painted")
                    .contains(&center),
                "{action}: the old pointer position still hits the result"
            );
            cx.update(|_, app| {
                let s = studio.read(app);
                let form = binding_form(s);
                let filter = form.destination_filter.as_ref().unwrap();
                let [row] = form.rows.as_slice() else {
                    unreachable!()
                };
                assert!(form.destination_filter_current(s));
                assert!(
                    form.scroll.bounds().contains(&center)
                        && filter.scroll.bounds().contains(&center)
                );
                assert_eq!(filter.input.read(app).value(), text);
                let visible = filter.visible_indices(row, app);
                let [only] = visible.as_slice() else {
                    unreachable!()
                };
                assert_eq!(row.choices[*only].0.as_str(), "other_json");
            });
        };
        let selected = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                binding_form(s).rows[0].selected().unwrap().0.clone()
            })
        };
        member(cx, "other_json");
        cx.simulate_event(gpui::MouseDownEvent {
            button: gpui::MouseButton::Left,
            position: center,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        });
        assert_eq!(selected(cx).as_str(), "data");

        // An edit from the existing text input may settle while the physical
        // result press is still held. Keep both its exact ID and geometry.
        for query_text in ["OTHER_JSON", "other_json"] {
            studio.update_in(cx, |_, w, c| {
                query.update(c, |field, c| {
                    let len = field.value().encode_utf16().count();
                    field.replace_text_in_range(Some(0..len), query_text, w, c);
                });
            });
            draw(cx);
            member(cx, query_text);
        }
        cx.simulate_event(gpui::MouseUpEvent {
            button: gpui::MouseButton::Left,
            position: center,
            modifiers: Default::default(),
            click_count: 1,
        });
        draw(cx);
        assert_eq!(
            selected(cx).as_str(),
            "data",
            "{action}: retired query press cannot stage an otherwise still eligible destination"
        );
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, selector);
        assert_eq!(selected(cx).as_str(), "other_json");
        assert_eq!(snapshot(&studio, cx), before, "fresh selection only stages");
        click(cx, "commit-insert");
        let authored = snapshot(&studio, cx);
        let mut expected = before.0.clone();
        expected["revision"] = authored.0["revision"].clone();
        expected["body"][0]["outputs"]["value"] = json!("other_json");
        assert_eq!(authored, (expected.clone(), before.1 + 1));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("saved directed destination has canonical v1 wire");
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&reopened.to_bytes().unwrap()).unwrap(),
            expected
        );
        cx.simulate_keystrokes("ctrl-z");
        draw(cx);
        let undone = snapshot(&studio, cx);
        let mut original = before.0;
        original["revision"] = undone.0["revision"].clone();
        assert_eq!(undone, (original, before.1));
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn file_write_text_saved_text_masks_passive_content_and_applies_only_active_mode(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    for (locale, reference) in [(Locale::En, false), (Locale::Vi, true)] {
        let authored_text = if reference {
            json!({"kind":"variable","id":"text_input"})
        } else {
            json!({"kind":"literal","value":{"type":"Text","value":"  Nội dung\r\n\t "}})
        };
        let mut wire = json!({
            "schema_version":1, "workflow_id":"file_write_text_operand", "name":"Synthetic",
            "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
            "variables":[
                {"id":"text_input","name":"InertPrivateTextName","type":"Text","scope":"input"},
                {"id":"path_in","name":"Target","type":"FilePath","scope":"input"},
                {"id":"result","name":"Target","type":"FilePath","scope":"output"}
            ],
            "body":[{"id":"write","kind":"action","action":"file.write_text","version":1,
                "inputs":{
                    "path":{"kind":"variable","id":"path_in"},
                    "text":authored_text,
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail_if_exists"}}
                },
                "outputs":{"file":"result"}
            }]
        });
        if !reference {
            wire["body"][0]["inputs"]["encoding"] =
                json!({"kind":"literal","value":{"type":"Text","value":"utf-8"}});
        }
        wire["variables"].as_array_mut().unwrap().extend([
            json!({"id":"text_two","name":"InertPrivateTextName","type":"Text","scope":"input"}),
            json!({"id":"text_local","name":"Shared","type":"Text","scope":"local"}),
        ]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("mount exact already-authored File Write configuration");
        };
        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic File Write Text",
                w,
                app,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        assert!(
            cx.debug_bounds("file-write-saved-edit-text").is_some(),
            "already-authored File Write Text must expose the exact saved Text control"
        );
        assert!(cx.debug_bounds("file-write-saved-text-passive").is_some());
        assert!(cx.debug_bounds("file-write-saved-edit-path").is_some());
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(
                !tree.contains("Nội dung") && !tree.contains("InertPrivateTextName"),
                "passive Properties must not render Text bytes or a Text source reference"
            );
        });

        let stage = |cx: &mut VisualTestContext, mode: TextMode, id: Option<&str>| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one saved Text input");
                };
                assert!(form.editing() && !form.entry.can_insert());
                let [path, text, collision, encoding, _] =
                    lensweft_editor::file_write_text_authoring_fields().unwrap();
                assert!(saved_form_fields(form.entry, FormMode::All).is_none());
                assert!(saved_form_fields(form.entry, FormMode::Insert).is_none());
                for canonical in [path, text, encoding] {
                    let unary = saved_form_fields(form.entry, FormMode::Single(canonical)).unwrap();
                    assert_eq!(unary.len(), 1);
                    assert!(std::ptr::eq(unary[0], canonical));
                }
                assert!(saved_form_fields(form.entry, FormMode::Single(collision)).is_none());
                assert_eq!(
                    (
                        &row.field.role,
                        row.field.key,
                        &row.field.ty,
                        row.field.required
                    ),
                    (&FieldRole::Input, "text", &FieldType::Text, true)
                );
                assert!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .eq(["text_input", "text_two"])
                );
                assert_ne!(row.choices[0].1, row.choices[1].1);
                let modes = row.text_modes.as_ref().unwrap();
                assert!(modes.mode == mode);
                assert!(!modes.allow_unset && row.new_local.is_none());
                assert_eq!(row.selected().map(|(id, _)| id.as_str()), id);
            });
        };
        let mode_selector = "ea-text-mode-0";
        let var_selector = "ea-text-variable-0";
        let edit_selector = "file-write-saved-edit-text";
        let pick_initial = |cx: &mut VisualTestContext| {
            click(cx, edit_selector);
            assert!(cx.debug_bounds("file-write-choose-location").is_none());
            assert!(!cx.did_prompt_for_paths());
            if reference {
                stage(cx, TextMode::Variable, Some("text_input"));
            } else {
                stage(cx, TextMode::Value, None);
            }
        };
        pick_initial(cx);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);

        pick_initial(cx);
        if reference {
            click(cx, mode_selector);
        }
        let set_literal = |cx: &mut VisualTestContext, input: &str| {
            studio.update_in(cx, |s, w, c| {
                let form = binding_form(s);
                w.focus(&form.rows[0].literal().unwrap().focus_handle(c), c);
                form.reveal_focus(w, c);
            });
            cx.simulate_keystrokes("ctrl-a backspace");
            if !input.is_empty() {
                cx.simulate_input(input);
            }
            cx.run_until_parked();
        };
        let edited = "  Mới/Đo\u{301}t\tA\n  ";
        set_literal(cx, edited);
        click(cx, mode_selector);
        for _ in 0..2 {
            let selected = studio.read_with(cx, |s, _| {
                binding_form(s).rows[0]
                    .selected()
                    .map(|(id, _)| id.as_str())
                    == Some("text_two")
            });
            if selected {
                break;
            }
            click(cx, var_selector);
        }
        stage(cx, TextMode::Variable, Some("text_two"));
        click(cx, mode_selector);
        studio.read_with(cx, |s, c| {
            assert_eq!(
                binding_form(s).rows[0].literal().unwrap().read(c).value(),
                edited
            );
        });
        click(cx, mode_selector);
        stage(cx, TextMode::Variable, Some("text_two"));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before, "both draft modes cancelled");

        pick_initial(cx);
        let persisted_input = if reference {
            click(cx, var_selector);
            stage(cx, TextMode::Variable, Some("text_two"));
            json!({"kind":"variable","id":"text_two"})
        } else {
            set_literal(cx, "");
            json!({"kind":"literal","value":{"type":"Text","value":""}})
        };
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["text"] = persisted_input;
        assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));

        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("reopen workflow bytes only");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        cx.simulate_keystrokes("alt-1 ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
    }
}

#[test]
fn saved_csv_table_direct_choice_uses_only_unique_writable_declarations() {
    let identity = ActionIdentity {
        id: "csv.read",
        version: 1,
    };
    let factory = present(identity).unwrap();
    let field = factory
        .field(crate::catalog::action_factory::FieldIdentity {
            action: identity,
            role: &FieldRole::Output,
            key: "table",
        })
        .unwrap()
        .descriptor;
    let make = |key, ty, scope| Variable {
        id: Id::new(key).unwrap(),
        name: "Dữ liệu".into(),
        ty,
        scope,
    };
    let rows = [
        make("owned", Scalar::DataTable, Scope::Local),
        make("published", Scalar::DataTable, Scope::Output),
        make("source", Scalar::DataTable, Scope::Input),
        make("wrong_type", Scalar::Record, Scope::Output),
        make("ambiguous", Scalar::DataTable, Scope::Local),
        make("ambiguous", Scalar::DataTable, Scope::Output),
    ];
    for (candidate, expected) in [
        ("owned", Some(Scope::Local)),
        ("published", Some(Scope::Output)),
        ("source", None),
        ("wrong_type", None),
        ("ambiguous", None),
        ("removed", None),
    ] {
        assert_eq!(
            factory
                .selected_writable_destination(field, &rows, &Id::new(candidate).unwrap())
                .map(|decl| decl.scope),
            expected,
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_read_table_search_stages_only_existing_writable_datatables(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let mut seed = json!({
        "schema_version":1,"workflow_id":"csv_read_output_search","name":"CSV Read",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"path","name":"File","type":"FilePath","scope":"input"},
            {"id":"read_local","name":"Dữ liệu","type":"DataTable","scope":"local"},
            {"id":"read_out","name":"Dữ liệu","type":"DataTable","scope":"output"},
            {"id":"wrong_input","name":"Dữ liệu","type":"DataTable","scope":"input"},
            {"id":"wrong_output","name":"Dữ liệu","type":"Record","scope":"output"}
        ],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"variable","id":"path"},
                      "delimiter":{"kind":"literal","value":{"type":"Text","value":"\t"}}},
            "outputs":{"table":"read_local"}}]
    });
    let mount = |cx: &mut VisualTestContext, locale, wire: &Value| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(wire).unwrap()).unwrap()
        else {
            panic!("inert authored CSV Read remains editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved CSV Read",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    let opener = "file-edit-3";
    let hit = "binding-destination-match-read_out";
    mount(cx, Locale::Vi, &seed);
    let before = snapshot(&studio, cx);
    let selected = |cx: &mut VisualTestContext, expected: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("exact saved CSV Single only");
            };
            assert!(form.editing());
            assert_eq!((form.entry.id, form.entry.version), ("csv.read", 1));
            assert_eq!(
                (&row.field.role, row.field.key, &row.field.ty),
                (&FieldRole::Output, "table", &FieldType::DataTable)
            );
            assert!(row.input.is_none() && row.new_local.is_none() && row.text_modes.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["read_local", "read_out"]
            );
            assert_ne!(row.choices[0].1, row.choices[1].1);
            assert_eq!(row.selected().unwrap().0.as_str(), expected);
        });
    };
    let search = |cx: &mut VisualTestContext| {
        click(cx, opener);
        selected(cx, "read_local");
        assert!(
            cx.debug_bounds("binding-destination-filter").is_some(),
            "saved CSV Read Table has no direct search despite compatible declarations"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, c| {
            let host = studio.read(c);
            let form = binding_form(host);
            assert!(
                form.destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
        });
        cx.simulate_input("DU LIEU");
        cx.run_until_parked();
        assert!(cx.debug_bounds(hit).is_some());
        assert!(
            cx.debug_bounds("binding-destination-match-read_local")
                .is_some()
        );
        assert!(
            cx.debug_bounds("binding-destination-match-wrong_input")
                .is_none()
        );
        assert!(
            cx.debug_bounds("binding-destination-match-wrong_output")
                .is_none()
        );
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("read_out");
        cx.run_until_parked();
        assert!(cx.debug_bounds(hit).is_some());
        assert!(
            cx.debug_bounds("binding-destination-match-read_local")
                .is_none()
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        selected(cx, "read_local");
        assert_eq!(snapshot(&studio, cx), before);
    };
    search(cx);
    click(cx, hit);
    selected(cx, "read_out");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    search(cx);
    studio.update(cx, |s, c| {
        s.document_session = Rc::new(());
        c.notify();
    });
    cx.run_until_parked();
    click(cx, hit);
    selected(cx, "read_local");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert_eq!(
            picker.error,
            Some(picker.filter.locale.label(Msg::FormStale))
        );
    });
    click(cx, "cancel-insert");

    search(cx);
    click(cx, hit);
    selected(cx, "read_out");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["table"] = json!("read_out");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("exact CSV Read opens without touching the operand");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, before.1));

    mount(cx, Locale::En, &expected);
    click(cx, opener);
    selected(cx, "read_out");
    click(cx, "cancel-insert");
    seed["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|decl| decl["id"] != "read_out");
    mount(cx, Locale::En, &seed);
    click(cx, opener);
    assert!(cx.debug_bounds("binding-destination-filter").is_none());
    click(cx, "cancel-insert");
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn saved_date_parse_destination_opener_waits_for_one_physical_release_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let wire = json!({
        "schema_version":1,"workflow_id":"date_parse_held_output","name":"Date Parse",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Source","type":"Text","scope":"input"},
            {"id":"out_a","name":"First date","type":"Date","scope":"output"},
            {"id":"out_b","name":"Other date","type":"Date","scope":"local"},
            {"id":"read_only","name":"Read only","type":"Date","scope":"input"}
        ],
        "body":[{"id":"step","kind":"action","action":"date.parse","version":1,"inputs":{
            "text":{"kind":"variable","id":"source"},
            "format":{"kind":"literal","value":{"type":"Text","value":"  unchanged  "}},
            "timezone":{"kind":"literal","value":{"type":"Text","value":""}}
        },"outputs":{"date":"out_a"}}]
    });
    let install = |cx: &mut VisualTestContext, bytes: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
            panic!("exact saved Date Parse wire opens from memory");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Parse",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    install(cx, &serde_json::to_vec(&wire).unwrap());
    let before = snapshot(&studio, cx);
    assert_eq!(before.1, 0);
    let current_bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let before_bytes = current_bytes(cx);
    let trigger = "edit-date-parse-destination";
    let chooser = "date-parse-saved-destination";
    let focus_opener = |cx: &mut VisualTestContext| {
        let bounds = cx
            .debug_bounds(trigger)
            .expect("exact saved Date destination opener");
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
        studio.update_in(cx, |s, w, app| {
            let focus = s.file_focus[2].clone();
            assert!(focus.is_rendered(w));
            w.focus(&focus, app);
            assert!(focus.is_focused(w));
        });
        cx.run_until_parked();
    };
    let assert_selected = |cx: &mut VisualTestContext, id: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("only the same saved Date output");
            };
            let [_, _, _, expected] = crate::catalog::date_parse_v1_fields().unwrap();
            assert!(std::ptr::eq(row.field, expected));
            assert!(
                saved_date_parse::saved_date_parse_destination_field(form.entry)
                    .is_some_and(|canonical| std::ptr::eq(canonical, row.field))
            );
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["out_a", "out_b"]
            );
            assert_eq!(row.selected().unwrap().0.as_str(), id);
        });
    };
    let key_down = |cx: &mut VisualTestContext, keystroke: &gpui::Keystroke, is_held| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        assert!(
            studio.read_with(cx, |s, _| s.picker.is_none()),
            "press/repeat must not open the saved Date destination"
        );
        assert_eq!(snapshot(&studio, cx), before);
        assert_eq!(current_bytes(cx), before_bytes);
    };

    for key in ["space", "enter"] {
        focus_opener(cx);
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        for held in [false, true, true] {
            key_down(cx, &keystroke, held);
        }
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: keystroke.clone(),
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds(chooser).is_some());
        assert_selected(cx, "out_a");
        click(cx, chooser);
        assert_selected(cx, "out_b");
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, app| assert!(studio.read(app).file_focus[2].is_focused(w)));
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert_eq!(snapshot(&studio, cx), before);
        assert_eq!(current_bytes(cx), before_bytes);
    }

    focus_opener(cx);
    let prior_session = studio.read_with(cx, |s, _| s.document_session.clone());
    let retired = gpui::Keystroke::parse("space").unwrap();
    key_down(cx, &retired, false);
    install(cx, &before_bytes);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&prior_session, &s.document_session));
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "step");
    });
    focus_opener(cx);
    assert_eq!(snapshot(&studio, cx), before);
    assert_eq!(current_bytes(cx), before_bytes);
    cx.simulate_event(gpui::KeyUpEvent { keystroke: retired });
    cx.run_until_parked();
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    assert!(cx.debug_bounds(chooser).is_none());
    assert_eq!(snapshot(&studio, cx), before);
    assert_eq!(current_bytes(cx), before_bytes);
    assert!(cx.debug_bounds("edit-date-parse-timezone").is_none());

    // Mouse and the existing exact persisted transaction are unchanged.
    click(cx, trigger);
    click(cx, chooser);
    click(cx, "commit-insert");
    let mut updated = before.0.clone();
    updated["revision"] = json!(8);
    updated["body"][0]["outputs"]["date"] = json!("out_b");
    assert_eq!(snapshot(&studio, cx), (updated, 1));
    let authored_bytes = current_bytes(cx);
    let OpenedWorkflow::Editable(reopened) = decode(&authored_bytes).unwrap() else {
        panic!("one exact Date output change has canonical persisted wire");
    };
    assert_eq!(reopened.to_bytes().unwrap(), authored_bytes);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut restored = before.0;
    restored["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (restored, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_split_parts_capacity_reports_the_real_limit_and_retains_retry_focus_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    const LONG: &str = "split_parts_destination_that_exceeds_the_remaining_wire_budget";
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    for locale in [Locale::En, Locale::Vi] {
        let mut wire = json!({
            "schema_version":1,"workflow_id":"split_parts_retry","name":"Synthetic","revision":7,
            "resources":[],"subflows":[],
            "layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
            "variables":[
                {"id":"out_a","name":"Same","type":"List","scope":"local"},
                {"id":LONG,"name":"Same","type":"List","scope":"output"},
                {"id":"out_b","name":"Same","type":"List","scope":"output"},
                {"id":"delimiter","name":"Same","type":"Text","scope":"input"},
                {"id":"other","name":"Same","type":"Record","scope":"local"}
            ],
            "body":[{"id":"split","kind":"action","action":"text.split","version":1,
                "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":"  Opaque e\u{301}/0007  "}},
                    "delimiter":{"kind":"variable","id":"delimiter"}
                },
                "outputs":{"parts":"out_a"}}]
        });
        let overhead = serde_json::to_vec(&wire).unwrap().len();
        let compact_len = MAX_WORKFLOW_BYTES - (LONG.len() - "out_a".len()) + 1;
        wire["layout"]["groups"][0]["name"] = json!("p".repeat(compact_len - overhead));
        let mut projected = wire.clone();
        projected["revision"] = json!(8);
        projected["body"][0]["outputs"]["parts"] = json!(LONG);
        assert_eq!(
            serde_json::to_vec(&projected).unwrap().len(),
            MAX_WORKFLOW_BYTES + 1
        );
        drop(projected);

        let install = |cx: &mut VisualTestContext, bytes: &[u8]| {
            let OpenedWorkflow::Editable(value) = decode(bytes).unwrap() else {
                panic!("canonical saved Split and its declared List destination");
            };
            studio.update_in(cx, |s, w, c| {
                let mut draft = Draft::new(value);
                draft.selected = Some(Id::new("split").unwrap());
                s.locale = locale;
                s.replace_document(Document::Editable(Box::new(draft)), "Synthetic Split", w, c);
            });
            cx.run_until_parked();
        };
        let bytes = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
        };
        let selected = |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                assert!(form.editing());
                assert_eq!((form.entry.id, form.entry.version), ("text.split", 1));
                let [row] = form.rows.as_slice() else {
                    panic!("one exact saved Split destination");
                };
                assert_eq!(directed(&[row.field]), [(&FieldRole::Output, "parts")]);
                assert_eq!(row.field.ty, FieldType::List);
                assert!(row.field.required && row.literal().is_none() && row.new_local.is_none());
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["out_a", LONG, "out_b"]
                );
                assert_eq!(row.selected().unwrap().0.as_str(), expected);
            });
        };
        let select_long = |cx: &mut VisualTestContext| {
            click(cx, "file-edit-2");
            selected(cx, "out_a");
            studio.update_in(cx, |s, w, c| {
                let form = binding_form(s);
                let focus = &form.rows[0].focus;
                assert!(focus.is_rendered(w));
                w.focus(focus, c);
                form.reveal_focus(w, c);
            });
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
            selected(cx, LONG);
        };
        install(cx, &serde_json::to_vec(&wire).unwrap());
        select(cx, 0);
        let before = snapshot(&studio, cx);
        let original = bytes(cx);
        let history = studio.read_with(cx, |s, _| {
            s.document.editable().unwrap().editor().history_state()
        });
        select_long(cx);
        assert_eq!(snapshot(&studio, cx), before);
        assert_eq!(bytes(cx), original);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        assert_eq!(bytes(cx), original);
        cx.update(|w, app| {
            let s = studio.read(app);
            let expected = match locale {
                Locale::En => "This edit would exceed the workflow size limit. Remove some content and try again.",
                Locale::Vi => "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
            };
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(expected),
                "saved Split Parts must report capacity, not stale selection"
            );
            assert_csv_saved_capacity_alert(w, expected);
            assert_eq!(
                s.document.editable().unwrap().editor().history_state(),
                history
            );
            let row = &binding_form(s).rows[0];
            assert!(row.focus.is_rendered(w) && row.focus.is_focused(w));
        });
        selected(cx, LONG);
        // The refusal leaves the selected List ID staged and the same chooser actionable.
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        selected(cx, "out_b");
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["parts"] = json!("out_b");
        assert_eq!(snapshot(&studio, cx), (expected.clone(), 1));
        let saved = bytes(cx);
        let OpenedWorkflow::Editable(reopened) = decode(&saved).unwrap() else {
            panic!("the smaller exact List binding has canonical workflow bytes");
        };
        assert_eq!(reopened.to_bytes().unwrap(), saved);
        assert_eq!(serde_json::from_slice::<Value>(&saved).unwrap(), expected);
        cx.simulate_keystrokes("alt-1 ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone.clone(), 0));

        select(cx, 0);
        select_long(cx);
        undone["revision"] = json!(10);
        install(cx, &serde_json::to_vec(&undone).unwrap());
        let replacement = bytes(cx);
        click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::FormStale))
            );
        });
        assert_eq!(snapshot(&studio, cx), (undone, 0));
        assert_eq!(bytes(cx), replacement);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[gpui::test]
fn saved_checksum_output_capacity_retains_live_typed_retry(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    const LONG_ID: &str = "checksum_result_for_over_budget_existing_writable_file_configuration";
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.run_until_parked();

    for locale in [Locale::En, Locale::Vi] {
        let mut seed = json!({
            "schema_version":1,"workflow_id":"checksum_result_capacity","name":"Synthetic","revision":7,
            "resources":[],"subflows":[],"layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
            "variables":[
                {"id":"out_a","name":"Same","type":"Text","scope":"local"},
                {"id":LONG_ID,"name":"Same","type":"Text","scope":"local"},
                {"id":"out_b","name":"Same","type":"Text","scope":"output"},
                {"id":"decoy","name":"Same","type":"Text","scope":"input"},
                {"id":"path_a","name":"Source","type":"FilePath","scope":"input"}
            ],
            "body":[{"id":"checksum","kind":"action","action":"file.checksum","version":1,
                "inputs":{"path":{"kind":"variable","id":"path_a"}},"outputs":{"sha256":"out_a"}}]
        });
        let overhead = serde_json::to_vec(&seed).unwrap().len();
        seed["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - overhead - 2));
        let mut candidate = seed.clone();
        candidate["revision"] = json!(8);
        candidate["body"][0]["outputs"]["sha256"] = json!(LONG_ID);
        assert!(serde_json::to_vec(&candidate).unwrap().len() > MAX_WORKFLOW_BYTES);
        drop(candidate);

        let OpenedWorkflow::Editable(mut draft) =
            decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("exact original synthetic authored workflow must be editable")
        };
        let before_wire = draft.to_bytes().unwrap();
        assert_eq!(before_wire.len(), MAX_WORKFLOW_BYTES - 1);
        let history = draft.editor().history_state();
        assert_eq!(
            draft.dispatch_with_diagnostic(lensweft_editor::Command::SetBinding {
                workflow: Id::new("checksum_result_capacity").unwrap(),
                revision: 7,
                node_id: Id::new("checksum").unwrap(),
                binding: Binding::Field {
                    action: "file.checksum".into(),
                    version: 1,
                    change: Change::Output {
                        key: "sha256".into(),
                        value: Some(Id::new(LONG_ID).unwrap()),
                    },
                },
            }),
            Err(DraftEditError::WireTooLarge),
            "same existing typed saved output is refused only by the persistence limit"
        );
        assert!(draft.to_bytes().unwrap() == before_wire);
        assert_eq!(draft.editor().history_state(), history);
        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(draft))),
                "Synthetic Checksum",
                w,
                app,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        click(cx, "file-edit-1");
        cx.update(|w, app| {
            let s = studio.read(app);
            let [row] = binding_form(s).rows.as_slice() else {
                panic!("one exact directed saved result")
            };
            assert_eq!(
                (&row.field.role, row.field.key, &row.field.ty),
                (&FieldRole::Output, "sha256", &FieldType::Text)
            );
            assert!(row.literal().is_none() && row.new_local.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["out_a", LONG_ID, "out_b"]
            );
            assert_ne!(row.choices[0].1, row.choices[2].1);
            assert_eq!(row.selected().unwrap().0.as_str(), "out_a");
            let focus = row.focus.clone();
            assert!(focus.is_rendered(w));
            w.focus(&focus, app);
        });
        assert!(cx.debug_bounds("file-checksum-browse-file").is_none());
        assert!(!cx.did_prompt_for_paths());
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert_eq!(
                binding_form(s).rows[0].selected().unwrap().0.as_str(),
                LONG_ID
            );
        });
        assert!(snapshot(&studio, cx) == before);
        click(cx, "commit-insert");
        assert!(snapshot(&studio, cx) == before);
        cx.update(|w,app| {
            let s=studio.read(app);
            let expected=match locale {
                Locale::En => "This edit would exceed the workflow size limit. Remove some content and try again.",
                Locale::Vi => "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
            };
            assert_eq!(
                s.picker.as_ref().unwrap().error, Some(expected),
                "the valid Checksum destination over budget reports capacity, not stale selection"
            );
            assert_csv_saved_capacity_alert(w,expected);
            assert_eq!(s.document.editable().unwrap().editor().history_state(),history);
            let row=&binding_form(s).rows[0];
            assert!(row.focus.is_focused(w));
            assert_eq!(row.selected().unwrap().0.as_str(),LONG_ID);
        });
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert_eq!(
                binding_form(s).rows[0].selected().unwrap().0.as_str(),
                "out_b"
            );
        });
        assert!(snapshot(&studio, cx) == before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["outputs"]["sha256"] = json!("out_b");
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));

        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("reopen authored workflow only, do not open the path or run checksum");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        cx.simulate_keystrokes("alt-1 ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
    }
}

fn saved_file_write_text_fixture(reference: bool, alternative: bool) -> Value {
    let mut vars = vec![
        json!({"id":"source","name":"Shared","type":"FilePath","scope":"input"}),
        json!({"id":"text_input","name":"Shared","type":"Text","scope":"input"}),
        json!({"id":"local_file","name":"Shared","type":"FilePath","scope":"local"}),
        json!({"id":"other_type","name":"Shared","type":"Text","scope":"output"}),
    ];
    if alternative {
        vars.push(json!({
            "id":"workflow_file_destination","name":"Shared","type":"FilePath","scope":"output"
        }));
    }
    let literal =
        |ty: &str, value: &str| json!({"kind":"literal","value":{"type":ty,"value":value}});
    let reference_to = |id: &str| json!({"kind":"variable","id":id});
    let mut inputs = json!({
        "path": if reference { reference_to("source") } else { literal("FilePath", "  opaque/Đo\u{301}t\tA\n  ") },
        "text": if reference { reference_to("text_input") } else { literal("Text", "  Nội dung\r\n\t ") },
        "collision": literal("Text", "fail_if_exists"),
    });
    if !reference {
        inputs["encoding"] = literal("Text", "utf-8");
    }
    json!({
        "schema_version":1,"workflow_id":"saved_write","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":vars,
        "body":[{"id":"write","kind":"action","action":"file.write_text","version":1,
            "inputs":inputs,"outputs":{"file":"local_file"}}]
    })
}

fn mount_saved_file_write_text(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    seed: &Value,
    locale: Locale,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(seed).unwrap()).unwrap()
    else {
        panic!("expected editable inert File Write Text");
    };
    assert!(!crate::studio::portable_draft::eligible(
        workflow.editor().document()
    ));
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Synthetic",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
}

fn file_write_saved_row(s: &Studio, expected: &str) -> FocusHandle {
    let form = binding_form(s);
    assert!(form.editing() && !form.entry.can_insert());
    let [path, text, collision, encoding, output] =
        lensweft_editor::file_write_text_authoring_fields().unwrap();
    assert!(saved_form_fields(form.entry, FormMode::Insert).is_none());
    assert!(saved_form_fields(form.entry, FormMode::All).is_none());
    for shown in [path, text, encoding, output] {
        let one = saved_form_fields(form.entry, FormMode::Single(shown)).unwrap();
        assert_eq!(one.len(), 1);
        assert!(std::ptr::eq(one[0], shown));
    }
    assert!(saved_form_fields(form.entry, FormMode::Single(collision)).is_none());
    let [row] = form.rows.as_slice() else {
        panic!("only the already-declared FilePath output may be edited");
    };
    assert_eq!(
        (&row.field.role, row.field.key, &row.field.ty),
        (&FieldRole::Output, "file", &FieldType::FilePath)
    );
    assert!(
        row.choices
            .iter()
            .map(|(id, _)| id.as_str())
            .eq(["local_file", "workflow_file_destination"])
    );
    assert_ne!(row.choices[0].1, row.choices[1].1);
    assert_eq!(row.selected().unwrap().0.as_str(), expected);
    assert!(row.new_local.is_none() && row.literal().is_none() && row.variable_focus().is_none());
    row.focus.clone()
}

#[gpui::test]
fn file_write_text_saved_output_rebinds_existing_destination_only(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    for (locale, reference) in [(Locale::En, false), (Locale::Vi, true)] {
        mount_saved_file_write_text(
            &studio,
            cx,
            &saved_file_write_text_fixture(reference, true),
            locale,
        );
        assert!(cx.debug_bounds("file-edit-0").is_none());
        assert!(cx.debug_bounds("file-write-saved-edit-path").is_some());
        assert!(
            cx.debug_bounds("file-write-saved-edit-destination")
                .is_some(),
            "File Write Text must expose the exact saved destination for two writable declarations"
        );
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        let before = snapshot(&studio, cx);

        click(cx, "file-write-saved-edit-destination");
        assert!(cx.debug_bounds("file-write-choose-location").is_none());
        assert!(!cx.did_prompt_for_paths());
        studio.read_with(cx, |s, _| file_write_saved_row(s, "local_file"));
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before, "incumbent Apply is no-op");

        click(cx, "file-write-saved-edit-destination");
        let retired = studio.read_with(cx, |s, _| file_write_saved_row(s, "local_file"));
        click(cx, "file-write-saved-destination-choice");
        studio.read_with(cx, |s, _| {
            file_write_saved_row(s, "workflow_file_destination")
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "Cancel discards the selection"
        );

        click(cx, "file-write-saved-edit-destination");
        let live = studio.read_with(cx, |s, _| file_write_saved_row(s, "local_file"));
        assert!(live != retired);
        studio.update_in(cx, |s, w, c| s.cycle_binding_choice(0, &retired, w, c));
        studio.read_with(cx, |s, _| file_write_saved_row(s, "local_file"));
        assert!(
            cx.debug_bounds("file-write-saved-destination-scope")
                .is_some()
        );
        studio.update_in(cx, |_, w, c| w.focus(&live, c));
        let space = gpui::Keystroke::parse("space").unwrap();
        for is_held in [false, true, true] {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: space.clone(),
                is_held,
                prefer_character_input: false,
            });
        }
        studio.read_with(cx, |s, _| file_write_saved_row(s, "local_file"));
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            file_write_saved_row(s, "workflow_file_destination")
        });
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, "commit-insert");
        let mut authored = before.0.clone();
        authored["revision"] = json!(8);
        authored["body"][0]["outputs"]["file"] = json!("workflow_file_destination");
        assert_eq!(snapshot(&studio, cx), (authored.clone(), before.1 + 1));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("saved workflow bytes reopen without an operand operation");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        cx.simulate_keystrokes("alt-1 ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
    }
}

#[gpui::test]
fn file_write_text_saved_output_shows_singleton_and_refuses_overflow_without_mutation(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    for locale in [Locale::En, Locale::Vi] {
        mount_saved_file_write_text(
            &studio,
            cx,
            &saved_file_write_text_fixture(true, false),
            locale,
        );
        let before = snapshot(&studio, cx);
        assert!(
            cx.debug_bounds("file-write-saved-edit-destination")
                .is_none()
        );
        click(cx, "file-write-saved-result-passive");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert_eq!(snapshot(&studio, cx), before);

        let raw = saved_file_write_text_fixture(true, true);
        let OpenedWorkflow::Editable(canonical) =
            decode(&serde_json::to_vec(&raw).unwrap()).unwrap()
        else {
            panic!("expected an editable base for the cap fixture");
        };
        let mut seed: Value = serde_json::from_slice(&canonical.to_bytes().unwrap()).unwrap();
        seed["layout"]["groups"] = json!([{"id":"pad","name":"","members":[]}]);
        let width = serde_json::to_vec(&seed).unwrap().len();
        seed["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - width - 2));
        let OpenedWorkflow::Editable(mut incumbent) =
            decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("expected editable incumbent at the actual byte limit");
        };
        let before_wire = incumbent.to_bytes().unwrap();
        assert_eq!(before_wire.len(), MAX_WORKFLOW_BYTES - 1);
        let history = incumbent.editor().history_state();
        assert_eq!(
            incumbent.dispatch_with_diagnostic(lensweft_editor::Command::SetBinding {
                workflow: Id::new("saved_write").unwrap(),
                revision: 7,
                node_id: Id::new("write").unwrap(),
                binding: Binding::Field {
                    action: "file.write_text".into(),
                    version: 1,
                    change: Change::Output {
                        key: "file".into(),
                        value: Some(Id::new("workflow_file_destination").unwrap()),
                    },
                },
            }),
            Err(DraftEditError::WireTooLarge),
        );
        assert_eq!(incumbent.to_bytes().unwrap(), before_wire);
        assert_eq!(incumbent.editor().history_state(), history);
        let mut larger = seed.clone();
        larger["revision"] = json!(8);
        larger["body"][0]["outputs"]["file"] = json!("workflow_file_destination");
        assert!(serde_json::to_vec(&larger).unwrap().len() > MAX_WORKFLOW_BYTES);
        mount_saved_file_write_text(&studio, cx, &seed, locale);
        let before = snapshot(&studio, cx);

        click(cx, "file-write-saved-edit-destination");
        click(cx, "file-write-saved-destination-choice");
        studio.read_with(cx, |s, _| {
            file_write_saved_row(s, "workflow_file_destination")
        });
        click(cx, "commit-insert");
        cx.update(|window, app| {
            let s = studio.read(app);
            let expected = locale.label(Msg::Source(
                "This edit would exceed the workflow size limit. Remove some content and try again.",
                "Thao tác này sẽ vượt giới hạn dung lượng quy trình. Hãy bớt nội dung rồi thử lại.",
            ));
            assert_eq!(s.picker.as_ref().unwrap().error, Some(expected));
            assert_csv_saved_capacity_alert(window, expected);
            let row_focus = file_write_saved_row(s, "workflow_file_destination");
            assert!(row_focus.is_focused(window));
        });
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, "file-write-saved-destination-choice");
        studio.read_with(cx, |s, _| file_write_saved_row(s, "local_file"));
        click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert_eq!(snapshot(&studio, cx), before);
    }
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn date_parse_saved_input_release(cx: &mut TestAppContext, source: bool) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let (field_key, selector, slot) = if source {
        ("text", "edit-date-parse-source", 0)
    } else {
        ("format", "edit-date-parse-format", 1)
    };
    let wire = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"date_parse_held_input","name":"Date Parse",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"text_a","name":"Same","type":"Text","scope":"input"},
            {"id":"text_b","name":"Same","type":"Text","scope":"input"},
            {"id":"local_text","name":"Same","type":"Text","scope":"local"},
            {"id":"output_text","name":"Same","type":"Text","scope":"output"},
            {"id":"input_date","name":"Same","type":"Date","scope":"input"},
            {"id":"date_a","name":"Primary date","type":"Date","scope":"output"},
            {"id":"date_b","name":"Alternate date","type":"Date","scope":"local"}
        ],
        "body":[{"id":"step","kind":"action","action":"date.parse","version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"  source 0007  "}},
                "format":{"kind":"literal","value":{"type":"Text","value":"  exact format  "}},
                "timezone":{"kind":"literal","value":{"type":"Text","value":""}}
            },"outputs":{"date":"date_a"}}]
    }))
    .unwrap();
    let install = |cx: &mut VisualTestContext, bytes: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
            panic!("exact saved Date Parse draft opens from memory");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = if source { Locale::En } else { Locale::Vi };
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Parse",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    let bytes = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    install(cx, &wire);
    let before = snapshot(&studio, cx);
    let before_bytes = bytes(cx);
    assert_eq!(before.1, 0);
    let focus = |cx: &mut VisualTestContext| {
        let bounds = cx
            .debug_bounds(selector)
            .expect("directed saved input trigger");
        assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
        studio.update_in(cx, |s, w, app| {
            let handle = s.file_focus[slot].clone();
            assert!(handle.is_rendered(w));
            w.focus(&handle, app);
            assert!(handle.is_focused(w));
        });
        cx.run_until_parked();
    };
    let assert_focused = |cx: &mut VisualTestContext| {
        cx.update(|w, app| {
            let handle = &studio.read(app).file_focus[slot];
            assert!(handle.is_rendered(w) && handle.is_focused(w));
        });
    };
    let assert_preserved = |cx: &mut VisualTestContext| {
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert_eq!(snapshot(&studio, cx), before);
        assert_eq!(bytes(cx), before_bytes);
    };
    let key_down = |cx: &mut VisualTestContext, key: &gpui::Keystroke, held| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: key.clone(),
            is_held: held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        assert!(
            studio.read_with(cx, |s, _| s.picker.is_none()),
            "press/repeat opened saved Date Parse Input {field_key} before release"
        );
        assert_preserved(cx);
    };
    let key_up = |cx: &mut VisualTestContext, key: &gpui::Keystroke| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: key.clone(),
        });
        cx.run_until_parked();
    };
    let assert_form = |cx: &mut VisualTestContext, variable: Option<&str>| {
        studio.read_with(cx, |s, app| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("only the directed saved Date Parse Input is editable");
            };
            let [canonical_source, canonical_format, _, _] =
                crate::catalog::date_parse_v1_fields().unwrap();
            assert!(std::ptr::eq(
                row.field,
                if source {
                    canonical_source
                } else {
                    canonical_format
                }
            ));
            assert_eq!(row.field.key, field_key);
            assert_eq!(&row.field.role, &FieldRole::Input);
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["text_a", "text_b"]
            );
            assert!(row.new_local.is_none());
            assert_eq!(row.selected().map(|(id, _)| id.as_str()), variable);
            if let Some(literal) = row.literal().filter(|_| variable.is_none()) {
                // Exact opaque incumbent, not an interpretation of the date/format.
                assert_eq!(
                    literal.read(app).value(),
                    if source {
                        "  source 0007  "
                    } else {
                        "  exact format  "
                    }
                );
            }
        });
    };
    let stage_second = |cx: &mut VisualTestContext| {
        click(cx, "ea-text-mode-0");
        assert_form(cx, None);
        for _ in 0..2 {
            click(cx, "ea-text-variable-0");
        }
        assert_form(cx, Some("text_b"));
        assert_eq!(snapshot(&studio, cx), before);
    };

    for key in ["space", "enter"] {
        focus(cx);
        let key = gpui::Keystroke::parse(key).unwrap();
        for held in [false, true, true] {
            key_down(cx, &key, held);
        }
        key_up(cx, &key);
        assert!(cx.debug_bounds("ea-text-mode-0").is_some());
        assert_form(cx, None);
        stage_second(cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_focused(cx);
        key_up(cx, &key);
        assert_preserved(cx);
    }

    focus(cx);
    let retired = gpui::Keystroke::parse("space").unwrap();
    let old_session = studio.read_with(cx, |s, _| s.document_session.clone());
    key_down(cx, &retired, false);
    install(cx, &before_bytes);
    studio.read_with(cx, |s, _| {
        assert!(!Rc::ptr_eq(&old_session, &s.document_session));
        assert_eq!(
            s.document
                .editable()
                .unwrap()
                .selected
                .as_ref()
                .unwrap()
                .as_str(),
            "step"
        );
    });
    focus(cx);
    key_up(cx, &retired);
    assert_preserved(cx);

    // Ordinary mouse staging is unchanged. Apply changes only the selected input.
    click(cx, selector);
    stage_second(cx);
    click(cx, "commit-insert");
    let mut authored = before.0.clone();
    authored["revision"] = json!(8);
    authored["body"][0]["inputs"][field_key] = json!({"kind":"variable","id":"text_b"});
    assert_eq!(snapshot(&studio, cx), (authored.clone(), 1));
    assert_focused(cx);
    let committed = bytes(cx);
    let OpenedWorkflow::Editable(reopened) = decode(&committed).unwrap() else {
        panic!("saved Date Parse Input authoring retains exact v1 bytes");
    };
    assert_eq!(reopened.to_bytes().unwrap(), committed);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0.clone();
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, 0));

    install(cx, &committed);
    assert_eq!(snapshot(&studio, cx), (authored, 0));
    click(cx, selector);
    assert_form(cx, Some("text_b"));
    click(cx, "commit-insert");
    assert_eq!(bytes(cx), committed);
    assert_eq!(snapshot(&studio, cx).1, 0);
    assert_focused(cx);
    assert!(cx.debug_bounds("edit-date-parse-destination").is_some());
    assert!(cx.debug_bounds("edit-date-parse-timezone").is_none());
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn saved_date_parse_source_opener_waits_for_one_physical_release_in_memory(
    cx: &mut TestAppContext,
) {
    date_parse_saved_input_release(cx, true);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn saved_date_parse_format_opener_waits_for_one_physical_release_in_memory(
    cx: &mut TestAppContext,
) {
    date_parse_saved_input_release(cx, false);
}

#[gpui::test]
fn saved_file_exists_boolean_output_reports_capacity_and_retries_without_reopening(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    const LONG: &str = "boolean_result_for_an_existing_destination_near_workflow_capacity";
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    for (locale, path) in [
        (Locale::En, json!({"kind":"variable","id":"path_in"})),
        (
            Locale::Vi,
            json!({"kind":"literal","value":{"type":"FilePath","value":"  opaque/Đo\u{301}t\tA\n  "}}),
        ),
    ] {
        let raw = json!({
            "schema_version":1,"workflow_id":"file_exists_capacity","name":"Synthetic",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"out_a","name":"Same","type":"Boolean","scope":"local"},
                {"id":LONG,"name":"Same","type":"Boolean","scope":"output"},
                {"id":"out_b","name":"Same","type":"Boolean","scope":"output"},
                {"id":"input_decoy","name":"Same","type":"Boolean","scope":"input"},
                {"id":"text_decoy","name":"Same","type":"Text","scope":"local"},
                {"id":"path_in","name":"Same","type":"FilePath","scope":"input"}
            ],
            "body":[{"id":"check","kind":"action","action":"file.exists","version":1,
                "inputs":{"path":path},"outputs":{"exists":"out_a"}}]
        });
        let OpenedWorkflow::Editable(canonical) =
            decode(&serde_json::to_vec(&raw).unwrap()).unwrap()
        else {
            panic!("expected editable canonical File Exists fixture");
        };
        let mut seed: Value = serde_json::from_slice(&canonical.to_bytes().unwrap()).unwrap();
        seed["layout"]["groups"] = json!([{"id":"pad","name":"","members":[]}]);
        let size = serde_json::to_vec(&seed).unwrap().len();
        seed["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - size - 2));
        let OpenedWorkflow::Editable(mut draft) =
            decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("expected editable incumbent near the exact limit");
        };
        let original = draft.to_bytes().unwrap();
        assert_eq!(original.len(), MAX_WORKFLOW_BYTES - 1);
        let history = draft.editor().history_state();
        let attempt = |id: &str| lensweft_editor::Command::SetBinding {
            workflow: Id::new("file_exists_capacity").unwrap(),
            revision: 7,
            node_id: Id::new("check").unwrap(),
            binding: Binding::Field {
                action: "file.exists".into(),
                version: 1,
                change: Change::Output {
                    key: "exists".into(),
                    value: Some(Id::new(id).unwrap()),
                },
            },
        };
        for decoy in ["input_decoy", "text_decoy"] {
            assert!(matches!(
                draft.dispatch_with_diagnostic(attempt(decoy)),
                Err(DraftEditError::Edit(_))
            ));
        }
        assert_eq!(
            draft.dispatch_with_diagnostic(attempt(LONG)),
            Err(DraftEditError::WireTooLarge)
        );
        assert!(draft.to_bytes().unwrap() == original);
        assert_eq!(draft.editor().history_state(), history);

        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(draft))),
                "Synthetic File Exists",
                w,
                app,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        click(cx, "file-edit-1");
        let selected = |cx: &mut VisualTestContext, id: &str| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one directed result row")
                };
                assert_eq!(
                    (
                        &row.field.role,
                        row.field.key,
                        &row.field.ty,
                        row.field.required
                    ),
                    (&FieldRole::Output, "exists", &FieldType::Boolean, true)
                );
                assert!(row.new_local.is_none() && row.literal().is_none());
                assert!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .eq(["out_a", LONG, "out_b"])
                );
                assert_ne!(row.choices[1].1, row.choices[2].1);
                assert_eq!(row.selected().unwrap().0.as_str(), id);
                row.focus.clone()
            })
        };
        let live = selected(cx, "out_a");
        cx.update(|w, app| {
            assert!(live.is_rendered(w));
            w.focus(&live, app);
        });
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        assert!(selected(cx, LONG) == live);
        assert_eq!(snapshot(&studio, cx), before);

        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        let expected = match locale {
            Locale::En => {
                "This edit would exceed the workflow size limit. Remove some content and try again."
            }
            Locale::Vi => {
                "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại."
            }
        };
        cx.update(|w, app| {
            let s = studio.read(app);
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(expected),
                "same live File Exists output refused for capacity, not a retired form"
            );
            assert_csv_saved_capacity_alert(w, expected);
            assert!(live.is_focused(w));
            assert_eq!(
                s.document.editable().unwrap().editor().history_state(),
                history
            );
        });
        assert!(selected(cx, LONG) == live);
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        assert!(selected(cx, "out_b") == live);
        click(cx, "commit-insert");

        let mut authored = before.0.clone();
        authored["revision"] = json!(8);
        authored["body"][0]["outputs"]["exists"] = json!("out_b");
        assert_eq!(snapshot(&studio, cx), (authored, before.1 + 1));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("only inert workflow bytes are reopened");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        cx.simulate_keystrokes("alt-1 ctrl-z");
        cx.run_until_parked();
        let mut restored = before.0;
        restored["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (restored, before.1));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_read_encoding_search_keeps_the_existing_optional_field_lifecycle(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let mut seed = json!({
        "schema_version":1,"workflow_id":"csv_read_encoding_search","name":"CSV Read",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"csv_path","name":"File","type":"FilePath","scope":"input"},
            {"id":"encoding_a","name":"Mã hóa","type":"Text","scope":"input"},
            {"id":"encoding_b","name":"Mã hóa","type":"Text","scope":"input"},
            {"id":"wrong_scope","name":"Mã hóa","type":"Text","scope":"local"},
            {"id":"wrong_output","name":"Mã hóa","type":"Text","scope":"output"},
            {"id":"wrong_type","name":"Mã hóa","type":"Record","scope":"input"},
            {"id":"table","name":"Rows","type":"DataTable","scope":"local"}
        ],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"variable","id":"csv_path"},
                      "delimiter":{"kind":"literal","value":{"type":"Text","value":"\t"}},
                      "encoding":{"kind":"variable","id":"encoding_a"}},
            "outputs":{"table":"table"}}]
    });
    let mount = |cx: &mut VisualTestContext, locale, wire: &Value| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(wire).unwrap()).unwrap()
        else {
            panic!("inert authored CSV Read remains editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved CSV Read",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    mount(cx, Locale::Vi, &seed);
    let before = snapshot(&studio, cx);
    let opener = "file-edit-2";
    let alternate = "binding-source-match-encoding_b";
    let selection = |cx: &mut VisualTestContext, expected: Option<&str>| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("one canonical saved Encoding field");
            };
            assert!(form.editing());
            assert_eq!((form.entry.id, form.entry.version), ("csv.read", 1));
            assert_eq!(
                (
                    &row.field.role,
                    row.field.key,
                    &row.field.ty,
                    row.field.required
                ),
                (&FieldRole::Input, "encoding", &FieldType::Text, false)
            );
            assert!(row.new_local.is_none() && row.text_modes.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["encoding_a", "encoding_b"]
            );
            assert_ne!(row.choices[0].1, row.choices[1].1);
            assert_eq!(row.selected().map(|(id, _)| id.as_str()), expected);
        });
    };
    let search = |cx: &mut VisualTestContext| {
        click(cx, opener);
        selection(cx, Some("encoding_a"));
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "existing optional CSV Encoding reference has no direct search"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                binding_form(s)
                    .destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
        });
        cx.simulate_input("MA HOA");
        cx.run_until_parked();
        assert!(cx.debug_bounds(alternate).is_some());
        assert!(cx.debug_bounds("binding-source-match-encoding_a").is_some());
        assert!(
            cx.debug_bounds("binding-source-match-wrong_scope")
                .is_none()
        );
        assert!(
            cx.debug_bounds("binding-source-match-wrong_output")
                .is_none()
        );
        assert!(cx.debug_bounds("binding-source-match-wrong_type").is_none());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("encoding_b");
        cx.run_until_parked();
        assert!(cx.debug_bounds(alternate).is_some());
        assert!(cx.debug_bounds("binding-source-match-encoding_a").is_none());
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        selection(cx, Some("encoding_a"));
        assert_eq!(snapshot(&studio, cx), before);
    };
    search(cx);
    click(cx, alternate);
    selection(cx, Some("encoding_b"));
    assert_eq!(snapshot(&studio, cx), before);
    // Even with a nonempty search, the old selector still reaches literal/empty.
    focus_csv_write_row(&studio, cx, 0);
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    selection(cx, None);
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    assert!(studio.read_with(cx, |s, _| binding_form(s).rows[0].literal().is_some()));
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    search(cx);
    studio.update(cx, |s, c| {
        s.document_session = Rc::new(());
        c.notify();
    });
    cx.run_until_parked();
    click(cx, alternate);
    selection(cx, Some("encoding_a"));
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), before);
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert_eq!(
            picker.error,
            Some(picker.filter.locale.label(Msg::FormStale))
        );
    });
    click(cx, "cancel-insert");

    search(cx);
    click(cx, alternate);
    selection(cx, Some("encoding_b"));
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["encoding"] = json!({"kind":"variable","id":"encoding_b"});
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("saved v1 CSV Read reopens without touching the operand");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, before.1));

    mount(cx, Locale::En, &expected);
    click(cx, opener);
    selection(cx, Some("encoding_b"));
    click(cx, "cancel-insert");

    seed["body"][0]["inputs"]
        .as_object_mut()
        .unwrap()
        .remove("encoding");
    mount(cx, Locale::En, &seed);
    let omitted = snapshot(&studio, cx);
    click(cx, opener);
    selection(cx, None);
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), omitted);
}

#[cfg(all(target_os = "linux", debug_assertions))]
fn date_parse_saved_inner_control_release(cx: &mut TestAppContext, variable: bool) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let original = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"date_parse_inner_release","name":"Synthetic",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"text_a","name":"Same","type":"Text","scope":"input"},
            {"id":"text_b","name":"Same","type":"Text","scope":"input"},
            {"id":"not_input","name":"Same","type":"Text","scope":"local"},
            {"id":"result","name":"Date result","type":"Date","scope":"output"}
        ],
        "body":[{"id":"step","kind":"action","action":"date.parse","version":1,
            "inputs":{
                "text":{"kind":"variable","id":"text_a"},
                "format":{"kind":"literal","value":{"type":"Text","value":"  0007  "}}
            },"outputs":{"date":"result"}}]
    }))
    .unwrap();
    let OpenedWorkflow::Editable(workflow) = decode(&original).unwrap() else {
        panic!("saved Format fixture must decode as editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Date Parse",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    let before = snapshot(&studio, cx);
    assert_eq!(before.1, 0);
    let trigger = "edit-date-parse-format";
    let mode = "ea-text-mode-0";
    let choice = "ea-text-variable-0";
    let assert_stage = |cx: &mut VisualTestContext, in_variable: bool, selected: Option<&str>| {
        studio.read_with(cx, |s, app| {
            let [row] = binding_form(s).rows.as_slice() else {
                panic!("only the exact saved Date Parse Format");
            };
            let [_, canonical, _, _] = crate::catalog::date_parse_v1_fields().unwrap();
            assert!(std::ptr::eq(canonical, row.field));
            let staged = row.text_modes.as_ref().unwrap();
            assert!(
                (staged.mode == TextMode::Variable) == in_variable,
                "changing saved Format mode must wait for one physical release"
            );
            assert_eq!(
                row.selected().map(|(id, _)| id.as_str()),
                selected,
                "cycling the saved Format variable must wait for one physical release"
            );
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["text_a", "text_b"]
            );
            if !in_variable {
                assert_eq!(row.literal().unwrap().read(app).value(), "  0007  ");
            }
        });
        assert_eq!(snapshot(&studio, cx), before);
    };
    let open = |cx: &mut VisualTestContext| {
        click(cx, trigger);
        if variable {
            click(cx, mode);
        }
        assert_stage(cx, variable, None);
        let selector = if variable { choice } else { mode };
        assert!(cx.debug_bounds(selector).is_some());
        studio.update_in(cx, |s, w, app| {
            let row = &binding_form(s).rows[0];
            let handle = if variable {
                row.variable_focus().unwrap()
            } else {
                &row.focus
            };
            assert!(handle.is_rendered(w));
            w.focus(handle, app);
            assert!(handle.is_focused(w));
        });
        cx.run_until_parked();
    };
    let cancel = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|w, app| assert!(studio.read(app).file_focus[1].is_focused(w)));
        assert_eq!(snapshot(&studio, cx), before);
    };
    let down = |cx: &mut VisualTestContext, key: &gpui::Keystroke, held| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: key.clone(),
            is_held: held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        assert_stage(cx, variable, None);
    };
    let up = |cx: &mut VisualTestContext, key: &gpui::Keystroke| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: key.clone(),
        });
        cx.run_until_parked();
    };

    for key in ["space", "enter"] {
        open(cx);
        let key = gpui::Keystroke::parse(key).unwrap();
        for held in [false, true, true] {
            down(cx, &key, held);
        }
        up(cx, &key);
        assert_stage(cx, true, variable.then_some("text_a"));
        up(cx, &key);
        assert_stage(cx, true, variable.then_some("text_a"));
        cancel(cx);
    }
    open(cx);
    let retire = gpui::Keystroke::parse("space").unwrap();
    down(cx, &retire, false);
    cancel(cx);
    open(cx);
    up(cx, &retire);
    assert_stage(cx, variable, None);

    if !variable {
        click(cx, mode);
    }
    click(cx, choice);
    click(cx, choice);
    assert_stage(cx, true, Some("text_b"));
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["format"] = json!({"kind":"variable","id":"text_b"});
    assert_eq!(snapshot(&studio, cx), (expected, 1));
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0.clone();
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, 0));
    assert!(cx.debug_bounds("edit-date-parse-timezone").is_none());
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn saved_date_parse_format_staged_mode_waits_for_one_physical_release(cx: &mut TestAppContext) {
    date_parse_saved_inner_control_release(cx, false);
}

#[cfg(all(target_os = "linux", debug_assertions))]
#[gpui::test]
fn saved_date_parse_format_staged_variable_waits_for_one_physical_release(cx: &mut TestAppContext) {
    date_parse_saved_inner_control_release(cx, true);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_read_delimiter_search_preserves_tab_and_the_other_fields(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let text = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let seed = json!({
        "schema_version":1,"workflow_id":"csv_read_delimiter_search","name":"CSV Read",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"csv_path","name":"Declared Path","type":"FilePath","scope":"input"},
            {"id":"delimiter_a","name":"Dấu tách","type":"Text","scope":"input"},
            {"id":"delimiter_b","name":"Dấu tách","type":"Text","scope":"input"},
            {"id":"wrong_scope","name":"Dấu tách","type":"Text","scope":"local"},
            {"id":"wrong_output","name":"Dấu tách","type":"Text","scope":"output"},
            {"id":"wrong_type","name":"Dấu tách","type":"Record","scope":"input"},
            {"id":"rows","name":"Rows","type":"DataTable","scope":"output"}
        ],
        "body":[{"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"variable","id":"csv_path"},
                      "delimiter":text("\t"),"encoding":text("utf-8")},
            "outputs":{"table":"rows"}}]
    });
    let authored_bytes = serde_json::to_vec(&seed).unwrap();
    let OpenedWorkflow::Editable(mut editor_control) = decode(&authored_bytes).unwrap() else {
        panic!("existing authoring-only CSV profile");
    };
    // Qualify the real persisted Editor wire independently of the Studio search.
    let original = editor_control.to_bytes().unwrap();
    let prior = editor_control.editor().history_state();
    let set = |id: &str| lensweft_editor::Command::SetBinding {
        workflow: Id::new("csv_read_delimiter_search").unwrap(),
        revision: 7,
        node_id: Id::new("read").unwrap(),
        binding: Binding::Field {
            action: "csv.read".into(),
            version: 1,
            change: Change::Input {
                key: "delimiter".into(),
                value: Some(Input::Variable(Id::new(id).unwrap())),
            },
        },
    };
    for id in ["wrong_scope", "wrong_output", "wrong_type", "deleted"] {
        assert!(editor_control.dispatch(set(id)).is_err(), "{id}");
        assert_eq!(editor_control.to_bytes().unwrap(), original);
        assert_eq!(editor_control.editor().history_state(), prior);
    }
    editor_control
        .dispatch(set("delimiter_b"))
        .expect("an existing declared Text Workflow Input is legal");
    let wanted_wire = serde_json::from_slice::<Value>(&editor_control.to_bytes().unwrap()).unwrap();
    assert_eq!(editor_control.editor().undo_depth(), 1);

    let mount = |cx: &mut VisualTestContext, locale, wire: &Value| {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(wire).unwrap()).unwrap()
        else {
            panic!("inert CSV Read remains editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved CSV Read",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    mount(cx, Locale::Vi, &seed);
    let before = snapshot(&studio, cx);
    let delimiter = "file-edit-1";
    let alternate = "binding-source-match-delimiter_b";
    let selection = |cx: &mut VisualTestContext, expected: Option<&str>| {
        studio.read_with(cx, |s, app| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("one directed saved Delimiter field");
            };
            assert!(form.editing());
            assert_eq!((form.entry.id, form.entry.version), ("csv.read", 1));
            assert_eq!(
                (
                    &row.field.role,
                    row.field.key,
                    &row.field.ty,
                    row.field.required
                ),
                (&FieldRole::Input, "delimiter", &FieldType::Text, false)
            );
            assert!(row.new_local.is_none() && row.text_modes.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["delimiter_a", "delimiter_b"]
            );
            assert_ne!(row.choices[0].1, row.choices[1].1);
            assert_eq!(row.selected().map(|(id, _)| id.as_str()), expected);
            if expected.is_none() {
                assert_eq!(row.literal().unwrap().read(app).value(), "\t");
            }
        });
    };
    let search = |cx: &mut VisualTestContext| {
        click(cx, delimiter);
        selection(cx, None);
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        focus_csv_write_row(&studio, cx, 0);
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        selection(cx, Some("delimiter_a"));
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "existing saved Delimiter reference needs direct Workflow Input search"
        );
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(
                binding_form(s)
                    .destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(c)
                    .is_focused(w)
            );
        });
        cx.simulate_input("DAU TACH");
        cx.run_until_parked();
        assert!(cx.debug_bounds(alternate).is_some());
        assert!(
            cx.debug_bounds("binding-source-match-delimiter_a")
                .is_some()
        );
        assert!(
            cx.debug_bounds("binding-source-match-wrong_scope")
                .is_none()
        );
        assert!(
            cx.debug_bounds("binding-source-match-wrong_output")
                .is_none()
        );
        assert!(cx.debug_bounds("binding-source-match-wrong_type").is_none());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("delimiter_b");
        cx.run_until_parked();
        assert!(cx.debug_bounds(alternate).is_some());
        assert!(
            cx.debug_bounds("binding-source-match-delimiter_a")
                .is_none()
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        selection(cx, Some("delimiter_a"));
        assert_eq!(snapshot(&studio, cx), before);
    };
    search(cx);
    click(cx, alternate);
    selection(cx, Some("delimiter_b"));
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    search(cx);
    click(cx, alternate);
    focus_csv_write_row(&studio, cx, 0);
    cx.simulate_keystrokes("space");
    cx.run_until_parked();
    selection(cx, None);
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "unchanged literal TAB is still a no-op"
    );

    search(cx);
    click(cx, alternate);
    selection(cx, Some("delimiter_b"));
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["delimiter"] = json!({"kind":"variable","id":"delimiter_b"});
    assert_eq!(
        wanted_wire, expected,
        "same ordinary persisted Editor result"
    );
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("saved v1 CSV Read reopens");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, before.1));
    click(cx, delimiter);
    selection(cx, None);
    click(cx, "cancel-insert");

    mount(cx, Locale::En, &expected);
    click(cx, delimiter);
    selection(cx, Some("delimiter_b"));
    click(cx, "cancel-insert");
}

#[gpui::test]
fn file_write_text_saved_encoding_edits_only_unset_or_explicit_utf8(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let edit = "file-write-saved-edit-encoding";
    let toggle = "file-write-text-encoding";
    let mount = |cx: &mut VisualTestContext, bytes: &[u8], locale| {
        let OpenedWorkflow::Editable(workflow) = decode(bytes).unwrap() else {
            panic!("expected complete inert File Write Text workflow");
        };
        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic File Write Text",
                w,
                app,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
    };
    let utf8 = json!({"kind":"literal","value":{"type":"Text","value":"utf-8"}});
    for (locale, explicit) in [(Locale::En, true), (Locale::Vi, false)] {
        let mut fixture = json!({
            "schema_version":1,"workflow_id":"file_write_encoding","name":"Synthetic",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"out_file","name":"Same","type":"FilePath","scope":"output"},
                {"id":"path_in","name":"Same","type":"FilePath","scope":"input"},
                {"id":"text_in","name":"Same","type":"Text","scope":"input"}
            ],
            "body":[{"id":"write","kind":"action","action":"file.write_text","version":1,
                "inputs":{
                    "path": if explicit { json!({"kind":"literal","value":{"type":"FilePath","value":"  inert/Đo\u{301}t\tA\n  "}}) }
                        else { json!({"kind":"variable","id":"path_in"}) },
                    "text": {"kind":"variable","id":"text_in"},
                    "collision":{"kind":"literal","value":{"type":"Text","value":"fail_if_exists"}}
                },
                "outputs":{"file":"out_file"}}]
        });
        if explicit {
            fixture["body"][0]["inputs"]["encoding"] = utf8.clone();
        }
        mount(cx, &serde_json::to_vec(&fixture).unwrap(), locale);
        let before = snapshot(&studio, cx);
        assert!(
            cx.debug_bounds(edit).is_some(),
            "saved Encoding must be a directed opener"
        );
        assert!(
            cx.debug_bounds("file-write-saved-encoding-passive")
                .is_some()
        );
        assert!(cx.debug_bounds("file-write-saved-edit-path").is_some());
        assert!(cx.debug_bounds("file-write-saved-edit-text").is_some());
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        let stage = |cx: &mut VisualTestContext, expected: bool| {
            studio.read_with(cx, |s, app| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one directed optional encoding")
                };
                let [_, _, collision, encoding, _] =
                    lensweft_editor::file_write_text_authoring_fields().unwrap();
                assert!(form.editing() && !form.entry.can_insert());
                let unary = saved_form_fields(form.entry, FormMode::Single(encoding)).unwrap();
                assert_eq!(unary.len(), 1);
                assert!(std::ptr::eq(row.field, encoding) && std::ptr::eq(unary[0], encoding));
                assert!(saved_form_fields(form.entry, FormMode::Single(collision)).is_none());
                assert!(saved_form_fields(form.entry, FormMode::Insert).is_none());
                assert!(saved_form_fields(form.entry, FormMode::All).is_none());
                assert!(row.literal().is_none() && row.variable_focus().is_none());
                assert!(row.choices.is_empty() && row.new_local.is_none());
                assert_eq!(row.index, usize::from(expected));
                assert!(
                    matches!(row.change(locale, app).unwrap(), Change::Input { key, value }
                    if key == "encoding" && if expected {
                        matches!(&value, Some(Input::Text(v)) if v == "utf-8")
                    } else { value.is_none() })
                );
                row.focus.clone()
            })
        };

        click(cx, edit);
        stage(cx, explicit);
        click(cx, "commit-insert");
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "opening and applying incumbent is no-op"
        );

        click(cx, edit);
        click(cx, toggle);
        stage(cx, !explicit);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before, "Cancel discards choice");

        click(cx, edit);
        let focus = stage(cx, explicit);
        cx.update(|w, app| w.focus(&focus, app));
        let key = gpui::Keystroke::parse("space").unwrap();
        for is_held in [false, true, true] {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: key.clone(),
                is_held,
                prefer_character_input: false,
            });
        }
        stage(cx, explicit);
        cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
        cx.run_until_parked();
        stage(cx, !explicit);
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        let inputs = expected["body"][0]["inputs"].as_object_mut().unwrap();
        if explicit {
            inputs.remove("encoding");
        } else {
            inputs.insert("encoding".into(), utf8.clone());
        }
        assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
        let authored = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&authored).unwrap() else {
            panic!("reopen canonical workflow bytes only");
        };
        assert_eq!(reopened.to_bytes().unwrap(), authored);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        cx.simulate_keystrokes("alt-1 ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
        mount(cx, &authored, locale);
        click(cx, edit);
        stage(cx, !explicit);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), (expected, 0));
    }
}

#[gpui::test]
fn saved_legacy_file_path_reference_capacity_keeps_retry_focus(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    const LONG: &str = "long_existing_file_reference_that_overflows_the_saved_workflow_limit";
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.run_until_parked();
    for (action, output, output_type, locale) in [
        ("file.exists", "exists", "Boolean", Locale::En),
        ("file.checksum", "sha256", "Text", Locale::Vi),
    ] {
        let reference = |name: &str| json!({"kind":"variable","id":name});
        let wire = json!({
            "schema_version":1,"workflow_id":"file_reference_capacity","name":"Synthetic","revision":7,
            "resources":[],"subflows":[],"layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
            "variables":[
                {"id":"path_a","name":"Same","type":"FilePath","scope":"input"},
                {"id":LONG,"name":"Same","type":"FilePath","scope":"input"},
                {"id":"path_b","name":"Same","type":"FilePath","scope":"input"},
                {"id":"read_only_for_here","name":"Same","type":"FilePath","scope":"local"},
                {"id":"not_a_path","name":"Same","type":"Text","scope":"input"},
                {"id":"result","name":"Result","type":output_type,"scope":"output"}
            ],
            "body":[{"id":"file","kind":"action","action":action,"version":1,
                "inputs":{"path":reference("path_a")},"outputs":{(output):"result"}}]
        });
        let OpenedWorkflow::Editable(seed) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("exact inert legacy File fixture is editable")
        };
        let mut seed: Value = serde_json::from_slice(&seed.to_bytes().unwrap()).unwrap();
        let compact = serde_json::to_vec(&seed).unwrap().len();
        seed["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - compact - 2));
        let OpenedWorkflow::Editable(mut draft) =
            decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("near-limit File fixture stays editable")
        };
        let before_wire = draft.to_bytes().unwrap();
        let history = draft.editor().history_state();
        assert_eq!(before_wire.len(), MAX_WORKFLOW_BYTES - 1);
        let command = |id| lensweft_editor::Command::SetBinding {
            workflow: Id::new("file_reference_capacity").unwrap(),
            revision: 7,
            node_id: Id::new("file").unwrap(),
            binding: Binding::Field {
                action: action.into(),
                version: 1,
                change: Change::Input {
                    key: "path".into(),
                    value: Some(Input::Variable(Id::new(id).unwrap())),
                },
            },
        };
        for invalid in ["read_only_for_here", "not_a_path"] {
            assert!(matches!(
                draft.dispatch_with_diagnostic(command(invalid)),
                Err(DraftEditError::Edit(_))
            ));
        }
        assert_eq!(
            draft.dispatch_with_diagnostic(command(LONG)),
            Err(DraftEditError::WireTooLarge)
        );
        assert!(draft.to_bytes().unwrap() == before_wire);
        assert_eq!(draft.editor().history_state(), history);

        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(draft))),
                "Synthetic",
                w,
                app,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        click(cx, "file-edit-0");
        let selected = |cx: &mut VisualTestContext, id: &str| {
            studio.read_with(cx, |s, _| {
                let [row] = binding_form(s).rows.as_slice() else {
                    panic!("one saved FilePath input")
                };
                assert_eq!(
                    (
                        &row.field.role,
                        row.field.key,
                        &row.field.ty,
                        row.field.required
                    ),
                    (&FieldRole::Input, "path", &FieldType::FilePath, true)
                );
                assert!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .eq(["path_a", LONG, "path_b"])
                );
                assert_ne!(row.choices[0].1, row.choices[2].1);
                assert_eq!(row.selected().unwrap().0.as_str(), id);
                assert!(row.literal().is_none() && row.new_local.is_none());
                row.focus.clone()
            })
        };
        let focus = selected(cx, "path_a");
        cx.update(|w, app| {
            assert!(focus.is_rendered(w));
            w.focus(&focus, app);
        });
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        assert!(selected(cx, LONG) == focus);
        assert!(snapshot(&studio, cx) == before);
        click(cx, "commit-insert");
        assert!(snapshot(&studio, cx) == before);
        let expected = match locale {
            Locale::En => {
                "This edit would exceed the workflow size limit. Remove some content and try again."
            }
            Locale::Vi => {
                "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại."
            }
        };
        cx.update(|w, app| {
            let s = studio.read(app);
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(expected),
                "{action}: the valid saved FilePath reference failed only its wire budget"
            );
            assert_csv_saved_capacity_alert(w, expected);
            assert_eq!(
                s.document.editable().unwrap().editor().history_state(),
                history
            );
            assert!(focus.is_focused(w));
        });
        assert!(selected(cx, LONG) == focus);
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        assert!(selected(cx, "path_b") == focus && snapshot(&studio, cx) == before);
        click(cx, "commit-insert");

        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["path"] = reference("path_b");
        assert!(snapshot(&studio, cx) == (expected, before.1 + 1));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("only authored workflow bytes are reopened");
        };
        assert!(reopened.to_bytes().unwrap() == bytes);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        cx.simulate_keystrokes("alt-1 ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert!(snapshot(&studio, cx) == (undone, before.1));
    }
}

#[cfg(debug_assertions)]
fn date_add_wire_fixture() -> Value {
    json!({
        "schema_version":1, "workflow_id":"date_add_authoring", "name":"Synthetic Date Add",
        "revision":3, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"date_in_a","name":"Same date","type":"Date","scope":"input"},
            {"id":"date_in_b","name":"Same date","type":"Date","scope":"input"},
            {"id":"date_local","name":"Same date","type":"Date","scope":"local"},
            {"id":"date_out","name":"Same date","type":"Date","scope":"output"},
            {"id":"wrong_input","name":"Wrong type","type":"Text","scope":"input"},
            {"id":"wrong_output","name":"Wrong type","type":"Text","scope":"output"}
        ], "body":[]
    })
}

#[cfg(debug_assertions)]
fn open_date_add_document(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    wire: &Value,
    locale: Locale,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(wire).unwrap()).unwrap()
    else {
        panic!("the synthetic approved Date Add workflow must be editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Synthetic Date Add",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn date_add_focus_row(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    index: usize,
    literal: bool,
) {
    studio.update_in(cx, |s, w, c| {
        let form = binding_form(s);
        let row = &form.rows[index];
        if literal {
            w.focus(
                &row.literal().expect("the active literal").focus_handle(c),
                c,
            );
        } else {
            w.focus(&row.focus, c);
        }
        form.reveal_focus(w, c);
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn date_add_type(studio: &Entity<Studio>, cx: &mut VisualTestContext, row: usize, text: &str) {
    date_add_focus_row(studio, cx, row, true);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn date_add_advance(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    row: usize,
    expected: &str,
) {
    date_add_focus_row(studio, cx, row, false);
    let previous = studio.read_with(cx, |s, _| {
        binding_form(s).rows[row]
            .selected()
            .map(|(id, _)| id.clone())
    });
    let key = gpui::Keystroke::parse("space").unwrap();
    for is_held in [false, true] {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: key.clone(),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            assert_eq!(
                binding_form(s).rows[row].selected().map(|(id, _)| id),
                previous.as_ref(),
                "Date Add choices move only on physical release"
            );
        });
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        assert_eq!(
            binding_form(s).rows[row]
                .selected()
                .map(|(id, _)| id.as_str()),
            Some(expected)
        );
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_date_add_historical_day_route_picker_library_reopen_undo_in_memory(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let wire = date_add_wire_fixture();

    for compact in [false, true] {
        let locale = if compact { Locale::Vi } else { Locale::En };
        cx.simulate_resize(if compact {
            size(px(911.), px(640.))
        } else {
            size(px(1320.), px(820.))
        });
        open_date_add_document(&studio, cx, &wire, locale);
        cx.update(|window, _| assert_eq!(Studio::compact(window), compact));
        let original = snapshot(&studio, cx);
        if compact {
            studio.update_in(cx, |s, w, c| {
                if !s.show_panel(Panel::Actions, w) {
                    s.toggle_panel(Panel::Actions, w, c);
                }
                w.focus(&s.library_search.focus_handle(c), c);
            });
            cx.simulate_input("Tính ngày");
            cx.run_until_parked();
            cx.update(|w, _| {
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let title = format!("Tính ngày · {}", locale.label(Msg::InsertAfterSelection));
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button" && node["aria"]["label"] == title
                }));
            });
            click(cx, "library-date.add");
        } else {
            cx.simulate_keystrokes("a");
            cx.simulate_input("Calculate date");
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("picker-date.add").is_some(),
                "historical Date Add is missing from the public Picker"
            );
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        // Park the TestApp until the current Picker/Library entry has
        // painted its actual BindingForm and initial focus, without sleeps.
        cx.run_until_parked();
        cx.update(|w, c| {
            let s = studio.read(c);
            let first = &binding_form(s).controls(c)[0];
            assert!(first.is_rendered(w) && first.is_focused(w));
        });
        studio.read_with(cx, |s, c| {
            let form = binding_form(s);
            assert_eq!((form.entry.id, form.entry.version), ("date.add", 1));
            assert!(form.entry.factory_insert_only() && !form.editing());
            assert!(saved_form_fields(form.entry, FormMode::All).is_none());
            let rows: Vec<_> = form.rows.iter().map(|row| row.field).collect();
            assert_eq!(
                directed(&rows),
                [
                    (&FieldRole::Input, "value"),
                    (&FieldRole::Input, "amount"),
                    (&FieldRole::Input, "unit"),
                    (&FieldRole::Output, "date"),
                ]
            );
            assert_eq!(
                rows.iter().map(|field| &field.ty).collect::<Vec<_>>(),
                [
                    &FieldType::Date,
                    &FieldType::Integer,
                    &FieldType::Text,
                    &FieldType::Date
                ]
            );
            let choices = |i: usize| {
                form.rows[i]
                    .choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>()
            };
            assert_eq!(choices(0), ["date_in_a", "date_in_b"]);
            assert!(choices(1).is_empty() && choices(2).is_empty());
            assert_eq!(choices(3), ["date_local", "date_out"]);
            assert!(form.rows[3].new_local.is_none() && form.rows[3].selected().is_none());
            assert!(form.rows[0].selected().is_none());
            assert!(form.rows[2].literal().unwrap().read(c).value().is_empty());
        });

        if compact {
            date_add_advance(&studio, cx, 0, "date_in_a");
            date_add_advance(&studio, cx, 0, "date_in_b");
        } else {
            date_add_type(&studio, cx, 0, "2024-02-29");
        }
        date_add_advance(&studio, cx, 3, "date_local");
        date_add_advance(&studio, cx, 3, "date_out");

        if !compact {
            date_add_type(&studio, cx, 2, "day");
            for rejected in ["1.25", "9223372036854775808", "-9223372036854775808"] {
                date_add_type(&studio, cx, 1, rejected);
                click(cx, "commit-insert");
                assert_eq!(snapshot(&studio, cx), original);
                studio.read_with(cx, |s, _| {
                    assert!(s.picker.as_ref().unwrap().error.is_some())
                });
            }
            date_add_type(&studio, cx, 1, "-7");
            date_add_type(&studio, cx, 2, "month");
            click(cx, "commit-insert");
            assert_eq!(snapshot(&studio, cx), original);
            studio.read_with(cx, |s, _| {
                assert!(s.picker.as_ref().unwrap().error.is_some())
            });
        } else {
            date_add_type(&studio, cx, 1, "7");
        }
        date_add_type(&studio, cx, 2, "day");
        click(cx, "commit-insert");
        let (inserted, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        assert_eq!(inserted["variables"], original.0["variables"]);
        let steps = inserted["body"].as_array().unwrap();
        assert_eq!(steps.len(), 1);
        let step = &steps[0];
        assert_eq!(step["action"], "date.add");
        assert_eq!(step["version"], 1);
        assert_eq!(
            step["inputs"]["value"],
            if compact {
                json!({"kind":"variable","id":"date_in_b"})
            } else {
                json!({"kind":"literal","value":{"type":"Date","value":"2024-02-29"}})
            }
        );
        assert_eq!(
            step["inputs"]["amount"],
            json!({"kind":"literal","value":{"type":"Integer","value":if compact { 7 } else { -7 }}})
        );
        assert_eq!(
            step["inputs"]["unit"],
            json!({"kind":"literal","value":{"type":"Text","value":"day"}})
        );
        assert_eq!(step["outputs"], json!({"date":"date_out"}));
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(!crate::studio::portable_draft::eligible(draft.document()));
        });
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), inserted);
        let reopened = lensweft_editor::workflow::decode(&bytes).unwrap();
        let lensweft_editor::workflow::OpenedWorkflow::Editable(reopened) = reopened else {
            panic!("Date Add authoring must round-trip through the existing workflow codec");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        let mut expected = original.0;
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(reopened))),
                "Synthetic Date Add",
                w,
                c,
            );
        });
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), (inserted, 0));
        let bytes_again =
            studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        assert_eq!(bytes_again, bytes);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(all(debug_assertions, target_os = "linux"))]
#[gpui::test]
fn saved_date_parse_opaque_text_navigation_stays_on_the_logical_line(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let literal = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let raw = "first\r\n🧪e\u{301} middle\nlast";
    let wire = json!({
        "schema_version":1,"workflow_id":"date_parse_multiline","name":"Synthetic Date Parse",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"text_input","name":"Existing Text","type":"Text","scope":"input"},
            {"id":"date_output","name":"Date","type":"Date","scope":"output"}
        ],
        "body":[{"id":"parse","kind":"action","action":"date.parse","version":1,
            "inputs":{"text":literal(raw),"format":literal(raw),"timezone":literal("  stored only  ")},
            "outputs":{"date":"date_output"}}]
    });
    for (key, trigger, language) in [
        ("text", "edit-date-parse-source", Locale::En),
        ("format", "edit-date-parse-format", Locale::Vi),
    ] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("existing exact Date Parse wire must remain editable")
        };
        studio.update_in(cx, |s, w, app| {
            s.locale = language;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved Date Parse",
                w,
                app,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        assert_eq!(before.1, 0);
        assert!(cx.debug_bounds("edit-date-timezone").is_none());
        assert!(cx.debug_bounds("edit-all-fields").is_none());

        let open_value = |cx: &mut VisualTestContext| {
            click(cx, trigger);
            studio.update_in(cx, |s, window, app| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one canonical saved field")
                };
                assert!(form.editing());
                assert_eq!((form.entry.id, form.entry.version), ("date.parse", 1));
                assert_eq!(
                    (
                        &row.field.role,
                        row.field.key,
                        &row.field.ty,
                        row.field.required
                    ),
                    (&FieldRole::Input, key, &FieldType::Text, true)
                );
                assert!(row.selected().is_none() && row.new_local.is_none());
                let input = row.literal().unwrap();
                assert_eq!(input.read(app).value(), raw);
                window.focus(&input.focus_handle(app), app);
                form.reveal_focus(window, app);
            });
            cx.run_until_parked();
        };
        let assert_literal = |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, app| {
                let [row] = binding_form(s).rows.as_slice() else {
                    panic!("one live Date Parse input")
                };
                assert_eq!(
                    row.literal().unwrap().read(app).value(),
                    expected,
                    "saved Date Parse {key} must use logical-line Home and End"
                );
            });
        };

        open_value(cx);
        cx.simulate_keystrokes("ctrl-home end");
        cx.simulate_input("!");
        cx.run_until_parked();
        assert_literal(cx, "first!\r\n🧪e\u{301} middle\nlast");
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);

        open_value(cx);
        cx.simulate_keystrokes("ctrl-end home");
        cx.simulate_input(">");
        cx.run_until_parked();
        let edited = "first\r\n🧪e\u{301} middle\n>last";
        assert_literal(cx, edited);
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"][key] = literal(edited);
        assert_eq!(snapshot(&studio, cx), (expected, 1));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("the exact opaque bytes must reopen through the v1 Editor")
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);

        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, 0));
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_trim_source_search_keeps_same_key_output_and_round_trips_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let mut variables = (0..12)
        .map(|i| json!({"id":format!("source_{i:02}"),"name":"Tệp nguồn","scope":"input","type":"Text"}))
        .collect::<Vec<_>>();
    variables.extend([
        json!({"id":"wrong_scope","name":"Tệp nguồn","scope":"local","type":"Text"}),
        json!({"id":"wrong_type","name":"Tệp nguồn","scope":"input","type":"Boolean"}),
        json!({"id":"result","name":"Tệp nguồn","scope":"output","type":"Text"}),
    ]);
    let seed = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"saved_trim_source_search","name":"Saved Trim Source",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,
        "body":[{
            "kind":"action","id":"step","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"variable","id":"source_00"}},
            "outputs":{"text":"result"}
        }]
    }))
    .unwrap();
    let install = |cx: &mut VisualTestContext, raw: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(raw).unwrap() else {
            panic!("canonical saved Trim workflow");
        };
        studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("step").unwrap());
            s.locale = Locale::Vi;
            s.replace_document(Document::Editable(Box::new(draft)), "Trim Source", w, c);
        });
        cx.run_until_parked();
    };
    let encode = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    install(cx, &seed);
    select(cx, 0);
    let before = snapshot(&studio, cx);
    let row =
        |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                assert!(form.editing());
                assert_eq!((form.entry.id, form.entry.version), ("text.trim", 1));
                let [row] = form.rows.as_slice() else {
                    panic!("one exact saved source");
                };
                assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "text")]);
                assert!(row.field.required && row.field.ty == FieldType::Text);
                assert_eq!(row.choices.len(), 12);
                assert!(!row.choices.iter().any(|(id, _)| {
                    matches!(id.as_str(), "wrong_scope" | "wrong_type" | "result")
                }));
                assert_eq!(row.selected().unwrap().0.as_str(), expected);
            });
        };
    click(cx, "file-edit-1");
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        let [output] = form.rows.as_slice() else {
            panic!("one same-key Trim output");
        };
        assert_eq!(directed(&[output.field]), [(&FieldRole::Output, "text")]);
        assert_eq!(output.selected().unwrap().0.as_str(), "result");
    });
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "edit-all-fields");
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);
    let match_id = "binding-source-match-source_11";
    let search = |cx: &mut VisualTestContext| {
        click(cx, "file-edit-0");
        row(cx, "source_00");
        assert!(cx.debug_bounds("binding-destination-filter").is_none());
        assert!(
            cx.debug_bounds("binding-source-filter").is_some(),
            "saved Trim Source has no direct Workflow Input Text search"
        );
        cx.simulate_keystrokes("tab tab");
        cx.run_until_parked();
        cx.update(|w, app| {
            let form = binding_form(studio.read(app));
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(filter.input.focus_handle(app).is_focused(w));
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "TextInput"
                    && node["aria"]["label"] == "Lọc đầu vào quy trình"
            }));
        });
        for bad in ["wrong_scope", "wrong_type", "result"] {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(bad);
            cx.run_until_parked();
            assert!(cx.debug_bounds("binding-source-filter-empty").is_some());
        }
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("TEP NGUON SOURCE_11");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(cx.debug_bounds(match_id).is_some());
        row(cx, "source_00");
        assert_eq!(snapshot(&studio, cx), before);
    };

    search(cx);
    click(cx, match_id);
    row(cx, "source_11");
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    search(cx);
    let visit = studio.read_with(cx, |s, _| s.document_session.clone());
    let original_bytes = encode(cx);
    install(cx, &original_bytes);
    studio.read_with(cx, |s, _| assert!(!Rc::ptr_eq(&s.document_session, &visit)));
    click(cx, match_id);
    row(cx, "source_00");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::Vi.label(Msg::FormStale))
        );
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    select(cx, 0);

    search(cx);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.update(|w, app| {
        let form = binding_form(studio.read(app));
        let [row] = form.rows.as_slice() else {
            panic!("one exact saved source");
        };
        let index = row
            .choices
            .iter()
            .position(|(id, _)| id.as_str() == "source_11")
            .unwrap();
        let focus = &form.destination_filter.as_ref().unwrap().result_focus[index];
        assert!(focus.is_rendered(w) && focus.is_focused(w));
    });
    let space = gpui::Keystroke::parse("space").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.run_until_parked();
    row(cx, "source_00");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
    cx.run_until_parked();
    row(cx, "source_11");
    click(cx, "ea-text-mode-0");
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    cx.simulate_keystrokes("shift-tab ctrl-a");
    cx.simulate_input("  staged opaque/例 text  ");
    cx.update(|w, app| {
        let literal = binding_form(studio.read(app)).rows[0].literal().unwrap();
        assert!(literal.focus_handle(app).is_focused(w));
        assert_eq!(literal.read(app).value(), "  staged opaque/例 text  ");
    });
    click(cx, "ea-text-mode-0");
    row(cx, "source_11");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut saved = before.0.clone();
    saved["revision"] = json!(8);
    saved["body"][0]["inputs"]["text"]["id"] = json!("source_11");
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
    let raw = encode(cx);
    assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut undone = before.0;
    undone["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (undone, 0));

    install(cx, &raw);
    select(cx, 0);
    assert_eq!(encode(cx), raw);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, "file-edit-0");
    row(cx, "source_11");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
fn mount_excel_create_seed(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
    seed: &Value,
) {
    let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
        lensweft_editor::workflow::decode(&serde_json::to_vec(seed).unwrap()).unwrap()
    else {
        panic!("synthetic Excel authoring seed mounts editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Factory Excel Create File",
            w,
            c,
        );
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn excel_create_file_seed(has_table: bool, has_output: bool) -> Value {
    let mut variables = vec![
        json!({"id":"table_wrong_scope","name":"Rows","type":"DataTable","scope":"local"}),
        json!({"id":"sheet_decoy","name":"Sheet","type":"Text","scope":"input"}),
        json!({"id":"input_path","name":"File","type":"FilePath","scope":"input"}),
        json!({"id":"input_path_new","name":"File","type":"FilePath","scope":"input"}),
        json!({"id":"wrong_result","name":"File","type":"Text","scope":"output"}),
    ];
    if has_table {
        variables.extend([
            json!({"id":"table_first","name":"Rows","type":"DataTable","scope":"input"}),
            json!({"id":"table_second","name":"Rows","type":"DataTable","scope":"input"}),
        ]);
    }
    if has_output {
        variables.extend([
            json!({"id":"file_local","name":"File","type":"FilePath","scope":"local"}),
            json!({"id":"file_output","name":"File","type":"FilePath","scope":"output"}),
        ]);
    }
    json!({
        "schema_version":1,"workflow_id":"xlsx_create_inert","name":"Synthetic Excel configuration",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,"body":[]
    })
}

#[cfg(debug_assertions)]
fn excel_create_open(studio: &Entity<Studio>, cx: &mut VisualTestContext, locale: Locale) {
    if locale == Locale::En {
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Actions, w) {
                s.toggle_panel(Panel::Actions, w, c);
            }
            w.focus(&s.library_search.focus_handle(c), c);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Create Excel file");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("library-excel.create_file").is_some(),
            "signed Excel Create File v1 is not offered in Library"
        );
        click(cx, "library-excel.create_file");
    } else {
        studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
        cx.simulate_keystrokes("a");
        assert!(cx.debug_bounds("insert-picker").is_some());
        cx.simulate_input("tao tep excel");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("picker-excel.create_file").is_some(),
            "signed Excel Create File v1 is not offered in Picker"
        );
        click(cx, "picker-excel.create_file");
    }
}

#[cfg(debug_assertions)]
fn excel_create_focus(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    index: usize,
    literal: bool,
) {
    studio.update_in(cx, |s, w, c| {
        let form = binding_form(s);
        let row = &form.rows[index];
        let handle = if literal {
            row.literal().unwrap().focus_handle(c)
        } else {
            row.focus.clone()
        };
        w.focus(&handle, c);
        form.reveal_focus(w, c);
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn excel_create_set(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    index: usize,
    value: &str,
) {
    excel_create_focus(studio, cx, index, true);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(value);
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
fn excel_create_bind_path_input(studio: &Entity<Studio>, cx: &mut VisualTestContext, index: usize) {
    excel_create_focus(studio, cx, index, false);
    assert_eq!(index, 1, "only exact Insert Path");
    click(cx, "ea-text-mode-1");
    studio.update_in(cx, |s, w, c| {
        let form = binding_form(s);
        w.focus(form.rows[index].variable_focus().unwrap(), c);
        form.reveal_focus(w, c);
    });
    cx.run_until_parked();
    click(cx, "ea-text-variable-1");
}

#[cfg(debug_assertions)]
fn excel_create_assert_persist_undo_reopen(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    before: (Value, usize),
    after: Value,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("the exact v1 Excel workflow must reopen as editable");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), after);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (mut undone, depth) = snapshot(studio, cx);
    assert_eq!(
        undone["revision"],
        json!(after["revision"].as_u64().unwrap() + 1)
    );
    undone["revision"] = before.0["revision"].clone();
    assert_eq!((undone, depth), before);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
fn excel_create_file_initial(cx: &mut TestAppContext, locale: Locale) {
    let (studio, cx) = setup(cx);
    // Keep the original EN Library and VI Picker journeys, mounted at this
    // checkout's established width to avoid a fixture-only collapsed panel.
    cx.simulate_accessibility_activation();
    mount_excel_create_seed(&studio, cx, locale, &excel_create_file_seed(true, true));
    let before = snapshot(&studio, cx);
    excel_create_open(&studio, cx, locale);
    assert!(
        cx.debug_bounds("excel-create-file-authoring-only")
            .is_some()
    );
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert_eq!(
            (form.entry.id, form.entry.version),
            ("excel.create_file", 1)
        );
        let [table, path, sheet, collision, result] = form.rows.as_slice() else {
            panic!("exact five canonical Excel create fields");
        };
        assert_eq!(
            directed(&[
                table.field,
                path.field,
                sheet.field,
                collision.field,
                result.field
            ]),
            [
                (&FieldRole::Input, "table"),
                (&FieldRole::Input, "path"),
                (&FieldRole::Input, "sheet"),
                (&FieldRole::Input, "collision"),
                (&FieldRole::Output, "file"),
            ]
        );
        let ids = |row: &Row| {
            row.choices
                .iter()
                .map(|(id, _)| id.as_str().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(table), ["table_first", "table_second"]);
        assert_eq!(ids(path), ["input_path", "input_path_new"]);
        assert_eq!(ids(result), ["file_local", "file_output"]);
        assert!(table.literal().is_none() && sheet.literal().is_some());
        assert!(sheet.choices.is_empty() && collision.index == 0 && collision.literal().is_none());
        assert!(
            form.rows
                .iter()
                .all(|row| row.new_local.is_none() && row.index == 0)
        );
        assert!(form_fields(form.entry, FormMode::Single(collision.field)).is_none());
        assert!(form_fields(form.entry, FormMode::Single(result.field)).is_none());
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        assert!(form_fields(form.entry, FormMode::All).is_none());
    });
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);
    excel_create_open(&studio, cx, locale);

    excel_create_focus(&studio, cx, 0, false);
    click(cx, "excel-create-file-table");
    let path = if locale == Locale::En {
        let literal = "  inert/Đu\u{301}ng\tZ\n.xlsx  ";
        excel_create_set(&studio, cx, 1, literal);
        json!({"kind":"literal","value":{"type":"FilePath","value":literal}})
    } else {
        excel_create_bind_path_input(&studio, cx, 1);
        json!({"kind":"variable","id":"input_path"})
    };
    let name = "  Báo cáo😀  ";
    excel_create_set(&studio, cx, 2, name);
    excel_create_focus(&studio, cx, 4, false);
    click(cx, "excel-create-file-destination");
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "collision policy is not preselected"
    );

    excel_create_focus(&studio, cx, 3, false);
    let key = gpui::Keystroke::parse("space").unwrap();
    for is_held in [false, true, true] {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: key.clone(),
            is_held,
            prefer_character_input: false,
        });
    }
    studio.read_with(cx, |s, _| assert_eq!(binding_form(s).rows[3].index, 0));
    cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
    cx.run_until_parked();
    studio.read_with(cx, |s, _| assert_eq!(binding_form(s).rows[3].index, 1));

    for invalid in ["invalid[name", "invalid:cell", &"😀".repeat(32)] {
        excel_create_set(&studio, cx, 2, invalid);
        click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            assert!(s.picker.as_ref().unwrap().error.is_some())
        });
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "invalid Sheet name refuses transaction"
        );
    }
    excel_create_set(&studio, cx, 2, name);
    click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    let (wire, depth) = snapshot(&studio, cx);
    assert_eq!((wire["revision"].as_u64(), depth), (Some(8), before.1 + 1));
    assert_eq!(wire["variables"], before.0["variables"]);
    assert_eq!(wire["resources"], before.0["resources"]);
    let step = &wire["body"][0];
    assert_eq!(step["action"], "excel.create_file");
    assert_eq!(step["version"], 1);
    assert_eq!(
        step["inputs"],
        json!({
            "table":{"kind":"variable","id":"table_first"},
            "path":path,
            "sheet":{"kind":"literal","value":{"type":"Text","value":name}},
            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
        })
    );
    assert_eq!(step["outputs"], json!({"file":"file_local"}));
    assert_eq!(
        lensweft_catalog::availability("excel.create_file", Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(!crate::studio::portable_draft::eligible(draft.document()));
        assert!(!crate::studio::portable_split_draft::eligible(
            draft.document()
        ));
        let [Node::Action { action, .. }] = draft.document().body() else {
            panic!("one authored step")
        };
        assert!(crate::catalog::binding_entry(action).is_none());
    });
    excel_create_assert_persist_undo_reopen(&studio, cx, before, wire);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn excel_create_file_v1_en_library_authors_without_opening_a_workbook(cx: &mut TestAppContext) {
    excel_create_file_initial(cx, Locale::En);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn excel_create_file_v1_vi_picker_keeps_typed_source_and_explicit_fail(cx: &mut TestAppContext) {
    excel_create_file_initial(cx, Locale::Vi);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn excel_create_file_v1_missing_prerequisites_stays_in_search(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    for (has_table, has_output, reason) in [
        (false, true, "No DataTable workflow input"),
        (true, false, "No writable FilePath destination"),
    ] {
        mount_excel_create_seed(
            &studio,
            cx,
            Locale::En,
            &excel_create_file_seed(has_table, has_output),
        );
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        let before = snapshot(&studio, cx);
        excel_create_open(&studio, cx, Locale::En);
        studio.read_with(cx, |s, _| {
            let picker = s
                .picker
                .as_ref()
                .unwrap_or_else(|| panic!("Library click did not open search for: {reason}"));
            assert!(picker.searching());
            assert_eq!(picker.error, Some(reason));
        });
        cx.update(|window, _| {
            let tree: Value =
                serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
            let alert_id = format!("{:?}", gpui::ElementId::from("picker-error"));
            assert!(
                tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["element_id"].as_str() == Some(alert_id.as_str())
                        && node["aria"]["role"] == "Alert"
                        && node["aria"]["label"] == reason
                }),
                "the mounted Picker must expose the exact declaration refusal: {reason}"
            );
        });
        assert!(
            cx.debug_bounds("excel-create-file-authoring-only")
                .is_none()
        );
        assert!(cx.debug_bounds("commit-insert").is_none());
        assert_eq!(snapshot(&studio, cx), before);
        assert!(!cx.did_prompt_for_paths());

        // A refused insertion keeps search open. Dismiss that visit before
        // loading the next fixture, or the Library cannot open another picker.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert_eq!(snapshot(&studio, cx), before);
    }
}

#[test]
fn excel_create_file_v1_requires_the_exact_insert_only_directed_contract() {
    let identity = action("excel.create_file", 1);
    let projection = present(identity).unwrap();
    let fields = lensweft_editor::excel_create_file_v1_fields().unwrap();
    assert_eq!(
        directed(&fields),
        [
            (&FieldRole::Input, "table"),
            (&FieldRole::Input, "path"),
            (&FieldRole::Input, "sheet"),
            (&FieldRole::Input, "collision"),
            (&FieldRole::Output, "file"),
        ]
    );
    // The signed Editor contract is already present on stock; the authoring
    // offer, not an absent descriptor or wrong fixture, is the causal RED.
    assert_eq!(
        projection.authoring,
        crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
    );
    let entries = crate::catalog::Filter::default().results("excel.create_file");
    let [entry] = entries.as_slice() else {
        panic!("exact unique Excel v1 offer");
    };
    let offered = form_fields(entry, FormMode::Insert).unwrap();
    assert!(
        offered
            .iter()
            .zip(fields)
            .all(|(row, original)| std::ptr::eq(*row, original))
    );
    assert_eq!(offered.len(), 5);
    assert!(form_fields(entry, FormMode::All).is_none());
    assert!(form_fields(entry, FormMode::Single(fields[4])).is_none());
    assert!(
        factory_fields(identity, None).is_none(),
        "ordinary BindingForm cannot claim Excel insert"
    );
    assert!(present(action("excel.create_file", 2)).is_err());
    assert!(entry.bind("never run").is_err());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_excel_read_v1_saved_table_rebinds_only_an_existing_directed_destination(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let other = format!("output_{}", "b".repeat(56));
    for (locale, full) in [(Locale::En, false), (Locale::Vi, true)] {
        let mut seed = json!({
            "schema_version":1, "workflow_id":"saved_excel", "name":"Excel destination",
            "revision":7, "resources":[], "subflows":[],
            "layout":{"positions":{},"groups":[{"id":"synthetic_padding","name":"","members":[]}]},
            "variables":[
                {"id":"source","name":"Workbook","type":"FilePath","scope":"input"},
                {"id":"table_local","name":"Rows","type":"DataTable","scope":"local"},
                {"id":other,"name":"Rows","type":"DataTable","scope":"output"},
                {"id":"table_input","name":"Rows","type":"DataTable","scope":"input"},
                {"id":"wrong_output","name":"Rows","type":"Text","scope":"output"}
            ],
            "body":[{"kind":"action","id":"read","action":"excel.read_file","version":1,
                "inputs":{"path":{"kind":"variable","id":"source"},
                          "sheet":{"kind":"literal","value":{"type":"Text","value":"  Sổ cái "}},
                          "range":{"kind":"literal","value":{"type":"Text","value":""}}},
                "outputs":{"table":"table_local"}}]
        });
        if !full {
            seed["body"][0]["inputs"]
                .as_object_mut()
                .unwrap()
                .remove("range");
        } else {
            let pad = MAX_WORKFLOW_BYTES - serde_json::to_vec(&seed).unwrap().len() - 2;
            seed["layout"]["groups"][0]["name"] = json!("p".repeat(pad));
        }
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("expected inert saved Excel descriptor");
        };
        if full {
            assert_eq!(workflow.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES - 1);
            let mut changed = seed.clone();
            changed["revision"] = json!(8);
            changed["body"][0]["outputs"]["table"] = json!(other);
            assert!(serde_json::to_vec(&changed).unwrap().len() > MAX_WORKFLOW_BYTES);
        }
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Excel destination",
                w,
                c,
            );
        });
        select(cx, 0);
        assert!(
            cx.debug_bounds("excel-read-saved-table-declaration")
                .is_some(),
            "already authored exact Excel Read needs its passive declared Table"
        );
        for absent in ["file-edit-0", "file-edit-1", "file-edit-2", "file-edit-3"] {
            assert!(cx.debug_bounds(absent).is_none(), "{absent}");
        }
        assert_eq!(
            lensweft_catalog::availability("excel.read_file", Some(1)),
            lensweft_catalog::Availability::Unsupported
        );
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert!(!crate::studio::portable_draft::eligible(d.document()));
            assert!(!crate::studio::portable_split_draft::eligible(d.document()));
        });
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        assert!(cx.debug_bounds("csv-test-step").is_none());
        let before = snapshot(&studio, cx);
        let open = |cx: &mut VisualTestContext| {
            click(cx, "edit-excel-read-destination");
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                assert!(form.editing());
                let [row] = form.rows.as_slice() else {
                    panic!("Excel saved Properties must be Table-only");
                };
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Output, "table", &FieldType::DataTable)
                );
                assert_eq!(row.selected().unwrap().0.as_str(), "table_local");
                assert_eq!(row.choices.len(), 2);
                assert!(saved_form_fields(form.entry, FormMode::All).is_none());
                assert!(saved_form_fields(form.entry, FormMode::Insert).is_none());
                assert_eq!(row.choices[1].0.as_str(), other);
                assert!(row.new_local.is_none() && row.literal().is_none());
            });
        };
        let choose = |cx: &mut VisualTestContext| {
            let focus = studio.read_with(cx, |s, _| binding_form(s).rows[0].focus.clone());
            cx.update(|w, app| w.focus(&focus, app));
            cx.run_until_parked();
            assert!(cx.debug_bounds("excel-read-saved-table-choice").is_some());
            cx.update(|w, _| assert!(focus.is_focused(w)));
            let space = gpui::Keystroke::parse("space").unwrap();
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: space.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.run_until_parked();
            assert_eq!(
                studio.read_with(cx, |s, _| binding_form(s).rows[0]
                    .selected()
                    .unwrap()
                    .0
                    .as_str()
                    .to_owned()),
                "table_local",
                "Space must not stage the destination before release"
            );
            cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
            cx.run_until_parked();
            assert_eq!(
                studio.read_with(cx, |s, _| binding_form(s).rows[0]
                    .selected()
                    .unwrap()
                    .0
                    .as_str()
                    .to_owned()),
                other
            );
        };
        open(cx);
        click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
        assert_eq!(snapshot(&studio, cx), before);

        open(cx);
        choose(cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(snapshot(&studio, cx), before);

        open(cx);
        choose(cx);
        click(cx, "commit-insert");
        if full {
            cx.update(|window, app| {
                let s = studio.read(app);
                let expected = "Thay đổi vượt quá giới hạn dung lượng quy trình đã lưu.";
                assert_eq!(s.picker.as_ref().unwrap().error, Some(expected));
                let tree: Value =
                    serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                let alert_id = format!("{:?}", gpui::ElementId::from("picker-error"));
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["element_id"].as_str() == Some(alert_id.as_str())
                        && node["aria"]["role"] == "Alert"
                        && node["aria"]["label"] == expected
                }));
                assert_eq!(
                    binding_form(s).rows[0].selected().unwrap().0.as_str(),
                    other
                );
            });
            assert_eq!(snapshot(&studio, cx), before);
            // Replace the document's session identity without touching its bytes,
            // selection, or staged form, as a direct TestApp stale negative.
            studio.update(cx, |s, c| {
                s.document_session = std::rc::Rc::new(());
                c.notify();
            });
            cx.run_until_parked();
            click(cx, "commit-insert");
            assert_eq!(
                studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
                Some(locale.label(Msg::FormStale))
            );
            cx.simulate_keystrokes("escape");
            assert_eq!(snapshot(&studio, cx), before);
        } else {
            let (updated, edits) = snapshot(&studio, cx);
            let mut expected = before.0.clone();
            expected["revision"] = json!(8);
            expected["body"][0]["outputs"]["table"] = json!(other);
            assert_eq!((updated, edits), (expected, 1));
            studio.read_with(cx, |s, _| {
                assert!(s.picker.is_none());
                let wire = s.document.editable().unwrap().workflow_bytes();
                let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
                    panic!("saved Single must reopen")
                };
                assert_eq!(reopened.to_bytes().unwrap(), wire);
            });
            cx.simulate_keystrokes("ctrl-z");
            cx.run_until_parked();
            let mut undone = before.0;
            undone["revision"] = json!(9);
            assert_eq!(snapshot(&studio, cx), (undone, 0));
            assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        }
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_excel_read_v1_saved_sheet_and_range_preserve_presence_and_stable_typed_inputs(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(size(px(1320.), px(960.)));
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, app| {
                window.simulate_next_frame(app);
                window.refresh();
                window.draw(app).clear(app);
            });
        }
    };
    let source = json!({
        "schema_version":1, "workflow_id":"excel_saved_text", "name":"Saved workbook fields",
        "revision":7, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Workbook","type":"FilePath","scope":"input"},
            {"id":"text_a","name":"Same","type":"Text","scope":"input"},
            {"id":"text_b","name":"Same","type":"Text","scope":"input"},
            {"id":"wrong_text","name":"Same","type":"Text","scope":"local"},
            {"id":"table","name":"Table","type":"DataTable","scope":"output"}
        ],
        "body":[{"kind":"action","id":"read","action":"excel.read_file","version":1,
            "inputs":{"path":{"kind":"variable","id":"source"},
                      "sheet":{"kind":"literal","value":{"type":"Text","value":"  Sổ cái "}}},
            "outputs":{"table":"table"}}]
    });
    for (locale, empty_is_present) in [(Locale::En, false), (Locale::Vi, true)] {
        let mut wire = source.clone();
        if empty_is_present {
            wire["body"][0]["inputs"]["range"] =
                json!({"kind":"literal","value":{"type":"Text","value":""}});
        }
        let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("valid inert workbook authoring state");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(draft))),
                "Saved workbook fields",
                w,
                c,
            );
        });
        select(cx, 0);
        draw(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let lensweft_editor::Node::Action { action, .. } = draft.selected_node().unwrap()
            else {
                panic!("selected the existing workbook configuration");
            };
            assert_eq!((action.id(), action.version()), ("excel.read_file", 1));
            assert!(draft.binding_target().is_some());
        });
        assert!(
            cx.debug_bounds("excel-read-saved-table-declaration")
                .is_some(),
            "D137 supports the existing Table declaration before D40 admission"
        );
        let range = cx.debug_bounds("edit-excel-read-range");
        let worksheet = cx.debug_bounds("edit-excel-read-worksheet");
        let scroll = cx.debug_bounds("properties-scroll").unwrap();
        assert!(
            range.is_some_and(|bounds| scroll.contains(&bounds.center())),
            "the already-authored Range needs its exact dedicated Single inside Properties (Range={range:?}, Worksheet={worksheet:?}, viewport={scroll:?})"
        );
        assert!(
            worksheet.is_some_and(|bounds| scroll.contains(&bounds.center())),
            "the exact Worksheet Single is inside Properties"
        );
        assert!(
            cx.debug_bounds("edit-excel-read-destination").is_none(),
            "only one existing writable table here"
        );
        cx.update(|window, app| {
            window.refresh();
            window.draw(app).clear(app);
            let ax = window.debug_a11y_tree_json().unwrap();
            assert!(
                !ax.contains("Sổ cái"),
                "passive exact input modes never expose Worksheet text"
            );
        });
        assert!(cx.debug_bounds("file-edit-3").is_none());
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        let start = snapshot(&studio, cx);

        click(cx, "edit-excel-read-range");
        studio.read_with(cx, |s, _| {
            let [row] = binding_form(s).rows.as_slice() else {
                panic!("Range Single only");
            };
            assert_eq!(
                (&row.field.role, row.field.key),
                (&FieldRole::Input, "range")
            );
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["text_a", "text_b"]
            );
            assert_ne!(row.choices[0].1, row.choices[1].1);
            assert_eq!(row.literal().is_some(), empty_is_present);
        });
        click(cx, "commit-insert");
        assert_eq!(
            snapshot(&studio, cx),
            start,
            "unchanged empty and Unset each stay exact"
        );

        // Exercise mode identity without exposing hidden values or loading a workbook.
        click(cx, "edit-excel-read-range");
        if !empty_is_present {
            click(cx, "ea-text-mode-0");
        }
        let focus = studio.read_with(cx, |s, app| {
            binding_form(s).rows[0].literal().unwrap().focus_handle(app)
        });
        cx.update(|w, app| w.focus(&focus, app));
        cx.simulate_input("  $B$2:D9\t\r\nĐơn  ");
        studio.read_with(cx, |s, app| {
            assert_eq!(
                binding_form(s).rows[0].literal().unwrap().read(app).value(),
                "  $B$2:D9\t\r\nĐơn  "
            );
        });
        click(cx, "commit-insert");
        let mut expected = start.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["range"] =
            json!({"kind":"literal","value":{"type":"Text","value":"  $B$2:D9\t\r\nĐơn  "}});
        assert_eq!(snapshot(&studio, cx), (expected.clone(), 1));

        click(cx, "edit-excel-read-worksheet");
        studio.read_with(cx, |s, app| {
            let [row] = binding_form(s).rows.as_slice() else {
                panic!("Worksheet Single only");
            };
            assert_eq!(
                (&row.field.role, row.field.key),
                (&FieldRole::Input, "sheet")
            );
            assert_eq!(row.literal().unwrap().read(app).value(), "  Sổ cái ");
        });
        let before_invalid = snapshot(&studio, cx);
        let focus = studio.read_with(cx, |s, app| {
            binding_form(s).rows[0].literal().unwrap().focus_handle(app)
        });
        cx.update(|w, app| w.focus(&focus, app));
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("  ");
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before_invalid);
        cx.update(|w, _| {
            assert!(
                focus.is_focused(w),
                "retry the required worksheet on the same control"
            )
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        click(cx, "edit-excel-read-worksheet");
        click(cx, "ea-text-mode-0");
        click(cx, "ea-text-variable-0");
        click(cx, "ea-text-variable-0");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                binding_form(s).rows[0].selected().unwrap().0.as_str(),
                "text_b"
            );
        });
        click(cx, "commit-insert");
        expected["revision"] = json!(9);
        expected["body"][0]["inputs"]["sheet"] = json!({"kind":"variable","id":"text_b"});
        assert_eq!(snapshot(&studio, cx), (expected.clone(), 2));

        click(cx, "edit-excel-read-range");
        click(cx, "ea-text-mode-0"); // Value → Variable.
        click(cx, "ea-text-mode-0"); // Variable → Unset.
        click(cx, "commit-insert");
        expected["revision"] = json!(10);
        expected["body"][0]["inputs"]
            .as_object_mut()
            .unwrap()
            .remove("range");
        assert_eq!(snapshot(&studio, cx), (expected, 3));
        studio.read_with(cx, |s, _| {
            let wire = s.document.editable().unwrap().workflow_bytes();
            let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
                panic!("actual edited workbook draft must reopen")
            };
            assert_eq!(reopened.to_bytes().unwrap(), wire);
        });
        cx.simulate_keystrokes("ctrl-z");
        let (undo, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 2);
        assert_eq!(
            undo["body"][0]["inputs"]["range"]["value"]["value"],
            "  $B$2:D9\t\r\nĐơn  "
        );
        assert_eq!(
            undo["body"][0]["inputs"]["path"],
            start.0["body"][0]["inputs"]["path"]
        );
        assert_eq!(undo["body"][0]["outputs"], start.0["body"][0]["outputs"]);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(all(debug_assertions, target_os = "linux"))]
#[gpui::test]
fn saved_excel_read_range_home_end_keeps_opaque_logical_lines(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let literal = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let raw = "$A$1:B9\r\n🧪e\u{301}\t middle\nlast";
    let wire = json!({
        "schema_version":1,"workflow_id":"saved_excel_range_lines","name":"Inert Excel Read",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Existing path","type":"FilePath","scope":"input"},
            {"id":"range_value","name":"Existing range","type":"Text","scope":"input"},
            {"id":"wrong_scope","name":"Other text","type":"Text","scope":"local"},
            {"id":"table","name":"Existing table","type":"DataTable","scope":"output"}
        ],
        "body":[{"id":"read","kind":"action","action":"excel.read_file","version":1,
            "inputs":{"path":{"kind":"variable","id":"source"},
                      "sheet":literal("  Sổ cái  "),
                      "range":literal(raw)},
            "outputs":{"table":"table"}}]
    });
    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("an exact already-authored Workbook Range is editable");
        };
        cx.simulate_resize(size(px(1320.), px(960.)));
        cx.update(|window, _| window.activate_window());
        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved workbook Range",
                w,
                app,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        assert!(cx.debug_bounds("edit-all-fields").is_none());

        let open_range = |cx: &mut VisualTestContext| {
            click(cx, "edit-excel-read-range");
            studio.update_in(cx, |s, w, app| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one canonical saved Workbook Range");
                };
                let [_, _, range, _] = lensweft_editor::excel_read_file_v1_fields().unwrap();
                assert!(form.editing() && std::ptr::eq(row.field, range));
                assert!(!row.field.required && row.new_local.is_none());
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["range_value"]
                );
                let mode = row.text_modes.as_ref().unwrap();
                assert!(mode.allow_unset && mode.mode == TextMode::Value);
                assert!(row.selected().is_none());
                let input = row.literal().unwrap();
                assert_eq!(input.read(app).value(), raw);
                w.focus(&input.focus_handle(app), app);
                form.reveal_focus(w, app);
            });
            cx.run_until_parked();
            cx.update(|w, app| {
                let input = binding_form(studio.read(app)).rows[0].literal().unwrap();
                let focus = input.focus_handle(app);
                assert!(focus.is_rendered(w) && focus.is_focused(w));
            });
        };
        let assert_literal = |cx: &mut VisualTestContext, expected: &str| {
            studio.read_with(cx, |s, app| {
                let row = &binding_form(s).rows[0];
                assert_eq!(
                    row.literal().unwrap().read(app).value(),
                    expected,
                    "saved Workbook Range must navigate logical lines without normalizing CRLF"
                );
            });
        };

        open_range(cx);
        cx.simulate_keystrokes("ctrl-home end");
        cx.simulate_input("!");
        cx.run_until_parked();
        assert_literal(cx, "$A$1:B9!\r\n🧪e\u{301}\t middle\nlast");
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), before);

        open_range(cx);
        cx.simulate_keystrokes("ctrl-end home");
        cx.simulate_input(">");
        cx.run_until_parked();
        let edited = "$A$1:B9\r\n🧪e\u{301}\t middle\n>last";
        assert_literal(cx, edited);
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["range"] = literal(edited);
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("the exact opaque Range reopens through the original workflow codec");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);

        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

// GPUI's simulated Keystroke helper sends KeyDown/IME, not a physical
// KeyUp. These exact Workbook buttons use native release-only activation.
#[cfg(debug_assertions)]
fn release_excel_read_choice(
    cx: &mut VisualTestContext,
    focus: &FocusHandle,
    selector: &'static str,
    old_state: impl Fn(&mut VisualTestContext),
) {
    cx.run_until_parked();
    cx.update(|window, app| {
        window.refresh();
        window.draw(app).clear(app);
        assert!(focus.is_focused(window) && focus.is_rendered(window));
    });
    let bounds = cx.debug_bounds(selector).expect("rendered Workbook choice");
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    let key = gpui::Keystroke::parse("space").unwrap();
    old_state(cx);
    for is_held in [false, true] {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: key.clone(),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        old_state(cx);
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_excel_read_v1_mounts_in_library_and_picker_with_exact_four_inert_fields(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    const EXCEL_READ_FILE_ID: &str = lensweft_editor::EXCEL_READ_FILE_ID;

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let seed = json!({
        "schema_version":1, "workflow_id":"factory_excel", "name":"Factory Excel", "revision":3,
        "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"workbook_input","name":"Same","type":"FilePath","scope":"input"},
            {"id":"workbook_wrong_scope","name":"Same","type":"FilePath","scope":"local"},
            {"id":"declared_sheet","name":"Same","type":"Text","scope":"input"},
            {"id":"sheet_wrong_scope","name":"Same","type":"Text","scope":"local"},
            {"id":"table_local","name":"Rows","type":"DataTable","scope":"local"},
            {"id":"table_output","name":"Rows","type":"DataTable","scope":"output"},
            {"id":"table_input","name":"Rows","type":"DataTable","scope":"input"}
        ],
        "body":[]
    });
    let reveal = |cx: &mut VisualTestContext, index: usize| {
        cx.update(|window, app| {
            let focus = binding_form(studio.read(app)).rows[index].focus.clone();
            window.focus(&focus, app);
            binding_form(studio.read(app)).reveal_focus(window, app);
        });
        cx.run_until_parked();
    };
    for (locale, explicit_empty) in [(Locale::En, false), (Locale::Vi, true)] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("expected a synthetic editable v1 workflow")
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Factory Excel",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        if locale == Locale::En {
            studio.update_in(cx, |s, window, app| {
                if !s.show_panel(Panel::Actions, window) {
                    s.toggle_panel(Panel::Actions, window, app);
                }
                window.focus(&s.library_search.focus_handle(app), app);
            });
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("Read Excel file");
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("library-excel.read_file").is_some(),
                "signed Excel Read v1 is absent from Library"
            );
            click(cx, "library-excel.read_file");
        } else {
            cx.simulate_keystrokes("a");
            cx.simulate_input("excel.read_file@1");
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("picker-excel.read_file").is_some(),
                "signed Excel Read v1 is absent from Picker"
            );
            click(cx, "picker-excel.read_file");
        }
        assert!(cx.debug_bounds("excel-read-file-authoring-only").is_some());
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            assert_eq!((form.entry.id, form.entry.version), (EXCEL_READ_FILE_ID, 1));
            let [path, sheet, range, table] = form.rows.as_slice() else {
                panic!("the actual Excel form must contain its four canonical rows")
            };
            assert_eq!(
                [path, sheet, range, table].map(|row| row.field.key),
                ["path", "sheet", "range", "table"]
            );
            assert!(path.literal().is_some() && sheet.literal().is_some());
            assert_eq!(
                path.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["workbook_input"]
            );
            assert_eq!(
                sheet
                    .choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["declared_sheet"]
            );
            assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
            assert!(!form.editing());
            assert!(range.literal().is_none());
            assert_eq!(
                table
                    .choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["table_local", "table_output"]
            );
            assert!(table.new_local.is_none());
        });
        click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::PathRequired))
        );
        assert_eq!(snapshot(&studio, cx), before);
        let opaque_path = "  inert/Đu\u{301}ng\tZ\n.xlsx  ";
        cx.simulate_input(opaque_path);
        click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::Source("Enter a worksheet.", "Nhập tên trang tính.")))
        );
        cx.simulate_input("  Đơn hàng ");
        if explicit_empty {
            for (index, mode, variable) in [
                (0, "ea-text-mode-0", "ea-text-variable-0"),
                (1, "ea-text-mode-1", "ea-text-variable-1"),
            ] {
                reveal(cx, index);
                click(cx, mode);
                cx.update(|window, app| {
                    let focus = binding_form(studio.read(app)).rows[index]
                        .variable_focus()
                        .unwrap()
                        .clone();
                    window.focus(&focus, app);
                    binding_form(studio.read(app)).reveal_focus(window, app);
                });
                cx.run_until_parked();
                click(cx, variable);
            }
            reveal(cx, 2);
            let focus = studio.read_with(cx, |s, _| binding_form(s).rows[2].focus.clone());
            release_excel_read_choice(cx, &focus, "ea-text-mode-2", |cx| {
                studio.read_with(cx, |s, _| {
                    let row = &binding_form(s).rows[2];
                    assert!(
                        row.text_modes
                            .as_ref()
                            .is_some_and(|mode| mode.mode == TextMode::Unset)
                    );
                    assert!(row.literal().is_none());
                });
            });
            studio.read_with(cx, |s, app| {
                let row = &binding_form(s).rows[2];
                assert!(
                    row.text_modes
                        .as_ref()
                        .is_some_and(|mode| mode.mode == TextMode::Value)
                );
                assert_eq!(row.literal().unwrap().read(app).value(), "");
            });
        }
        reveal(cx, 3);
        click(cx, "excel-read-file-insert-destination");
        click(cx, "excel-read-file-insert-destination");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                binding_form(s).rows[3].selected().unwrap().0.as_str(),
                "table_output"
            );
        });
        click(cx, "commit-insert");
        let (after, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        assert_eq!(after["variables"], seed["variables"]);
        let step = &after["body"][0];
        assert_eq!(step["action"], EXCEL_READ_FILE_ID);
        assert_eq!(step["version"], 1);
        if explicit_empty {
            assert_eq!(
                step["inputs"]["path"],
                json!({"kind":"variable","id":"workbook_input"})
            );
            assert_eq!(
                step["inputs"]["sheet"],
                json!({"kind":"variable","id":"declared_sheet"})
            );
        } else {
            assert_eq!(step["inputs"]["path"]["value"]["value"], opaque_path);
            assert_eq!(step["inputs"]["sheet"]["value"]["value"], "  Đơn hàng ");
        }
        assert_eq!(
            step["inputs"].get("range").cloned(),
            explicit_empty.then(|| json!({"kind":"literal","value":{"type":"Text","value":""}}))
        );
        assert_eq!(step["outputs"]["table"], "table_output");
        studio.read_with(cx, |s, _| {
            assert!(s.picker.is_none());
            let d = s.document.editable().unwrap();
            let bytes = d.workflow_bytes();
            let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
                panic!("actual Excel draft must reopen")
            };
            assert_eq!(reopened.to_bytes().unwrap(), bytes);
            let Some(Node::Action { action, .. }) = d.selected_node() else {
                panic!("expected the authored action to be selected")
            };
            assert!(crate::catalog::binding_entry(action).is_none());
            assert!(!crate::studio::portable_draft::eligible(d.document()));
            assert!(!crate::studio::portable_split_draft::eligible(d.document()));
            assert_eq!(
                lensweft_catalog::availability(EXCEL_READ_FILE_ID, Some(1)),
                lensweft_catalog::Availability::Unsupported
            );
        });
        assert!(cx.debug_bounds("csv-test-step").is_none());
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undo, depth) = snapshot(&studio, cx);
        let mut expected = seed.clone();
        expected["revision"] = undo["revision"].clone();
        assert_eq!((undo, depth), (expected, 0));
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[test]
fn factory_excel_read_v1_preserves_the_existing_exact_csv_leaf() {
    let identity = action("excel.read_file", 1);
    let canonical = lensweft_editor::excel_read_file_v1_fields().unwrap();
    assert_eq!(
        directed(&canonical),
        [
            (&FieldRole::Input, "path"),
            (&FieldRole::Input, "sheet"),
            (&FieldRole::Input, "range"),
            (&FieldRole::Output, "table"),
        ]
    );
    let filter = crate::catalog::Filter {
        locale: Locale::Vi,
        group: None,
    };
    let csv = filter.results("Excel và CSV / Đọc CSV");
    assert!(matches!(csv.as_slice(), [entry] if entry.id=="csv.read"));
    let results = filter.results("excel.read_file@1");
    let [entry] = results.as_slice() else {
        panic!("exact native Excel v1 offer missing");
    };
    assert_eq!(
        present(identity).unwrap().authoring,
        crate::catalog::action_factory::CatalogAuthoring::BindingFormInsertOnly
    );
    let fields = form_fields(entry, FormMode::Insert).unwrap();
    assert_eq!(fields.len(), 4);
    assert!(
        fields
            .iter()
            .zip(canonical)
            .all(|(a, b)| std::ptr::eq(*a, b))
    );
    assert!(form_fields(entry, FormMode::Single(canonical[3])).is_none());
    assert!(form_fields(entry, FormMode::All).is_none());
    assert!(filter.results("excel.read_file@2").is_empty());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_excel_read_v1_missing_destination_has_real_alert_and_no_inline_local(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let seed = json!({
        "schema_version":1,"workflow_id":"excel_declared_gate","name":"Inert","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
        "variables":[
            {"id":"table_input","name":"Rows","type":"DataTable","scope":"input"},
            {"id":"record_out","name":"Rows","type":"Record","scope":"output"}
        ]
    });
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
    else {
        panic!("synthetic editable workflow");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Inert",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
    });
    cx.run_until_parked();
    let before = snapshot(&studio, cx);
    cx.simulate_keystrokes("a");
    cx.simulate_input("excel.read_file@1");
    cx.run_until_parked();
    click(cx, "picker-excel.read_file");
    let expected = "No writable DataTable destination";
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert!(picker.searching());
        assert_eq!(picker.error, Some(expected));
    });
    cx.update(|window, _| {
        let tree: Value = serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
        let alert_id = format!("{:?}", gpui::ElementId::from("picker-error"));
        assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
            node["element_id"].as_str() == Some(alert_id.as_str())
                && node["aria"]["role"] == "Alert"
                && node["aria"]["label"] == expected
        }));
    });
    assert!(cx.debug_bounds("commit-insert").is_none());
    assert!(cx.debug_bounds("excel-read-file-authoring-only").is_none());
    assert_eq!(snapshot(&studio, cx), before);
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_replace_find_refuses_release_from_retired_query_but_applies_fresh_exact_id_in_memory(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = setup(cx);
    cx.update(|w, _| w.activate_window());
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
    };
    let seed = json!({
        "schema_version":1,"workflow_id":"replace_find_query_paint","name":"Synthetic Replace",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"find_a","name":"Tìm kiếm","scope":"input","type":"Text"},
            {"id":"find_b","name":"Tìm kiếm","scope":"input","type":"Text"},
            {"id":"non_input","name":"Tìm kiếm","scope":"local","type":"Text"},
            {"id":"result","name":"Result","scope":"output","type":"Text"}
        ],
        "body":[{
            "id":"replace","kind":"action","action":"text.replace","version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"  Source e\u{301}  "}},
                "from":{"kind":"variable","id":"find_a"},
                "to":{"kind":"literal","value":{"type":"Text","value":""}}
            },
            "outputs":{"text":"result"}
        }]
    });
    let install = |cx: &mut VisualTestContext, raw: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(raw).unwrap() else {
            panic!("canonical saved Replace is editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic Replace",
                w,
                c,
            );
        });
        draw(cx);
        select(cx, 0);
    };
    install(cx, &serde_json::to_vec(&seed).unwrap());
    let before = snapshot(&studio, cx);
    let opener = "file-edit-1";
    click(cx, opener);
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    let query = cx.update(|w, app| {
        let s = studio.read(app);
        let form = binding_form(s);
        assert!(form.destination_filter_current(s));
        let filter = form.destination_filter.as_ref().unwrap();
        assert!(filter.target == SavedFilterTarget::ReplaceFind);
        assert!(filter.input.focus_handle(app).is_focused(w));
        filter.input.clone()
    });
    cx.simulate_input("find_b");
    cx.simulate_keystrokes("tab");
    draw(cx);
    let selector = "binding-source-match-find_b";
    let center = cx
        .debug_bounds(selector)
        .expect("current exact Find match")
        .center();
    let member = |cx: &mut VisualTestContext, raw_query: &str| {
        assert!(
            cx.debug_bounds(selector)
                .expect("same exact result is painted")
                .contains(&center)
        );
        cx.update(|_, app| {
            let s = studio.read(app);
            let form = binding_form(s);
            assert!(form.destination_filter_current(s));
            assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one directed saved Find field");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "from")]);
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(
                form.scroll.bounds().contains(&center) && filter.scroll.bounds().contains(&center)
            );
            assert_eq!(filter.input.read(app).value(), raw_query);
            let visible = filter.visible_indices(row, app);
            let [only] = visible.as_slice() else {
                panic!("one exact match survives each query");
            };
            assert_eq!(row.choices[*only].0.as_str(), "find_b");
        });
    };
    let selected = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            binding_form(s).rows[0].selected().unwrap().0.clone()
        })
    };
    member(cx, "find_b");
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    });
    assert_eq!(selected(cx).as_str(), "find_a");
    // Like the existing JSON witness: let the native input callback edit and
    // return to the same spelling while the result remains under the pointer.
    // Final text, result ID, geometry, revision, action and session all match.
    for raw_query in ["FIND_B", "find_b"] {
        studio.update_in(cx, |_, w, c| {
            query.update(c, |field, c| {
                let len = field.value().encode_utf16().count();
                field.replace_text_in_range(Some(0..len), raw_query, w, c);
            });
        });
        draw(cx);
        member(cx, raw_query);
    }
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
    });
    draw(cx);
    assert_eq!(
        selected(cx).as_str(),
        "find_a",
        "retired saved Find query press must not stage a surviving result",
    );
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, selector);
    assert_eq!(selected(cx).as_str(), "find_b");
    assert_eq!(snapshot(&studio, cx), before, "fresh click stages only");
    click(cx, "commit-insert");
    let mut saved = before.0.clone();
    saved["revision"] = json!(8);
    saved["body"][0]["inputs"]["from"]["id"] = json!("find_b");
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
    let encode = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let bytes = encode(cx);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    let mut original = before.0;
    original["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (original, 0));

    install(cx, &bytes);
    assert_eq!(encode(cx), bytes);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, opener);
    assert_eq!(selected(cx).as_str(), "find_b");
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_excel_read_worksheet_search_stages_only_existing_text_inputs(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let literal = "  Sổ cái  ";
    let mut variables = (0..12)
        .map(|i| {
            json!({
                "id":format!("sheet_{i:02}"), "name":"Tên trang",
                "type":"Text", "scope":"input"
            })
        })
        .collect::<Vec<_>>();
    variables.extend([
        json!({"id":"path","name":"Workbook","type":"FilePath","scope":"input"}),
        json!({"id":"wrong_local","name":"Tên trang","type":"Text","scope":"local"}),
        json!({"id":"wrong_output","name":"Tên trang","type":"Text","scope":"output"}),
        json!({"id":"wrong_type","name":"Tên trang","type":"Record","scope":"input"}),
        json!({"id":"table","name":"Destination","type":"DataTable","scope":"output"}),
    ]);
    let wire = json!({
        "schema_version":1,"workflow_id":"excel_saved_sheet_filter","name":"Inert Excel Read",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":variables,
        "body":[{"kind":"action","id":"read","action":"excel.read_file","version":1,
            "inputs":{"path":{"kind":"variable","id":"path"},
                      "sheet":{"kind":"literal","value":{"type":"Text","value":literal}},
                      "range":{"kind":"literal","value":{"type":"Text","value":"\t\r\n"}}},
            "outputs":{"table":"table"}}]
    });
    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("exact synthetic workbook authoring draft");
        };
        cx.simulate_resize(size(px(1320.), px(960.)));
        cx.update(|w, _| w.activate_window());
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Saved workbook Worksheet",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);
        let open = |cx: &mut VisualTestContext| {
            click(cx, "edit-excel-read-worksheet");
            studio.read_with(cx, |s, c| {
                let form = binding_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("one exact saved Worksheet Single");
                };
                let [_, canonical, _, _] = lensweft_editor::excel_read_file_v1_fields().unwrap();
                assert!(form.editing() && std::ptr::eq(row.field, canonical));
                assert_eq!(row.literal().unwrap().read(c).value(), literal);
                assert!(row.new_local.is_none());
                let ids = (0..12).map(|i| format!("sheet_{i:02}")).collect::<Vec<_>>();
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ids.iter().map(String::as_str).collect::<Vec<_>>()
                );
            });
            assert!(cx.debug_bounds("binding-source-filter").is_none());
            click(cx, "ea-text-mode-0");
            studio.read_with(cx, |s, _| {
                let [row] = binding_form(s).rows.as_slice() else {
                    unreachable!()
                };
                assert!(row.variable_focus().is_some());
                assert!(row.selected().is_none());
            });
        };
        let query = |cx: &mut VisualTestContext, text: &str| {
            assert!(
                cx.debug_bounds("binding-source-filter").is_some(),
                "saved Worksheet Variable mode needs the current live Workflow Input search"
            );
            studio.update_in(cx, |s, w, c| {
                let form = binding_form(s);
                let focus = form
                    .destination_filter
                    .as_ref()
                    .unwrap()
                    .input
                    .focus_handle(c);
                w.focus(&focus, c);
                form.reveal_focus(w, c);
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(text);
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        };
        let selected = |cx: &mut VisualTestContext, expected: Option<&str>| {
            studio.read_with(cx, |s, _| {
                let [row] = binding_form(s).rows.as_slice() else {
                    unreachable!()
                };
                assert_eq!(row.selected().map(|(id, _)| id.as_str()), expected);
            });
        };
        let match_id = "binding-source-match-sheet_11";

        open(cx);
        for decoy in ["wrong_local", "wrong_output", "wrong_type", "path"] {
            query(cx, decoy);
            assert!(cx.debug_bounds("binding-source-filter-empty").is_some());
            assert!(cx.debug_bounds(match_id).is_none());
            selected(cx, None);
            assert_eq!(snapshot(&studio, cx), before);
        }
        query(cx, "sheet_11");
        assert!(cx.debug_bounds("binding-source-match-sheet_10").is_none());
        selected(cx, None); // Enter in the search input never stages or commits.
        click(cx, match_id);
        selected(cx, Some("sheet_11"));
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "ea-text-mode-0");
        studio.read_with(cx, |s, c| {
            let [row] = binding_form(s).rows.as_slice() else {
                unreachable!()
            };
            assert_eq!(row.literal().unwrap().read(c).value(), literal);
        });
        assert!(cx.debug_bounds("binding-source-filter").is_none());
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);

        open(cx);
        query(cx, "sheet_11");
        click(cx, match_id);
        selected(cx, Some("sheet_11"));
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["sheet"] = json!({"kind":"variable","id":"sheet_11"});
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
        let raw = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&raw).unwrap() else {
            panic!("exact draft reopens without a workbook");
        };
        assert_eq!(reopened.to_bytes().unwrap(), raw);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut restored = before.0;
        restored["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (restored, before.1));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_excel_read_file_path_edits_only_existing_literal_or_workflow_input(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    for (locale, use_variable) in [(Locale::En, false), (Locale::Vi, true)] {
        let original = "  opaque/Đơn hàng.xlsx  ";
        let updated = "  opaque/Kê\u{301} toán mới.xlsx  ";
        let literal =
            |value: &str| json!({"kind":"literal","value":{"type":"FilePath","value":value}});
        let variable = |id: &str| json!({"kind":"variable","id":id});
        let mut seed = json!({
            "schema_version":1,"workflow_id":"excel_saved_path","name":"Workbook configuration",
            "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"path_first","name":"Same","type":"FilePath","scope":"input"},
                {"id":"path_last","name":"Same","type":"FilePath","scope":"input"},
                {"id":"private_path","name":"Same","type":"FilePath","scope":"local"},
                {"id":"result_path","name":"Same","type":"FilePath","scope":"output"},
                {"id":"text_path","name":"Same","type":"Text","scope":"input"},
                {"id":"table","name":"Rows","type":"DataTable","scope":"output"}
            ],
            "body":[{"id":"read","kind":"action","action":"excel.read_file","version":1,
                "inputs":{
                    "path": if use_variable {variable("path_last")} else {literal(original)},
                    "sheet":{"kind":"literal","value":{"type":"Text","value":"  Sổ cái · nguyên  "}}
                },
                "outputs":{"table":"table"}}]
        });
        if use_variable {
            seed["body"][0]["inputs"]["range"] =
                json!({"kind":"literal","value":{"type":"Text","value":""}});
        }
        let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("expected an editable workbook-configuration draft");
        };
        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(draft))),
                "Workbook configuration",
                w,
                app,
            );
        });
        select(cx, 0);
        assert!(
            cx.debug_bounds("excel-read-saved-table-declaration")
                .is_some()
        );
        assert!(cx.debug_bounds("edit-excel-read-worksheet").is_some());
        assert!(cx.debug_bounds("edit-excel-read-range").is_some());
        assert!(cx.debug_bounds("file-edit-3").is_none());
        cx.update(|window, app| {
            window.refresh();
            window.draw(app).clear(app);
            let ax = window
                .debug_a11y_tree_json()
                .expect("current accessibility tree");
            assert!(!ax.contains("Đơn hàng.xlsx"));
            assert!(!ax.contains("Sổ cái"));
        });
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        assert!(cx.debug_bounds("csv-test-step").is_none());
        let before = snapshot(&studio, cx);
        let open = |cx: &mut VisualTestContext| {
            click(cx, "excel-read-file-saved-path");
            studio.read_with(cx, |s, app| {
                let form = binding_form(s);
                assert!(form.editing());
                let [row] = form.rows.as_slice() else {
                    panic!("only the canonical Excel FilePath Single");
                };
                assert_eq!(
                    (&row.field.role, row.field.key, &row.field.ty),
                    (&FieldRole::Input, "path", &FieldType::FilePath)
                );
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["path_first", "path_last"]
                );
                assert_ne!(row.choices[0].1, row.choices[1].1);
                assert!(row.new_local.is_none());
                if use_variable {
                    assert_eq!(row.selected().unwrap().0.as_str(), "path_last");
                    assert!(row.literal().is_none());
                } else {
                    assert_eq!(row.literal().unwrap().read(app).value(), original);
                }
            });
        };
        let set_literal = |cx: &mut VisualTestContext, value: &str| {
            studio.update_in(cx, |s, w, app| {
                let form = binding_form(s);
                let focus = form.rows[0].literal().unwrap().focus_handle(app);
                w.focus(&focus, app);
                binding_form(s).reveal_focus(w, app);
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(value);
            cx.run_until_parked();
        };
        open(cx);
        if use_variable {
            click(cx, "ea-text-mode-0");
        }
        set_literal(cx, "  ");
        let retry_focus = studio.read_with(cx, |s, app| {
            binding_form(s).rows[0].literal().unwrap().focus_handle(app)
        });
        click(cx, "commit-insert");
        cx.update(|window, _| assert!(retry_focus.is_focused(window)));
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::PathRequired))
            );
        });
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);
        open(cx);
        click(cx, "ea-text-mode-0");
        let binding = if use_variable {
            set_literal(cx, updated);
            literal(updated)
        } else {
            studio.update_in(cx, |s, w, app| {
                let form = binding_form(s);
                let focus = form.rows[0].variable_focus().unwrap().clone();
                w.focus(&focus, app);
                binding_form(s).reveal_focus(w, app);
            });
            cx.run_until_parked();
            click(cx, "ea-text-variable-0");
            click(cx, "ea-text-variable-0");
            variable("path_last")
        };
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");
        let mut expected = before.0.clone();
        expected["revision"] = json!(8);
        expected["body"][0]["inputs"]["path"] = binding;
        assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("reopen inert workbook draft, not a workbook");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert_eq!(
            lensweft_catalog::availability("excel.read_file", Some(1)),
            lensweft_catalog::Availability::Unsupported
        );
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (undone, before.1));
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_excel_read_table_filters_existing_destinations_without_reading_a_workbook(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let seed = json!({
        "schema_version":1,"workflow_id":"excel_table_search","name":"Workbook settings",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"file","name":"Workbook","type":"FilePath","scope":"input"},
            {"id":"table_current","name":"Dữ liệu","type":"DataTable","scope":"local"},
            {"id":"table_other","name":"Dữ liệu","type":"DataTable","scope":"local"},
            {"id":"table_target","name":"Dữ liệu","type":"DataTable","scope":"output"},
            {"id":"table_input","name":"Dữ liệu","type":"DataTable","scope":"input"},
            {"id":"wrong_scalar","name":"Dữ liệu","type":"Record","scope":"output"}
        ],
        "body":[{"kind":"action","id":"read","action":"excel.read_file","version":1,
            "inputs":{"path":{"kind":"variable","id":"file"},
                      "sheet":{"kind":"literal","value":{"type":"Text","value":"  Sổ cái "}},
                      "range":{"kind":"literal","value":{"type":"Text","value":""}}},
            "outputs":{"table":"table_current"}}]
    });
    let load = |cx: &mut VisualTestContext, seed: &Value| {
        let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(seed).unwrap()).unwrap()
        else {
            panic!("existing exact inert workbook configuration");
        };
        studio.update_in(cx, |s, w, app| {
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(draft))),
                "Workbook settings",
                w,
                app,
            );
        });
        select(cx, 0);
    };
    load(cx, &seed);
    assert!(
        cx.debug_bounds("excel-read-saved-table-declaration")
            .is_some()
    );
    assert!(cx.debug_bounds("edit-all-fields").is_none());
    let before = snapshot(&studio, cx);
    let selected = |cx: &mut VisualTestContext, wanted: &str| {
        studio.read_with(cx, |s, _| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("existing saved Table Single only");
            };
            assert_eq!(
                (&row.field.role, row.field.key, &row.field.ty),
                (&FieldRole::Output, "table", &FieldType::DataTable)
            );
            assert!(row.literal().is_none() && row.new_local.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["table_current", "table_other", "table_target"]
            );
            assert_ne!(row.choices[0].1, row.choices[1].1);
            assert_eq!(row.selected().unwrap().0.as_str(), wanted);
        });
    };
    let search = |cx: &mut VisualTestContext, value: &str| {
        click(cx, "edit-excel-read-destination");
        selected(cx, "table_current");
        assert!(
            cx.debug_bounds("binding-destination-filter").is_some(),
            "existing saved Excel Table needs an exact direct search"
        );
        let focus = studio.read_with(cx, |s, app| {
            binding_form(s)
                .destination_filter
                .as_ref()
                .unwrap()
                .input
                .focus_handle(app)
        });
        cx.update(|w, app| w.focus(&focus, app));
        cx.simulate_input(value);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        selected(cx, "table_current");
        assert_eq!(snapshot(&studio, cx), before);
    };
    let hit = "binding-destination-match-table_target";
    search(cx, "du lieu");
    for id in [
        "binding-destination-match-table_current",
        "binding-destination-match-table_other",
        hit,
    ] {
        assert!(cx.debug_bounds(id).is_some(), "missing {id}");
    }
    for id in [
        "binding-destination-match-table_input",
        "binding-destination-match-wrong_scalar",
    ] {
        assert!(cx.debug_bounds(id).is_none(), "wrong direction/type {id}");
    }
    let a11y = cx.update(|window, app| {
        window.refresh();
        window.draw(app).clear(app);
        window.debug_a11y_tree_json().expect("live accessibility")
    });
    assert!(a11y.contains("Dữ liệu · table_target"));
    assert!(a11y.contains(Locale::Vi.label(Msg::BindingOutput)));
    click(cx, hit);
    selected(cx, "table_target");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    // A held result must not stage after the same id/geometry paints for a
    // distinct query generation, even when the exact match remains visible.
    search(cx, "table_target");
    let query = studio.read_with(cx, |s, _| {
        binding_form(s)
            .destination_filter
            .as_ref()
            .unwrap()
            .input
            .clone()
    });
    cx.simulate_keystrokes("tab");
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|window, app| {
                window.simulate_next_frame(app);
                window.refresh();
                window.draw(app).clear(app);
            });
        }
    };
    draw(cx);
    let pos = cx.debug_bounds(hit).expect("exact stable result").center();
    assert!(
        cx.debug_bounds("binding-destination-match-table_other")
            .is_none()
    );
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: pos,
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    });
    selected(cx, "table_current");
    for value in ["TABLE_TARGET", "table_target"] {
        studio.update_in(cx, |_, w, c| {
            query.update(c, |q, c| {
                let len = q.value().encode_utf16().count();
                q.replace_text_in_range(Some(0..len), value, w, c);
            });
        });
        draw(cx);
        assert!(
            cx.debug_bounds(hit)
                .expect("matching after repaint")
                .contains(&pos)
        );
    }
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: pos,
        modifiers: Default::default(),
        click_count: 1,
    });
    draw(cx);
    selected(cx, "table_current");
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, hit);
    selected(cx, "table_target");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let mut expected = before.0.clone();
    expected["revision"] = json!(8);
    expected["body"][0]["outputs"]["table"] = json!("table_target");
    assert_eq!(snapshot(&studio, cx), (expected.clone(), before.1 + 1));
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("the saved draft reopens without a workbook");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut restored = before.0;
    restored["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (restored, before.1));

    let mut singleton = seed;
    singleton["variables"]
        .as_array_mut()
        .unwrap()
        .retain(|declaration| {
            declaration["id"] != "table_other" && declaration["id"] != "table_target"
        });
    load(cx, &singleton);
    assert!(
        cx.debug_bounds("excel-read-saved-table-declaration")
            .is_some()
    );
    assert!(cx.debug_bounds("edit-excel-read-destination").is_none());
    assert!(cx.debug_bounds("binding-destination-filter").is_none());
    assert_eq!(
        lensweft_catalog::availability("excel.read_file", Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[gpui::test]
fn saved_date_format_pattern_edits_only_pattern_and_keeps_locale_unset(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let wire = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"saved_date_format_pattern","name":"Synthetic",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"date_text","name":"Date text","type":"Text","scope":"output"}],
        "body":[{"id":"step","kind":"action","action":"date.format","version":1,
            "inputs":{
                "value":{"kind":"literal","value":{"type":"Date","value":"2024-02-29"}},
                "format":{"kind":"literal","value":{"type":"Text","value":"yyyy"}}
            },"outputs":{"text":"date_text"}}]
    }))
    .unwrap();
    let OpenedWorkflow::Editable(workflow) = decode(&wire).unwrap() else {
        panic!("editable saved Date Format fixture");
    };
    let (studio, cx) = setup(cx);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Date Format",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    let baseline = snapshot(&studio, cx);
    let stage = |cx: &mut VisualTestContext, pattern: &str| {
        click(cx, "edit-date-format-pattern");
        studio.update_in(cx, |s, window, app| {
            let form = binding_form(s);
            assert_eq!((form.entry.id, form.entry.version), ("date.format", 1));
            assert_eq!(form.rows.len(), 1);
            assert_eq!(form.rows[0].field.key, "format");
            let input = form.rows[0].literal().unwrap().clone();
            window.focus(&input.focus_handle(app), app);
            form.reveal_focus(window, app);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(pattern);
        cx.run_until_parked();
    };
    stage(cx, "yyyy-MM");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), baseline);

    stage(cx, "yyyy-MM-dd");
    click(cx, "commit-insert");
    let mut edited = baseline.0.clone();
    edited["revision"] = json!(8);
    edited["body"][0]["inputs"]["format"]["value"]["value"] = json!("yyyy-MM-dd");
    assert_eq!(snapshot(&studio, cx), (edited, 1));
    cx.update(|w, c| {
        let focus = &studio.read(c).file_focus[1];
        assert!(focus.is_rendered(w) && focus.is_focused(w));
    });

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut original = baseline.0;
    original["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (original, 0));
}

#[gpui::test]
fn saved_date_format_value_uses_exact_literal_date_and_refuses_invalid_calendar_date(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let wire = serde_json::to_vec(&json!({
        "schema_version":1,"workflow_id":"saved_date_format_value","name":"Synthetic",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"date_text","name":"Date text","type":"Text","scope":"output"}],
        "body":[{"id":"step","kind":"action","action":"date.format","version":1,
            "inputs":{
                "value":{"kind":"literal","value":{"type":"Date","value":"2024-02-29"}},
                "format":{"kind":"literal","value":{"type":"Text","value":"yyyy"}}
            },"outputs":{"text":"date_text"}}]
    }))
    .unwrap();
    let OpenedWorkflow::Editable(workflow) = decode(&wire).unwrap() else {
        panic!("editable saved Date Format fixture");
    };
    let (studio, cx) = setup(cx);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Date Format",
            w,
            c,
        );
    });
    cx.run_until_parked();
    select(cx, 0);
    let baseline = snapshot(&studio, cx);
    let stage = |cx: &mut VisualTestContext, pattern: &str| {
        click(cx, "edit-date-format-value");
        studio.update_in(cx, |s, window, app| {
            let form = binding_form(s);
            assert_eq!((form.entry.id, form.entry.version), ("date.format", 1));
            assert_eq!(form.rows.len(), 1);
            assert_eq!(form.rows[0].field.key, "value");
            assert!(form.rows[0].choices.is_empty());
            let input = form.rows[0].literal().unwrap().clone();
            window.focus(&input.focus_handle(app), app);
            form.reveal_focus(window, app);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(pattern);
        cx.run_until_parked();
    };
    stage(cx, "2023-02-29");
    click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    assert_eq!(snapshot(&studio, cx), baseline);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), baseline);

    stage(cx, "2028-02-29");
    click(cx, "commit-insert");
    let mut edited = baseline.0.clone();
    edited["revision"] = json!(8);
    edited["body"][0]["inputs"]["value"]["value"]["value"] = json!("2028-02-29");
    assert_eq!(snapshot(&studio, cx), (edited, 1));
    cx.update(|w, c| {
        let focus = &studio.read(c).file_focus[0];
        assert!(focus.is_rendered(w) && focus.is_focused(w));
    });

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let mut original = baseline.0;
    original["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (original, 0));
}

#[cfg(debug_assertions)]
fn saved_csv_read_optional_presence_fixture(
    cx: &mut TestAppContext,
    option: &'static str,
    opener: &'static str,
    locale: Locale,
    preserve_imported: bool,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    let literal = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
    let reference = |value: &str| json!({"kind":"variable","id":value});
    let mut seed = json!({
        "schema_version":1,"workflow_id":"csv_optional_presence","name":"CSV options",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"csv_path","name":"Declared source","type":"FilePath","scope":"input"},
            {"id":"text_a","name":"Same","type":"Text","scope":"input"},
            {"id":"text_b","name":"Same","type":"Text","scope":"input"},
            {"id":"wrong_scope","name":"Same","type":"Text","scope":"local"},
            {"id":"rows","name":"Existing rows","type":"DataTable","scope":"output"}
        ],
        "body":[{"kind":"action","id":"read","action":"csv.read","version":1,
            "inputs":{"path":reference("csv_path"),
                      "delimiter":literal("\t"),
                      "encoding":literal("utf-8")},
            "outputs":{"table":"rows"}}]
    });
    assert!(
        seed["body"][0]["inputs"]
            .as_object_mut()
            .unwrap()
            .remove(option)
            .is_some()
    );
    let cases = if preserve_imported {
        vec![(Some(literal("")), false)]
    } else {
        vec![(None, false), (Some(reference("text_b")), true)]
    };
    for (prior, deliberate_clear) in cases {
        let mut imported = seed.clone();
        if let Some(value) = &prior {
            imported["body"][0]["inputs"][option] = value.clone();
        }
        let OpenedWorkflow::Editable(mut workflow) =
            decode(&serde_json::to_vec(&imported).unwrap()).unwrap()
        else {
            panic!("the existing inert CSV binding must load as editable");
        };
        let initial_wire = workflow.to_bytes().unwrap();
        let original_history = workflow.editor().history_state();
        assert_eq!(
            serde_json::from_slice::<Value>(&initial_wire).unwrap(),
            imported,
            "the real Editor must preserve literal presence during decode and encode"
        );

        if preserve_imported {
            workflow
                .dispatch(lensweft_editor::Command::SetBinding {
                    workflow: Id::new("csv_optional_presence").unwrap(),
                    revision: 7,
                    node_id: Id::new("read").unwrap(),
                    binding: Binding::Field {
                        action: "csv.read".into(),
                        version: 1,
                        change: Change::Input {
                            key: option.into(),
                            value: Some(Input::Text(String::new())),
                        },
                    },
                })
                .expect("keeping the exact already-authored empty Text is a valid Editor no-op");
            assert_eq!(workflow.to_bytes().unwrap(), initial_wire);
            assert_eq!(workflow.editor().history_state(), original_history);
            assert_eq!(workflow.editor().undo_depth(), 0);
        }

        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "CSV options",
                w,
                app,
            );
        });
        select(cx, 0);
        let before = snapshot(&studio, cx);
        assert_eq!((&before.0, before.1), (&imported, 0));
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        click(cx, opener);
        studio.read_with(cx, |s, app| {
            let form = binding_form(s);
            let [row] = form.rows.as_slice() else {
                panic!("one exact saved optional field");
            };
            assert!(form.editing());
            assert_eq!((form.entry.id, form.entry.version), ("csv.read", 1));
            assert_eq!(
                (
                    &row.field.role,
                    row.field.key,
                    &row.field.ty,
                    row.field.required
                ),
                (&FieldRole::Input, option, &FieldType::Text, false)
            );
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["text_a", "text_b"]
            );
            assert!(row.new_local.is_none());
            if deliberate_clear {
                assert_eq!(row.selected().unwrap().0.as_str(), "text_b");
                assert!(row.literal().is_none());
            } else {
                assert!(row.selected().is_none());
                assert_eq!(
                    row.literal()
                        .expect("existing blank field")
                        .read(app)
                        .value(),
                    ""
                );
            }
        });

        if deliberate_clear {
            // Exercise the established CSV saved Single Value/empty position
            // after an explicit reference. This is deliberately different
            // from making no gesture on an imported already-empty literal.
            focus_csv_write_row(&studio, cx, 0);
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
            studio.read_with(cx, |s, app| {
                let row = &binding_form(s).rows[0];
                assert!(row.selected().is_none());
                assert_eq!(
                    row.literal().expect("deliberate blank").read(app).value(),
                    ""
                );
            });
        }
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "no staging writes before Apply"
        );
        click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            assert!(s.picker.is_none(), "actual saved option Apply must succeed");
        });

        let (after, depth) = snapshot(&studio, cx);
        let mut expected = imported.clone();
        if deliberate_clear {
            expected["revision"] = json!(8);
            expected["body"][0]["inputs"]
                .as_object_mut()
                .unwrap()
                .remove(option);
        }
        assert_eq!(
            after["body"][0]["inputs"].get(option),
            expected["body"][0]["inputs"].get(option),
            "untouched present-empty is not absent; only a deliberate clear should omit {option}"
        );
        assert_eq!((after, depth), (expected, usize::from(deliberate_clear)));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("saved CSV authoring remains editable");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        if deliberate_clear {
            cx.simulate_keystrokes("ctrl-z");
            cx.run_until_parked();
            imported["revision"] = json!(9);
            assert_eq!(snapshot(&studio, cx), (imported, 0));
        } else {
            assert_eq!(bytes, initial_wire);
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.document.editable().unwrap().editor().history_state(),
                    original_history
                );
            });
        }
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_read_present_empty_encoding_untouched_apply_is_a_noop(cx: &mut TestAppContext) {
    saved_csv_read_optional_presence_fixture(cx, "encoding", "file-edit-2", Locale::Vi, true);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_read_present_empty_delimiter_untouched_apply_is_a_noop(cx: &mut TestAppContext) {
    saved_csv_read_optional_presence_fixture(cx, "delimiter", "file-edit-1", Locale::En, true);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_read_present_empty_encoding_controls_keep_omission_and_deliberate_clear(
    cx: &mut TestAppContext,
) {
    saved_csv_read_optional_presence_fixture(cx, "encoding", "file-edit-2", Locale::Vi, false);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_csv_read_present_empty_delimiter_controls_keep_omission_and_deliberate_clear(
    cx: &mut TestAppContext,
) {
    saved_csv_read_optional_presence_fixture(cx, "delimiter", "file-edit-1", Locale::En, false);
}

#[cfg(debug_assertions)]
fn file_rename_v2_seed(writable: bool) -> Value {
    let mut variables = vec![
        json!({"id":"from_input","name":"Source","type":"FilePath","scope":"input"}),
        json!({"id":"from_decoy","name":"Source","type":"Text","scope":"input"}),
        json!({"id":"wrong_result","name":"Result","type":"Text","scope":"output"}),
    ];
    if writable {
        variables.extend([
            json!({"id":"to_local","name":"Result","type":"FilePath","scope":"local"}),
            json!({"id":"to_output","name":"Result","type":"FilePath","scope":"output"}),
        ]);
    }
    json!({
        "schema_version":1,"workflow_id":"inert_rename_v2","name":"Synthetic Rename configuration","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},"variables":variables,"body":[]
    })
}

#[cfg(debug_assertions)]
fn saved_file_rename_fixture(reference: bool, alternative: bool) -> Value {
    let mut seed = file_rename_v2_seed(true);
    if !alternative {
        seed["variables"]
            .as_array_mut()
            .unwrap()
            .retain(|var| var["id"] != "to_output");
    }
    seed["body"] = json!([{
        "id":"rename_step","kind":"action","action":"file.rename","version":2,
        "inputs":{
            "source": if reference {
                json!({"kind":"variable","id":"from_input"})
            } else {
                json!({"kind":"literal","value":{"type":"FilePath","value":"  inert/NGUON_\t\n  "}})
            },
            "name":{"kind":"literal","value":{"type":"Text","value":"Opaque_rename_name"}},
            "collision":{"kind":"literal","value":{"type":"Text","value":"fail"}}
        },
        "outputs":{"file":"to_local"}
    }]);
    seed
}

#[cfg(debug_assertions)]
fn mount_saved_file_rename(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
    wire: &Value,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(wire).unwrap()).unwrap()
    else {
        panic!("synthetic Rename v2 must remain editable");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Saved Rename synthetic",
            w,
            c,
        );
    });
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
#[gpui::test]
fn file_rename_v2_saved_size_refusal_keeps_the_live_name_and_all_bindings(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;
    let (studio, cx) = setup(cx);
    let mut seed = saved_file_rename_fixture(true, true);
    seed["body"].as_array_mut().unwrap().push(
        json!({"id":"padding","kind":"action","action":"system.log","version":1,
            "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":""}}},"outputs":{}})
    );
    let length = serde_json::to_vec(&seed).unwrap().len();
    seed["body"][1]["inputs"]["message"]["value"]["value"] =
        json!("X".repeat(MAX_WORKFLOW_BYTES - length));
    mount_saved_file_rename(&studio, cx, Locale::En, &seed);
    select(cx, 0);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.document.editable().unwrap().workflow_bytes().len(),
            MAX_WORKFLOW_BYTES,
        )
    });
    let before = snapshot(&studio, cx);
    click(cx, "file-rename-saved-edit-name");
    let focus = studio.read_with(cx, |s, c| {
        binding_form(s).rows[0].literal().unwrap().focus_handle(c)
    });
    cx.update(|w, _| assert!(focus.is_focused(w) && focus.is_rendered(w)));
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Opaque_rename_namex");
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(
                "This edit would exceed the workflow size limit. Remove some content and try again."
            )
        )
    });
    cx.update(|w, _| assert!(focus.is_focused(w) && focus.is_rendered(w)));
    assert_eq!(snapshot(&studio, cx), before);
    assert!(!cx.did_prompt_for_paths());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("short");
    click(cx, "commit-insert");
    let mut expected = before.0;
    expected["revision"] = json!(8);
    expected["body"][0]["inputs"]["name"]["value"]["value"] = json!("short");
    assert_eq!(snapshot(&studio, cx), (expected, before.1 + 1));
}

#[test]
fn file_rename_v2_saved_projection_is_directed_and_does_not_widen_factory() {
    let identity = action("file.rename", 2);
    let presentation = present(identity).unwrap();
    let [source, name, policy, result] = presentation.rename_insert_fields().unwrap();
    let entry = crate::catalog::Filter::default()
        .results("file.rename")
        .into_iter()
        .find(|entry| (entry.id, entry.version) == ("file.rename", 2))
        .unwrap();
    assert!(entry.factory_insert_only());
    for field in [source, name, result] {
        let projected = saved_form_fields(entry, FormMode::Single(field)).unwrap();
        assert_eq!(projected.len(), 1);
        assert!(std::ptr::eq(projected[0], field));
    }
    assert!(saved_form_fields(entry, FormMode::Single(policy)).is_none());
    assert!(saved_form_fields(entry, FormMode::All).is_none());
    let initial = saved_form_fields(entry, FormMode::Insert).unwrap();
    assert_eq!(initial.len(), 4);
    assert!(
        initial
            .iter()
            .copied()
            .zip([source, name, policy, result])
            .all(|(left, right)| std::ptr::eq(left, right))
    );
}

#[cfg(debug_assertions)]
fn current_set_variable_literal_insert_journey(
    cx: &mut TestAppContext,
    locale: Locale,
    logical_lines: bool,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    if locale == Locale::Vi {
        cx.simulate_resize(size(px(911.), px(640.)));
    }
    let wire = json!({
        "schema_version":1, "workflow_id":"studio_set_text", "name":"Synthetic", "revision":7,
        "resources":[], "subflows":[], "layout":{"positions":{}}, "body":[],
        "variables":[
            {"id":"text_input","name":"Same","type":"Text","scope":"input"},
            {"id":"text_local","name":"Same","type":"Text","scope":"local"},
            {"id":"flag","name":"Same","type":"Boolean","scope":"output"},
            {"id":"text_output","name":"Same","type":"Text","scope":"output"}
        ]
    });
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("expected an editable synthetic fixture");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Synthetic",
            w,
            c,
        );
        w.focus(&s.search_trigger, c);
    });
    cx.run_until_parked();
    let before = snapshot(&studio, cx);
    if locale == Locale::Vi {
        cx.simulate_keystrokes("a");
        cx.simulate_input("var.set");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("picker-var.set").is_some(),
            "exact initial Set Variable offer"
        );
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    } else {
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Actions, w) {
                s.toggle_panel(Panel::Actions, w, c);
            }
            w.focus(&s.library_search.focus_handle(c), c);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("var.set");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("library-var.set").is_some(),
            "exact initial Set Variable offer"
        );
        click(cx, "library-var.set");
    }
    studio.read_with(cx, |s, _| {
        let form = binding_form(s);
        assert!(form.inert_insert_pin.as_ref().unwrap().matches(s));
        let [source, destination] = form.rows.as_slice() else {
            panic!("exact two directed Set variable fields")
        };
        assert!(form.entry.factory_insert_only() && !form.editing());
        assert_eq!(
            (source.field.key, &source.field.role, &source.field.ty),
            ("value", &FieldRole::Input, &FieldType::Any)
        );
        assert_eq!(
            (
                destination.field.key,
                &destination.field.role,
                &destination.field.ty
            ),
            ("value", &FieldRole::Output, &FieldType::Any)
        );
        assert!(
            source.literal().is_some()
                && source.choices.is_empty()
                && source.variable_focus().is_none()
        );
        assert!(destination.new_local.is_none() && destination.selected().is_none());
        assert!(
            destination
                .choices
                .iter()
                .map(|row| row.0.as_str())
                .eq(["text_local", "text_output"])
        );
    });
    let text = if logical_lines {
        let raw = "  007\r\nĐơn e\u{301}\r\nthird 🧪 target\r\n  untouched  ";
        let staged = |cx: &mut VisualTestContext, expected: &str, reason: &str| {
            cx.update(|w, c| {
                let form = binding_form(studio.read(c));
                let input = form.rows[0].literal().unwrap();
                assert!(input.focus_handle(c).is_focused(w));
                assert_eq!(input.read(c).value(), expected, "{reason}");
            });
        };
        cx.simulate_input(raw);
        cx.run_until_parked();
        staged(
            cx,
            raw,
            "the single exact Text input retains all typed bytes",
        );
        // Select All then collapse left in both variants, without relying on Ctrl+Home.
        // Stock End therefore fails only after the real move to the third line.
        cx.simulate_keystrokes("ctrl-a left down down end");
        cx.simulate_input("]");
        cx.run_until_parked();
        let after_end = raw.replacen("third 🧪 target\r\n", "third 🧪 target]\r\n", 1);
        staged(
            cx,
            &after_end,
            "Set Variable Insert End must stay on the current logical line",
        );
        cx.simulate_keystrokes("home");
        cx.simulate_input("[");
        cx.run_until_parked();
        let bracketed = after_end.replacen("third 🧪 target]", "[third 🧪 target]", 1);
        staged(cx, &bracketed, "Home must keep the same logical line");
        cx.simulate_keystrokes("ctrl-end");
        cx.simulate_input(">");
        cx.simulate_keystrokes("ctrl-home");
        cx.simulate_input("<");
        cx.run_until_parked();
        let edited = format!("<{bracketed}>");
        staged(cx, &edited, "Ctrl+Home/End still target the document edges");
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "keyboard editing only stages Text"
        );
        edited
    } else {
        let raw = "  007 Đơn  ";
        cx.simulate_input(raw);
        raw.to_owned()
    };
    click(cx, "commit-insert");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(locale.label(Msg::SelectText))
        )
    });
    assert_eq!(snapshot(&studio, cx), before);
    studio.update_in(cx, |s, w, c| {
        let form = binding_form(s);
        w.focus(&form.rows[1].focus, c);
        form.reveal_focus(w, c);
        c.notify();
    });
    cx.run_until_parked();
    click(cx, "set-variable-text-destination");
    let selected = if locale == Locale::Vi {
        click(cx, "set-variable-text-destination");
        "text_output"
    } else {
        "text_local"
    };

    assert_eq!(snapshot(&studio, cx), before, "choosing is not a commit");
    click(cx, "commit-insert");
    let authored = snapshot(&studio, cx);
    assert_eq!(authored.1, 1);
    assert_eq!(authored.0["variables"], before.0["variables"]);
    let step = &authored.0["body"][0];
    assert_eq!(step["action"], "var.set");
    assert_eq!(step["version"], 1);
    assert_eq!(
        step["inputs"]["value"],
        json!({"kind":"literal","value":{"type":"Text","value":text}})
    );
    assert_eq!(step["outputs"]["value"], selected);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Node::Action { action, .. } = draft.selected_node().unwrap() else {
            panic!("selected action")
        };
        assert!(
            crate::catalog::binding_entry(action).is_none(),
            "Insert-only stays explicit"
        );
        assert_eq!(
            execution_status(action, locale),
            locale.label(Msg::Unsupported)
        );
        assert!(!crate::studio::portable_draft::eligible(draft.document()));
        assert!(!crate::studio::portable_split_draft::eligible(
            draft.document()
        ));
    });
    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("same exact stored var.set Text action must reopen in memory");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert_eq!(reopened.editor().undo_depth(), 0);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (mut undone, depth) = snapshot(&studio, cx);
    assert_eq!(undone["revision"], 9);
    undone["revision"] = before.0["revision"].clone();
    assert_eq!((undone, depth), before);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn current_set_variable_insert_en_library_existing_text_only(cx: &mut TestAppContext) {
    current_set_variable_literal_insert_journey(cx, Locale::En, false);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn current_set_variable_insert_vi_picker_existing_text_only(cx: &mut TestAppContext) {
    current_set_variable_literal_insert_journey(cx, Locale::Vi, false);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn current_set_variable_insert_logical_lines_en_library(cx: &mut TestAppContext) {
    current_set_variable_literal_insert_journey(cx, Locale::En, true);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn current_set_variable_insert_logical_lines_vi_picker(cx: &mut TestAppContext) {
    current_set_variable_literal_insert_journey(cx, Locale::Vi, true);
}

#[test]
fn current_set_variable_factory_preserves_same_key_directions_and_refuses_coercion() {
    let identity = action("var.set", 1);
    let factory = present(identity).unwrap();
    let [input, output] = factory.set_variable_text_insert_fields().unwrap();
    assert_eq!(
        directed(&[input, output]),
        [(&FieldRole::Input, "value"), (&FieldRole::Output, "value")]
    );
    let v = |id, scope, ty| Variable {
        id: Id::new(id).unwrap(),
        name: "Same".into(),
        scope,
        ty,
    };
    let vars = [
        v("local", Scope::Local, Scalar::Text),
        v("output", Scope::Output, Scalar::Text),
        v("readonly", Scope::Input, Scalar::Text),
        v("wrong", Scope::Output, Scalar::Boolean),
    ];
    let bind = |literal, destination: &str| Bindings {
        inputs: [("value".into(), literal)].into(),
        outputs: [("value".into(), Id::new(destination).unwrap())].into(),
    };
    for id in ["local", "output"] {
        assert!(
            factory
                .prepare_set_variable_text_insertion(
                    [input, output],
                    bind(Input::Text(" 007 ".into()), id),
                    &vars
                )
                .is_some()
        );
    }
    for (literal, id) in [
        (Input::Variable(Id::new("readonly").unwrap()), "output"),
        (Input::Boolean(true), "output"),
        (Input::Text("kept".into()), "readonly"),
        (Input::Text("kept".into()), "wrong"),
        (Input::Text("kept".into()), "missing"),
    ] {
        assert!(
            factory
                .prepare_set_variable_text_insertion([input, output], bind(literal, id), &vars)
                .is_none()
        );
    }
    assert!(
        factory
            .prepare_set_variable_text_insertion(
                [output, input],
                bind(Input::Text("kept".into()), "output"),
                &vars
            )
            .is_none()
    );
    let clone = Field {
        key: "value",
        role: FieldRole::Output,
        ty: FieldType::Any,
        required: true,
        choices: lensweft_catalog::Choices::Unspecified,
    };
    assert!(
        factory
            .prepare_set_variable_text_insertion(
                [input, &clone],
                bind(Input::Text("kept".into()), "output"),
                &vars
            )
            .is_none()
    );
    assert_eq!(
        lensweft_catalog::availability("var.set", Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_replace_replacement_rejects_retired_query_release_and_restores_empty_in_memory(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(crate::ui::init_studio_kit);
    let (studio, cx) = setup(cx);
    cx.update(|w, _| w.activate_window());
    let draw = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.simulate_next_frame(app);
                w.refresh();
                w.draw(app).clear(app);
            });
        }
    };
    let seed = json!({
        "schema_version":1,"workflow_id":"replace_to_query_paint","name":"Synthetic Replace",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"choice_a","name":"Tìm kiếm","scope":"input","type":"Text"},
            {"id":"choice_b","name":"Tìm kiếm","scope":"input","type":"Text"},
            {"id":"non_input","name":"Tìm kiếm","scope":"local","type":"Text"},
            {"id":"result","name":"Result","scope":"output","type":"Text"}
        ],
        "body":[{
            "id":"replace","kind":"action","action":"text.replace","version":1,
            "inputs":{
                "text":{"kind":"literal","value":{"type":"Text","value":"  Source e\u{301}  "}},
                "from":{"kind":"literal","value":{"type":"Text","value":"/"}},
                "to":{"kind":"literal","value":{"type":"Text","value":""}}
            },
            "outputs":{"text":"result"}
        }]
    });
    let install = |cx: &mut VisualTestContext, raw: &[u8]| {
        let OpenedWorkflow::Editable(workflow) = decode(raw).unwrap() else {
            panic!("canonical saved Replace is editable");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::Vi;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic Replace",
                w,
                c,
            );
        });
        draw(cx);
        select(cx, 0);
    };
    install(cx, &serde_json::to_vec(&seed).unwrap());
    let before = snapshot(&studio, cx);
    let opener = "file-edit-2";
    click(cx, opener);
    studio.read_with(cx, |s, app| {
        let row = &binding_form(s).rows[0];
        assert_eq!(row.literal().unwrap().read(app).value(), "");
    });
    assert!(cx.debug_bounds("binding-source-filter").is_none());
    click(cx, "ea-text-mode-0");
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    let query = cx.update(|w, app| {
        let s = studio.read(app);
        let form = binding_form(s);
        assert!(form.destination_filter_current(s));
        let filter = form.destination_filter.as_ref().unwrap();
        assert!(filter.target == SavedFilterTarget::ReplaceReplacement);
        assert!(filter.input.focus_handle(app).is_focused(w));
        filter.input.clone()
    });
    cx.simulate_input("choice_b");
    cx.simulate_keystrokes("tab");
    draw(cx);
    let selector = "binding-source-match-choice_b";
    let center = cx
        .debug_bounds(selector)
        .expect("current exact replacement match")
        .center();
    let member = |cx: &mut VisualTestContext, raw_query: &str| {
        assert!(
            cx.debug_bounds(selector)
                .expect("same exact result is painted")
                .contains(&center)
        );
        cx.update(|_, app| {
            let s = studio.read(app);
            let form = binding_form(s);
            assert!(form.destination_filter_current(s));
            assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
            let [row] = form.rows.as_slice() else {
                panic!("one directed saved replacement");
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "to")]);
            let filter = form.destination_filter.as_ref().unwrap();
            assert!(
                form.scroll.bounds().contains(&center) && filter.scroll.bounds().contains(&center)
            );
            assert_eq!(filter.input.read(app).value(), raw_query);
            let visible = filter.visible_indices(row, app);
            let [only] = visible.as_slice() else {
                panic!("one exact match survives each query");
            };
            assert_eq!(row.choices[*only].0.as_str(), "choice_b");
        });
    };
    let selected = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            binding_form(s).rows[0].selected().map(|(id, _)| id.clone())
        })
    };
    member(cx, "choice_b");
    cx.simulate_event(gpui::MouseDownEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
        first_mouse: false,
    });
    assert!(selected(cx).is_none());
    // Like the existing JSON witness: let the native input callback edit and
    // return to the same spelling while the result remains under the pointer.
    // Final text, result ID, geometry, revision, action and session all match.
    for raw_query in ["CHOICE_B", "choice_b"] {
        studio.update_in(cx, |_, w, c| {
            query.update(c, |field, c| {
                let len = field.value().encode_utf16().count();
                field.replace_text_in_range(Some(0..len), raw_query, w, c);
            });
        });
        draw(cx);
        member(cx, raw_query);
    }
    cx.simulate_event(gpui::MouseUpEvent {
        button: gpui::MouseButton::Left,
        position: center,
        modifiers: Default::default(),
        click_count: 1,
    });
    draw(cx);
    assert!(
        selected(cx).is_none(),
        "retired replacement query press must not stage a surviving result"
    );
    assert_eq!(snapshot(&studio, cx), before);

    click(cx, selector);
    assert_eq!(selected(cx).as_ref().map(Id::as_str), Some("choice_b"));
    assert_eq!(snapshot(&studio, cx), before, "fresh click stages only");
    click(cx, "commit-insert");
    let mut saved = before.0.clone();
    saved["revision"] = json!(8);
    saved["body"][0]["inputs"]["to"] = json!({"kind":"variable","id":"choice_b"});
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 1));
    let encode = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
    };
    let bytes = encode(cx);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), saved);
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    let mut original = before.0;
    original["revision"] = json!(9);
    assert_eq!(snapshot(&studio, cx), (original, 0));
    click(cx, opener);
    studio.read_with(cx, |s, app| {
        let row = &binding_form(s).rows[0];
        assert_eq!(row.literal().unwrap().read(app).value(), "");
    });
    click(cx, "cancel-insert");

    install(cx, &bytes);
    assert_eq!(encode(cx), bytes);
    assert_eq!(snapshot(&studio, cx), (saved.clone(), 0));
    click(cx, opener);
    assert_eq!(selected(cx).as_ref().map(Id::as_str), Some("choice_b"));
    click(cx, "commit-insert");
    assert_eq!(snapshot(&studio, cx), (saved, 0));
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
fn wait_v2_factory_type(studio: &Entity<Studio>, cx: &mut VisualTestContext, text: &str) {
    cx.update(|w, app| {
        let form = binding_form(studio.read(app));
        w.focus(&form.rows[0].literal().unwrap().focus_handle(app), app);
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    cx.run_until_parked();
}

#[cfg(debug_assertions)]
#[gpui::test]
fn factory_wait_v2_authors_literal_milliseconds_in_picker_and_library_without_run(
    cx: &mut TestAppContext,
) {
    use lensweft_catalog::{SYSTEM_WAIT_ID, SYSTEM_WAIT_MILLISECONDS_VERSION};
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let seed = json!({
        "schema_version": 1, "workflow_id": "wait_v2_factory", "name": "Synthetic Wait authoring",
        "revision": 3, "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [{"id":"unrelated", "name":"Not a duration", "type":"Text", "scope":"input"}],
        "body": []
    });
    for (locale, compact, query, label, milliseconds) in [
        (Locale::En, false, "Wait for duration", "Duration (ms)", 0),
        (Locale::Vi, true, "Chờ", "Thời lượng (ms)", 86_400_000),
    ] {
        let offered = crate::catalog::Filter {
            locale,
            group: Some(Group::System),
        }
        .results("system.wait");
        assert_eq!(
            offered
                .iter()
                .map(|row| (row.id, row.version))
                .collect::<Vec<_>>(),
            [(SYSTEM_WAIT_ID, SYSTEM_WAIT_MILLISECONDS_VERSION)],
            "Wait v2 must be the only offered version, never legacy unitless v1"
        );
        cx.simulate_resize(if compact {
            size(px(911.), px(640.))
        } else {
            size(px(1320.), px(820.))
        });
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&seed).unwrap()).unwrap()
        else {
            panic!("valid in-memory authoring seed");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(flow))),
                "Synthetic Wait",
                w,
                c,
            );
            s.locale = locale;
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        let launch = |cx: &mut VisualTestContext| {
            if compact {
                studio.update_in(cx, |s, w, c| s.choose_outline(false, w, c));
                cx.run_until_parked();
                cx.update(|w, c| {
                    let s = studio.read(c);
                    assert!(s.show_panel(Panel::Actions, w) && !s.outline);
                    assert!(s.library_search.focus_handle(c).is_focused(w));
                });
                cx.simulate_keystrokes("ctrl-a");
                cx.simulate_input(SYSTEM_WAIT_ID);
                cx.run_until_parked();
                let offered = studio.read_with(cx, |s, c| {
                    s.library_results(c)
                        .into_iter()
                        .filter(|entry| entry.can_insert())
                        .map(|entry| (entry.id, entry.version))
                        .collect::<Vec<_>>()
                });
                assert_eq!(
                    offered,
                    [(SYSTEM_WAIT_ID, SYSTEM_WAIT_MILLISECONDS_VERSION)]
                );
                // Tab can reach the compact header's Fields preview. Down
                // uses the Library's result navigation, not generic Tab order.
                cx.simulate_keystrokes("down");
                cx.run_until_parked();
                cx.update(|w, c| {
                    let s = studio.read(c);
                    let row = &s.library_rows[&(SYSTEM_WAIT_ID, SYSTEM_WAIT_MILLISECONDS_VERSION)];
                    assert!(row.is_focused(w) && row.is_rendered(w));
                });
                cx.simulate_keystrokes("enter");
                cx.simulate_event(gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                });
                cx.run_until_parked();
            } else {
                studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
                cx.simulate_keystrokes("a");
                assert!(cx.debug_bounds("insert-picker").is_some());
                cx.simulate_input(query);
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
            }
        };
        launch(cx);
        assert!(cx.debug_bounds("wait-v2-duration").is_some());
        assert!(cx.debug_bounds("wait-v2-authoring-only").is_some());
        studio.read_with(cx, |s, c| {
            let form = binding_form(s);
            assert_eq!(
                (form.entry.id, form.entry.version),
                (SYSTEM_WAIT_ID, SYSTEM_WAIT_MILLISECONDS_VERSION)
            );
            assert!(form.entry.factory_insert_only() && !form.editing());
            let [row] = form.rows.as_slice() else {
                panic!("one exact duration row")
            };
            assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "duration")]);
            assert_eq!(row.field.ty, FieldType::Duration);
            assert!(row.field.required && row.choices.is_empty());
            assert!(!row.has_choices() && row.new_local.is_none());
            assert!(row.literal().unwrap().read(c).value().is_empty());
            assert!(form_fields(form.entry, FormMode::Single(row.field)).is_none());
            assert!(form_fields(form.entry, FormMode::All).is_none());
            assert_eq!(
                notice(form.entry, locale),
                if compact {
                    "Chỉ chỉnh sửa · Không thể chạy bước chờ"
                } else {
                    "Editing only · This wait cannot run"
                }
            );
        });
        cx.update(|w, _| {
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|n| n["aria"]["label"] == label)
            );
        });
        click(cx, "commit-insert"); // Empty is invalid, not implicit zero.
        assert_eq!(snapshot(&studio, cx), before);
        for invalid in ["-0", "86400001", "1.0", "1e0", "1 0"] {
            wait_v2_factory_type(&studio, cx, invalid);
            click(cx, "commit-insert");
            assert_eq!(snapshot(&studio, cx), before, "{invalid}");
            studio.read_with(cx, |s, _| {
                assert!(s.picker.as_ref().unwrap().error.is_some())
            });
        }
        click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);
        launch(cx);
        wait_v2_factory_type(&studio, cx, &milliseconds.to_string());
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");

        let (wire, depth) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        assert_eq!(wire["variables"], seed["variables"]);
        assert_eq!(wire["resources"], seed["resources"]);
        let [wait] = wire["body"].as_array().unwrap().as_slice() else {
            panic!("exactly one Wait step");
        };
        assert_eq!(
            (wait["action"].as_str(), wait["version"].as_u64()),
            (
                Some(SYSTEM_WAIT_ID),
                Some(u64::from(SYSTEM_WAIT_MILLISECONDS_VERSION))
            )
        );
        assert_eq!(
            wait["inputs"],
            json!({"duration":
            {"kind":"literal","value":{"type":"Duration","value":milliseconds}}})
        );
        assert_eq!(wait["outputs"], json!({}));
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let [Node::Action { action, .. }] = draft.document().body() else {
                panic!("one authored Wait");
            };
            assert_eq!(
                crate::studio::execution_status(action, locale),
                locale.label(Msg::Unsupported)
            );
            assert!(!crate::studio::portable_draft::eligible(draft.document()));
            assert!(!crate::studio::portable_split_draft::eligible(
                draft.document()
            ));
        });
        let dir = tempfile::tempdir().unwrap();
        let saved = dir.path().join("wait-v2-authoring.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(saved.clone()));
        cx.run_until_parked();
        let raw = fs::read(&saved).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&raw).unwrap(), wire);
        select(cx, 0);
        assert!(cx.debug_bounds("file-edit-0").is_none());
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (undone, depth) = snapshot(&studio, cx);
        let mut expected = before.0;
        expected["revision"] = undone["revision"].clone();
        assert_eq!((undone, depth), (expected, 0));
        open(cx, &saved);
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(locale.label(Msg::Discard));
        cx.run_until_parked();
        assert_eq!(snapshot(&studio, cx), (wire, 0));
        assert_eq!(fs::read(saved).unwrap(), raw);
    }
}

#[cfg(debug_assertions)]
fn clipboard_write_memory_journey(cx: &mut TestAppContext, locale: Locale) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    if locale == Locale::Vi {
        cx.simulate_resize(size(px(911.), px(640.)));
    }
    let wire = json!({
        "schema_version":1,"workflow_id":"clipboard_write_draft","name":"Synthetic clipboard action",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},"body":[],
        "variables":[
            {"id":"first","name":"Same","type":"Text","scope":"input"},
            {"id":"second","name":"Same","type":"Text","scope":"input"},
            {"id":"wrong_scope","name":"Same","type":"Text","scope":"local"},
            {"id":"read_only_output","name":"Same","type":"Text","scope":"output"},
            {"id":"wrong_type","name":"Same","type":"DataTable","scope":"input"}
        ]
    });
    let OpenedWorkflow::Editable(seed) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("synthetic clipboard action seed");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(seed))),
            "Synthetic clipboard action",
            w,
            c,
        );
    });
    cx.run_until_parked();
    let open_write = |cx: &mut VisualTestContext| {
        if locale == Locale::En {
            studio.update_in(cx, |s, w, c| {
                if !s.show_panel(Panel::Actions, w) {
                    s.toggle_panel(Panel::Actions, w, c);
                }
                w.focus(&s.library_search.focus_handle(c), c);
            });
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("Write clipboard");
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("library-clipboard.write").is_some(),
                "exact Clipboard Write must be visible and authorable in Library"
            );
            click(cx, "library-clipboard.write");
        } else {
            studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
            cx.simulate_keystrokes("a");
            assert!(cx.debug_bounds("insert-picker").is_some());
            cx.simulate_input("ghi clipboard");
            cx.run_until_parked();
            assert!(
                cx.debug_bounds("picker-clipboard.write").is_some(),
                "exact Clipboard Write must be visible and authorable in Picker"
            );
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        assert!(cx.debug_bounds("clipboard-write-authoring-only").is_some());
    };

    let before = snapshot(&studio, cx);
    open_write(cx);
    studio.read_with(cx, |s, c| {
        let form = binding_form(s);
        assert_eq!((form.entry.id, form.entry.version), ("clipboard.write", 1));
        assert!(form.entry.factory_insert_only() && !form.editing());
        let [row] = form.rows.as_slice() else {
            panic!("one Clipboard Write input")
        };
        assert_eq!(directed(&[row.field]), [(&FieldRole::Input, "text")]);
        assert!(row.field.required && row.field.ty == FieldType::Text && row.new_local.is_none());
        assert_eq!(row.literal().unwrap().read(c).value(), "");
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
        assert!(form_fields(form.entry, FormMode::Single(row.field)).is_none());
        assert!(form_fields(form.entry, FormMode::All).is_none());
    });
    cx.simulate_input("Discard on cancel");
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);
    open_write(cx);
    let value = "  Một dòng\nHai dòng  ";
    cx.simulate_input(value);
    click(cx, "ea-text-mode-0");
    click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "no variable is selected implicitly"
    );
    click(cx, "ea-text-variable-0");
    click(cx, "ea-text-variable-0");
    click(cx, "ea-text-mode-0");
    assert!(studio.read_with(cx, |s, c| {
        binding_form(s).rows[0].literal().unwrap().read(c).value() == value
    }));
    let expected = if locale == Locale::Vi {
        click(cx, "ea-text-mode-0");
        assert!(studio.read_with(cx, |s, _| {
            binding_form(s).rows[0].selected().unwrap().0.as_str() == "second"
        }));
        json!({"kind":"variable","id":"second"})
    } else {
        json!({"kind":"literal","value":{"type":"Text","value":value}})
    };
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.is_none()));
    let (written, undo) = snapshot(&studio, cx);
    assert_eq!((written["revision"].as_u64(), undo), (Some(8), 1));
    assert_eq!(written["variables"], before.0["variables"]);
    assert_eq!(written["resources"], before.0["resources"]);
    let [step] = written["body"].as_array().unwrap().as_slice() else {
        panic!("one inert Clipboard Write action");
    };
    assert_eq!(step["action"], "clipboard.write");
    assert_eq!(step["version"], 1);
    assert_eq!(step["inputs"], json!({"text":expected}));
    assert_eq!(step["outputs"], json!({}));

    let assert_inert = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let document = s.document.editable().unwrap().document();
            let [Node::Action { action, .. }] = document.body() else {
                panic!("selected inert action")
            };
            assert_eq!(
                crate::studio::execution_status(action, locale),
                locale.label(Msg::Unsupported)
            );
            assert!(!crate::studio::portable_draft::eligible(document));
            assert!(!crate::studio::portable_split_draft::eligible(document));
            assert!(crate::catalog::binding_entry(action).is_none());
        })
    };
    assert_inert(cx);

    assert!(
        !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
    );
    let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("reopen the exact in-memory workflow bytes");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), written);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let (mut undone, depth) = snapshot(&studio, cx);
    assert_eq!(undone["revision"], 9);
    undone["revision"] = before.0["revision"].clone();
    assert_eq!((undone, depth), before);
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(reopened))),
            "Synthetic clipboard action",
            w,
            c,
        )
    });
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx), (written, 0));
    assert_inert(cx);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn clipboard_write_en_library_authors_opaque_text_and_reopens_in_memory(cx: &mut TestAppContext) {
    clipboard_write_memory_journey(cx, Locale::En);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn clipboard_write_vi_picker_authors_declared_input_and_reopens_in_memory(cx: &mut TestAppContext) {
    clipboard_write_memory_journey(cx, Locale::Vi);
}

#[gpui::test]
fn factory_file_write_text_authors_existing_destination_without_opening_files(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    let wire = json!({
        "schema_version":1,"workflow_id":"file_write_factory","name":"Synthetic","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"path_a","name":"Same","type":"FilePath","scope":"input"},
            {"id":"path_b","name":"Same","type":"FilePath","scope":"input"},
            {"id":"text_a","name":"Same","type":"Text","scope":"input"},
            {"id":"text_b","name":"Same","type":"Text","scope":"input"},
            {"id":"local_out","name":"Same","type":"FilePath","scope":"local"},
            {"id":"workflow_out","name":"Same","type":"FilePath","scope":"output"},
            {"id":"wrong_out","name":"Same","type":"Text","scope":"output"}
        ],
        "body":[]
    });
    let literal =
        |kind: &str, value: &str| json!({"kind":"literal","value":{"type":kind,"value":value}});
    let reference = |id: &str| json!({"kind":"variable","id":id});
    let path = "  inert/Đo\u{301}t/\tA\n  ";
    let text = "  Văn bản\tA\n  ";
    for (references, locale, query) in [
        (false, Locale::En, "Write text file"),
        (true, Locale::Vi, "ghi van ban"),
    ] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("expected an inert, editable workflow");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Synthetic",
                w,
                c,
            );
            s.locale = locale;
            w.focus(&s.search_trigger, c);
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        let open = |cx: &mut VisualTestContext| {
            if locale == Locale::En {
                studio.update_in(cx, |s, w, c| {
                    if !s.show_panel(Panel::Actions, w) {
                        s.toggle_panel(Panel::Actions, w, c);
                    }
                    w.focus(&s.library_search.focus_handle(c), c);
                });
                cx.simulate_keystrokes("ctrl-a");
                cx.simulate_input(query);
                cx.run_until_parked();
                click(cx, "library-file.write_text");
            } else {
                studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
                cx.simulate_keystrokes("a");
                assert!(cx.debug_bounds("insert-picker").is_some());
                cx.simulate_input(query);
                cx.run_until_parked();
                assert!(cx.debug_bounds("picker-file.write_text").is_some());
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
            }
            assert!(
                cx.debug_bounds("file-write-text-authoring-only").is_some(),
                "exact File Write form not mounted; picker controlled: {:?}",
                studio.read_with(cx, |s, _| s.picker.as_ref().and_then(|picker| picker.error))
            );
            studio.read_with(cx, |s, _| {
                let form = binding_form(s);
                assert_eq!(
                    (form.entry.id, form.entry.version),
                    (lensweft_editor::FILE_WRITE_TEXT_ID, 1)
                );
                assert!(form.entry.factory_insert_only() && !form.editing());
                assert_eq!(
                    directed(&form.rows.iter().map(|row| row.field).collect::<Vec<_>>()),
                    [
                        (&FieldRole::Input, "path"),
                        (&FieldRole::Input, "text"),
                        (&FieldRole::Input, "collision"),
                        (&FieldRole::Input, "encoding"),
                        (&FieldRole::Output, "file"),
                    ]
                );
                let choices = |i: usize| {
                    form.rows[i]
                        .choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>()
                };
                assert_eq!(choices(0), ["path_a", "path_b"]);
                assert_eq!(choices(1), ["text_a", "text_b"]);
                assert!(choices(2).is_empty() && choices(3).is_empty());
                assert_eq!(choices(4), ["local_out", "workflow_out"]);
                assert!(form.rows.iter().all(|row| row.new_local.is_none()));
            });
        };
        let focus = |cx: &mut VisualTestContext, i: usize, literal: bool, variable: bool| {
            studio.update_in(cx, |s, w, c| {
                let form = binding_form(s);
                let row = &form.rows[i];
                let handle = if literal {
                    row.literal().unwrap().focus_handle(c)
                } else if variable {
                    row.variable_focus().unwrap().clone()
                } else {
                    row.focus.clone()
                };
                w.focus(&handle, c);
                form.reveal_focus(w, c);
                c.notify();
            });
            cx.run_until_parked();
        };
        let activate = |cx: &mut VisualTestContext, count| {
            let keystroke = gpui::Keystroke::parse("space").unwrap();
            for _ in 0..count {
                cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                });
                cx.simulate_event(gpui::KeyUpEvent {
                    keystroke: keystroke.clone(),
                });
                cx.run_until_parked();
            }
        };
        open(cx);
        click(cx, "commit-insert");
        assert_eq!(snapshot(&studio, cx), before);
        if references {
            focus(cx, 0, false, false);
            activate(cx, 1);
            focus(cx, 0, false, true);
            activate(cx, 2);
            focus(cx, 1, false, false);
            activate(cx, 1);
            focus(cx, 1, false, true);
            activate(cx, 2);
        } else {
            focus(cx, 0, true, false);
            cx.simulate_input(path);
            focus(cx, 1, true, false);
            cx.simulate_input(text);
        }
        click(cx, "commit-insert");
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "collision has no silent default"
        );
        studio.read_with(cx, |s, _| {
            let picker = s.picker.as_ref().unwrap();
            assert_eq!(picker.error, Some(s.locale.label(CHOOSE_FILE_COLLISION)));
        });
        focus(cx, 2, false, false);
        activate(cx, 1);
        if !references {
            focus(cx, 3, false, false);
            activate(cx, 1);
        }
        focus(cx, 4, false, false);
        activate(cx, if references { 2 } else { 1 });
        assert_eq!(snapshot(&studio, cx), before);
        click(cx, "commit-insert");

        let (saved, depth) = snapshot(&studio, cx);
        assert_eq!(
            depth,
            before.1 + 1,
            "valid staged File Write should insert; current error: {:?}",
            studio.read_with(cx, |s, _| s.picker.as_ref().and_then(|picker| picker.error))
        );
        assert_eq!(saved["variables"], wire["variables"]);
        let node = &saved["body"][0];
        assert_eq!(
            (node["action"].as_str(), node["version"].as_u64()),
            (Some(lensweft_editor::FILE_WRITE_TEXT_ID), Some(1))
        );
        assert_eq!(
            node["inputs"]["collision"],
            literal("Text", "fail_if_exists")
        );
        if references {
            assert_eq!(node["inputs"]["path"], reference("path_b"));
            assert_eq!(node["inputs"]["text"], reference("text_b"));
            assert!(node["inputs"].get("encoding").is_none());
            assert_eq!(node["outputs"], json!({"file":"workflow_out"}));
        } else {
            assert_eq!(node["inputs"]["path"], literal("FilePath", path));
            assert_eq!(node["inputs"]["text"], literal("Text", text));
            assert_eq!(node["inputs"]["encoding"], literal("Text", "utf-8"));
            assert_eq!(node["outputs"], json!({"file":"local_out"}));
        }
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("the inert File Write Text draft must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), bytes);
        assert!(!crate::studio::portable_draft::eligible(
            reopened.editor().document()
        ));
        let dir = tempfile::tempdir().unwrap();
        let workflow = dir.path().join("authored-write-only.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(workflow.clone()));
        cx.run_until_parked();
        assert_eq!(std::fs::read(&workflow).unwrap(), bytes);
        select(cx, 0);
        assert!(cx.debug_bounds("edit-all-fields").is_none());
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut restored = before.0;
        restored["revision"] = json!(9);
        assert_eq!(snapshot(&studio, cx), (restored, before.1));
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![workflow.clone()]));
        cx.run_until_parked();
        if cx.has_pending_prompt() {
            cx.simulate_prompt_answer(locale.label(Msg::Discard));
            cx.run_until_parked();
        }
        assert_eq!(snapshot(&studio, cx), (saved, 0));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_date_parse_output_limit_returns_to_existing_chooser_for_keyboard_retry(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{MAX_WORKFLOW_BYTES, OpenedWorkflow, decode};

    let (studio, cx) = setup(cx);
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    let overflow_id = "n".repeat(90);
    let mut seed = json!({
        "schema_version":1,"workflow_id":"date_parse_output_limit","name":"Synthetic Date",
        "revision":7,"resources":[],"subflows":[],
        "layout":{"positions":{},"groups":[{"id":"pad","name":"","members":[]}]},
        "variables":[
            {"id":"baseline","name":"Original","type":"Date","scope":"output"},
            {"id":overflow_id,"name":"Large ID","type":"Date","scope":"local"},
            {"id":"eligible","name":"Other Date","type":"Date","scope":"output"},
            {"id":"readonly","name":"Not writable","type":"Date","scope":"input"},
            {"id":"wrong_date_type","name":"Not Date","type":"Text","scope":"local"},
            {"id":"tz_input","name":"Imported input","type":"Text","scope":"input"}
        ],
        "body":[{"id":"parse","kind":"action","action":"date.parse","version":1,"inputs":{
            "text":{"kind":"literal","value":{"type":"Text","value":"exact date text"}},
            "format":{"kind":"literal","value":{"type":"Text","value":"  yyyy  "}},
            "timezone":{"kind":"variable","id":"tz_input"}
        },"outputs":{"date":"baseline"}}]
    });
    let frame = serde_json::to_vec(&seed).unwrap().len();
    seed["layout"]["groups"][0]["name"] = json!("n".repeat(MAX_WORKFLOW_BYTES - frame - 2));
    let original = serde_json::to_vec(&seed).unwrap();
    let mut refused = seed.clone();
    refused["revision"] = json!(8);
    refused["body"][0]["outputs"]["date"] = json!(&overflow_id);
    assert!(serde_json::to_vec(&refused).unwrap().len() > MAX_WORKFLOW_BYTES);

    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(workflow) = decode(&original).unwrap() else {
            panic!("near-capacity exact Date Parse fixture");
        };
        let bytes = workflow.to_bytes().unwrap();
        assert_eq!(bytes.len(), MAX_WORKFLOW_BYTES - 1);
        let history = workflow.editor().history_state();
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "Date Parse",
                w,
                c,
            );
        });
        cx.run_until_parked();
        select(cx, 0);
        let before = snapshot(&studio, cx);

        click(cx, "edit-date-parse-destination");
        let selected = |cx: &mut VisualTestContext, id: &str| {
            studio.read_with(cx, |s, _| {
                let [row] = binding_form(s).rows.as_slice() else {
                    panic!("one canonical Date destination");
                };
                let [_, _, _, canonical] = crate::catalog::date_parse_v1_fields().unwrap();
                assert!(std::ptr::eq(row.field, canonical));
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["baseline", overflow_id.as_str(), "eligible"]
                );
                assert_eq!(row.selected().unwrap().0.as_str(), id);
            });
        };
        selected(cx, "baseline");
        click(cx, "date-parse-saved-destination");
        selected(cx, &overflow_id);
        assert!(snapshot(&studio, cx) == before);

        let submit_from_footer = |cx: &mut VisualTestContext| {
            let focused = |cx: &mut VisualTestContext| {
                cx.update(|w, app| {
                    let picker = studio.read(app).picker.as_ref().unwrap();
                    picker.submit.is_rendered(w) && picker.submit.is_focused(w)
                })
            };
            for _ in 0..6 {
                if focused(cx) {
                    break;
                }
                cx.simulate_keystrokes("tab");
                cx.run_until_parked();
            }
            assert!(focused(cx), "keyboard must reach actual rendered Apply");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        };
        submit_from_footer(cx);
        assert!(snapshot(&studio, cx) == before);
        selected(cx, &overflow_id);
        cx.update(|w, app| {
            let s = studio.read(app);
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().history_state(), history);
            assert!(draft.workflow_bytes() == bytes);
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(locale.label(Msg::Source(
                    "The edit exceeds the saved workflow size limit.",
                    "Thay đổi vượt quá giới hạn dung lượng quy trình đã lưu.",
                ))),
            );
            let focus = &binding_form(s).rows[0].focus;
            assert!(
                focus.is_rendered(w) && focus.is_focused(w),
                "capacity refusal must restore the existing Date output chooser"
            );
        });

        let space = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: space.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.run_until_parked();
        selected(cx, &overflow_id);
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        cx.run_until_parked();
        selected(cx, "eligible");
        assert!(snapshot(&studio, cx) == before);
        submit_from_footer(cx);

        let mut edited = before.0.clone();
        edited["revision"] = json!(8);
        edited["body"][0]["outputs"]["date"] = json!("eligible");
        assert!(snapshot(&studio, cx) == (edited, 1));
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!("retry must reopen in memory");
        };
        assert!(reopened.to_bytes().unwrap() == bytes);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let mut undone = before.0;
        undone["revision"] = json!(9);
        assert!(snapshot(&studio, cx) == (undone, 0));
        assert!(
            !cx.has_pending_prompt() && !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path()
        );
    }
}
