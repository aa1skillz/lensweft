// Independent review of X1, in the mounted Studio.
struct Review10<'a> {
    studio: Entity<Studio>,
    test: &'a mut VisualTestContext,
    dir: tempfile::TempDir,
}

impl Review10<'_> {
    fn show_table(&mut self, prefix: &str) {
        wait_for(self.test, "run-results-status");
        let mut csv = String::from("order,note\n");
        for row in 0..21 {
            csv.push_str(&format!("{prefix}{row},plain\n"));
        }
        let table = result_export::tests::read_table(csv.as_bytes());
        self.studio.update_in(self.test, |s, w, c| {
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
                outputs: vec![(Id::new("table").unwrap(), Value::Table(table))],
            };
            s.replace_report(finished, w, c);
        });
        self.test.run_until_parked();
        wait_for(self.test, "results-export-menu");
    }

    /// Save the shown table, from the menu of the results.
    fn save(&mut self) {
        results::tests::choose_entry(self.test, "run-export-save");
    }

    fn settle(&mut self) {
        for _ in 0..80 {
            self.test.run_until_parked();
            if self
                .studio
                .read_with(self.test, |s, _| s.result_export.active.is_none())
            {
                return;
            }
            self.test
                .executor()
                .advance_clock(Duration::from_millis(20));
        }
        panic!("CSV save did not settle");
    }
}

fn review10(app: &mut TestAppContext, size: (f32, f32)) -> Review10<'_> {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let id = |s: &str| Id::new(s).unwrap();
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
    let dir = tempfile::tempdir().unwrap();
    let mut draft = Draft::new(WorkflowDraft::new("Export", EditorSession::new(doc)));
    draft.save_as(&dir.path().join("clean.lwflow")).unwrap();
    assert!(!draft.is_dirty());
    let (studio, test) = run_draft(app, draft, (Locale::En, false), size);
    Review10 { studio, test, dir }
}

#[gpui::test]
fn review10_a_new_run_does_not_show_the_last_save_as_its_own(app: &mut TestAppContext) {
    let mut r = review10(app, (1440., 900.));
    r.show_table("first");
    let path = r.dir.path().join("first.csv");
    r.save();
    r.test.simulate_new_path_selection(|_| Some(path.clone()));
    r.settle();
    assert!(path.exists());
    let says = |r: &mut Review10| {
        r.studio.read_with(r.test, |s, _| {
            let table = { s.results.as_ref() }.and_then(|results| results.export_source());
            s.result_export.feedback_for(table.unwrap()).is_some()
        })
    };
    assert!(says(&mut r));

    // A run right after another one waits: Stop was in that place.
    r.test.executor().advance_clock(Duration::from_secs(1));
    r.studio
        .update_in(r.test, |s, w, c| s.run_in_memory(None, w, c));
    r.test.run_until_parked();
    r.show_table("second");
    let shown = says(&mut r);
    let text = r
        .studio
        .read_with(r.test, |s, _| s.result_export.feedback.clone());
    assert!(!shown, "the second, unsaved table shows {text:?}");
}

#[gpui::test]
fn review10_closing_the_window_does_not_silently_drop_a_save(app: &mut TestAppContext) {
    let mut r = review10(app, (1440., 900.));
    r.show_table("kept");
    let path = r.dir.path().join("kept.csv");
    r.save();
    r.test.simulate_new_path_selection(|_| Some(path.clone()));
    let mut saving = false;
    for _ in 0..200 {
        saving = r.studio.read_with(r.test, |s, _| {
            s.result_export.active.is_some() && !s.file_busy
        });
        if saving || !r.test.executor().tick() {
            break;
        }
    }
    assert!(saving, "did not reach the writing state");
    assert!(!path.exists());
    let closes = r.studio.update_in(r.test, |s, w, c| s.should_close(w, c));
    let asked = r.test.has_pending_prompt();
    assert!(
        !closes || asked,
        "the window closes during a save, without a question or a message"
    );
}

#[gpui::test]
fn review10_table_stays_readable_at_minimum_size_after_a_save(app: &mut TestAppContext) {
    let mut r = review10(app, (640., 430.));
    r.show_table("small");
    let before = r.test.debug_bounds("result-rows").unwrap();
    let path = r.dir.path().join("small.csv");
    r.save();
    r.test.simulate_new_path_selection(|_| Some(path.clone()));
    r.settle();
    r.test.run_until_parked();
    let after = r.test.debug_bounds("result-rows").unwrap();
    let bar = r.test.debug_bounds("results-export-menu").unwrap();
    println!("READING before={before:?} after={after:?} button={bar:?}");
    // The heading row and one row of data.
    assert!(after.size.height >= px(36.), "{after:?}");
}

#[gpui::test]
fn review10_another_workflow_opened_during_the_dialog_keeps_the_old_table(
    app: &mut TestAppContext,
) {
    let mut r = review10(app, (1024., 768.));
    r.show_table("before");
    let path = r.dir.path().join("before.csv");
    r.save();
    r.studio.update_in(r.test, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(Draft::sample())), "", w, c)
    });
    r.test.run_until_parked();
    r.test.simulate_new_path_selection(|_| Some(path.clone()));
    r.settle();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("before20,plain\r\n"));
    r.studio.read_with(r.test, |s, _| {
        assert!(!s.file_busy);
        assert!(s.status_text().contains(path.to_str().unwrap()));
    });
}

/// Bring a save to its writing state, then ask to close the window.
fn review10_close_while_writing(r: &mut Review10<'_>, path: &std::path::Path) {
    r.show_table("kept");
    r.save();
    r.test
        .simulate_new_path_selection(|_| Some(path.to_owned()));
    while !r.studio.read_with(r.test, |s, _| {
        s.result_export.active.is_some() && !s.file_busy
    }) {
        assert!(r.test.executor().tick(), "the save must reach writing");
    }
    assert!(!r.studio.update_in(r.test, |s, w, c| s.should_close(w, c)));
    assert!(r.test.has_pending_prompt());
}

#[gpui::test]
fn review10_a_save_that_ends_under_the_close_question_is_kept(app: &mut TestAppContext) {
    for stop in [false, true] {
        let mut r = review10(app, (1024., 768.));
        let path = r.dir.path().join("kept.csv");
        review10_close_while_writing(&mut r, &path);
        let windows = r.test.windows().len();
        r.settle();
        let saved = std::fs::read(&path).unwrap();
        assert!(r.test.has_pending_prompt());
        assert!(r.studio.read_with(r.test, |s, _| s.file_busy));
        r.test.simulate_prompt_answer(if stop {
            "Stop and close"
        } else {
            "Keep saving"
        });
        r.test.run_until_parked();
        assert_eq!(r.test.windows().len(), windows - usize::from(stop));
        assert_eq!(std::fs::read(&path).unwrap(), saved);
        if !stop {
            r.studio.read_with(r.test, |s, _| assert!(!s.file_busy));
        }
    }
}

#[gpui::test]
fn review10_stop_and_close_still_asks_about_an_unsaved_workflow(app: &mut TestAppContext) {
    let mut r = review10(app, (1024., 768.));
    let path = r.dir.path().join("kept.csv");
    review10_close_while_writing(&mut r, &path);
    let windows = r.test.windows().len();
    r.studio.update_in(r.test, |s, _, c| {
        let draft = s.document.editable_mut().unwrap();
        for turned in [
            lensweft_editor::Orientation::Horizontal,
            lensweft_editor::Orientation::Vertical,
        ] {
            if !draft.is_dirty() {
                draft.orient(turned);
            }
        }
        assert!(draft.is_dirty());
        c.notify();
    });
    r.test.simulate_prompt_answer("Stop and close");
    r.settle();
    r.test.run_until_parked();
    assert_eq!(r.test.windows().len(), windows, "closed over unsaved work");
    assert!(r.test.has_pending_prompt());
    r.test.simulate_prompt_answer(Locale::En.label(Msg::Cancel));
    r.test.run_until_parked();
    r.studio.read_with(r.test, |s, _| {
        assert!(!s.file_busy);
        assert!(s.document.editable().unwrap().is_dirty());
    });
}
