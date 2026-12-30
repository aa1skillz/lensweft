// Independent review of the design refresh: words that must agree with what the
// run knows, and every way back to editing. Included by the in_memory_run tests.
mod review7 {
    use super::*;
    use crate::studio::flowchart_node_output;
    use gpui::Modifiers;
    use serde_json::{Value as Wire, json};

    /// These lines have no accessible name, so a mounted test cannot read them.
    /// The code that draws them only ever gets a report of a finished run.
    const REPORT: &str = include_str!("run_results.rs");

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

    fn tree(cx: &mut VisualTestContext) -> String {
        cx.update(|w, _| w.debug_a11y_tree_json().unwrap())
    }

    fn mount(
        app: &mut TestAppContext,
        (variables, body): (Wire, Wire),
        locale: Locale,
        (width, height): (f32, f32),
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        app.update(|c| {
            crate::ui::init_studio_kit(c);
            bind_keys(c);
            crate::input::bind_keys(c);
        });
        let draft = review3_editable(&json!({
            "schema_version":1,"workflow_id":"review7","name":"Synthetic","revision":1,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":variables,"body":body
        }));
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(width), px(height)));
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            w.activate_window();
            w.focus(&s.focus, c);
            c.notify();
        });
        settle(cx);
        (studio, cx)
    }

    fn trim(scope: &str) -> (Wire, Wire) {
        (
            json!([{"id":"final","name":"Final","type":"Text","scope":scope}]),
            json!([{
                "id":"trim","kind":"action","action":"text.trim","version":1,
                "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" a "}}},
                "outputs":{"text":"final"}
            }]),
        )
    }

    fn finish(cx: &mut VisualTestContext) {
        for _ in 0..16 {
            cx.executor().advance_clock(Duration::from_millis(20));
            settle(cx);
            if cx.debug_bounds("run-results-status").is_some() {
                return;
            }
        }
        panic!("the run did not finish");
    }

    #[gpui::test]
    fn l1_log_is_accessible_in_results_at_compact_size(app: &mut TestAppContext) {
        for locale in [Locale::En, Locale::Vi] {
            let (studio, cx) = mount(
                app,
                (
                    json!([]),
                    json!([{
                        "id":"say","kind":"action","action":"system.log","version":1,
                        "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"L1 synthetic message"}}},
                        "outputs":{}
                    }, {
                        "id":"wait","kind":"action","action":"system.wait","version":2,
                        "inputs":{"duration":{"kind":"literal","value":{"type":"Duration","value":0}}},
                        "outputs":{}
                    }]),
                ),
                locale,
                (640., 430.),
            );
            open_run_setup(&studio, cx);
            settle(cx);
            studio.update_in(cx, |s, w, c| s.start_in_memory(w, c));
            finish(cx);
            studio.read_with(cx, |s, _| {
                let report = s.last_report().unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
                assert_eq!(report.log.entries.len(), 1);
            });
            // The log is all that this run gave, so it is what opens.
            let place = ["results-sheet", "results-sheet"].map(|id| cx.debug_bounds(id));
            assert!(place.iter().any(Option::is_some));
            assert!(cx.debug_bounds("run-log-entry-1").is_some());
            assert!(tree(cx).contains("L1 synthetic message"));
        }
    }

    /// "Yet" promises something that a finished run can no longer bring. An
    /// empty trace also does not prove that the checks were not made: Runtime
    /// V1 checks first and records only steps.
    #[gpui::test]
    fn review7_a_stopped_run_is_not_described_as_still_waiting(app: &mut TestAppContext) {
        for (locale, waiting) in [
            (Locale::En, ["Not checked yet", "No results yet"]),
            (Locale::Vi, ["Chưa kiểm tra", "Chưa có kết quả"]),
        ] {
            let (studio, cx) = mount(app, trim("output"), locale, (1024., 768.));
            open_run_setup(&studio, cx);
            settle(cx);
            studio.update_in(cx, |s, w, c| {
                s.start_in_memory(w, c);
                s.stop_in_memory(w, c);
            });
            finish(cx);
            studio.read_with(cx, |s, _| {
                let report = s.last_report().unwrap();
                assert_eq!(report.terminal, runtime_v1::Terminal::Stopped);
                assert!(report.events.is_empty() && report.outputs.is_empty());
            });
            assert!(
                tree(cx).contains(ExecutionStatus::Stopped.label(locale)),
                "control: the head says the run stopped"
            );
            let said: Vec<_> = waiting
                .into_iter()
                .filter(|words| REPORT.contains(&format!("\"{words}\"")))
                .collect();
            assert!(said.is_empty(), "a finished run says {said:?}");
        }
    }

    /// The head and the body of one report must not contradict each other.
    #[gpui::test]
    fn review7_a_run_without_results_does_not_point_at_results(app: &mut TestAppContext) {
        let (studio, cx) = mount(app, trim("local"), Locale::En, (1024., 768.));
        open_run_setup(&studio, cx);
        settle(cx);
        studio.update_in(cx, |s, w, c| s.start_in_memory(w, c));
        finish(cx);
        studio.read_with(cx, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            assert!(report.outputs.is_empty());
        });
        assert!(
            !tree(cx).contains("The results are below."),
            "a report without results must not point at them"
        );
    }

    /// Choosing a file is the consent to read it. A path in the draft is not.
    #[gpui::test]
    fn review7_a_typed_path_is_not_called_a_chosen_file(app: &mut TestAppContext) {
        for (locale, chosen, not_chosen) in [
            (Locale::En, "Chosen file", "Not chosen yet"),
            (Locale::Vi, "Tệp đã chọn", "Chưa chọn"),
        ] {
            let flow = (
                json!([{"id":"orders","name":"Orders","type":"DataTable","scope":"output"}]),
                json!([{
                    "id":"read","kind":"action","action":"csv.read","version":1,
                    "inputs":{"path":{"kind":"literal","value":{
                        "type":"FilePath","value":"/lensweft-missing/orders.csv"}}},
                    "outputs":{"table":"orders"}
                }]),
            );
            let (studio, cx) = mount(app, flow, locale, (1024., 768.));
            keys(cx, "ctrl-f5");
            assert!(
                tree(cx).contains(not_chosen),
                "control: Run setup says that no file is chosen"
            );
            let caption = studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                flowchart_node_output::named(draft, &draft.document().body()[0], locale)
                    .unwrap()
                    .caption()
            });
            assert!(
                caption.contains("orders.csv"),
                "the file is known by its name"
            );
            assert!(
                !caption.contains("lensweft-missing"),
                "its folder is not told"
            );
            assert!(
                !caption.contains(chosen),
                "the card says {caption:?} while Run setup says {not_chosen:?}"
            );
        }
    }

    /// With an empty main input a step has no source. A search word is not one.
    #[gpui::test]
    fn review7_an_unset_source_is_not_shown_as_typed(app: &mut TestAppContext) {
        let text = |value: &str| json!({"kind":"literal","value":{"type":"Text","value":value}});
        let flow = (
            json!([{"id":"final","name":"Final","type":"Text","scope":"output"}]),
            json!([{
                "id":"replace","kind":"action","action":"text.replace","version":1,
                "inputs":{"text":text(""),"from":text("/"),"to":text("-")},"outputs":{"text":"final"}
            }]),
        );
        let (studio, cx) = mount(app, flow, Locale::En, (1024., 768.));
        let caption = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            flowchart_node_output::named(draft, &draft.document().body()[0], Locale::En)
                .map(|named| named.caption())
        });
        assert_eq!(caption.as_deref(), Some("Final"));
    }

    /// What a run gave never holds the user back: Tab goes through the sheet,
    /// Close and Escape put it away, and Results brings it back.
    #[gpui::test]
    fn review7_every_run_view_leads_back_to_editing(app: &mut TestAppContext) {
        for (locale, viewport) in [
            (Locale::En, (1440., 900.)),
            (Locale::Vi, (1024., 768.)),
            (Locale::Vi, (640., 720.)),
            (Locale::Vi, (640., 430.)),
        ] {
            let (studio, cx) = mount(app, trim("output"), locale, viewport);
            let start =
                studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
            open_run_setup(&studio, cx);
            settle(cx);
            studio.update_in(cx, |s, w, c| s.start_in_memory(w, c));
            finish(cx);
            studio.read_with(cx, |s, c| assert!(s.in_memory.is_none() && !s.blocked(c)));
            let low = viewport.1 < 640.;
            let shown = if low { "results-sheet" } else { "results-sheet" };
            let area = cx.debug_bounds(shown).expect("the results");
            assert!(area.right() <= px(viewport.0) && area.bottom() <= px(viewport.1));
            let canvas = cx.debug_bounds("designer-scroll").unwrap();
            assert!(canvas.size.width > px(0.) && canvas.right() <= area.left());
            // The keys of the flowchart do nothing on the text of a result.
            keys(cx, "delete");
            let close = cx.debug_bounds("toggle-properties").unwrap();
            assert!(close.bottom() <= area.top() && close.right() <= area.right());
            cx.simulate_click(close.center(), Modifiers::default());
            settle(cx);
            assert!(cx.debug_bounds(shown).is_none());
            assert!(cx.debug_bounds("properties-head").is_none());
            cx.update(|w, c| assert!(studio.read(c).properties_trigger.is_focused(w)));
            keys(cx, "enter");
            let tab = cx.debug_bounds("results-toggle").unwrap();
            cx.simulate_click(tab.center(), Modifiers::default());
            settle(cx);
            assert!(cx.debug_bounds(shown).is_some());
            cx.update(|w, c| assert!(studio.read(c).results_have_keys(w, c)));
            keys(cx, "escape");
            assert!(cx.debug_bounds("results-sheet").is_none());
            assert!(cx.debug_bounds("results-sheet").is_none());
            cx.update(|w, c| assert!(studio.read(c).focus.is_focused(w)));
            studio.read_with(cx, |s, _| {
                assert!(s.last_report().is_some());
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), start);
            });
            assert!(cx.debug_bounds("runtime-v1-run").is_some());
        }
    }

    /// A name that is cut must end before the step number, at every zoom that
    /// shows the number and in both directions.
    #[gpui::test]
    fn review7_a_long_name_stays_clear_of_the_step_number(app: &mut TestAppContext) {
        let mut body = Vec::new();
        let mut variables = Vec::new();
        for i in 0..12 {
            let out = format!("v{i}");
            variables.push(json!({"id":out,"name":out,"type":"Text","scope":"output"}));
            body.push(json!({
                "id":format!("s{i}"),"kind":"action","action":"text.trim","version":1,
                "label":"Clean the customer reference that came from the monthly order file",
                "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"a"}}},
                "outputs":{"text":out}
            }));
        }
        let (studio, cx) = mount(
            app,
            (json!(variables), json!(body)),
            Locale::En,
            (1440., 900.),
        );
        studio.update_in(cx, |s, _, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("s11").unwrap());
            c.notify();
        });
        let mut wrong = Vec::new();
        for view in ["alt-1", "alt-2"] {
            keys(cx, view);
            for zoom in [1_f32, 0.8] {
                studio.update_in(cx, |s, _, c| {
                    s.camera = crate::studio::Camera::Manual(zoom);
                    c.notify();
                });
                settle(cx);
                keys(cx, "end");
                let title = cx.debug_bounds("flowchart-title-s11").expect("last card");
                let number = cx.debug_bounds("flowchart-number-s11-12").expect("number");
                if title.right() > number.left() {
                    wrong.push(format!(
                        "{view} {zoom}: name ends at {:?}, number starts at {:?}",
                        title.right(),
                        number.left()
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }
}
