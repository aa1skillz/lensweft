#[gpui::test]
fn typed_run_repairs_fields_and_scrolls_structured_outputs(app: &mut TestAppContext) {
    use lensweft_editor::IfV2Condition;
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s: &str| Id::new(s).unwrap();
    let var = |s: &str| Input::Variable(id(s));
    for (locale, dark, width, height, flag) in [
        (Locale::En, false, 1440., 900., true),
        (Locale::Vi, true, 1024., 768., false),
        (Locale::En, true, 640., 430., false),
        (Locale::Vi, false, 640., 430., true),
    ] {
        let vars = [
            ("flag", Scalar::Boolean, Scope::Input),
            ("offset", Scalar::Integer, Scope::Input),
            ("day", Scalar::Date, Scope::Input),
            ("source", Scalar::Text, Scope::Input),
            ("total", Scalar::Integer, Scope::Output),
            ("boundary", Scalar::Date, Scope::Output),
            ("parsed", Scalar::Json, Scope::Output),
            ("parts", Scalar::List, Scope::Output),
            ("chosen", Scalar::Text, Scope::Output),
        ]
        .into_iter()
        .map(|(key, ty, scope)| Variable {
            id: id(key),
            name: key.into(),
            ty,
            scope,
        })
        .collect();
        let step =
            |key: &str, action: &str, inputs: Vec<(&str, Input)>, output: &str, dest: &str| {
                Node::Action {
                    id: id(key),
                    action: Action::catalog(
                        action,
                        1,
                        Bindings {
                            inputs: inputs.into_iter().map(|(k, v)| (k.into(), v)).collect(),
                            outputs: [(output.into(), id(dest))].into(),
                        },
                    )
                    .unwrap(),
                }
            };
        let arm = |value: &str| {
            step(
                value,
                "text.trim",
                vec![("text", Input::Text(value.into()))],
                "text",
                "chosen",
            )
        };
        let body = vec![
            step(
                "add",
                "number.add",
                vec![("left", var("offset")), ("right", Input::Integer(2))],
                "result",
                "total",
            ),
            step(
                "end",
                "date.boundary",
                vec![
                    ("value", var("day")),
                    ("which", Input::Text("end_of_month".into())),
                ],
                "date",
                "boundary",
            ),
            step(
                "parse",
                "data.parse_json",
                vec![(
                    "text",
                    Input::Text(r#"{"amount":900719925474099312345,"items":[true,null]}"#.into()),
                )],
                "value",
                "parsed",
            ),
            step(
                "split",
                "text.split",
                vec![
                    ("text", var("source")),
                    ("delimiter", Input::Text("|".into())),
                ],
                "parts",
                "parts",
            ),
            Node::IfV2 {
                id: id("decision"),
                condition: IfV2Condition::Variable(id("flag")),
                then_body: vec![arm("yes")],
                else_body: vec![arm("no")],
            },
        ];
        let doc = WorkflowDocument::with_variables(id("typed"), 0, body, vars).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Typed inputs", EditorSession::new(doc)));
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
        // Yes and No are two buttons: neither is chosen yet.
        test.simulate_keystrokes("tab tab");
        for invalid in ["9223372036854775808", "2026-02-29"] {
            test.simulate_input(invalid);
            test.simulate_keystrokes("tab");
        }
        let launch = |test: &mut VisualTestContext| {
            questions::read_first(test);
            let submit = test.debug_bounds("runtime-v1-submit").unwrap();
            test.simulate_click(submit.center(), Default::default());
            test.run_until_parked();
        };
        launch(test);
        for key in [
            "runtime-v1-error-flag",
            "runtime-v1-error-offset",
            "runtime-v1-error-day",
        ] {
            assert!(test.debug_bounds(key).is_some(), "{key}");
        }
        test.update(|w, c| {
            let panel = studio.read(c).in_memory.as_ref().unwrap();
            assert!(panel.active.is_none() && panel.inputs[0].first_focus(c).is_focused(w));
        });
        test.simulate_keystrokes(if flag { "space tab tab" } else { "tab space tab" });
        for value in ["40", "2024-02-05"] {
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input(value);
            test.simulate_keystrokes("tab");
        }
        // Past Today and the calendar.
        test.simulate_keystrokes("tab tab");
        test.simulate_input(&format!("{}last_item", "Đơn|".repeat(48)));
        test.run_until_parked();
        assert!(test.debug_bounds("runtime-v1-error-day").is_none());
        launch(test);
        for _ in 0..16 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
            if test.debug_bounds("run-results-status").is_some() {
                break;
            }
        }
        test.update(|_, c| {
            let s = studio.read(c);
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            let summary = s.results_summary().unwrap();
            assert_eq!(
                summary.terminal_mark(&id(if flag { "no" } else { "yes" })),
                Some(run_summary::TerminalMark::NotTaken)
            );
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
        // Every result opens in the way of its type.
        let other_results = test.debug_bounds("results-toggle-list").unwrap().center();
        test.simulate_click(other_results, Default::default());
        test.run_until_parked();
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        for (output, kind, fact) in [
            ("total", say("Number", "Số"), "42"),
            ("boundary", say("Date", "Ngày"), "2024-02-29"),
            ("parsed", "JSON", "900719925474099312345"),
            ("chosen", say("Text", "Văn bản"), if flag { "yes" } else { "no" }),
        ] {
            let row = format!("run-results-output-{output}").leak();
            studio.update_in(test, |s, w, c| s.open_result_named(output, w, c));
            test.run_until_parked();
            assert!(test.debug_bounds(row).is_some(), "{output} is in the list");
            assert!(test.debug_bounds("result-value").is_some(), "{output}");
            let ax = test.update(|w, _| w.debug_a11y_tree_json().unwrap());
            assert!(ax.contains(kind) && ax.contains(fact), "{output}: {kind} {fact}");
        }
        // The 49 parts are a list of rows.
        studio.update_in(test, |s, w, c| s.open_result_named("parts", w, c));
        test.run_until_parked();
        assert!(test.debug_bounds("result-rows").is_some());
        studio.read_with(test, |s, c| {
            let parts = s.open_rows_text(c);
            assert_eq!((parts.len(), parts[48].as_str()), (49, "last_item"));
        });
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        assert!(test.debug_bounds("run-results-output-parts").is_none());
    }
}
