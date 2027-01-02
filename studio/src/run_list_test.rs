use super::*;
use crate::run_log::{Files, Keeper, Step};
use gpui::{Entity, TestAppContext, VisualTestContext, size};
use lensweft_editor::{
    EditorSession, WorkflowDocument,
    workflow::{OpenedWorkflow, WorkflowDraft},
};

const FLOW: &str = "Unpaid orders";
const HOUR: Duration = Duration::from_secs(60 * 60);

/// The place of the file that `listed` opens.
const HERE: u64 = 1;

fn run(workflow: &str, ago: Duration, end: End) -> Run {
    let failed = matches!(end, End::Failed);
    Run {
        pending: None,
        workflow: workflow.into(),
        flow: Some(Id::new("flow").unwrap()),
        place: Some(HERE),
        body: None,
        started: SystemTime::now() - ago,
        duration: Duration::from_millis(400),
        end,
        stop_id: None,
        step: failed.then(|| Step {
            number: 2,
            name: "Read the orders".into(),
        }),
        error: failed.then_some(Error::Column),
        files: Files::of(vec!["orders.csv".into(), "customers.csv".into()], false),
        rows_read: (!failed).then_some(1200),
        rows_made: (!failed).then_some(33 + ago.as_secs() / 3600),
    }
}

/// The workflow `FLOW` with these runs in the list.
fn listed(
    app: &mut TestAppContext,
    extent: (f32, f32),
    runs: Vec<Run>,
) -> (Entity<Studio>, tempfile::TempDir, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(extent.0), px(extent.1)));
    cx.simulate_accessibility_activation();
    let kept = tempfile::tempdir().unwrap();
    studio.update_in(cx, |s, w, c| {
        w.activate_window();
        let doc = WorkflowDocument::with_variables(Id::new("flow").unwrap(), 0, vec![], vec![]);
        let draft = WorkflowDraft::new(FLOW, EditorSession::new(doc.unwrap()));
        s.replace_document(Document::Editable(Box::new(Draft::new(draft))), "", w, c);
        let file = kept.path().join(format!("{FLOW}.lwflow"));
        s.document.editable_mut().unwrap().save_as(&file).unwrap();
        let log = Keeper::open(kept.path().into());
        let file = s.document.path().unwrap();
        for mut run in runs {
            if run.place == Some(HERE) {
                run.place = Some(run_log::place_of(run.flow.as_ref().unwrap(), file));
            }
            log.record(run);
        }
        s.run_log = Some(log.into());
        assert!(s.run_log.as_ref().unwrap().flush(Duration::from_secs(10)));
    });
    (studio, kept, cx)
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

fn look(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    for _ in 0..2 {
        let log = studio.read_with(cx, |s, _| s.run_log.clone().unwrap());
        assert!(log.flush(Duration::from_secs(10)));
        cx.executor().advance_clock(LOOK_AGAIN);
        settle(cx);
    }
}

fn open(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, c| s.open_results(w, c));
    look(studio, cx);
}

fn press(cx: &mut VisualTestContext, name: &'static str) {
    let at = cx.debug_bounds(name).expect(name).center();
    cx.simulate_click(at, Modifiers::default());
    settle(cx);
}

fn says(cx: &mut VisualTestContext, text: &str) -> bool {
    cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(text))
}

fn name(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    studio.read_with(cx, |s, _| s.workflow_name())
}

fn chosen(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    studio.read_with(cx, |s, _| s.run_list.as_ref().unwrap().chosen)
}

#[gpui::test]
fn the_active_dock_group_has_the_localized_sheet_name(app: &mut TestAppContext) {
    let (studio, _kept, cx) = listed(app, (352., 320.), vec![run(FLOW, HOUR, End::Finished)]);
    settle(cx);
    for (locale, data, results) in [
        (Locale::En, "Data", "Results"),
        (Locale::Vi, "Dữ liệu", "Kết quả"),
    ] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        settle(cx);
        // Data's own group sits inside the newly labelled sheet group.
        for (selector, expected, count) in [("data-tab", data, 1), ("results-toggle", results, 1)] {
            press(cx, selector);
            let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
            let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let labels: Vec<_> = nodes
                .values()
                .map(|node| &node["aria"])
                .filter(|aria| aria["role"] == "Group")
                .filter_map(|aria| aria["label"].as_str())
                .collect();
            assert_eq!(
                labels.iter().filter(|&&label| label == expected).count(),
                count,
                "{locale:?} {selector}: {labels:?}"
            );
        }
    }
}

#[gpui::test]
fn the_runs_of_this_workflow_are_listed_and_the_keyboard_walks_them(app: &mut TestAppContext) {
    let runs = vec![
        run(FLOW, HOUR * 50, End::Finished),
        run(FLOW, HOUR * 26, End::Failed),
        Run {
            flow: Some(Id::new("another").unwrap()),
            ..run("another", HOUR, End::Finished)
        },
        run(FLOW, HOUR * 25, End::Stopped),
    ];
    let (studio, _kept, cx) = listed(app, (1440., 900.), runs);
    assert_eq!(name(&studio, cx), FLOW);
    open(&studio, cx);
    // Without a run in this window the list is all there is, and it has the
    // keyboard.
    assert!(cx.debug_bounds("run-list-row-2").is_some());
    assert!(
        cx.debug_bounds("run-list-row-3").is_none(),
        "another workflow"
    );
    assert!(cx.debug_bounds("results-tabs").is_none());
    cx.update(|w, c| {
        let list = studio.read(c).run_list.as_ref().unwrap();
        assert!(list.focus.list.is_focused(w));
    });
    assert!(says(cx, "All 3") && says(cx, "Problems 1"));
    assert!(says(cx, "Failed at step 2"));
    assert!(says(cx, "orders.csv and 1 more"));
    assert!(says(cx, "1,200 rows read"));
    // The details follow the keyboard.
    assert_eq!(chosen(&studio, cx), 0);
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert_eq!(chosen(&studio, cx), 1);
    assert!(says(cx, "Step 2: Read the orders"));
    assert!(says(
        cx,
        "A table does not have a column that the step needs"
    ));
    cx.simulate_keystrokes("end down");
    cx.run_until_parked();
    assert_eq!(chosen(&studio, cx), 2);
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    // The failed run between them has no rows to compare with.
    assert!(says(cx, "25 fewer than the last time it succeeded"));
    press(cx, "run-list-problems");
    assert!(cx.debug_bounds("run-list-row-0").is_some());
    assert!(cx.debug_bounds("run-list-row-1").is_none());
    press(cx, "run-list-all");
    press(cx, "run-list-row-2");
    assert_eq!(chosen(&studio, cx), 2);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("results-sheet").is_none());
}

#[gpui::test]
fn a_run_of_another_window_comes_in_and_the_chosen_one_stays(app: &mut TestAppContext) {
    let (studio, kept, cx) = listed(app, (1440., 900.), vec![]);
    open(&studio, cx);
    assert!(says(cx, "No run of this workflow is in the list."));
    assert!(cx.debug_bounds("run-list-all").is_none());
    let other = Keeper::open(kept.path().into());
    let add = |ago| {
        other.record(run(FLOW, ago, End::Finished));
        assert!(other.flush(Duration::from_secs(10)));
    };
    add(HOUR * 2);
    look(&studio, cx);
    assert!(cx.debug_bounds("run-list-row-0").is_some());
    add(HOUR);
    look(&studio, cx);
    assert!(cx.debug_bounds("run-list-row-1").is_some());
    assert_eq!(chosen(&studio, cx), 1, "still the same run");
}

#[gpui::test]
fn the_list_is_turned_off_and_removed_only_after_a_question(app: &mut TestAppContext) {
    let runs = vec![
        run(FLOW, HOUR, End::Finished),
        run("another", HOUR, End::Finished),
    ];
    let (studio, _kept, cx) = listed(app, (1440., 900.), runs);
    let kept = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
        let log = studio.read_with(cx, |s, _| s.run_log.clone().unwrap());
        assert!(log.flush(Duration::from_secs(10)));
        let snapshot = log.snapshot();
        (snapshot.runs.len(), snapshot.recording)
    };
    open(&studio, cx);
    press(cx, "run-list-keep");
    assert_eq!(kept(&studio, cx), (2, Some(false)));
    look(&studio, cx);
    assert_eq!(kept(&studio, cx), (2, Some(false)), "the runs stay");
    // The keyboard is not on the answer that removes, and Escape is a no.
    press(cx, "run-list-clear");
    assert!(says(
        cx,
        "Remove the runs of all workflows from this computer?"
    ));
    cx.update(|w, c| {
        let list = studio.read(c).run_list.as_ref().unwrap();
        assert!(list.focus.answers[1].is_focused(w));
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.debug_bounds("run-list-remove").is_none());
    assert!(cx.debug_bounds("results-sheet").is_some());
    assert_eq!(kept(&studio, cx).0, 2);
    press(cx, "run-list-clear");
    press(cx, "run-list-remain");
    assert_eq!(kept(&studio, cx).0, 2);
    press(cx, "run-list-clear");
    press(cx, "run-list-remove");
    look(&studio, cx);
    assert_eq!(kept(&studio, cx), (0, Some(false)));
    assert!(cx.debug_bounds("run-list-row-0").is_none());
    assert!(says(cx, "The list is off, so no runs are added to it."));
    press(cx, "run-list-keep");
    look(&studio, cx);
    assert_eq!(kept(&studio, cx), (0, Some(true)));
    assert!(says(cx, "No run of this workflow is in the list."));
}

fn replace_with_log(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, c| {
        let say = lensweft_editor::Action::catalog(
            "system.log",
            1,
            lensweft_editor::Bindings {
                inputs: [(
                    "message".into(),
                    lensweft_editor::Input::Text(" done ".into()),
                )]
                .into(),
                outputs: Default::default(),
            },
        );
        let step = lensweft_editor::Node::Action {
            id: Id::new("say").unwrap(),
            action: say.unwrap(),
        };
        let id = Id::new("flow").unwrap();
        let doc = WorkflowDocument::with_variables(id, 0, vec![step], vec![]);
        let draft = WorkflowDraft::new(FLOW, EditorSession::new(doc.unwrap()));
        s.replace_document(Document::Editable(Box::new(Draft::new(draft))), "", w, c);
    });
}

fn wait_for_log_report(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    for _ in 0..200 {
        cx.executor().advance_clock(Duration::from_millis(20));
        settle(cx);
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            return;
        }
    }
    panic!("Log run did not produce a report");
}

#[gpui::test]
fn earlier_runs_stays_usable_after_a_run_in_the_smallest_dock(app: &mut TestAppContext) {
    let (studio, _kept, cx) = listed(app, (352., 320.), vec![]);
    replace_with_log(&studio, cx);
    settle(cx);
    press(cx, "runtime-v1-run");
    wait_for_log_report(&studio, cx);
    for locale in [Locale::En, Locale::Vi] {
        studio.update(cx, |s, c| {
            s.locale = locale;
            c.notify();
        });
        settle(cx);
        crate::studio::results::tests::choose_entry(cx, "results-tab-earlier");
        look(&studio, cx);
        assert!(cx.debug_bounds("result-page-2").is_some());
        for (key, page) in [
            ("right", results::Page::Results),
            ("left", results::Page::Earlier),
        ] {
            cx.simulate_keystrokes(key);
            settle(cx);
            assert!(studio.read_with(cx, |s, _| s.results.as_ref().unwrap().page == page));
        }
        let panel = cx.debug_bounds("results-earlier").unwrap();
        let names = match locale {
            Locale::En => ["All 1, All runs", "Issues 0, Runs with problems"],
            Locale::Vi => [
                "Tất cả 1, Tất cả lượt chạy",
                "Vấn đề 0, Lượt chạy có vấn đề",
            ],
        };
        let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        let nodes = tree["nodes"].as_object().unwrap();
        for ((id, counter), name) in [
            ("run-list-all", "run-list-all-count"),
            ("run-list-problems", "run-list-problems-count"),
        ]
        .into_iter()
        .zip(names)
        {
            let filter = cx.debug_bounds(id).expect(id);
            let count = cx.debug_bounds(counter).expect(counter);
            assert_eq!(panel.intersect(&filter), filter, "{locale:?} {id}");
            assert_eq!(filter.intersect(&count), count, "{locale:?} {counter}");
            assert!(count.size.width > px(0.), "{locale:?} {counter}");
            assert!(
                nodes.values().any(|node| {
                    let aria = &node["aria"];
                    aria["role"] == "Button" && aria["label"] == name
                }),
                "{locale:?} {id} missing accessible name {name}"
            );
        }
        let row = cx.debug_bounds("run-list-row-0").expect("visible run row");
        assert_eq!(row.size.height, px(ROW));
        let viewport = studio.read_with(cx, |s, _| {
            s.run_list
                .as_ref()
                .unwrap()
                .scroll
                .0
                .borrow()
                .base_handle
                .bounds()
        });
        assert_eq!(viewport.intersect(&row), row, "{locale:?} {viewport:?}");
        assert_eq!(panel.intersect(&row), row, "{locale:?}");
        let details = cx.debug_bounds("run-list-details").unwrap();
        assert_eq!(panel.intersect(&details), details, "{locale:?}");
        press(cx, "run-list-row-0");
        cx.simulate_keystrokes("tab enter");
        settle(cx);
        assert!(cx.debug_bounds("run-details-back").is_some(), "{locale:?}");
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(cx.debug_bounds("run-list-row-0").is_some());

        // Tab reaches List settings from the list through Details.
        cx.simulate_keystrokes("tab tab enter");
        settle(cx);
        let storage = cx
            .debug_bounds("run-list-storage")
            .expect("run history settings");
        for id in ["run-list-keep", "run-list-clear"] {
            let control = cx.debug_bounds(id).expect(id);
            assert_eq!(storage.intersect(&control), control, "{locale:?} {id}");
        }
        let keep_name = match locale {
            Locale::En => "Keep history",
            Locale::Vi => "Lưu lịch sử",
        };
        let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
        assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
            node["aria"]["role"] == "CheckBox" && node["aria"]["label"] == keep_name
        }));
        cx.simulate_keystrokes("tab end");
        settle(cx);
        cx.update(|_, c| {
            let list = studio.read(c).run_list.as_ref().unwrap();
            assert!(list.details.offset().y < px(0.), "{locale:?}");
        });
        let retention = cx.debug_bounds("run-list-retention").unwrap();
        assert_eq!(storage.intersect(&retention), retention, "{locale:?}");
        assert!(says(
            cx,
            match locale {
                Locale::En => "90 days",
                Locale::Vi => "90 ngày",
            }
        ));
        cx.simulate_keystrokes("tab");
        settle(cx);
        cx.update(|w, c| {
            let list = studio.read(c).run_list.as_ref().unwrap();
            assert!(list.focus.clear.is_focused(w), "{locale:?}");
        });
        let clear = cx.debug_bounds("run-list-clear").unwrap();
        let focused = clear.dilate(px(metrics::FOCUS * 2.));
        assert_eq!(storage.intersect(&focused), focused, "{locale:?}");
        cx.simulate_keystrokes("enter");
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        settle(cx);
        let confirmation = cx.debug_bounds("run-list-storage").unwrap();
        let warning = cx.debug_bounds("run-list-question").unwrap();
        assert_eq!(confirmation.intersect(&warning), warning, "{locale:?}");
        assert!(says(
            cx,
            match locale {
                Locale::En =>
                    "Remove the runs of all workflows from this computer? This cannot be undone.",
                Locale::Vi => "Xóa lượt chạy của mọi quy trình khỏi máy này? Không thể hoàn tác.",
            }
        ));
        for id in ["run-list-remove", "run-list-remain"] {
            let control = cx.debug_bounds(id).expect(id);
            assert_eq!(confirmation.intersect(&control), control, "{locale:?} {id}");
        }
        cx.update(|w, c| {
            let list = studio.read(c).run_list.as_ref().unwrap();
            assert_eq!(list.details.offset(), Default::default(), "{locale:?}");
            assert!(list.focus.answers[1].is_focused(w), "{locale:?}");
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(cx.debug_bounds("run-list-question").is_none());
        let storage = cx.debug_bounds("run-list-storage").unwrap();
        let clear = cx.debug_bounds("run-list-clear").unwrap();
        assert_eq!(storage.intersect(&clear), clear, "{locale:?}");
        cx.update(|w, c| {
            let list = studio.read(c).run_list.as_ref().unwrap();
            assert!(list.focus.clear.is_focused(w), "{locale:?}");
        });
        let log = studio.read_with(cx, |s, _| s.run_log.clone().unwrap());
        assert!(log.flush(Duration::from_secs(10)));
        assert_eq!(log.snapshot().runs.len(), 1);
        press(cx, "run-list-settings-back");
        assert!(cx.debug_bounds("run-list-row-0").is_some());
    }
}

#[gpui::test]
fn a_new_workflow_has_only_its_own_runs_also_after_it_is_saved(app: &mut TestAppContext) {
    // Another new workflow with the same first name ran yesterday.
    let (studio, kept, cx) = listed(
        app,
        (1440., 900.),
        vec![run(FLOW, HOUR * 24, End::Finished)],
    );
    replace_with_log(&studio, cx);
    open(&studio, cx);
    assert!(cx.debug_bounds("run-list-row-0").is_none());
    assert!(says(cx, "No run of this workflow is in the list."));
    cx.simulate_keystrokes("ctrl-f5");
    wait_for_log_report(&studio, cx);
    crate::studio::results::tests::choose_entry(cx, "results-tab-earlier");
    look(&studio, cx);
    assert!(cx.debug_bounds("run-list-row-0").is_some());
    assert!(cx.debug_bounds("run-list-row-1").is_none());
    assert!(says(cx, "Today") && says(cx, "Succeeded"));
    // A new workflow in another window, with the same first name, runs now.
    let log = studio.read_with(cx, |s, _| s.run_log.clone().unwrap());
    log.record(run(FLOW, Duration::ZERO, End::Finished));
    look(&studio, cx);
    assert!(cx.debug_bounds("run-list-row-1").is_none());
    studio.update(cx, |s, _| {
        let file = kept.path().join("Orders of May.lwflow");
        s.document.editable_mut().unwrap().save_as(&file).unwrap();
    });
    look(&studio, cx);
    assert!(says(cx, "Runs of Orders of May"));
    assert!(
        cx.debug_bounds("run-list-row-0").is_some(),
        "its first run stays"
    );
}

/// After Save As the workflow is another file. What ran before that ran in the
/// first one, so its runs carry the mark and nothing is compared with them.
#[gpui::test]
fn the_runs_from_before_save_as_are_of_the_other_file(app: &mut TestAppContext) {
    let (studio, kept, cx) = listed(app, (1440., 900.), vec![]);
    let ran = |cx: &mut VisualTestContext, ago| {
        studio.update(cx, |s, _| {
            let mut one = run(FLOW, HOUR * ago, End::Finished);
            one.workflow = s.workflow_name();
            let path = s.document.path().unwrap();
            one.place = Some(run_log::place_of(one.flow.as_ref().unwrap(), path));
            s.own_runs.begin(one.started, &one.workflow);
            s.run_log.as_ref().unwrap().record(one);
        });
        look(&studio, cx);
        cx.simulate_keystrokes("home");
        settle(cx);
    };
    open(&studio, cx);
    ran(cx, 9);
    ran(cx, 5);
    assert!(says(cx, "4 fewer than the last time it succeeded"));
    assert!(cx.debug_bounds("run-list-by-name-0").is_none());
    studio.update(cx, |s, _| {
        let file = kept.path().join("B.lwflow");
        s.document.editable_mut().unwrap().save_as(&file).unwrap();
    });
    look(&studio, cx);
    for mark in ["run-list-by-name-0", "run-list-by-name-1"] {
        assert!(cx.debug_bounds(mark).is_some(), "{mark}");
    }
    assert!(!says(cx, "than the last time it succeeded"));
    ran(cx, 1);
    assert!(cx.debug_bounds("run-list-by-name-0").is_none());
    assert!(cx.debug_bounds("run-list-by-name-1").is_some());
    assert!(!says(cx, "than the last time it succeeded"));
}

/// What starts from an example keeps the ID of the example. With another name
/// its runs are still in the list, with the mark.
#[gpui::test]
fn a_renamed_workflow_from_an_example_finds_its_runs(app: &mut TestAppContext) {
    let workflow = onboarding::Example::Review.draft().unwrap();
    let id = workflow.editor().document().id().clone();
    let ran = Run {
        flow: Some(id),
        ..run("First name", HOUR, End::Finished)
    };
    let (studio, kept, cx) = listed(app, (1440., 900.), vec![ran]);
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::from_template(workflow);
        draft
            .save_as(&kept.path().join("Second name.lwflow"))
            .unwrap();
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
    });
    open(&studio, cx);
    look(&studio, cx);
    assert!(cx.debug_bounds("run-list-row-0").is_some());
    assert!(cx.debug_bounds("run-list-by-name-0").is_some());
}

/// Another window keeps the file busy, so the writing thread cannot save.
#[gpui::test]
fn what_is_not_saved_yet_says_so_and_nothing_old_comes_back(app: &mut TestAppContext) {
    let (studio, kept, cx) = listed(app, (1440., 900.), vec![run(FLOW, HOUR, End::Finished)]);
    open(&studio, cx);
    let hold = || {
        let lock = std::fs::File::open(kept.path().join("run-log.lock")).unwrap();
        lock.lock().unwrap();
        lock
    };
    let look_soon = |cx: &mut VisualTestContext| {
        for _ in 0..5 {
            cx.executor().advance_clock(FIRST_LOOK);
            settle(cx);
        }
    };
    let answered = |cx: &mut VisualTestContext| {
        let log = studio.read_with(cx, |s, _| s.run_log.clone().unwrap());
        for _ in 0..200 {
            if log.is_current() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(log.is_current());
        cx.executor().advance_clock(LOOK_AGAIN);
        settle(cx);
    };
    let other = hold();
    press(cx, "run-list-keep");
    look_soon(cx);
    let shown = |s: &Studio, _: &App| s.run_list.as_ref().unwrap().recording;
    assert_eq!(studio.read_with(cx, shown), Some(false));
    answered(cx);
    assert_eq!(studio.read_with(cx, shown), Some(false));
    assert!(says(cx, "The list is not turned off yet."));
    drop(other);
    look(&studio, cx);
    assert!(!says(cx, "not turned off yet"));
    let other = hold();
    press(cx, "run-list-clear");
    press(cx, "run-list-remove");
    assert!(cx.debug_bounds("run-list-row-0").is_none());
    look_soon(cx);
    assert!(cx.debug_bounds("run-list-row-0").is_none(), "it comes back");
    answered(cx);
    assert!(cx.debug_bounds("run-list-row-0").is_none());
    assert!(says(cx, "The list is not removed yet."));
    drop(other);
    look(&studio, cx);
    assert!(cx.debug_bounds("run-list-trouble").is_none());
    assert!(cx.debug_bounds("run-list-row-0").is_none());
}

#[gpui::test]
fn a_key_that_is_held_down_asks_once(app: &mut TestAppContext) {
    let (studio, _kept, cx) = listed(app, (1440., 900.), vec![run(FLOW, HOUR, End::Finished)]);
    open(&studio, cx);
    let press_key = |key: &'static str, cx: &mut VisualTestContext| {
        let keystroke = gpui::Keystroke::parse(key).unwrap();
        for at in 0..4 {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: keystroke.clone(),
                is_held: at > 0,
                prefer_character_input: false,
            });
            settle(cx);
        }
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        settle(cx);
    };
    let state = |s: &Studio, _: &App| {
        let list = s.run_list.as_ref().unwrap();
        (list.recording, list.clearing, list.runs.len())
    };
    for key in ["enter", "space"] {
        studio.update_in(cx, |s, w, c| {
            w.focus(&s.run_list.as_ref().unwrap().focus.keep, c);
        });
        let before = studio.read_with(cx, state).0.unwrap();
        press_key(key, cx);
        assert_eq!(studio.read_with(cx, state).0, Some(!before), "{key}");
    }
    studio.update_in(cx, |s, w, c| {
        w.focus(&s.run_list.as_ref().unwrap().focus.clear, c);
    });
    press_key("enter", cx);
    assert_eq!(studio.read_with(cx, state), (Some(true), true, 1));
    press_key("enter", cx);
    assert_eq!(studio.read_with(cx, state), (Some(true), false, 1), "kept");
}

#[gpui::test]
fn problems_are_not_shown_alone_when_the_list_is_gone(app: &mut TestAppContext) {
    let (studio, _kept, cx) = listed(app, (1440., 900.), vec![run(FLOW, HOUR, End::Failed)]);
    open(&studio, cx);
    press(cx, "run-list-problems");
    press(cx, "run-list-clear");
    press(cx, "run-list-remove");
    look(&studio, cx);
    assert!(says(cx, "No run of this workflow is in the list."));
    let log = studio.read_with(cx, |s, _| s.run_log.clone().unwrap());
    log.record(run(FLOW, Duration::ZERO, End::Finished));
    look(&studio, cx);
    assert!(cx.debug_bounds("run-list-row-0").is_some());
}

#[gpui::test]
fn the_list_fits_every_window(app: &mut TestAppContext) {
    let many = |at: u32| {
        run(
            FLOW,
            HOUR * (at + 1),
            [End::Finished, End::Failed][at as usize % 2],
        )
    };
    let (studio, _kept, cx) = listed(app, (1440., 900.), (0..60).map(many).collect());
    open(&studio, cx);
    // Keep the list usable while the dock reflows across the workbench bands.
    let widths = [
        1920., 1440., 1200., 1116., 1100., 950., 940., 760., 720., 700., 640., 616., 600.,
    ];
    let extents = widths.map(|width| (width, 430.));
    for extent in extents.into_iter().chain([(1440., 900.), (420., 400.)]) {
        cx.simulate_resize(size(px(extent.0), px(extent.1)));
        look(&studio, cx);
        let panel = cx.debug_bounds("results-earlier").unwrap();
        let canvas = cx.debug_bounds("designer-scroll").unwrap();
        assert!(canvas.bottom() <= panel.top());
        let inside = |cx: &mut VisualTestContext, name: &'static str| {
            let at = cx
                .debug_bounds(name)
                .unwrap_or_else(|| panic!("{name} at {extent:?}"));
            assert!(
                panel.contains(&at.origin)
                    && at.right() <= panel.right()
                    && at.bottom() <= panel.bottom(),
                "{name} at {extent:?}: {at:?} inside {panel:?}"
            );
            at
        };
        for name in ["run-list", "run-list-all"] {
            inside(cx, name);
        }
        // A low sheet keeps what the list stores behind a button.
        let low = cx.debug_bounds("run-list-foot").is_none();
        assert_eq!(low, panel.size.height < px(LOW), "{extent:?}");
        let storage = |cx: &mut VisualTestContext| {
            if low {
                press(cx, "run-list-settings");
            }
        };
        storage(cx);
        inside(cx, "run-list-keep");
        inside(cx, "run-list-clear");
        if low {
            press(cx, "run-list-settings-back");
        }
        let row = inside(cx, "run-list-row-0");
        assert_eq!(row.size.height, px(ROW));
        assert!(row.size.width >= px(160.), "{extent:?}: {row:?}");
        let ended = inside(cx, "run-list-ended-0").size.width;
        assert!(ended >= px(88.), "{extent:?}: {ended:?}");
        // The numbers stand below their names.
        if let Some(name) = cx.debug_bounds("run-list-took") {
            assert_eq!(inside(cx, "run-list-took-0").right(), name.right());
        }
        inside(cx, "run-list-details");
        press(cx, "run-list-row-0");
        cx.simulate_keystrokes("tab");
        settle(cx);
        assert!(cx.update(|w, c| {
            studio
                .read(c)
                .run_list
                .as_ref()
                .unwrap()
                .focus
                .open_details
                .is_focused(w)
        }));
        cx.simulate_keystrokes("enter");
        settle(cx);
        inside(cx, "run-details-back");
        let details = inside(cx, "run-details");
        for (selector, name) in [
            ("run-details-file-0", "orders.csv"),
            ("run-details-file-1", "customers.csv"),
        ] {
            assert!(says(cx, name), "{extent:?}: {name}");
            let file = cx.debug_bounds(selector).unwrap();
            assert!(details.contains(&file.center()), "{extent:?}: {file:?}");
        }
        assert!(cx.update(|w, c| {
            studio
                .read(c)
                .run_list
                .as_ref()
                .unwrap()
                .focus
                .details
                .is_focused(w)
        }));
        cx.simulate_keystrokes("escape");
        settle(cx);
        assert_eq!(chosen(&studio, cx), 0);
        assert!(cx.update(|w, c| {
            studio
                .read(c)
                .run_list
                .as_ref()
                .unwrap()
                .focus
                .list
                .is_focused(w)
        }));
        assert_eq!(cx.debug_bounds("designer-scroll"), Some(canvas));
        // The reason of a failed run is there at every size, even if the list
        // must scroll to bring the second row into view.
        cx.simulate_keystrokes("down");
        look(&studio, cx);
        assert_eq!(chosen(&studio, cx), 1);
        let rows = inside(cx, "run-list");
        let next = cx
            .debug_bounds("run-list-row-1")
            .unwrap_or_else(|| panic!("second run at {extent:?}"));
        assert!(
            rows.contains(&next.center()),
            "{extent:?}: {rows:?} / {next:?}"
        );
        assert!(says(cx, "A table does not have a column"), "{extent:?}");
        inside(cx, "run-list-why");
        if extent == (420., 400.) {
            press(cx, "run-list-details");
            assert!(says(cx, "A table does not have a column"));
            press(cx, "run-details-back");
            assert_eq!(chosen(&studio, cx), 1);
        }
        // In the smallest window the reason takes the room of a row.
        cx.simulate_keystrokes("up");
        settle(cx);
        inside(cx, "run-list-row-0");
        // Only what is in sight is drawn.
        assert!(cx.debug_bounds("run-list-row-59").is_none());
        storage(cx);
        press(cx, "run-list-clear");
        inside(cx, "run-list-question");
        inside(cx, "run-list-remove");
        inside(cx, "run-list-remain");
        press(cx, "run-list-remain");
        assert!(cx.debug_bounds("run-list-question").is_none());
        if low {
            press(cx, "run-list-settings-back");
        }
        inside(cx, "run-list-row-0");
    }
}

#[gpui::test]
fn the_run_files_can_be_read_with_the_keyboard_in_a_tiny_dock(app: &mut TestAppContext) {
    let mut earlier = run(FLOW, HOUR, End::Finished);
    earlier.files = Files::of(
        [
            "orders.csv",
            "customers.csv",
            "products.csv",
            "warehouses.csv",
            "returns.csv",
            "invoices.csv",
            "payments.csv",
            "shipments.csv",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
        false,
    );
    let (studio, _kept, cx) = listed(app, (352., 320.), vec![earlier]);
    open(&studio, cx);
    let details_button = cx.debug_bounds("run-list-details").unwrap();
    let dock = cx.debug_bounds("results-earlier").unwrap();
    assert_eq!(dock.intersect(&details_button), details_button);
    cx.simulate_keystrokes("tab enter");
    settle(cx);
    let details = cx.debug_bounds("run-details").unwrap();
    assert!(says(cx, "orders.csv") && says(cx, "customers.csv"));
    cx.simulate_keystrokes("end");
    settle(cx);
    settle(cx);
    // End shows the end, which is what the run made. The last file stands right
    // above that, one page up.
    let made = cx.debug_bounds("run-details-made").unwrap();
    assert!(details.contains(&made.center()), "{made:?} {details:?}");
    cx.simulate_keystrokes("pageup");
    settle(cx);
    let last_file = cx.debug_bounds("run-details-file-7").unwrap();
    assert!(
        details.contains(&last_file.center()),
        "{last_file:?} {details:?}"
    );
    cx.simulate_keystrokes("shift-tab enter");
    settle(cx);
    assert!(cx.debug_bounds("run-list-details").is_some());
}

#[test]
fn a_time_reads_as_people_say_it() {
    let zone = TimeZone::fixed(jiff::tz::offset(7));
    let at = |text: &str| SystemTime::from(text.parse::<Timestamp>().unwrap());
    let clock = Clock {
        zone,
        utc: false,
        today: jiff::civil::date(2026, 3, 1),
    };
    let words = |text, locale| {
        let (day, time) = clock.words(at(text), locale);
        format!("{day} {time}")
    };
    use Locale::{En, Vi};
    // 17:30 in UTC is after midnight here.
    assert_eq!(words("2026-02-28T17:30:00Z", En), "Today 12:30 AM");
    assert_eq!(words("2026-02-28T17:30:00Z", Vi), "Hôm nay 00:30");
    assert_eq!(words("2026-02-28T05:05:00Z", En), "Yesterday 12:05 PM");
    assert_eq!(words("2026-02-28T05:05:00Z", Vi), "Hôm qua 12:05");
    assert_eq!(words("2026-02-03T08:14:00Z", En), "Feb 3 3:14 PM");
    assert_eq!(words("2026-02-03T08:14:00Z", Vi), "3/2 15:14");
    assert_eq!(words("2025-12-22T01:14:00Z", En), "Dec 22, 2025 8:14 AM");
    assert_eq!(words("2025-12-22T01:14:00Z", Vi), "22/12/2025 08:14");
    let unknown = Clock {
        zone: TimeZone::UTC,
        utc: true,
        today: clock.today,
    };
    let (_, time) = unknown.words(at("2026-02-03T08:14:00Z"), En);
    assert_eq!(time, "8:14 AM UTC");
}

#[test]
fn a_number_that_is_not_known_is_not_compared() {
    use Locale::{En, Vi};
    assert_eq!(change(Some(5), None, En), None);
    assert_eq!(change(None, Some(5), En), None);
    let words = |now, before| change(Some(now), Some(before), En).unwrap();
    assert_eq!(
        words(1500, 300),
        "1,200 more than the last time it succeeded"
    );
    assert_eq!(words(3, 5), "2 fewer than the last time it succeeded");
    assert_eq!(words(5, 5), "The same as the last time it succeeded");
    assert_eq!(
        change(Some(3), Some(5), Vi).unwrap(),
        "Ít hơn lần thành công trước 2"
    );
}

/// Such a run did not do all of its work, so nobody should take it for a good
/// one, and the next run is not compared with it.
#[gpui::test]
fn a_run_that_went_on_after_an_error_is_a_problem_in_the_list(app: &mut TestAppContext) {
    let runs = vec![
        run(FLOW, HOUR * 50, End::Finished),
        run(FLOW, HOUR * 26, End::FinishedAfterErrors),
        run(FLOW, HOUR * 25, End::Finished),
    ];
    let (studio, _kept, cx) = listed(app, (1440., 900.), runs);
    open(&studio, cx);
    assert!(says(cx, "All 3") && says(cx, "Problems 1"));
    assert!(says(cx, "Succeeded, went on after an error"));
    assert!(says(cx, "25 fewer than the last time it succeeded"));
    press(cx, "run-list-problems");
    assert!(cx.debug_bounds("run-list-row-0").is_some());
    assert!(cx.debug_bounds("run-list-row-1").is_none());
}

#[gpui::test]
fn two_files_with_one_name_have_separate_runs(app: &mut TestAppContext) {
    let (studio, kept, cx) = listed(app, (1440., 900.), vec![]);
    studio.update_in(cx, |s, w, c| {
        let log = s.run_log.clone().unwrap();
        let mut other = run(FLOW, HOUR, End::Finished);
        other.files = Files::of(vec!["only-in-first-workflow.csv".into()], false);
        log.record(other);
        assert!(log.flush(Duration::from_secs(10)));

        let other_dir = kept.path().join("other-folder");
        std::fs::create_dir(&other_dir).unwrap();
        let doc = WorkflowDocument::with_variables(
            Id::new("distinct-workflow").unwrap(),
            0,
            vec![],
            vec![],
        )
        .unwrap();
        let draft = WorkflowDraft::new(FLOW, EditorSession::new(doc));
        s.replace_document(Document::Editable(Box::new(Draft::new(draft))), "", w, c);
        s.document
            .editable_mut()
            .unwrap()
            .save_as(&other_dir.join(format!("{FLOW}.lwflow")))
            .unwrap();
    });
    open(&studio, cx);
    let other_file = says(cx, "only-in-first-workflow.csv");
    assert!(
        cx.debug_bounds("run-list-row-0").is_none(),
        "the second workflow shows the first one's row, including its filename: {other_file}"
    );
}

/// An entry from before the list kept the ID, and one of a workflow that has an
/// ID like many others: the list shows them and says how it found them.
#[gpui::test]
fn a_run_that_is_found_only_by_its_name_says_so(app: &mut TestAppContext) {
    let older = |ago, flow: Option<&str>| Run {
        flow: flow.map(|id| Id::new(id).unwrap()),
        place: flow.map(|_| HERE),
        ..run(FLOW, HOUR * ago, End::Finished)
    };
    let runs = vec![older(1, Some("flow")), older(2, None)];
    let (studio, _kept, cx) = listed(app, (1440., 900.), runs);
    open(&studio, cx);
    assert!(cx.debug_bounds("run-list-by-name-0").is_none());
    let row = cx.debug_bounds("run-list-row-1").unwrap();
    let mark = cx.debug_bounds("run-list-by-name-1").unwrap();
    assert_eq!(row.intersect(&mark), mark);
    assert!(says(cx, Locale::En.label(ONLY_BY_NAME)));
    press(cx, "run-list-row-0");
    press(cx, "run-list-details");
    assert!(cx.debug_bounds("run-details-by-name").is_none());
    press(cx, "run-details-back");
    press(cx, "run-list-row-1");
    press(cx, "run-list-details");
    assert!(cx.debug_bounds("run-details-by-name").is_some());
}

/// A copy has the name and the ID of its original. Its list shows the runs of
/// both, says which are not certain, and compares only certain ones.
#[gpui::test]
fn the_runs_of_a_copied_file_are_marked_and_measure_nothing(app: &mut TestAppContext) {
    let runs = vec![
        run(FLOW, HOUR * 9, End::Finished),
        run(FLOW, HOUR * 5, End::Finished),
    ];
    let (studio, kept, cx) = listed(app, (1440., 900.), runs);
    open(&studio, cx);
    assert!(says(cx, "4 fewer than the last time it succeeded"));
    assert!(cx.debug_bounds("run-list-by-name-0").is_none());
    let copy = kept.path().join("B").join(format!("{FLOW}.lwflow"));
    std::fs::create_dir(copy.parent().unwrap()).unwrap();
    std::fs::copy(kept.path().join(format!("{FLOW}.lwflow")), &copy).unwrap();
    let show = |file: &std::path::Path, cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, c| {
            let opened = lensweft_editor::workflow::open(file).unwrap();
            let OpenedWorkflow::Editable(draft) = opened else {
                panic!("a copy that cannot be edited")
            };
            s.replace_document(Document::Editable(Box::new(Draft::new(draft))), "", w, c);
        });
        open(&studio, cx);
        look(&studio, cx);
    };
    show(&copy, cx);
    let by_name = |cx: &mut VisualTestContext| {
        [
            "run-list-by-name-0",
            "run-list-by-name-1",
            "run-list-by-name-2",
        ]
        .map(|id| cx.debug_bounds(id).is_some())
    };
    assert_eq!(by_name(cx), [true, true, false]);
    assert!(
        !says(cx, "than the last time it succeeded"),
        "two of a file"
    );
    // Its own run comes, with nothing certain before it.
    studio.update(cx, |s, _| {
        let mut own = run(FLOW, HOUR, End::Finished);
        let path = s.document.path().unwrap();
        own.place = Some(run_log::place_of(own.flow.as_ref().unwrap(), path));
        s.run_log.as_ref().unwrap().record(own);
    });
    look(&studio, cx);
    assert_eq!(by_name(cx), [false, true, true]);
    cx.simulate_keystrokes("home");
    settle(cx);
    assert!(
        !says(cx, "than the last time it succeeded"),
        "of another file"
    );
    // A file that was moved and got another name keeps its runs, with the mark.
    let moved = kept.path().join("B").join("Orders of May.lwflow");
    std::fs::rename(&copy, &moved).unwrap();
    show(&moved, cx);
    assert_eq!(by_name(cx), [true; 3]);
}

#[test]
fn a_new_workflow_has_an_id_of_its_own() {
    use onboarding::Example;
    let id = |one: Example| one.draft().unwrap().editor().document().id().clone();
    let (first, second) = (id(Example::Blank), id(Example::Blank));
    assert_ne!(first, second);
}

#[gpui::test]
fn earlier_runs_keeps_keyboard_and_status_while_running_or_lost(app: &mut TestAppContext) {
    let (studio, _kept, cx) = listed(app, (1366., 720.), vec![]);
    replace_with_log(&studio, cx);
    settle(cx);
    press(cx, "runtime-v1-run");
    wait_for_log_report(&studio, cx);
    cx.executor().advance_clock(Duration::from_secs(1));
    studio.update_in(cx, |s, w, c| s.run_and_hold(w, c));
    for lost in [false, true] {
        if lost {
            studio.update_in(cx, |s, w, c| s.disconnect_held_run(w, c));
        }
        settle(cx);
        cx.update(|w, c| {
            let menu =
                studio.read(c).sheet.menus[results::results_menu::SheetMenu::View as usize].clone();
            w.focus(&menu, c);
        });
        cx.simulate_keystrokes("enter");
        settle(cx);
        assert!(cx.debug_bounds("results-tab-earlier").is_some());
        cx.simulate_keystrokes("down down enter");
        settle(cx);
        assert!(studio.read_with(cx, |s, _| s.results.as_ref().unwrap().page
            == results::Page::Earlier));
        settle(cx);
        assert!(cx.debug_bounds("result-page-2").is_some());
        assert!(cx.debug_bounds("run-results-running").is_some());
        for (key, page) in [
            ("right", results::Page::Results),
            ("left", results::Page::Earlier),
            ("right", results::Page::Results),
        ] {
            cx.simulate_keystrokes(key);
            settle(cx);
            assert!(studio.read_with(cx, |s, _| s.results.as_ref().unwrap().page == page));
        }
    }
}
