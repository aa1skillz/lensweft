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

/// "check" compares the orders that the call gives with invoices.csv. With
/// `deep`, one step of the workflow runs a subflow that calls it.
fn month_end(folder: &std::path::Path, deep: bool) -> Wire {
    let column = |table: &str, name: &str| {
        let side = usize::from(table == "invoices") * 4;
        let at = |more: usize| format!("{:016x}", side + more);
        json!({"table_id":table,"provider_id":"session_2",
            "schema_id":format!("schema_session_2_{}", at(1)),
            "schema_revision":format!("revision_session_2_{}", at(2)),
            "column_id":format!("column_session_2_{}:{name}", at(3 + usize::from(name != "id")))})
    };
    let text = json!({"kind":"text","ignore_case":false});
    let as_text = json!({"left":text,"right":text,"ignore_spaces":false});
    let options = json!({
        "pairs":[{"left":column("orders","id"),"right":column("invoices","id"),
            "compare":as_text}],
        "values":[{"left":column("orders","amount"),"right":column("invoices","amount"),
            "compare":as_text,"label":"amount",
            "left_name":"amount (Orders)","right_name":"amount (Invoices)"}],
        "rows":"different",
        "status":{"name":"Difference","only_left":"Only in Orders",
            "only_right":"Only in Invoices","same":"Same"}});
    let named = |id: &str, name: &str, scope: &str| {
        json!({"id":id,"name":name,"type":"DataTable","scope":scope})
    };
    let check = json!({"id":"check","name":"Compare","layout":{"positions":{}},
        "variables":[named("orders","Orders","input"),named("invoices","Invoices","local"),
            named("differences","Differences","output")],
        "body":[read_step("read", literal(&folder.join("invoices.csv")), "invoices"),
            {"id":"compare","kind":"action","action":"data.join","version":3,
                "inputs":{"left":{"kind":"variable","id":"orders"},
                    "right":{"kind":"variable","id":"invoices"},
                    "options":{"kind":"literal","value":{"type":"JSON","value":options}}},
                "outputs":{"table":"differences"}}]});
    let steps = json!([
        read_step("first", literal(&folder.join("orders.csv")), "all"),
        {"id":"calls","kind":"call","version":1,"subflow":"check",
            "inputs":{"orders":{"kind":"variable","id":"all"}},"outputs":{"differences":"found"}}]);
    let kept = json!([named("all", "All orders", "local"), named("found", "Differences", "output"),
        {"id":"many","name":"Many","type":"Integer","scope":"input",
            "default":{"type":"Integer","value":7}}]);
    if !deep {
        let mut flow = flow(kept, steps);
        flow["subflows"] = json!([check]);
        return flow;
    }
    let mut flow = flow(
        json!([named("answer", "Differences", "output")]),
        json!([{"id":"whole","kind":"call","version":1,"subflow":"month","inputs":{},
            "outputs":{"found":"answer"}}]),
    );
    let month = json!({"id":"month","name":"Month end","layout":{"positions":{}},
        "variables":[kept[0],kept[1]],"body":steps});
    // The one that is called stands first.
    flow["subflows"] = json!([check, month]);
    flow
}

fn run_month_end<'a>(
    app: &'a mut TestAppContext,
    folder: &std::path::Path,
    wire: &Wire,
    locale: Locale,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    std::fs::write(folder.join("orders.csv"), "id,amount\nA1,5\nA2,6\n").unwrap();
    std::fs::write(folder.join("invoices.csv"), "id,amount\nA1,5\nA2,6\nA2,7\n").unwrap();
    let (studio, cx) = mount(app, wire, locale, false);
    setup(cx);
    click(cx, "run-file-confirm-0");
    click(cx, "run-file-confirm-1");
    click(cx, "runtime-v1-submit");
    wait_for(cx, "run-results-status");
    settle(cx);
    (studio, cx)
}

/// Inside a subflow too, the reason names the table, the column and the rows,
/// and tells of no other kind of step.
#[gpui::test]
fn a_comparison_in_a_subflow_names_the_rows_that_stopped_it(app: &mut TestAppContext) {
    let words = [
        (
            Locale::En,
            "Invoices has the same id in more than one row: “A2” (rows 3 and 4). \
             Compare tables needs each id once.",
        ),
        (
            Locale::Vi,
            "Invoices có nhiều hàng trùng id: “A2” (hàng 3 và 4). \
             So sánh bảng cần mỗi id chỉ có một hàng.",
        ),
    ];
    for (locale, words) in words {
        let folder = folder();
        let (_, cx) = run_month_end(app, folder.path(), &month_end(folder.path(), false), locale);
        assert!(says(cx, words), "{locale:?}");
        assert!(!says(cx, "Join tables needs") && !says(cx, "cần một lần ở bảng thứ hai"), "{locale:?}");
    }
}

/// Properties says once what the step runs, and opening it comes first.
#[gpui::test]
fn the_steps_of_a_subflow_are_opened_from_the_first_button(app: &mut TestAppContext) {
    let folder = folder();
    let (_, cx) = run_month_end(app, folder.path(), &month_end(folder.path(), false), Locale::En);
    let bounds = |cx: &mut VisualTestContext, key| cx.debug_bounds(key).unwrap();
    let size = bounds(cx, "subflow-size");
    let (open, edit) = (bounds(cx, "open-subflow"), bounds(cx, "call-inputs"));
    // On one line: what it runs, and the way into it.
    assert!(size.right() <= open.left() && size.top() < open.bottom());
    assert!((open.top(), open.left()) < (edit.top(), edit.left()));
}

/// What was asked for is always answered: a value that cannot be kept holds the
/// subflow back, so the canvas shows the step that calls it.
#[gpui::test]
fn open_step_shows_the_step_while_a_value_is_unfinished(app: &mut TestAppContext) {
    let folder = folder();
    let mut wire = month_end(folder.path(), false);
    for at in 0..20 {
        wire["body"].as_array_mut().unwrap().push(json!({
            "id":format!("later{at}"),"kind":"action","action":"system.log","version":1,
            "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"Done"}}},
            "outputs":{}}));
    }
    let (studio, cx) = run_month_end(app, folder.path(), &wire, Locale::En);
    let selected = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| s.document.editable().unwrap().selected.clone())
    };
    // Wide enough for Data beside Results.
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    click(cx, "data-tab");
    click(cx, "data-item-many");
    click(cx, "data-saved");
    keys(cx, "ctrl-a");
    cx.simulate_input("2 5");
    settle(cx);
    // The step is far from here.
    studio.update_in(cx, |s, _, c| {
        s.scroll.set_offset(point(px(0.), px(-1500.)));
        c.notify();
    });
    settle(cx);
    click(cx, "run-results-show-step");
    settle(cx);
    settle(cx);
    assert!(cx.debug_bounds("subflow-frame").is_none(), "the value holds it back");
    assert_eq!(selected(&studio, cx), Some(Id::new("calls").unwrap()));
    let (sight, card) = studio.read_with(cx, |s, _| {
        (s.clear_view(), s.canvas_controls.borrow()["node-calls"].bounds.get())
    });
    assert!(sight.contains(&card.origin), "{card:?} in {sight:?}");
    assert!(cx.debug_bounds("data-saved-wrong").is_some(), "the value is still there to repair");
}

/// A subflow in a subflow has the mark, and its word tells where to look.
#[gpui::test]
fn the_mark_of_a_subflow_in_a_subflow_tells_that_it_stopped_inside(app: &mut TestAppContext) {
    let folder = folder();
    let (_, cx) = run_month_end(app, folder.path(), &month_end(folder.path(), true), Locale::En);
    click(cx, "run-results-show-step");
    assert!(cx.debug_bounds("subflow-frame").is_some());
    assert!(cx.debug_bounds("r4-run-inside-mark-calls").is_some());
    assert!(says(cx, "Stopped inside this subflow"));
}
