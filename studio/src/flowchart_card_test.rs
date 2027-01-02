use super::*;
use crate::studio::{
    flowchart_paint::take_gaps,
    in_memory_run::{RunningMark, run_summary::TerminalMark},
};
use gpui::{Render, TestAppContext, VisualTestContext};
use lensweft_editor::{
    Action, EditorSession, Id, WorkflowDocument,
    workflow::{OpenedWorkflow, WorkflowDraft, decode},
};

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, c| {
        w.simulate_next_frame(c);
        w.refresh();
        w.draw(c).clear(c);
    });
}

fn set_up(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
}

fn open(
    cx: &mut TestAppContext,
    (width, height): (f32, f32),
    draft: Draft,
) -> (Entity<Studio>, &mut VisualTestContext) {
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(width), px(height)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
    });
    cx.simulate_keystrokes("ctrl-0");
    draw(cx);
    (studio, cx)
}

/// Every mark a run can leave on a step, and no mark.
fn marks(theme: Theme) -> Vec<(&'static str, Option<RunMark>)> {
    let live = |mark: RunningMark| RunMark {
        kind: "node",
        label: mark.label(Locale::En),
        glyph: mark.glyph(theme),
        ended: false,
    };
    let after = |mark: TerminalMark| RunMark {
        kind: "terminal",
        label: mark.label(Locale::En),
        glyph: mark.glyph(theme),
        ended: mark.ended(),
    };
    vec![
        ("plain", None),
        ("running", Some(live(RunningMark::Now))),
        ("done", Some(live(RunningMark::Done))),
        ("succeeded", Some(after(TerminalMark::Completed))),
        ("failed", Some(after(TerminalMark::Failed))),
        ("raised", Some(after(TerminalMark::Raised))),
        ("rejected", Some(after(TerminalMark::Rejected))),
        ("skipped", Some(after(TerminalMark::NotTaken))),
    ]
}

/// Each mark on a card that is selected and on one that is not. The pointer
/// and the keyboard add their own ground and line to any of them.
struct Gallery {
    theme: Theme,
    zoom: f32,
    focus: FocusHandle,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (theme, zoom) = (self.theme, self.zoom);
        let card = |name: &str, selected: bool, mark| {
            let step = format!("{name}-{selected}");
            let selector = format!("card-{step}");
            let card = button(theme, selector.clone())
                .debug_selector(move || selector)
                .relative()
                .w(px(272. * zoom))
                .h(px(60. * zoom))
                .child(step.clone());
            state(base(card, zoom, theme), &step, selected, mark, zoom, theme)
        };
        div()
            .track_focus(&self.focus)
            .size_full()
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .bg(rgb(theme.canvas))
            .children(marks(theme).into_iter().map(|(name, mark)| {
                div()
                    .flex()
                    .gap(px(24.))
                    .child(card(name, false, mark))
                    .child(card(name, true, mark))
            }))
    }
}

#[gpui::test]
fn every_state_of_a_card_is_readable_beside_the_selection(cx: &mut TestAppContext) {
    set_up(cx);
    for theme in [Theme::LIGHT, Theme::DARK] {
        // Two marks with the same sign would differ by colour only. A step that
        // is done has one word and one sign, during the run and after it.
        let all = marks(theme);
        let of = |part: fn(RunMark) -> &'static str| {
            let marks = all.iter().filter_map(|(_, mark)| mark.map(part));
            marks.collect::<std::collections::HashSet<_>>().len()
        };
        assert_eq!(of(|mark| mark.glyph.0.asset()), of(|mark| mark.label));
        assert_eq!(of(|mark| mark.label), all.len() - 2);
        for zoom in [0.4, 0.75, 1., 2.] {
            let (_, cx) = cx.add_window_view(|_, c| Gallery {
                theme,
                zoom,
                focus: c.focus_handle(),
            });
            cx.simulate_resize(size(px(1300.), px(1200.)));
            cx.simulate_accessibility_activation();
            draw(cx);
            let find = |cx: &mut VisualTestContext, id: String| cx.debug_bounds(id.leak());
            for (name, mark) in marks(theme) {
                for selected in [false, true] {
                    let step = format!("{name}-{selected}");
                    let at = format!("{step} at {zoom}");
                    let card = find(cx, format!("card-{step}")).unwrap();
                    let active = find(cx, format!("flowchart-running-{step}"));
                    assert_eq!(active.is_some(), name == "running", "{at}");
                    let ring = find(cx, format!("flowchart-selection-{step}"));
                    assert_eq!(ring.is_some(), selected, "{at}");
                    if let Some(ring) = ring {
                        // Two DIP: over the border and one outside it.
                        assert_eq!(card.left() - ring.left(), px(1.), "{at}");
                        assert_eq!(ring.bottom() - card.bottom(), px(1.), "{at}");
                    }
                    // A frame for the step where the run ended, inside the
                    // card, so it and the selection are two lines.
                    let frame = find(cx, format!("flowchart-ended-{step}"));
                    assert_eq!(
                        frame.is_some(),
                        ["failed", "raised", "rejected"].contains(&name),
                        "{at}"
                    );
                    if let Some(frame) = frame {
                        assert_eq!(frame.left() - card.left(), px(1.), "{at}");
                    }
                    let Some(mark) = mark else { continue };
                    let sign = find(cx, format!("r4-run-{}-mark-{step}", mark.kind)).unwrap();
                    assert!(sign.size.width >= px(12.), "{at}: {sign:?}");
                    assert!(card.contains(&sign.origin) && card.contains(&sign.bottom_right()));
                }
            }
        }
    }
}

#[gpui::test]
fn a_place_on_the_line_grows_under_the_pointer_and_the_keyboard(cx: &mut TestAppContext) {
    set_up(cx);
    for orientation in [Orientation::Vertical, Orientation::Horizontal] {
        let (studio, cx) = open(cx, (1920., 1080.), Draft::sample());
        studio.update_in(cx, |s, w, c| {
            if orientation == Orientation::Horizontal {
                s.execute(palette::Command::OneLine, w, c);
            }
        });
        cx.simulate_keystrokes("ctrl-0");
        cx.simulate_mouse_move(point(px(400.), px(8.)), None, Default::default());
        draw(cx);
        take_gaps();
        draw(cx);
        // Six quiet gaps; the seventh place says "Add a step" all the time.
        assert_eq!(take_gaps(), vec![None; 6], "{orientation:?}");
        let (gaps, cards) = studio.read_with(cx, |s, _| {
            let all = s.canvas_controls.borrow();
            let of = |start: &str| -> Vec<_> {
                let found = all.iter().filter(|(key, _)| key.starts_with(start));
                found.map(|(_, control)| control.clone()).collect()
            };
            (of("insert/"), of("node-"))
        });
        assert_eq!(gaps.len(), 7);
        for gap in &gaps {
            let place = gap.bounds.get();
            // Measured inside a border of one DIP.
            assert!(place.size.width >= px(26.) && place.size.height >= px(26.));
            for card in &cards {
                assert!(!place.intersects(&card.bounds.get()), "{place:?}");
            }
        }
        let ring = gaps
            .iter()
            .find(|gap| gap.bounds.get().size.width < px(40.))
            .unwrap();
        let grown = |cx: &mut VisualTestContext| {
            take_gaps();
            draw(cx);
            take_gaps()
                .iter()
                .filter(|side| **side == Some(24.))
                .count()
        };
        // A slow pointer first touches the edge. Nothing else asks for a frame.
        let edge = ring.bounds.get().origin - point(px(0.5), px(0.5));
        take_gaps();
        cx.simulate_mouse_move(edge, None, Default::default());
        cx.run_until_parked();
        assert!(take_gaps().contains(&Some(24.)), "{orientation:?}");
        cx.simulate_mouse_move(point(px(400.), px(8.)), None, Default::default());
        assert_eq!(grown(cx), 0);
        cx.simulate_keystrokes("ctrl-0");
        cx.update(|w, c| w.focus(&ring.focus, c));
        assert_eq!(grown(cx), 1);
        // On the line for as long as it shows, down to the zoom of a fit.
        let middle = |cx: &mut VisualTestContext, zoom: f32| {
            studio.update(cx, |s, c| {
                s.camera = Camera::Manual(zoom);
                c.notify();
            });
            draw(cx);
            studio.read_with(cx, |s, _| {
                let all = s.canvas_controls.borrow();
                let at = |key: &str| {
                    let bounds = all[key].bounds.get();
                    match orientation {
                        Orientation::Vertical => (bounds.center().x, bounds),
                        Orientation::Horizontal => (bounds.center().y, bounds),
                    }
                };
                let last = all.keys().filter(|key| key.starts_with("insert/"));
                let last = last.filter(|key| key.matches('/').count() == 1);
                last.map(|key| (at(key).0 - at("node-intake").0).abs())
                    .fold(px(0.), Pixels::max)
            })
        };
        for zoom in [0.75, 1., 2.] {
            assert!(middle(cx, zoom) <= px(1.), "{orientation:?} {zoom}");
        }
        assert!(middle(cx, 0.7) > px(10.), "beside the line farther out");
        middle(cx, 1.);
        cx.simulate_click(ring.bounds.get().center(), Default::default());
        draw(cx);
        studio.read_with(cx, |s, _| assert!(s.picker.is_some()));
        cx.simulate_keystrokes("escape");
        draw(cx);
        // Far out only the last place is left to see.
        for _ in 0..4 {
            cx.dispatch_action(ZoomOut);
        }
        studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
        draw(cx);
        take_gaps();
        draw(cx);
        let far = take_gaps();
        assert_eq!(far.iter().flatten().collect::<Vec<_>>(), [&24.], "{far:?}");
        assert_eq!(far.len(), 7);
    }
}

#[gpui::test]
fn the_tip_of_a_card_does_not_take_the_press(cx: &mut TestAppContext) {
    set_up(cx);
    let (studio, cx) = open(cx, (1440., 900.), Draft::sample());
    let card = studio.read_with(cx, |s, _| {
        s.canvas_controls.borrow()["node-accepted"].bounds.get()
    });
    cx.simulate_mouse_move(card.center(), None, Default::default());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    draw(cx);
    let tip = cx.debug_bounds("flowchart-node-output-tip").unwrap();
    let press = card.center() + point(px(6.), px(6.));
    assert!(tip.contains(&press) && card.contains(&press));
    cx.simulate_click(press, Default::default());
    draw(cx);
    studio.read_with(cx, |s, _| {
        let selected = &s.document.editable().unwrap().selected;
        assert_eq!(selected.as_ref().unwrap().as_str(), "accepted");
    });
}

#[gpui::test]
fn a_step_alone_shows_where_the_next_one_goes(cx: &mut TestAppContext) {
    set_up(cx);
    let step = Node::Action {
        id: Id::new("only").unwrap(),
        action: Action::Log {
            message: "Hello".into(),
        },
    };
    let doc = WorkflowDocument::new(Id::new("one").unwrap(), 0, vec![step]).unwrap();
    let draft = Draft::new(WorkflowDraft::new("One", EditorSession::new(doc)));
    let (studio, cx) = open(cx, (1440., 900.), draft);
    let (card, add) = studio.read_with(cx, |s, _| {
        let all = s.canvas_controls.borrow();
        let add = all["insert/only"].clone();
        (all["node-only"].bounds.get(), add)
    });
    let end = cx.debug_bounds("flowchart-end").unwrap();
    let place = add.bounds.get();
    assert!(card.bottom() < place.top() && place.bottom() < end.top());
    assert!((card.center().x - place.center().x).abs() <= px(1.));
    assert!(place.size.width > px(80.), "room for its words");
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    let names: Vec<_> = tree["nodes"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(|node| node["aria"]["label"].as_str())
        .collect();
    assert!(
        names
            .iter()
            .any(|name| name.starts_with("Add a step. ") && name.contains("After")),
        "{names:?}"
    );
    cx.simulate_click(place.center(), Default::default());
    draw(cx);
    studio.read_with(cx, |s, _| {
        let target = &s.picker.as_ref().unwrap().target;
        assert_eq!(target.slot.left, Some(Id::new("only").unwrap()));
        assert_eq!(target.slot.right, None);
    });
}

#[test]
fn a_condition_reads_as_a_sentence() {
    let of = |condition: serde_json::Value| {
        let flow = serde_json::json!({
            "schema_version":1,"workflow_id":"approval","name":"Approval","revision":0,
            "variables":[
                {"id":"approved","name":"Approved","type":"Boolean","scope":"input"},
                {"id":"other","name":"Same","type":"Boolean","scope":"input"},
                {"id":"twin","name":"Same","type":"Boolean","scope":"input"}
            ],
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "body":[{"kind":"if","version":2,"id":"check","condition":condition,"then":[],"else":[]}]
        });
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
        else {
            panic!("the fixture can be edited")
        };
        let draft = Draft::new(flow);
        let Node::IfV2 { condition: is, .. } = &draft.document().body()[0] else {
            panic!("a condition")
        };
        [Locale::En, Locale::Vi].map(|locale| condition_words(&draft, is, locale))
    };
    let variable = |id: &str| serde_json::json!({"kind":"variable","id":id});
    let literal = |value: bool| serde_json::json!({"kind":"literal","value":{"type":"Boolean","value":value}});
    assert_eq!(
        of(variable("approved")),
        ["Approved is true", "Approved là đúng"]
    );
    // Two inputs with one name are told apart.
    assert_eq!(of(variable("twin"))[0], "Same · twin is true");
    assert_eq!(of(literal(true)), ["Always yes", "Luôn đúng"]);
    assert_eq!(of(literal(false)), ["Always no", "Luôn sai"]);
}

#[test]
fn the_tip_says_when_a_step_with_a_result_does_not_run() {
    use library::RunSupport::{EditOnly, Runs, ValueRefused};
    let of = |named, mark| tip("Send mail", "Reply", named, mark, Locale::En);
    assert_eq!(of(Some(Runs), None), "Send mail\nReply");
    assert_eq!(of(Some(EditOnly), None), "Send mail\nReply\nEdit only");
    assert_eq!(
        of(Some(ValueRefused), Some("Refused")),
        "Send mail\nReply\nCannot run as set\nRefused"
    );
    // Without a result the second line is that word already.
    assert_eq!(
        tip("Send mail", "Edit only", None, None, Locale::En),
        "Send mail\nEdit only"
    );
}

/// The card itself hands the word on.
#[gpui::test]
fn a_card_with_a_result_that_does_not_run_says_so_in_its_tip(cx: &mut TestAppContext) {
    set_up(cx);
    let flow = serde_json::json!({
        "schema_version":1,"workflow_id":"check","name":"Check","revision":0,
        "variables":[
            {"id":"sum","name":"Check sum","type":"Text","scope":"local"},
            {"id":"orders","name":"Orders","type":"DataTable","scope":"input"},
            {"id":"key","name":"Order key","type":"Record","scope":"input"},
            {"id":"found","name":"Found order","type":"Record","scope":"local"}
        ],
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[{"kind":"action","id":"check-sum","action":"file.checksum","version":1,
            "inputs":{"path":{"kind":"literal","value":{"type":"FilePath","value":"/synthetic/orders.csv"}}},
            "outputs":{"sha256":"sum"}},
            {"kind":"action","id":"lookup","action":"data.lookup","version":1,
             "inputs":{"table":{"kind":"variable","id":"orders"},
                       "key":{"kind":"variable","id":"key"}},
             "outputs":{"record":"found"}}]
    });
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&flow).unwrap()).unwrap()
    else {
        panic!("the fixture can be edited")
    };
    let draft = Draft::new(flow);
    let support = |index: usize| {
        library::RunSupport::of_node(draft.document(), &draft.document().body()[index])
    };
    assert!(support(0).runs());
    assert!(!support(1).runs());
    let (_, cx) = open(cx, (1080., 620.), draft);
    let card = cx.debug_bounds("flowchart-title-lookup").unwrap();
    cx.simulate_mouse_move(card.center(), None, Default::default());
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    draw(cx);
    cx.update(|w, _| {
        let tree: serde_json::Value =
            serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
        let tips: Vec<_> = tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .filter(|node| node["aria"]["role"] == "Tooltip")
            .filter_map(|node| node["aria"]["label"].as_str())
            .collect();
        assert!(
            tips.iter().any(|tip| tip.contains("Found order")
                && tip.ends_with("Edit only\nTo fix before it can run")),
            "{tips:?}"
        );
    });
}
