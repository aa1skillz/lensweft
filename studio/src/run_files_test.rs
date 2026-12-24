/// The user authors Read CSV, Filter, Sort and Group, chooses the file once
/// and reads the table. Real file, real mouse and keyboard, synthetic data.
mod run_files_journey {
    use super::*;
    use gpui::Modifiers;
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    use serde_json::{Value as Wire, json};
    use std::path::PathBuf;

    mod workbook {
        include!("../../crates/lensweft-runtime/tests/support/workbook.rs");
    }

    const ROWS: &str = "Region,Item\nNorth,Tea\nSouth,Ink\nNorth,Pen\nEast,Cup\n";

    /// Scoped reads need one plain local file system from the root down, so
    /// these tests cannot pass on the overlay disk of a build container.
    fn folder() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
                w.simulate_next_frame(c);
            });
        }
    }

    fn keys(cx: &mut VisualTestContext, keys: &str) {
        cx.simulate_keystrokes(keys);
        settle(cx);
    }

    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        let at = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"))
            .center();
        let viewport = cx.update(|w, _| w.viewport_size());
        assert!(
            at.x > px(0.) && at.y > px(0.) && at.x < viewport.width && at.y < viewport.height,
            "{selector} at {at:?} is outside {viewport:?}"
        );
        cx.simulate_click(at, Modifiers::default());
        settle(cx);
    }

    fn says(cx: &mut VisualTestContext, text: &str) -> bool {
        cx.update(|w, _| w.debug_a11y_tree_json().unwrap().contains(text))
    }

    /// Move the focus with Tab alone to the first output that opens in the
    /// reader. The report scrolls it into view.
    fn reach_table(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
        let mut reached = false;
        for _ in 0..16 {
            keys(cx, "tab");
            reached = cx.update(|w, c| {
                let controls = &studio.read(c).in_memory.as_ref().unwrap().controls;
                controls
                    .placed()
                    .first()
                    .is_some_and(|place| place.focus.is_focused(w))
            });
            if reached {
                break;
            }
        }
        assert!(reached, "the table is in the Tab order");
    }

    fn mount<'a>(
        app: &'a mut TestAppContext,
        wire: &Wire,
        locale: Locale,
        dark: bool,
    ) -> (Entity<Studio>, &'a mut VisualTestContext) {
        app.update(|c| {
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(wire).unwrap()).unwrap()
        else {
            panic!("editable fixture");
        };
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(1024.), px(768.)));
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.apply_theme(dark, c);
            s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
            w.activate_window();
            w.focus(&s.focus, c);
            c.notify();
        });
        settle(cx);
        (studio, cx)
    }

    fn flow(variables: Wire, body: Wire) -> Wire {
        json!({
            "schema_version":1,"workflow_id":"journey","name":"Synthetic","revision":1,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":variables,"body":body
        })
    }

    fn read_step(id: &str, path: Wire, table: &str) -> Wire {
        json!({
            "id":id,"kind":"action","action":"csv.read","version":1,
            "inputs":{"path":path},"outputs":{"table":table}
        })
    }

    fn literal(path: &std::path::Path) -> Wire {
        json!({"kind":"literal","value":{"type":"FilePath","value":path}})
    }

    fn table(id: &str, scope: &str) -> Wire {
        json!({"id":id,"name":id,"type":"DataTable","scope":scope})
    }

    fn offer(cx: &mut VisualTestContext, action: &str, selector: &'static str) {
        keys(cx, "a");
        cx.simulate_input(action);
        settle(cx);
        click(cx, selector);
    }

    fn type_into(cx: &mut VisualTestContext, field: &'static str, text: &str) {
        let bounds = cx.debug_bounds(field).unwrap();
        cx.simulate_click(
            point(bounds.center().x, bounds.bottom() - px(10.)),
            Modifiers::default(),
        );
        cx.simulate_input(text);
        settle(cx);
    }

    fn author_read(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &str) {
        keys(cx, "a");
        cx.simulate_input("csv.read");
        settle(cx);
        keys(cx, "enter");
        cx.simulate_input(path);
        settle(cx);
        // The missing destination takes the focus; Space picks the first table.
        keys(cx, "enter");
        keys(cx, "space");
        for key in ["tab", "tab", "tab", "enter"] {
            keys(cx, key);
        }
        studio.read_with(cx, |s, _| {
            assert!(s.picker.is_none(), "Read CSV is added");
            assert_eq!(s.document.editable().unwrap().document().body().len(), 1);
        });
    }

    fn author(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &str) {
        author_read(studio, cx, path);
        studio.update_in(cx, |s, w, c| s.open_variables(w, c));
        settle(cx);
        click(cx, "define-columns-raw");
        for caption in ["Region", "Item"] {
            click(cx, "schema-add");
            cx.simulate_input(caption);
            settle(cx);
        }
        click(cx, "schema-apply");
        keys(cx, "escape");
        author_filter_and_sort(cx);

        offer(cx, "data.group", "picker-group-authorized");
        click(cx, "native-grouping-add-key");
        for _ in 0..3 {
            click(cx, "native-grouping-result");
        }
        type_into(cx, "native-grouping-alias", "Orders");
        click(cx, "native-grouping-submit");
        click(cx, "native-grouping-submit");

        let wire: Wire = studio.read_with(cx, |s, _| {
            serde_json::from_slice(&s.document.editable().unwrap().workflow_bytes()).unwrap()
        });
        let steps: Vec<_> = wire["body"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| {
                (
                    step["action"].as_str().unwrap(),
                    step["inputs"]["table"]["id"].as_str(),
                    step["outputs"]["table"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            steps,
            [
                ("csv.read", None, "raw"),
                ("data.filter", Some("raw"), "kept"),
                ("data.sort", Some("kept"), "sorted"),
                ("data.group", Some("sorted"), "grouped"),
            ],
            "each new step reads the table of the step before it"
        );
    }

    /// Rows whose Region is not South, by Region. Needs `Region` as the first
    /// defined column of `raw`.
    fn author_filter_and_sort(cx: &mut VisualTestContext) {
        offer(cx, "data.filter", "picker-filter-authorized");
        click(cx, "native-predicate-operator");
        type_into(cx, "native-predicate-text", "South");
        for control in [
            "native-predicate-add-rule",
            "native-predicate-destination",
            "native-predicate-submit",
            "native-predicate-submit",
        ] {
            click(cx, control);
        }

        offer(cx, "data.sort", "picker-sort-authorized");
        for control in [
            "sort-picker-add-key",
            "sort-picker-destination",
            "sort-picker-destination",
            "sort-picker-submit",
            "sort-picker-submit",
        ] {
            click(cx, control);
        }
    }

    fn setup(cx: &mut VisualTestContext) {
        keys(cx, "ctrl-f5");
        assert!(cx.debug_bounds("run-file-0").is_some(), "setup lists the file");
    }

    #[gpui::test]
    fn read_filter_sort_group_runs_on_a_file_chosen_once(app: &mut TestAppContext) {
        let folder = folder();
        let path = folder.path().join("đơn hàng.csv");
        std::fs::write(&path, ROWS).unwrap();
        for (locale, dark, bounds, mouse) in [
            (Locale::En, false, (1440., 900.), true),
            (Locale::Vi, true, (1024., 768.), false),
            (Locale::En, true, (640., 430.), false),
            (Locale::Vi, false, (640., 430.), true),
        ] {
            let tables = json!([
                table("raw", "local"),
                table("kept", "local"),
                table("sorted", "local"),
                table("grouped", "output"),
            ]);
            let (studio, cx) = mount(app, &flow(tables, json!([])), locale, dark);
            // The workflow asks for a file that does not exist here.
            author(&studio, cx, "/lensweft-missing/orders.csv");
            let before =
                studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
            cx.simulate_resize(size(px(bounds.0), px(bounds.1)));
            settle(cx);

            setup(cx);
            let focused = |cx: &mut VisualTestContext, launch: bool| {
                cx.update(|w, c| {
                    let panel = studio.read(c).in_memory.as_ref().unwrap();
                    if launch {
                        panel.launch.is_focused(w)
                    } else {
                        panel.files.first_focus().unwrap().is_focused(w)
                    }
                })
            };
            assert!(focused(cx, false), "the keyboard starts at the file");
            // Run without a file starts nothing and stays at the file.
            click(cx, "runtime-v1-submit");
            assert!(focused(cx, false));
            studio.read_with(cx, |s, _| {
                assert!(s.in_memory.as_ref().unwrap().active.is_none());
            });
            // The path in the workflow is no permission and opens nothing here.
            keys(cx, "enter");
            assert!(says(
                cx,
                &run_results::file_message(lensweft_runtime::ReadError::UnverifiedPath, locale)
            ));

            if mouse {
                click(cx, "run-file-browse-0");
            } else {
                keys(cx, "tab");
                keys(cx, "enter");
            }
            cx.simulate_path_prompt_response(|options| {
                assert!(options.files && !options.directories && !options.multiple);
                Some(vec![path.clone()])
            });
            settle(cx);
            assert!(says(cx, "đơn hàng.csv"));
            if mouse {
                click(cx, "runtime-v1-submit");
            } else {
                assert!(focused(cx, true), "the keyboard moves on to Run");
                keys(cx, "enter");
            }
            wait_for(cx, "run-results-reading");
            settle(cx);
            studio.read_with(cx, |s, _| {
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                let report = active.report.as_ref().unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                assert_eq!(
                    s.document.editable().unwrap().workflow_bytes(),
                    before,
                    "a run changes no draft"
                );
                assert!(!active.direct, "Run again asks for the file again");
            });

            // The table opens from its output row, by Tab or by mouse.
            reach_table(&studio, cx);
            if mouse {
                click(cx, "run-results-read-0");
            } else {
                keys(cx, "enter");
            }
            for selector in [
                "run-reader-page",
                "run-table-column-0",
                "run-table-column-1",
                "run-table-row-1",
                "run-table-row-2",
            ] {
                assert!(cx.debug_bounds(selector).is_some(), "missing {selector}");
            }
            assert!(cx.debug_bounds("run-table-row-3").is_none());
            for text in ["Region", "Orders", "East", "North"] {
                assert!(says(cx, text), "missing {text}");
            }
            assert!(!says(cx, "South"), "Filter dropped the row");
            keys(cx, "escape");

            // Nothing is remembered for the next run.
            click(cx, "run-dock-again");
            assert!(cx.debug_bounds("run-file-0").is_some());
            studio.read_with(cx, |s, _| {
                assert!(s.in_memory.as_ref().unwrap().active.is_none());
            });
        }
    }

    #[gpui::test]
    fn one_choice_fills_a_path_input_for_every_step_that_reads_it(app: &mut TestAppContext) {
        let folder = folder();
        let path = folder.path().join("orders.csv");
        std::fs::write(&path, ROWS).unwrap();
        let input = json!({"kind":"variable","id":"source"});
        let variables = json!([
            {"id":"source","name":"Orders file","type":"FilePath","scope":"input"},
            table("first", "output"),
            table("second", "output"),
        ]);
        let body = json!([
            read_step("one", input.clone(), "first"),
            read_step("two", input, "second"),
        ]);
        let (studio, cx) = mount(app, &flow(variables, body), Locale::En, false);
        setup(cx);
        assert!(cx.debug_bounds("run-file-1").is_none(), "one row per path");
        assert!(cx.debug_bounds("run-file-confirm-0").is_none());
        click(cx, "run-file-browse-0");
        cx.simulate_path_prompt_response(|_| None);
        settle(cx);
        click(cx, "runtime-v1-submit");
        studio.read_with(cx, |s, _| {
            assert!(s.in_memory.as_ref().unwrap().active.is_none());
        });
        click(cx, "run-file-browse-0");
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        settle(cx);
        click(cx, "runtime-v1-submit");
        wait_for(cx, "run-results-reading");
        studio.read_with(cx, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let report = active.report.as_ref().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            for (_, value) in &report.outputs {
                let Value::Table(table) = value else {
                    panic!("a table output");
                };
                assert_eq!(table.rows().len(), 4);
            }
        });
    }

    #[gpui::test]
    fn a_file_that_changed_after_the_choice_is_named_and_not_read(app: &mut TestAppContext) {
        let folder = folder();
        let path = folder.path().join("orders.csv");
        for locale in [Locale::En, Locale::Vi] {
            std::fs::write(&path, ROWS).unwrap();
            let body = json!([read_step("one", literal(&path), "first")]);
            let variables = json!([table("first", "output")]);
            let (studio, cx) = mount(app, &flow(variables, body), locale, false);
            setup(cx);
            click(cx, "run-file-confirm-0");
            assert!(says(cx, locale.label(Msg::Source("Ready:", "Sẵn sàng:"))));
            std::fs::write(&path, "Region,Item\nWest,Secret\n").unwrap();
            click(cx, "runtime-v1-submit");
            wait_for(cx, "run-results-reading");
            settle(cx);
            studio.read_with(cx, |s, _| {
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                let report = active.report.as_ref().unwrap();
                assert_eq!(
                    report.terminal,
                    runtime_v1::Terminal::Failed(runtime_v1::Failure::File(
                        lensweft_runtime::ReadError::Changed
                    ))
                );
                assert!(report.outputs.is_empty());
            });
            assert!(says(
                cx,
                &run_results::file_message(lensweft_runtime::ReadError::Changed, locale)
            ));
            assert!(says(cx, "orders.csv") && !says(cx, "Secret"));
        }
    }

    #[gpui::test]
    fn an_answer_for_a_closed_setup_is_dropped(app: &mut TestAppContext) {
        let path = PathBuf::from("/lensweft-missing/orders.csv");
        let body = json!([read_step("one", literal(&path), "first")]);
        let variables = json!([table("first", "output")]);
        let (studio, cx) = mount(app, &flow(variables, body), Locale::En, false);
        setup(cx);
        click(cx, "run-file-browse-0");
        keys(cx, "escape");
        setup(cx);
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        settle(cx);
        assert!(says(cx, "Not chosen yet"));
        studio.read_with(cx, |s, _| {
            assert!(s.in_memory.as_ref().unwrap().active.is_none());
        });
    }

    const SIZES: [(Locale, bool, (f32, f32)); 3] = [
        (Locale::En, false, (1440., 900.)),
        (Locale::Vi, true, (1024., 768.)),
        (Locale::En, true, (640., 430.)),
    ];

    fn step(id: &str, action: &str, inputs: Wire, outputs: Wire) -> Wire {
        json!({"id":id,"kind":"action","action":action,"version":1,
            "inputs":inputs,"outputs":outputs})
    }

    fn typed(ty: &str, value: &str) -> Wire {
        json!({"kind":"literal","value":{"type":ty,"value":value}})
    }

    fn variable(id: &str, ty: &str, scope: &str) -> Wire {
        json!({"id":id,"name":id,"type":ty,"scope":scope})
    }

    fn resize(cx: &mut VisualTestContext, bounds: (f32, f32)) {
        cx.simulate_resize(size(px(bounds.0), px(bounds.1)));
        settle(cx);
    }

    fn terminal(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> runtime_v1::Terminal {
        wait_for(cx, "run-results-reading");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            active.report.as_ref().unwrap().terminal
        })
    }

    #[gpui::test]
    fn each_file_of_a_chosen_folder_is_read_and_a_failure_names_its_item(
        app: &mut TestAppContext,
    ) {
        let folder = folder();
        std::fs::write(folder.path().join("a.txt"), "first").unwrap();
        let second = folder.path().join("b.txt");
        for (locale, dark, bounds) in SIZES {
            for bad in [false, true] {
                std::fs::write(&second, if bad { &b"Secret \xff"[..] } else { b"next" }).unwrap();
                let variables = json!([
                    variable("files", "List", "local"),
                    variable("one", "Text", "local"),
                    variable("note", "Text", "local"),
                    variable("count", "Integer", "output"),
                ]);
                let read = step(
                    "read",
                    "file.read_text",
                    json!({"path":{"kind":"variable","id":"one"},
                        "encoding":typed("Text", "utf-8")}),
                    json!({"text":"note"}),
                );
                let body = json!([
                    step("list", "file.list",
                        json!({"folder":typed("FolderPath", folder.path().to_str().unwrap())}),
                        json!({"files":"files"})),
                    step("size", "list.length",
                        json!({"parts":{"kind":"variable","id":"files"}}),
                        json!({"length":"count"})),
                    {"id":"every","kind":"for_each","items":"files","item":"one","body":[read]},
                ]);
                let (studio, cx) = mount(app, &flow(variables, body), locale, dark);
                resize(cx, bounds);
                setup(cx);
                assert!(cx.debug_bounds("run-file-1").is_some(), "list and read ask apart");
                assert!(cx.debug_bounds("run-file-confirm-1").is_none());
                assert!(says(
                    cx,
                    locale.label(Msg::Source(
                        "Folder (with its subfolders) for the paths in one",
                        "Thư mục (gồm cả thư mục con) chứa các đường dẫn trong one",
                    ))
                ));
                // The keyboard confirms the written folder, then moves on.
                keys(cx, "enter");
                keys(cx, "enter");
                cx.simulate_path_prompt_response(|options| {
                    assert!(options.directories && !options.files && !options.multiple);
                    Some(vec![folder.path().to_owned()])
                });
                settle(cx);
                keys(cx, "enter");
                let ended = terminal(&studio, cx);
                if bad {
                    assert_eq!(
                        ended,
                        runtime_v1::Terminal::Failed(runtime_v1::Failure::File(
                            lensweft_runtime::ReadError::InvalidUtf8
                        ))
                    );
                    assert!(says(
                        cx,
                        locale.label(Msg::Source("item 2 of 2", "phần tử 2/2"))
                    ));
                    assert!(says(cx, "b.txt") && !says(cx, "Secret"));
                } else {
                    assert_eq!(ended, runtime_v1::Terminal::Succeeded);
                }
            }
        }
    }

    #[gpui::test]
    fn a_check_for_a_missing_file_is_allowed_by_name_and_facts_are_shown(
        app: &mut TestAppContext,
    ) {
        let folder = folder();
        let path = folder.path().join("orders.csv");
        std::fs::write(&path, ROWS).unwrap();
        for (locale, dark, bounds) in SIZES {
            let variables = json!([
                variable("source", "FilePath", "input"),
                variable("found", "Boolean", "output"),
                variable("facts", "Record", "output"),
            ]);
            let body = json!([
                step("check", "file.exists",
                    json!({"path":literal(&folder.path().join("none.csv"))}),
                    json!({"exists":"found"})),
                step("info", "file.info",
                    json!({"path":{"kind":"variable","id":"source"}}),
                    json!({"info":"facts"})),
            ]);
            let (studio, cx) = mount(app, &flow(variables, body), locale, dark);
            resize(cx, bounds);
            setup(cx);
            assert!(says(
                cx,
                locale.label(Msg::Source("Allow this check", "Cho phép kiểm tra"))
            ));
            assert!(cx.debug_bounds("run-file-browse-0").is_none(), "nothing to choose");
            click(cx, "run-file-confirm-0");
            click(cx, "run-file-browse-1");
            cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
            settle(cx);
            click(cx, "runtime-v1-submit");
            assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
            studio.read_with(cx, |s, _| {
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                let outputs = &active.report.as_ref().unwrap().outputs;
                assert!(matches!(outputs[0].1, Value::Boolean(false)));
                assert!(matches!(&outputs[1].1, Value::Record(facts) if facts.len() == 4));
            });
            assert!(says(cx, "size_bytes"));
        }
    }

    #[gpui::test]
    fn an_excel_sheet_is_read_from_a_chosen_file_or_refused_in_plain_words(
        app: &mut TestAppContext,
    ) {
        let folder = folder();
        let path = folder.path().join("đơn hàng.xlsx");
        let rows = workbook::rows(&[&["Region", "Item"], &["North", "Tea"], &["Huế", "Mực"]]);
        std::fs::write(&path, workbook::xlsx(&[("Data", &rows)], &[])).unwrap();
        for (locale, dark, bounds) in SIZES {
            for sheet in ["Data", "data"] {
                let body = json!([step(
                    "read",
                    "excel.read_file",
                    json!({"path":literal(&path),"sheet":typed("Text", sheet)}),
                    json!({"table":"orders"}),
                )]);
                let variables = json!([table("orders", "output")]);
                let (studio, cx) = mount(app, &flow(variables, body), locale, dark);
                resize(cx, bounds);
                setup(cx);
                keys(cx, "enter");
                assert!(says(cx, locale.label(Msg::Source("Ready:", "Sẵn sàng:"))));
                keys(cx, "enter");
                let ended = terminal(&studio, cx);
                if sheet == "Data" {
                    assert_eq!(ended, runtime_v1::Terminal::Succeeded);
                    click(cx, "run-results-read-0");
                    assert!(cx.debug_bounds("run-table-row-2").is_some());
                    assert!(says(cx, "Region") && says(cx, "Mực"));
                } else {
                    let error = lensweft_runtime::ReadError::MissingSheet;
                    assert_eq!(
                        ended,
                        runtime_v1::Terminal::Failed(runtime_v1::Failure::File(error))
                    );
                    assert!(says(cx, &run_results::file_message(error, locale)));
                    assert!(!says(cx, "North"));
                }
            }
        }
    }

    include!("saved_columns_test.rs");
    include!("edit_saved_tables_test.rs");
    include!("review8_edit_saved_test.rs");
    include!("file_sizes_test.rs");
}
