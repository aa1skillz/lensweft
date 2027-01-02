/// One piece of work from start to end: which orders are not paid, and which of
/// them are large? It begins with an empty workflow. The files are chosen, joined
/// and narrowed in the forms, the workflow runs, and the answer is saved. Nobody
/// declares a table or an output for it.
#[gpui::test]
fn the_unpaid_orders_are_found_and_saved(app: &mut TestAppContext) {
    use table_form::{Open, PairPart, Part};

    // DH-001 is paid in two parts, DH-002 has other letters and spaces around
    // its number, and DH-099 has no order.
    const ORDERS: &str = "\u{feff}Order,Customer,Date,Amount\n\
        DH-001,Nguyễn Văn An,2026-12-01,1.250.000\n\
        DH-002,Trần Thị Bình,2026-12-01,480.000\n\
        DH-003,\"Lê, Hoàng\",2026-12-03,2.000.000\n\
        DH-004,Phạm Dung,2026-12-05,990.000\n\
        DH-005,Đỗ Minh,2026-12-08,3.100.000\n\
        DH-006,Vũ Hà,2026-12-09,150.000\n";
    const PAYMENTS: &str = "\u{feff}Date,For order,Paid\n\
        2026-12-01,DH-001,1.000.000\n\
        2026-12-02, dh-002 ,480.000\n\
        2026-12-03,DH-099,70.000\n\
        2026-12-09,DH-001,250.000\n\
        2026-12-10,DH-006,150.000\n";

    let directory = folder();
    let files = [("orders", ORDERS), ("payments", PAYMENTS)].map(|(name, text)| {
        let path = directory.path().join(format!("{name}.csv"));
        std::fs::write(&path, text).unwrap();
        path
    });
    let wire = flow(json!([]), json!([]));
    app.update(gpui_component::init);
    let (studio, cx) = mount(app, &wire, Locale::En, false);
    resize(cx, (1440., 900.));
    let pause = |cx: &mut VisualTestContext| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        settle(cx);
    };
    for (file, first) in files.iter().zip(["DH-001", "DH-099"]) {
        keys(cx, "a");
        cx.simulate_input("csv.read");
        keys(cx, "enter");
        click(cx, "read-browse");
        answer(cx, file);
        for _ in 0..100 {
            if says(cx, first) {
                break;
            }
            pause(cx);
        }
        assert!(says(cx, first), "the rows are there before the step is");
        assert_eq!(presses::apply(&studio, cx), None);
        for _ in 0..200 {
            if !studio.read_with(cx, |s, _| s.reads_file_columns()) {
                break;
            }
            pause(cx);
        }
    }

    // Which orders have no payment?
    offer(cx, "data.join", "picker-join-authorized");
    for (side, name) in [(0, "Order"), (1, "For order")] {
        let row = presses::offered(&studio, cx, side, name);
        presses::choose(&studio, cx, Open::Pair(0, PairPart::Column(side)), row);
    }
    // Text in any case is the second way to read. Spaces do not count already.
    presses::choose(&studio, cx, Open::Pair(0, PairPart::Reading(0)), 1);
    presses::press(cx, "join-every");
    presses::press(cx, "join-leave-out");
    // Both files have a Date. The form leaves out the second one by itself.
    assert_eq!(presses::columns(&studio, cx), ["Order = For order"]);
    assert_eq!(presses::apply(&studio, cx), None);

    // Those of a million and more. The table to read is the second result.
    keys(cx, "a");
    cx.simulate_input("data.filter");
    settle(cx);
    let mut found = false;
    for _ in 0..4 {
        found = says(cx, "Table to read: Rows with no match");
        if found {
            break;
        }
        click(cx, "picker-table-choice");
    }
    assert!(found, "the rows with no match can be read");
    click(cx, "picker-filter-authorized");
    // Amount, as 1.234,5, is at least.
    presses::choose(&studio, cx, Open::Rule(0, Part::Column), 3);
    presses::choose(&studio, cx, Open::Rule(0, Part::Reading), 5);
    presses::choose(&studio, cx, Open::Rule(0, Part::Operator), 5);
    presses::write(&studio, cx, 0, 0, "1.000.000");
    assert_eq!(presses::apply(&studio, cx), None);
    let made = bytes(&studio, cx);
    let wire: Wire = serde_json::from_slice(&made).unwrap();
    assert_eq!(wire["body"].as_array().unwrap().len(), 4);
    let mut variables = wire["variables"].as_array().unwrap().iter();
    assert!(
        variables.all(|variable| variable["scope"] == "local"),
        "no output is declared"
    );

    // Keep the final filter selected so the run opens its answer.
    settle(cx);
    let number = format!("flowchart-number-{}-4", wire["body"][3]["id"].as_str().unwrap());
    let number: &'static str = Box::leak(number.into_boxed_str());
    assert!(cx.debug_bounds(number).is_some());
    studio.update(cx, |s, c| {
        s.choose(|choices| choices.numbers = false);
        c.notify();
    });
    settle(cx);
    assert!(cx.debug_bounds(number).is_none());
    assert_eq!(bytes(&studio, cx), made);
    studio.update(cx, |s, c| {
        s.choose(|choices| choices.numbers = true);
        c.notify();
    });
    settle(cx);
    assert!(cx.debug_bounds(number).is_some());

    // The files are confirmed once more for the run.
    setup(cx);
    for confirm in ["run-file-confirm-0", "run-file-confirm-1"] {
        if cx.debug_bounds(confirm).is_some() {
            click(cx, confirm);
            pause(cx);
        }
    }
    click(cx, "runtime-v1-submit");
    assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
    assert_eq!(bytes(&studio, cx), made, "a run changes no draft");
    let results = studio.read_with(cx, |s, _| {
        let outputs = s.last_report().unwrap().outputs.iter();
        let rows = |value: &Value| match value {
            Value::Table(table) => table.rows().len(),
            _ => panic!("only tables"),
        };
        outputs.map(|(_, value)| rows(value)).collect::<Vec<_>>()
    });
    assert_eq!(results, [4, 2], "the payments that fit, and the answer");

    // The answer is open and is saved whole.
    assert!(says(cx, "Lê, Hoàng") && !says(cx, "Phạm Dung"));
    crate::studio::results::tests::choose_entry(cx, "run-export-save");
    assert!(cx.did_prompt_for_new_path());
    let saved = directory.path().join("chưa thanh toán.csv");
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    for _ in 0..200 {
        if studio.read_with(cx, |s, _| s.result_export.active.is_none()) {
            break;
        }
        pause(cx);
    }
    assert_eq!(
        std::fs::read_to_string(&saved).unwrap(),
        "\u{feff}Order,Customer,Date,Amount\r\n\
         DH-003,\"Lê, Hoàng\",2026-12-03,2.000.000\r\n\
         DH-005,Đỗ Minh,2026-12-08,3.100.000\r\n"
    );

    // Back at the flowchart, a step shows the rows it gave in this run.
    keys(cx, "ctrl-f");
    cx.simulate_input("#1");
    keys(cx, "enter");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref(), Some(draft.document().body()[0].id()));
    });
    settle(cx);
    let first = wire["body"][0]["id"].as_str().unwrap();
    let number: &'static str = Box::leak(format!("flowchart-number-{first}-1").into_boxed_str());
    let elapsed = format!("flowchart-time-{first}");
    assert!(cx.debug_bounds(Box::leak(elapsed.into_boxed_str())).is_some());
    assert!(cx.debug_bounds(number).is_some());
    assert!(cx.debug_bounds("step-rows-table").is_some());
    assert!(says(cx, "6 rows") && says(cx, "Phạm Dung"));

    // The cards say what the steps do, and the lines what goes along them.
    let card = |at: usize| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let node = &draft.document().body()[at];
            let named = flowchart_node_output::named(draft, node, Locale::En).unwrap();
            named.line()
        })
    };
    assert_eq!(card(0), "orders.csv", "the line below names the table");
    assert_eq!(card(2), "Order = For order");
    assert_eq!(
        card(3),
        "Rows with no match · Amount is at least 1.000.000",
        "not the first result of the step above"
    );
    let step = wire["body"][2]["id"].as_str().unwrap();
    assert!(
        cx.debug_bounds(Box::leak(
            format!("flowchart-tables-{step}").into_boxed_str()
        ))
        .is_some()
    );

    // The table of the last step stands above "Add a step".
    let step = wire["body"][3]["id"].as_str().unwrap();
    let table = cx.debug_bounds(Box::leak(
        format!("flowchart-tables-{step}").into_boxed_str(),
    ));
    let words = studio.read_with(cx, |s, _| {
        let last = s.document.editable().unwrap().root().target(4).key();
        s.canvas_controls.borrow()[&last].bounds.get()
    });
    assert!(table.unwrap().bottom() <= words.top(), "{words:?}");

    // Every table step counts as a use of the tables that it reads and writes.
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let used = |id: &str| {
            let id = Id::new(id).unwrap();
            let lens = binding_lens_query::inspect_declaration(draft, &id).unwrap();
            let steps = lens.steps.iter();
            let rest = steps.map(|step| (step.ordinal, step.reads, step.writes));
            rest.collect::<Vec<_>>()
        };
        let body = wire["body"].as_array().unwrap();
        for side in ["left", "right"] {
            let table = body[2]["inputs"][side]["id"].as_str().unwrap();
            assert!(used(table).contains(&(3, true, false)), "{side}");
        }
        let unmatched = body[2]["outputs"]["unmatched"].as_str().unwrap();
        assert_eq!(used(unmatched), [(3, false, true), (4, true, false)]);
    });

    // The label of a table on the line opens exactly that table, and each table
    // of the run stands in the list.
    let unmatched = wire["body"][2]["outputs"]["unmatched"].as_str().unwrap();
    let label = format!("flowchart-table-{step}-{unmatched}", step = wire["body"][2]["id"].as_str().unwrap());
    click(cx, Box::leak(label.into_boxed_str()));
    settle(cx);
    assert!(says(cx, "Phạm Dung") && !says(cx, "Vũ Hà"), "only what has no match");
    let chosen = |cx: &mut VisualTestContext, at: usize| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref(), Some(draft.document().body()[at].id()));
        });
    };
    chosen(cx, 2);

    // Ctrl+F looks for a step by its number or its words.
    let canvas = studio.read_with(cx, |s, _| s.focus.clone());
    cx.update(|w, c| w.focus(&canvas, c));
    keys(cx, "ctrl-f");
    assert!(cx.debug_bounds("step-search-results").is_some());
    cx.simulate_input("#1");
    keys(cx, "enter");
    settle(cx);
    assert!(cx.debug_bounds("step-search-results").is_none());
    chosen(cx, 0);
    keys(cx, "ctrl-f");
    cx.simulate_input("filter");
    keys(cx, "enter");
    settle(cx);
    chosen(cx, 3);
    // Each key goes to its own list, and the same place holds both.
    keys(cx, "ctrl-f");
    keys(cx, "ctrl-k");
    assert!(cx.debug_bounds("step-search-results").is_none());
    assert!(cx.debug_bounds("search-tab-steps").is_some());
    keys(cx, "escape");
    assert_eq!(bytes(&studio, cx), made, "looking changes nothing");
}
