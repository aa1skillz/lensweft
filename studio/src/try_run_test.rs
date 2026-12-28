// Mounted runs of Try. Included by the in_memory_run tests; uses `loop_mount`.

/// The step in the Try makes a text that is longer than a step may give, when
/// `text` has twelve words to replace.
fn try_run_draft(text: &str) -> Draft {
    let raw = serde_json::json!({"schema_version":1,"workflow_id":"try_run","name":"Try run",
        "revision":0,"resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"source","name":"Source","type":"List","scope":"local"},
            {"id":"word","name":"Word","type":"Text","scope":"local"},
            {"id":"one","name":"One","type":"Text","scope":"local"},
            {"id":"two","name":"Two","type":"Text","scope":"local"}],
        "body":[loop_split("make","source",text),
            {"kind":"for_each","id":"each","items":"source","item":"word","body":[
                {"kind":"try","id":"tried","version":1,"attempts":2,"wait_seconds":0,
                    "body":[loop_replace("risky","word","one")],
                    "catch":[loop_split("instead","source2","b")]}]}]});
    let mut raw = raw;
    raw["variables"].as_array_mut().unwrap().push(
        serde_json::json!({"id":"source2","name":"Other","type":"List","scope":"local"}));
    let bytes = serde_json::to_vec(&raw).unwrap();
    let lensweft_editor::workflow::OpenedWorkflow::Editable(workflow) =
        lensweft_editor::workflow::decode(&bytes).unwrap()
    else {
        panic!("editable Try fixture")
    };
    Draft::new(workflow)
}

#[gpui::test]
fn a_run_that_went_on_after_an_error_says_so(app: &mut TestAppContext) {
    let big = "SECRET".repeat(12);
    for (locale, extent) in [
        (Locale::En, (1440., 900.)),
        (Locale::Vi, (1024., 768.)),
        (Locale::En, (640., 430.)),
    ] {
        let (studio, test) = loop_mount(app, try_run_draft(&big), locale, extent);
        let kept = tempfile::tempdir().unwrap();
        let list = Rc::new(crate::run_log::Keeper::open(kept.path().into()));
        studio.update(test, |s, _| s.run_log = Some(list.clone()));
        test.simulate_keystrokes("ctrl-f5");
        loop_finish(test);
        // The list of runs does not call it a run without errors either.
        assert!(list.flush(Duration::from_secs(10)));
        let runs = list.snapshot().runs;
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].end, crate::run_log::End::FinishedAfterErrors);
        assert_eq!((&runs[0].step, runs[0].error), (&None, None));
        studio.read_with(test, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            assert_eq!(report.caught.len(), 1);
            assert_eq!((report.caught[0].failed, report.caught[0].gave_up), (2, 1));
            let summary = s.results_summary().unwrap();
            let mark = |v: &str| summary.terminal_mark(&Id::new(v).unwrap());
            assert_eq!(mark("risky"), Some(run_summary::TerminalMark::Caught));
            assert_eq!(mark("instead"), Some(run_summary::TerminalMark::Completed));
            assert_eq!(mark("tried"), Some(run_summary::TerminalMark::Completed));
            assert_eq!(summary.failed_step(), None, "the run did not end there");
        });
        assert!(test.debug_bounds("run-results-caught-0").is_some());
        let shown = loop_tree(test);
        assert!(shown.contains(match locale {
            Locale::En => "The run went on after an error",
            Locale::Vi => "Lượt chạy đã đi tiếp sau lỗi",
        }));
        assert!(!shown.contains("SECRETSECRET"), "a value is on screen");
        // A run that ended before the next attempt neither went on nor worked.
        studio.read_with(test, |s, _| {
            let mut caught = s.last_report().unwrap().caught[0].clone();
            caught.gave_up = 0;
            let words = |ended| run_results::caught_outcome(ended, &caught, Locale::En);
            let (done, stopped) = (runtime_v1::Terminal::Succeeded, runtime_v1::Terminal::Stopped);
            assert_eq!(words(done), "Worked after trying again");
            assert_eq!(words(stopped), "An attempt failed");
        });
        // Beside how it ended, so that nobody takes it for a run without errors.
        assert!(shown.contains(match locale {
            Locale::En => "s, went on after an error",
            Locale::Vi => "giây, đã đi tiếp sau lỗi",
        }));
        // The step is one press away.
        let reading = test.debug_bounds("result-reading").unwrap();
        let show = test.debug_bounds("result-caught-show-0").unwrap().center();
        if !reading.contains(&show) {
            test.simulate_event(gpui::ScrollEvent {
                position: reading.center(),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), reading.center().y - show.y)),
                ..Default::default()
            });
            loop_draw(test);
        }
        let show = test.debug_bounds("result-caught-show-0").unwrap().center();
        assert!(reading.contains(&show), "{extent:?}: {show:?} in {reading:?}");
        test.simulate_click(show, Modifiers::default());
        loop_draw(test);
        studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected, Some(Id::new("risky").unwrap()));
        });
    }
}

#[gpui::test]
fn a_try_without_an_error_says_nothing(app: &mut TestAppContext) {
    let (studio, test) = loop_mount(app, try_run_draft("a"), Locale::En, (1440., 900.));
    test.simulate_keystrokes("ctrl-f5");
    loop_finish(test);
    studio.read_with(test, |s, _| {
        assert!(s.last_report().unwrap().caught.is_empty());
        let summary = s.results_summary().unwrap();
        let mark = |v: &str| summary.terminal_mark(&Id::new(v).unwrap());
        assert_eq!(mark("risky"), Some(run_summary::TerminalMark::Completed));
        assert_eq!(mark("instead"), Some(run_summary::TerminalMark::NotTaken));
    });
    assert!(test.debug_bounds("run-results-caught-0").is_none());
}

/// Both lanes are on the canvas and in the list, and the document stays as it is.
#[gpui::test]
fn a_try_is_drawn_with_two_lanes_and_can_be_moved_copied_and_deleted(app: &mut TestAppContext) {
    let draft = try_run_draft("a");
    let node = Id::new("tried").unwrap();
    let (studio, test) = loop_mount(app, draft, Locale::En, (1440., 900.));
    for view in [View::Steps, View::Flowchart] {
        studio.update(test, |s, c| {
            s.document.editable_mut().unwrap().view = view;
            c.notify();
        });
        loop_draw(test);
        let shown = loop_tree(test);
        assert!(shown.contains("Try"), "{shown}");
    }
    studio.update(test, |s, _| {
        let draft = s.document.editable_mut().unwrap();
        let before = draft.workflow_bytes();
        let nodes = |draft: &Draft| {
            let raw: serde_json::Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
            raw["body"][1]["body"].as_array().unwrap().len()
        };
        assert_eq!(nodes(draft), 1);
        draft.selected = Some(node.clone());
        draft
            .duplicate_action(&draft.action_target().unwrap())
            .unwrap();
        assert_eq!(nodes(draft), 2);
        draft.undo().unwrap();
        assert_eq!(nodes(draft), 1);
        draft.selected = Some(node.clone());
        draft
            .delete_action(&draft.action_target().unwrap())
            .unwrap();
        assert_eq!(nodes(draft), 0);
        draft.undo().unwrap();
        let same = |bytes: &[u8]| {
            let mut raw: serde_json::Value = serde_json::from_slice(bytes).unwrap();
            raw["revision"] = 0.into();
            raw
        };
        assert_eq!(same(&draft.workflow_bytes()), same(&before));
    });
}
