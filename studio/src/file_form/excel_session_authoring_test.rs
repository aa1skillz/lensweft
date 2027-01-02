//! Synthetic, no-effect native authoring witness for the approved Excel V1 family.
use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{
    OpenedWorkflow, WorkflowDraft, decode, excel_session_lifecycle::validate_excel_sessions,
};
use serde_json::json;

const SESSION: &str = "Sổ làm việc bản nháp";
const SHEET: &str = "  Tên trang 'nội bộ'  ";
const RANGE: &str = "  opaque β row :: ?  ";
const READ: &str = "excel.read_range";
const CLOSE: &str = "excel.close";
const CREATE: &str = "excel.create";
const DESTINATION: &str = "rows_out";

fn repaint(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    // The list starts with what runs. A search for another action offers it.
    let picker = selector.starts_with("picker-");
    let offer = if picker {
        "picker-show-every"
    } else {
        "library-show-view-only"
    };
    if (picker || selector.starts_with("library-"))
        && selector != offer
        && cx.debug_bounds(selector).is_none()
    {
        let offer = cx
            .debug_bounds(offer)
            .unwrap_or_else(|| panic!("missing {selector}"));
        // The offer acts in the window that is in front.
        cx.update(|w, _| w.activate_window());
        cx.simulate_click(offer.center(), Default::default());
        cx.run_until_parked();
    }
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing painted Excel control {selector}"));
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    let point = bounds.center();
    let visible =
        cx.update(|w, _| gpui::Bounds::new(gpui::point(px(0.), px(0.)), w.viewport_size()));
    assert!(visible.contains(&point), "clipped Excel control {selector}");
    if selector.starts_with("library-") {
        library::double_click(cx, point);
    } else {
        // Only the window in front takes a press.
        cx.update(|w, _| w.activate_window());
        cx.simulate_click(point, Default::default());
    }
    repaint(cx);
}

fn mount(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    workflow: WorkflowDraft,
    locale: Locale,
) {
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Synthetic Excel authoring",
            w,
            c,
        );
    });
    repaint(cx);
}

fn seed() -> WorkflowDraft {
    let wire = json!({
        "schema_version":1, "workflow_id":"excel_authoring_journey", "name":"Synthetic Excel authoring",
        "revision":5, "resources":[], "subflows":[], "layout":{"positions":{}},
        "variables":[
            {"id":"rows_in","name":"Read-only rows","type":"DataTable","scope":"input"},
            {"id":DESTINATION,"name":"Writable rows","type":"DataTable","scope":"output"},
            {"id":"not_rows","name":"Unrelated Text","type":"Text","scope":"local"}
        ],
        "body":[]
    });
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("synthetic blank workflow, with declarations only");
    };
    draft
}

fn state(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<u8>, usize) {
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        (d.workflow_bytes(), d.editor().undo_depth())
    })
}

fn form<'a>(studio: &'a Studio, action: &str) -> &'a BindingForm {
    let p = studio.picker.as_ref().expect("real Excel action Picker");
    let Phase::Bindings(form) = &p.phase else {
        panic!("{action} did not open its admitted native form");
    };
    assert_eq!((form.entry.id, form.entry.version), (action, 1));
    assert!(
        form.edit.is_none(),
        "initial authoring, not Edit All or Single"
    );
    form
}

fn shape(form: &BindingForm, expected: &[(&FieldRole, &str, &FieldType)]) {
    let actual: Vec<_> = form
        .rows
        .iter()
        .map(|row| (&row.field.role, row.field.key, &row.field.ty))
        .collect();
    assert_eq!(actual.as_slice(), expected);
}

fn search_picker(studio: &Entity<Studio>, cx: &mut VisualTestContext, action: &str) {
    studio.update_in(cx, |s, w, c| w.focus(&s.search_trigger, c));
    cx.simulate_keystrokes("a");
    repaint(cx);
    assert!(cx.debug_bounds("insert-picker").is_some());
    cx.simulate_input(action);
    repaint(cx);
}

fn create(studio: &Entity<Studio>, cx: &mut VisualTestContext, locale: Locale) {
    if locale == Locale::En {
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Actions, w) {
                s.toggle_panel(Panel::Actions, w, c);
            }
            w.focus(&s.library_search.focus_handle(c), c);
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(CREATE);
        repaint(cx);
        click(cx, "library-excel.create");
    } else {
        search_picker(studio, cx, CREATE);
        click(cx, "picker-excel.create");
    }
    says_only_that_it_cannot_run(studio, cx);
    assert!(cx.debug_bounds("r4-config-local-name-0").is_some());
    cx.update(|w, c| {
        let form = form(studio.read(c), CREATE);
        shape(
            form,
            &[(&FieldRole::Output, "session", &FieldType::ExcelSession)],
        );
        let row = &form.rows[0];
        let local = row.active_local().expect("only explicit named Local mode");
        assert!(row.choices.is_empty());
        assert!(local.name.focus_handle(c).is_focused(w));
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(SESSION);
    repaint(cx);
    studio.read_with(cx, |s, c| {
        assert_eq!(
            form(s, CREATE).rows[0]
                .active_local()
                .unwrap()
                .name
                .read(c)
                .value(),
            SESSION
        );
    });
}

fn focus_row(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    action: &str,
    index: usize,
    literal: bool,
) {
    studio.update_in(cx, |s, w, c| {
        let form = form(s, action);
        let row = &form.rows[index];
        let focus = if literal {
            row.literal()
                .expect("native literal editor")
                .focus_handle(c)
        } else {
            row.focus.clone()
        };
        w.focus(&focus, c);
        form.reveal_focus(w, c);
    });
    repaint(cx);
}

fn type_row(studio: &Entity<Studio>, cx: &mut VisualTestContext, index: usize, value: &str) {
    focus_row(studio, cx, READ, index, true);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(value);
    repaint(cx);
}

fn binding<'a>(node: &'a Node, id: &str) -> &'a Bindings {
    let Node::Action {
        action: identity @ Action::Catalog(action),
        ..
    } = node
    else {
        panic!("retained exact catalog action {id}");
    };
    assert_eq!((identity.id(), identity.version()), (id, 1));
    action.bindings()
}

fn assert_warning(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
    session: Option<&Id>,
) {
    let warning = match locale {
        Locale::En => "Excel draft has an unclosed workbook session.",
        Locale::Vi => "Bản nháp Excel còn phiên sổ làm việc chưa đóng.",
    };
    studio.read_with(cx, |s, _| {
        let doc = s.document.editable().unwrap().document();
        let summary = validate_excel_sessions(doc).expect("supported canonical Excel lifecycle");
        assert_eq!(
            summary.unclosed_session_ids(),
            session.map(std::slice::from_ref).unwrap_or(&[])
        );
        assert_eq!(s.document_status().contains(warning), session.is_some());
    });
    assert_eq!(
        cx.debug_bounds("excel-session-open-warning").is_some(),
        session.is_some()
    );
}

fn reopen(bytes: &[u8]) -> WorkflowDraft {
    let OpenedWorkflow::Editable(model) = decode(bytes).unwrap() else {
        panic!("approved authored Excel V1 wire must reopen editable");
    };
    assert_eq!(model.to_bytes().unwrap().as_slice(), bytes);
    model
}

fn refuse_after_close(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    action: &'static str,
    offer: &'static str,
    locale: Locale,
    closed: &(Vec<u8>, usize),
) {
    search_picker(studio, cx, action);
    click(cx, offer);
    let reason = match locale {
        Locale::En => "Open an Excel workbook in an earlier step first.",
        Locale::Vi => "Hãy mở một tệp Excel ở bước phía trước.",
    };
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().expect("refused offer remains in Search");
        assert!(matches!(&picker.phase, Phase::Search(_)));
        assert_eq!(picker.error, Some(reason));
    });
    assert_eq!(&state(studio, cx), closed);
    cx.simulate_keystrokes("escape");
    repaint(cx);
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
}

fn excel_session_journey(app: &mut TestAppContext, locale: Locale) {
    app.update(|c| {
        ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    cx.simulate_resize(size(
        px(if locale == Locale::Vi { 880. } else { 1320. }),
        px(800.),
    ));
    cx.simulate_accessibility_activation();
    mount(&studio, cx, seed(), locale);
    let blank = state(&studio, cx);
    assert_eq!(blank.1, 0);
    assert_warning(&studio, cx, locale, None);

    create(&studio, cx, locale);
    assert_eq!(state(&studio, cx), blank);
    click(cx, "cancel-insert");
    assert_eq!(state(&studio, cx), blank);
    assert_warning(&studio, cx, locale, None);

    create(&studio, cx, locale);
    click(cx, "commit-insert");
    let session = studio.read_with(cx, |s, _| {
        assert!(s.no_open_form());
        let draft = s.document.editable().unwrap();
        let [created] = draft.document().body() else {
            panic!("one real Create");
        };
        let create = binding(created, CREATE);
        assert!(create.inputs.is_empty() && create.outputs.len() == 1);
        let id = create.outputs["session"].clone();
        let decl = draft
            .document()
            .variables()
            .iter()
            .find(|v| v.id == id)
            .unwrap();
        assert_eq!(decl.name, SESSION);
        assert_eq!(
            (&decl.ty, &decl.scope),
            (&Scalar::ExcelSession, &Scope::Local)
        );
        assert_eq!(draft.document().variables().len(), 4);
        assert_eq!(draft.document().revision(), 6);
        assert_eq!(
            draft.editor().undo_depth(),
            1,
            "Create + Local is one transaction"
        );
        id
    });
    assert_warning(&studio, cx, locale, Some(&session));

    search_picker(&studio, cx, READ);
    click(cx, "picker-excel.read_range");
    says_only_that_it_cannot_run(&studio, cx);
    studio.read_with(cx, |s, _| {
        let form = form(s, READ);
        shape(
            form,
            &[
                (
                    &FieldRole::VariableInput,
                    "session",
                    &FieldType::ExcelSession,
                ),
                (&FieldRole::Input, "sheet", &FieldType::Text),
                (&FieldRole::Input, "range", &FieldType::Text),
                (&FieldRole::Output, "table", &FieldType::DataTable),
            ],
        );
        assert!(form.rows[0].selected().is_none() && form.rows[3].selected().is_none());
        assert_eq!(
            form.rows[0]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            [session.as_str()]
        );
        assert_eq!(
            form.rows[3]
                .choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            [DESTINATION]
        );
    });
    let created = state(&studio, cx);
    focus_row(&studio, cx, READ, 0, false);
    click(cx, "excel-session-read-range-session");
    focus_row(&studio, cx, READ, 3, false);
    click(cx, "r4-switch-result-destination");
    type_row(&studio, cx, 2, RANGE);
    type_row(&studio, cx, 1, "   ");
    click(cx, "commit-insert");
    assert_eq!(state(&studio, cx), created, "blank Sheet must not publish");
    studio.read_with(cx, |s, c| {
        let form = form(s, READ);
        assert_eq!(&form.rows[0].selected().unwrap().0, &session);
        assert_eq!(form.rows[3].selected().unwrap().0.as_str(), DESTINATION);
        assert_eq!(form.rows[2].literal().unwrap().read(c).value(), RANGE);
        assert!(s.picker.as_ref().unwrap().error.is_some());
    });
    type_row(&studio, cx, 1, SHEET);
    assert!(cx.debug_bounds("excel-session-read-range-sheet").is_some());
    assert!(cx.debug_bounds("excel-session-read-range-range").is_some());
    assert_eq!(state(&studio, cx), created, "typing must not Apply");
    click(cx, "commit-insert");
    let (saved, depth) = state(&studio, cx);
    assert_eq!(depth, 2);
    let open = reopen(&saved);
    let [create, read] = open.editor().document().body() else {
        panic!("Create precedes Read");
    };
    assert_eq!(binding(create, CREATE).outputs["session"], session);
    let read = binding(read, READ);
    assert_eq!(read.inputs.len(), 3);
    assert_eq!(read.inputs["session"], Input::Variable(session.clone()));
    assert_eq!(read.inputs["sheet"], Input::Text(SHEET.into()));
    assert_eq!(read.inputs["range"], Input::Text(RANGE.into()));
    assert_eq!(read.outputs.len(), 1);
    assert_eq!(read.outputs["table"].as_str(), DESTINATION);

    // Install the canonically reopened in-memory draft, without touching a filesystem.
    // Previous session history is not persisted by WorkflowDraft.
    mount(&studio, cx, open, locale);
    assert_eq!(state(&studio, cx), (saved.clone(), 0));
    assert_warning(&studio, cx, locale, Some(&session));

    for commit in [false, true] {
        search_picker(&studio, cx, CLOSE);
        click(cx, "picker-excel.close");
        studio.read_with(cx, |s, _| {
            let form = form(s, CLOSE);
            shape(
                form,
                &[
                    (
                        &FieldRole::VariableInput,
                        "session",
                        &FieldType::ExcelSession,
                    ),
                    (&FieldRole::Input, "save", &FieldType::Boolean),
                ],
            );
            assert!(form.rows[0].selected().is_none());
            assert_eq!(
                form.rows[0]
                    .choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                [session.as_str()]
            );
            assert_eq!(form.rows[1].index, 0, "no default false");
        });
        focus_row(&studio, cx, CLOSE, 0, false);
        click(cx, "excel-session-close-session");
        click(cx, "commit-insert");
        assert_eq!(
            state(&studio, cx),
            (saved.clone(), 0),
            "unset save cannot publish"
        );
        let required = match locale {
            Locale::En => "Select Close without saving.",
            Locale::Vi => "Chọn Đóng mà không lưu.",
        };
        studio.read_with(cx, |s, _| {
            form(s, CLOSE);
            assert_eq!(s.picker.as_ref().unwrap().error, Some(required));
        });
        focus_row(&studio, cx, CLOSE, 1, false);
        click(cx, "excel-session-close-save-false");
        studio.read_with(cx, |s, _| {
            let form = form(s, CLOSE);
            assert_eq!(&form.rows[0].selected().unwrap().0, &session);
            assert_eq!(form.rows[1].index, 1);
        });
        assert_eq!(
            state(&studio, cx),
            (saved.clone(), 0),
            "explicit false only stages"
        );
        if commit {
            click(cx, "commit-insert");
        } else {
            click(cx, "cancel-insert");
            assert_eq!(state(&studio, cx), (saved.clone(), 0));
            assert_warning(&studio, cx, locale, Some(&session));
        }
    }
    let closed = state(&studio, cx);
    assert_eq!(closed.1, 1);
    let closed_model = reopen(&closed.0);
    let [_, _, close] = closed_model.editor().document().body() else {
        panic!("third real Close");
    };
    let close = binding(close, CLOSE);
    assert_eq!(close.inputs.len(), 2);
    assert_eq!(close.inputs["session"], Input::Variable(session.clone()));
    assert_eq!(close.inputs["save"], Input::Boolean(false));
    assert!(close.outputs.is_empty());
    assert_warning(&studio, cx, locale, None);

    refuse_after_close(
        &studio,
        cx,
        READ,
        "picker-excel.read_range",
        locale,
        &closed,
    );
    refuse_after_close(&studio, cx, CLOSE, "picker-excel.close", locale, &closed);
    cx.simulate_keystrokes("ctrl-z");
    repaint(cx);
    let undone = state(&studio, cx);
    assert_eq!(undone.1, 0);
    let mut wire: serde_json::Value = serde_json::from_slice(&undone.0).unwrap();
    let expected: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    let closed_wire: serde_json::Value = serde_json::from_slice(&closed.0).unwrap();
    assert_eq!(
        wire["revision"],
        json!(closed_wire["revision"].as_u64().unwrap() + 1)
    );
    wire["revision"] = expected["revision"].clone();
    assert_eq!(wire, expected, "one Undo removes only the Close");
    assert_warning(&studio, cx, locale, Some(&session));
    studio.read_with(cx, |s, _| {
        assert!(s.test_panel.is_none() && s.live_presentation.is_none() && !s.file_busy);
    });
    assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
}

#[gpui::test]
fn excel_session_v1_library_create_picker_read_close_warning_reopen_undo_en_wide(
    cx: &mut TestAppContext,
) {
    excel_session_journey(cx, Locale::En);
}

#[gpui::test]
fn excel_session_v1_picker_create_read_close_warning_reopen_undo_vi_compact(
    cx: &mut TestAppContext,
) {
    excel_session_journey(cx, Locale::Vi);
}

#[gpui::test]
fn excel_session_read_repairs_the_exact_refused_worksheet_or_range_before_add(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        crate::studio::step_shown::one_field_at_a_time::with_ready_results();
        cx.simulate_resize(size(
            px(if locale == Locale::Vi { 880. } else { 1320. }),
            px(800.),
        ));
        cx.simulate_accessibility_activation();
        mount(&studio, cx, seed(), locale);
        studio.update_in(cx, |_, w, _| w.activate_window());
        create(&studio, cx, locale);
        click(cx, "commit-insert");
        let before = state(&studio, cx);
        let session = studio.read_with(cx, |s, _| binding(&s.document.editable().unwrap().document().body()[0], CREATE).outputs["session"].clone());
        search_picker(&studio, cx, READ);
        click(cx, "picker-excel.read_range");
        focus_row(&studio, cx, READ, 0, false);
        click(cx, "excel-session-read-range-session");
        focus_row(&studio, cx, READ, 3, false);
        click(cx, "r4-switch-result-destination");
        type_row(&studio, cx, 2, "   ");
        type_row(&studio, cx, 1, "   ");
        let (sheet, range) = match locale {
            Locale::En => ("Enter a worksheet.", "Enter a range."),
            Locale::Vi => ("Nhập tên trang tính.", "Nhập vùng ô."),
        };
        let assert_error = |cx: &mut VisualTestContext, index: usize, reason: &'static str| {
            let selector = if index == 1 {
                "configuration-refusal-reason-1"
            } else {
                "configuration-refusal-reason-2"
            };
            assert!(
                cx.debug_bounds(selector).is_some(),
                "EXCEL_READ_MISSING_EXACT_FIELD_REFUSAL: {selector}"
            );
            cx.update(|w, c| {
                let s = studio.read(c);
                let input = form(s, READ).rows[index].literal().unwrap();
                assert!(input.focus_handle(c).is_focused(w));
                assert_eq!(s.picker.as_ref().unwrap().error, Some(reason));
                let ax: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(ax["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Label"
                        && node["aria"]["label"].as_str() == Some(reason)
                }));
            });
        };
        click(cx, "commit-insert");
        assert_error(cx, 1, sheet);
        assert!(cx.debug_bounds("configuration-refusal-reason-2").is_none());
        type_row(&studio, cx, 2, RANGE);
        studio.read_with(cx, |s, _| {
            assert_eq!(s.picker.as_ref().unwrap().error, Some(sheet))
        });
        type_row(&studio, cx, 2, "   ");
        type_row(&studio, cx, 1, SHEET);
        studio.read_with(cx, |s, _| {
            assert_eq!(s.picker.as_ref().unwrap().error, None)
        });
        assert!(cx.debug_bounds("configuration-refusal-reason-1").is_none());
        assert_eq!(state(&studio, cx), before);
        click(cx, "commit-insert");
        assert_error(cx, 2, range);
        assert!(cx.debug_bounds("configuration-refusal-reason-1").is_none());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(RANGE);
        repaint(cx);
        assert!(cx.debug_bounds("configuration-refusal-reason-2").is_none());
        studio.read_with(cx, |s, _| {
            assert_eq!(s.picker.as_ref().unwrap().error, None)
        });
        assert_eq!(state(&studio, cx), before);
        click(cx, "commit-insert");
        let (updated, history) = state(&studio, cx);
        assert_eq!(history, before.1 + 1);
        let durable = reopen(&updated);
        let saved = binding(&durable.editor().document().body()[1], READ);
        assert_eq!(saved.inputs["session"], Input::Variable(session));
        assert_eq!(saved.inputs["sheet"], Input::Text(SHEET.into()));
        assert_eq!(saved.inputs["range"], Input::Text(RANGE.into()));
        assert_eq!(saved.outputs["table"].as_str(), DESTINATION);
        cx.simulate_keystrokes("ctrl-z");
        repaint(cx);
        studio.read_with(cx, |s, _| {
            let authoring = s.document.editable().unwrap();
            assert_eq!(authoring.document().body().len(), 1);
            assert_eq!(authoring.editor().undo_depth(), before.1);
        });
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn mounted_wave_excel(app: &mut TestAppContext) {
    let _renderer = crate::ui::form_controls::field::gallery::renderer(app);
    app.update(|c| {
        ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1440.), px(900.)));
        cx.simulate_accessibility_activation();
        mount(&studio, cx, seed(), locale);
        create(&studio, cx, locale);
        if locale == Locale::En {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input("Daily orders");
            repaint(cx);
        }
        click(cx, "commit-insert");
        let before = state(&studio, cx);
        search_picker(&studio, cx, READ);
        click(cx, "picker-excel.read_range");
        focus_row(&studio, cx, READ, 0, false);
        studio.update_in(cx, |s, w, c| {
            let handle = form(s, READ).rows[0].focus.clone();
            s.stage_binding_choice(
                0,
                &handle,
                BindingChoiceIntent::Pick(one_field::Picked::Data(0)),
                w,
                c,
            );
            assert!(form(s, READ).rows[0].selected().is_some());
        });
        type_row(&studio, cx, 1, "Orders");
        type_row(&studio, cx, 2, "B2:D4");
        focus_row(&studio, cx, READ, 0, false);
        assert!(cx.debug_bounds("excel-range-map").is_some());
        crate::studio::capture_wave_three(&studio, cx, "excel", locale);
        assert_eq!(state(&studio, cx), before);
    }
}
