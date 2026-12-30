/// The invoice examples are synthetic and use text IDs with leading zeros.
const COMPARE_INVOICES: [&str; 2] = [
    "invoice,amount_minor\n0001,12000\n0002,25000\n0003,30000\n0004,10\n",
    "invoice,amount_minor\n0004,10\n0002,24999\n0005,7200\n0001,12000\n",
];

fn comparison_pause(cx: &mut VisualTestContext) {
    std::thread::sleep(std::time::Duration::from_millis(10));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    settle(cx);
}

fn compare_fresh(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    directory: &std::path::Path,
    fixtures: [&str; 2],
) {
    assert!(studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().body().is_empty()
    }));
    for (name, text) in ["unpaid.csv", "ledger.csv"].into_iter().zip(fixtures) {
        let file = directory.join(name);
        std::fs::write(&file, text).unwrap();
        keys(cx, "a");
        cx.simulate_input("Read CSV");
        keys(cx, "enter");
        click(cx, "read-browse");
        answer(cx, &file);
        for _ in 0..200 {
            if cx.debug_bounds("table-form-total").is_some() {
                break;
            }
            comparison_pause(cx);
        }
        assert!(cx.debug_bounds("table-form-total").is_some());
        // Use the same Apply button as for the comparison.
        click(cx, "table-form-apply");
        for _ in 0..200 {
            if !studio.read_with(cx, |s, _| s.reads_file_columns()) {
                break;
            }
            comparison_pause(cx);
        }
    }
    keys(cx, "a");
    cx.simulate_input("Compare tables");
    settle(cx);
    click(cx, "picker-compare-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
}

fn wait_for_comparison(cx: &mut VisualTestContext, words: &str) {
    for _ in 0..200 {
        if says(cx, words) {
            return;
        }
        comparison_pause(cx);
    }
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    panic!("preview should say {words}, got {tree}");
}

#[gpui::test]
fn compare_tables_from_empty_preview_and_run(app: &mut TestAppContext) {
    let directory = folder();
    app.update(gpui_component::init);
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    let counts = "2 same · 1 different · 1 only in Unpaid · 1 only in Ledger";
    wait_for_comparison(cx, counts);
    for words in [
        "First table",
        "Second table",
        "Match rows by",
        "Names in the result",
        "Only differences",
        "Different, 25000",
        "Different, 24999",
        "0003",
        "0005",
    ] {
        assert!(says(cx, words), "{words}");
    }
    assert!(!says(cx, "0001"));
    assert!(!says(cx, "Name of the difference column"));
    click(cx, "table-form-apply");

    let before = bytes(&studio, cx);
    setup(cx);
    for confirm in ["run-file-confirm-0", "run-file-confirm-1"] {
        if cx.debug_bounds(confirm).is_some() {
            click(cx, confirm);
            comparison_pause(cx);
        }
    }
    click(cx, "runtime-v1-submit");
    assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
    assert_eq!(bytes(&studio, cx), before);
    let rows = studio.read_with(cx, |s, _| {
        let report = s.last_report().unwrap();
        let (_, Value::Table(table)) = report.outputs.last().expect("comparison result") else {
            panic!("comparison returns a table");
        };
        table
            .rows()
            .iter()
            .map(|row| row.cells().to_vec())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        rows,
        [
            ["0002", "25000", "24999", "amount_minor"],
            ["0003", "30000", "", "Only in Unpaid"],
            ["0005", "", "7200", "Only in Ledger"],
        ]
    );
}

#[gpui::test]
fn compare_tables_names_duplicate_key_and_table(app: &mut TestAppContext) {
    let directory = folder();
    app.update(gpui_component::init);
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        [
            COMPARE_INVOICES[0],
            "invoice,amount_minor\n0002,24999\n0002,25000\n",
        ],
    );
    wait_for_comparison(cx, "Ledger has more than one row with key “0002”");
    assert!(cx.debug_bounds("compare-source-second-error").is_some());
    let before = bytes(&studio, cx);
    click(cx, "table-form-apply");
    assert_eq!(bytes(&studio, cx), before);
    assert!(cx.debug_bounds("table-form").is_some());
}
