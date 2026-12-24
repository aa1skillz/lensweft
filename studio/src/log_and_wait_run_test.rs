// How a run shows a wait, a log and a business exception. Included by the
// in_memory_run tests.
mod log_and_wait {
    use super::*;
    use serde_json::{Value as Wire, json};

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

    fn mount(
        app: &mut TestAppContext,
        body: Wire,
        locale: Locale,
        extent: (f32, f32),
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        let draft = review3_editable(&json!({
            "schema_version":1,"workflow_id":"log_and_wait","name":"Synthetic","revision":1,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[],"body":body
        }));
        loop_mount(app, draft, locale, extent)
    }

    /// On a bar that also holds the window buttons, and in a window too low for
    /// that bar.
    fn stop_stays_beside_our_own_window_buttons(
        studio: &Entity<Studio>,
        cx: &mut VisualTestContext,
        extent: (f32, f32),
    ) {
        studio.update(cx, |s, _| s.own_frame = true);
        for (width, height) in [(1440., 900.), (640., 430.), (640., 400.), (640., 320.)] {
            cx.simulate_resize(size(px(width), px(height)));
            loop_draw(cx);
            loop_draw(cx);
            let at = format!("{width}x{height}");
            let buttons = cx.debug_bounds("window-buttons").expect("window buttons");
            assert_eq!((buttons.top(), buttons.right()), (px(0.), px(width)), "{at}");
            assert_eq!(cx.debug_bounds("window-strip").is_some(), height < 430., "{at}");
            let stop = ["runtime-v1-toolbar-stop", "run-dock-stop", "runtime-v1-submit"]
                .into_iter()
                .find_map(|id| cx.debug_bounds(id))
                .unwrap_or_else(|| panic!("{at}: no Stop"));
            assert!(stop.bottom() <= px(height) && !stop.intersects(&buttons), "{at}: {stop:?}");
            assert!(stop.right() + px(12.) <= buttons.left() || stop.top() >= buttons.bottom());
        }
        studio.update(cx, |s, _| s.own_frame = false);
        cx.simulate_resize(size(px(extent.0), px(extent.1)));
        loop_draw(cx);
    }

    #[gpui::test]
    fn a_long_wait_shows_its_time_left_and_a_stop_keeps_the_log(app: &mut TestAppContext) {
        for (locale, extent, waiting, left) in [
            (Locale::En, (1440., 900.), "Waiting", " min "),
            (Locale::Vi, (640., 430.), "Đang chờ", " phút "),
        ] {
            let body = json!([
                log("say", "before"),
                wait("hold", 3_600_000),
                log("after", "never")
            ]);
            let (studio, cx) = mount(app, body, locale, extent);
            open_run_setup(&studio, cx);
            loop_draw(cx);
            // Holding the first event puts the worker on its own thread.
            let (reached, worker_reached) = mpsc::channel();
            let (resume, worker_resume) = mpsc::channel();
            studio.read_with(cx, |s, _| {
                *s.in_memory.as_ref().unwrap().worker_pause.borrow_mut() =
                    Some(observer::WorkerPause {
                        after: 0,
                        reached,
                        resume: worker_resume,
                    });
            });
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            let patience = Duration::from_secs(10);
            worker_reached.recv_timeout(patience).unwrap();
            resume.send(()).unwrap();
            let status = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
                studio.read_with(cx, |s, _| {
                    s.in_memory.as_ref().unwrap().execution_status(s).unwrap()
                })
            };
            let started = Instant::now();
            while status(&studio, cx) != ExecutionStatus::Waiting {
                assert!(started.elapsed() < patience, "the run never waited");
                std::thread::sleep(Duration::from_millis(5));
                cx.executor().advance_clock(Duration::from_millis(20));
                loop_draw(cx);
            }
            assert!(cx.debug_bounds("runtime-v1-time-left").is_some());
            let shown = studio.read_with(cx, |s, _| {
                s.in_memory.as_ref().unwrap().time_left(s).unwrap()
            });
            assert!(shown.contains(left), "{shown}");
            let tree = loop_tree(cx);
            assert!(tree.contains(waiting) && tree.contains(&shown), "{shown}");

            stop_stays_beside_our_own_window_buttons(&studio, cx, extent);

            studio.update_in(cx, |s, w, c| s.stop_in_memory(w, c));
            assert_eq!(status(&studio, cx), ExecutionStatus::Stopping);
            assert_eq!(
                worker_reached.recv_timeout(patience),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            loop_finish(cx);
            assert_eq!(status(&studio, cx), ExecutionStatus::Stopped);
            assert!(cx.debug_bounds("runtime-v1-time-left").is_none());
            assert!(cx.debug_bounds("run-results-log").is_some());
            assert!(cx.debug_bounds("run-log-entry-1").is_some());
            assert!(cx.debug_bounds("run-log-entry-2").is_none());
        }
    }

    #[gpui::test]
    fn waits_of_a_day_are_refused_with_a_way_out(app: &mut TestAppContext) {
        let body = json!([log("say", "never"), wait("day", 86_400_000)]);
        let (studio, cx) = mount(app, body, Locale::En, (1440., 900.));
        cx.simulate_keystrokes("ctrl-f5");
        loop_finish(cx);
        studio.read_with(cx, |s, _| {
            let panel = s.in_memory.as_ref().unwrap();
            let report = panel.active.as_ref().unwrap().report.as_ref().unwrap();
            assert_eq!(
                report.terminal,
                runtime_v1::Terminal::Rejected(runtime_v1::Failure::WaitsTooLong)
            );
            assert_eq!(report.rejected_node, Some(Id::new("day").unwrap()));
        });
        assert!(cx.debug_bounds("run-results-remediation").is_some());
        assert!(loop_tree(cx).contains("Shorten or remove a Wait step."));
    }

    #[gpui::test]
    fn a_business_exception_has_its_own_name_in_every_place(app: &mut TestAppContext) {
        for (locale, ended, failed) in [
            (Locale::En, "Ended: business exception", "Failed"),
            (Locale::Vi, "Kết thúc: ngoại lệ nghiệp vụ", "Thất bại"),
        ] {
            let inputs = json!({"code":text("NO_INVOICE"),"message":text("Ask the supplier")});
            let raise = step("raise", "queue.raise_business", 1, inputs);
            let (studio, cx) = mount(app, json!([raise]), locale, (1440., 900.));
            cx.simulate_keystrokes("ctrl-f5");
            loop_finish(cx);
            studio.read_with(cx, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                assert_eq!(
                    panel.execution_status(s),
                    Some(ExecutionStatus::BusinessException)
                );
                let summary = panel.active.as_ref().unwrap().summary.as_ref().unwrap();
                assert_eq!(
                    summary.terminal_mark(&Id::new("raise").unwrap()),
                    Some(run_summary::TerminalMark::Raised)
                );
            });
            let tree = loop_tree(cx);
            let reason = match locale {
                Locale::En => "Business exception · NO_INVOICE · Ask the supplier",
                Locale::Vi => "Ngoại lệ nghiệp vụ · NO_INVOICE · Ask the supplier",
            };
            assert!(tree.contains(ended) && tree.contains(reason));
            studio.update_in(cx, |s, w, c| {
                let controls = &s.in_memory.as_ref().unwrap().controls;
                w.focus(controls.tab_focus(run_results::NativeTab::Summary), c);
            });
            cx.simulate_keystrokes("end");
            loop_draw(cx);
            assert!(cx.debug_bounds("run-history-attempt-1").is_some());
            let tree = loop_tree(cx);
            assert!(tree.contains(&format!("1 · {ended}")), "History");
            assert!(!tree.contains(failed), "{failed}");
        }
    }

    #[gpui::test]
    fn a_long_log_message_opens_in_full_and_gives_the_focus_back(app: &mut TestAppContext) {
        let long = format!("L1_FIRST {}L1_LAST", "Đơn hàng số 2026 ".repeat(200));
        let raise = step(
            "raise",
            "queue.raise_business",
            1,
            json!({"code":text("STOP")}),
        );
        for tab in ["", "right right"] {
            let body = json!([log("short", "brief"), log("long", &long), raise.clone()]);
            let (studio, cx) = mount(app, body, Locale::En, (640., 430.));
            cx.simulate_keystrokes("ctrl-f5");
            loop_finish(cx);
            studio.update_in(cx, |s, w, c| {
                let controls = &s.in_memory.as_ref().unwrap().controls;
                w.focus(controls.tab_focus(run_results::NativeTab::Summary), c);
            });
            if !tab.is_empty() {
                cx.simulate_keystrokes(tab);
            }
            loop_draw(cx);
            assert!(cx.debug_bounds("run-log-read-1").is_none());
            let offer = studio.read_with(cx, |s, _| {
                s.in_memory.as_ref().unwrap().controls.placed()[0]
                    .focus
                    .clone()
            });
            for _ in 0..16 {
                if cx.update(|w, _| offer.is_focused(w)) {
                    break;
                }
                cx.simulate_keystrokes("tab");
                loop_draw(cx);
            }
            assert!(cx.update(|w, _| offer.is_focused(w)), "Tab reaches it");
            let at = cx.debug_bounds("run-log-read-2").unwrap();
            let view = cx.debug_bounds("run-results-reading").unwrap();
            assert!(view.contains(&at.center()), "{at:?} outside {view:?}");

            cx.simulate_keystrokes("enter");
            loop_draw(cx);
            assert!(cx.debug_bounds("run-reader-page").is_some());
            let (_, pages) = studio.read_with(cx, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                panel.controls.reader_position().unwrap()
            });
            assert!(pages > 1);
            for _ in 1..pages {
                // Reading keeps the focus, so Right turns each page.
                cx.simulate_keystrokes("right");
                loop_draw(cx);
            }
            studio.read_with(cx, |s, _| {
                let panel = s.in_memory.as_ref().unwrap();
                assert_eq!(panel.controls.reader_position(), Some((pages - 1, pages)));
            });
            cx.simulate_keystrokes("escape");
            loop_draw(cx);
            assert!(cx.debug_bounds("run-reader-page").is_none());
            assert!(cx.update(|w, _| offer.is_focused(w)));
        }
    }
}
