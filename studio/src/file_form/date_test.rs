//! Date Properties only: the existing picker, draft, persistence and Undo.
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

fn date_properties(cx: &mut TestAppContext, locale: Locale, date: &str, last: &str) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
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
    cx.simulate_keystrokes("space tab space");
    cx.simulate_input("Calendar result");
    submit(cx);
    let step = studio.read_with(cx, |s, _| {
        assert!(s.picker.is_none());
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
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("edit from the real Month boundary Properties control");
        };
        assert!(form.editing());
        assert_eq!(form.rows[0].month_boundary(), Some(MonthBoundary::Start));
    });
    cx.simulate_keystrokes("space");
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
