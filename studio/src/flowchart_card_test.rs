use super::*;
use crate::studio::{flowchart_paint::take_gaps, in_memory_run::run_summary::TerminalMark};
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
    let live = |label, icon, tone| RunMark {
        kind: "node",
        label,
        glyph: (icon, tone),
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
        ("running", Some(live("Started", Icon::Start, theme.accent))),
        ("branch", Some(live("Branch", Icon::Right, theme.accent))),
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
        // Two marks that look the same would say the same.
        let looks: std::collections::HashSet<_> = marks(theme)
            .iter()
            .filter_map(|(_, mark)| mark.map(|mark| (mark.glyph.0.asset(), mark.glyph.1)))
            .collect();
        assert_eq!(looks.len(), marks(theme).len() - 1);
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
                s.execute(palette::Command::Horizontal, w, c);
            }
        });
        cx.simulate_keystrokes("ctrl-0");
        cx.simulate_mouse_move(point(px(400.), px(8.)), None, Default::default());
        draw(cx);
        take_gaps();
        draw(cx);
        // Six rings; the seventh place says "Add a step" all the time.
        assert_eq!(take_gaps(), vec![Some(8.); 6], "{orientation:?}");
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
        cx.simulate_mouse_move(ring.bounds.get().center(), None, Default::default());
        assert_eq!(grown(cx), 1);
        cx.simulate_mouse_move(point(px(400.), px(8.)), None, Default::default());
        assert_eq!(grown(cx), 0);
        cx.update(|w, c| w.focus(&ring.focus, c));
        assert_eq!(grown(cx), 1);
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
    assert_eq!(of(literal(true)), ["Always true", "Luôn đúng"]);
    assert_eq!(of(literal(false)), ["Always false", "Luôn sai"]);
}
