/// "month" reads the orders of one month from the file that the call names.
fn two_months(may: &std::path::Path, june: &std::path::Path) -> Wire {
    let call = |id: &str, path: &std::path::Path, to: &str| {
        json!({"id":id,"kind":"call","version":1,"subflow":"month",
            "inputs":{"path":literal(path)},"outputs":{"orders":to}})
    };
    let mut flow = flow(
        json!([table("may", "output"), table("june", "output")]),
        json!([call("one", may, "may"), call("two", june, "june")]),
    );
    flow["subflows"] = json!([{"id":"month","name":"Orders of a month",
        "layout":{"positions":{}},
        "variables":[{"id":"path","name":"File","type":"FilePath","scope":"input"},
            table("orders", "output")],
        "body":[read_step("inside", json!({"kind":"variable","id":"path"}), "orders")]}]);
    flow
}

/// Each call asks for its own file, and what goes wrong inside one is said at
/// the step that calls, which is the one that the user sees.
#[gpui::test]
fn a_subflow_runs_with_the_file_of_each_call(app: &mut TestAppContext) {
    let folder = folder();
    let (may, june) = (folder.path().join("may.csv"), folder.path().join("june.csv"));
    for changed in [false, true] {
        std::fs::write(&may, ROWS).unwrap();
        std::fs::write(&june, "Region,Item\nWest,Jar\n").unwrap();
        let (studio, cx) = mount(app, &two_months(&may, &june), Locale::En, false);
        let kept = tempfile::tempdir().unwrap();
        studio.update(cx, |s, _| {
            s.run_log = Some(crate::run_log::Keeper::open(kept.path().into()).into());
        });
        assert!(says(cx, "Orders of a month"), "the step has the name of the subflow");
        setup(cx);
        assert!(cx.debug_bounds("run-file-1").is_some(), "one file for each call");
        assert!(says(cx, "Orders of a month › Read CSV"));
        click(cx, "run-file-confirm-0");
        click(cx, "run-file-confirm-1");
        if changed {
            std::fs::write(&june, "Region,Item\nWest,Secret\n").unwrap();
        }
        click(cx, "runtime-v1-submit");
        wait_for(cx, "run-results-status");
        settle(cx);
        let inside = cx.debug_bounds("flowchart-stopped-inside-two");
        assert_eq!(inside.is_some(), changed, "the card says where it stopped");
        assert!(cx.debug_bounds("flowchart-stopped-inside-one").is_none());
        assert_eq!(says(cx, "Stopped at step 1 of 1"), changed);
        if changed {
            assert!(says(cx, "Open step 1"));
            click(cx, "run-results-show-step");
            assert!(cx.debug_bounds("subflow-frame").is_some());
            assert!(cx.debug_bounds("r4-run-inside-mark-inside").is_some());
            click(cx, "back-to-call");
            assert!(cx.debug_bounds("subflow-frame").is_none());
        }
        studio.read_with(cx, |s, _| {
            let report = s.last_report().unwrap();
            let summary = s.results_summary().unwrap();
            let mark = |id: &str| summary.terminal_mark(&Id::new(id).unwrap());
            assert_eq!(mark("one"), Some(run_summary::TerminalMark::Completed));
            let seen = |event: &runtime_v1::Event| event.node.as_str() != "inside";
            assert!(report.events.iter().all(seen));
            let log = s.run_log.as_ref().unwrap();
            assert!(log.flush(Duration::from_secs(60)));
            let run = log.snapshot().runs.remove(0);
            if changed {
                assert_eq!(report.rejected_node, Some(Id::new("two").unwrap()));
                assert_eq!(summary.failed_step(), report.rejected_node.as_ref());
                let step = run.step.unwrap();
                assert_eq!((step.number, &step.name[..]), (2, "Orders of a month"));
            } else {
                assert_eq!(mark("two"), Some(run_summary::TerminalMark::Completed));
                let rows = report.outputs.iter().map(|(_, value)| match value {
                    Value::Table(table) => table.rows().len(),
                    _ => 0,
                });
                assert_eq!(rows.collect::<Vec<_>>(), [4, 1]);
                assert_eq!(run.step, None);
            }
        });
    }
}
