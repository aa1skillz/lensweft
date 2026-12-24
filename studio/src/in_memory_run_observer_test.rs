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
fn observer_opens_and_closes_during_a_run_and_ends_with_it(app: &mut TestAppContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, bounds) in OBSERVER_SIZES {
        let draft = trims(5, Input::Text("  never listed  ".into()));
        let before = draft.workflow_bytes();
        let (studio, test) = open_setup(app, draft, locale, bounds);
        // Nothing to observe before a run.
        assert!(test.debug_bounds("runtime-v1-observe").is_none());
        let hold = studio.read_with(test, |s, _| {
            s.in_memory.as_ref().unwrap().hold_terminal_delivery.clone()
        });
        hold.set(true);
        click_on(test, "runtime-v1-submit");
        assert!(test.debug_bounds("runtime-v1-observer").is_none());
        for _ in 0..12 {
            test.executor().advance_clock(Duration::from_millis(20));
            test.run_until_parked();
        }
        if locale == Locale::En {
            click_on(test, "runtime-v1-observe");
        } else {
            // Stop has the focus; the observer follows in the Tab order.
            for _ in 0..8 {
                if test.update(|w, c| {
                    let panel = studio.read(c).in_memory.as_ref().unwrap();
                    panel.observe.is_focused(w)
                }) {
                    break;
                }
                test.simulate_keystrokes("tab");
                test.run_until_parked();
            }
            test.simulate_keystrokes("space");
            test.run_until_parked();
        }
        // The last six of ten events, newest first and inside the dock.
        let newest = test.debug_bounds("runtime-v1-observed-10").unwrap();
        let aperture = test.debug_bounds("runtime-v1-setup-aperture").unwrap();
        assert!(aperture.contains(&newest.center()));
        assert!(newest.top() < test.debug_bounds("runtime-v1-observed-5").unwrap().top());
        assert!(test.debug_bounds("runtime-v1-observed-4").is_none());
        test.update(|w, c| {
            let ax = w.debug_a11y_tree_json().unwrap();
            assert!(ax.contains("trim_4") && !ax.contains("never listed"));
            let panel = studio.read(c).in_memory.as_ref().unwrap();
            assert!(!panel.active.as_ref().unwrap().missed_events);
            assert!(panel.observe.is_focused(w));
        });
        // Close and reopen by keyboard. The run goes on.
        test.simulate_keystrokes("enter");
        test.run_until_parked();
        assert!(test.debug_bounds("runtime-v1-observer").is_none());
        test.simulate_keystrokes("enter");
        test.run_until_parked();
        assert!(test.debug_bounds("runtime-v1-observer").is_some());
        hold.set(false);
        wait_for(test, "run-results-status");
        assert!(test.debug_bounds("runtime-v1-observer").is_none());
        assert!(test.debug_bounds("runtime-v1-observe").is_none());
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        studio.read_with(test, |s, _| {
            assert!(s.in_memory.is_none());
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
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
            *panel.worker_pause.borrow_mut() = Some(observer::WorkerPause {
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
        click_on(test, "runtime-v1-observe");
        let state = |s: &Studio, _: &App| {
            let panel = s.in_memory.as_ref().unwrap();
            let active = panel.active.as_ref().unwrap();
            (
                panel.execution_status(s).unwrap(),
                active.latest().map(|update| update.ordinal),
            )
        };
        assert_eq!(
            studio.read_with(test, state),
            (ExecutionStatus::Running, Some(0))
        );
        // Stop has its key from the head of the dock too, also where the dock
        // goes over the whole width.
        test.update(|w, c| {
            let toggle = studio.read(c).in_memory.as_ref().unwrap();
            w.focus(&toggle.dock_toggle.clone(), c);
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
        assert!(test.debug_bounds("runtime-v1-observed-6").is_some());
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
            *panel.worker_pause.borrow_mut() = Some(observer::WorkerPause {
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
        // Leave that run and start the same workflow again.
        test.simulate_keystrokes("escape");
        test.run_until_parked();
        assert!(studio.read_with(test, |s, _| s.in_memory.is_none()));
        test.simulate_keystrokes("ctrl-f5");
        test.run_until_parked();
        let hold = studio.read_with(test, |s, _| {
            s.in_memory.as_ref().unwrap().hold_terminal_delivery.clone()
        });
        hold.set(true);
        test.simulate_input("fresh_value");
        click_on(test, "runtime-v1-submit");
        click_on(test, "runtime-v1-observe");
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
            assert!(
                active
                    .observed
                    .iter()
                    .all(|update| update.generation == active.identity.run.get())
            );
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
