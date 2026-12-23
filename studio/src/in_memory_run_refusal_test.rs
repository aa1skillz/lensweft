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
            action: Action::Log {
                message: "never run".into(),
            },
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
        test.simulate_click(
            test.debug_bounds("runtime-v1-submit").unwrap().center(),
            Default::default(),
        );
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
                ] {
                    assert!(ax.contains(profile), "{profile}");
                }
                assert!(!ax.contains("file.read_text v1"));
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
