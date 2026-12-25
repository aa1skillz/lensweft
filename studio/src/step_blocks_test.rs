use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn log(name: &str) -> Node {
    Node::Action {
        id: id(name),
        action: Action::Log {
            message: name.into(),
        },
    }
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    }
}

/// a, b, c, d, e in one line.
fn open(cx: &mut TestAppContext, view: View) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(1000.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        w.activate_window();
        let nodes = ["a", "b", "c", "d", "e"].map(log).to_vec();
        let doc = WorkflowDocument::new(id("blocks"), 0, nodes).unwrap();
        let mut draft = Draft::new(WorkflowDraft::new("Blocks", EditorSession::new(doc)));
        draft.select_view(view);
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
    });
    draw(cx);
    (studio, cx)
}

fn at(cx: &mut VisualTestContext, selector: &str) -> gpui::Point<gpui::Pixels> {
    cx.debug_bounds(selector.to_owned().leak())
        .unwrap_or_else(|| panic!("{selector} is not there"))
        .center()
}

fn card(studio: &Entity<Studio>, cx: &VisualTestContext, step: &str) -> gpui::Point<gpui::Pixels> {
    studio.read_with(cx, |s, _| {
        let controls = s.canvas_controls.borrow();
        controls[&format!("node-{step}")].bounds.get().center()
    })
}

fn click(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>, keys: Modifiers) {
    cx.simulate_click(at, keys);
    draw(cx);
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    draw(cx);
}

/// The cards that show, in order.
fn shown(studio: &Entity<Studio>, cx: &VisualTestContext) -> String {
    studio.read_with(cx, |s, _| {
        let controls = s.canvas_controls.borrow();
        let nodes = controls.values().filter_map(|card| card.node.as_ref());
        let mut nodes: Vec<_> = nodes.map(|id| id.as_str()).collect();
        nodes.sort_unstable();
        nodes.dedup();
        nodes.join(" ")
    })
}

/// Each block as "name: steps", with a star when it is folded.
fn blocks(studio: &Entity<Studio>, cx: &VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let blocks = draft.step_blocks().into_iter().map(|block| {
            let steps: Vec<_> = block.steps.iter().map(|id| id.as_str()).collect();
            let star = if draft.folded_blocks.contains(&block.id) {
                "*"
            } else {
                ""
            };
            format!("{}{star}: {}", block.name, steps.join(" "))
        });
        blocks.collect()
    })
}

fn chosen(studio: &Entity<Studio>, cx: &VisualTestContext) -> String {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let all = draft.selected.iter().chain(&draft.additional_steps);
        let mut all: Vec<_> = all.map(|id| id.as_str()).collect();
        all.sort_unstable();
        all.join(" ")
    })
}

fn order(studio: &Entity<Studio>, cx: &VisualTestContext) -> String {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let ids = draft.root().nodes.iter().map(|node| node.id().as_str());
        ids.collect::<Vec<_>>().join(" ")
    })
}

/// b, c, d in a block named "Tidy".
fn tidy(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let b = card(studio, cx, "b");
    click(cx, b, Modifiers::default());
    let d = card(studio, cx, "d");
    click(cx, d, Modifiers::shift());
    assert_eq!(chosen(studio, cx), "b c d");
    press(cx, "ctrl-g");
    assert!(studio.read_with(cx, |s, _| s.step_name.is_some()));
    press(cx, "ctrl-a");
    cx.simulate_input("Tidy");
    press(cx, "enter");
    assert_eq!(blocks(studio, cx), ["Tidy*: b c d"]);
}

fn put_together_and_taken_apart(cx: &mut TestAppContext, view: View) {
    let (studio, cx) = open(cx, view);
    tidy(&studio, cx);
    assert_eq!(shown(&studio, cx), "a b e");
    assert_eq!(chosen(&studio, cx), "b c d");
    // The keyboard is on the card again: it opens and folds.
    press(cx, "ctrl-.");
    assert_eq!(blocks(&studio, cx), ["Tidy: b c d"]);
    assert_eq!(shown(&studio, cx), "a b c d e");
    press(cx, "ctrl-.");
    assert_eq!(shown(&studio, cx), "a b e");
    // Two for the block and its name; folding is not an edit.
    press(cx, "ctrl-shift-g");
    assert!(blocks(&studio, cx).is_empty());
    assert_eq!(shown(&studio, cx), "a b c d e");
    press(cx, "ctrl-z");
    assert_eq!(blocks(&studio, cx), ["Tidy*: b c d"]);
    press(cx, "ctrl-z");
    press(cx, "ctrl-z");
    assert!(blocks(&studio, cx).is_empty());
    assert_eq!(order(&studio, cx), "a b c d e");
}

#[gpui::test]
fn steps_go_in_a_block_and_come_out_in_the_flowchart(cx: &mut TestAppContext) {
    put_together_and_taken_apart(cx, View::Flowchart);
}

#[gpui::test]
fn steps_go_in_a_block_and_come_out_in_the_list(cx: &mut TestAppContext) {
    put_together_and_taken_apart(cx, View::Steps);
}

#[gpui::test]
fn the_arrow_keys_pass_a_folded_block_as_one_card(cx: &mut TestAppContext) {
    for view in [View::Flowchart, View::Steps] {
        let (studio, cx) = open(cx, view);
        tidy(&studio, cx);
        press(cx, "down");
        assert_eq!(chosen(&studio, cx), "e");
        press(cx, "up");
        assert_eq!(chosen(&studio, cx), "b c d");
        press(cx, "up");
        assert_eq!(chosen(&studio, cx), "a");
    }
}

#[gpui::test]
fn a_double_click_opens_a_block_and_its_mark_folds_it(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, View::Flowchart);
    tidy(&studio, cx);
    let b = card(&studio, cx, "b");
    cx.simulate_event(gpui::MouseDownEvent {
        position: b,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_event(gpui::MouseUpEvent {
        position: b,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    draw(cx);
    assert_eq!(blocks(&studio, cx), ["Tidy: b c d"]);
    let block = studio.read_with(cx, |s, _| {
        let blocks = s.document.editable().unwrap().step_blocks();
        blocks[0].id.as_str().to_owned()
    });
    let mark = at(cx, &format!("block-fold-{block}"));
    click(cx, mark, Modifiers::default());
    assert_eq!(blocks(&studio, cx), ["Tidy*: b c d"]);
    let tag = at(cx, &format!("flowchart-fold-{block}"));
    click(cx, tag, Modifiers::default());
    assert_eq!(blocks(&studio, cx), ["Tidy: b c d"]);
}

#[gpui::test]
fn a_folded_block_moves_copies_and_goes_as_a_whole(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, View::Flowchart);
    tidy(&studio, cx);
    press(cx, "alt-down");
    assert_eq!(order(&studio, cx), "a e b c d");
    assert_eq!(blocks(&studio, cx), ["Tidy*: b c d"]);
    // A step beside it jumps over the block.
    let e = card(&studio, cx, "e");
    click(cx, e, Modifiers::default());
    press(cx, "alt-down");
    assert_eq!(order(&studio, cx), "a b c d e");
    let b = card(&studio, cx, "b");
    click(cx, b, Modifiers::default());
    press(cx, "ctrl-c");
    press(cx, "ctrl-v");
    let all = blocks(&studio, cx);
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(
        all.iter().all(|block| block.starts_with("Tidy*")),
        "{all:?}"
    );
    press(cx, "ctrl-z");
    let b = card(&studio, cx, "b");
    click(cx, b, Modifiers::default());
    press(cx, "delete");
    assert_eq!(order(&studio, cx), "a e");
    press(cx, "ctrl-z");
    assert_eq!(blocks(&studio, cx), ["Tidy*: b c d"]);
}

#[gpui::test]
fn a_folded_block_is_dragged_past_a_step(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, View::Steps);
    tidy(&studio, cx);
    let from = card(&studio, cx, "b");
    let to = card(&studio, cx, "a") - gpui::point(px(0.), px(18.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        from - gpui::point(px(0.), px(12.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    draw(cx);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    draw(cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    draw(cx);
    assert_eq!(order(&studio, cx), "b c d a e");
    assert_eq!(blocks(&studio, cx), ["Tidy*: b c d"]);
}

#[gpui::test]
fn steps_beside_a_block_go_into_it_and_others_are_refused(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, View::Flowchart);
    tidy(&studio, cx);
    let e = card(&studio, cx, "e");
    click(cx, e, Modifiers::shift());
    assert_eq!(chosen(&studio, cx), "b c d e");
    press(cx, "ctrl-g");
    assert_eq!(blocks(&studio, cx), ["Tidy*: b c d e"]);
    press(cx, "ctrl-shift-g");
    // Not beside each other.
    let a = card(&studio, cx, "a");
    click(cx, a, Modifiers::default());
    let c = card(&studio, cx, "c");
    click(cx, c, Modifiers::control());
    press(cx, "ctrl-g");
    assert!(blocks(&studio, cx).is_empty());
    let says = studio.read_with(cx, |s, _| s.block_reason(Cmd::MakeBlock));
    assert_eq!(
        says,
        Some("Choose steps that stand directly after each other.")
    );
}

#[gpui::test]
fn a_step_that_is_shown_opens_the_block_around_it(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, View::Flowchart);
    tidy(&studio, cx);
    studio.update_in(cx, |s, w, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(id("c"));
        draft.additional_steps.clear();
        s.focus_selection(w, c);
        c.notify();
    });
    draw(cx);
    assert_eq!(blocks(&studio, cx), ["Tidy: b c d"]);
    assert_eq!(chosen(&studio, cx), "c");
}

#[gpui::test]
fn a_block_passes_an_open_block_whole(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, View::Flowchart);
    studio.update_in(cx, |s, _, c| {
        let draft = s.document.editable_mut().unwrap();
        for (name, steps) in [("One", ["a", "b"]), ("Two", ["c", "d"])] {
            let command = lensweft_editor::Command::SetBlock {
                workflow: draft.document().id().clone(),
                revision: draft.document().revision(),
                block: None,
                name: name.into(),
                steps: steps.map(id).to_vec(),
            };
            draft.edit_steps(command).unwrap();
        }
        let first = draft.step_blocks().remove(0);
        draft.choose_block(&first);
        c.notify();
    });
    draw(cx);
    for (key, now) in [("alt-down", "c d a b e"), ("alt-up", "a b c d e")] {
        press(cx, key);
        let bodies = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.step_blocks().len(), 2, "{key}");
            let body = draft.document().body().iter();
            body.map(|node| node.id().as_str())
                .collect::<Vec<_>>()
                .join(" ")
        });
        assert_eq!(bodies, now, "{key}");
    }
}
