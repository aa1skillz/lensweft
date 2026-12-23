#[gpui::test]
fn typed_run_repairs_fields_and_scrolls_structured_outputs(app: &mut TestAppContext) {
    use lensweft_editor::IfV2Condition;
    app.update(|c| {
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
        for invalid in ["maybe", "9223372036854775808", "2026-02-29"] {
            test.simulate_input(invalid);
            test.simulate_keystrokes("tab");
        }
        let launch = |test: &mut VisualTestContext| {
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
            assert!(panel.active.is_none() && panel.inputs[0].field.focus_handle(c).is_focused(w));
        });
        for value in [if flag { "true" } else { "false" }, "40", "2024-02-05"] {
            test.simulate_keystrokes("ctrl-a");
            test.simulate_input(value);
            test.simulate_keystrokes("tab");
        }
        test.simulate_input(&format!("{}last_item", "Đơn|".repeat(48)));
        test.run_until_parked();
        assert!(test.debug_bounds("runtime-v1-error-day").is_none());
        launch(test);
        for _ in 0..16 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
            if test.debug_bounds("run-results-reading").is_some() {
                break;
            }
        }
        test.update(|w, c| {
            let s = studio.read(c);
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let report = active.report.as_ref().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            let summary = active.summary.as_ref().unwrap();
            assert_eq!(
                summary.terminal_mark(&id(if flag { "no" } else { "yes" })),
                Some(run_summary::TerminalMark::NotTaken)
            );
            let ax = w.debug_a11y_tree_json().unwrap();
            for fact in [
                "Integer",
                "42",
                "Date",
                "2024-02-29",
                "JSON",
                "900719925474099312345",
                "List<Text>",
                if flag { "yes" } else { "no" },
            ] {
                assert!(ax.contains(fact), "missing {fact}");
            }
            assert!(ax.contains(match (flag, locale) {
                (true, Locale::En) => "Then selected",
                (false, Locale::En) => "Else selected",
                (true, Locale::Vi) => "Đã chọn nhánh Thì",
                (false, Locale::Vi) => "Đã chọn nhánh Khác",
            }));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
        // The 49 parts are shortened in the row and complete in the reader.
        let index = studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let outputs = &active.report.as_ref().unwrap().outputs;
            outputs.iter().position(|(id, _)| id.as_str() == "parts")
        });
        let read: &'static str = format!("run-results-read-{}", index.unwrap()).leak();
        for _ in 0..12 {
            test.simulate_keystrokes("tab");
            test.run_until_parked();
            let read = test.debug_bounds(read).unwrap().center();
            if test.update(|w, c| {
                let panel = studio.read(c).in_memory.as_ref().unwrap();
                let place = panel.controls.placed().into_iter();
                place.map(|at| at.focus).any(|focus| focus.is_focused(w))
                    && panel.controls.scroll.bounds().contains(&read)
            }) {
                break;
            }
        }
        let has_last = |test: &mut VisualTestContext| {
            test.update(|w, _| w.debug_a11y_tree_json().unwrap().contains("last_item"))
        };
        assert!(!has_last(test));
        test.simulate_keystrokes("enter");
        test.run_until_parked();
        assert!(test.debug_bounds("run-reader-page").is_some());
        test.simulate_keystrokes("right");
        test.run_until_parked();
        assert!(has_last(test));
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        assert!(test.debug_bounds("run-reader-page").is_none());
        let panel_focus = studio.read_with(test, |s, _| {
            s.in_memory.as_ref().unwrap().controls.reading.clone()
        });
        test.update(|w, c| w.focus(&panel_focus, c));
        test.simulate_keystrokes("end");
        test.run_until_parked();
        assert!(studio.read_with(test, |s, _| {
            s.in_memory.as_ref().unwrap().controls.scroll.offset().y < px(0.)
        }));
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        assert!(test.debug_bounds("run-results-output-parts").is_none());
    }
}
