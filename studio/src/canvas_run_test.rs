mod canvas_run {
    use super::*;

    fn output(name: &str, text: &str) -> Wire {
        let mut v = variable("out", "Text", "output");
        v["name"] = json!(name);
        flow(
            json!([v]),
            json!([step(
                "clean",
                "text.trim",
                json!({"text":typed("Text",text)}),
                json!({"text":"out"})
            )]),
        )
    }
    fn start(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
        studio.update_in(cx, |s, w, c| {
            s.open_in_memory(None, w, c);
            s.start_in_memory(w, c);
        });
    }
    #[gpui::test]
    fn secret_outputs_are_hidden_on_card_and_in_speech(app: &mut TestAppContext) {
        for (name, locale, hidden) in [
            ("password", Locale::En, "Hidden"),
            ("Mật khẩu", Locale::Vi, "Đã ẩn"),
            ("api token", Locale::En, "Hidden"),
        ] {
            let mut wire = output(name, "  private-canary  ");
            wire["variables"]
                .as_array_mut()
                .unwrap()
                .push(variable("raw", "Text", "local"));
            wire["body"][0]["inputs"]["text"] = json!({"kind":"variable","id":"raw"});
            wire["body"].as_array_mut().unwrap().insert(
                0,
                step(
                    "prepare",
                    "text.trim",
                    json!({"text":typed("Text","  private-canary  ")}),
                    json!({"text":"raw"}),
                ),
            );
            let (studio, cx) = mount(app, &wire, locale, false);
            start(&studio, cx);
            assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
            studio.read_with(cx, |s, _| {
                let node = &s.document.editable().unwrap().root().nodes[1];
                assert_eq!(s.results.as_ref().unwrap().answer(locale), hidden);
                assert_eq!(
                    s.canvas_evidence(node).unwrap().row.unwrap(),
                    (name.into(), hidden.into())
                );
            });
            cx.update(|w, _| {
                let tree: Wire = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(!tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["label"]
                        .as_str()
                        .is_some_and(|text| text == "private-canary")
                }));
                let label = tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .filter_map(|node| node["aria"]["label"].as_str())
                    .find(|label| label.contains(&format!("{name} {hidden}")))
                    .expect("spoken card result");
                assert!(!label.contains("private-canary"));
            });
        }
    }
    #[gpui::test]
    fn failed_step_has_a_clock_and_later_steps_never_ran(app: &mut TestAppContext) {
        let wire = flow(
            json!([]),
            json!([
                step(
                    "check",
                    "queue.raise_business",
                    json!({"code":typed("Text","CHECK"),"message":typed("Text","Missing order")}),
                    json!({})
                ),
                step(
                    "ready",
                    "system.log",
                    json!({"message":typed("Text","Order ready")}),
                    json!({})
                )
            ]),
        );
        let (studio, cx) = mount(app, &wire, Locale::En, false);
        start(&studio, cx);
        assert!(matches!(
            terminal(&studio, cx),
            runtime_v1::Terminal::Failed(_)
        ));
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let nodes = &draft.root().nodes;
            assert!(s.canvas_evidence(&nodes[0]).unwrap().time.is_some());
            let skipped = s.canvas_evidence(&nodes[1]).unwrap();
            assert!(skipped.skipped && skipped.time.is_none());
            assert_eq!(skipped.row.unwrap().1, "Not run");
        });
    }

    #[gpui::test]
    fn completed_work_before_a_workflow_stop_is_named(app: &mut TestAppContext) {
        let mut wire = output("depot", "North");
        wire["body"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"stop_here","kind":"stop","version":1}));
        for (locale, caption) in [
            (Locale::En, "Completed before stopping"),
            (Locale::Vi, "Đã hoàn tất trước khi dừng"),
        ] {
            let (studio, cx) = mount(app, &wire, locale, false);
            start(&studio, cx);
            assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::WorkflowStopped);
            assert!(says(cx, caption));
        }
    }
    #[gpui::test]
    fn long_output_is_cut_before_the_card_is_spoken(app: &mut TestAppContext) {
        let text = "é".repeat(2048);
        let (studio, cx) = mount(app, &output("depot", &text), Locale::En, false);
        start(&studio, cx);
        assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
        let value = studio.read_with(cx, |s, _| {
            s.canvas_evidence(&s.document.editable().unwrap().root().nodes[0])
                .unwrap()
                .row
                .unwrap()
                .1
        });
        assert!(value.ends_with("…”") && value.chars().count() < 200);
        assert!(says(cx, &format!("depot {value}")));
    }
    #[gpui::test]
    fn lost_second_run_never_revives_first_run(app: &mut TestAppContext) {
        let (studio, cx) = mount(app, &output("depot", "North"), Locale::En, false);
        start(&studio, cx);
        assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
        studio.update_in(cx, |s, w, c| {
            s.open_in_memory(None, w, c);
            s.in_memory
                .as_ref()
                .unwrap()
                .hold_terminal_delivery
                .set(true);
            s.start_in_memory(w, c);
            let a = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let (receipt, run) = (a.receipt.clone(), a.identity.run);
            assert!(!s.apply_in_memory_observation(&receipt, run, (vec![], 0), (None, true), w, c));
            let node = &s.document.editable().unwrap().root().nodes[0];
            assert!(s.last_report().is_some());
            assert!(s.canvas_evidence(node).is_none());
            assert!(s.run_terminal_mark(node.id()).is_none());
            assert!(s.canvas_elapsed().is_none());
        });
        settle(cx);
        assert!(cx.debug_bounds("canvas-run-strip").is_none());
    }
    #[gpui::test]
    fn strip_opens_a_fold_with_the_keyboard(app: &mut TestAppContext) {
        let wire = flow(
            json!([]),
            json!([{"id":"test","kind":"if","version":2,"condition":{"kind":"literal","value":{"type":"Boolean","value":true}},"then":[step("bad","queue.raise_business",json!({"code":typed("Text","CHECK"),"message":typed("Text","Missing number")}),json!({}))],"else":[]}]),
        );
        for (locale, label) in [(Locale::En, "failed at"), (Locale::Vi, "lỗi tại")] {
            let (studio, cx) = mount(app, &wire, locale, false);
            start(&studio, cx);
            assert!(matches!(
                terminal(&studio, cx),
                runtime_v1::Terminal::Failed(_)
            ));
            studio.update(cx, |s, c| {
                let draft = s.document.editable_mut().unwrap();
                draft.selected = None;
                draft.folded.insert(Id::new("test").unwrap());
                c.notify();
            });
            settle(cx);
            assert!(says(cx, label));
            for _ in 0..100 {
                if cx.update(|w, c| studio.read(c).strip_focus.is_focused(w)) {
                    break;
                }
                cx.simulate_keystrokes("tab");
            }
            assert!(cx.update(|w, c| studio.read(c).strip_focus.is_focused(w)));
            keys(cx, "right left right enter");
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(draft.folded.is_empty());
                assert_eq!(draft.selected.as_ref().unwrap().as_str(), "bad");
            });
        }
    }
    #[gpui::test]
    fn inner_events_preserve_the_call_clock_but_gaps_forget_it(app: &mut TestAppContext) {
        let (studio, cx) = mount(app, &output("depot", "North"), Locale::En, false);
        studio.update_in(cx, |s, w, c| {
            s.open_in_memory(None, w, c);
            s.in_memory
                .as_ref()
                .unwrap()
                .hold_terminal_delivery
                .set(true);
            s.start_in_memory(w, c);
            let a = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
            let (receipt, run) = (a.receipt.clone(), a.identity.run);
            let make = |ordinal, node: &str, phase| StepUpdate {
                workflow_id: a.workflow.clone(),
                revision: a.revision,
                generation: run.get(),
                ordinal,
                event: runtime_v1::Event {
                    node: Id::new(node).unwrap(),
                    phase,
                },
            };
            let updates = vec![
                make(0, "clean", Phase::Started),
                make(1, "inner", Phase::Started),
                make(2, "inner", Phase::Completed),
                make(3, "clean", Phase::Completed),
            ];
            let gap = make(5, "clean", Phase::Completed);
            let id = Id::new("clean").unwrap();
            s.apply_in_memory_observation(&receipt, run, (updates, 0), (None, false), w, c);
            assert!(
                s.in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .card_times
                    .contains_key(&id)
            );
            s.apply_in_memory_observation(&receipt, run, (vec![gap], 0), (None, false), w, c);
            assert!(
                !s.in_memory
                    .as_ref()
                    .unwrap()
                    .active
                    .as_ref()
                    .unwrap()
                    .card_times
                    .contains_key(&id)
            );
            s.let_run_end();
        });
    }

    #[gpui::test]
    fn a_call_with_inner_work_gets_a_duration(app: &mut TestAppContext) {
        let mut wire = flow(
            json!([variable("depot", "Text", "output")]),
            json!([{"id":"call","kind":"call","version":1,"subflow":"format","inputs":{"source":typed("Text"," North ")},"outputs":{"result":"depot"}}]),
        );
        wire["subflows"] = json!([{"id":"format","name":"Order label","layout":{"positions":{}},"variables":[variable("source","Text","input"),variable("result","Text","output")],"body":[step("inside","text.trim",json!({"text":{"kind":"variable","id":"source"}}),json!({"text":"result"}))]}]);
        let (studio, cx) = mount(app, &wire, Locale::En, false);
        start(&studio, cx);
        assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
        studio.read_with(cx, |s, _| {
            let call = &s.document.editable().unwrap().root().nodes[0];
            assert!(s.canvas_evidence(call).unwrap().time.is_some());
        });
    }
    #[gpui::test]
    fn repeated_steps_do_not_claim_one_round_as_the_whole_run(app: &mut TestAppContext) {
        let wire = flow(
            json!([
                variable("items", "List", "local"),
                variable("item", "Text", "local"),
                variable("depot", "Text", "output")
            ]),
            json!([step("split","text.split",json!({"text":typed("Text","North,South"),"delimiter":typed("Text",",")}),json!({"parts":"items"})),
        {"id":"each","kind":"for_each","items":"items","item":"item","body":[step("clean","text.trim",json!({"text":{"kind":"variable","id":"item"}}),json!({"text":"depot"}))]}]),
        );
        let (studio, cx) = mount(app, &wire, Locale::En, false);
        start(&studio, cx);
        assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
        studio.read_with(cx, |s, _| {
            let inner = s
                .document
                .editable()
                .unwrap()
                .node(&Id::new("clean").unwrap())
                .unwrap();
            assert!(s.canvas_evidence(inner).is_none());
        });
    }
}

fn lose_file_run(studio: &Entity<Studio>, cx: &mut VisualTestContext, files: usize) {
    cx.executor().advance_clock(Duration::from_secs(1));
    setup(cx);
    for n in 0..files {
        click(
            cx,
            if n == 0 {
                "run-file-confirm-0"
            } else {
                "run-file-confirm-1"
            },
        );
    }
    wait_for_ready_files(studio, cx, files);
    studio.update_in(cx, |s, w, c| {
        s.in_memory
            .as_ref()
            .unwrap()
            .hold_terminal_delivery
            .set(true);
        s.start_in_memory(w, c);
        let a = s.in_memory.as_ref().unwrap().active.as_ref().unwrap();
        let (receipt, run) = (a.receipt.clone(), a.identity.run);
        assert!(!s.apply_in_memory_observation(&receipt, run, (vec![], 0), (None, true), w, c));
        assert!(s.last_report().is_some());
    });
}

#[gpui::test]
fn lost_run_hides_failed_call(app: &mut TestAppContext) {
    let dir = folder();
    let (studio, cx) = run_month_end(app, dir.path(), &month_end(dir.path(), false), Locale::En);
    let stopped = |s: &Studio, _: &App| s.stopped_inside(&Id::new("calls").unwrap());
    assert!(studio.read_with(cx, stopped).is_some());
    lose_file_run(&studio, cx, 2);
    assert_eq!(studio.read_with(cx, stopped), None);
}

#[gpui::test]
fn lost_run_hides_read_and_filter_rows(app: &mut TestAppContext) {
    let dir = folder();
    let path = dir.path().join("orders.csv");
    std::fs::write(&path, ROWS).unwrap();
    let wire = flow(
        json!([table("raw", "local"), table("kept", "output")]),
        json!([read_step("read", literal(&path), "raw")]),
    );
    let (studio, cx) = mount(app, &wire, Locale::En, false);
    declare_order_columns(&studio, cx);
    offer(cx, "data.filter", "picker-filter-authorized");
    presses::first_rule(&studio, cx, (0, 1), "South");
    presses::choose(&studio, cx, table_form::Open::Result(0), 0);
    assert_eq!(presses::apply(&studio, cx), None);
    setup(cx);
    click(cx, "run-file-confirm-0");
    click(cx, "runtime-v1-submit");
    assert_eq!(terminal(&studio, cx), runtime_v1::Terminal::Succeeded);
    let rows = |s: &Studio, _: &App| {
        let draft = s.document.editable().unwrap();
        draft
            .root()
            .nodes
            .iter()
            .filter(|node| s.card_opens(draft, node, 2., s.theme()).is_some())
            .count()
    };
    assert_eq!(studio.read_with(cx, rows), 2);
    lose_file_run(&studio, cx, 1);
    assert_eq!(studio.read_with(cx, rows), 0);
}
