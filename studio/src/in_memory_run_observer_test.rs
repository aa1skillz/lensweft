#[cfg(test)]
fn trims(count: usize, source: Input) -> Draft {
    let id = |s: &str| Id::new(s).unwrap();
    let mut vars = vec![Variable {
        id: id("result"),
        name: "result".into(),
        ty: Scalar::Text,
        scope: Scope::Output,
    }];
    if let Input::Variable(input) = &source {
        vars.push(Variable {
            id: input.clone(),
            name: "source".into(),
            ty: Scalar::Text,
            scope: Scope::Input,
        });
    }
    let body = (0..count)
        .map(|i| Node::Action {
            id: id(&format!("trim_{i}")),
            action: Action::catalog(
                "text.trim",
                1,
                Bindings {
                    inputs: [("text".into(), source.clone())].into(),
                    outputs: [("text".into(), id("result"))].into(),
                },
            )
            .unwrap(),
        })
        .collect();
    let doc = WorkflowDocument::with_variables(id("observed"), 0, body, vars).unwrap();
    Draft::new(WorkflowDraft::new("Observed", EditorSession::new(doc)))
}

#[cfg(test)]
fn open_setup(
    app: &mut TestAppContext,
    draft: Draft,
    locale: Locale,
    (width, height): (f32, f32),
) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    test.simulate_resize(size(px(width), px(height)));
    test.simulate_accessibility_activation();
    studio.update_in(test, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    test.run_until_parked();
    open_run_setup(&studio, test);
    test.run_until_parked();
    (studio, test)
}

#[cfg(test)]
fn click_on(test: &mut VisualTestContext, selector: &'static str) {
    if selector == "runtime-v1-submit" {
        questions::read_first(test);
    }
    let at = test
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    test.simulate_click(at.center(), Default::default());
    test.run_until_parked();
}

#[cfg(test)]
const OBSERVER_SIZES: [(Locale, (f32, f32)); 3] = [
    (Locale::En, (1440., 900.)),
    (Locale::Vi, (1024., 768.)),
    (Locale::Vi, (640., 430.)),
];

#[gpui::test]
fn the_steps_of_a_run_show_what_it_has_reported(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, bounds) in OBSERVER_SIZES {
        let draft = trims(5, Input::Text("  never listed  ".into()));
        let before = draft.workflow_bytes();
        let (studio, test) = open_setup(app, draft, locale, bounds);
        let (hold, limit) = studio.read_with(test, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            let limit = panel.observation_batch_limit.clone();
            (panel.hold_terminal_delivery.clone(), limit)
        });
        hold.set(true);
        limit.set(0);
        click_on(test, "runtime-v1-submit");
        let tick = |test: &mut VisualTestContext, times: usize| {
            for _ in 0..times {
                test.executor().advance_clock(Duration::from_millis(20));
                test.run_until_parked();
            }
        };
        tick(test, 3);
        assert!(
            test.debug_bounds("run-progress").is_none(),
            "it would blink"
        );
        assert!(test.debug_bounds("toolbar-run-time").is_none());
        // Two steps ended and the third began.
        limit.set(1);
        for _ in 0..20 {
            let seen = studio.read_with(test, |s, _| {
                let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
                active.progress.latest().map(|latest| latest.ordinal)
            });
            if seen == Some(4) {
                break;
            }
            tick(test, 1);
        }
        limit.set(0);
        tick(test, 12);
        let list = test.debug_bounds("run-progress-steps").unwrap();
        let now = test.debug_bounds("run-progress-step-trim_2").unwrap();
        assert!(list.contains(&now.center()));
        let word = |stage: progress::Stage| stage.label(locale);
        test.update(|w, c| {
            let ax = w.debug_a11y_tree_json().unwrap();
            assert!(!ax.contains("never listed"), "no value");
            let title = {
                let s = studio.read(c);
                let draft = s.document.editable().unwrap();
                let node = Id::new("trim_0").unwrap();
                draft
                    .localized_title(draft.node(&node).unwrap(), locale)
                    .to_owned()
            };
            for (number, stage) in [
                (1, progress::Stage::Done),
                (2, progress::Stage::Done),
                (3, progress::Stage::Now),
                (4, progress::Stage::Waiting),
                (5, progress::Stage::Waiting),
            ] {
                let row = format!("{number}. {title}. {}\"", word(stage));
                assert!(ax.contains(&row), "{row}");
            }
        });
        // The clock is the time of this run and nothing is said of the rest.
        test.executor().advance_clock(Duration::from_secs(61));
        test.run_until_parked();
        let time = studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            active.progress.time()
        });
        assert_eq!(time, "1:01");
        if bounds.0 >= 1024. {
            let clock = test.debug_bounds("toolbar-run-time").unwrap();
            let stop = test.debug_bounds("runtime-v1-toolbar-stop").unwrap();
            assert!(clock.right() <= stop.left());
            assert_eq!(
                studio.read_with(test, |s, _| s.toolbar_run_time()),
                Some(time)
            );
        }
        // Escape is no way to lose a run. Nor is a key of the workbench.
        test.simulate_keystrokes("escape delete");
        test.run_until_parked();
        assert!(studio.read_with(test, |s, _| s.in_memory.is_some()));
        limit.set(16);
        hold.set(false);
        wait_for(test, "run-results-status");
        assert!(test.debug_bounds("toolbar-run-time").is_none());
        assert!(test.debug_bounds("run-progress").is_none());
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        studio.read_with(test, |s, _| {
            assert!(s.in_memory.is_none());
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
    }
}

/// The steps of a loop begin again with each item, and a branch that was not
/// taken is not waited for.
#[gpui::test]
fn a_round_of_a_loop_begins_with_none_of_its_steps_done(app: &mut TestAppContext) {
    use progress::{Progress, Stage};
    app.update(crate::ui::init_studio_kit);
    let id = |s: &str| Id::new(s).unwrap();
    let wire = serde_json::json!({"schema_version":1,"workflow_id":"rounds","name":"Rounds",
    "revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},
    "variables":[{"id":"list","name":"List","type":"List","scope":"local"},
        {"id":"item","name":"Item","type":"Text","scope":"local"},
        {"id":"clean","name":"Clean","type":"Text","scope":"local"}],
    "body":[{"id":"split","kind":"action","action":"text.split","version":1,
            "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"a, b"}},
                "delimiter":{"kind":"literal","value":{"type":"Text","value":", "}}},
            "outputs":{"parts":"list"}},
        {"id":"each","kind":"for_each","items":"list","item":"item","body":[
        {"id":"trim","kind":"action","action":"text.trim","version":1,
            "inputs":{"text":{"kind":"variable","id":"item"}},"outputs":{"text":"clean"}},
        {"id":"check","kind":"if","version":2,"condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
            "then":[{"id":"yes","kind":"action","action":"text.trim","version":1,
                "inputs":{"text":{"kind":"variable","id":"item"}},"outputs":{"text":"clean"}}],
            "else":[{"id":"no","kind":"action","action":"text.trim","version":1,
                "inputs":{"text":{"kind":"variable","id":"item"}},"outputs":{"text":"clean"}}]}
    ]}]});
    let wire = serde_json::to_vec(&wire).unwrap();
    let opened = lensweft_editor::workflow::decode(&wire).unwrap();
    let lensweft_editor::workflow::OpenedWorkflow::Editable(document) = opened else {
        panic!("the workflow opens");
    };
    let draft = Draft::new(document);
    let mut progress = app.update(|c| Progress::new(&draft, None, Locale::En, c));
    let mut ordinal = 0;
    let mut say = |progress: &mut Progress, node: &str, phase| {
        progress.observe(StepUpdate {
            workflow_id: id("rounds"),
            revision: 1,
            generation: 1,
            ordinal,
            event: runtime_v1::Event {
                node: id(node),
                phase,
            },
        });
        ordinal += 1;
    };
    let stages = |progress: &Progress| {
        ["each", "trim", "check", "yes", "no"].map(|node| progress.stage(&id(node)).unwrap())
    };
    use Stage::{Done, NotNeeded, Now, Waiting};
    assert_eq!(stages(&progress), [Waiting; 5]);
    say(&mut progress, "each", Phase::Started);
    say(
        &mut progress,
        "each",
        Phase::Iteration {
            number: 1,
            total: 2,
        },
    );
    assert_eq!(stages(&progress), [Now, Waiting, Waiting, Waiting, Waiting]);
    for (node, phase) in [
        ("trim", Phase::Started),
        ("trim", Phase::Completed),
        ("check", Phase::Started),
        ("check", Phase::Selected(lensweft_editor::Branch::Then)),
    ] {
        say(&mut progress, node, phase);
    }
    assert_eq!(stages(&progress), [Now, Done, Now, Waiting, NotNeeded]);
    say(&mut progress, "yes", Phase::Started);
    say(&mut progress, "yes", Phase::Completed);
    say(&mut progress, "check", Phase::Completed);
    assert_eq!(stages(&progress), [Now, Done, Done, Done, NotNeeded]);
    say(
        &mut progress,
        "each",
        Phase::Iteration {
            number: 2,
            total: 2,
        },
    );
    assert_eq!(stages(&progress), [Now, Waiting, Waiting, Waiting, Waiting]);
    say(&mut progress, "each", Phase::Completed);
    assert_eq!(stages(&progress)[0], Done);

    // A list without items: nothing in the loop is waited for.
    let mut progress = app.update(|c| Progress::new(&draft, None, Locale::En, c));
    say(&mut progress, "each", Phase::Started);
    assert!(!progress.ended());
    say(&mut progress, "each", Phase::Completed);
    assert!(progress.ended());
    assert_eq!(
        stages(&progress),
        [Done, NotNeeded, NotNeeded, NotNeeded, NotNeeded]
    );
}

/// A Try begins its steps again with every attempt, and says which way it went.
#[gpui::test]
fn a_try_shows_what_failed_and_what_took_its_place(app: &mut TestAppContext) {
    use progress::{Progress, Stage};
    let id = |id: &str| Id::new(id).unwrap();
    let draft = try_run_draft("a");
    let mut progress = app.update(|c| Progress::new(&draft, None, Locale::En, c));
    let mut ordinal = 0;
    let mut say = |progress: &mut Progress, node: &str, phase| {
        progress.observe(runtime_v1::StepUpdate {
            workflow_id: id("try_run"),
            revision: 0,
            generation: 1,
            ordinal,
            event: runtime_v1::Event {
                node: id(node),
                phase,
            },
        });
        ordinal += 1;
    };
    let stages = |progress: &Progress| {
        ["tried", "risky", "instead"].map(|n| progress.stage(&id(n)).unwrap())
    };
    use Stage::{Done, Failed, NotNeeded, Now, Waiting};
    let (first, second) = (
        Phase::Attempt {
            number: 1,
            total: 2,
        },
        Phase::Attempt {
            number: 2,
            total: 2,
        },
    );
    say(&mut progress, "each", Phase::Started);
    say(
        &mut progress,
        "each",
        Phase::Iteration {
            number: 1,
            total: 2,
        },
    );
    say(&mut progress, "tried", first);
    say(&mut progress, "risky", Phase::Started);
    assert_eq!(stages(&progress), [Now, Now, Waiting]);
    say(&mut progress, "tried", second);
    assert_eq!(stages(&progress), [Now, Waiting, Waiting]);
    say(&mut progress, "risky", Phase::Started);
    say(
        &mut progress,
        "tried",
        Phase::Selected(lensweft_editor::Branch::Catch),
    );
    assert_eq!(stages(&progress), [Now, Failed, Waiting]);
    say(&mut progress, "instead", Phase::Started);
    say(&mut progress, "instead", Phase::Completed);
    say(&mut progress, "tried", Phase::Completed);
    assert_eq!(stages(&progress), [Done, Failed, Done]);
    // The next item begins with a clean list, and this time nothing fails.
    say(
        &mut progress,
        "each",
        Phase::Iteration {
            number: 2,
            total: 2,
        },
    );
    assert_eq!(stages(&progress), [Waiting; 3]);
    say(&mut progress, "tried", first);
    say(&mut progress, "risky", Phase::Started);
    say(&mut progress, "risky", Phase::Completed);
    say(&mut progress, "tried", Phase::Completed);
    assert_eq!(stages(&progress), [Done, Done, NotNeeded]);
}

/// Each control takes the place of the one that was pressed, so the second of
/// two quick presses does nothing.
#[gpui::test]
fn a_second_press_of_a_key_never_lands_on_what_came_in_its_place(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let draft = trims(3, Input::Text("a".into()));
    let (studio, test) = open_setup(app, draft, Locale::En, OBSERVER_SIZES[0].1);
    let hold = studio.read_with(test, |s, _| {
        let panel = s.in_memory.as_ref().unwrap();
        panel.hold_terminal_delivery.clone()
    });
    hold.set(true);
    let press = |test: &mut VisualTestContext| {
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        test.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        test.simulate_event(gpui::KeyUpEvent { keystroke });
        test.run_until_parked();
        test.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
        });
    };
    let state = |s: &Studio, _: &App| {
        let active = s.in_memory.as_ref()?.active.as_ref()?;
        Some(active.requested_stop)
    };
    let wait = |test: &mut VisualTestContext| {
        test.executor().advance_clock(Duration::from_millis(600));
        test.run_until_parked();
    };
    click_on(test, "runtime-v1-submit");
    test.update(|w, c| {
        let stop = studio.read(c).runtime_run_trigger.clone();
        w.focus(&stop, c);
    });
    press(test);
    assert_eq!(studio.read_with(test, state), Some(false), "it was for Run");
    wait(test);
    press(test);
    assert_eq!(studio.read_with(test, state), Some(true));
    press(test);
    assert_eq!(studio.read_with(test, state), Some(true), "it was for Stop");
    wait(test);
    press(test);
    assert_eq!(studio.read_with(test, state), None, "the way out");
}

/// The worker is gone without a report. The way out has the keyboard, and Tab
/// finds nothing that does nothing.
#[gpui::test]
fn a_lost_run_can_be_closed_and_nothing_else(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, bounds) in OBSERVER_SIZES {
        let draft = trims(3, Input::Text("a".into()));
        let (studio, test) = open_setup(app, draft, locale, bounds);
        let (hold, limit) = studio.read_with(test, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            let limit = panel.observation_batch_limit.clone();
            (panel.hold_terminal_delivery.clone(), limit)
        });
        hold.set(true);
        limit.set(1);
        click_on(test, "runtime-v1-submit");
        studio.update_in(test, |s, w, c| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let (receipt, run) = (active.receipt.clone(), active.identity.run);
            assert!(!s.apply_in_memory_observation(&receipt, run, (vec![], 0), (None, true), w, c));
        });
        test.run_until_parked();
        assert!(test.debug_bounds("run-progress").is_some());
        assert!(test.debug_bounds("runtime-v1-toolbar-stop").is_none());
        // Nobody knows what became of the step that ran last.
        let shown = test.update(|w, _| w.debug_a11y_tree_json().unwrap());
        assert!(
            !shown.contains(progress::Stage::Now.label(locale)),
            "{shown}"
        );
        let on_close = |test: &mut VisualTestContext| {
            test.update(|w, c| {
                let panel = studio.read(c).in_memory.as_ref().unwrap();
                panel.back.is_focused(w)
            })
        };
        assert!(on_close(test));
        test.simulate_keystrokes("tab");
        assert!(!on_close(test));
        test.simulate_keystrokes("tab");
        assert!(on_close(test), "the list and the way out, no more");
        // A key that is let go again presses the way out.
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        test.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        test.simulate_event(gpui::KeyUpEvent { keystroke });
        test.run_until_parked();
        assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));
        // Run is back in the place of Stop, and a press meant for Stop is none.
        test.update(|w, c| w.focus(&studio.read(c).runtime_run_trigger.clone(), c));
        test.simulate_keystrokes("enter");
        test.run_until_parked();
        assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));
    }
}

/// A key that is held repeats. It asks for Stop once, and that is all.
#[gpui::test]
fn a_held_key_on_stop_does_not_leave_the_run(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for key in ["enter", "space"] {
        let draft = trims(3, Input::Text("a".into()));
        let (studio, test) = open_setup(app, draft, Locale::En, (1440., 900.));
        let hold = studio.read_with(test, |s, _| {
            s.in_memory.as_ref().unwrap().hold_terminal_delivery.clone()
        });
        hold.set(true);
        click_on(test, "runtime-v1-submit");
        // A press right after Run is still the one for Run.
        test.executor().advance_clock(Duration::from_millis(600));
        test.run_until_parked();
        let press = |test: &mut VisualTestContext, is_held| {
            test.simulate_event(KeyDownEvent {
                keystroke: gpui::Keystroke::parse(key).unwrap(),
                is_held,
                prefer_character_input: false,
            });
            test.run_until_parked();
        };
        press(test, false);
        for _ in 0..4 {
            press(test, true);
        }
        test.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
        });
        test.run_until_parked();
        studio.read_with(test, |s, _| {
            let panel = s.in_memory.as_ref().expect("the run goes on to its end");
            assert_eq!(panel.execution_status(s), Some(ExecutionStatus::Stopping));
        });
        hold.set(false);
        wait_for(test, "run-results-status");
    }
}

/// The real worker is held inside the run, after its sixth event. The user
/// has seen only a part of those events when Stop is pressed.
#[gpui::test]
fn stop_in_the_middle_of_a_run_wins_over_late_observations(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, bounds) in OBSERVER_SIZES {
        let draft = trims(5, Input::Text("  unpublished  ".into()));
        let before = draft.workflow_bytes();
        let (studio, test) = open_setup(app, draft, locale, bounds);
        let (reached, worker_reached) = mpsc::channel();
        let (resume, worker_resume) = mpsc::channel();
        let limit = studio.read_with(test, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            *panel.worker_pause.borrow_mut() = Some(progress::WorkerPause {
                after: 5,
                reached,
                resume: worker_resume,
            });
            panel.observation_batch_limit.clone()
        });
        // Deliver nothing yet, although the worker reports six events.
        limit.set(0);
        click_on(test, "runtime-v1-submit");
        worker_reached
            .recv_timeout(Duration::from_secs(30))
            .expect("the worker reached its sixth event");
        limit.set(1);
        test.executor().advance_clock(Duration::from_millis(20));
        test.run_until_parked();
        limit.set(0);
        let state = |s: &Studio, _: &App| {
            let panel = s.in_memory.as_ref().unwrap();
            let active = panel.active.as_ref().unwrap();
            (
                panel.execution_status(s).unwrap(),
                active.progress.latest().map(|update| update.ordinal),
            )
        };
        assert_eq!(
            studio.read_with(test, state),
            (ExecutionStatus::Running, Some(0))
        );
        // Stop has its key from the list of steps too.
        test.update(|w, c| {
            let list = studio.read(c).progress_list_focus();
            w.focus(&list, c);
        });
        test.simulate_keystrokes("shift-f5");
        test.run_until_parked();
        assert_eq!(
            studio.read_with(test, state),
            (ExecutionStatus::Stopping, Some(0))
        );
        // Five late events arrive after Stop. They are listed, nothing more.
        limit.set(16);
        for _ in 0..4 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
        }
        assert_eq!(
            studio.read_with(test, state),
            (ExecutionStatus::Stopping, Some(5))
        );
        // Stop makes the way out visible at once.
        assert!(test.debug_bounds("runtime-v1-back").is_some());
        assert!(test.debug_bounds("run-results-status").is_none());
        resume.send(()).expect("the worker still waits");
        // The worker is a real thread here: give it real time to report.
        for _ in 0..3_000 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
            if test.debug_bounds("run-results-status").is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(test.debug_bounds("run-results-status").is_some());
        test.update(|w, c| {
            let s = studio.read(c);
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Stopped);
            // Two steps completed and the third never got a further event.
            assert_eq!(report.events.len(), 6);
            assert!(report.outputs.is_empty());
            assert!(!w.debug_a11y_tree_json().unwrap().contains("unpublished"));
        });
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        studio.read_with(test, |s, _| {
            assert!(s.in_memory.is_none());
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
    }
}

#[gpui::test]
fn a_late_worker_never_publishes_into_a_newer_visit(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, bounds) in OBSERVER_SIZES {
        let source = Input::Variable(Id::new("source").unwrap());
        let (studio, test) = open_setup(app, trims(3, source), locale, bounds);
        let (reached, worker_reached) = mpsc::channel();
        let (resume, worker_resume) = mpsc::channel();
        studio.read_with(test, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            *panel.worker_pause.borrow_mut() = Some(progress::WorkerPause {
                after: 1,
                reached,
                resume: worker_resume,
            });
        });
        test.simulate_input("retired_value");
        click_on(test, "runtime-v1-submit");
        worker_reached
            .recv_timeout(Duration::from_secs(30))
            .expect("the first worker is inside its run");
        let old = studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            active.identity
        });
        // Stop that run, go without its report, and start the same workflow again.
        test.simulate_keystrokes("shift-f5");
        test.run_until_parked();
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));
        // Run has taken the place of the way out, so it waits for a moment.
        test.executor().advance_clock(Duration::from_millis(700));
        test.simulate_keystrokes("ctrl-f5");
        test.run_until_parked();
        let hold = studio.read_with(test, |s, _| {
            s.in_memory.as_ref().unwrap().hold_terminal_delivery.clone()
        });
        hold.set(true);
        test.simulate_input("fresh_value");
        click_on(test, "runtime-v1-submit");
        // The first worker finishes while the second visit is still open.
        resume.send(()).expect("the first worker still waits");
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(1));
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
        }
        let fresh = studio.read_with(test, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            assert!(!active.disconnected && s.last_report().is_none());
            let latest = active.progress.latest().unwrap();
            assert_eq!(latest.generation, active.identity.run.get());
            active.identity
        });
        assert!(old.run < fresh.run && old.revision == fresh.revision);
        hold.set(false);
        wait_for(test, "run-results-status");
        test.update(|w, c| {
            let ax = w.debug_a11y_tree_json().unwrap();
            assert!(ax.contains("fresh_value") && !ax.contains("retired_value"));
            let s = studio.read(c);
            let report = s.last_report().unwrap();
            assert_eq!(report.generation, fresh.run.get());
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
        });
    }
}

#[gpui::test]
fn progress_fits_three_rows_and_scrolls_thirty_by_keyboard(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for count in [3, 30] {
        let draft = trims(count, Input::Text("sample".into()));
        let (studio, test) = open_setup(app, draft, Locale::En, (1440., 900.));
        let hold = studio.read_with(test, |s, _| {
            s.in_memory.as_ref().unwrap().hold_terminal_delivery.clone()
        });
        hold.set(true);
        click_on(test, "runtime-v1-submit");
        test.executor().advance_clock(Duration::from_millis(600));
        loop_draw(test);
        let list = test.debug_bounds("run-progress-steps").unwrap();
        let panel = test.debug_bounds("run-progress").unwrap();
        assert!(test.debug_bounds("toolbar-run-time").is_some());
        assert!(test.debug_bounds("run-progress-time").is_none());
        assert!(test.debug_bounds("runtime-v1-toolbar-stop").is_some());
        if count == 3 {
            assert!(panel.size.height <= px(210.), "{panel:?}");
            assert!(
                list.contains(
                    &test
                        .debug_bounds("run-progress-step-trim_2")
                        .unwrap()
                        .center()
                )
            );
        } else {
            assert!(list.size.height < px(30. * metrics::ROW_COMPACT));
            test.update(|w, c| {
                let focus = studio.read(c).progress_list_focus();
                w.focus(&focus, c);
            });
            for (key, row) in [
                ("home", "run-progress-step-trim_0"),
                ("end", "run-progress-step-trim_29"),
            ] {
                test.simulate_keystrokes(key);
                loop_draw(test);
                loop_draw(test);
                let target = test.debug_bounds(row).unwrap();
                assert!(list.contains(&target.center()), "{row} {target:?} {list:?}");
            }
        }
        hold.set(false);
        wait_for(test, "run-results-status");
    }
}

#[gpui::test]
fn leaving_without_python_still_records_stopped(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, test) = open_setup(
        app,
        trims(1, Input::Text("test".into())),
        Locale::En,
        (1440., 900.),
    );
    let dir = tempfile::tempdir().unwrap();
    let log = Rc::new(crate::run_log::Keeper::open(dir.path().into()));
    studio.update(test, |s, _| {
        s.run_log = Some(log.clone());
        s.in_memory
            .as_ref()
            .unwrap()
            .hold_terminal_delivery
            .set(true);
    });
    click_on(test, "runtime-v1-submit");
    test.simulate_keystrokes("shift-f5");
    test.run_until_parked();
    test.simulate_keystrokes("escape");
    test.run_until_parked();
    assert!(log.flush(Duration::from_secs(3)));
    assert!(
        matches!(log.snapshot().runs.as_slice(), [run] if run.end == crate::run_log::End::Stopped && run.pending.is_none())
    );
}
