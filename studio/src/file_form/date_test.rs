//! Date Properties only: the existing picker, draft, persistence and Undo.
use super::tests::full_form;
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};
use lensweft_runtime::portable_date::{Request, execute};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, time::Duration};

fn saved_date(path: &Path) -> (String, String, String) {
    let bytes = fs::read(path).unwrap();
    let raw: Value = serde_json::from_slice(&bytes).unwrap();
    let [step] = raw["body"].as_array().unwrap().as_slice() else {
        panic!("one saved Date Boundary");
    };
    assert_eq!(step["action"], "date.boundary");
    assert_eq!(step["version"], 1);
    assert_eq!(step["inputs"]["value"]["kind"], "literal");
    assert_eq!(step["inputs"]["value"]["value"]["type"], "Date");
    assert_eq!(step["inputs"]["which"]["kind"], "literal");
    assert_eq!(step["inputs"]["which"]["value"]["type"], "Text");
    let target = step["outputs"]["date"].as_str().unwrap();
    let decl = raw["variables"]
        .as_array()
        .unwrap()
        .iter()
        .find(|var| var["id"] == target)
        .expect("stable declared destination");
    assert_eq!(decl["type"], "Date");
    assert_eq!(decl["scope"], "local");
    (
        step["inputs"]["value"]["value"]["value"]
            .as_str()
            .unwrap()
            .into(),
        step["inputs"]["which"]["value"]["value"]
            .as_str()
            .unwrap()
            .into(),
        target.into(),
    )
}

fn activate_month_choice(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("space");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("space").unwrap(),
    });
    cx.run_until_parked();
}

fn date_properties(cx: &mut TestAppContext, locale: Locale, date: &str, last: &str) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    cx.simulate_resize(size(px(1320.), px(820.)));
    let baseline = studio.update_in(cx, |s, window, app| {
        s.locale = locale;
        let blank = WorkflowDocument::new(Id::new("calendar").unwrap(), 0, vec![]).unwrap();
        s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
            "Calendar test",
            EditorSession::new(blank),
        ))));
        window.focus(&s.search_trigger, app);
        app.notify();
        s.document.editable().unwrap().workflow_bytes()
    });
    let assert_refused = |cx: &mut VisualTestContext, field: usize, en, vi| {
        cx.update(|window, app| {
            let s = studio.read(app);
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), baseline);
            assert_eq!(draft.editor().undo_depth(), 0);
            let picker = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("Date form owns validation focus");
            };
            assert_eq!(form.entry.id, "date.boundary");
            assert!(form.controls(app)[field].is_focused(window));
            assert_eq!(picker.error, Some(locale.label(Msg::Source(en, vi))));
        });
    };
    let submit = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, window, app| {
            window.focus(&s.picker.as_ref().unwrap().submit, app);
        });
        cx.simulate_keystrokes("enter");
    };

    cx.simulate_keystrokes("a");
    cx.simulate_input("date.boundary");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("1900-02-29");
    submit(cx);
    assert_refused(
        cx,
        0,
        "Enter a valid date in YYYY-MM-DD",
        "Nhập ngày hợp lệ theo dạng YYYY-MM-DD",
    );
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(date);
    submit(cx);
    assert_refused(
        cx,
        1,
        "Choose start or end of month",
        "Chọn đầu hoặc cuối tháng",
    );
    #[cfg(debug_assertions)]
    assert!(cx.debug_bounds("date-boundary-choice").is_some());
    activate_month_choice(cx);
    // The result has a ready name, which can be another one.
    cx.simulate_keystrokes("tab ctrl-a");
    cx.simulate_input("Calendar result");
    submit(cx);
    let step = studio.read_with(cx, |s, _| {
        assert!(s.no_open_form());
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.selected.clone().unwrap()
    });

    let dir = tempfile::tempdir().unwrap();
    let start = dir.path().join("start.lwflow");
    let end = dir.path().join("end.lwflow");
    let cleared = dir.path().join("cleared.lwflow");
    let save_as = |cx: &mut VisualTestContext, path: &Path| {
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.to_owned()));
        cx.run_until_parked();
    };
    save_as(cx, &start);
    let (authored_date, start_wire, id) = saved_date(&start);
    assert_eq!(authored_date, date);
    assert_eq!(start_wire, "start_of_month");

    studio.update_in(cx, |s, window, app| {
        assert_eq!(
            s.document.editable().unwrap().selected.as_ref(),
            Some(&step)
        );
        if !s.show_panel(Panel::Properties, window) {
            s.toggle_panel(Panel::Properties, window, app);
        }
        assert!(s.show_panel(Panel::Properties, window));
        window.focus(&s.file_focus[1], app);
        app.notify();
    });
    #[cfg(debug_assertions)]
    assert!(cx.debug_bounds("file-edit-1").is_some());
    cx.simulate_keystrokes("enter");
    full_form(cx);
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("edit from the real Month boundary Properties control");
        };
        assert!(form.editing());
        assert_eq!(form.rows[0].month_boundary(), Some(MonthBoundary::Start));
    });
    activate_month_choice(cx);
    submit(cx);
    save_as(cx, &end);
    assert_eq!(
        saved_date(&end),
        (date.into(), "end_of_month".into(), id.clone())
    );
    let immutable_end = fs::read(&end).unwrap();
    // A private independent witness gives the exact GPUI-saved bytes to the
    // original DOT5 leaf. The Studio UI itself has no Date dispatch.
    let deadline = Deadline::after(Duration::from_secs(2)).unwrap();
    let stop = StopSignal::default();
    let mut result = None;
    execute(
        Request {
            workflow: &immutable_end,
            revision_hash: Sha256::digest(&immutable_end).into(),
            control: &stop.control(),
            deadline,
        },
        &mut result,
    )
    .unwrap();
    let result = result.unwrap();
    assert_eq!(result.value.to_string(), last);
    assert_eq!(result.node_id, step);
    assert_eq!(result.destination.as_str(), id);

    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(action),
            ..
        }) = draft.selected_node()
        else {
            panic!("Undo preserves the same Date step");
        };
        assert_eq!(action.bindings().inputs["which"], Input::Text(start_wire));
        assert_eq!(draft.editor().undo_depth(), 1);
    });
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.document().body().is_empty());
        assert!(
            !draft
                .document()
                .variables()
                .iter()
                .any(|variable| variable.id.as_str() == id)
        );
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    save_as(cx, &cleared);
    assert_eq!(fs::read(&end).unwrap(), immutable_end);
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![end.clone()]));
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.path(), Some(end.canonicalize().unwrap().as_path()));
        assert!(!draft.is_dirty());
        assert_eq!(draft.editor().undo_depth(), 0);
        let [
            Node::Action {
                id: selected,
                action: Action::Catalog(action),
            },
        ] = draft.document().body()
        else {
            panic!("exact saved Date step");
        };
        assert_eq!(selected, &step);
        assert_eq!(
            action.bindings().inputs["which"],
            Input::Text("end_of_month".into())
        );
        assert_eq!(action.bindings().outputs["date"].as_str(), id);
    });
    assert_eq!(fs::read(&end).unwrap(), immutable_end);
    assert_eq!(
        lensweft_catalog::availability("date.boundary", Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
}

#[gpui::test]
fn date_properties_keyboard_requires_exact_choice_and_persists_en(cx: &mut TestAppContext) {
    date_properties(cx, Locale::En, "1900-02-17", "1900-02-28");
}

#[gpui::test]
fn date_properties_keyboard_requires_exact_choice_and_persists_vi(cx: &mut TestAppContext) {
    date_properties(cx, Locale::Vi, "2000-02-29", "2000-02-29");
}

fn date_destination_scope(cx: &mut TestAppContext, locale: Locale, local: &str, output: &str) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    studio.update_in(cx, |s, _, app| {
        s.locale = locale;
        app.notify();
    });
    let temp = tempfile::tempdir().unwrap();
    let original = temp.path().join("date-input.lwflow");
    let output_path = temp.path().join("date-output.lwflow");
    let undone_path = temp.path().join("date-undone.lwflow");
    let wire = serde_json::json!({
        "schema_version": 1, "workflow_id": "date_scope", "name": "Date scope", "revision": 7,
        "resources": [], "subflows": [], "layout": {"positions": {}},
        "variables": [
            {"id":"date_input", "name":"Calendar", "type":"Date", "scope":"input"},
            {"id":"date_local", "name":"Calendar", "type":"Date", "scope":"local"},
            {"id":"text_out", "name":"Calendar", "type":"Text", "scope":"output"},
            {"id":"date_out", "name":"Calendar", "type":"Date", "scope":"output"}
        ],
        "body": [{
            "id":"boundary", "kind":"action", "action":"date.boundary", "version":1,
            "inputs":{
                "value":{"kind":"literal","value":{"type":"Date","value":"2000-02-29"}},
                "which":{"kind":"literal","value":{"type":"Text","value":"end_of_month"}}
            },
            "outputs":{"date":"date_local"}
        }]
    });
    fs::write(&original, serde_json::to_vec_pretty(&wire).unwrap()).unwrap();
    let open = |cx: &mut VisualTestContext, path: &Path| {
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path.to_owned()]));
        cx.run_until_parked();
    };
    let save_as = |cx: &mut VisualTestContext, path: &Path| {
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.to_owned()));
        cx.run_until_parked();
    };
    open(cx, &original);
    let baseline = studio.read_with(cx, |s, _| {
        let draft = s
            .document
            .editable()
            .expect("duplicate names import losslessly");
        assert_eq!(draft.document().variables().len(), 4);
        assert_eq!(draft.editor().undo_depth(), 0);
        draft.workflow_bytes()
    });
    let edit_destination = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, window, app| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("boundary").unwrap());
            if !s.show_panel(Panel::Properties, window) {
                s.toggle_panel(Panel::Properties, window, app);
            }
            assert!(s.show_panel(Panel::Properties, window));
            window.focus(&s.file_focus[2], app);
            app.notify();
        });
        #[cfg(debug_assertions)]
        assert!(cx.debug_bounds("file-edit-2").is_some());
        cx.simulate_keystrokes("enter");
    };
    let assert_choice = |cx: &mut VisualTestContext, id: &str, caption: &str| {
        #[cfg(debug_assertions)]
        {
            assert!(cx.debug_bounds("date-boundary-destination").is_some());
            assert!(cx.debug_bounds("date-boundary-destination-scope").is_some());
        }
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("expected mounted Date destination form");
            };
            let [row] = form.rows.as_slice() else {
                panic!("only the directed destination is being edited");
            };
            assert_eq!((form.entry.id, form.entry.version), ("date.boundary", 1));
            assert!(row.date_destination_scopes.is_some());
            assert!(row.input.is_none());
            assert!(row.new_local.is_none());
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["date_local", "date_out"],
                "preserve order and filter Input Date / Output Text"
            );
            let (selected, variable) = row.selected().unwrap();
            assert_eq!(selected.as_str(), id);
            let scope = row.selected_date_scope().expect("caption before Apply");
            assert_eq!(
                binding_choice_label("", &format!("{{{variable}}}"), Some(scope)),
                format!(" · {caption}")
            );
        });
    };

    edit_destination(cx);
    assert_choice(cx, "date_local", local);
    cx.simulate_keystrokes("space");
    assert_choice(cx, "date_out", output);
    cx.simulate_keystrokes("escape");
    studio.read_with(cx, |s, _| {
        assert!(s.no_open_form());
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.workflow_bytes(), baseline);
        assert_eq!(draft.document().revision(), 7);
        assert_eq!(draft.editor().undo_depth(), 0);
    });

    edit_destination(cx);
    assert_choice(cx, "date_local", local);
    cx.simulate_keystrokes("space");
    assert_choice(cx, "date_out", output);
    studio.update_in(cx, |s, window, app| {
        window.focus(&s.picker.as_ref().unwrap().submit, app);
    });
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        assert!(s.no_open_form());
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().revision(), 8);
        assert_eq!(draft.editor().undo_depth(), 1);
    });
    save_as(cx, &output_path);
    let saved = fs::read(&output_path).unwrap();
    let saved_wire: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(saved_wire["variables"], wire["variables"]);
    assert_eq!(saved_wire["body"][0]["inputs"], wire["body"][0]["inputs"]);
    assert_eq!(saved_wire["body"][0]["outputs"]["date"], "date_out");
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().revision(), 9);
        assert_eq!(draft.editor().undo_depth(), 0);
        let [
            Node::Action {
                action: Action::Catalog(action),
                ..
            },
        ] = draft.document().body()
        else {
            panic!("Undo must keep the original action");
        };
        assert_eq!(action.bindings().outputs["date"].as_str(), "date_local");
    });
    save_as(cx, &undone_path);
    open(cx, &output_path);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.workflow_bytes(), saved);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    edit_destination(cx);
    assert_choice(cx, "date_out", output);
    cx.simulate_keystrokes("escape");
}

#[gpui::test]
fn date_destination_discloses_scope_and_preserves_exact_imported_id_en(cx: &mut TestAppContext) {
    date_destination_scope(
        cx,
        Locale::En,
        "{Calendar · date_local} · Saves to workflow data",
        "{Calendar · date_out} · Saves to a workflow result",
    );
}

#[gpui::test]
fn date_destination_discloses_scope_and_preserves_exact_imported_id_vi(cx: &mut TestAppContext) {
    date_destination_scope(
        cx,
        Locale::Vi,
        "{Calendar · date_local} · Lưu vào dữ liệu quy trình",
        "{Calendar · date_out} · Lưu vào kết quả của quy trình",
    );
}

#[cfg(debug_assertions)]
fn date_boundary_memory_fixture(
    cx: &mut TestAppContext,
    locale: Locale,
    saved: bool,
) -> (Entity<Studio>, &mut VisualTestContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let mut wire = serde_json::json!({
        "schema_version":1,"workflow_id":"saved_boundary_memory","name":"Boundary choice",
        "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"calendar","name":"Calendar","type":"Date","scope":"local"}
        ],
        "body":[{
            "id":"boundary","kind":"action","action":"date.boundary","version":1,
            "inputs":{
                "value":{"kind":"literal","value":{"type":"Date","value":"2000-02-17"}},
                "which":{"kind":"literal","value":{"type":"Text","value":"start_of_month"}}
            },
            "outputs":{"date":"calendar"}
        }]
    });
    if !saved {
        wire["body"] = serde_json::json!([]);
        wire["variables"] = serde_json::json!([]);
    }
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("the exact Date Boundary contract must be authorable");
    };
    let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    test.simulate_resize(size(px(1320.), px(820.)));
    studio.update_in(test, |s, w, app| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, app);
        let mut draft = Draft::new(workflow);
        draft.selected = saved.then(|| Id::new("boundary").unwrap());
        s.replace_document(
            Document::Editable(Box::new(draft)),
            "Boundary choice",
            w,
            app,
        );
        w.focus(&s.search_trigger, app);
        w.activate_window();
    });
    test.run_until_parked();
    (studio, test)
}

#[cfg(debug_assertions)]
fn click_date_boundary_control(test: &mut VisualTestContext, selector: &'static str) {
    let bounds = test
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("expected mounted Date Boundary control: {selector}"));
    test.simulate_click(bounds.center(), gpui::Modifiers::default());
    test.run_until_parked();
    full_form(test);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_date_boundary_choice_wraps_only_valid_enum_before_apply_in_memory(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    let lensweft_catalog::Kind::Action(canonical) =
        &lensweft_catalog::resolve("date.boundary", Some(1))
            .unwrap()
            .kind
    else {
        panic!("existing exact Date Boundary action");
    };
    let field = canonical
        .fields
        .iter()
        .find(|field| field.role == FieldRole::Input && field.key == "which")
        .unwrap();
    assert!(month_boundary_field(field));
    for locale in [Locale::En, Locale::Vi] {
        let (studio, test) = date_boundary_memory_fixture(cx, locale, true);
        studio.update_in(test, |s, w, app| {
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, app);
            }
            assert!(s.show_panel(Panel::Properties, w));
            app.notify();
        });
        test.run_until_parked();
        let snapshot = |s: &Studio, _: &App| {
            let d = s.document.editable().unwrap();
            assert!(d.path().is_none());
            (
                d.workflow_bytes(),
                d.editor().undo_depth(),
                d.selected.clone(),
                d.editor().history_state(),
            )
        };
        let before = studio.read_with(test, snapshot);
        assert_eq!(before.1, 0);
        assert_eq!(before.2.as_ref().map(Id::as_str), Some("boundary"));

        let assert_stage =
            |test: &mut VisualTestContext, expected: MonthBoundary, message: &str| {
                assert!(test.debug_bounds("date-boundary-choice").is_some());
                test.update(|w, app| {
                    let s = studio.read(app);
                    let picker = s.picker.as_ref().unwrap();
                    let Phase::Bindings(form) = &picker.phase else {
                        panic!("saved Date Boundary form must remain mounted");
                    };
                    assert_eq!((form.entry.id, form.entry.version), ("date.boundary", 1));
                    assert!(form.editing());
                    let draft = s.document.editable().unwrap();
                    assert!(form.edit.as_ref() == draft.binding_target().as_ref());
                    let [row] = form.rows.as_slice() else {
                        panic!("only the exact saved Which field");
                    };
                    assert!(std::ptr::eq(row.field, field));
                    assert!(row.new_local.is_none());
                    assert!(row.focus.is_rendered(w) && row.focus.is_focused(w));
                    assert_eq!(row.month_boundary(), Some(expected), "{message}");
                    assert_eq!(snapshot(s, app), before);
                });
            };

        click_date_boundary_control(test, "file-edit-1");
        assert_stage(
            test,
            MonthBoundary::Start,
            "saved Start must be staged on entry",
        );
        for (boundary, message) in [
            (MonthBoundary::End, "first Space must stage End"),
            (
                MonthBoundary::Start,
                "SAVED_MONTH_BOUNDARY_CYCLED_THROUGH_UNSET",
            ),
            (
                MonthBoundary::End,
                "next Space must stage End after wrapping",
            ),
        ] {
            activate_month_choice(test);
            assert_stage(test, boundary, message);
        }
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        studio.read_with(test, |s, app| {
            assert!(s.no_open_form());
            assert_eq!(snapshot(s, app), before);
        });

        click_date_boundary_control(test, "file-edit-1");
        assert_stage(
            test,
            MonthBoundary::Start,
            "cancelled stage must reopen at Start",
        );
        activate_month_choice(test);
        assert_stage(test, MonthBoundary::End, "fresh explicit stage must be End");
        click_date_boundary_control(test, "commit-insert");
        let after = studio.read_with(test, |s, app| {
            assert!(s.no_open_form());
            snapshot(s, app)
        });
        let original: Value = serde_json::from_slice(&before.0).unwrap();
        assert_eq!(original["revision"], 7);
        let mut expected = original.clone();
        expected["revision"] = 8.into();
        expected["body"][0]["inputs"]["which"]["value"]["value"] = "end_of_month".into();
        assert_eq!(serde_json::from_slice::<Value>(&after.0).unwrap(), expected);
        assert_eq!(after.1, 1);
        assert_eq!(after.2, before.2);
        let OpenedWorkflow::Editable(reopened) = decode(&after.0).unwrap() else {
            panic!("exact authored saved bytes must reopen in memory");
        };
        assert_eq!(reopened.to_bytes().unwrap(), after.0);

        test.simulate_keystrokes("ctrl-z");
        test.run_until_parked();
        let undo = studio.read_with(test, snapshot);
        let mut undone = original;
        undone["revision"] = 9.into();
        assert_eq!(serde_json::from_slice::<Value>(&undo.0).unwrap(), undone);
        assert_eq!(undo.1, 0);
        assert_eq!(undo.2, before.2);
        assert!(!test.did_prompt_for_paths() && !test.did_prompt_for_new_path());
    }
    assert_eq!(
        lensweft_catalog::availability("date.boundary", Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn date_boundary_insert_requires_explicit_choice_and_keeps_unset_in_memory(
    cx: &mut TestAppContext,
) {
    let (studio, test) = date_boundary_memory_fixture(cx, Locale::En, false);
    let baseline = studio.read_with(test, |s, _| {
        let d = s.document.editable().unwrap();
        (d.workflow_bytes(), d.editor().history_state())
    });
    test.simulate_keystrokes("a");
    test.simulate_input("date.boundary");
    test.simulate_keystrokes("enter");
    test.run_until_parked();
    let check = |test: &mut VisualTestContext, expected, focused: bool| {
        assert!(test.debug_bounds("date-boundary-choice").is_some());
        test.update(|w, app| {
            let s = studio.read(app);
            let picker = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("explicit Insert must keep its binding form");
            };
            assert_eq!((form.entry.id, form.entry.version), ("date.boundary", 1));
            assert!(!form.editing());
            let row = form
                .rows
                .iter()
                .find(|row| month_boundary_field(row.field))
                .unwrap();
            assert_eq!(row.month_boundary(), expected);
            if focused {
                assert!(row.focus.is_rendered(w) && row.focus.is_focused(w));
            }
            let d = s.document.editable().unwrap();
            assert_eq!((d.workflow_bytes(), d.editor().history_state()), baseline);
        });
    };
    check(test, None, false);
    test.simulate_input("2000-02-17");
    click_date_boundary_control(test, "commit-insert");
    check(test, None, true);
    studio.read_with(test, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(Locale::En.label(Msg::Source(
                "Choose start or end of month",
                "Chọn đầu hoặc cuối tháng",
            )))
        );
    });
    for boundary in [Some(MonthBoundary::Start), Some(MonthBoundary::End), None] {
        activate_month_choice(test);
        check(test, boundary, true);
    }
    test.simulate_keystrokes("escape");
    test.run_until_parked();
    studio.read_with(test, |s, _| {
        assert!(s.no_open_form());
        let d = s.document.editable().unwrap();
        assert_eq!((d.workflow_bytes(), d.editor().history_state()), baseline);
    });
    assert!(!test.did_prompt_for_paths() && !test.did_prompt_for_new_path());
}

#[cfg(debug_assertions)]
#[gpui::test]
fn date_boundary_month_choice_waits_for_one_complete_native_gesture(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    let wire = br#"{
        "schema_version":1,"workflow_id":"month_gesture","name":"Synthetic calendar","revision":7,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[{"id":"result","name":"Result","type":"Date","scope":"local"}],
        "body":[{"kind":"action","id":"boundary","action":"date.boundary","version":1,
            "inputs":{
                "value":{"kind":"literal","value":{"type":"Date","value":"2000-02-29"}},
                "which":{"kind":"literal","value":{"type":"Text","value":"start_of_month"}}
            },
            "outputs":{"date":"result"}}]
    }"#;
    let OpenedWorkflow::Editable(workflow) = decode(wire).unwrap() else {
        panic!("expected editable Date Boundary");
    };
    let mut draft = Draft::new(workflow);
    draft.selected = Some(Id::new("boundary").unwrap());
    studio.update_in(cx, |s, w, app| {
        s.replace_document(Document::Editable(Box::new(draft)), "Synthetic", w, app);
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, app);
        }
    });
    cx.run_until_parked();
    let click = |cx: &mut VisualTestContext, selector| {
        let control = cx
            .debug_bounds(selector)
            .expect("real Date Boundary control");
        cx.simulate_click(control.center(), Default::default());
        cx.run_until_parked();
    };
    let snapshot = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), d.editor().undo_depth())
        })
    };
    let selected = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("expected existing Month binding form");
            };
            assert!(form.editing());
            assert_eq!(form.rows.len(), 1);
            assert_eq!(form.rows[0].field.key, "which");
            form.rows[0].month_boundary()
        })
    };
    let down = |cx: &mut VisualTestContext, keystroke: &'static str, is_held| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse(keystroke).unwrap(),
            is_held,
            prefer_character_input: false,
        });
        cx.run_until_parked();
    };
    let up = |cx: &mut VisualTestContext, keystroke: &'static str| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(keystroke).unwrap(),
        });
        cx.run_until_parked();
    };
    let before = snapshot(cx);
    for (key, repeats) in [("space", true), ("enter", false)] {
        click(cx, "file-edit-1");
        full_form(cx);
        assert_eq!(selected(cx), Some(MonthBoundary::Start));
        down(cx, key, false);
        if repeats {
            for _ in 0..3 {
                down(cx, key, true);
            }
        }
        assert_eq!(
            selected(cx),
            Some(MonthBoundary::Start),
            "key-down and repeats must not choose a Date Boundary before the release"
        );
        assert_eq!(snapshot(cx), before);
        up(cx, key);
        assert_eq!(selected(cx), Some(MonthBoundary::End));
        assert_eq!(snapshot(cx), before);
        if repeats {
            cx.simulate_keystrokes("escape");
            cx.run_until_parked();
            assert_eq!(snapshot(cx), before);
        }
    }

    studio.update_in(cx, |s, w, app| {
        w.focus(&s.picker.as_ref().unwrap().submit, app)
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let after = snapshot(cx);
    let original: Value = serde_json::from_slice(&before.0).unwrap();
    let mut expected = original.clone();
    expected["revision"] = serde_json::json!(8);
    expected["body"][0]["inputs"]["which"]["value"]["value"] = serde_json::json!("end_of_month");
    assert_eq!(serde_json::from_slice::<Value>(&after.0).unwrap(), expected);
    assert_eq!(after.1, before.1 + 1);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("calendar.lwflow");
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    cx.run_until_parked();
    assert_eq!(
        saved_date(&path),
        ("2000-02-29".into(), "end_of_month".into(), "result".into())
    );

    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    let undo = snapshot(cx);
    assert_eq!(undo.1, before.1);
    assert_eq!(
        serde_json::from_slice::<Value>(&undo.0).unwrap()["body"],
        original["body"]
    );
    click(cx, "file-edit-1");
    full_form(cx);
    assert_eq!(selected(cx), Some(MonthBoundary::Start));
    click(cx, "date-boundary-choice");
    assert_eq!(selected(cx), Some(MonthBoundary::End));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(cx), undo);
    assert_eq!(
        saved_date(&path),
        ("2000-02-29".into(), "end_of_month".into(), "result".into())
    );
}
