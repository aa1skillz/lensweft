use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::{EditorSession, IfV2Condition, WorkflowDocument, workflow::WorkflowDraft};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn draw(test: &mut VisualTestContext) {
    test.run_until_parked();
    test.update(|w, c| {
        w.simulate_next_frame(c);
        w.refresh();
        w.draw(c).clear(c);
    });
}

/// Two typed Ifs with the same caption, one in each arm of an outer If, whose
/// own arms hold steps with one shared caption.
fn nested() -> WorkflowDocument {
    let steps = |name: &str| -> Vec<Node> {
        (0..12)
            .map(|i| Node::Action {
                id: id(&format!("map-{name}-{i:02}")),
                action: Action::Log {
                    message: "Identical authored caption".into(),
                },
            })
            .collect()
    };
    let inner = |name: &str| Node::IfV2 {
        id: id(&format!("map-inner-{name}")),
        condition: IfV2Condition::Literal(true),
        then_body: steps(&format!("{name}-then")),
        else_body: steps(&format!("{name}-else")),
    };
    WorkflowDocument::new(
        id("map-identity"),
        0,
        vec![Node::IfV2 {
            id: id("map-outer"),
            condition: IfV2Condition::Literal(true),
            then_body: vec![inner("a")],
            else_body: vec![inner("b")],
        }],
    )
    .unwrap()
}

#[gpui::test]
fn overview_names_the_exact_nested_arm_of_steps_with_equal_captions(cx: &mut TestAppContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let mut names = std::collections::HashSet::new();
    for (locale, width, height, view, selected, path) in [
        (
            Locale::En,
            1440.,
            900.,
            "alt-1",
            "map-a-then-11",
            [Branch::Then, Branch::Then],
        ),
        (
            Locale::Vi,
            1440.,
            900.,
            "alt-2",
            "map-a-else-11",
            [Branch::Then, Branch::Else],
        ),
        (
            Locale::En,
            1024.,
            768.,
            "alt-2",
            "map-b-then-11",
            [Branch::Else, Branch::Then],
        ),
        (
            Locale::Vi,
            640.,
            430.,
            "alt-1",
            "map-b-else-11",
            [Branch::Else, Branch::Else],
        ),
    ] {
        let (studio, test) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            let mut draft = Draft::new(WorkflowDraft::new("Map", EditorSession::new(nested())));
            draft.selected = Some(id(selected));
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(draft)), "Fixture", w, c);
            w.focus(&s.focus, c);
            w.activate_window();
        });
        test.simulate_keystrokes(&format!("{view} ctrl-0"));
        draw(test);
        let before = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref(), Some(&id(selected)));
            let scope = d.sequence_edge(&id(selected), false).unwrap().scope;
            assert_eq!(scope.iter().map(|s| s.branch).collect::<Vec<_>>(), path);
            (d.workflow_bytes(), d.editor().history_state(), s.camera)
        });
        let toggle = test
            .debug_bounds("flowchart-overview-toggle")
            .unwrap_or_else(|| panic!("Overview at {width}x{height}"));
        test.simulate_click(toggle.center(), Default::default());
        draw(test);
        let map = test.debug_bounds("flowchart-overview-map").unwrap();
        let marker = test
            .debug_bounds("flowchart-overview-selected-marker")
            .unwrap();
        assert!(map.contains(&marker.center()));
        let full = test.update(|w, c| {
            let d = studio.read(c).document.editable().unwrap();
            let (short, full) = selected_overview_identity(d, &id(selected), locale).unwrap();
            let arm = |branch| {
                locale.label(match branch {
                    Branch::Then => Msg::ThenBranch,
                    _ => Msg::ElseBranch,
                })
            };
            assert_eq!(short, arm(path[1]));
            assert!(full.contains(selected));
            let outer = full.find(arm(path[0])).unwrap();
            assert!(full.rfind(arm(path[1])).unwrap() > outer);
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let labels: Vec<_> = tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .filter_map(|n| n["aria"]["label"].as_str())
                .collect();
            let reveal = locale.label(Msg::Source("Reveal selected step", "Hiện bước đã chọn"));
            assert!(labels.contains(&format!("{reveal} · {full}").as_str()));
            assert!(labels.contains(&full.as_str()), "the marker is named");
            full
        });
        names.insert(full);
        test.simulate_keystrokes("home");
        draw(test);
        let reveal = test.debug_bounds("flowchart-overview-reveal").unwrap();
        assert!(reveal.size.width <= px(map_limit(map.size.width.into())));
        assert!(reveal.left() >= px(0.) && reveal.right() <= px(width));
        test.simulate_click(reveal.center(), Default::default());
        draw(test);
        studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            let target = &s.canvas_controls.borrow()[&format!("node-{selected}")];
            assert!(s.scroll.bounds().contains(&target.bounds.get().center()));
            assert_eq!(d.selected.as_ref(), Some(&id(selected)));
            assert!(s.camera == before.2);
            assert_eq!(d.workflow_bytes(), before.0);
            assert_eq!(d.editor().history_state(), before.1);
        });
    }
    assert_eq!(names.len(), 4);
}

/// The bottom strip lays the button beside its map; elsewhere it stays within
/// the width of the map it belongs to.
fn map_limit(map: f32) -> f32 {
    if map <= BOTTOM_MAP_WIDTH {
        BOTTOM_MAX_CANVAS
    } else {
        map
    }
}
