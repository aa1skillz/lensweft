// Independent review of Log, Wait and business exceptions as the user meets
// them: started, stopped and read in Studio. Included by the in_memory_run tests.
mod review_l1 {
    use super::*;
    use serde_json::{Value as Wire, json};
    use std::time::Instant;

    fn text(value: &str) -> Wire {
        json!({"kind":"literal","value":{"type":"Text","value":value}})
    }

    fn step(id: &str, action: &str, version: u32, inputs: Wire) -> Wire {
        json!({"id":id,"kind":"action","action":action,"version":version,
            "inputs":inputs,"outputs":{}})
    }

    fn log(id: &str, message: &str) -> Wire {
        step(id, "system.log", 1, json!({"message":text(message)}))
    }

    fn wait(id: &str, millis: u32) -> Wire {
        let duration = json!({"kind":"literal","value":{"type":"Duration","value":millis}});
        step(id, "system.wait", 2, json!({"duration":duration}))
    }

    fn raise() -> Wire {
        let inputs = json!({"code":text("NO_INVOICE"),"message":text("Ask the supplier")});
        step("raise", "queue.raise_business", 1, inputs)
    }

    fn draft(variables: Wire, body: Wire) -> Draft {
        review3_editable(&json!({
            "schema_version":1,"workflow_id":"review_l1","name":"Synthetic","revision":1,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":variables,"body":body
        }))
    }

    fn run<'a>(
        app: &'a mut TestAppContext,
        body: Wire,
        locale: Locale,
    ) -> (Entity<Studio>, &'a mut VisualTestContext) {
        let (studio, cx) = loop_mount(app, draft(json!([]), body), locale, (1440., 900.));
        cx.simulate_keystrokes("ctrl-f5");
        loop_finish(cx);
        (studio, cx)
    }

    fn terminal(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> runtime_v1::Terminal {
        studio.read_with(cx, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            active.report.as_ref().unwrap().terminal
        })
    }

    /// The form offers seconds, minutes and hours, and the step is marked as one
    /// that runs. Then 3 seconds must work, or be refused before the first step.
    #[gpui::test]
    fn a_wait_of_three_seconds_runs_or_is_refused_before_it_starts(app: &mut TestAppContext) {
        let (studio, cx) = run(
            app,
            json!([log("say", "start"), wait("w", 3_000)]),
            Locale::En,
        );
        let ended = terminal(&studio, cx);
        assert!(
            matches!(
                ended,
                runtime_v1::Terminal::Succeeded | runtime_v1::Terminal::Rejected(_)
            ),
            "WAIT_CANNOT_FINISH: {ended:?}"
        );
    }

    /// Nobody needs a log more than after a run that went wrong.
    #[gpui::test]
    fn the_log_of_a_run_that_did_not_succeed_is_shown_or_said_to_be_hidden(
        app: &mut TestAppContext,
    ) {
        let (studio, cx) = run(app, json!([log("say", "L1_BEFORE"), raise()]), Locale::En);
        studio.read_with(cx, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let entries = &active.report.as_ref().unwrap().log.entries;
            assert_eq!(entries.len(), 1, "control: the run kept the entry");
        });
        let reason = cx.debug_bounds("run-results-business-reason");
        assert!(reason.is_some(), "control: the reason is on screen");
        assert!(
            cx.debug_bounds("run-results-log").is_some(),
            "LOG_LOST: the run has one entry and the results do not mention it"
        );
    }

    #[gpui::test]
    fn a_business_exception_does_not_read_like_a_technical_failure(app: &mut TestAppContext) {
        for (locale, wrong) in [
            (Locale::En, ["Run failed", "Diagnostic details withheld"]),
            (Locale::Vi, ["Chạy thất bại", "Đã ẩn chi tiết chẩn đoán"]),
        ] {
            let (studio, cx) = run(app, json!([raise()]), locale);
            assert_eq!(
                terminal(&studio, cx),
                runtime_v1::Terminal::Failed(runtime_v1::Failure::BusinessException)
            );
            let tree = loop_tree(cx);
            let reason = cx.debug_bounds("run-results-business-reason");
            assert!(reason.is_some(), "control: the reason is on screen");
            let said: Vec<_> = wrong.into_iter().filter(|w| tree.contains(w)).collect();
            assert!(said.is_empty(), "READS_AS_FAILURE: {said:?}");
        }
    }

    /// The text comes from another step, so only the results can hold it. A
    /// literal is also in the tree as the message of the step itself.
    #[gpui::test]
    fn a_screen_reader_gets_the_text_of_a_log_and_what_it_left_out(app: &mut TestAppContext) {
        let variables = json!([{"id":"made","name":"Made","type":"Text","scope":"local"}]);
        let make = json!({"id":"make","kind":"action","action":"text.replace","version":1,
            "inputs":{"text":text("L1_Q"),"from":text("Q"),"to":text("SPOKEN")},
            "outputs":{"text":"made"}});
        let message = json!({"message":{"kind":"variable","id":"made"}});
        let mut body = vec![make];
        body.extend((0..140).map(|n| step(&format!("l{n}"), "system.log", 1, message.clone())));
        let draft = draft(variables, body.into());
        let (studio, cx) = loop_mount(app, draft, Locale::En, (1440., 900.));
        cx.simulate_keystrokes("ctrl-f5");
        loop_finish(cx);
        studio.read_with(cx, |s, _| {
            let active = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let log = &active.report.as_ref().unwrap().log;
            assert_eq!((log.entries.len(), log.omitted), (128, 12));
            assert_eq!(log.entries[0].text, "L1_SPOKEN");
        });
        let entry = cx.debug_bounds("run-log-entry-1");
        assert!(entry.is_some(), "control: the entry is on screen");
        let tree = loop_tree(cx);
        let missing: Vec<_> = ["L1_SPOKEN", "Additional entries omitted"]
            .into_iter()
            .filter(|words| !tree.contains(words))
            .collect();
        assert!(missing.is_empty(), "NOT_SPOKEN: {missing:?}");
    }

    /// A worker on its own thread holds in a wait. The sender it owns is dropped
    /// when it ends, so the test sees the true end of the thread.
    fn held(
        app: &mut TestAppContext,
        end: impl FnOnce(Entity<Studio>, &mut VisualTestContext),
    ) -> Duration {
        let body = json!([wait("w", 1_800), log("after", "never")]);
        let (studio, cx) = loop_mount(app, draft(json!([]), body), Locale::En, (1440., 900.));
        open_run_setup(&studio, cx);
        loop_draw(cx);
        let (reached, worker_reached) = mpsc::channel();
        let (resume, worker_resume) = mpsc::channel();
        studio.read_with(cx, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            *panel.worker_pause.borrow_mut() = Some(observer::WorkerPause {
                after: 0,
                reached,
                resume: worker_resume,
            });
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        worker_reached
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        resume.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let drawn = Instant::now();
        loop_draw(cx);
        assert!(
            worker_reached.try_recv() == Err(mpsc::TryRecvError::Empty),
            "control: the worker still waits after a frame of {:?}",
            drawn.elapsed()
        );
        let asked = Instant::now();
        end(studio, cx);
        let ended = worker_reached.recv_timeout(Duration::from_secs(5));
        assert_eq!(ended, Err(mpsc::RecvTimeoutError::Disconnected));
        asked.elapsed()
    }

    #[gpui::test]
    fn stop_and_close_end_a_wait_at_once_while_frames_are_drawn(app: &mut TestAppContext) {
        let stopped = held(app, |studio, cx| {
            studio.update_in(cx, |s, w, c| s.stop_in_memory(w, c));
        });
        let closed = held(app, |studio, cx| {
            studio.update_in(cx, |s, w, c| s.close_in_memory(w, c));
        });
        let window = held(app, |studio, cx| {
            // Only the window may keep Studio alive.
            drop(studio);
            cx.update(|w, _| w.remove_window());
            cx.run_until_parked();
        });
        println!("Stop {stopped:?}, close {closed:?}, window {window:?}");
        for took in [stopped, closed, window] {
            assert!(took < Duration::from_millis(700), "{took:?}");
        }
    }

    /// Properties opens on the field to edit, for a literal and a variable alike.
    #[gpui::test]
    fn a_log_bound_to_a_variable_gets_the_focus_of_properties(app: &mut TestAppContext) {
        let message = json!({"kind":"variable","id":"src"});
        let variables = json!([{"id":"src","name":"Source","type":"Text","scope":"input"}]);
        let mut draft = draft(
            variables,
            json!([step("say", "system.log", 1, json!({"message":message}))]),
        );
        draft.selected = Some(Id::new("say").unwrap());
        let (studio, cx) = loop_mount(app, draft, Locale::En, (1440., 900.));
        assert!(
            cx.debug_bounds("log-message-source").is_some(),
            "control: the source button is on screen"
        );
        studio.update_in(cx, |s, w, c| s.focus_properties_entry(w, c));
        loop_draw(cx);
        cx.update(|w, c| assert!(studio.read(c).file_focus[0].is_focused(w), "FOCUS_LOST"));
    }

    /// The worker is held in the event that ends the wait, then in the next
    /// step, so a late update of the screen has time to show.
    #[gpui::test]
    fn the_screen_stops_waiting_when_the_wait_has_ended(app: &mut TestAppContext) {
        for held_at in [1, 2] {
            let body = json!([wait("w", 1_200), log("after", "done")]);
            let (studio, cx) = loop_mount(app, draft(json!([]), body), Locale::En, (1440., 900.));
            open_run_setup(&studio, cx);
            loop_draw(cx);
            let (reached, worker_reached) = mpsc::channel();
            let (resume, worker_resume) = mpsc::channel();
            studio.read_with(cx, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                *panel.worker_pause.borrow_mut() = Some(observer::WorkerPause {
                    after: held_at,
                    reached,
                    resume: worker_resume,
                });
            });
            cx.simulate_keystrokes("enter");
            let status = |cx: &mut VisualTestContext| {
                cx.executor().advance_clock(Duration::from_millis(20));
                loop_draw(cx);
                studio.read_with(cx, |s, _| {
                    let panel = s.in_memory.as_ref().unwrap();
                    (panel.execution_status(s).unwrap(), panel.time_left(s))
                })
            };
            let mut seen = Vec::new();
            while worker_reached.try_recv().is_err() {
                seen.push(status(cx));
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(
                seen.iter()
                    .any(|(state, left)| { *state == ExecutionStatus::Waiting && left.is_some() }),
                "control: the wait was on screen"
            );
            let (state, left) = status(cx);
            assert!(
                state != ExecutionStatus::Waiting && left.is_none(),
                "STILL_WAITING at {held_at}: {left:?}"
            );
            assert!(cx.debug_bounds("runtime-v1-time-left").is_none());
            assert!(!loop_tree(cx).contains("Waiting ·"));
            resume.send(()).unwrap();
            assert_eq!(
                worker_reached.recv_timeout(Duration::from_secs(5)),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            loop_finish(cx);
            assert_eq!(status(cx), (ExecutionStatus::Succeeded, None));
        }
    }
}
