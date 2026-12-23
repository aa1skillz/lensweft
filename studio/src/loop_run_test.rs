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

/// The real worker is held inside its second item, then the user stops it.
#[gpui::test]
fn loop_run_observer_and_trace_name_the_round_of_a_real_stop(app: &mut TestAppContext) {
    // make_files 1-2, make_lines 3-4, outer 5, item 1 is 6 to 13, item 2 is 14.
    const HELD: usize = 15;
    for (locale, extent) in OBSERVER_SIZES {
        let draft = loop_run_draft("a,b,c", "p");
        let before = draft.workflow_bytes();
        let (studio, test) = loop_mount(app, draft, locale, extent);
        test.simulate_keystrokes("ctrl-f5");
        loop_draw(test);
        let (reached, worker_reached) = mpsc::channel();
        let (resume, worker_resume) = mpsc::channel();
        studio.read_with(test, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            *panel.worker_pause.borrow_mut() = Some(observer::WorkerPause {
                after: HELD - 1,
                reached,
                resume: worker_resume,
            });
        });
        test.simulate_keystrokes("enter");
        test.run_until_parked();
        worker_reached
            .recv_timeout(Duration::from_secs(30))
            .expect("the worker is inside item 2");
        for _ in 0..4 {
            test.executor().advance_clock(Duration::from_millis(20));
            loop_draw(test);
        }
        let (first, second) = match locale {
            Locale::En => ("item 1 of 3", "item 2 of 3"),
            Locale::Vi => ("phần tử 1/3", "phần tử 2/3"),
        };
        let id = |v: &str| Id::new(v).unwrap();
        let progress = |s: &Studio, node: &str| s.run_loop_progress(&id(node));
        studio.read_with(test, |s, _| {
            assert_eq!(progress(s, "outer").as_deref(), Some(second));
            assert_eq!(progress(s, "swap").as_deref(), Some(second));
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            assert!(active.report.is_none() && !active.missed_events);
        });
        assert!(loop_tree(test).contains(second), "live text on screen");

        // The observer shows the newest six: events 10 to 15.
        click_on(test, "runtime-v1-observe");
        loop_draw(test);
        let title = locale.label(crate::catalog::LOOP_TITLE);
        let row = |number: usize, round: &str| format!("{number} · {title} · outer · {round}");
        let shown = loop_tree(test);
        assert!(shown.contains(&row(14, second)), "the observer names item 2");
        assert!(!shown.contains(&row(6, first)));

        test.simulate_keystrokes("shift-f5");
        test.run_until_parked();
        resume.send(()).expect("the worker still waits");
        // The worker is a real thread here: give it real time to report.
        for _ in 0..3_000 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
            if test.debug_bounds("run-results-reading").is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        loop_draw(test);
        studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let report = active.report.as_ref().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Stopped);
            assert_eq!(report.events.len(), HELD, "nothing ran after Stop");
            assert_eq!(progress(s, "outer").as_deref(), Some(second));
            assert_eq!(progress(s, "swap").as_deref(), Some(second));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
        click_on(test, "run-dock-debugger");
        loop_draw(test);
        // The results also say which list the loop reads.
        let caption = locale.label(Msg::Source("File in Files", "File trong Files"));
        let row = |number: usize, round: &str| {
            format!("{number} · {title} · {caption} · outer · {round}")
        };
        let shown = loop_tree(test);
        assert!(shown.contains(&row(6, first)), "the trace names item 1");
        assert!(shown.contains(&row(14, second)), "the trace names item 2");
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
