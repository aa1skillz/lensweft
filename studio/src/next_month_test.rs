/// What did each customer buy, the largest first? It begins with an empty
/// workflow. The saved workflow is opened again and runs with the file of the
/// next month: only the file is chosen, no step is changed.
#[gpui::test]
fn the_sums_of_each_customer_are_made_again_next_month(app: &mut TestAppContext) {
    use table_form::{Open, Part};

    const DECEMBER: &str = "\u{feff}Order;Customer;Amount\n\
        DH-001;Nguyễn Văn An;1.250.000\n\
        DH-002;Trần Thị Bình;480.000,5\n\
        DH-003;nguyễn văn an ;2.000.000\n\
        DH-004;Lê Hoàng;990.000\n";
    const JANUARY: &str = "\u{feff}Order;Customer;Amount\n\
        DH-101;Lê Hoàng;700.000\n\
        DH-102;Vũ Hà;10.000.000\n\
        DH-103;Lê Hoàng;300.000\n";

    let directory = folder();
    let [december, january] = [("december", DECEMBER), ("january", JANUARY)].map(|(name, text)| {
        let path = directory.path().join(format!("{name}.csv"));
        std::fs::write(&path, text).unwrap();
        path
    });
    app.update(gpui_component::init);
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let pause = |cx: &mut VisualTestContext| {
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(300));
        settle(cx);
    };
    keys(cx, "a");
    cx.simulate_input("csv.read");
    keys(cx, "enter");
    click(cx, "read-browse");
    answer(cx, &december);
    for _ in 0..100 {
        if says(cx, "DH-001") {
            break;
        }
        pause(cx);
    }
    assert_eq!(presses::apply(&studio, cx), None);
    for _ in 0..200 {
        if !studio.read_with(cx, |s, _| s.reads_file_columns()) {
            break;
        }
        pause(cx);
    }

    offer(cx, "data.group", "picker-group-authorized");
    presses::choose(&studio, cx, Open::Rule(0, Part::Column), 1);
    click(cx, "group-0-case");
    presses::press(cx, "group-add-work");
    presses::choose(&studio, cx, Open::Rule(2, Part::Column), 2);
    // As 1.234,5.
    presses::choose(&studio, cx, Open::Rule(2, Part::Reading), 3);
    assert_eq!(presses::apply(&studio, cx), None);

    // The columns that Group makes are known to the next step.
    offer(cx, "data.sort", "picker-sort-authorized");
    let columns = presses::all_columns(&studio, cx);
    assert_eq!(columns, ["Customer", "Count", "Total Amount"]);
    presses::choose(&studio, cx, Open::Rule(0, Part::Column), 2);
    presses::choose(&studio, cx, Open::Rule(0, Part::Reading), 5);
    presses::sort_direction(&studio, cx, 1);
    assert_eq!(presses::apply(&studio, cx), None);
    let made = bytes(&studio, cx);

    let rows = |cx: &mut VisualTestContext| {
        assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
        studio.read_with(cx, |s, _| {
            let [(_, Value::Table(table))] = &s.last_report().unwrap().outputs[..] else {
                panic!("one answer")
            };
            let rows = table.rows().iter();
            rows.map(|row| row.cells().join("|")).collect::<Vec<_>>()
        })
    };
    setup(cx);
    if cx.debug_bounds("run-file-confirm-0").is_some() {
        click(cx, "run-file-confirm-0");
        pause(cx);
    }
    click(cx, "runtime-v1-submit");
    // Every total has as many places as the amount with the most.
    assert_eq!(
        rows(cx),
        [
            "Nguyễn Văn An|2|3250000,0",
            "Lê Hoàng|1|990000,0",
            "Trần Thị Bình|1|480000,5"
        ]
    );

    // It is saved, and opened again a month later.
    let saved = directory.path().join("sums.lwflow");
    keys(cx, "ctrl-s");
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    for _ in 0..200 {
        if saved.exists() {
            break;
        }
        pause(cx);
    }
    assert_eq!(std::fs::read(&saved).unwrap(), made);
    pause(cx);
    keys(cx, "ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![saved.clone()]));
    pause(cx);
    assert_eq!(bytes(&studio, cx), made, "opening changes nothing");
    setup(cx);
    click(cx, "run-file-browse-0");
    answer(cx, &january);
    pause(cx);
    click(cx, "runtime-v1-submit");
    assert_eq!(rows(cx), ["Vũ Hà|1|10000000", "Lê Hoàng|2|1000000"]);
    assert_eq!(bytes(&studio, cx), made, "the workflow did not change");
}
