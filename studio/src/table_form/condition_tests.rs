//! The form of an If as a person uses it, for a new step and a saved one, and a
//! Try, which needs no form.
use super::*;
use lensweft_editor::{IfV2Condition, Retry};

const VALUES: [(&str, &str, &str); 4] = [
    ("who", "Customer", "Text"),
    ("count", "Orders", "Integer"),
    ("due", "Due date", "Date"),
    ("yes", "Paid", "Boolean"),
];

/// A workflow without steps that asks for four values.
fn opened(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, locale);
    exit(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    let variables =
        VALUES.map(|(id, name, ty)| json!({"id": id, "name": name, "type": ty, "scope": "input"}));
    let wire = json!({"schema_version": 1, "workflow_id": "check", "name": "Check", "revision": 1,
        "resources": [], "subflows": [], "layout": {"positions": {}}, "body": [],
        "variables": variables});
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Check", w, c);
    });
    settle(cx);
    (studio, cx)
}

fn add(cx: &mut VisualTestContext, words: &str) {
    picker(cx);
    cx.simulate_input(words);
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    click(cx, selector);
    settle(cx);
}

fn selected(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Node {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        draft.selected_node().expect("a chosen step").clone()
    })
}

fn condition(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> IfV2Condition {
    match selected(studio, cx) {
        Node::IfV2 { condition, .. } => condition,
        _ => panic!("an If"),
    }
}

fn undo_depth(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> usize {
    studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().editor().undo_depth()
    })
}

#[gpui::test]
fn an_if_with_two_rules_is_one_edit_and_opens_again(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    add(cx, "if");
    assert!(cx.debug_bounds("table-form").is_some());
    // One rule is not combined with another one and is not removed.
    assert!(cx.debug_bounds("condition-any").is_none());
    assert!(cx.debug_bounds("rule-0-remove").is_none());
    choose(&studio, cx, part(0, Part::Column), 1);
    choose(&studio, cx, part(0, Part::Operator), 4);
    write(&studio, cx, 0, 0, "10");
    press(cx, "condition-add-rule");
    choose(&studio, cx, part(1, Part::Column), 0);
    write(&studio, cx, 1, 0, "Lan");
    press(cx, "condition-any");
    assert_eq!(undo_depth(&studio, cx), 0);
    press(cx, APPLY);
    let made = condition(&studio, cx);
    let IfV2Condition::Rules(rules) = &made else {
        panic!("rules")
    };
    assert_eq!(rules.rule_match, RuleMatch::Any);
    let asked = rules.rules.iter().map(|one| one.source.as_str());
    assert_eq!(asked.collect::<Vec<_>>(), ["count", "who"]);
    assert_eq!(undo_depth(&studio, cx), 1);

    // Edit step brings the same rules back, and Apply without a change is no edit.
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    settle(cx);
    assert!(cx.debug_bounds("rule-1-remove").is_some());
    press(cx, APPLY);
    assert_eq!(condition(&studio, cx), made);
    assert_eq!(undo_depth(&studio, cx), 1);

    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    settle(cx);
    press(cx, "rule-1-remove");
    press(cx, APPLY);
    let IfV2Condition::Rules(rules) = condition(&studio, cx) else {
        panic!("rules")
    };
    assert_eq!(rules.rules.len(), 1);
    assert_eq!(undo_depth(&studio, cx), 2);
}

#[gpui::test]
fn a_yes_or_no_value_is_the_whole_condition(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::Vi);
    add(cx, "nếu");
    // Nothing chosen yet: Apply says so and changes nothing.
    press(cx, APPLY);
    assert!(problem(&studio, cx).is_some());
    assert_eq!(undo_depth(&studio, cx), 0);
    choose(&studio, cx, part(0, Part::Column), 3);
    assert!(cx.debug_bounds("rule-0-operator").is_none());
    press(cx, "condition-add-rule");
    assert!(cx.debug_bounds("rule-1-source").is_none());
    press(cx, APPLY);
    let IfV2Condition::Variable(id) = condition(&studio, cx) else {
        panic!("one value")
    };
    assert_eq!(id.as_str(), "yes");
    // The place after the four values is “always yes”.
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    settle(cx);
    choose(&studio, cx, part(0, Part::Column), 4);
    press(cx, APPLY);
    assert_eq!(condition(&studio, cx), IfV2Condition::Literal(true));
}

#[gpui::test]
fn a_try_stands_at_once_and_its_tries_are_set_in_the_panel(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    let tries = |cx: &mut VisualTestContext| match selected(&studio, cx) {
        Node::Try { retry, .. } => retry,
        _ => panic!("a Try"),
    };
    add(cx, "catch errors");
    let left = studio.read_with(cx, |s, c| {
        let picker = s.picker.as_ref()?;
        let first = picker.search_results(c).first().map(|entry| entry.id);
        Some((first, picker.error))
    });
    assert!(left.is_none(), "{left:?}");
    assert_eq!(tries(cx), Retry::ONCE);
    assert_eq!(undo_depth(&studio, cx), 1);
    studio.update_in(cx, |s, w, c| s.edit_step(w, c));
    settle(cx);
    assert!(cx.debug_bounds("try-then").is_some());
    assert!(cx.debug_bounds("try-wait-5").is_none());
    press(cx, "try-times-3");
    press(cx, "try-wait-5");
    assert_eq!(tries(cx), Retry::new(3, 5).unwrap());
    // The choice that is on already is no edit.
    press(cx, "try-times-3");
    assert_eq!(undo_depth(&studio, cx), 3);
    // One try has nothing to wait for.
    press(cx, "try-times-1");
    assert_eq!(tries(cx), Retry::ONCE);
}

#[gpui::test]
fn each_added_step_is_in_sight(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    for turn in 0..9 {
        add(cx, "catch errors");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.root().nodes.len(), turn + 1);
            let name = format!("node-{}", draft.selected.as_ref().unwrap().as_str());
            let card = s.canvas_controls.borrow()[&name].bounds.get();
            let view = s.flow_bounds().unwrap();
            let seen = card.top() >= view.top() && card.bottom() <= view.bottom();
            assert!(seen, "step {turn}: {card:?} in {view:?}");
        });
    }
}

#[gpui::test]
fn a_yes_or_no_value_is_the_whole_condition_then_add_to_no(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    add(cx, "if");
    choose(&studio, cx, part(0, Part::Column), 3);
    assert!(cx.debug_bounds("condition-words").is_none());
    press(cx, "condition-no-add");
    assert_eq!(undo_depth(&studio, cx), 1);
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert!(picker.searching());
        let last = picker.target.slot.scope.last().unwrap();
        assert!(last.branch == lensweft_editor::Branch::Else);
        assert_eq!(
            Some(&last.parent),
            s.document.editable().unwrap().selected.as_ref()
        );
    });
}

#[gpui::test]
fn branch_buttons_accept_tab_and_enter(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    add(cx, "if");
    choose(&studio, cx, part(0, Part::Column), 3);
    let stops = form(&studio, cx, |form, c| form.kind.blocks(c).pop().unwrap());
    assert_eq!(stops.len(), 3);
    cx.update(|w, c| w.focus(&stops[0], c));
    settle(cx);
    for stop in &stops[1..] {
        cx.simulate_keystrokes("tab");
        settle(cx);
        cx.update(|w, _| assert!(stop.is_rendered(w) && stop.is_focused(w)));
    }
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert_eq!(undo_depth(&studio, cx), 1);
    studio.read_with(cx, |s, _| {
        assert!(
            s.picker
                .as_ref()
                .unwrap()
                .target
                .slot
                .scope
                .last()
                .unwrap()
                .branch
                == lensweft_editor::Branch::Else
        )
    });
}
