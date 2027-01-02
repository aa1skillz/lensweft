/// The invoice examples are synthetic and use text IDs with leading zeros.
const COMPARE_INVOICES: [&str; 2] = [
    "invoice,amount_minor\n0001,12000\n0002,25000\n0003,30000\n0004,10\n",
    "invoice,amount_minor\n0004,10\n0002,24999\n0005,7200\n0001,12000\n",
];

const COMPARE_SHOPS: [&str; 2] = [
    "id,shop,amount\n0001,North Market Grocery,2634810\n0002,Riverside Food Hall,7182540\n0003,Harbor Corner Store,4312660\n0004,Parkside Bakery,3827100\n",
    "id,shop,amount\n0001,North Market Grocer,2634811\n0002,Riverside Food Halls,7182540\n0003,Harbor Corner Store,4312660\n0005,Elm Street Grocer,2976110\n",
];

fn wide_comparison_files() -> [String; 2] {
    let mut columns = vec!["Invoice reference".to_owned()];
    columns.extend(
        [
            "Outstanding balance in the original invoice currency",
            "Remaining balance after the most recent payment",
            "Exchange rate on the original invoice date",
            "Date of the most recent payment reconciliation",
            "Date of the most recent account statement",
            "Billing address for the primary contact",
            "Billing address for the accounts department",
            "Purchase order reference from the supplier",
            "Approval reference from the accounts department",
            "Payment method shown on the account statement",
            "Payment terms agreed with the supplier",
            "Supporting notes for the accounts department",
        ]
        .map(str::to_owned),
    );
    let header = columns.join(",");
    let row = |reference, original, remaining, note| {
        format!(
            "{reference},{original},{remaining},1.00,2026-12-16,2026-12-30,North Office,Accounts Office,PO-42,APR-7,Transfer,Net 30,{note}"
        )
    };
    [
        format!(
            "{header}\n{}\n{}\n{}\n",
            row("0001", "12000", "12000", "Received"),
            row("0002", "25000", "25000", "Awaiting payment"),
            row("0003", "30000", "30000", "Awaiting payment"),
        ),
        format!(
            "{header}\n{}\n{}\n{}\n",
            row("0002", "24999", "25000", "Needs review"),
            row("0001", "12000", "12000", "Received"),
            row("0005", "7200", "7200", "Awaiting payment"),
        ),
    ]
}

fn comparison_pause(cx: &mut VisualTestContext) {
    std::thread::sleep(std::time::Duration::from_millis(10));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    settle(cx);
}

fn select_comparison_file(cx: &mut VisualTestContext, path: &std::path::Path) {
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![path.to_owned()]));
    cx.executor().allow_parking();
    settle(cx);
}

fn compare_fresh(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    directory: &std::path::Path,
    fixtures: [&str; 2],
) {
    compare_fresh_named(
        studio,
        cx,
        directory,
        ["unpaid.csv", "ledger.csv"],
        fixtures,
    );
}

fn compare_fresh_named(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    directory: &std::path::Path,
    files: [&str; 2],
    fixtures: [&str; 2],
) {
    assert!(studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().body().is_empty()
    }));
    for (name, text) in files.into_iter().zip(fixtures) {
        let file = directory.join(name);
        std::fs::write(&file, text).unwrap();
        keys(cx, "a");
        cx.simulate_input("Read CSV");
        keys(cx, "enter");
        if cfg!(target_os = "linux") && std::env::var_os("LENSWEFT_FORM_GALLERY").is_some() {
            studio.update_in(cx, |s, w, c| {
                s.take_read_file(file.to_str().unwrap().to_owned(), w, c);
            });
            cx.executor().allow_parking();
        } else {
            click(cx, "read-browse");
            select_comparison_file(cx, &file);
        }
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

fn run_comparison(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<Vec<String>> {
    let before = bytes(studio, cx);
    let prior_run = studio.read_with(cx, |s, _| s.last_run().map(|(_, identity)| identity));
    if prior_run.is_some() {
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
    }
    setup(cx);
    for confirm in ["run-file-confirm-0", "run-file-confirm-1"] {
        if cx.debug_bounds(confirm).is_some() {
            click(cx, confirm);
            comparison_pause(cx);
        }
    }
    click(cx, "runtime-v1-submit");
    for _ in 0..200 {
        if studio.read_with(cx, |s, _| {
            s.last_run()
                .is_some_and(|(_, identity)| Some(identity) != prior_run)
        }) {
            break;
        }
        comparison_pause(cx);
    }
    assert_ne!(
        studio.read_with(cx, |s, _| s.last_run().map(|(_, identity)| identity)),
        prior_run,
        "the new run must finish"
    );
    assert_eq!(terminal(studio, cx), runtime_v1::Terminal::Succeeded);
    assert_eq!(bytes(studio, cx), before);
    studio.read_with(cx, |s, _| {
        let report = s.last_report().unwrap();
        let (_, Value::Table(table)) = report.outputs.last().expect("comparison result") else {
            panic!("comparison returns a table");
        };
        table
            .rows()
            .iter()
            .map(|row| row.cells().to_vec())
            .collect()
    })
}

fn changed_cell_width(cx: &mut VisualTestContext, value: &str) -> Pixels {
    cx.update(|window, _| {
        let measure = |text: &str| {
            let run = gpui::TextRun {
                len: text.len(),
                font: gpui::Font {
                    weight: FontWeight::SEMIBOLD,
                    ..crate::style::interface_font()
                },
                color: rgb(0).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            window
                .text_system()
                .shape_line(text.to_owned().into(), px(metrics::CAPTION), &[run], None)
                .width
        };
        measure(value) + measure("≠") + px(9.)
    })
}

#[gpui::test]
fn compare_tables_shows_every_digit_of_changed_amounts(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let fixtures = [
        "id,amount,shop\n0001,2634810,North Market Grocery\n0002,7182540,Riverside Food Hall\n",
        "id,amount,shop\n0001,2634811,North Market Grocery\n0002,7182540,Riverside Food Halls\n",
    ];
    compare_fresh_named(
        &studio,
        cx,
        directory.path(),
        ["one.csv", "two.csv"],
        fixtures,
    );
    wait_for_comparison(cx, "0 same · 2 different · 0 only in One · 0 only in Two");

    for bounds in [(1440., 900.), (1366., 768.), (1920., 1080.), (1280., 720.)] {
        resize(cx, bounds);
        let grid = cx.debug_bounds("table-form-table").unwrap();
        for (selector, edge, amount) in [
            (
                "compare-preview-cell-0-1",
                "compare-preview-cell-0-1-edge",
                "2634810",
            ),
            (
                "compare-preview-cell-0-2",
                "compare-preview-cell-0-2-edge",
                "2634811",
            ),
        ] {
            let cell = cx.debug_bounds(selector).unwrap();
            assert_eq!(grid.intersect(&cell), cell, "{amount} at {bounds:?}");
            assert!(cx.debug_bounds(edge).is_none(), "{amount} at {bounds:?}");
            assert!(
                cell.size.width >= changed_cell_width(cx, amount),
                "{amount} at {bounds:?}: {cell:?}"
            );
        }
    }
    let grid = cx.debug_bounds("table-form-table").unwrap();
    let cell = cx.debug_bounds("compare-preview-cell-0-1").unwrap();
    cx.simulate_event(gpui::ScrollEvent {
        position: point(cell.center().x, grid.top() + px(22.)),
        delta: gpui::ScrollDelta::Pixels(point(px(-48.), px(0.))),
        modifiers: Default::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    settle(cx);
    let edge = cx
        .debug_bounds("compare-preview-cell-0-1-edge")
        .expect("partly visible amount has an ellipsis");
    cx.simulate_mouse_move(edge.center(), None, Default::default());
    settle(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    settle(cx);
    assert!(cx.debug_bounds("studio-status-detail-tip").is_some());
    let json = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: Wire = serde_json::from_str(&json).unwrap();
    assert!(
        tree["nodes"].as_object().unwrap().values().any(|node| {
            node["aria"]["role"] == "Tooltip" && node["aria"]["label"] == "2634810"
        })
    );
}

#[gpui::test]
fn compare_tables_shows_the_first_shop_pair_at_compact_widths(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh_named(
        &studio,
        cx,
        directory.path(),
        ["one.csv", "two.csv"],
        COMPARE_SHOPS,
    );
    wait_for_comparison(cx, "1 same · 2 different · 1 only in One · 1 only in Two");

    for bounds in [(1440., 900.), (1366., 768.), (1280., 720.)] {
        resize(cx, bounds);
        let grid = cx.debug_bounds("table-form-table").unwrap();
        let key = cx.debug_bounds("compare-preview-cell-0-0").unwrap();
        for (selector, edge, shop) in [
            (
                "compare-preview-cell-0-1",
                "compare-preview-cell-0-1-edge",
                "North Market Grocery",
            ),
            (
                "compare-preview-cell-0-2",
                "compare-preview-cell-0-2-edge",
                "North Market Grocer",
            ),
        ] {
            let cell = cx.debug_bounds(selector).unwrap();
            assert!(cell.left() >= key.right(), "{bounds:?}");
            assert_eq!(grid.intersect(&cell), cell, "{selector} at {bounds:?}");
            assert!(cx.debug_bounds(edge).is_none(), "{shop} at {bounds:?}");
            assert!(
                cell.size.width >= changed_cell_width(cx, shop),
                "{shop} at {bounds:?}"
            );
        }
    }
    resize(cx, (1920., 1080.));
    assert!(cx.debug_bounds("compare-preview-cell-0-5").is_some());
    assert!(cx.debug_bounds("compare-preview-cell-0-5-edge").is_none());
}

fn scroll_customer_to(app: &mut TestAppContext, remaining: Pixels) -> &mut VisualTestContext {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let files = [
        "id,Customer and delivery location,Amount\n0001,B,2634921\n0002,,7182540\n0003,Riverside Food Hall at the north entrance,12000\n",
        "id,Customer and delivery location,Amount\n0001,C,2634922\n0002,Harbor Market,7182540\n0003,Riverside Food Hall at the east entrance,12000\n",
    ];
    compare_fresh_named(&studio, cx, directory.path(), ["one.csv", "two.csv"], files);
    wait_for_comparison(cx, "0 same · 3 different · 0 only in One · 0 only in Two");
    let grid = cx.debug_bounds("table-form-table").unwrap();
    let cell = cx.debug_bounds("compare-preview-cell-0-1").unwrap();
    cx.simulate_event(gpui::ScrollEvent {
        position: point(cell.center().x, grid.top() + px(22.)),
        delta: gpui::ScrollDelta::Pixels(point(remaining - cell.size.width, px(0.))),
        modifiers: Default::default(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    settle(cx);
    cx
}

#[gpui::test]
fn compare_preview_uses_the_visible_text_width(app: &mut TestAppContext) {
    let cx = scroll_customer_to(app, px(56.));
    assert!(cx.debug_bounds("compare-preview-cell-0-1").is_some());
    assert!(
        cx.debug_bounds("compare-preview-cell-0-1-edge").is_none(),
        "the one-letter customer fits in the visible part of the column"
    );
    assert!(
        cx.debug_bounds("compare-preview-cell-2-1-edge").is_none(),
        "the long customer has room for a prefix and an ellipsis"
    );
}

#[gpui::test]
fn compare_preview_marks_a_clipped_changed_empty_cell(app: &mut TestAppContext) {
    let cx = scroll_customer_to(app, px(9.));
    let mark = cx
        .debug_bounds("compare-preview-cell-1-1-edge")
        .expect("the changed empty cell still has an edge mark");
    assert!(mark.size.width > px(0.) && mark.size.width < changed_cell_width(cx, ""));
}

#[gpui::test]
fn compare_preview_lays_out_heading_text_inside_the_visible_slice(app: &mut TestAppContext) {
    let cx = scroll_customer_to(app, px(56.));
    let heading = cx.debug_bounds("compare-preview-heading-1").unwrap();
    let key = cx.debug_bounds("compare-preview-heading-0").unwrap();
    let cell = cx.debug_bounds("compare-preview-cell-0-1").unwrap();
    assert!(cell.left() < key.right(), "the column is partly scrolled away");
    assert!(heading.left() >= key.right());
    assert!(heading.size.width >= px(56.) && heading.size.width <= px(66.));
}

#[gpui::test]
fn compare_tables_reruns_keep_the_results_list_choice(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");

    run_comparison(&studio, cx);
    assert!(cx.debug_bounds("results-list").is_none());
    crate::studio::results::tests::choose_entry(cx, "results-toggle-list");
    assert!(cx.debug_bounds("results-list").is_some());
    run_comparison(&studio, cx);
    assert!(cx.debug_bounds("results-list").is_some());
    crate::studio::results::tests::choose_entry(cx, "results-toggle-list");
    assert!(cx.debug_bounds("results-list").is_none());
    run_comparison(&studio, cx);
    assert!(cx.debug_bounds("results-list").is_none());
}

#[gpui::test]
fn compare_tables_search_explains_why_an_empty_canvas_is_not_ready(app: &mut TestAppContext) {
    for (locale, query, advice) in [
        (Locale::En, "Compare tables", "Add two tables first"),
        (Locale::Vi, "So sánh bảng", "Thêm hai bảng trước"),
    ] {
        let (studio, cx) = mount(app, &flow(json!([]), json!([])), locale, false);
        resize(cx, (640., 430.));
        let before = bytes(&studio, cx);
        keys(cx, "a");
        cx.simulate_input(query);
        settle(cx);
        assert!(cx.debug_bounds("picker-compare-unavailable").is_some());
        assert!(says(cx, advice));
        assert!(cx.debug_bounds("picker-compare-authorized").is_none());
        keys(cx, "enter");
        assert!(cx.debug_bounds("table-form").is_none());
        assert_eq!(bytes(&studio, cx), before);
    }
}

#[gpui::test]
fn compare_tables_read_csv_preview_names_the_column_with_a_long_header(app: &mut TestAppContext) {
    let directory = folder();
    let file = directory.path().join("ledger.csv");
    // A name can exceed the byte limit even with fewer than 512 letters.
    std::fs::write(&file, format!("invoice,{}\n0001,42\n", "á".repeat(257))).unwrap();
    let (_, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    keys(cx, "a");
    cx.simulate_input("Read CSV");
    keys(cx, "enter");
    click(cx, "read-browse");
    select_comparison_file(cx, &file);
    wait_for_comparison(cx, "The name of column 2 is too long.");
    assert!(says(cx, "Shorten it in the header row."));
}

/// The result of a comparison is read in pairs. The plain table is one press
/// away, and the choice stays for the next run.
#[gpui::test]
fn compare_tables_results_open_on_the_differences(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different · 1 only in Unpaid · 1 only in Ledger");
    click(cx, "table-form-apply");
    let rows = run_comparison(&studio, cx);
    assert_eq!(rows.len(), 3);
    // Both names are said, and a row of one table is not an empty value.
    for words in [
        "Unpaid and Ledger, matched by",
        "amount_minor: Unpaid 25000, Ledger 24999, different",
        "amount_minor: 30000",
        "Only in Unpaid",
        "Only in Ledger",
        "Same: 2",
    ] {
        assert!(says(cx, words), "{words}");
    }
    // A short table takes the room of its rows, and shows all of them.
    let last = cx.debug_bounds("difference-row-2").unwrap();
    let grid = cx.debug_bounds("result-rows").unwrap();
    assert!(grid.contains(&last.center()) && last.bottom() <= grid.bottom());
    assert!(grid.bottom() - last.bottom() < px(20.), "{grid:?} {last:?}");
    // Equal rows are a number: the table does not hold them.
    assert!(cx.debug_bounds("difference-kind-0").is_some());
    click(cx, "difference-kind-3");
    assert!(cx.debug_bounds("difference-row-2").is_some());
    click(cx, "difference-kind-1");
    assert!(cx.debug_bounds("difference-row-0").is_some());
    assert!(cx.debug_bounds("difference-row-1").is_none());
    assert!(says(cx, "amount_minor: 30000") && !says(cx, "Ledger 24999"));
    click(cx, "difference-all");
    assert!(cx.debug_bounds("difference-row-2").is_some());

    crate::studio::results::tests::choose_entry(cx, "result-view-table");
    assert!(cx.debug_bounds("difference-row-0").is_none());
    assert!(cx.debug_bounds("result-row-cell-0-1").is_some());
    // Whatever is on screen, the same table is saved and copied.
    assert_eq!(run_comparison(&studio, cx), rows);
    assert!(cx.debug_bounds("result-row-cell-0-1").is_some(), "it is remembered");
    crate::studio::results::tests::choose_entry(cx, "result-view-differences");
    assert!(cx.debug_bounds("difference-row-0").is_some());
}

/// The table that the steps end in leads the list, and the dock gives the rows
/// its whole width, below the list.
#[gpui::test]
fn compare_tables_result_leads_the_data_above_its_rows(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    run_comparison(&studio, cx);
    let names = studio.read_with(cx, |s, _| {
        let variables = s.document.editable().unwrap().document().variables();
        let of = |name: &str| variables.iter().find(|one| one.name == name).unwrap();
        ["Differences", "Unpaid", "Ledger"].map(|name| of(name).id.as_str().to_owned())
    });
    click(cx, "data-tab");
    let ids = names.clone();
    let rows = names.map(|id| {
        let name: &'static str = Box::leak(format!("data-item-{id}").into_boxed_str());
        cx.debug_bounds(name).unwrap()
    });
    assert!(rows[0].bottom() <= rows[1].top() && rows[1].bottom() <= rows[2].top());
    // What there is to know stands below the chosen name, in the same column.
    let answer: &'static str = Box::leak(format!("data-item-{}", ids[0]).into_boxed_str());
    click(cx, answer);
    if cx.debug_bounds("data-detail").is_none() {
        click(cx, answer);
    }
    let page = cx.debug_bounds("data-page").unwrap();
    let detail = cx.debug_bounds("data-detail").unwrap();
    assert!(cx.debug_bounds(answer).unwrap().bottom() <= detail.top());
    // The step that gave it is one press away.
    assert!(cx.debug_bounds("data-from-0").unwrap().right() <= page.right());
}

/// Eight rows without a partner are no eight differences. The form, the line on
/// the canvas and the result all say it, and the result leads back to the step.
#[gpui::test]
fn compare_tables_says_first_that_no_row_matched(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let files = [
        "invoice,amount_minor\nHD-1101,12000\nHD-1102,25000\n",
        "invoice,amount_minor\nHD-1201,12000\n",
    ];
    compare_fresh(&studio, cx, directory.path(), files);
    wait_for_comparison(cx, "0 same · 0 different · 2 only in Unpaid · 1 only in Ledger");
    assert!(says(cx, "No row matched. Check the columns to match by."));
    click(cx, "table-form-apply");
    run_comparison(&studio, cx);
    assert!(says(cx, "No row matched"));
    assert!(cx.debug_bounds("differences-unmatched").is_some());
    assert!(says(cx, "Check the column to match by: invoice."));
    // Nothing was compared, so no column can be "none different".
    assert!(!says(cx, "none different"));
    let notice = cx.debug_bounds("differences-unmatched").unwrap();
    let grid = cx.debug_bounds("difference-row-0").unwrap();
    assert!(notice.bottom() < grid.top());
    // The form of the step would open behind the full view.
    keys(cx, "ctrl-enter");
    if cx.debug_bounds("result-full-table").is_some() {
        assert!(cx.debug_bounds("differences-unmatched").is_some());
        assert!(cx.debug_bounds("differences-edit-step").is_none());
        keys(cx, "escape");
    }
    // It opens the step that compared, whatever is chosen meanwhile.
    studio.update(cx, |s, c| {
        s.document.editable_mut().unwrap().selected = None;
        c.notify();
    });
    settle(cx);
    click(cx, "differences-edit-step");
    settle(cx);
    assert!(cx.debug_bounds("table-form").is_some());
}

/// The full view is wider than the pane, and all columns in it get their heads.
#[gpui::test]
fn compare_tables_full_view_draws_the_head_of_every_column(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let files = wide_comparison_files();
    let files = files.each_ref().map(String::as_str);
    compare_fresh(&studio, cx, directory.path(), files);
    let counts = "1 same · 1 different · 1 only in Unpaid · 1 only in Ledger";
    wait_for_comparison(cx, counts);
    click(cx, "table-form-apply");
    run_comparison(&studio, cx);
    let grid = studio.read_with(cx, |s, c| {
        s.results.as_ref().unwrap().differences().unwrap().focus_handle(c)
    });
    cx.update(|w, c| w.focus(&grid, c));
    keys(cx, "ctrl-enter");
    assert!(cx.debug_bounds("result-full-table").is_some());
    let heads = (0..26).filter_map(|at| {
        let name: &'static str = Box::leak(format!("difference-head-{at}").into_boxed_str());
        cx.debug_bounds(name)
    });
    let right = heads.map(|head| f32::from(head.right())).fold(0., f32::max);
    assert!(right > 1400., "the heads end at {right}");
}

/// The full view shows the same differences, and holds the keyboard.
#[gpui::test]
fn compare_tables_full_view_keeps_the_differences_and_the_keyboard(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different · 1 only in Unpaid · 1 only in Ledger");
    click(cx, "table-form-apply");
    run_comparison(&studio, cx);
    click(cx, "difference-kind-1");
    let grid = studio.read_with(cx, |s, c| {
        s.results.as_ref().unwrap().differences().unwrap().focus_handle(c)
    });
    cx.update(|w, c| w.focus(&grid, c));
    keys(cx, "ctrl-enter");
    assert!(cx.debug_bounds("result-full-table").is_some());
    assert!(cx.debug_bounds("runtime-v1-run").is_none());
    // The kind that was chosen stays chosen, and the grid has the keyboard.
    assert!(cx.debug_bounds("difference-row-0").is_some());
    assert!(cx.debug_bounds("difference-row-1").is_none());
    assert!(says(cx, "Unpaid and Ledger, matched by"));
    cx.update(|w, _| assert!(grid.is_focused(w)));
    // Tab goes round this screen, both ways, and passes the way out.
    let close = studio.read_with(cx, |s, _| {
        let table = s.results.as_ref().unwrap().table_view.as_ref();
        table.unwrap().close.clone()
    });
    for key in ["tab", "shift-tab"] {
        let mut seen = 0;
        let mut closes = false;
        loop {
            keys(cx, key);
            seen += 1;
            cx.update(|w, c| assert!(w.focused(c).is_some_and(|f| f.is_rendered(w))));
            closes |= cx.update(|w, _| close.is_focused(w));
            if cx.update(|w, _| grid.is_focused(w)) {
                break;
            }
            assert!(seen < 20, "{key} does not come back");
        }
        assert!(closes && seen >= 6, "{key}: {seen}");
    }
    // The search belongs to the plain table.
    keys(cx, "ctrl-f");
    cx.update(|w, _| assert!(grid.is_focused(w)));
    crate::studio::results::tests::choose_entry(cx, "result-view-table");
    assert!(cx.debug_bounds("difference-row-0").is_none());
    keys(cx, "escape");
    assert!(cx.debug_bounds("result-full-table").is_none());
    assert!(cx.debug_bounds("result-row-cell-0-1").is_some());
    // What was open before is gone, so the keyboard goes to what is there.
    cx.update(|w, c| assert!(w.focused(c).is_some_and(|f| f.is_rendered(w))));
}

#[gpui::test]
fn compare_tables_from_empty_preview_and_run(app: &mut TestAppContext) {
    let directory = folder();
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
    assert!(!says(cx, "Rows with these match cells"));
    assert!(!says(cx, "Status column"));
    click(cx, "table-form-apply");

    assert_eq!(
        run_comparison(&studio, cx),
        [
            ["0002", "25000", "24999", "amount_minor"],
            ["0003", "30000", "", "Only in Unpaid"],
            ["0005", "", "7200", "Only in Ledger"],
        ]
    );
    let exported = directory.path().join("differences.csv");
    crate::studio::results::tests::choose_entry(cx, "run-export-save");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(exported.clone()));
    for _ in 0..200 {
        if studio.read_with(cx, |s, _| s.result_export.active.is_none()) {
            break;
        }
        comparison_pause(cx);
    }
    assert_eq!(
        std::fs::read_to_string(&exported).unwrap(),
        "\u{feff}invoice,amount_minor (Unpaid),amount_minor (Ledger),Difference\r\n\
         0002,25000,24999,amount_minor\r\n\
         0003,30000,\"\",Only in Unpaid\r\n\
         0005,\"\",7200,Only in Ledger\r\n"
    );
}

#[gpui::test]
fn compare_tables_names_duplicate_key_and_table(app: &mut TestAppContext) {
    let directory = folder();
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
    assert!(says(cx, "Add another match column or make the key unique"));
    let pair = cx.debug_bounds("pair-0").unwrap();
    let error = cx.debug_bounds("compare-duplicate-key").unwrap();
    assert!(error.top() >= pair.bottom());
    let before = bytes(&studio, cx);
    click(cx, "table-form-apply");
    assert_eq!(bytes(&studio, cx), before);
    assert!(cx.debug_bounds("table-form").is_some());
}

#[gpui::test]
fn compare_tables_compares_first_and_last_values_in_a_wide_table(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let files = wide_comparison_files();
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        files.each_ref().map(String::as_str),
    );
    wait_for_comparison(
        cx,
        "1 same · 1 different · 1 only in Unpaid · 1 only in Ledger",
    );
    let first = "compare-preview-cell-0-0";
    let first_value = "compare-preview-cell-0-1";
    let last_value = "compare-preview-cell-0-24";
    let difference = "compare-preview-cell-0-25";
    let visible = |cx: &mut VisualTestContext, selector| {
        let grid = cx.debug_bounds("table-form-table").unwrap();
        cx.debug_bounds(selector)
            .is_some_and(|cell| cell.size.width > px(0.) && grid.intersect(&cell) == cell)
    };
    let value_visible = |cx: &mut VisualTestContext, selector| {
        let key = cx.debug_bounds(first).unwrap();
        let status = cx.debug_bounds(difference).unwrap();
        cx.debug_bounds(selector)
            .is_some_and(|cell| cell.left() >= key.right() && cell.right() <= status.left())
    };
    for (width, height) in [(1440., 900.), (1280., 720.)] {
        resize(cx, (width, height));
        assert!(visible(cx, first) && visible(cx, difference) && !visible(cx, last_value));
        assert!(
            value_visible(cx, first_value),
            "the first amount fits between the pinned columns at {width} × {height}"
        );
    }
    click(cx, first);
    // The two end columns stay in view while the keyboard reveals the value pairs.
    keys(cx, "right end left");
    assert!(
        visible(cx, first) && visible(cx, difference) && value_visible(cx, last_value),
        "the keyboard reaches the last value beside the pinned answer"
    );
    keys(cx, "home right");
    assert!(visible(cx, first) && visible(cx, difference) && !visible(cx, last_value));
    click(cx, "table-form-apply");

    let rows = run_comparison(&studio, cx);
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.len() == 26));
    assert_eq!(&rows[0][..3], ["0002", "25000", "24999"]);
    assert_eq!(&rows[0][23..25], ["Awaiting payment", "Needs review"]);
    assert_eq!(
        rows[0][25],
        "Outstanding balance in the original invoice currency, Supporting notes for the accounts department"
    );
    assert_eq!(
        (rows[1][0].as_str(), rows[1][25].as_str()),
        ("0003", "Only in Unpaid")
    );
    assert_eq!(
        (rows[2][0].as_str(), rows[2][25].as_str()),
        ("0005", "Only in Ledger")
    );
}

#[gpui::test]
fn compare_tables_edit_cancel_undo_redo_and_reopen(app: &mut TestAppContext) {
    use lensweft_editor::workflow::typed_join::{CompareRows, saved_compare};

    let directory = folder();
    let empty = flow(json!([]), json!([]));
    let (studio, cx) = mount(app, &empty, Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");

    let saved = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let Node::Action {
                action: Action::Catalog(node),
                ..
            } = &draft.document().body()[2]
            else {
                panic!("the third step compares the two files");
            };
            saved_compare(node).unwrap()
        })
    };
    let original = saved(&studio, cx);
    let original_bytes = bytes(&studio, cx);
    let depth = studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().editor().undo_depth()
    });
    // Properties says which table is which, and what makes a pair.
    for words in ["First table", "Unpaid", "Second table", "Ledger", "Match rows by"] {
        assert!(says(cx, words), "{words}");
    }
    click(cx, "saved-table-edit");
    assert!(says(cx, "Unpaid") && says(cx, "Ledger") && says(cx, "amount_minor"));
    click(cx, "compare-all");
    keys(cx, "escape");
    assert_eq!(bytes(&studio, cx), original_bytes);

    click(cx, "saved-table-edit");
    click(cx, "compare-all");
    click(cx, "table-form-apply");
    let modified = saved(&studio, cx);
    assert_eq!(modified.rows, CompareRows::All);
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .editor()
            .undo_depth()),
        depth + 1
    );
    keys(cx, "ctrl-z");
    assert_eq!(saved(&studio, cx), original);
    keys(cx, "ctrl-shift-z");
    assert_eq!(saved(&studio, cx), modified);

    let file = directory.path().join("compare.lwflow");
    keys(cx, "ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(file.clone()));
    settle(cx);
    assert_eq!(std::fs::read(&file).unwrap(), bytes(&studio, cx));
    assert!(cx.simulate_close());

    let (studio, cx) = mount(app, &empty, Locale::En, false);
    resize(cx, (1440., 900.));
    keys(cx, "ctrl-o");
    select_comparison_file(cx, &file);
    assert_eq!(saved(&studio, cx), modified);
    keys(cx, "ctrl-f");
    cx.simulate_input("#3");
    keys(cx, "enter");
    click(cx, "saved-table-edit");
    assert!(says(cx, "Unpaid") && says(cx, "Ledger") && says(cx, "amount_minor"));
    assert!(cx.debug_bounds("compare-all").is_some());
    keys(cx, "escape");

    for (step, name, data, visible) in [
        (
            "#1",
            "unpaid-revised.csv",
            COMPARE_INVOICES[0].replace("30000", "31000"),
            "31000",
        ),
        (
            "#2",
            "ledger-revised.csv",
            COMPARE_INVOICES[1].replace("24999", "25000"),
            "25000",
        ),
    ] {
        let path = directory.path().join(name);
        std::fs::write(&path, data).unwrap();
        keys(cx, "ctrl-f");
        cx.simulate_input(step);
        keys(cx, "enter");
        give_read_file(cx, &path, visible);
        click(cx, "table-form-apply");
        for _ in 0..200 {
            if !studio.read_with(cx, |s, _| s.reads_file_columns()) {
                break;
            }
            comparison_pause(cx);
        }
    }
    assert_eq!(saved(&studio, cx), modified);
    assert_eq!(
        run_comparison(&studio, cx),
        [
            ["0001", "12000", "12000", "Same"],
            ["0002", "25000", "25000", "Same"],
            ["0003", "31000", "", "Only in Unpaid"],
            ["0004", "10", "10", "Same"],
            ["0005", "", "7200", "Only in Ledger"],
        ]
    );
}

#[gpui::test]
fn compare_tables_one_column_has_only_the_match_pair(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        ["invoice\n0001\n0002\n", "invoice\n0001\n0003\n"],
    );
    wait_for_comparison(
        cx,
        "1 same · 0 different · 1 only in Unpaid · 1 only in Ledger",
    );
    assert!(says(cx, "0002") && says(cx, "0003"));
    assert!(!says(cx, "Comparison pair 1"));
    click(cx, "table-form-apply");
    assert!(presses::closed(cx));
}

#[gpui::test]
fn compare_tables_never_leaves_out_a_shared_column_unasked(app: &mut TestAppContext) {
    compare_tables_accepts_omitted_columns_by_key(app, "enter");
}

#[gpui::test]
fn compare_tables_accepts_omitted_columns_with_space(app: &mut TestAppContext) {
    compare_tables_accepts_omitted_columns_by_key(app, "space");
}

fn compare_tables_accepts_omitted_columns_by_key(app: &mut TestAppContext, key: &'static str) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    // The amount is the 18th shared column, and the only one that differs.
    let names: Vec<_> = (1..=16).map(|n| format!("v{n}")).collect();
    let file = |amount| {
        format!(
            "id,{},amount\n0001{},{amount}\n",
            names.join(","),
            ",x".repeat(16)
        )
    };
    let files = [file("100"), file("999")];
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        files.each_ref().map(|f| &**f),
    );
    wait_for_comparison(cx, "1 same · 0 different");
    assert!(says(cx, "Left out of the first table (1) · amount"));
    assert!(says(cx, "Left out of the second table (1) · amount"));
    let before = bytes(&studio, cx);
    click(cx, "table-form-apply");
    assert_eq!(bytes(&studio, cx), before);
    assert!(cx.debug_bounds("table-form").is_some());
    let focused_label = |cx: &mut VisualTestContext| {
        cx.update(|w, _| {
            let tree: Wire = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let focus = tree["gpui_focus"].as_str().expect("focused control");
            tree["nodes"][focus]["aria"]["label"].clone()
        })
    };
    assert_eq!(focused_label(cx), "Use the columns below");
    let consent = cx.debug_bounds("compare-accept-columns").unwrap();
    let settings = cx.debug_bounds("table-form-settings").unwrap();
    assert!(consent.top() >= settings.top() && consent.bottom() <= settings.bottom());

    keys(cx, key);
    assert_eq!(bytes(&studio, cx), before);
    assert!(cx.debug_bounds("compare-too-many").is_some());
    // The focused button activates on key release, as it does on mouse release.
    let keystroke = gpui::Keystroke::parse(key).unwrap();
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
    assert!(cx.debug_bounds("compare-too-many").is_none());
    assert!(says(cx, "Left out of the first table (1) · amount"));
    assert!(says(cx, "Left out of the second table (1) · amount"));
    assert_eq!(focused_label(cx), "Add comparison column");
    assert_eq!(bytes(&studio, cx), before);
    click(cx, "table-form-apply");
    assert!(presses::closed(cx));
    assert_ne!(bytes(&studio, cx), before);
}

#[gpui::test]
fn compare_tables_matches_rows_by_a_column_with_a_long_name(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let key = "k".repeat(129);
    let files = [
        format!("{key},amount\n0001,5\n0002,7\n"),
        format!("{key},amount\n0002,8\n0001,5\n"),
    ];
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        files.each_ref().map(|f| &**f),
    );
    wait_for_comparison(cx, "1 same · 1 different");
    click(cx, "table-form-apply");
    assert!(presses::closed(cx));
    let rows = run_comparison(&studio, cx);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][..3], ["0002", "7", "8"]);
}

#[gpui::test]
fn compare_tables_settings_and_result_names_follow_tab_order(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    for control in ["pair-0-options", "pair-1-options", "compare-names"] {
        presses::press(cx, control);
    }
    let stops = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, c| {
            let picker = s.picker.as_ref().unwrap();
            let stops = picker.table_form.as_ref().unwrap().stops(c);
            (stops, [picker.cancel.clone(), picker.submit.clone()])
        })
    };
    // Start at the first stop, and let Tab reach each visible field and both
    // footer buttons, including the scrolled part of the settings.
    let (mut stops, footer) = stops(&studio, cx);
    cx.update(|w, c| {
        stops.retain(|stop| stop.is_rendered(w));
        stops.extend(footer);
        assert!(stops.len() >= 24);
        w.focus(&stops[0], c);
    });
    settle(cx);
    for (index, stop) in stops.iter().enumerate().skip(1) {
        keys(cx, "tab");
        cx.update(|w, _| assert!(stop.is_focused(w), "Tab stop {index}"));
    }
    keys(cx, "escape");
    assert!(presses::closed(cx));
}

#[gpui::test]
fn compare_tables_keeps_labels_distinct_from_status_and_each_other(app: &mut TestAppContext) {
    use table_form::{Open, PairPart};

    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        [
            "invoice,same,Same\n0001,a,b\n",
            "invoice,same,Same\n0001,c,d\n",
        ],
    );
    wait_for_comparison(cx, "same 2, Same 3");
    presses::press(cx, "compare-add-value");
    for side in [0, 1] {
        presses::choose(&studio, cx, Open::Pair(3, PairPart::Column(side)), 1);
    }
    wait_for_comparison(cx, "same 2, Same 3, same 4");
    presses::press(cx, "compare-names");
    keys(cx, "tab ctrl-a");
    cx.simulate_input("Same");
    settle(cx);
    // Reopening settings and refreshing suggestions must leave manual names alone.
    presses::choose(&studio, cx, Open::Pair(3, PairPart::Column(1)), 2);
    presses::press(cx, "compare-names");
    assert!(!says(cx, "Status column"));
    let before = bytes(&studio, cx);
    click(cx, "table-form-apply");
    assert_eq!(bytes(&studio, cx), before);
    assert!(says(
        cx,
        "Use a label that differs from the other labels and status text."
    ));
    assert!(says(cx, "Status column"));
}

#[gpui::test]
fn compare_tables_follows_a_renamed_source_in_saved_edit(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let column = "Total outstanding amount in minor units on the date this invoice was reconciled";
    let fixtures = COMPARE_INVOICES.map(|csv| csv.replace("amount_minor", column));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        fixtures.each_ref().map(String::as_str),
    );
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");

    let wire: Wire = serde_json::from_slice(&bytes(&studio, cx)).unwrap();
    let first = wire["body"][2]["inputs"]["left"]["id"].as_str().unwrap();
    let source = Box::leak(format!("data-item-{first}").into_boxed_str());
    click(cx, "data-tab");
    click(cx, source);
    click(cx, "data-rename");
    cx.simulate_input("Outstanding invoices awaiting payment");
    keys(cx, "enter");
    click(cx, "saved-table-edit");
    wait_for_comparison(cx, "1 only in Outstanding invoices awaiting payment");
    assert!(says(cx, "First table"));
    assert!(says(cx, column));
    click(cx, "table-form-apply");
    assert!(presses::closed(cx));
}

#[gpui::test]
fn compare_tables_matches_different_columns_and_number_formats(app: &mut TestAppContext) {
    use table_form::{Open, PairPart};

    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        [
            "Invoice;Due\n2026-12-30;12.50\n2026-12-31;10.01\n;19.40\nUnknown;21.41\n",
            "Ledger date;Paid\n30/12/2026;12,50\n31/12/2026;10,00\n",
        ],
    );
    wait_for_comparison(cx, "Choose one column from each table");
    for side in [0, 1] {
        presses::choose(&studio, cx, Open::Pair(0, PairPart::Column(side)), 0);
    }
    presses::press(cx, "pair-0-options");
    presses::choose(&studio, cx, Open::Pair(0, PairPart::Reading(0)), 6);
    presses::choose(&studio, cx, Open::Pair(0, PairPart::Reading(1)), 1);
    presses::press(cx, "pair-0-options");

    presses::press(cx, "compare-add-value");
    for side in [0, 1] {
        presses::choose(&studio, cx, Open::Pair(1, PairPart::Column(side)), 1);
    }
    presses::press(cx, "pair-1-options");
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(0)), 2);
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(1)), 2);
    wait_for_comparison(
        cx,
        "1 same · 1 different · 2 only in Unpaid · 0 only in Ledger",
    );
    assert!(says(cx, "Different, 10.01") && says(cx, "Different, 10,00"));
    assert!(says(cx, "Unpaid · 1 empty · 1 unreadable"));
}

#[gpui::test]
fn compare_tables_refreshes_omissions_when_a_preview_file_changes(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let original = "ID,Amount\nA,10\nB,20\n";
    compare_fresh(&studio, cx, directory.path(), [original; 2]);
    wait_for_comparison(cx, "2 same · 0 different");
    assert!(says(cx, "Left out of the second table (0)"));
    let before = bytes(&studio, cx);

    let replacement = directory.path().join("replacement.csv");
    for (data, old_counts, counts, omitted) in [
        (
            "AuditOnly,Amount,ID\nnote,10,A\nnote,30,B\n",
            "2 same · 0 different",
            "1 same · 1 different",
            "Left out of the second table (1) · AuditOnly",
        ),
        (
            "ID,NewOnDisk,Amount\nA,note,30\nB,note,30\n",
            "1 same · 1 different",
            "0 same · 2 different",
            "Left out of the second table (1) · NewOnDisk",
        ),
    ] {
        std::fs::write(&replacement, data).unwrap();
        presses::delay_preview(&studio, cx);
        click(cx, "run-file-other-1");
        assert!(!says(cx, "Left out of the second table"));
        assert!(!says(cx, old_counts));
        select_comparison_file(cx, &replacement);
        comparison_pause(cx);
        assert!(!says(cx, "Left out of the second table"));
        assert!(!says(cx, old_counts));
        wait_for_comparison(cx, counts);
        assert!(says(cx, omitted));
        assert!(says(cx, "Left out of the first table (0)"));
    }
    assert_eq!(bytes(&studio, cx), before);
}

#[gpui::test]
fn compare_tables_reattaches_after_a_source_column_changes(app: &mut TestAppContext) {
    use table_form::{Open, PairPart};

    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");

    let new_file = directory.path().join("ledger-revised.csv");
    std::fs::write(
        &new_file,
        "invoice,net_minor,AuditOnly\n0004,10,one\n0002,24999,two\n0005,7200,three\n0001,12000,four\n",
    )
    .unwrap();
    keys(cx, "ctrl-f");
    cx.simulate_input("#2");
    keys(cx, "enter");
    give_read_file(cx, &new_file, "net_minor");
    click(cx, "table-form-apply");
    for _ in 0..200 {
        if !studio.read_with(cx, |s, _| s.reads_file_columns()) {
            break;
        }
        comparison_pause(cx);
    }
    keys(cx, "ctrl-f");
    cx.simulate_input("#3");
    keys(cx, "enter");
    click(cx, "saved-table-edit");
    click(cx, "table-form-apply");
    wait_for_comparison(cx, "Choose a column that is still in the table");
    assert!(cx.debug_bounds("table-form").is_some());
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Column(1)), 1);
    wait_for_comparison(cx, "2 same · 1 different");
    assert!(says(cx, "Left out of the second table (1) · AuditOnly"));
    click(cx, "table-form-apply");
    assert!(presses::closed(cx));
}

#[gpui::test]
fn compare_tables_run_names_the_table_and_key_that_stopped_it(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    // The next month's file is not as clean as the one in the form.
    std::fs::write(
        directory.path().join("ledger.csv"),
        "invoice,amount_minor\n0001,12000\n0002,24999\n0002,25000\n",
    )
    .unwrap();
    setup(cx);
    for confirm in ["run-file-confirm-0", "run-file-confirm-1"] {
        if cx.debug_bounds(confirm).is_some() {
            click(cx, confirm);
            comparison_pause(cx);
        }
    }
    click(cx, "runtime-v1-submit");
    assert_eq!(
        terminal(&studio, cx),
        runtime_v1::Terminal::Failed(runtime_v1::Failure::DuplicateKey)
    );
    for words in [
        "Stopped at step: Compare tables",
        "Ledger has the same invoice in more than one row: “0002” (rows 3 and 4)",
        "Compare tables needs each invoice once. Correct the file, or add another match column in the step.",
    ] {
        assert!(says(cx, words), "{words}");
    }
    assert!(!says(cx, "Unpaid has more than one row"));
    assert!(cx.debug_bounds("run-results-show-step").is_some());
}

#[test]
fn compare_tables_shows_where_each_value_of_a_repeated_key_ends() {
    let shown = |parts: &[&str]| {
        let parts: Vec<_> = parts.iter().map(|part| part.to_string()).collect();
        run_results::quoted_key(&parts)
    };
    assert_eq!(shown(&["0002"]), "“0002”");
    assert_eq!(shown(&["A, B", "C"]), "“A, B” + “C”");
    assert_eq!(shown(&["A", "B, C"]), "“A” + “B, C”");
}

#[test]
fn compare_tables_names_invisible_characters_in_duplicate_keys() {
    let rows = runtime_v1::DuplicateKeyRows {
        right: false,
        keys: [vec!["Nguyễn\u{a0}01".into()], vec!["Nguyễn 01".into()]],
        lines: [3, 8],
    };
    assert_eq!(
        run_results::duplicate_keys(&rows, Locale::En),
        "“Nguyễn[U+00A0]01” (row 3) / “Nguyễn 01” (row 8)"
    );
}

#[gpui::test]
fn form_switch_compare_applies_and_opens_read_csv(app: &mut TestAppContext) {
    let directory = folder();
    let empty = flow(json!([]), json!([]));
    let (studio, cx) = mount(app, &empty, Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    let (first, depth) = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            draft.document().body()[0].id().clone(),
            draft.editor().undo_depth(),
        )
    });
    studio.update_in(cx, |s, _, c| {
        s.document.editable_mut().unwrap().view = View::Steps;
        c.notify();
    });
    settle(cx);
    click(cx, "saved-table-edit");
    click(cx, "compare-all");
    let at = studio.read_with(cx, |s, _| {
        s.canvas_controls.borrow()[&format!("node-{}", first.as_str())]
            .bounds
            .get()
            .center()
    });
    cx.simulate_click(at, gpui::Modifiers::default());
    settle(cx);
    assert!(cx.debug_bounds("form-leave-question").is_some());
    click(cx, "table-form-apply");
    assert!(cx.debug_bounds("read-path").is_some());
    assert!(cx.update(|w, c| w.focused(c).is_some_and(|f| f.is_rendered(w))));
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref(), Some(&first));
        assert_eq!(draft.editor().undo_depth(), depth + 1);
    });
}

/// The cloth, the threads and the open cards all say what the run gave, each
/// in its place, and all of it works with the keyboard.
#[gpui::test]
fn compare_tables_cloth_threads_and_open_cards_go_together(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different · 1 only in Unpaid · 1 only in Ledger");
    click(cx, "table-form-apply");
    run_comparison(&studio, cx);
    let steps = studio.read_with(cx, |s, _| {
        let body = s.document.editable().unwrap().document().body();
        body.iter().map(|node| node.id().clone()).collect::<Vec<_>>()
    });
    let choose = |cx: &mut VisualTestContext, at: usize| {
        studio.update(cx, |s, c| {
            let draft = s.document.editable_mut().unwrap();
            draft.select_steps(&steps[at], false, false);
            c.notify();
        });
        settle(cx);
    };

    // The full view holds the cloth. Each thread says which row it represents.
    let grid = studio.read_with(cx, |s, c| {
        s.results.as_ref().unwrap().differences().unwrap().focus_handle(c)
    });
    cx.update(|w, c| w.focus(&grid, c));
    keys(cx, "ctrl-enter");
    assert!(cx.debug_bounds("result-full-table").is_some());
    assert!(cx.debug_bounds("difference-cloth").is_some());
    for _ in 0..12 {
        if says(cx, "Difference 1 of 1, invoice 0002, 1 column") {
            break;
        }
        keys(cx, "shift-tab right");
    }
    assert!(says(cx, "Difference 1 of 1, invoice 0002, 1 column"));
    keys(cx, "right");
    assert!(says(cx, "Only in Unpaid, 1 of 1, invoice 0003"));
    keys(cx, "right");
    assert!(says(cx, "Only in Ledger, 1 of 1, invoice 0005"));
    keys(cx, "left left");
    assert!(says(cx, "Difference 1 of 1, invoice 0002, 1 column"));

    keys(cx, "escape");
    assert!(cx.debug_bounds("result-full-table").is_none());
    // The threads go into Results only from the step whose result is there.
    choose(cx, 2);
    assert_eq!(studio.read_with(cx, |s, _| s.threads_into_results()), Some(2));
    // A table has its colour only while its thread is there.
    let theme = studio.read_with(cx, |s, _| s.theme());
    let first = |s: &Studio| {
        let draft = s.document.editable().unwrap();
        let mut tables = draft.document().variables().iter();
        tables.find(|one| one.name == "Unpaid").unwrap().id.clone()
    };
    let ink = |s: &Studio, _: &App| s.thread_ink(&first(s), theme);
    assert_eq!(studio.read_with(cx, ink), Some(theme.yarn().tables[0]));
    choose(cx, 0);
    assert_eq!(studio.read_with(cx, |s, _| s.threads_into_results()), None);
    assert_eq!(studio.read_with(cx, ink), None);

    // Closed, they glide down before they are gone.
    studio.update(cx, |s, c| {
        s.sheet.glides = true;
        c.set_reduce_motion(false);
    });
    choose(cx, 2);
    studio.update_in(cx, |s, w, c| s.close_results(w, c));
    settle(cx);
    assert!(cx.debug_bounds("results-sheet").is_some());
    assert_eq!(studio.read_with(cx, |s, _| s.threads_into_results()), None);
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.update(|_, c| c.set_reduce_motion(true));
    settle(cx);
    assert!(cx.debug_bounds("results-sheet").is_none());

    // Close enough, each card opens into its rows, inside of itself.
    let rows = |step: usize| -> &'static str {
        format!("flowchart-first-rows-{}", steps[step].as_str()).leak()
    };
    let card = |cx: &mut VisualTestContext, step: usize| {
        studio.read_with(cx, |s, _| {
            let name = format!("node-{}", steps[step].as_str());
            s.canvas_controls.borrow()[&name].bounds.get()
        })
    };
    assert!((0..3).all(|step| cx.debug_bounds(rows(step)).is_none()));
    let apart = card(cx, 1).top() - card(cx, 0).top();
    for _ in 0..10 {
        studio.update_in(cx, |s, w, c| s.change_zoom(Some(0.1), w, c));
        settle(cx);
    }
    for step in 0..3 {
        let (card, rows) = (card(cx, step), cx.debug_bounds(rows(step)).unwrap());
        assert_eq!(card.intersect(&rows), rows, "step {step}");
    }
    // The flow keeps its shape: nothing is pushed away by what opens.
    let now = card(cx, 1).top() - card(cx, 0).top();
    assert!((now - apart * 2.).abs() < px(1.), "{apart:?} {now:?}");
}

#[gpui::test]
fn match_suggest_key_rule_values_and_undo(app: &mut TestAppContext) {
    use lensweft_editor::workflow::typed_join::{JoinCompare, saved_compare};
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1280., 720.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        [
            "Order,Cost\nA,10\nB,12\nC,10\n",
            "Reference,Amount\nA,10\nb,13\nC,10\n",
        ],
    );
    let before = bytes(&studio, cx);
    wait_for_comparison(cx, "Match by Order = Reference");
    assert!(says(cx, "2 of 3 rows match"));
    assert!(says(cx, "Ignore case"));
    assert!(cx.debug_bounds("match-use-key").is_some());
    assert_eq!(bytes(&studio, cx), before);
    // Focus starts on the first source. The second, key and rule follow.
    keys(cx, "tab tab tab");
    let key = gpui::Keystroke::parse("space").unwrap();
    keys(cx, "space");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: key });
    settle(cx);
    wait_for_comparison(cx, "3 same");
    assert_eq!(bytes(&studio, cx), before);
    assert!(says(cx, "Compare 1 column"));
    presses::press(cx, "match-use-values");
    wait_for_comparison(cx, "2 same · 1 different");
    assert_eq!(bytes(&studio, cx), before);
    click(cx, "table-form-apply");
    studio.read_with(cx, |s, _| {
        let Node::Action {
            action: Action::Catalog(step),
            ..
        } = &s.document.editable().unwrap().document().body()[2]
        else {
            panic!()
        };
        let compare = saved_compare(step).unwrap();
        assert!(matches!(
            compare.pairs[0].compare,
            JoinCompare::Text {
                ignore_case: true,
                ignore_spaces: false,
                normalize_nfc: false,
                ignore_leading_zeros: false,
            }
        ));
        assert!(matches!(
            compare.values[0].compare,
            JoinCompare::Number { .. }
        ));
    });
    keys(cx, "ctrl-z");
    assert_eq!(
        studio.read_with(cx, |s, _| s
            .document
            .editable()
            .unwrap()
            .document()
            .body()
            .len()),
        2
    );
}

#[gpui::test]
fn match_suggest_more_values_after_named_pair(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        [
            "ID,Debit-Amount,OldAmount,OldNote\nA,40,10,red\nB,40,20,blue\n",
            "ID,Debit Amount,NewAmount,NewNote\nA,40,10,oak\nB,40,25,elm\n",
        ],
    );
    wait_for_comparison(cx, "2 same · 0 different");
    wait_for_comparison(cx, "Compare 1 column");
    assert!(says(cx, "Left out of the first table (2) · OldAmount, OldNote"));
    assert!(says(cx, "Left out of the second table (2) · NewAmount, NewNote"));
    assert!(says(cx, "Exact text"));
    presses::press(cx, "match-use-values");
    wait_for_comparison(cx, "1 same · 1 different");
    assert!(says(cx, "Left out of the first table (1) · OldNote"));
    assert!(says(cx, "Left out of the second table (1) · NewNote"));
}

#[gpui::test]
fn match_suggest_adding_case_keeps_rows_matched_by_spaces(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        ["ID\nA  B\nC\nX\n", "ID\nA B\nc\nX\n"],
    );
    wait_for_comparison(cx, "Ignore case · 1 more");
    presses::press(cx, "match-use-rule");
    wait_for_comparison(cx, "3 same");
}

#[gpui::test]
fn compare_tables_previews_and_saves_both_new_key_switches(app: &mut TestAppContext) {
    use lensweft_editor::workflow::typed_join::{JoinCompare, saved_compare};

    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        ["id\nsame\nNguyễn\n0042\n", "id\nsame\nNguye\u{302}\u{303}n\n42\n"],
    );
    wait_for_comparison(cx, "1 same · 0 different");
    let before = bytes(&studio, cx);
    presses::press(cx, "pair-0-options");
    let toggle = |cx: &mut VisualTestContext| {
        keys(cx, "space");
        let keystroke = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    };
    keys(cx, "tab tab tab");
    toggle(cx);
    wait_for_comparison(cx, "2 same · 0 different");
    keys(cx, "tab");
    toggle(cx);
    wait_for_comparison(cx, "3 same · 0 different");
    assert_eq!(bytes(&studio, cx), before);
    click(cx, "table-form-apply");
    studio.read_with(cx, |s, _| {
        let Node::Action {
            action: Action::Catalog(step),
            ..
        } = &s.document.editable().unwrap().document().body()[2]
        else {
            panic!()
        };
        let compare = saved_compare(step).unwrap();
        assert!(matches!(
            compare.pairs[0].compare,
            JoinCompare::Text { normalize_nfc: true, ignore_leading_zeros: true, .. }
        ));
    });
}

#[gpui::test]
fn match_suggest_leading_zeros_cancel_and_late_preview(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        ["Order\n0001\n2.0\n", "Code\n1\n2\n"],
    );
    let before = bytes(&studio, cx);
    wait_for_comparison(cx, "Ignore leading zeros · 1 more");
    assert!(!says(cx, "Compare as numbers"));
    assert!(cx.debug_bounds("match-use-key").is_none());
    presses::press(cx, "match-use-rule");
    keys(cx, "escape");
    for _ in 0..3 {
        comparison_pause(cx);
    }
    assert!(cx.debug_bounds("match-use-rule").is_none());
    assert_eq!(bytes(&studio, cx), before);
}

#[gpui::test]
fn match_suggest_keeps_new_sources_when_an_old_preview_returns(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(
        &studio,
        cx,
        directory.path(),
        ["Order\nX\nY\n", "Code\nX\nY\n"],
    );
    wait_for_comparison(cx, "Match by Order = Code");
    presses::delay_preview(&studio, cx);
    presses::press(cx, "compare-all");
    comparison_pause(cx);
    // The closest table (Ledger) is first in the selector, second in the form.
    presses::choose(&studio, cx, table_form::Open::Source(0), 0);
    assert!(!says(cx, "Match by Order = Code"));
    wait_for_comparison(cx, "Match by Code = Order");
    assert!(!says(cx, "Match by Order = Code"));
    presses::press(cx, "match-use-key");
    wait_for_comparison(cx, "2 same");
}

#[gpui::test]
fn compare_tables_waits_for_omissions_from_replacement_files(app: &mut TestAppContext) {
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    let names: Vec<_> = (1..=16).map(|n| format!("v{n}")).collect();
    let fixture = format!("id,{},amount\n0001{},100\n", names.join(","), ",x".repeat(16));
    compare_fresh(&studio, cx, directory.path(), [&fixture, &fixture]);
    wait_for_comparison(cx, "Left out of the second table (1) · amount");

    let replacement = directory.path().join("replacement.csv");
    std::fs::write(&replacement, fixture.replace("100", "999")).unwrap();
    click(cx, "run-file-other-1");
    assert!(cx.did_prompt_for_paths());
    assert!(cx.debug_bounds("compare-left-out").is_none());
    assert!(cx.debug_bounds("compare-accept-columns").is_none());
    select_comparison_file(cx, &replacement);
    wait_for_comparison(cx, "Left out of the second table (1) · amount");
    click(cx, "compare-accept-columns");

    click(cx, "run-file-other-1");
    select_comparison_file(cx, &replacement);
    wait_for_comparison(cx, "Left out of the second table (1) · amount");
    assert!(cx.debug_bounds("compare-accept-columns").is_some());

    let narrow = directory.path().join("narrow.csv");
    std::fs::write(&narrow, fixture.replace(",amount", "").replace(",100", "")).unwrap();
    click(cx, "run-file-other-1");
    select_comparison_file(cx, &narrow);
    wait_for_comparison(cx, "Left out of the second table (0)");
    assert!(cx.debug_bounds("compare-accept-columns").is_none());
}

#[gpui::test]
fn mounted_w2_export_workbook(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1366., 720.));
    cx.simulate_scale_factor_change(1.);
    compare_fresh_named(
        &studio,
        cx,
        directory.path(),
        ["Orders.csv", "Dispatch.csv"],
        [
            "Order,Amount\n1001,420\n1002,1150\n1003,300\n",
            "Order,Amount\n1001,420\n1002,1120\n1004,640\n",
        ],
    );
    wait_for_comparison(cx, "1 same · 1 different");
    click(cx, "table-form-apply");
    run_comparison(&studio, cx);
    let path = directory.path().join("Order comparison.xlsx");
    let original = b"existing workbook";
    std::fs::write(&path, original).unwrap();
    use crate::ui::form_controls::field::gallery::w2_locales;
    for &locale in w2_locales() {
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        settle(cx);
        crate::studio::results::tests::capture_replacement(
            &studio,
            cx,
            "run-export-workbook",
            &path,
            locale.label(Msg::Source("Replace this Excel file?", "Thay thế tệp Excel này?")),
            "replace-workbook",
        );
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
}

#[gpui::test]
fn comparison_workbook_from_results_round_trips_whole_source_rows(app: &mut TestAppContext) {
    use table_form::{Open, PairPart};

    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh_named(
        &studio,
        cx,
        directory.path(),
        ["Hóa đơn.csv", "Sổ cái.csv"],
        [
            "invoice,amount,first_note\n0001,12,ok\n0002,25,seen\n0003,30,=1+2\n",
            "invoice,amount,second_note\n0001,12,ok\n0002,26,seen\n0004,72,Đã trả\n",
        ],
    );
    wait_for_comparison(cx, "1 same · 1 different");
    presses::press(cx, "pair-1-options");
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(0)), 2);
    presses::choose(&studio, cx, Open::Pair(1, PairPart::Reading(1)), 2);
    wait_for_comparison(cx, "1 same · 1 different");
    click(cx, "table-form-apply");
    let run = run_comparison(&studio, cx);
    let exported = directory.path().join("comparison.xlsx");
    // The one file that has all of a comparison comes first, and what sets
    // values apart stands with the CSV file.
    click(cx, "results-export-menu");
    let entries = [
        "run-export-workbook",
        "run-export-copy",
        "run-export-save",
        "run-export-comma",
        "run-export-tab",
    ];
    let entries = entries.map(|entry| cx.debug_bounds(entry).unwrap().top());
    assert!(entries.is_sorted(), "{entries:?}");
    save_comparison_workbook(&studio, cx, &exported);
    // It is said once, and the counts of the comparison keep their room.
    assert!(cx.debug_bounds("studio-status").is_some());
    assert!(cx.debug_bounds("run-export-status").is_none());
    let workbook = std::fs::read(&exported).unwrap();
    let read = |sheet: &str| read_comparison_worksheet(&workbook, sheet).1;

    let summary = read("Summary");
    assert!(summary.contains(&vec!["First source".into(), "Hóa đơn.csv".into()]));
    assert!(summary.contains(&vec!["Second source".into(), "Sổ cái.csv".into()]));
    assert!(summary.iter().any(|row| row[1] == "first_note"));
    assert!(summary.iter().any(|row| row[1] == "second_note"));
    let differences = read("Differences");
    assert_eq!(&differences[0][..3], &run[0][..3]);
    assert_eq!(differences[0][3], "1");
    assert_eq!(read("Only in Hóa đơn.csv"), [["0003", "30", "=1+2"]]);
    assert_eq!(read("Only in Sổ cái.csv"), [["0004", "72", "Đã trả"]]);

    if let Some(path) = std::env::var_os("LENSWEFT_TEST_WORKBOOK_SAMPLE") {
        std::fs::write(path, workbook).unwrap();
    }
}


fn save_comparison_workbook(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &std::path::Path) {
    crate::studio::results::tests::choose_entry(cx, "run-export-workbook");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(path.to_path_buf()));
    for _ in 0..200 {
        if studio.read_with(cx, |s, _| s.result_export.active.is_none()) {
            break;
        }
        comparison_pause(cx);
    }
}

fn read_comparison_worksheet(workbook: &[u8], sheet: &str) -> (String, Vec<Vec<String>>) {
        let wire = serde_json::to_vec(&json!({
            "schema_version":1,"workflow_id":"export","name":"Read workbook","revision":1,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[{"id":"table","name":"Table","type":"DataTable","scope":"output"}],
            "body":[{"id":"reader","kind":"action","action":"excel.read_file","version":1,
                "inputs":{
                    "path":{"kind":"literal","value":{"type":"FilePath","value":"fixture.csv"}},
                    "sheet":{"kind":"literal","value":{"type":"Text","value":sheet}}
                },
                "outputs":{"table":"table"}}]
        }))
        .unwrap();
        let mut report = crate::studio::result_export::tests::run_fixture(workbook, &wire);
        assert_eq!(report.terminal, lensweft_runtime::runtime_v1::Terminal::Succeeded, "{sheet}");
        let (_, lensweft_runtime::runtime_v1::Value::Table(table)) = report.outputs.pop().unwrap() else {
            panic!("workbook sheet {sheet} should give a table");
        };
        let first = table.columns().next().unwrap().name.to_owned();
        let rows = table.rows().iter().map(|row| row.cells().to_vec()).collect();
        (first, rows)
}

#[gpui::test]
fn previous_comparison_workbook_labels_the_earlier_result_in_both_languages(app: &mut TestAppContext) {
    use crate::studio::{
        result_export::tests::read_report,
        results::{Item, tests::choose_entry},
    };

    let directory = folder();
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");
    click(cx, "table-form-apply");
    run_comparison(&studio, cx);
    let last_output = studio.read_with(cx, |s, _| s.last_report().unwrap().outputs.len() - 1);
    let selected_previous =
        |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                s.results.as_ref().unwrap().item == Some(Item::Previous(last_output))
            })
        };
    studio.update_in(cx, |s, w, c| {
        let mut failed = read_report(b"Item\nTea\n", vec![]);
        failed.terminal = runtime_v1::Terminal::Failed(runtime_v1::Failure::Limit);
        failed.outputs.clear();
        failed.tables.clear();
        s.replace_report(failed, w, c);
    });
    settle(cx);
    choose_entry(cx, "results-toggle-list");
    click(cx, "result-problem");
    for _ in 0..=last_output + 3 {
        if selected_previous(cx) {
            break;
        }
        keys(cx, "down");
    }
    assert!(selected_previous(cx));
    for (locale, sheet, prefix) in [
        (Locale::En, "Summary", "Earlier result · "),
        (Locale::Vi, "Tổng quan", "Kết quả của lượt chạy trước · "),
    ] {
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.results_change_language(w, c);
        });
        settle(cx);
        let file = directory.path().join(format!("{sheet}.xlsx"));
        save_comparison_workbook(&studio, cx, &file);
        let workbook = std::fs::read(file).unwrap();
        let (first_line, _) = read_comparison_worksheet(&workbook, sheet);
        assert!(first_line.starts_with(prefix), "{first_line}");
    }
}

/// A setting of the person: by key, in the menu and with the search, and never
/// in the workflow.
#[gpui::test]
fn the_threads_are_shown_as_the_person_chose(app: &mut TestAppContext) {
    use crate::studio::choices::Threads;
    let directory = folder();
    let long = directory.path().canonicalize().unwrap();
    let long = std::path::Path::new(long.to_str().unwrap().trim_start_matches(r"\\?\"));
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, long, COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different · 1 only in Unpaid · 1 only in Ledger");
    click(cx, "table-form-apply");
    run_comparison(&studio, cx);
    let saved = bytes(&studio, cx);
    let chosen = |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| s.choices.threads);
    let into_results =
        |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| s.threads_into_results());
    cx.update(|w, c| studio.update(c, |s, c| w.focus(&s.focus, c)));
    settle(cx);
    assert_eq!((chosen(cx), into_results(cx)), (Threads::Chosen, Some(2)));
    // The key goes through the three.
    keys(cx, "t");
    assert_eq!((chosen(cx), into_results(cx)), (Threads::All, Some(2)));
    keys(cx, "t");
    assert_eq!((chosen(cx), into_results(cx)), (Threads::None, None));
    // The menu says which one it is, and sets it.
    click(cx, "canvas-layout");
    assert!(cx.debug_bounds("view.no_threads").is_some());
    click(cx, "view.all_threads");
    assert_eq!(chosen(cx), Threads::All);
    assert!(bytes(&studio, cx) == saved);
    // In rows there are none, and both say why.
    cx.update(|w, c| studio.update(c, |s, c| w.focus(&s.focus, c)));
    keys(cx, "alt-2");
    keys(cx, "t");
    assert_eq!(chosen(cx), Threads::All);
    assert!(says(cx, "Threads show in Flowchart, from top to bottom."));
    keys(cx, "alt-1");
    // A letter in a field is only a letter.
    keys(cx, "ctrl-k t");
    assert_eq!(chosen(cx), Threads::All);
}

#[test]
fn compare_tables_names_canonically_equivalent_duplicate_key_spellings() {
    let rows = runtime_v1::DuplicateKeyRows {
        right: false,
        keys: [vec!["Café!".into()], vec!["Cafe\u{301}!".into()]],
        lines: [3, 8],
    };
    let words = run_results::duplicate_keys(&rows, Locale::En);
    assert!(words.contains("Caf[U+00E9]!"), "{words}");
    assert!(words.contains("Caf[U+0065][U+0301]!"), "{words}");
}

#[gpui::test]
fn compare_tables_blocks_apply_before_replacement_omissions(app: &mut TestAppContext) {
    let directory = folder();
    let long = directory.path().canonicalize().unwrap();
    let long = std::path::Path::new(long.to_str().unwrap().trim_start_matches(r"\\?\"));
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, long, COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");

    let replacement = long.join("replacement.csv");
    std::fs::write(&replacement, "invoice,amount_minor\n0001,12345\n").unwrap();
    presses::delay_preview(&studio, cx);
    click(cx, "run-file-other-1");
    select_comparison_file(cx, &replacement);
    assert!(cx.debug_bounds("compare-left-out").is_none());
    click(cx, "table-form-apply");
    assert!(cx.debug_bounds("table-form-apply").is_some());
    assert!(says(cx, "Choose which columns to compare first."));
}

#[gpui::test]
fn table_form_keeps_replacement_omissions_when_comparison_stops(app: &mut TestAppContext) {
    let directory = folder();
    let long = directory.path().canonicalize().unwrap();
    let long = std::path::Path::new(long.to_str().unwrap().trim_start_matches(r"\\?\"));
    let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
    resize(cx, (1440., 900.));
    compare_fresh(&studio, cx, long, COMPARE_INVOICES);
    wait_for_comparison(cx, "2 same · 1 different");

    let replacement = long.join("replacement.csv");
    std::fs::write(
        &replacement,
        "invoice,amount_minor,AuditOnly\n0001,12345,note\n",
    )
    .unwrap();
    presses::stop_preview_after_reads(&studio, cx);
    click(cx, "run-file-other-1");
    select_comparison_file(cx, &replacement);

    wait_for_comparison(cx, "Left out of the second table (1) · AuditOnly");
    assert!(says(cx, "Stopped. You can press Apply without the rows."));
    assert!(!says(cx, "2 same · 1 different"));
    click(cx, "table-form-apply");
    assert!(presses::closed(cx));
}
