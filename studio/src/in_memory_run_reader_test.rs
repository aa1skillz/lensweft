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
    let submit = test.debug_bounds("runtime-v1-submit").unwrap();
    test.simulate_click(submit.center(), Default::default());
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
fn long_outputs_open_in_a_paged_keyboard_reader(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s: &str| Id::new(s).unwrap();
    let long_text = format!("đầu tiên\n{}cuối cùng", "Đơn hàng số 2026 ".repeat(200));
    let long_json = format!(
        "[{}\"json_tail\"]",
        (0..70)
            .map(|i| format!("{{\"row\":{i}}},"))
            .collect::<String>()
    );
    for (locale, dark, bounds) in [
        (Locale::En, false, (1440., 900.)),
        (Locale::Vi, true, (1024., 768.)),
        (Locale::En, true, (640., 430.)),
        (Locale::Vi, false, (640., 430.)),
    ] {
        let outputs = [
            ("story", Scalar::Text),
            ("records", Scalar::Json),
            ("short", Scalar::Text),
        ];
        let vars = outputs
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
            step("trim_story", "text.trim", &long_text, "text", "story"),
            step("parse", "data.parse_json", &long_json, "value", "records"),
            step("trim_short", "text.trim", "ngắn", "text", "short"),
        ];
        let doc = WorkflowDocument::with_variables(id("reader"), 0, body, vars).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Reader", EditorSession::new(doc)));
        let before = draft.workflow_bytes();
        let (studio, test) = run_draft(app, draft, (locale, dark), bounds);
        wait_for(test, "run-results-reading");
        // Only values the row cannot show completely offer the reader.
        assert!(test.debug_bounds("run-results-read-2").is_none());

        let contains = |test: &mut VisualTestContext, text: &str| {
            test.update(|w, _| w.debug_a11y_tree_json().unwrap().contains(text))
        };
        let page = |test: &mut VisualTestContext| {
            studio.read_with(test, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                panel.controls.reader_position()
            })
        };
        for (output, first, last) in [
            (0, "đầu tiên", "cuối cùng"),
            (1, "\\\"row\\\": 0", "json_tail"),
        ] {
            let selector: &'static str = format!("run-results-read-{output}").leak();
            // Reach the control with Tab alone; it scrolls into view.
            let mut reached = false;
            for _ in 0..16 {
                test.simulate_keystrokes("tab");
                test.run_until_parked();
                reached = test.update(|w, c| {
                    let controls = &studio.read(c).in_memory.as_ref().unwrap().controls;
                    controls.placed()[output].focus.is_focused(w)
                });
                if reached {
                    break;
                }
            }
            assert!(reached, "{selector} not in the Tab order");
            let at = test.debug_bounds(selector).unwrap();
            let view = test.debug_bounds("run-results-reading").unwrap();
            assert!(view.contains(&at.center()), "{at:?} outside {view:?}");
            assert!(!contains(test, last));

            test.simulate_keystrokes("enter");
            test.run_until_parked();
            assert!(test.debug_bounds("run-reader-page").is_some());
            assert!(test.debug_bounds("run-dock-tabs").is_none());
            assert!(contains(test, first));
            let (start, count) = page(test).unwrap();
            assert!(start == 0 && count > 1);
            // Inside the window, in both languages and at every size.
            let dock = test.debug_bounds("runtime-v1-run-dock").unwrap();
            for control in ["run-reader-position", "run-reader-next", "run-reader-close"] {
                let at = test.debug_bounds(control).unwrap();
                assert!(at.left() >= dock.left() && at.right() <= dock.right());
            }
            // The first page has no way back; its key does nothing.
            assert!(test.debug_bounds("run-reader-previous").is_none());
            test.simulate_keystrokes("left");
            assert_eq!(page(test), Some((0, count)));
            // One Right, then the Next button by keyboard to the last page.
            test.simulate_keystrokes("right");
            test.run_until_parked();
            assert_eq!(page(test), Some((1, count)));
            if count > 2 {
                test.simulate_keystrokes("tab tab");
                for _ in 2..count {
                    test.simulate_keystrokes("enter");
                    test.run_until_parked();
                }
            }
            assert_eq!(page(test), Some((count - 1, count)));
            assert!(contains(test, last));
            // The last Next is gone, so reading has the focus again.
            test.update(|w, c| {
                let controls = &studio.read(c).in_memory.as_ref().unwrap().controls;
                assert!(controls.reading.is_focused(w));
            });
            test.simulate_keystrokes("escape");
            test.run_until_parked();
            assert_eq!(page(test), None);
            assert!(test.debug_bounds("run-dock-tabs").is_some());
            test.update(|w, c| {
                let controls = &studio.read(c).in_memory.as_ref().unwrap().controls;
                assert!(controls.placed()[output].focus.is_focused(w));
            });
        }
        // Another view closes the reader; the report has no text left open.
        test.simulate_keystrokes("enter");
        test.run_until_parked();
        assert!(page(test).is_some());
        let close = test.debug_bounds("run-reader-close").unwrap();
        test.simulate_click(close.center(), Default::default());
        test.run_until_parked();
        assert_eq!(page(test), None);
        // Return to editing also works by keyboard.
        for _ in 0..16 {
            if test.update(|w, c| {
                let panel = studio.read(c).in_memory.as_ref().unwrap();
                panel.controls.back.is_focused(w)
            }) {
                break;
            }
            test.simulate_keystrokes("tab");
            test.run_until_parked();
        }
        test.simulate_keystrokes("enter");
        test.run_until_parked();
        studio.read_with(test, |s, _| {
            assert!(s.in_memory.is_none());
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
    }
}

#[gpui::test]
fn a_long_step_trace_turns_pages_by_keyboard_and_pointer(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s: &str| Id::new(s).unwrap();
    for (locale, bounds) in [
        (Locale::En, (1440., 900.)),
        (Locale::Vi, (1024., 768.)),
        (Locale::Vi, (640., 430.)),
    ] {
        let vars = vec![Variable {
            id: id("kept"),
            name: "kept".into(),
            ty: Scalar::Text,
            scope: Scope::Output,
        }];
        let body = (0..60)
            .map(|i| Node::Action {
                id: id(&format!("trim_{i}")),
                action: Action::catalog(
                    "text.trim",
                    1,
                    Bindings {
                        inputs: [("text".into(), Input::Text("x".into()))].into(),
                        outputs: [("text".into(), id("kept"))].into(),
                    },
                )
                .unwrap(),
            })
            .collect();
        let doc = WorkflowDocument::with_variables(id("trace"), 0, body, vars).unwrap();
        let draft = Draft::new(WorkflowDraft::new("Trace", EditorSession::new(doc)));
        let (studio, test) = run_draft(app, draft, (locale, false), bounds);
        wait_for(test, "run-results-reading");
        let tab = test.debug_bounds("run-dock-debugger").unwrap();
        test.simulate_click(tab.center(), Default::default());
        test.run_until_parked();
        assert!(test.debug_bounds("run-trace-event-50").is_some());
        assert!(test.debug_bounds("run-trace-event-51").is_none());
        // Tab: reading, then the only pager control that leads anywhere.
        test.simulate_keystrokes("tab right");
        test.run_until_parked();
        assert!(test.debug_bounds("run-trace-event-50").is_none());
        assert!(test.debug_bounds("run-trace-event-51").is_some());
        test.simulate_keystrokes("tab tab");
        test.run_until_parked();
        let next = test.debug_bounds("run-trace-next").unwrap().center();
        let view = test.debug_bounds("run-results-reading").unwrap();
        assert!(view.contains(&next));
        test.simulate_keystrokes("enter");
        test.run_until_parked();
        assert!(test.debug_bounds("run-trace-event-120").is_some());
        assert!(test.debug_bounds("run-trace-event-100").is_none());
        assert!(test.debug_bounds("run-trace-next").is_none());
        test.simulate_keystrokes("left");
        test.run_until_parked();
        assert!(test.debug_bounds("run-trace-event-51").is_some());
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));
    }
}
