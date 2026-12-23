// Independent review: item numbers of nested and empty loops, and what a
// failure outside any loop says. Included by the in_memory_run tests.
fn review3_editable(raw: &serde_json::Value) -> Draft {
    let bytes = serde_json::to_vec(raw).unwrap();
    let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
        lensweft_editor::workflow::decode(&bytes).unwrap()
    else {
        panic!("editable review fixture")
    };
    Draft::new(workflow)
}

fn review3_run(test: &mut VisualTestContext) {
    test.simulate_keystrokes("ctrl-f5");
    loop_finish(test);
}

#[gpui::test]
fn review3_empty_inner_loop_does_not_claim_an_item_of_the_outer_loop(app: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        // "lines" is an empty slice of "files", so the inner loop never iterates.
        let mut raw: serde_json::Value =
            serde_json::from_slice(&loop_run_draft("a,b", "unused").workflow_bytes()).unwrap();
        raw["body"][1] = serde_json::json!({"kind":"action","id":"make_lines","action":"list.slice",
            "version":1,
            "inputs":{"parts":{"kind":"variable","id":"files"},
                      "start":{"kind":"literal","value":{"type":"Integer","value":0}},
                      "count":{"kind":"literal","value":{"type":"Integer","value":0}}},
            "outputs":{"parts":"lines"}});
        let (studio, test) = loop_mount(app, review3_editable(&raw), locale, (1440., 900.));
        review3_run(test);
        let inner = studio.read_with(test, |s, _| s.run_loop_progress(&Id::new("inner").unwrap()));
        let none = locale.label(Msg::Source("no items", "không có phần tử"));
        assert!(
            inner.as_deref().is_some_and(|text| text.contains(none)),
            "the empty inner loop reads {inner:?}"
        );
    }
}

/// The real worker is held in item 2 of the outer loop, before the inner loop
/// starts again.
#[gpui::test]
fn review3_live_inner_loop_drops_the_number_of_the_previous_outer_item(app: &mut TestAppContext) {
    for (locale, stale) in [
        (Locale::En, "item 2 of 3 › item 1 of 1"),
        (Locale::Vi, "phần tử 2/3 › phần tử 1/1"),
    ] {
        let (studio, test) = loop_mount(app, loop_run_draft("a,b,c", "p"), locale, (1440., 900.));
        // Open setup itself: Run would start this workflow before it is held.
        open_run_setup(&studio, test);
        loop_draw(test);
        let (reached, worker_reached) = mpsc::channel();
        let (resume, worker_resume) = mpsc::channel();
        studio.read_with(test, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            *panel.worker_pause.borrow_mut() = Some(observer::WorkerPause {
                after: 14,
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
        let (inner, latest) = studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let latest = active.latest().unwrap().event.node.as_str().to_owned();
            (s.run_loop_progress(&Id::new("inner").unwrap()), latest)
        });
        resume.send(()).expect("the worker still waits");
        assert_eq!(latest, "swap", "the inner loop has not started for item 2");
        assert_ne!(
            inner.as_deref(),
            Some(stale),
            "the inner loop shows the item it had for outer item 1"
        );
    }
}

#[gpui::test]
fn review3_a_failure_outside_any_loop_does_not_blame_a_loop(app: &mut TestAppContext) {
    // One Replace, no loop. Its result exceeds the Text limit.
    for (locale, word) in [(Locale::En, "loop"), (Locale::Vi, "vòng lặp")] {
        let mut raw: serde_json::Value =
            serde_json::from_slice(&loop_run_draft("a", "b").workflow_bytes()).unwrap();
        let mut replace = loop_replace("swap", "file", "one");
        replace["inputs"]["text"] = serde_json::json!(
            {"kind":"literal","value":{"type":"Text","value":"SECRET".repeat(12)}});
        raw["body"] = serde_json::json!([replace]);
        raw["name"] = "Review".into();
        raw["workflow_id"] = "review".into();
        raw["variables"] =
            serde_json::json!([{"id":"one","name":"One","type":"Text","scope":"local"}]);
        let (studio, test) = loop_mount(app, review3_editable(&raw), locale, (1440., 900.));
        review3_run(test);
        studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            assert_eq!(
                active.report.as_ref().unwrap().terminal,
                runtime_v1::Terminal::Failed(runtime_v1::Failure::Limit)
            );
        });
        click_on(test, "run-dock-tool-problems");
        loop_draw(test);
        let shown = loop_tree(test);
        let at = shown.find("“").map(|at| {
            let start = shown[..at].rfind('"').unwrap_or(0);
            shown[start..].chars().take(160).collect::<String>()
        });
        assert!(
            !shown.contains(&format!("{word} “")),
            "the workflow has no loop, but Problems says: {at:?}"
        );
    }
}
