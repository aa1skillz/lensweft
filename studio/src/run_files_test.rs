/// The user authors Read CSV, Filter, Sort and Group, chooses the file once
/// and reads the table. Real file, real mouse and keyboard, synthetic data.
mod run_files_journey {
    use super::*;
    use crate::studio::table_form::{self, presses};
    use gpui::Modifiers;
    use lensweft_editor::workflow::{OpenedWorkflow, column_identity::saved::decode_for_run, decode};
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
        if selector == "runtime-v1-submit" || selector.starts_with("run-file-") {
            questions::read_first(cx);
        }
        // The chosen step shows its form already; this goes into it.
        if ["saved-table-edit", "saved-read-edit"].contains(&selector) {
            let studio = cx.update(|w, _| w.root::<Studio>().flatten());
            let studio = studio.expect("Studio window");
            studio.update_in(cx, |s, w, c| s.edit_step(w, c));
            settle(cx);
            return;
        }
        // There is nothing to apply while the form says what the step says.
        if selector == "table-form-apply" && cx.debug_bounds(selector).is_none() {
            let studio = cx.update(|w, _| w.root::<Studio>().flatten());
            let studio = studio.expect("Studio window");
            studio.read_with(cx, |s, c| assert!(s.shows_step_form() && !s.form_waits(c)));
            return;
        }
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
        cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(text))
    }

    fn read_last_result_row(cx: &mut VisualTestContext, selector: &'static str) {
        let rows = cx.debug_bounds("result-rows").expect("table viewer");
        let visible = |cx: &mut VisualTestContext| {
            cx.debug_bounds(selector)
                .is_some_and(|row| rows.contains(&row.center()))
        };
        if !visible(cx) {
            cx.simulate_event(gpui::ScrollEvent {
                position: point(rows.center().x, rows.bottom() - px(4.)),
                delta: gpui::ScrollDelta::Lines(point(0., -3.)),
                ..Default::default()
            });
            settle(cx);
        }
        assert!(visible(cx), "{selector} is reachable inside {rows:?}");
    }

    fn mount<'a>(
        app: &'a mut TestAppContext,
        wire: &Wire,
        locale: Locale,
        dark: bool,
    ) -> (Entity<Studio>, &'a mut VisualTestContext) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let flow = match decode_for_run(&serde_json::to_vec(wire).unwrap()).unwrap() {
            OpenedWorkflow::Editable(flow) => flow,
            OpenedWorkflow::ReadOnly(flow) => panic!("editable fixture: {:?}", flow.reason()),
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

    /// Another file for the chosen Read CSV step, with the form that made it.
    /// `row` is a value that its rows show.
    fn give_read_file(cx: &mut VisualTestContext, file: &std::path::Path, row: &str) {
        click(cx, "saved-read-edit");
        click(cx, "read-browse");
        assert!(cx.did_prompt_for_paths(), "Browse opens the native file chooser");
        let file = file.to_owned();
        cx.simulate_path_prompt_response(move |options| {
            assert!(options.files && !options.directories && !options.multiple);
            Some(vec![file])
        });
        cx.executor().allow_parking();
        // The form of the chosen step can show the same rows from the last run.
        let opened = |cx: &mut VisualTestContext| {
            cx.update(|w, c| !w.root::<Studio>().flatten().unwrap().read(c).file_busy)
        };
        for _ in 0..200 {
            if opened(cx) && says(cx, row) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
            cx.executor().advance_clock(std::time::Duration::from_millis(300));
            settle(cx);
        }
        assert!(says(cx, row), "the rows of the file are shown");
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
        // Into the first table that is free.
        presses::choose(studio, cx, table_form::Open::Result(0), 0);
        assert_eq!(presses::apply(studio, cx), None);
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form(), "Read CSV is added");
            assert_eq!(s.document.editable().unwrap().document().body().len(), 1);
        });
    }

    fn declare_order_columns(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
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
    }

    fn author(studio: &Entity<Studio>, cx: &mut VisualTestContext, path: &str) {
        author_read(studio, cx, path);
        declare_order_columns(studio, cx);
        author_filter_and_sort(studio, cx);

        offer(cx, "data.group", "picker-group-authorized");
        // The third table that is free.
        presses::first_key(studio, cx, 0, 2);
        presses::name_work(studio, cx, 0, "Orders");
        assert_eq!(presses::apply(studio, cx), None);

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
    fn author_filter_and_sort(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
        offer(cx, "data.filter", "picker-filter-authorized");
        // Region is not South, into the first table that is free.
        presses::first_rule(studio, cx, (0, 1), "South");
        presses::choose(studio, cx, table_form::Open::Result(0), 0);
        assert_eq!(presses::apply(studio, cx), None);
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));

        offer(cx, "data.sort", "picker-sort-authorized");
        // The second table that is free.
        presses::first_key(studio, cx, 0, 1);
        assert_eq!(presses::apply(studio, cx), None);
    }

    fn setup(cx: &mut VisualTestContext) {
        keys(cx, "ctrl-f5");
        assert!(cx.debug_bounds("run-file-0").is_some(), "setup lists the file");
        questions::read_first(cx);
    }

    fn wait_for_ready_files(studio: &Entity<Studio>, cx: &mut VisualTestContext, count: usize) {
        for _ in 0..200 {
            if studio.read_with(cx, |s, _| {
                s.in_memory
                    .as_ref()
                    .is_some_and(|panel| panel.files.names().len() == count)
            }) {
                return;
            }
            comparison_pause(cx);
        }
        let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        let open = studio.read_with(cx, |s, _| s.in_memory.is_some());
        panic!("expected {count} ready files, setup {open}, got {tree}");
    }

    fn run_is_focused(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> bool {
        cx.update(|w, c| {
            studio
                .read(c)
                .in_memory
                .as_ref()
                .unwrap()
                .launch
                .is_focused(w)
        })
    }

    /// A slow disk: Run is pressed while the file is still being opened. The
    /// press waits for that file and for nothing else.
    #[gpui::test]
    fn run_pressed_while_a_file_opens_waits_for_it(app: &mut TestAppContext) {
        let folder = folder();
        let path = folder.path().join("orders.csv");
        std::fs::write(&path, ROWS).unwrap();
        let read = json!({"id":"read","kind":"action","action":"csv.read","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":path}}},
            "outputs":{"table":"raw"}});
        let flow = flow(json!([table("raw", "local")]), json!([read]));
        let (studio, cx) = mount(app, &flow, Locale::En, false);
        setup(cx);
        let press = |cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_secs(1));
            studio.update_in(cx, |s, w, c| {
                let file = s.in_memory.as_ref().unwrap().files.first_focus().unwrap();
                s.open_run_file(&file, w, c);
                assert!(s.in_memory.as_ref().unwrap().opens_files());
                s.start_in_memory(w, c);
                let panel = s.in_memory.as_ref().unwrap();
                assert!(panel.starts && !panel.is_running());
            });
            // Drawn before the disk has answered.
            cx.update(|w, c| w.draw(c).clear(c));
            assert!(says(cx, "The run starts when the files are open."));
        };
        // The file is gone: the press is used up, and the setup says why.
        let away = folder.path().join("away.csv");
        std::fs::rename(&path, &away).unwrap();
        press(cx);
        settle(cx);
        let runs = |s: &Studio, _: &App| s.in_memory_generation;
        studio.read_with(cx, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            assert!(!panel.starts && !panel.is_running());
            assert_eq!(s.in_memory_generation, 0);
        });
        assert!(says(
            cx,
            &run_results::file_message(lensweft_runtime::ReadError::UnverifiedPath, Locale::En)
        ));
        std::fs::rename(&away, &path).unwrap();
        // Closed while it waits, it never runs.
        press(cx);
        studio.update_in(cx, |s, w, c| s.leave_run(w, c));
        settle(cx);
        assert_eq!(studio.read_with(cx, runs), 0);
        // Open now, it runs with this one press.
        setup(cx);
        press(cx);
        settle(cx);
        assert_eq!(studio.read_with(cx, runs), 1);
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
            wait_for(cx, "run-results-status");
            settle(cx);
            studio.read_with(cx, |s, _| {
                let report = s.last_report().unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                let steps = s.document.editable().unwrap().root().nodes;
                let (_, rows) = s.canvas_evidence(&steps[0]).unwrap().row.unwrap();
                assert_eq!(rows, "4");
                assert_eq!(s.filter_counts(&steps[1]), Some((3, 1)));
                assert_eq!(
                    s.document.editable().unwrap().workflow_bytes(),
                    before,
                    "a run changes no draft"
                );
            });

            // The table opens at the first row even in the narrow right dock.
            let rows = cx.debug_bounds("result-rows").expect("table viewer");
            for text in ["Region", "Orders", "East"] {
                assert!(says(cx, text), "missing {text} in {rows:?} at {bounds:?}");
            }
            read_last_result_row(cx, "rows-row-1");
            assert!(says(cx, "North"), "last group at {bounds:?}");
            assert!(cx.debug_bounds("rows-row-2").is_none(), "Filter dropped a row");
            studio.read_with(cx, |s, c| {
                assert_eq!(s.open_rows_text(c), ["East,1", "North,2"]);
            });

            // Nothing is remembered for the next run. It asks for the file again.
            cx.executor().advance_clock(Duration::from_secs(1));
            click(cx, "runtime-v1-run");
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
        wait_for(cx, "run-results-status");
        studio.read_with(cx, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            for (_, value) in &report.outputs {
                let Value::Table(table) = value else {
                    panic!("a table output");
                };
                assert_eq!(table.rows().len(), 4);
            }
        });
    }

    /// A loop over the rows of a table names its variables, runs, and is saved
    /// again as it was.
    #[gpui::test]
    fn a_loop_over_rows_opens_runs_and_names_its_variables(app: &mut TestAppContext) {
        let folder = folder();
        let path = folder.path().join("orders.csv");
        std::fs::write(&path, ROWS).unwrap();
        let log = |id: &str, from: &str| {
            step(id, "system.log", json!({"message":{"kind":"variable","id":from}}), json!({}))
        };
        let cell = json!({"column":{"table_id":"orders","provider_id":"p","schema_id":"s",
            "schema_revision":"r","column_id":"column_p_0000000000000001:Item"},"item":"what"});
        let wire = flow(
            json!([
                table("orders", "local"),
                variable("row", "Text", "local"),
                variable("what", "Text", "local"),
            ]),
            json!([
                read_step("read", literal(&path), "orders"),
                {"id":"every","kind":"for_each","version":2,"items":"orders","item":"row",
                    "cells":[cell],"body":[log("number", "row"), log("name", "what")]},
            ]),
        );
        // Like a user, from a file: only that way knows the columns of a table.
        let file = folder.path().join("rows.lwflow");
        std::fs::write(&file, serde_json::to_vec(&wire).unwrap()).unwrap();
        let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
        studio.update_in(cx, |s, w, c| s.load_file(file, w, c));
        settle(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let node = &draft.document().body()[1];
            let Node::ForEach { items, .. } = node else {
                panic!("a loop");
            };
            let caption = crate::studio::loop_form::caption(draft, items, node.loop_locals(), Locale::En);
            assert_eq!(caption, "row, what in orders");
        });
        let copy = folder.path().join("copy.lwflow");
        studio.update(cx, |s, _| s.document.editable_mut().unwrap().save_as(&copy).unwrap());
        let saved: Wire = serde_json::from_slice(&std::fs::read(&copy).unwrap()).unwrap();
        for key in ["version", "items", "item", "cells"] {
            assert_eq!(saved["body"][1][key], wire["body"][1][key]);
        }
        // The form for rows shows its table, and not the one for lists.
        studio.update(cx, |s, cx| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("every").unwrap());
            cx.notify();
        });
        settle(cx);
        assert!(cx.debug_bounds("table-form").is_some());
        assert!(cx.debug_bounds("loop-lists").is_none());
        setup(cx);
        click(cx, "run-file-confirm-0");
        click(cx, "runtime-v1-submit");
        wait_for(cx, "run-results-status");
        studio.read_with(cx, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            let entries = report.log.entries.iter();
            let said: Vec<_> = entries.map(|entry| entry.text.as_str()).collect();
            assert_eq!(said, ["1", "Tea", "2", "Ink", "3", "Pen", "4", "Cup"]);
        });
    }

    /// Every way a run ends leaves one line, with names and counts only.
    #[gpui::test]
    fn the_list_of_runs_has_how_each_one_ended(app: &mut TestAppContext) {
        use crate::run_log::{End, Error, Keeper, RunLog};
        let folder = folder();
        let kept = tempfile::tempdir().unwrap();
        let path = folder.path().join("orders.csv");
        std::fs::write(&path, ROWS).unwrap();
        let rows = ROWS.lines().count() as u64 - 1;
        std::fs::write(folder.path().join("other.csv"), ROWS).unwrap();
        // The loop reads a table in its first round only.
        let compare = |id: &str, right: &str| {
            step(id, "text.compare",
                json!({"left":typed("Text", "a"),"right":typed("Text", right),
                    "operator":typed("Text", "eq")}),
                json!({"result":"done"}))
        };
        let body = json!([
            read_step("one", literal(&path), "first"),
            compare("before", "b"),
            step("list", "file.list",
                json!({"folder":typed("FolderPath", folder.path().to_str().unwrap())}),
                json!({"files":"files"})),
            {"id":"every","kind":"for_each","items":"files","item":"file","body":[
                {"id":"if","kind":"if","version":2,
                    "condition":{"kind":"variable","id":"done"},"then":[],"else":[
                        read_step("each", json!({"kind":"variable","id":"file"}), "second"),
                        compare("after", "a")]}]},
        ]);
        let variables = json!([
            table("first", "output"),
            table("second", "local"),
            variable("files", "List", "local"),
            variable("file", "Text", "local"),
            variable("done", "Boolean", "local"),
        ]);
        let once = flow(json!([table("first", "output")]), json!([body[0]]));
        let looped = flow(variables, body);
        let newest = |cx: &mut VisualTestContext, studio: &Entity<Studio>| {
            studio.read_with(cx, |s, _| {
                let log = s.run_log.as_ref().unwrap();
                assert!(log.flush(Duration::from_secs(60)));
                log.snapshot().runs
            })
        };

        let (studio, cx) = mount(app, &once, Locale::En, false);
        studio.update(cx, |s, _| {
            s.run_log = Some(Keeper::open(kept.path().into()).into());
        });
        setup(cx);
        click(cx, "run-file-confirm-0");
        assert!(newest(cx, &studio).is_empty(), "a setup is no run");
        click(cx, "runtime-v1-submit");
        wait_for(cx, "run-results-status");
        let runs = newest(cx, &studio);
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert_eq!((run.end, &run.step, run.error), (End::Finished, &None, None));
        assert_eq!((run.rows_read, run.rows_made), (Some(rows), Some(rows)));
        assert_eq!((&run.files.names[..], run.files.more), (&["orders.csv".into()][..], 0));

        // The file is another one than the user chose.
        cx.executor().advance_clock(Duration::from_secs(1));
        click(cx, "runtime-v1-run");
        click(cx, "run-file-confirm-0");
        std::fs::write(&path, "Region,Item\nWest,Secret\n").unwrap();
        click(cx, "runtime-v1-submit");
        wait_for(cx, "run-results-status");
        let runs = newest(cx, &studio);
        assert_eq!(runs.len(), 2);
        assert_eq!((runs[0].end, runs[0].error), (End::Failed, Some(Error::File)));
        assert_eq!(runs[0].step.as_ref().map(|step| step.number), Some(1));
        assert_eq!((runs[0].rows_read, runs[0].rows_made), (None, None));

        // Closed before its report came.
        let start = |cx: &mut VisualTestContext| {
            cx.executor().advance_clock(Duration::from_secs(1));
            click(cx, "runtime-v1-run");
            click(cx, "run-file-confirm-0");
            studio.read_with(cx, |s, _| {
                s.in_memory.as_ref().unwrap().hold_terminal_delivery.set(true);
            });
            click(cx, "runtime-v1-submit");
        };
        start(cx);
        assert_eq!(newest(cx, &studio).len(), 2, "still running");
        studio.update_in(cx, |s, w, c| s.close_in_memory(w, c));
        settle(cx);
        let runs = newest(cx, &studio);
        assert_eq!((runs.len(), runs[0].end, runs[0].error), (3, End::Stopped, None));

        // One table for each file: the report knows the last one only.
        let OpenedWorkflow::Editable(next) = decode(&serde_json::to_vec(&looped).unwrap()).unwrap()
        else {
            panic!("editable fixture");
        };
        studio.update_in(cx, |s, w, c| {
            s.replace_document(Document::Editable(Box::new(Draft::new(next))), "", w, c);
        });
        settle(cx);
        setup(cx);
        for row in ["run-file-confirm-0", "run-file-confirm-1"] {
            if cx.debug_bounds(row).is_some() {
                click(cx, row);
            }
        }
        click(cx, "run-file-browse-2");
        cx.simulate_path_prompt_response(|_| Some(vec![folder.path().to_owned()]));
        settle(cx);
        click(cx, "runtime-v1-submit");
        wait_for(cx, "run-results-status");
        let runs = newest(cx, &studio);
        assert_eq!((runs.len(), runs[0].end), (4, End::Finished));
        assert_eq!((runs[0].rows_read, runs[0].rows_made), (None, None));
        assert_eq!(runs[0].files.names, ["orders.csv"]);
        assert!(runs[0].files.folder && !runs[1].files.folder);

        // The window goes while a run is still on. Its line is on disk before
        // the application can end.
        cx.executor().advance_clock(Duration::from_secs(1));
        click(cx, "runtime-v1-run");
        for row in ["run-file-confirm-0", "run-file-confirm-1"] {
            if cx.debug_bounds(row).is_some() {
                click(cx, row);
            }
        }
        click(cx, "run-file-browse-2");
        cx.simulate_path_prompt_response(|_| Some(vec![folder.path().to_owned()]));
        settle(cx);
        studio.read_with(cx, |s, _| {
            s.in_memory.as_ref().unwrap().hold_terminal_delivery.set(true);
        });
        click(cx, "runtime-v1-submit");
        drop(studio);
        cx.update(|w, _| w.remove_window());
        cx.run_until_parked();
        let text = std::fs::read_to_string(kept.path().join("run-log.json")).unwrap();
        let file: Wire = serde_json::from_str(&text).unwrap();
        assert_eq!(file["runs"].as_array().unwrap().len(), 5);
        assert_eq!(file["runs"][0]["end"], "stopped");
        let folder = folder.path().file_name().unwrap().to_str().unwrap();
        for private in [folder, "Secret", "Region", "North", "/"] {
            assert!(!text.contains(private), "{private}: {text}");
        }
        let log = RunLog::open(kept.path().into());
        assert!(log.flush(Duration::from_secs(60)));
        assert_eq!(log.snapshot().runs.len(), 5);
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
            wait_for(cx, "run-results-status");
            settle(cx);
            studio.read_with(cx, |s, _| {
                let report = s.last_report().unwrap();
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
        wait_for(cx, "run-results-status");
        settle(cx);
        studio.read_with(cx, |s, _| {
            s.last_report().unwrap().terminal
        })
    }

    /// Choosing the file of Read CSV once is enough: later steps offer its
    /// columns, also after other edits, Undo, and for each of two files.
    #[gpui::test]
    fn a_chosen_csv_file_gives_its_columns_to_later_steps(app: &mut TestAppContext) {
        let directory = folder();
        let orders = directory.path().join("orders.csv");
        let payments = directory.path().join("payments.csv");
        std::fs::write(&orders, "Order,Khách hàng,Amount\nDH-001,An,5\n").unwrap();
        std::fs::write(&payments, "Date;For order\n2026-12-01;DH-001\n").unwrap();
        let wire = flow(
            json!([table("orders", "local"), table("payments", "local")]),
            json!([
                read_step("read", literal(std::path::Path::new("/before.csv")), "orders"),
                read_step("second", literal(std::path::Path::new("/before.csv")), "payments"),
            ]),
        );
        let (studio, cx) = mount(app, &wire, Locale::En, false);
        keys(cx, "alt-o home enter alt-3");
        if cx.debug_bounds("properties-scroll").is_none() {
            keys(cx, "ctrl-k");
            cx.simulate_input("view.inspector");
            keys(cx, "enter");
        }
        let offered = |cx: &mut VisualTestContext, name: &str| {
            let table = Id::new(name).unwrap();
            for _ in 0..200 {
                let waits = studio.read_with(cx, |s, _| s.reads_file_columns());
                if !waits {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                settle(cx);
            }
            studio.update_in(cx, |s, w, c| {
                s.open_variables(w, c);
                let seed = s.begin_define_columns(&table).unwrap();
                s.close_variables(w, c);
                let columns = seed.columns.into_iter();
                columns.map(|column| column.1.caption).collect::<Vec<_>>()
            })
        };
        let choose = |cx: &mut VisualTestContext, step: &str, file: &PathBuf, row: &str| {
            studio.update(cx, |s, c| {
                s.document.editable_mut().unwrap().selected = Some(Id::new(step).unwrap());
                c.notify();
            });
            settle(cx);
            give_read_file(cx, file, row);
            click(cx, "table-form-apply");
        };
        choose(cx, "read", &orders, "Khách hàng");
        let first = ["Order", "Khách hàng", "Amount"];
        assert_eq!(offered(cx, "orders"), first);
        // The step takes the semicolon that the check has found.
        choose(cx, "second", &payments, "For order");
        assert_eq!(offered(cx, "payments"), ["Date", "For order"]);
        assert_eq!(offered(cx, "orders"), first);
        // The second step takes the file of the first with the comma of that
        // file, and Undo takes it back.
        choose(cx, "second", &orders, "Khách hàng");
        assert_eq!(offered(cx, "payments"), first);
        studio.update_in(cx, |s, w, c| s.undo(w, c));
        settle(cx);
        assert_eq!(offered(cx, "payments"), ["Date", "For order"]);
        let bytes = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
        let bytes = String::from_utf8(bytes).unwrap();
        assert!(!bytes.contains("Khách hàng"), "names stay out of the draft");
    }

    #[gpui::test]
    fn csv_browse_previews_applies_and_runs_utf16_and_tab_exports(app: &mut TestAppContext) {
        let directory = folder();
        let original = directory.path().join("previous.csv");
        std::fs::write(&original, b"Name,Amount\nOld,1\n").unwrap();
        for (locale, keyboard, text, delimiter, encoding) in [
            (Locale::En, false, "Name;Amount\r\nHue;1,50\r\n", ";", "utf-16"),
            (Locale::Vi, true, "Name\tAmount\r\nHue\t1,50\r\n", "\t", "utf-8"),
        ] {
            let chosen = directory.path().join(if keyboard { "tab-export.txt" } else { "unicode-export.csv" });
            let bytes = if keyboard {
                text.as_bytes().to_vec()
            } else {
                let mut bytes = vec![0xff, 0xfe];
                for unit in text.encode_utf16() {
                    bytes.extend(unit.to_le_bytes());
                }
                bytes
            };
            std::fs::write(&chosen, bytes).unwrap();
            let wire = flow(json!([table("rows", "output")]), json!([read_step("read", literal(&original), "rows")]));
            let (studio, cx) = mount(app, &wire, locale, keyboard);
            let snapshot = |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().undo_depth())
            });
            let before = snapshot(cx);
            keys(cx, "alt-3 home");
            if cx.debug_bounds("properties-scroll").is_none() {
                keys(cx, "ctrl-k");
                cx.simulate_input("view.inspector");
                keys(cx, "enter");
            }
            assert!(says(cx, "previous.csv"));
            give_read_file(cx, &chosen, "1,50");
            assert!(says(cx, "Amount") && says(cx, "Hue"), "the rows show split cells");
            assert_eq!(snapshot(cx), before, "only a look");
            resize(cx, (640., 430.));
            click(cx, "table-form-apply");
            let (applied, depth) = snapshot(cx);
            assert_eq!(depth, before.1 + 1, "path and suggestions are one edit");
            let saved: Wire = serde_json::from_slice(&applied).unwrap();
            let inputs = &saved["body"][0]["inputs"];
            assert_eq!(inputs["path"], literal(&chosen));
            assert_eq!(inputs["delimiter"], typed("Text", delimiter));
            if encoding == "utf-16" {
                assert_eq!(inputs["encoding"], typed("Text", encoding));
            } else {
                assert!(inputs.get("encoding").is_none(), "the implicit UTF-8 default is preserved");
            }
            assert!(!String::from_utf8_lossy(&applied).contains("1,50"));

            setup(cx);
            wait_for_ready_files(&studio, cx, 1);
            let ready = locale.label(Msg::Source("Ready:", "Sẵn sàng:"));
            assert!(says(cx, ready) && run_is_focused(&studio, cx));
            assert!(cx.debug_bounds("run-file-confirm-0").is_none());
            if keyboard {
                keys(cx, "shift-tab");
                assert!(!run_is_focused(&studio, cx));
                keys(cx, "tab");
                assert!(run_is_focused(&studio, cx));
                keys(cx, "enter");
            } else {
                click(cx, "runtime-v1-submit");
            }
            assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
            studio.read_with(cx, |s, _| {
                let report = s.last_report().unwrap();
                let Value::Table(table) = &report.outputs[0].1 else { panic!("CSV table output") };
                assert_eq!(table.rows()[0].cells(), ["Hue", "1,50"]);
            });
            keys(cx, "escape ctrl-z");
            let (undone, depth) = snapshot(cx);
            let undone: Wire = serde_json::from_slice(&undone).unwrap();
            assert_eq!(undone["body"], wire["body"]);
            assert_eq!(depth, before.1);

            let old: Wire = serde_json::from_slice(&before.0).unwrap();
            let (reopened, cx) = mount(app, &old, locale, keyboard);
            setup(cx);
            keys(cx, "enter");
            assert!(says(cx, ready), "the reopened workflow confirms the original file");
            keys(cx, "enter");
            assert_eq!(terminal(&reopened, cx), runtime_v1::Terminal::Succeeded);
            reopened.read_with(cx, |s, _| {
                let report = s.last_report().unwrap();
                let Value::Table(table) = &report.outputs[0].1 else { panic!("CSV table output") };
                assert_eq!(table.rows()[0].cells(), ["Old", "1"]);
            });
        }
    }

    #[gpui::test]
    fn csv_dialog_names_its_tables_and_the_files_actually_chosen(app: &mut TestAppContext) {
        app.update(gpui_component::init);
        let directory = folder();
        let (studio, cx) = mount(app, &flow(json!([]), json!([])), Locale::En, false);
        resize(cx, (1440., 900.));
        compare_fresh(&studio, cx, directory.path(), COMPARE_INVOICES);
        wait_for_comparison(
            cx,
            "2 same · 1 different · 1 only in Unpaid · 1 only in Ledger",
        );
        click(cx, "table-form-apply");
        setup(cx);
        wait_for_ready_files(&studio, cx, 2);
        assert!(run_is_focused(&studio, cx));
        assert!(says(cx, "unpaid.csv · Table: Unpaid"));
        assert!(says(cx, "ledger.csv · Table: Ledger"));
        assert!(says(cx, "Check the files, then press Run."));
        assert!(says(cx, "Choose another file…"));

        let replacement = directory.path().join("revised-ledger.csv");
        std::fs::write(&replacement, COMPARE_INVOICES[1]).unwrap();
        keys(cx, "shift-tab enter");
        select_comparison_file(cx, &replacement);
        for _ in 0..200 {
            if says(cx, "revised-ledger.csv · Table: Ledger") {
                break;
            }
            comparison_pause(cx);
        }
        assert!(says(cx, "revised-ledger.csv · Table: Ledger"));
        assert!(!says(cx, "\"ledger.csv · Table: Ledger\""));
        assert!(run_is_focused(&studio, cx));
        keys(cx, "enter");
        assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
    }

    #[gpui::test]
    fn csv_dialog_keeps_choices_with_the_exact_step_and_open_workflow(app: &mut TestAppContext) {
        let directory = folder();
        let chosen = directory.path().join("chosen.csv");
        std::fs::write(&chosen, b"Item,Amount\nTea,1357\n").unwrap();
        let wire = flow(
            json!([table("First", "output"), table("Second", "output")]),
            json!([
                read_step("read-first", literal(&chosen), "First"),
                read_step("read-second", literal(&chosen), "Second"),
            ]),
        );
        let (studio, cx) = mount(app, &wire, Locale::En, false);
        keys(cx, "alt-3 home");
        give_read_file(cx, &chosen, "1357");
        click(cx, "table-form-apply");
        setup(cx);
        wait_for_ready_files(&studio, cx, 1);
        assert!(cx.debug_bounds("run-file-confirm-0").is_none());
        assert!(cx.debug_bounds("run-file-confirm-1").is_some());
        assert!(says(cx, "Not chosen yet"));
        assert!(!run_is_focused(&studio, cx));
        keys(cx, "escape ctrl-s");
        let saved = directory.path().join("first.lwflow");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(saved.clone()));
        for _ in 0..200 {
            if saved.is_file() {
                break;
            }
            comparison_pause(cx);
        }
        let mut another: Wire = serde_json::from_slice(&std::fs::read(&saved).unwrap()).unwrap();
        another["workflow_id"] = json!("another-workflow");
        let other = directory.path().join("other.lwflow");
        std::fs::write(&other, serde_json::to_vec(&another).unwrap()).unwrap();

        for path in [&saved, &other] {
            keys(cx, "ctrl-o");
            select_comparison_file(cx, path);
            comparison_pause(cx);
            setup(cx);
            assert!(says(cx, "Not chosen yet"));
            assert!(!says(cx, "Ready:"));
            assert!(!run_is_focused(&studio, cx));
            keys(cx, "escape");
            if path == &saved {
                // Leave this workflow with a choice again before opening the other one.
                keys(cx, "alt-3 home");
                give_read_file(cx, &chosen, "1357");
                click(cx, "table-form-apply");
                setup(cx);
                wait_for_ready_files(&studio, cx, 1);
                keys(cx, "escape ctrl-s");
            }
        }
    }

    #[gpui::test]
    fn csv_dialog_asks_again_after_the_path_or_file_identity_changes(app: &mut TestAppContext) {
        let directory = folder();
        let chosen = directory.path().join("chosen.csv");
        let changed = directory.path().join("different.csv");
        std::fs::write(&chosen, b"Item,Amount\nTea,1357\n").unwrap();
        std::fs::write(&changed, b"Item,Amount\nInk,2468\n").unwrap();
        let wire = flow(
            json!([table("Rows", "output")]),
            json!([read_step("read", literal(&chosen), "Rows")]),
        );
        let (studio, cx) = mount(app, &wire, Locale::Vi, false);
        keys(cx, "alt-3 home");
        give_read_file(cx, &chosen, "1357");
        click(cx, "table-form-apply");
        setup(cx);
        wait_for_ready_files(&studio, cx, 1);
        assert!(says(cx, "chosen.csv · Bảng: Rows"));
        keys(cx, "escape");

        // Replace at the same path while the workflow remembers the selection.
        std::fs::rename(&chosen, directory.path().join("previous.csv")).unwrap();
        std::fs::write(&chosen, b"Item,Amount\nTea,9753\n").unwrap();
        setup(cx);
        wait_for_comparison(cx, "Chưa chọn");
        assert!(!run_is_focused(&studio, cx));
        keys(cx, "escape");

        give_read_file(cx, &chosen, "9753");
        click(cx, "table-form-apply");
        setup(cx);
        wait_for_ready_files(&studio, cx, 1);
        keys(cx, "escape");
        click(cx, "saved-read-edit");
        keys(cx, "ctrl-a");
        cx.simulate_input(changed.to_str().unwrap());
        settle(cx);
        click(cx, "table-form-apply");
        setup(cx);
        assert!(says(cx, "different.csv · Bảng: Rows") && says(cx, "Chưa chọn"));
        assert!(!run_is_focused(&studio, cx));
    }

    #[gpui::test]
    fn csv_dialog_asks_again_if_a_file_is_overwritten_replaced_removed_or_recreated(
        app: &mut TestAppContext,
    ) {
        use std::{fs, path::Path};

        const ORIGINAL: &[u8] = b"Item,Amount\nTea,1357\n";
        const REPLACEMENT: &[u8] = b"Item,Amount\nInk,2468\n";
        let overwrite = |path: &Path| fs::write(path, REPLACEMENT).unwrap();
        let rename_over = |path: &Path| {
            let replacement = path.with_extension("tmp");
            fs::write(&replacement, REPLACEMENT).unwrap();
            fs::rename(replacement, path).unwrap();
        };
        let recreate = |path: &Path| {
            fs::remove_file(path).unwrap();
            fs::write(path, REPLACEMENT).unwrap();
        };
        let remove = |path: &Path| fs::remove_file(path).unwrap();
        let changes: [fn(&Path); 4] = [overwrite, rename_over, recreate, remove];
        for change in changes {
            let directory = folder();
            let chosen = directory.path().join("chosen.csv");
            fs::write(&chosen, ORIGINAL).unwrap();
            let wire = flow(
                json!([table("Rows", "output")]),
                json!([read_step("read", literal(&chosen), "Rows")]),
            );
            let (studio, cx) = mount(app, &wire, Locale::En, false);
            keys(cx, "alt-3 home");
            give_read_file(cx, &chosen, "1357");
            click(cx, "table-form-apply");
            setup(cx);
            wait_for_ready_files(&studio, cx, 1);
            assert!(run_is_focused(&studio, cx));
            keys(cx, "escape");

            std::thread::sleep(std::time::Duration::from_millis(25));
            change(&chosen);
            setup(cx);
            wait_for_comparison(cx, "Not chosen yet");
            assert!(says(cx, "Use this file") && !says(cx, "Ready:"));
            assert!(!run_is_focused(&studio, cx));
        }
    }

    #[gpui::test]
    fn a_check_keeps_the_delimiter_of_the_step_and_adds_a_missing_encoding(app: &mut TestAppContext) {
        let directory = folder();
        let old = directory.path().join("previous.csv");
        std::fs::write(&old, b"Name|Amount\nOld|1\n").unwrap();
        let chosen = directory.path().join("unicode-export.csv");
        let mut bytes = vec![0xff, 0xfe];
        for unit in "Name;Amount\r\nHue;1,50\r\n".encode_utf16() {
            bytes.extend(unit.to_le_bytes());
        }
        std::fs::write(&chosen, bytes).unwrap();
        for saved in [typed("Text", "^"), typed("Text", "~")] {
            let mut step = read_step("read", literal(&old), "rows");
            step["inputs"]["delimiter"] = saved.clone();
            let wire = flow(json!([table("rows", "output")]), json!([step]));
            let (studio, cx) = mount(app, &wire, Locale::En, false);
            // The repair guide opens this check for one field of a step.
            step_shown::one_field_at_a_time::turn_on();
            keys(cx, "alt-3 home");
            if cx.debug_bounds("properties-scroll").is_none() {
                keys(cx, "ctrl-k");
                cx.simulate_input("view.inspector");
                keys(cx, "enter");
            }
            click(cx, "file-edit-0");
            click(cx, "path-browse-0");
            cx.simulate_path_prompt_response(|_| Some(vec![chosen.clone()]));
            wait_for(cx, "csv-check-preview");
            click(cx, "commit-insert");
            let applied = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
            let applied: Wire = serde_json::from_slice(&applied).unwrap();
            let inputs = &applied["body"][0]["inputs"];
            assert_eq!(inputs["path"], literal(&chosen));
            assert_eq!(inputs["delimiter"], saved);
            assert_eq!(inputs["encoding"], typed("Text", "utf-16"));
        }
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
                            lensweft_runtime::ReadError::InvalidEncoding { byte: 7 }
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
                let outputs = &s.last_report().unwrap().outputs;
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
                    assert!(cx.debug_bounds("rows-row-1").is_some());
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
    include!("unpaid_orders_test.rs");
    include!("canvas_run_test.rs");

    #[gpui::test]
    fn card_names_fit_after_a_real_run_in_both_languages(app: &mut TestAppContext) {
        let wire = flow(
            json!([variable("depot", "Text", "output")]),
            json!([
                step(
                    "clean",
                    "text.trim",
                    json!({"text":typed("Text","  North  ")}),
                    json!({"text":"depot"})
                ),
                step(
                    "log",
                    "system.log",
                    json!({"message":{"kind":"variable","id":"depot"}}),
                    json!({})
                ),
                step(
                    "check",
                    "queue.raise_business",
                    json!({"code":typed("Text","CHECK"),"message":typed("Text","Missing number")}),
                    json!({})
                )
            ]),
        );
        for locale in [Locale::En, Locale::Vi] {
            let (studio, cx) = mount(app, &wire, locale, false);
            resize(cx, (1366., 720.));
            click(cx, "canvas-direction");
            studio.update_in(cx, |s, w, c| {
                s.change_zoom(Some(0.85 - s.flow_zoom()), w, c);
                s.open_in_memory(None, w, c);
                s.start_in_memory(w, c);
            });
            assert!(matches!(
                terminal(&studio, cx),
                runtime_v1::Terminal::Failed(_)
            ));
            let names = studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                draft
                    .root()
                    .nodes
                    .iter()
                    .map(|node| draft.localized_title(node, locale).to_owned())
                    .collect::<Vec<_>>()
            });
            for (id, name) in [
                "flowchart-title-clean",
                "flowchart-title-log",
                "flowchart-title-check",
            ]
            .into_iter()
            .zip(names)
            {
                let bounds = cx.debug_bounds(id).expect("visible title");
                assert!(says(cx, &name));
                cx.update(|w, _| {
                    let width = |text: &str| {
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
                        w.text_system()
                            .shape_line(
                                text.to_owned().into(),
                                px(crate::style::metrics::BODY * 0.85),
                                &[run],
                                None,
                            )
                            .width()
                    };
                    let room = bounds.size.width + px(1.);
                    let fits = width(&name) <= room
                        || bounds.size.height > px(20.)
                            && name.match_indices(' ').any(|(at, _)| {
                                width(&name[..at]) <= room && width(&name[at + 1..]) <= room
                            });
                    assert!(fits, "{name} in {bounds:?}");
                });
            }
        }
    }

    include!("compare_tables_test.rs");
    mod reconciliation {
        include!("reconciliation_test.rs");
    }
    mod compare_review {
        include!("compare_review_test.rs");
    }
    include!("subflow_run_test.rs");
    include!("next_month_test.rs");
}
