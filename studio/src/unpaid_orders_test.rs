/// One piece of work from start to end: which orders are not paid, and which of
/// them are large? The files are chosen, joined and narrowed in the forms, the
/// workflow runs, and the answer is saved. Nobody declares a table or an output
/// for it.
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
    let before = std::path::Path::new("/before.csv");
    let wire = flow(
        json!([table("orders", "local"), table("payments", "local")]),
        json!([
            read_step("read_orders", literal(before), "orders"),
            read_step("read_payments", literal(before), "payments"),
        ]),
    );
    app.update(gpui_component::init);
    let (studio, cx) = mount(app, &wire, Locale::En, false);
    resize(cx, (1440., 900.));
    keys(cx, "alt-3");
    if cx.debug_bounds("properties-scroll").is_none() {
        keys(cx, "ctrl-k");
        cx.simulate_input("view.inspector");
        keys(cx, "enter");
    }
    let pause = |cx: &mut VisualTestContext| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        settle(cx);
    };
    for (step, file) in ["read_orders", "read_payments"].into_iter().zip(&files) {
        studio.update(cx, |s, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new(step).unwrap());
            c.notify();
        });
        settle(cx);
        click(cx, "file-edit-0");
        click(cx, "path-browse-0");
        answer(cx, file);
        for _ in 0..100 {
            if cx.debug_bounds("csv-check-preview").is_some() {
                break;
            }
            pause(cx);
        }
        click(cx, "commit-insert");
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
        let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
        let outputs = active.report.as_ref().unwrap().outputs.iter();
        let rows = |value: &Value| match value {
            Value::Table(table) => table.rows().len(),
            _ => panic!("only tables"),
        };
        outputs.map(|(_, value)| rows(value)).collect::<Vec<_>>()
    });
    assert_eq!(results, [4, 2], "the payments that fit, and the answer");

    // The answer opens and is saved whole.
    click(cx, "run-results-read-1");
    assert!(says(cx, "Lê, Hoàng") && !says(cx, "Phạm Dung"));
    click(cx, "run-export-save");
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
}
