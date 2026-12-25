use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use lensweft_editor::{
    EditorSession, IfV2Condition, Scalar, Scope, Variable, WorkflowDocument,
    workflow::WorkflowDraft,
};
use std::collections::BTreeSet;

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

fn fork(name: &str, then_body: Vec<Node>, else_body: Vec<Node>) -> Node {
    Node::IfV2 {
        id: id(name),
        condition: IfV2Condition::Variable(id("flag")),
        then_body,
        else_body,
    }
}

/// 1 first, 2 outer { 3 a, 4 inner { 5 b, 6 c | }, 7 d | 8 e }, 9 other { 10 f | }, 11 last
fn nested() -> Vec<Node> {
    let inner = fork("inner", vec![log("b"), log("c")], vec![]);
    vec![
        log("first"),
        fork("outer", vec![log("a"), inner, log("d")], vec![log("e")]),
        fork("other", vec![log("f")], vec![]),
        log("last"),
    ]
}

fn draft(nodes: Vec<Node>) -> Draft {
    let flag = Variable {
        id: id("flag"),
        name: "Flag".into(),
        ty: Scalar::Boolean,
        scope: Scope::Input,
    };
    let doc = WorkflowDocument::with_variables(id("folds"), 0, nodes, vec![flag]).unwrap();
    let mut draft = Draft::new(WorkflowDraft::new("Folds", EditorSession::new(doc)));
    draft.select_view(View::Steps);
    draft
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

fn open(cx: &mut TestAppContext, nodes: Vec<Node>) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        w.activate_window();
        let document = Document::Editable(Box::new(draft(nodes)));
        s.replace_document(document, "", w, c);
    });
    draw(cx);
    (studio, cx)
}

/// The steps that have a row, in the words of their ids.
fn shown(studio: &Entity<Studio>, cx: &VisualTestContext) -> BTreeSet<String> {
    studio.read_with(cx, |s, _| {
        let controls = s.canvas_controls.borrow();
        let nodes = controls.values().filter_map(|card| card.node.as_ref());
        nodes.map(|id| id.as_str().to_owned()).collect()
    })
}

fn names(names: &str) -> BTreeSet<String> {
    names.split(' ').map(str::to_owned).collect()
}

fn selected(studio: &Entity<Studio>, cx: &VisualTestContext) -> String {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        draft.selected.as_ref().unwrap().as_str().to_owned()
    })
}

fn focused(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|w, c| {
        let controls = studio.read(c).canvas_controls.borrow();
        let card = controls.values().find(|card| card.focus.is_focused(w))?;
        Some(card.node.as_ref()?.as_str().to_owned())
    })
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let at = cx
        .debug_bounds(selector.to_owned().leak())
        .unwrap_or_else(|| panic!("{selector} is not there"))
        .center();
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
}

fn click_step(studio: &Entity<Studio>, cx: &mut VisualTestContext, step: &str) {
    let at = studio.read_with(cx, |s, _| {
        let controls = s.canvas_controls.borrow();
        controls[&format!("node-{step}")].bounds.get().center()
    });
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    draw(cx);
}

/// What the file and Undo know: nothing of a fold.
fn saved(studio: &Entity<Studio>, cx: &VisualTestContext) -> (Vec<u8>, usize, bool) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (
            draft.workflow_bytes(),
            draft.editor().undo_depth(),
            draft.is_dirty(),
        )
    })
}

const ALL: &str = "first outer a inner b c d e other f last";

#[test]
fn a_folded_step_keeps_the_numbers_and_the_line_of_the_steps_below() {
    use steps_projection::{Carries, Row, rows};
    let mut draft = draft(nested());
    let numbers = |draft: &Draft| -> Vec<_> {
        rows(
            draft.root(),
            &draft.folds(),
            steps_indent::Indent::root(900),
        )
        .iter()
        .filter_map(|row| match row {
            Row::Node { node, ordinal, .. } => Some((node.id().as_str().to_owned(), *ordinal)),
            _ => None,
        })
        .collect()
    };
    let before = numbers(&draft);
    draft.folded = [id("outer"), id("other")].into();
    let after = numbers(&draft);
    assert_eq!(
        after,
        [("first", 1), ("outer", 2), ("other", 9), ("last", 11)]
            .map(|(name, number)| (name.to_owned(), number))
    );
    assert!(after.iter().all(|row| before.contains(row)));
    let rows = rows(
        draft.root(),
        &draft.folds(),
        steps_indent::Indent::root(900),
    );
    assert!(!rows.iter().any(|row| matches!(row, Row::Heading { .. })));
    for row in &rows {
        match row {
            Row::Slot { below_branch, .. } => assert!(!below_branch, "no room for a branch"),
            Row::Node { node, rails, .. } => {
                let followed = node.id().as_str() != "last";
                assert_eq!(rails.below.is_some(), followed);
                if steps_fold::holds_steps(node) {
                    assert!(matches!(rails.below, Some(Carries::Branch)));
                }
            }
            Row::Block { .. } => panic!("no block here"),
            Row::Heading { .. } => {}
        }
    }
}

#[gpui::test]
fn left_and_right_fold_before_they_leave_or_enter(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, nested());
    let before = saved(&studio, cx);
    assert_eq!(shown(&studio, cx), names(ALL));
    press(cx, "home down down down down");
    assert_eq!(selected(&studio, cx), "b");
    // A step without others inside goes out to the one around it at once.
    press(cx, "left");
    assert_eq!(selected(&studio, cx), "inner");
    assert_eq!(shown(&studio, cx), names(ALL));
    press(cx, "left");
    assert_eq!(selected(&studio, cx), "inner");
    assert_eq!(
        shown(&studio, cx),
        names("first outer a inner d e other f last")
    );
    press(cx, "down");
    assert_eq!(selected(&studio, cx), "d", "over what is away");
    press(cx, "up left");
    assert_eq!(selected(&studio, cx), "outer");
    press(cx, "left left");
    assert_eq!(selected(&studio, cx), "outer", "nothing around it");
    assert_eq!(shown(&studio, cx), names("first outer other f last"));
    press(cx, "right");
    // What was folded inside stays so.
    assert_eq!(
        shown(&studio, cx),
        names("first outer a inner d e other f last")
    );
    press(cx, "right");
    assert_eq!(selected(&studio, cx), "a");
    assert_eq!(focused(&studio, cx).as_deref(), Some("a"));
    assert_eq!(saved(&studio, cx), before);
}

#[gpui::test]
fn the_mark_on_the_line_folds_and_the_selection_moves_out(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, nested());
    let before = saved(&studio, cx);
    click_step(&studio, cx, "b");
    cx.simulate_keystrokes("shift-down");
    draw(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(s.document.editable().unwrap().additional_steps.len(), 1);
    });
    click(cx, "steps-fold-outer");
    assert_eq!(shown(&studio, cx), names("first outer other f last"));
    assert_eq!(selected(&studio, cx), "outer");
    assert_eq!(focused(&studio, cx).as_deref(), Some("outer"));
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        // Delete and Copy never reach a step that nobody sees.
        assert!(draft.additional_steps.is_empty());
        let words = s.folded_words(draft, &draft.root().nodes[1]);
        assert_eq!(words.as_deref(), Some("6 steps inside"));
    });
    // Folding another one leaves the selection where it is.
    click(cx, "steps-fold-other");
    assert_eq!(selected(&studio, cx), "outer");
    assert_eq!(shown(&studio, cx), names("first outer other last"));
    click(cx, "steps-fold-other");
    click(cx, "steps-fold-outer");
    assert_eq!(shown(&studio, cx), names(ALL));
    assert_eq!(saved(&studio, cx), before);
}

#[gpui::test]
fn a_step_that_gets_selected_comes_back_with_the_keyboard(cx: &mut TestAppContext) {
    // Enough rows for the list to scroll, and for its indexed form.
    for steps in [30, 120] {
        let mut nodes = nested();
        nodes.extend((0..steps).map(|at| log(&format!("more_{at}"))));
        nodes.push(fork("tail", vec![log("deep")], vec![]));
        let (studio, cx) = open(cx, nodes);
        press(cx, "home down left end left left");
        assert_eq!(selected(&studio, cx), "tail");
        assert!(!shown(&studio, cx).contains("deep"));
        press(cx, "home");
        // As a problem or a result does it.
        studio.update_in(cx, |s, w, c| {
            s.document.editable_mut().unwrap().selected = Some(id("deep"));
            s.focus_selection(w, c);
            c.notify();
        });
        draw(cx);
        draw(cx);
        let rows = shown(&studio, cx);
        assert!(rows.contains("deep") && !rows.contains("a"), "only its own");
        assert_eq!(focused(&studio, cx).as_deref(), Some("deep"));
        studio.read_with(cx, |s, _| {
            let row = s.canvas_controls.borrow()["node-deep"].bounds.get();
            assert!(
                s.clear_view().contains(&row.center()),
                "{steps}: out of view"
            );
        });
    }
}

#[gpui::test]
fn the_menu_and_the_search_offer_only_the_folds_that_do_something(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, nested());
    let offers = |cx: &VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            draft.fold_commands().map(Cmd::id).collect::<Vec<_>>()
        })
    };
    click_step(&studio, cx, "a");
    assert_eq!(offers(cx), ["view.fold-others"]);
    let run = |cx: &mut VisualTestContext, command| {
        studio.update_in(cx, |s, w, c| s.execute(command, w, c));
        draw(cx);
    };
    run(cx, Cmd::FoldOthers);
    assert_eq!(
        shown(&studio, cx),
        names("first outer a inner d e other last"),
        "the way to the step stays"
    );
    assert_eq!(focused(&studio, cx).as_deref(), Some("a"));
    assert_eq!(offers(cx), ["view.unfold-all"]);
    click_step(&studio, cx, "inner");
    assert_eq!(offers(cx), ["view.unfold", "view.unfold-all"]);

    // From the menu of the step, below a line of their own.
    press(cx, "shift-f10");
    let at = studio.read_with(cx, |s, _| {
        let entries = s.menu_entries(Menu::Node);
        entries.iter().position(|cmd| *cmd == Cmd::Unfold).unwrap()
    });
    studio.update_in(cx, |s, w, c| s.choose_menu(at, w, c));
    draw(cx);
    assert_eq!(
        shown(&studio, cx),
        names("first outer a inner b c d e other last")
    );
    run(cx, Cmd::UnfoldAll);
    assert_eq!(shown(&studio, cx), names(ALL));

    // The canvas folds the same steps.
    run(cx, Cmd::Fold);
    assert!(!shown(&studio, cx).contains("b"));
    press(cx, "alt-1");
    assert!(!shown(&studio, cx).contains("b"));
    assert!(!offers(cx).is_empty());
    run(cx, Cmd::UnfoldAll);
    assert_eq!(shown(&studio, cx), names(ALL));
    press(cx, "home down down down down");
    assert_eq!(selected(&studio, cx), "b");
    press(cx, "alt-3");
    assert!(shown(&studio, cx).contains("b"), "it is selected");
}

#[gpui::test]
fn the_key_of_the_list_puts_the_keyboard_in_it(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, nested());
    click_step(&studio, cx, "a");
    studio.update_in(cx, |s, w, c| w.focus(&s.file_trigger.clone(), c));
    press(cx, "alt-1 alt-3");
    assert_eq!(focused(&studio, cx), None, "a change of view leaves it");
    press(cx, "alt-3");
    assert_eq!(focused(&studio, cx).as_deref(), Some("a"));
    // Also from the search of Actions, and past a panel in a small window.
    press(cx, "ctrl-b ctrl-b");
    studio.update_in(cx, |s, w, c| {
        assert!(s.library_search.focus_handle(c).is_focused(w));
    });
    press(cx, "alt-3");
    assert_eq!(focused(&studio, cx).as_deref(), Some("a"));
    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    press(cx, "ctrl-b");
    assert!(studio.read_with(cx, |s, _| s.workbench.drawer.is_some()));
    press(cx, "alt-3");
    assert!(studio.read_with(cx, |s, _| s.workbench.drawer.is_none()));
    assert_eq!(focused(&studio, cx).as_deref(), Some("a"));
    press(cx, "down");
    assert_eq!(selected(&studio, cx), "inner");
}

/// A run can stop at any step, and its marks stand on the rows.
#[gpui::test]
fn every_step_has_its_row_while_a_run_shows(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, nested());
    press(cx, "home down left");
    let away = names("first outer other f last");
    assert_eq!(shown(&studio, cx), away);
    click(cx, "runtime-v1-run");
    draw(cx);
    assert!(studio.read_with(cx, |s, _| s.in_memory.is_some()));
    assert_eq!(shown(&studio, cx), names(ALL));
    press(cx, "escape");
    assert!(studio.read_with(cx, |s, _| s.in_memory.is_none()));
    assert_eq!(shown(&studio, cx), away, "folded as before");
}

#[gpui::test]
fn a_key_held_down_does_not_fold_its_way_out(cx: &mut TestAppContext) {
    let (studio, cx) = open(cx, nested());
    press(cx, "home down down down down");
    for _ in 0..4 {
        cx.simulate_event(KeyDownEvent {
            keystroke: gpui::Keystroke::parse("left").unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
        draw(cx);
    }
    assert_eq!(selected(&studio, cx), "inner");
    assert_eq!(shown(&studio, cx), names(ALL));
}

#[gpui::test]
fn a_page_moves_by_what_the_list_shows(cx: &mut TestAppContext) {
    let nodes = (0..60).map(|at| log(&format!("step_{at:02}"))).collect();
    let (studio, cx) = open(cx, nodes);
    press(cx, "home pagedown");
    let first = selected(&studio, cx);
    let row = |cx: &VisualTestContext, step: &str| {
        studio.read_with(cx, |s, _| {
            let row = s.canvas_controls.borrow()[&format!("node-{step}")]
                .bounds
                .get();
            (row, s.clear_view())
        })
    };
    assert!(first.as_str() > "step_05", "{first}");
    let (at, view) = row(cx, &first);
    assert!(view.contains(&at.center()));
    press(
        cx,
        "pagedown pagedown pagedown pagedown pagedown pagedown pagedown",
    );
    assert_eq!(selected(&studio, cx), "step_59");
    press(
        cx,
        "pageup pageup pageup pageup pageup pageup pageup pageup",
    );
    assert_eq!(selected(&studio, cx), "step_00");
}
