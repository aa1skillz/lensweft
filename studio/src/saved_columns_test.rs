/// Open the dialog for the columns of `table` in a fresh Variables view.
fn open_columns(studio: &Entity<Studio>, cx: &mut VisualTestContext, table: &'static str) {
    studio.update_in(cx, |s, w, c| s.open_variables(w, c));
    settle(cx);
    click(cx, table);
    assert!(cx.debug_bounds("define-columns-dialog").is_some());
}

fn answer(cx: &mut VisualTestContext, path: &std::path::Path) {
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![path.to_owned()])
    });
    settle(cx);
}

fn bytes(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<u8> {
    studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes())
}

/// The defined columns of `raw`: identity and name.
fn defined(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<(String, String)> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(attached) = &s.tabular_metadata else {
            return Vec::new();
        };
        let table = Id::new("raw").unwrap();
        attached
            .attachment
            .describe_schema(draft.document(), &s.document_session, &table)
            .unwrap()
            .columns()
            .iter()
            .map(|c| (c.id().as_str().to_owned(), c.spec().caption.clone()))
            .collect()
    })
}

fn names(columns: &[(String, String)]) -> Vec<&str> {
    columns.iter().map(|(_, name)| name.as_str()).collect()
}

/// The goal of saved column names, from an empty draft to the table after the
/// workflow was closed, opened by another Studio and run.
#[gpui::test]
fn a_reopened_workflow_runs_with_the_column_names_it_was_saved_with(app: &mut TestAppContext) {
    let folder = folder();
    let orders = folder.path().join("đơn hàng.csv");
    for (index, (locale, dark, bounds)) in SIZES.into_iter().enumerate() {
        std::fs::write(&orders, ROWS).unwrap();
        let tables = json!([
            table("raw", "local"),
            table("kept", "local"),
            table("sorted", "output"),
        ]);
        let (studio, cx) = mount(app, &flow(tables, json!([])), locale, dark);
        author_read(&studio, cx, "/lensweft-missing/orders.csv");

        resize(cx, bounds);
        open_columns(&studio, cx, "define-columns-raw");
        if index == 0 {
            click(cx, "schema-from-file");
        } else {
            keys(cx, "tab");
            keys(cx, "enter");
        }
        answer(cx, &orders);
        assert!(says(cx, "đơn hàng.csv"));
        assert!(
            defined(&studio, cx).is_empty(),
            "nothing is defined before Apply"
        );
        if index == 0 {
            click(cx, "schema-apply");
        } else {
            keys(cx, "enter");
        }
        assert!(cx.debug_bounds("define-columns-dialog").is_none());
        assert_eq!(names(&defined(&studio, cx)), ["Region", "Item"]);
        keys(cx, "escape");
        resize(cx, (1024., 768.));
        author_filter_and_sort(&studio, cx);

        let file = folder.path().join(format!("orders-{index}.lwflow"));
        keys(cx, "ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(file.clone()));
        settle(cx);
        let saved = std::fs::read(&file).unwrap();
        assert!(cx.simulate_close(), "nothing is left to save");

        // Another Studio, which never saw a definition of these columns.
        let (studio, cx) = mount(app, &flow(json!([]), json!([])), locale, dark);
        resize(cx, bounds);
        keys(cx, "ctrl-o");
        cx.simulate_path_prompt_response(|_| Some(vec![file.clone()]));
        settle(cx);
        assert_eq!(bytes(&studio, cx), saved, "opening changes nothing");
        studio.read_with(cx, |s, _| {
            assert!(s.tabular_metadata.is_none() && s.run_columns().is_empty());
        });
        for (header, runs) in [("Region,Item", true), ("Zone,Item", false)] {
            std::fs::write(&orders, ROWS.replace("Region,Item", header)).unwrap();
            setup(cx);
            click(cx, "run-file-browse-0");
            answer(cx, &orders);
            click(cx, "runtime-v1-submit");
            let ended = terminal(&studio, cx);
            if runs {
                assert_eq!(ended, runtime_v1::Terminal::Succeeded);
                studio.read_with(cx, |s, _| {
                    let outputs = &s.last_report().unwrap().outputs;
                    let [(_, Value::Table(table))] = outputs.as_slice() else {
                        panic!("one table");
                    };
                    let rows: Vec<_> = table
                        .rows()
                        .iter()
                        .map(|row| row.cells().join(","))
                        .collect();
                    assert_eq!(rows, ["East,Cup", "North,Tea", "North,Pen"]);
                });
                assert!(says(cx, "Region") && says(cx, "East"));
                read_last_result_row(cx, "rows-row-2");
                assert!(says(cx, "North") && says(cx, "Pen"));
            } else {
                assert_eq!(
                    ended,
                    runtime_v1::Terminal::Failed(runtime_v1::Failure::MissingColumn)
                );
                // The answer names the column once, in the live status heading.
                assert!(cx.debug_bounds("run-answer").is_some());
                assert!(cx.debug_bounds("run-results-status").is_some());
                assert!(says(
                    cx,
                    locale.label(Msg::Source("Column Region is missing", "Thiếu cột Region"))
                ));
                assert!(
                    !says(cx, "Zone") && !says(cx, "East"),
                    "no content of the file"
                );
            }
            studio.update_in(cx, |s, w, c| {
                (s.in_memory, s.results) = (None, None);
                w.focus(&s.focus, c);
                c.notify();
            });
            settle(cx);
        }
        assert_eq!(bytes(&studio, cx), saved, "a run changes nothing");
        assert_eq!(std::fs::read(&file).unwrap(), saved);
    }
}

fn mount_read(
    app: &mut TestAppContext,
    step: Wire,
    locale: Locale,
    dark: bool,
) -> (Entity<Studio>, &mut VisualTestContext) {
    let variables = json!([table("raw", "local"), table("plain", "input")]);
    mount(app, &flow(variables, json!([step])), locale, dark)
}

#[gpui::test]
fn names_from_a_file_are_staged_and_keep_a_column_of_the_same_name(app: &mut TestAppContext) {
    let folder = folder();
    let orders = folder.path().join("orders.csv");
    std::fs::write(&orders, ROWS).unwrap();
    for (locale, dark, bounds) in SIZES {
        let read = read_step("read", literal(&folder.path().join("asked.csv")), "raw");
        let (studio, cx) = mount_read(app, read, locale, dark);
        resize(cx, bounds);
        let before = bytes(&studio, cx);
        open_columns(&studio, cx, "define-columns-raw");
        for caption in ["Item", "Old"] {
            click(cx, "schema-add");
            cx.simulate_input(caption);
            settle(cx);
        }
        click(cx, "schema-apply");
        let typed = defined(&studio, cx);
        assert_eq!(names(&typed), ["Item", "Old"]);

        // A closed system dialog and Cancel both leave everything as it was.
        click(cx, "define-columns-raw");
        click(cx, "schema-from-file");
        cx.simulate_path_prompt_response(|_| None);
        settle(cx);
        assert!(cx.debug_bounds("schema-from-file-state").is_none());
        click(cx, "schema-from-file");
        answer(cx, &orders);
        assert!(says(
            cx,
            locale.label(Msg::Source(
                "Columns that the file does not have were taken off this list.",
                "Đã bỏ khỏi danh sách các cột mà tệp không có.",
            ))
        ));
        click(cx, "schema-cancel");
        assert_eq!(defined(&studio, cx), typed);

        // An edit made while the system dialog is open wins over its answer.
        click(cx, "define-columns-raw");
        click(cx, "schema-from-file");
        click(cx, "schema-column-1");
        click(cx, "schema-from-file");
        answer(cx, &orders);
        assert!(!cx.did_prompt_for_paths(), "one system dialog at a time");
        assert!(cx.debug_bounds("schema-from-file-state").is_none());
        click(cx, "schema-from-file");
        // The name field is right above the first type.
        let below = cx.debug_bounds("schema-type-0").unwrap();
        cx.simulate_click(
            gpui::point(below.center().x, below.top() - px(16.)),
            Modifiers::default(),
        );
        cx.simulate_input("Mine");
        settle(cx);
        answer(cx, &orders);
        assert!(cx.debug_bounds("schema-from-file-state").is_none());
        assert!(says(cx, "Mine") && !says(cx, "Region"), "typing is kept");
        click(cx, "schema-from-file");
        answer(cx, &orders);
        click(cx, "schema-apply");
        let listed = defined(&studio, cx);
        assert_eq!(names(&listed), ["Region", "Item"], "the order of the file");
        assert_eq!(listed[1].0, typed[0].0, "Item is still the same column");
        assert_ne!(listed[0].0, typed[1].0, "Old did not become Region");

        click(cx, "define-columns-raw");
        click(cx, "schema-undo");
        assert_eq!(names(&defined(&studio, cx)), ["Item", "Old"]);
        assert_eq!(bytes(&studio, cx), before, "columns are no workflow edit");
    }
}

#[gpui::test]
fn a_file_without_usable_names_is_refused_without_its_content(app: &mut TestAppContext) {
    use lensweft_runtime::ReadError;
    let folder = folder();
    let path = folder.path().join("orders.csv");
    for (locale, dark, bounds) in SIZES {
        let (studio, cx) = mount_read(app, read_step("read", literal(&path), "raw"), locale, dark);
        resize(cx, bounds);
        open_columns(&studio, cx, "define-columns-raw");
        click(cx, "schema-add");
        cx.simulate_input("Mine");
        settle(cx);
        for (content, error) in [
            (
                &b"Secret,Secret\n1,2\n"[..],
                Some(ReadError::CsvColumnName { column: 2 }),
            ),
            (
                b"Secret,\xff\n1,2\n",
                Some(ReadError::InvalidEncoding { byte: 7 }),
            ),
            (b"\"Secret\nname\",b\n1,2\n", None),
            (b"\"Secret\tname\",b\n1,2\n", None),
        ] {
            std::fs::write(&path, content).unwrap();
            click(cx, "schema-from-file");
            answer(cx, &path);
            assert!(cx.debug_bounds("schema-from-file-state").is_some());
            if let Some(error) = error {
                assert!(says(cx, &run_results::file_message(error, locale)));
            } else {
                assert!(says(cx, "Tab"), "the reason names control characters");
            }
            assert!(!says(cx, "Secret") && says(cx, "Mine"));
        }
        click(cx, "schema-apply");
        assert_eq!(names(&defined(&studio, cx)), ["Mine"]);
    }
}

#[gpui::test]
fn a_sheet_offers_its_names_and_a_table_without_a_file_offers_none(app: &mut TestAppContext) {
    let folder = folder();
    let path = folder.path().join("orders.xlsx");
    let rows = workbook::rows(&[&["Region", "Mặt hàng"], &["North", "Tea"]]);
    std::fs::write(&path, workbook::xlsx(&[("Data", &rows)], &[])).unwrap();
    for (locale, dark, bounds) in SIZES {
        let read = step(
            "read",
            "excel.read_file",
            json!({"path":literal(&path),"sheet":typed("Text", "Data")}),
            json!({"table":"raw"}),
        );
        let (studio, cx) = mount_read(app, read, locale, dark);
        resize(cx, bounds);
        open_columns(&studio, cx, "define-columns-raw");
        click(cx, "schema-from-file");
        answer(cx, &path);
        assert!(!says(cx, "North"), "names only");
        click(cx, "schema-apply");
        assert_eq!(names(&defined(&studio, cx)), ["Region", "Mặt hàng"]);
        keys(cx, "alt-i");
        click(cx, "define-columns-plain");
        assert!(cx.debug_bounds("schema-from-file").is_none());
    }
}

/// Names that are too long for a step are left out, and the step says so. The
/// session that defined them still knows its columns.
#[gpui::test]
fn a_step_without_room_for_its_names_is_added_and_says_so(app: &mut TestAppContext) {
    for (locale, dark, _) in SIZES {
        for (long, quotes) in [(false, 5), (true, 90)] {
            let count = 2;
            let read = read_step("read", literal(std::path::Path::new("/a.csv")), "raw");
            let variables = json!([table("raw", "local"), table("sorted", "output")]);
            let (studio, cx) = mount(app, &flow(variables, json!([read])), locale, dark);
            open_columns(&studio, cx, "define-columns-raw");
            for index in 0..count {
                click(cx, "schema-add");
                let name = format!("{index}{}", "\"".repeat(quotes));
                cx.simulate_input(&name);
                settle(cx);
            }
            click(cx, "schema-apply");
            keys(cx, "escape");
            keys(cx, "a");
            cx.simulate_input("data.sort");
            settle(cx);
            click(cx, "picker-sort-authorized");
            presses::first_key(&studio, cx, 0, 0);
            for key in 1..count {
                presses::press(cx, "sort-add-key");
                let column = table_form::Open::Rule(key, table_form::Part::Column);
                presses::choose(&studio, cx, column, key);
            }
            assert_eq!(presses::apply(&studio, cx), None);
            studio.read_with(cx, |s, _| {
                assert!(s.no_open_form(), "Sort is added");
                assert_eq!(s.document.editable().unwrap().document().body().len(), 2);
            });
            let told = Msg::Source("without its column names", "không có tên cột");
            assert_eq!(says(cx, locale.label(told)), long, "the status line");
            if cx.debug_bounds("properties-scroll").is_none() {
                keys(cx, "ctrl-alt-b");
            }
            assert_eq!(cx.debug_bounds("saved-table-without-names").is_some(), long);
            click(cx, "saved-table-edit");
            assert!(cx.debug_bounds("table-form").is_some());
            assert!(!says(cx, locale.label(tabular_authoring::saved::MISSING)));
        }
    }
}
