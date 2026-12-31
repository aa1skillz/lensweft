use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext, size};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value as Json, json};

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

fn text(value: &str) -> Json {
    json!({"kind": "literal", "value": {"type": "Text", "value": value}})
}

fn from(id: &str) -> Json {
    json!({"kind": "variable", "id": id})
}

fn action(id: &str, action: &str, inputs: Json, outputs: Json) -> Json {
    json!({"id": id, "kind": "action", "action": action, "version": 1, "label": id,
        "inputs": inputs, "outputs": outputs})
}

fn trim(id: &str, value: Json, to: &str) -> Json {
    action(id, "text.trim", json!({"text": value}), json!({"text": to}))
}

fn log(id: &str, message: Json) -> Json {
    action(id, "system.log", json!({"message": message}), json!({}))
}

fn split(id: &str, to: &str) -> Json {
    let inputs = json!({"text": text("one,two"), "delimiter": text(",")});
    action(id, "text.split", inputs, json!({"parts": to}))
}

fn var(id: &str, ty: &str) -> Json {
    json!({"id": id, "name": id, "type": ty, "scope": "local"})
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    }
}

fn open(
    cx: &mut TestAppContext,
    variables: Json,
    body: Json,
) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let wire = json!({"schema_version": 1, "workflow_id": "flow", "name": "Flow", "revision": 1,
        "variables": variables, "resources": [], "subflows": [],
        "layout": {"positions": {}}, "body": body});
    let OpenedWorkflow::Editable(draft) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("it can be edited");
    };
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(1000.)));
    studio.update_in(cx, |s, w, c| {
        s.locale = Locale::En;
        w.activate_window();
        let mut draft = Draft::new(draft);
        draft.select_view(View::Flowchart);
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
    });
    draw(cx);
    (studio, cx)
}

fn choose(studio: &Entity<Studio>, cx: &mut VisualTestContext, steps: &[&str]) {
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(id(steps[0]));
        draft.additional_steps = steps[1..].iter().map(|step| id(step)).collect();
        c.notify();
    });
    draw(cx);
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector);
    let at = at.unwrap_or_else(|| panic!("{selector} is not there"));
    cx.simulate_click(at.center(), Modifiers::default());
    draw(cx);
}

fn wire(studio: &Entity<Studio>, cx: &VisualTestContext) -> Json {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        serde_json::from_slice(&draft.workflow_bytes()).unwrap()
    })
}

/// What is told beside the command, and the step with the mark.
fn refused(studio: &Entity<Studio>, cx: &VisualTestContext) -> Option<(String, Option<String>)> {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let words = s.refused(draft)?.words.to_string();
        let steps = subflow_steps::all(draft.document().body());
        let mut marked = steps
            .iter()
            .filter(|node| s.refused_mark(draft, node.id()).is_some());
        let first = marked.next().map(|node| node.id().as_str().to_owned());
        assert!(marked.next().is_none());
        Some((words, first))
    })
}

fn three(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    let variables = json!([var("a", "Text"), var("b", "Text")]);
    let body = json!([
        trim("first", text(" x "), "a"),
        trim("second", from("a"), "b"),
        log("say", from("b")),
    ]);
    open(cx, variables, body)
}

/// The steps become one card in one edit, and the name that is typed then is
/// the name of the subflow.
#[gpui::test]
fn chosen_steps_become_one_card_with_a_name(cx: &mut TestAppContext) {
    let (studio, cx) = three(cx);
    let before = wire(&studio, cx);
    choose(&studio, cx, &["first", "second"]);
    click(cx, "subflow-make");
    let after = wire(&studio, cx);
    assert_eq!(after["body"].as_array().unwrap().len(), 2);
    assert_eq!(after["body"][0]["kind"], "call");
    assert_eq!(after["body"][1]["id"], "say");
    assert_eq!(after["subflows"][0]["name"], "first → second");
    let inside = after["subflows"][0]["body"].as_array().unwrap();
    assert_eq!([&inside[0]["id"], &inside[1]["id"]], ["first", "second"]);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.additional_steps.is_empty());
        let call = draft.selected_node().unwrap();
        assert!(matches!(call, Node::Call { .. }));
    });
    assert!(cx.debug_bounds("step-name").is_some(), "it asks for a name");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Clean the text");
    cx.simulate_keystrokes("enter");
    draw(cx);
    let named = wire(&studio, cx);
    assert_eq!(named["subflows"][0]["name"], "Clean the text");
    assert!(named["body"][0].get("label").is_none());
    // The name is one Undo and the subflow another one.
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    assert_eq!(wire(&studio, cx)["subflows"][0]["name"], "first → second");
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    let mut undone = wire(&studio, cx);
    undone["revision"] = before["revision"].clone();
    assert_eq!(undone, before);
}

/// F2 names the card alone once another card runs the same subflow.
#[gpui::test]
fn a_subflow_that_two_cards_run_keeps_its_name(cx: &mut TestAppContext) {
    let (studio, cx) = three(cx);
    choose(&studio, cx, &["first", "second"]);
    click(cx, "subflow-make");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(wire(&studio, cx)["subflows"][0]["name"], "first → second");
    studio.update_in(cx, |s, w, c| s.execute(Cmd::Duplicate, w, c));
    draw(cx);
    cx.simulate_keystrokes("f2");
    draw(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Again");
    cx.simulate_keystrokes("enter");
    draw(cx);
    let after = wire(&studio, cx);
    assert_eq!(after["subflows"][0]["name"], "first → second");
    let labels: Vec<_> = { after["body"].as_array().unwrap().iter() }
        .filter(|step| step["kind"] == "call")
        .map(|step| step["label"].as_str())
        .collect();
    assert_eq!(labels.iter().flatten().count(), 1);
    assert!(labels.contains(&Some("Again")));
}

/// One step, or steps with another one between them, have no such command.
#[gpui::test]
fn only_steps_beside_each_other_can_be_one(cx: &mut TestAppContext) {
    let (studio, cx) = three(cx);
    let offered = |cx: &mut VisualTestContext| {
        let entry = studio.read_with(cx, |s, _| {
            assert_eq!(
                s.subflow_reason().is_none(),
                s.node_menu_entries().contains(&Cmd::MakeSubflow)
            );
            s.subflow_reason().is_none()
        });
        assert_eq!(cx.debug_bounds("subflow-make").is_some(), entry);
        entry
    };
    choose(&studio, cx, &["first"]);
    assert!(!offered(cx));
    choose(&studio, cx, &["first", "say"]);
    assert!(!offered(cx));
    choose(&studio, cx, &["say", "second", "first"]);
    assert!(offered(cx));
}

/// Nothing changes, the reason names the step and what it needs, and that step
/// has the mark. Another choice takes both away.
#[gpui::test]
fn a_refusal_says_why_and_marks_the_step(cx: &mut TestAppContext) {
    let variables = json!([
        var("items", "List"),
        var("item", "Text"),
        var("clean", "Text")
    ]);
    let body = json!([
        split("parts", "items"),
        log("hello", text("hello")),
        {"id": "each", "kind": "for_each", "label": "each", "items": "items", "item": "item",
            "body": [trim("tidy", from("item"), "clean"), log("say", from("clean"))]},
    ]);
    let (studio, cx) = open(cx, variables, body);
    let before = wire(&studio, cx);
    choose(&studio, cx, &["hello", "each"]);
    assert!(cx.debug_bounds("subflow-refused").is_none());
    click(cx, "subflow-make");
    assert_eq!(wire(&studio, cx), before);
    let (words, step) = refused(&studio, cx).unwrap();
    assert_eq!(
        words,
        "“each” needs “items”, and data of this kind cannot go into a subflow. Choose the step that makes it too."
    );
    assert_eq!(step.as_deref(), Some("each"));
    assert!(cx.debug_bounds("subflow-refused").is_some());
    assert!(cx.debug_bounds("r4-run-subflow-mark-each").is_some());
    // What it says to do works.
    choose(&studio, cx, &["parts", "hello", "each"]);
    assert!(refused(&studio, cx).is_none());
    assert!(cx.debug_bounds("subflow-refused").is_none());
    click(cx, "subflow-make");
    assert_eq!(wire(&studio, cx)["body"].as_array().unwrap().len(), 1);
}

/// Every reason that a person can meet here, in both languages.
#[gpui::test]
fn each_reason_is_about_the_right_step(cx: &mut TestAppContext) {
    let variables = json!([
        var("items", "List"),
        var("item", "Text"),
        var("found", "Text"),
        var("later", "Text"),
        {"id": "flag", "name": "flag", "type": "Boolean", "scope": "input"},
    ]);
    let body = json!([
        split("parts", "items"),
        {"id": "each", "kind": "for_each", "label": "each", "items": "items", "item": "item",
            "body": [
                log("say", from("item")),
                {"id": "ask", "kind": "if", "version": 2, "label": "ask", "condition": from("flag"),
                    "then": [{"id": "leave", "kind": "break", "version": 1, "label": "leave"}],
                    "else": []},
            ]},
        {"id": "maybe", "kind": "if", "version": 2, "label": "maybe", "condition": from("flag"),
            "then": [trim("find", text(" x "), "found")], "else": []},
        log("quiet", text("quiet")),
    ]);
    let (studio, cx) = open(cx, variables, body);
    choose(&studio, cx, &["say", "ask"]);
    studio.update_in(cx, |s, w, c| s.execute(Cmd::MakeSubflow, w, c));
    draw(cx);
    assert_eq!(
        refused(&studio, cx),
        Some((
            "“leave” belongs to the loop around these steps. Choose the whole loop.".into(),
            Some("leave".into())
        ))
    );
    // The rest is asked of the words alone: the editor has its own tests for
    // when it refuses.
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let steps = [id("maybe"), id("quiet")];
        let told = |reason: SubflowRefusal, locale| draft.why_no_subflow(&reason, &steps, locale);
        for locale in Locale::ALL {
            for reason in [
                SubflowRefusal::ConditionalOutput(id("found")),
                SubflowRefusal::TableResult(id("found")),
                SubflowRefusal::SharedInitialValue(id("found")),
                SubflowRefusal::CannotPass(id("found")),
            ] {
                let (words, step) = told(reason, locale);
                assert!(words.contains("found") && words.contains("find"), "{words}");
                assert_eq!(step, Some(id("find")));
            }
            for reason in [
                SubflowRefusal::Selection,
                SubflowRefusal::Name,
                SubflowRefusal::Identity(id("find")),
                SubflowRefusal::SubflowLimit,
                SubflowRefusal::PlanLimit,
                SubflowRefusal::WireLimit,
                SubflowRefusal::OuterJump,
                SubflowRefusal::BrowserTarget(id("nowhere")),
                SubflowRefusal::CannotPass(id("later")),
                SubflowRefusal::LoopValue(id("later")),
                SubflowRefusal::MissingInitialValue(id("later")),
                SubflowRefusal::SharedInitialValue(id("later")),
                SubflowRefusal::ConditionalOutput(id("later")),
                SubflowRefusal::TableResult(id("later")),
                SubflowRefusal::InvalidReplacement,
            ] {
                let (words, step) = told(reason.clone(), locale);
                assert!(!words.is_empty() && step.is_none(), "{reason:?}");
            }
        }
    });
}
