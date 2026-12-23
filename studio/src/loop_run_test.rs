// Mounted runs of loops. Included by the in_memory_run tests.
fn loop_run_draft(files: &str, lines: &str) -> Draft {
    let raw = serde_json::json!({"schema_version":1,"workflow_id":"loop_run","name":"Loop run",
        "revision":0,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"files","name":"Files","type":"List","scope":"local"},
            {"id":"lines","name":"Lines","type":"List","scope":"local"},
            {"id":"file","name":"File","type":"Text","scope":"local"},
            {"id":"line","name":"Line","type":"Text","scope":"local"},
            {"id":"one","name":"One","type":"Text","scope":"local"},
            {"id":"two","name":"Two","type":"Text","scope":"local"}],
        "body":[loop_split("make_files","files",files), loop_split("make_lines","lines",lines),
            {"kind":"for_each","id":"outer","items":"files","item":"file","body":[
                loop_replace("swap","file","one"),
                {"kind":"for_each","id":"inner","items":"lines","item":"line","body":[
                    loop_replace("swap_line","line","two")]}]}]});
    let bytes = serde_json::to_vec(&raw).unwrap();
    let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
        lensweft_editor::workflow::decode(&bytes).unwrap()
    else {
        panic!("editable loop fixture")
    };
    Draft::new(workflow)
}

fn loop_split(id: &str, output: &str, value: &str) -> serde_json::Value {
    serde_json::json!({"kind":"action","id":id,"action":"text.split","version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":value}},
                  "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}},
        "outputs":{"parts":output}})
}

fn loop_replace(id: &str, source: &str, output: &str) -> serde_json::Value {
    serde_json::json!({"kind":"action","id":id,"action":"text.replace","version":1,
        "inputs":{"text":{"kind":"variable","id":source},
                  "from":{"kind":"literal","value":{"type":"Text","value":"SECRET"}},
                  "to":{"kind":"literal","value":{"type":"Text","value":"x".repeat(2000)}}},
        "outputs":{"text":output}})
}

fn loop_draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
}

fn loop_mount<'a>(
    app: &'a mut TestAppContext,
    draft: Draft,
    locale: Locale,
    (width, height): (f32, f32),
) -> (gpui::Entity<Studio>, &'a mut VisualTestContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(width), px(height)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        s.document.editable_mut().unwrap().view = View::Steps;
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    loop_draw(test);
    (studio, test)
}

fn loop_finish(test: &mut VisualTestContext) {
    for _ in 0..40 {
        test.executor().advance_clock(Duration::from_millis(20));
        loop_draw(test);
        if test.debug_bounds("run-results-reading").is_some() {
            return;
        }
    }
    panic!("the loop run never finished");
}

fn loop_tree(test: &mut VisualTestContext) -> String {
    test.update(|w, _| w.debug_a11y_tree_json().unwrap())
}

#[gpui::test]
fn loop_run_names_nested_items_and_keeps_values_withheld(app: &mut TestAppContext) {
    for (locale, extent) in [
        (Locale::En, (1440., 900.)),
        (Locale::Vi, (1024., 768.)),
        (Locale::En, (640., 430.)),
    ] {
        let draft = loop_run_draft("a,b", "p,q,HIDDEN");
        let (studio, test) = loop_mount(app, draft, locale, extent);
        test.simulate_keystrokes("ctrl-f5");
        loop_draw(test);
        test.simulate_keystrokes("enter");
        loop_finish(test);
        studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            assert_eq!(
                active.report.as_ref().unwrap().terminal,
                runtime_v1::Terminal::Succeeded
            );
            let summary = active.summary.as_ref().unwrap();
            let id = |v: &str| Id::new(v).unwrap();
            let (outer, inner) = match locale {
                Locale::En => ("item 2 of 2", "item 2 of 2 › item 3 of 3"),
                Locale::Vi => ("phần tử 2/2", "phần tử 2/2 › phần tử 3/3"),
            };
            assert_eq!(summary.progress(&id("outer")).as_deref(), Some(outer));
            assert_eq!(summary.progress(&id("inner")).as_deref(), Some(inner));
            assert_eq!(summary.progress(&id("swap_line")), None, "finished step");
            assert_eq!(s.run_loop_progress(&id("outer")).as_deref(), Some(outer));
        });
        let shown = loop_tree(test);
        assert!(shown.contains(match locale {
            Locale::En => "item 2 of 2",
            Locale::Vi => "phần tử 2/2",
        }));
        assert!(!shown.contains("HIDDEN"), "an item value is on screen");
    }
}

#[gpui::test]
fn loop_run_empty_list_says_no_items(app: &mut TestAppContext) {
    // A slice of zero items is a real empty list.
    for locale in [Locale::En, Locale::Vi] {
        let mut raw: serde_json::Value =
            serde_json::from_slice(&loop_run_draft("a", "b").workflow_bytes()).unwrap();
        raw["body"][0] = serde_json::json!({"kind":"action","id":"make_files","action":"list.slice",
            "version":1,
            "inputs":{"parts":{"kind":"variable","id":"lines"},
                      "start":{"kind":"literal","value":{"type":"Integer","value":0}},
                      "count":{"kind":"literal","value":{"type":"Integer","value":0}}},
            "outputs":{"parts":"files"}});
        let body = raw["body"].as_array_mut().unwrap();
        body.swap(0, 1);
        let bytes = serde_json::to_vec(&raw).unwrap();
        let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
            lensweft_editor::workflow::decode(&bytes).unwrap()
        else {
            panic!("editable empty-list fixture")
        };
        let (studio, test) = loop_mount(app, Draft::new(workflow), locale, (1440., 900.));
        test.simulate_keystrokes("ctrl-f5");
        loop_draw(test);
        test.simulate_keystrokes("enter");
        loop_finish(test);
        let progress = studio.read_with(test, |s, _| s.run_loop_progress(&Id::new("outer").unwrap()));
        assert_eq!(
            progress.as_deref(),
            Some(locale.label(Msg::Source("no items", "không có phần tử")))
        );
    }
}

#[gpui::test]
fn loop_run_failure_names_step_and_item(app: &mut TestAppContext) {
    // Each SECRET grows to 2,000 bytes, so the second file exceeds the Text limit.
    for (locale, extent) in [(Locale::En, (1440., 900.)), (Locale::Vi, (640., 430.))] {
        let big = "SECRET".repeat(12);
        let draft = loop_run_draft(&format!("a,{big}"), "p,q");
        let (studio, test) = loop_mount(app, draft, locale, extent);
        test.simulate_keystrokes("ctrl-f5");
        loop_draw(test);
        test.simulate_keystrokes("enter");
        loop_finish(test);
        let expected = match locale {
            Locale::En => "item 2 of 2",
            Locale::Vi => "phần tử 2/2",
        };
        studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let report = active.report.as_ref().unwrap();
            assert!(matches!(report.terminal, runtime_v1::Terminal::Failed(_)));
            let summary = active.summary.as_ref().unwrap();
            // It completed for item 1, but the last run of the step decides.
            assert_eq!(summary.failed_step(), Some(&Id::new("swap").unwrap()));
            let text = summary.loop_failure(report, locale).unwrap();
            assert!(text.contains(expected) && text.contains(
                s.document.editable().unwrap().localized_title(
                    &s.document.editable().unwrap().document().body()[2].branch(
                        lensweft_editor::Branch::Body).unwrap()[0], locale)), "{text}");
        });
        assert!(test.debug_bounds("run-results-loop-failure").is_some());
        let shown = loop_tree(test);
        assert!(shown.contains(expected));
        assert!(!shown.contains("SECRETSECRET"), "an item value is on screen");
    }
}

#[gpui::test]
fn loop_run_live_item_then_stop_during_item_two(app: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let draft = loop_run_draft("a,b,c", "p");
        let (studio, test) = loop_mount(app, draft, locale, (1024., 768.));
        test.simulate_keystrokes("ctrl-f5");
        loop_draw(test);
        studio.read_with(test, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            panel.hold_terminal_delivery.set(true);
            panel.observation_batch_limit.set(1);
        });
        test.simulate_keystrokes("enter");
        let outer = Id::new("outer").unwrap();
        let second = match locale {
            Locale::En => "item 2 of 3",
            Locale::Vi => "phần tử 2/3",
        };
        let mut live = None;
        for _ in 0..24 {
            loop_draw(test);
            live = studio.read_with(test, |s, _| s.run_loop_progress(&outer));
            if live.as_deref() == Some(second) {
                break;
            }
            test.executor().advance_clock(Duration::from_millis(16));
        }
        assert_eq!(live.as_deref(), Some(second));
        assert!(loop_tree(test).contains(second), "live text on screen");
        test.simulate_keystrokes("shift-f5");
        loop_draw(test);
        // TestApp runs the whole Runtime task at once, so its own Stop check
        // has passed. Runtime proves that fence in its tests; here the exact
        // stopped trace is delivered through the real publication gate.
        studio.update_in(test, |s, w, c| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            assert!(active.requested_stop);
            let event = |node: &str, phase| runtime_v1::Event {
                node: Id::new(node).unwrap(),
                phase,
            };
            let item = |number| Phase::Iteration { number, total: 3 };
            let report = RunReport {
                workflow_id: active.workflow.clone(),
                revision: active.revision,
                generation: active.identity.run.get(),
                terminal: runtime_v1::Terminal::Stopped,
                rejected_node: None,
                events: vec![
                    event("outer", Phase::Started),
                    event("outer", item(1)),
                    event("swap", Phase::Started),
                    event("swap", Phase::Completed),
                    event("outer", item(2)),
                    event("swap", Phase::Started),
                ],
                outputs: vec![],
            };
            let (receipt, run) = (active.receipt.clone(), active.identity.run);
            s.apply_in_memory_observation(&receipt, run, vec![], (Some(report), false), w, c);
        });
        loop_draw(test);
        studio.read_with(test, |s, _| {
            assert_eq!(s.run_loop_progress(&outer).as_deref(), Some(second));
            let swap = Id::new("swap").unwrap();
            assert_eq!(s.run_loop_progress(&swap).as_deref(), Some(second));
        });
        assert!(loop_tree(test).contains(second));
    }
}

#[gpui::test]
fn loop_run_limit_names_the_loop_in_plain_words(app: &mut TestAppContext) {
    // 150 outer and 150 inner items pass 10,000 executed steps.
    for locale in [Locale::En, Locale::Vi] {
        let many = vec!["a"; 150].join(",");
        let draft = loop_run_draft(&many, &many);
        let (_studio, test) = loop_mount(app, draft, locale, (1440., 900.));
        test.simulate_keystrokes("ctrl-f5");
        loop_draw(test);
        test.simulate_keystrokes("enter");
        loop_finish(test);
        let shown = loop_tree(test);
        let expected = match locale {
            Locale::En => "Line in Lines” after 10,000 steps",
            Locale::Vi => "Line trong Lines” sau 10.000 bước",
        };
        assert!(shown.contains(expected), "{expected}");
        for (failure, words) in [
            (runtime_v1::Failure::LoopItemLimit, ["more than 1,000 items", "hơn 1.000 phần tử"]),
            (runtime_v1::Failure::ExecutedStepLimit, ["10,000 steps", "10.000 bước"]),
            (runtime_v1::Failure::Limit, ["data grew too large", "dữ liệu quá lớn"]),
        ] {
            let text = loop_progress::limit(failure, "Files", locale).unwrap();
            assert!(text.contains("“Files”") && text.contains(words[usize::from(locale == Locale::Vi)]));
        }
    }
}
