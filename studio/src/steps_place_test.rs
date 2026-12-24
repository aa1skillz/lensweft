use super::*;
use gpui::{TestAppContext, VisualTestContext, size};

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, c| {
        w.simulate_next_frame(c);
        w.refresh();
        w.draw(c).clear(c);
    });
}

fn open(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    cx.simulate_keystrokes("alt-3");
    draw(cx);
    (studio, cx)
}

fn control(studio: &Entity<Studio>, cx: &VisualTestContext, key: &str) -> CanvasControl {
    studio.read_with(cx, |s, _| s.canvas_controls.borrow()[key].clone())
}

/// How many thin places the next frame draws.
fn drawn(cx: &mut VisualTestContext) -> usize {
    take_places();
    draw(cx);
    take_places().into_iter().filter(|near| *near).count()
}

/// A place is named after the step before it.
const BETWEEN: &str = "insert/intake";
const END: &str = "insert/intake_valid";

#[gpui::test]
fn a_place_between_rows_shows_with_the_pointer_and_the_keyboard(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Default::default());
    assert_eq!(drawn(cx), 0, "nothing at rest");
    let gap = control(&studio, cx, BETWEEN);
    let place = gap.bounds.get();
    let above = control(&studio, cx, "node-intake").bounds.get();
    let below = control(&studio, cx, "node-intake_valid").bounds.get();
    // The control lies inside the border of its row, one DIP on each side.
    assert_eq!(above.size.height, px(metrics::STEP_ROW - 2.));
    assert_eq!(below.top() - above.bottom(), px(THIN + 2.));
    assert!(place.top() >= above.bottom() && place.bottom() <= below.top());

    // A slow pointer first touches the edge. Nothing else asks for a frame.
    take_places();
    let edge = point(place.center().x, above.bottom() + px(1.5));
    cx.simulate_mouse_move(edge, None, Default::default());
    cx.run_until_parked();
    assert!(take_places().contains(&true));
    assert_eq!(drawn(cx), 1);
    cx.simulate_mouse_move(below.center(), None, Default::default());
    assert_eq!(drawn(cx), 0);

    cx.simulate_keystrokes("ctrl-0");
    cx.update(|w, c| w.focus(&gap.focus, c));
    assert_eq!(drawn(cx), 1);

    cx.simulate_click(edge, Default::default());
    draw(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.picker.as_ref().unwrap().target.key(), BETWEEN);
        assert!(!s.document.editable().unwrap().editor().can_undo());
    });
}

#[gpui::test]
fn every_branch_ends_with_add_a_step(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    let tree: serde_json::Value = serde_json::from_str(&tree).unwrap();
    let names = tree["nodes"].as_object().unwrap().values();
    let names = names.filter_map(|node| node["aria"]["label"].as_str());
    let ends: Vec<_> = names
        .filter(|name| name.starts_with("Add a step. "))
        .collect();
    assert_eq!(ends.len(), 3, "Then, Else and the workflow: {ends:?}");
    for key in [
        "insert/intake_valid/then/accepted",
        "insert/intake_valid/else/review",
        END,
    ] {
        let end = control(&studio, cx, key).bounds.get();
        assert!(end.size.height >= px(28.), "{key} {:?}", end.size);
    }
    // What a step does follows its name.
    for step in ["intake", "accepted"] {
        let title = cx
            .debug_bounds(format!("steps-title-{step}").leak())
            .unwrap();
        let detail = cx
            .debug_bounds(format!("steps-detail-{step}").leak())
            .unwrap();
        let between = detail.left() - title.right();
        assert!(
            between > px(0.) && between <= px(16.),
            "{step}: {between:?}"
        );
    }
}

#[gpui::test]
fn a_drop_reaches_over_the_rows_beside_its_place(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let start = control(&studio, cx, "node-intake").bounds.get().center();
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    let moved = start + point(px(14.), px(0.));
    cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
    draw(cx);
    assert_eq!(drawn(cx), 0, "only where the drop would land");
    // A branch takes no step from outside, so its places stay thin.
    let foreign = control(&studio, cx, "insert/intake_valid/then/~");
    assert_eq!(foreign.bounds.get().size.height, px(THIN - 2.));
    cx.simulate_mouse_move(
        foreign.bounds.get().center(),
        MouseButton::Left,
        Default::default(),
    );
    assert_eq!(drawn(cx), 0);
    let end = control(&studio, cx, END).bounds.get().center();
    cx.simulate_mouse_move(end, MouseButton::Left, Default::default());
    draw(cx);
    cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    draw(cx);
    let key = {
        let d = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.document().body()[1].id().as_str().to_owned(),
                d.editor().undo_depth(),
            )
        });
        assert_eq!(d, ("intake".to_owned(), 1));
        "insert/~"
    };
    // Back before the condition, aimed at the edge of its row.
    let start = control(&studio, cx, "node-intake").bounds.get().center();
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    let moved = start + point(px(14.), px(0.));
    cx.simulate_mouse_move(moved, MouseButton::Left, Default::default());
    draw(cx);
    let row = control(&studio, cx, "node-intake_valid").bounds.get();
    let aim = point(row.center().x, row.top() + px(6.));
    let place = control(&studio, cx, key).bounds.get();
    assert_eq!(place.size.height, px(THIN + 2. * REACH - 2.));
    assert!(place.contains(&aim));
    cx.simulate_mouse_move(aim, MouseButton::Left, Default::default());
    assert_eq!(drawn(cx), 1);
    cx.simulate_mouse_up(aim, MouseButton::Left, Default::default());
    draw(cx);
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        assert_eq!(d.document().body()[0].id().as_str(), "intake");
        assert_eq!(d.editor().undo_depth(), 2);
    });
}

/// What a rail does beside every row, in reading order: the passing levels,
/// then this level above and below the middle.
fn rails_of(draft: &Draft) -> Vec<String> {
    use steps_projection::{Row, rows};
    let word = |carries: &Option<Carries<'_>>| match carries {
        None => "-".to_owned(),
        Some(Carries::Branch) => "branch".to_owned(),
        Some(Carries::Nothing) => "quiet".to_owned(),
        Some(Carries::From(node)) => node.id().as_str().to_owned(),
    };
    rows(draft.root(), &draft.folded, Indent::root(900))
        .iter()
        .map(|row| {
            let (kind, level, rails) = match row {
                Row::Slot {
                    level, last, rails, ..
                } => (if *last { "end" } else { "place" }, level, rails),
                Row::Node { level, rails, .. } => ("step", level, rails),
                Row::Heading { level, rails, .. } => ("branch", level, rails),
            };
            let passing: Vec<_> = rails
                .passing
                .iter()
                .map(|at| at.depth().to_string())
                .collect();
            format!(
                "{kind} {} [{}] {} {}",
                level.depth(),
                passing.join(","),
                word(&rails.above),
                word(&rails.below)
            )
        })
        .collect()
}

#[test]
fn a_rail_goes_on_exactly_as_long_as_steps_follow() {
    let log = |name: &str| Node::Action {
        id: Id::new(name).unwrap(),
        action: Action::Log {
            message: name.into(),
        },
    };
    let fork = Node::If {
        id: Id::new("fork").unwrap(),
        condition: true,
        then_body: vec![log("yes")],
        else_body: vec![],
    };
    let draft = |nodes| {
        let doc = lensweft_editor::WorkflowDocument::new(Id::new("rails").unwrap(), 0, nodes);
        let session = lensweft_editor::EditorSession::new(doc.unwrap());
        Draft::new(lensweft_editor::workflow::WorkflowDraft::new(
            "Rails", session,
        ))
    };
    let branches = |on: &str, last: &str| {
        [
            "step 0 [] first branch".to_owned(),
            "branch 0 [] branch quiet".into(),
            "place 1 [0] branch branch".into(),
            "step 1 [0] branch -".into(),
            "end 1 [0] - -".into(),
            format!("branch 0 [] quiet {on}"),
            // An empty branch leads to the place for its first step.
            format!("end 1 [{last}] branch -"),
        ]
    };
    let head = [
        "place 0 [] - -".to_owned(),
        "step 0 [] - first".into(),
        "place 0 [] first first".into(),
    ];
    let mut expected: Vec<_> = head.iter().cloned().chain(branches("quiet", "0")).collect();
    expected.extend(
        [
            "place 0 [] quiet quiet",
            "step 0 [] quiet -",
            "end 0 [] - -",
        ]
        .map(str::to_owned),
    );
    assert_eq!(
        rails_of(&draft(vec![log("first"), fork.clone(), log("last")])),
        expected
    );
    // Nothing follows the condition, so its rail ends with the last branch.
    let mut expected: Vec<_> = head.iter().cloned().chain(branches("-", "")).collect();
    expected.push("end 0 [] - -".into());
    assert_eq!(rails_of(&draft(vec![log("first"), fork])), expected);
}

#[gpui::test]
fn results_stand_in_one_column_and_leave_a_narrow_list_first(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx);
    let text =
        |value: &str| serde_json::json!({"kind":"literal","value":{"type":"Text","value":value}});
    let trim = |id: &str, out: &str| {
        serde_json::json!({"id":id,"kind":"action","action":"text.trim","version":1,
            "inputs":{"text":text(" a ")},"outputs":{"text":out}})
    };
    let wire = serde_json::json!({
        "schema_version":1,"workflow_id":"columns","name":"Columns","revision":1,
        "variables":[
            {"id":"short","name":"Code","type":"Text","scope":"local"},
            {"id":"long","name":"A much longer name of a result","type":"Text","scope":"local"}
        ],
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "body":[trim("one","short"),trim("two","long")]
    });
    let lensweft_editor::workflow::OpenedWorkflow::Editable(flow) =
        lensweft_editor::workflow::decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable");
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(flow);
        draft.select_view(View::Steps);
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
    });
    draw(cx);
    let result = |cx: &mut VisualTestContext, step: &str| {
        cx.debug_bounds(format!("steps-result-{step}").leak())
    };
    let (one, two) = (result(cx, "one").unwrap(), result(cx, "two").unwrap());
    assert_eq!(one.right(), two.right(), "read downwards");
    for step in ["one", "two"] {
        let row = control(&studio, cx, &format!("node-{step}")).bounds.get();
        let detail = cx
            .debug_bounds(format!("steps-detail-{step}").leak())
            .unwrap();
        let result = result(cx, step).unwrap();
        assert!(detail.right() <= result.left() && result.right() < row.right());
    }
    // One deep branch makes room for all names in the list.
    let fit = |pane, depth: usize| {
        let mut nodes = vec![];
        for level in 0..depth {
            nodes = vec![Node::If {
                id: Id::new(&format!("level_{level}")).unwrap(),
                condition: true,
                then_body: nodes,
                else_body: vec![],
            }];
        }
        let doc = lensweft_editor::WorkflowDocument::new(Id::new("deep").unwrap(), 0, nodes);
        let session = lensweft_editor::EditorSession::new(doc.unwrap());
        let draft = Draft::new(lensweft_editor::workflow::WorkflowDraft::new(
            "Deep", session,
        ));
        Columns::fit(
            pane,
            &steps_projection::rows(draft.root(), &draft.folded, Indent::root(pane)),
        )
    };
    assert_eq!((fit(520, 0), fit(520, 8)), (Columns::Result, Columns::Step));
    assert_eq!((fit(700, 0), fit(700, 8)), (Columns::Kind, Columns::Result));

    cx.simulate_resize(size(px(352.), px(600.)));
    draw(cx);
    assert!(result(cx, "one").is_none());
    let title = cx.debug_bounds("steps-title-one").unwrap();
    let row = control(&studio, cx, "node-one").bounds.get();
    assert!(title.size.width > px(40.) && title.right() < row.right());
}
