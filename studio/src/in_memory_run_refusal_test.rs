/// A saved step that this version cannot run, now that Log message can.
fn unlisted_notification() -> Action {
    assert!(!runtime_v1::is_supported("system.notify", 1));
    Action::catalog(
        "system.notify",
        1,
        Bindings {
            inputs: [
                ("title".into(), Input::Text("Notice".into())),
                ("message".into(), Input::Text("never run".into())),
            ]
            .into(),
            ..Bindings::default()
        },
    )
    .unwrap()
}

#[gpui::test]
fn refused_run_shows_exact_step_including_first_over_limit(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |v: &str| Id::new(v).unwrap();
    for (locale, dark, width, height, ordinal) in [
        (Locale::En, false, 1440., 900., 257),
        (Locale::Vi, true, 1024., 768., 2),
        (Locale::En, true, 640., 430., 2),
    ] {
        let mut body: Vec<_> = (1..ordinal)
            .map(|i| Node::If {
                id: id(&format!("before_{i}")),
                condition: true,
                then_body: vec![],
                else_body: vec![],
            })
            .collect();
        body.push(Node::Action {
            id: id("refused"),
            action: unlisted_notification(),
        });
        let doc = WorkflowDocument::with_variables(id("refusal"), 0, body, vec![]).unwrap();
        let mut draft = Draft::new(WorkflowDraft::new("Refusal", EditorSession::new(doc)));
        draft.view = View::Steps;
        draft.selected = Some(id("before_1"));
        let before = draft.workflow_bytes();
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            w.activate_window();
            w.focus(&s.focus, c);
            c.notify();
        });
        test.run_until_parked();
        test.simulate_keystrokes("ctrl-f5");
        test.run_until_parked();
        for _ in 0..16 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
            if test.debug_bounds("run-results-reading").is_some() {
                break;
            }
        }
        test.update(|w, c| {
            let panel = studio.read(c).in_memory.as_ref().unwrap();
            let active = panel.active.as_ref().unwrap();
            let report = active.report.as_ref().unwrap();
            assert_eq!(report.rejected_node, Some(id("refused")));
            assert_eq!(
                report.terminal,
                runtime_v1::Terminal::Rejected(if ordinal == 257 {
                    runtime_v1::Failure::Limit
                } else {
                    runtime_v1::Failure::UnsupportedAction
                })
            );
            assert!(report.events.is_empty());
            if ordinal == 2 {
                let ax = w.debug_a11y_tree_json().unwrap();
                for profile in [
                    "text.trim v1",
                    "number.add v1",
                    "var.set v2",
                    "data.extract_json v2",
                    "file.read_text v1",
                ] {
                    assert!(ax.contains(profile), "{profile}");
                }
                assert!(!ax.contains("file.write_text v1"));
            }
            let summary = active.summary.as_ref().unwrap();
            assert_eq!(summary.steps.len(), ordinal.min(256));
            assert_eq!(summary.steps[0].id, id("refused"));
            assert!(
                w.debug_a11y_tree_json()
                    .unwrap()
                    .contains(&format!("{ordinal} · "))
            );
        });
        test.simulate_keystrokes("tab enter");
        test.run_until_parked();
        test.update(|w, c| {
            let s = studio.read(c);
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            assert_eq!(
                active.summary.as_ref().unwrap().revealed,
                Some(id("refused"))
            );
            assert!(
                s.run_summary_reveal_bounds(&id("refused"), w)
                    .unwrap()
                    .intersects(&s.scroll.bounds())
            );
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.selected, Some(id("before_1")));
        });
    }
}

#[gpui::test]
fn refused_date_option_names_the_field_to_clear(app: &mut TestAppContext) {
    use lensweft_editor::{Bindings, Date, Input, Scalar, Scope, Variable};
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |v: &str| Id::new(v).unwrap();
    for (locale, action, option, value, output, ty, message) in [
        (
            Locale::En,
            "date.parse",
            "timezone",
            ("text", Input::Text("2024-02-29".into())),
            "date",
            Scalar::Date,
            "Clear Timezone in the rejected step.",
        ),
        (
            Locale::Vi,
            "date.format",
            "locale",
            ("value", Input::Date(Date::from_wire("2024-02-29").unwrap())),
            "text",
            Scalar::Text,
            "Xoá Locale ở bước bị từ chối.",
        ),
    ] {
        let action = Action::catalog(
            action,
            1,
            Bindings {
                inputs: [
                    (value.0.into(), value.1),
                    ("format".into(), Input::Text("yyyy-MM-dd".into())),
                    (option.into(), Input::Text("vi-VN".into())),
                ]
                .into(),
                outputs: [(output.into(), id("result"))].into(),
            },
        )
        .unwrap();
        let result = Variable {
            id: id("result"),
            name: "Result".into(),
            scope: Scope::Output,
            ty,
        };
        let body = vec![Node::Action {
            id: id("dated"),
            action,
        }];
        let doc = WorkflowDocument::with_variables(id("option"), 0, body, vec![result]).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Option", EditorSession::new(doc)));
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            w.activate_window();
            w.focus(&s.focus, c);
            c.notify();
        });
        test.run_until_parked();
        test.simulate_keystrokes("ctrl-f5");
        test.run_until_parked();
        for _ in 0..16 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
            if test.debug_bounds("run-results-reading").is_some() {
                break;
            }
        }
        test.update(|w, c| {
            let panel = studio.read(c).in_memory.as_ref().unwrap();
            let report = panel.active.as_ref().unwrap().report.as_ref().unwrap();
            assert_eq!(
                report.terminal,
                runtime_v1::Terminal::Rejected(runtime_v1::Failure::UnsupportedOption(option))
            );
            assert_eq!(report.rejected_node, Some(id("dated")));
            let ax = w.debug_a11y_tree_json().unwrap();
            assert!(ax.contains(message), "{message}");
        });
    }
}
