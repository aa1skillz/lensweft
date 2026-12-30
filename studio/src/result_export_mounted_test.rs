#[gpui::test]
fn result_export_keyboard_at_minimum_size_keeps_the_selected_snapshot(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s: &str| Id::new(s).unwrap();
    for locale in [Locale::En, Locale::Vi] {
        let doc = WorkflowDocument::with_variables(
            id("export"),
            0,
            vec![Node::Action {
                id: id("make_output"),
                action: Action::catalog(
                    "text.trim",
                    1,
                    Bindings {
                        inputs: [("text".into(), Input::Text("fixture".into()))].into(),
                        outputs: [("text".into(), id("table"))].into(),
                    },
                )
                .unwrap(),
            }],
            vec![Variable {
                id: id("table"),
                name: "Table".into(),
                ty: Scalar::Text,
                scope: Scope::Output,
            }],
        )
        .unwrap();
        let draft = Draft::new(WorkflowDraft::new("Export", EditorSession::new(doc)));
        let before = draft.workflow_bytes();
        let dirty_before = draft.is_dirty();
        let (studio, test) = run_draft(app, draft, (locale, false), (640., 430.));
        wait_for(test, "run-results-status");

        let source = |prefix: &str| {
            let mut csv = String::from("đơn hàng,ghi chú\n");
            for row in 0..21 {
                use std::fmt::Write as _;
                writeln!(&mut csv, "{prefix}{row},=1+2").unwrap();
            }
            result_export::tests::read_table(csv.as_bytes())
        };
        let install = |test: &mut VisualTestContext, table| {
            studio.update_in(test, |s, w, c| {
                let old = s.last_report().unwrap();
                let finished = RunReport {
                    workflow_id: old.workflow_id.clone(),
                    revision: old.revision,
                    generation: old.generation,
                    terminal: old.terminal,
                    rejected_node: None,
                    refused_file: None,
                    refused_column: None,
                    refused_variable: None,
                    script_problem: None,
                    log: Default::default(),
                    business_reason: None,
                    caught: Vec::new(),
                    cells: Vec::new(),
                    tables: Vec::new(),
                    first_rows: Default::default(),
                    events: Vec::new(),
                    outputs: vec![(id("table"), Value::Table(table))],
                };
                s.replace_report(finished, w, c);
            });
            test.run_until_parked();
        };
        install(test, source("original"));
        wait_for(test, "run-export-copy");
        // Both controls are in the dock's forward Tab order. Use the same
        // path again after the native dialogs return, with the current table.
        let tab_to = |test: &mut VisualTestContext, selector, button: results::tests::Button| {
            let viewer = test.debug_bounds("result-viewer").unwrap();
            let bounds = test.debug_bounds(selector).expect(selector);
            assert!(viewer.contains(&bounds.center()), "{selector}: {bounds:?}");
            let results_tab = studio.read_with(test, |s, _| s.sheet.tabs[1].clone());
            test.update(|w, c| w.focus(&results_tab, c));
            let mut save_seen = false;
            for _ in 0..12 {
                test.simulate_keystrokes("tab");
                let (in_dock, save, target) = test.update(|w, c| {
                    let s = studio.read(c);
                    (
                        s.results_have_keys(w, c),
                        results::tests::save_button(s).is_focused(w),
                        button(s).is_focused(w),
                    )
                });
                assert!(in_dock, "Tab left Results before {selector} in {locale:?}");
                save_seen |= save;
                if target {
                    assert!(save_seen, "Tab reached Copy before Save in {locale:?}");
                    return;
                }
            }
            panic!("could not reach {selector} with Tab in {locale:?}");
        };
        let enter = |test: &mut VisualTestContext| {
            test.simulate_keystrokes("enter");
            test.run_until_parked();
        };
        let notice = |test: &mut VisualTestContext| {
            studio.read_with(test, |s, _| s.status_text().to_string())
        };
        let wait_for_save = |test: &mut VisualTestContext| {
            for _ in 0..80 {
                test.run_until_parked();
                if studio.read_with(test, |s, _| s.result_export.active.is_none()) {
                    return;
                }
                test.executor().advance_clock(Duration::from_millis(20));
            }
            panic!("CSV save did not settle");
        };
        let copy_label = locale.label(Msg::Source("Copy table", "Sao chép bảng"));
        let save_label = if locale == Locale::En {
            "Save as CSV…"
        } else {
            "Lưu thành CSV…"
        };
        test.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(tree.contains(copy_label));
            assert!(tree.contains(save_label));
        });
        let rows = test.debug_bounds("result-rows").unwrap();
        assert!(
            rows.size.height > px(36.),
            "a heading and a row of {rows:?}"
        );
        tab_to(test, "run-export-copy", results::tests::copy_button);
        test.simulate_keystrokes("shift-tab");
        assert!(test.update(|w, c| results::tests::options_button(studio.read(c)).is_focused(w)));
        assert!(test.debug_bounds("run-export-separators").is_none());
        enter(test);
        wait_for(test, "run-export-semicolon");
        assert!(!test.did_prompt_for_new_path());
        enter(test);
        test.run_until_parked();
        assert!(test.debug_bounds("run-export-separators").is_none());
        test.simulate_keystrokes("shift-tab");
        assert!(test.update(|w, c| results::tests::save_button(studio.read(c)).is_focused(w)));
        test.simulate_keystrokes("tab tab");
        assert!(test.update(|w, c| results::tests::copy_button(studio.read(c)).is_focused(w)));
        enter(test);
        test.update(|_, c| {
            let copied = c.read_from_clipboard().unwrap().text().unwrap();
            assert!(copied.starts_with("đơn hàng\tghi chú\r\n"));
            assert!(copied.contains("original20\t=1+2"), "the whole table");
        });
        assert!(notice(test).contains("21"));

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Báo cáo.csv");
        tab_to(test, "run-export-save", results::tests::save_button);
        enter(test);
        assert!(test.did_prompt_for_new_path());
        test.simulate_new_path_selection(|_| None);
        wait_for_save(test);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);

        tab_to(test, "run-export-save", results::tests::save_button);
        enter(test);
        assert!(test.did_prompt_for_new_path());
        install(test, source("replacement"));
        test.simulate_new_path_selection(|_| Some(path.clone()));
        wait_for_save(test);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("original20,=1+2\r\n"));
        assert!(!saved.contains("replacement"));
        assert!(notice(test).contains(path.to_str().unwrap()));
        assert!(notice(test).contains("21"));
        wait_for(test, "run-export-status");
        test.update(|w, _| {
            let tree = w.debug_a11y_tree_json().unwrap();
            assert!(tree.contains(path.to_str().unwrap()));
        });

        // The second Save As still chooses a path, even though the first just used it.
        for replace in [false, true] {
            tab_to(test, "run-export-save", results::tests::save_button);
            enter(test);
            assert!(test.did_prompt_for_new_path());
            test.simulate_new_path_selection(|_| Some(path.clone()));
            for _ in 0..80 {
                test.run_until_parked();
                if test.has_pending_prompt() {
                    break;
                }
                test.executor().advance_clock(Duration::from_millis(20));
            }
            assert!(test.has_pending_prompt());
            test.simulate_prompt_answer(if replace {
                if locale == Locale::En {
                    "Replace"
                } else {
                    "Thay thế"
                }
            } else {
                locale.label(Msg::Cancel)
            });
            wait_for_save(test);
            let current = std::fs::read_to_string(&path).unwrap();
            if replace {
                assert!(current.contains("replacement20,=1+2\r\n"));
            } else {
                assert_eq!(saved, current);
            }
        }
        studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.is_dirty(), dirty_before);
        });
    }
}

#[gpui::test]
fn closing_during_a_csv_save_asks_and_then_does_what_was_chosen(app: &mut TestAppContext) {
    for stop in [false, true] {
        let mut r = review10(app, (640., 430.));
        r.show_table("kept");
        let path = r.dir.path().join("kept.csv");
        let files = std::fs::read_dir(r.dir.path()).unwrap().count();
        r.click("run-export-save");
        r.test.simulate_new_path_selection(|_| Some(path.clone()));
        while !r.studio.read_with(r.test, |s, _| {
            s.result_export.active.is_some() && !s.file_busy
        }) {
            assert!(r.test.executor().tick(), "the save must reach writing");
        }
        let close = |r: &mut Review10| r.studio.update_in(r.test, |s, w, c| s.should_close(w, c));
        assert!(!close(&mut r));
        assert!(r.test.has_pending_prompt());
        // Closing again while the question is open does not ask twice.
        assert!(!close(&mut r));
        r.test.simulate_prompt_answer(if stop {
            "Stop and close"
        } else {
            "Keep saving"
        });
        let windows = r.test.windows().len();
        for _ in 0..80 {
            r.test.run_until_parked();
            r.test.executor().advance_clock(Duration::from_millis(20));
        }
        assert!(!r.test.has_pending_prompt());
        assert_eq!(r.test.windows().len(), windows - usize::from(stop));
        let left = std::fs::read_dir(r.dir.path()).unwrap().count();
        if stop {
            // Stopped in time or already published: never a partial or stray file.
            assert_eq!(left, files + usize::from(path.exists()));
        } else {
            let saved = std::fs::read_to_string(&path).unwrap();
            assert!(saved.contains("kept20,plain\r\n"));
            assert!(
                r.studio
                    .read_with(r.test, |s, _| s.status_text().contains("kept.csv"))
            );
            assert!(close(&mut r));
        }
    }
}
