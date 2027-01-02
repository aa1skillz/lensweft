/// Open a window on `draft` and run it to its report.
#[cfg(test)]
fn run_draft(
    app: &mut TestAppContext,
    draft: Draft,
    (locale, dark): (Locale, bool),
    (width, height): (f32, f32),
) -> (Entity<Studio>, &mut VisualTestContext) {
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
    (studio, test)
}

#[cfg(test)]
fn wait_for(test: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..40 {
        if test.debug_bounds(selector).is_some() {
            return;
        }
        test.executor().advance_clock(Duration::from_millis(20));
        test.run_until_parked();
    }
    panic!("missing {selector}");
}

#[gpui::test]
fn long_outputs_are_there_in_full_and_scroll_with_the_keyboard(app: &mut TestAppContext) {
    check_reader(app, false);
}

#[gpui::test]
fn outputs_over_eight_kb_reach_their_last_line(app: &mut TestAppContext) {
    check_reader(app, true);
}

fn check_reader(app: &mut TestAppContext, large: bool) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s: &str| Id::new(s).unwrap();
    let long_text = format!(
        "đầu tiên\n{}cuối cùng",
        "Đơn hàng số 2026 ".repeat(if large { 480 } else { 200 })
    );
    let long_json = format!(
        "[{}\"json_tail\"]",
        (0..70)
            .map(|i| if large {
                format!("{{\"row\":{i},\"note\":\"{}\"}},", "a".repeat(108))
            } else {
                format!("{{\"row\":{i}}},")
            })
            .collect::<String>()
    );
    if large {
        assert!(long_text.len() > 8192 && long_json.len() > 8192);
    }
    for (locale, dark, bounds) in [
        (Locale::En, false, (1440., 900.)),
        (Locale::Vi, true, (1024., 768.)),
        (Locale::En, true, (640., 430.)),
        (Locale::Vi, false, (640., 430.)),
    ] {
        let vars = [
            ("story", Scalar::Text),
            ("records", Scalar::Json),
            ("short", Scalar::Text),
        ]
        .into_iter()
        .map(|(key, ty)| Variable {
            id: id(key),
            name: key.into(),
            ty,
            scope: Scope::Output,
        })
        .collect();
        let step = |key: &str, action: &str, text: &str, output: &str, dest: &str| Node::Action {
            id: id(key),
            action: Action::catalog(
                action,
                1,
                Bindings {
                    inputs: [("text".into(), Input::Text(text.into()))].into(),
                    outputs: [(output.into(), id(dest))].into(),
                },
            )
            .unwrap(),
        };
        let body = vec![
            step(
                "trim_story",
                "text.trim",
                if large { "seed" } else { &long_text },
                "text",
                "story",
            ),
            step(
                "parse",
                "data.parse_json",
                if large { "[]" } else { &long_json },
                "value",
                "records",
            ),
            step("trim_short", "text.trim", "ngắn", "text", "short"),
        ];
        let doc = WorkflowDocument::with_variables(id("reader"), 0, body, vars).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Reader", EditorSession::new(doc)));
        let before = draft.workflow_bytes();
        let (studio, test) = run_draft(app, draft, (locale, dark), bounds);
        wait_for(test, "run-results-status");
        if large {
            // Report values can exceed the authoring limit on a step literal.
            results::tests::give(
                &studio,
                test,
                vec![
                    ("story", Value::Text(long_text.clone())),
                    (
                        "records",
                        Value::Json(
                            lensweft_editor::workflow::JsonValue::parse_web_page(&long_json)
                                .unwrap(),
                        ),
                    ),
                ],
            );
        }
        let contains = |test: &mut VisualTestContext, text: &str| {
            test.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(text))
        };
        for (output, first, last) in [
            ("story", "đầu tiên", "cuối cùng"),
            ("records", "\\\"row\\\": 0", "json_tail"),
        ] {
            studio.update_in(test, |s, w, c| s.open_result_named(output, w, c));
            test.run_until_parked();
            assert!(contains(test, first) && contains(test, last), "{output}");
            let area = test.debug_bounds("result-reading").unwrap();
            assert!(area.right() <= px(bounds.0) && area.bottom() <= px(bounds.1));
            let value = |test: &mut VisualTestContext| test.debug_bounds("result-value").unwrap();
            assert!(value(test).bottom() > area.bottom(), "control: it is long");
            assert!(
                value(test).right() <= area.right(),
                "long words turn at the edge"
            );
            results::tests::tab_to_the_text(&studio, test);
            test.simulate_keystrokes("end");
            test.run_until_parked();
            assert!(value(test).bottom() <= area.bottom(), "{output}: the end");
            test.simulate_keystrokes("home");
            test.run_until_parked();
            assert!(value(test).top() >= area.top(), "{output}: the start");
        }
        assert_eq!(
            studio.read_with(test, |s, _| s.document.editable().unwrap().workflow_bytes()),
            before
        );
    }
}
