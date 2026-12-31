use super::*;
use gpui::{EntityInputHandler, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use serde_json::{Value, json};

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn fixture() -> Draft {
    let wire = json!({
        "schema_version":1,"workflow_id":"flow","name":"Review","revision":1,
        "layout":{"positions":{}},"resources":[],
        "variables":[
            {"id":"team","name":"Team","type":"Text","scope":"input"},
            {"id":"backup","name":"Backup team","type":"Text","scope":"input"},
            {"id":"count","name":"Count","type":"Integer","scope":"input",
                "default":{"type":"Integer","value":7}},
            {"id":"flag","name":"Flag","type":"Boolean","scope":"input",
                "default":{"type":"Boolean","value":true}},
            {"id":"result","name":"Result","type":"Text","scope":"local"}
        ],
        "subflows":[{
            "id":"review","name":"Review queue","layout":{"positions":{}},
            "variables":[
                {"id":"in-mixed","name":"Message","type":"Text","scope":"input"},
                {"id":"in-text","name":"Message","type":"Text","scope":"input"},
                {"id":"in-count","name":"Limit","type":"Integer","scope":"input"},
                {"id":"in-flag","name":"Enabled","type":"Boolean","scope":"input"},
                {"id":"out-text","name":"Output","type":"Text","scope":"output"}
            ],
            "body":[]
        }],
        "body":[
            {"id":"call","kind":"call","version":1,"subflow":"review","inputs":{
                "in-mixed":{"kind":"text_parts","parts":[
                    {"kind":"text","id":"team"},{"kind":"literal","value":"{Te"},
                    {"kind":"literal","value":"am}"},{"kind":"text","id":"team"},
                    {"kind":"literal","value":""}]},
                "in-text":{"kind":"variable","id":"team"},
                "in-count":{"kind":"variable","id":"count"},
                "in-flag":{"kind":"variable","id":"flag"}
            },"outputs":{"out-text":"result"}},
            {"id":"other","kind":"call","version":1,"subflow":"review","inputs":{},"outputs":{}}
        ]
    });
    draft_from_bytes(&serde_json::to_vec(&wire).unwrap())
}

fn draft_from_bytes(bytes: &[u8]) -> Draft {
    let opened = decode(bytes).unwrap();
    let OpenedWorkflow::Editable(workflow) = opened else {
        panic!("editable Call fixture")
    };
    let mut draft = Draft::new(workflow);
    draft.selected = Some(id("call"));
    draft
}

fn call(draft: &Draft) -> (BTreeMap<Id, Input>, BTreeMap<Id, Id>) {
    let Some(Node::Call {
        inputs, outputs, ..
    }) = draft.node(&id("call"))
    else {
        panic!("missing Call")
    };
    (inputs.clone(), outputs.clone())
}

#[test]
fn call_form_apply_is_atomic_and_stale_target_cannot_edit_another_call() {
    let mut draft = fixture();
    let target = draft.binding_target().unwrap();
    let before = call(&draft);
    let mut proposed = before.0.clone();
    proposed.insert(id("in-count"), Input::Text("0".into()));
    assert_eq!(
        draft.set_call_inputs(&target, proposed.clone()),
        Err(Msg::BindingUnavailable)
    );
    assert_eq!(call(&draft), before);
    assert_eq!(draft.editor().undo_depth(), 0);

    proposed.insert(id("in-count"), Input::Integer(0));
    proposed.insert(id("in-flag"), Input::Boolean(false));
    proposed.insert(id("in-text"), Input::Text(String::new()));
    draft.selected = Some(id("other"));
    assert_eq!(
        draft.set_call_inputs(&target, proposed.clone()),
        Err(Msg::FormStale)
    );
    draft.selected = Some(id("call"));
    assert_eq!(draft.set_call_inputs(&target, proposed.clone()), Ok(true));
    assert_eq!(call(&draft), (proposed, before.1.clone()));
    assert_eq!(draft.editor().undo_depth(), 1);
    assert_eq!(
        draft.set_call_inputs(&target, before.0.clone()),
        Err(Msg::FormStale)
    );
    draft.undo().unwrap();
    assert_eq!(call(&draft), before);
    assert_eq!(draft.editor().undo_depth(), 0);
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

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    // The chosen call shows its inputs already; this goes into them.
    if selector == "edit-call-inputs" {
        cx.update(|window, app| {
            let studio = window.root::<Studio>().flatten().expect("Studio window");
            studio.update(app, |studio, cx| studio.edit_step(window, cx));
        });
        draw(cx);
        return;
    }
    // A form that is as the step is has no buttons at its end.
    if selector == "commit-insert" && cx.debug_bounds(selector).is_none() {
        cx.update(|window, app| {
            let studio = window.root::<Studio>().flatten().expect("Studio window");
            assert!(!studio.read(app).form_waits(app));
        });
        return;
    }
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not rendered"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

fn mount(app: &mut TestAppContext, draft: Draft) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |studio, window, cx| {
        studio.replace_document(Document::Editable(Box::new(draft)), "", window, cx);
        studio.document.editable_mut().unwrap().selected = Some(id("call"));
        window.activate_window();
        cx.notify();
    });
    draw(cx);

    (studio, cx)
}

fn properties_show(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> bool {
    studio.update_in(cx, |studio, window, _| {
        studio.show_panel(Panel::Properties, window)
    })
}

#[gpui::test]
fn call_form_keyboard_properties_focus_follows_selection(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture());
    let call = id("call");
    let other = id("other");
    if properties_show(&studio, cx) {
        cx.simulate_keystrokes("ctrl-alt-b");
        draw(cx);
    }
    assert!(!properties_show(&studio, cx));

    studio.update_in(cx, |studio, _, cx| {
        let draft = studio.document.editable_mut().unwrap();
        draft.select_steps(&other, true, false);
        assert_eq!(draft.selected.as_ref(), Some(&call));
        assert!(draft.additional_steps.contains(&other));
        cx.notify();
    });
    draw(cx);
    cx.simulate_keystrokes("ctrl-alt-b");
    draw(cx);
    assert!(properties_show(&studio, cx));
    assert!(cx.debug_bounds("edit-call-inputs").is_none());
    cx.update(|window, cx| {
        let focus = &studio.read(cx).properties_trigger;
        assert!(focus.is_rendered(window) && focus.is_focused(window));
    });

    cx.simulate_keystrokes("ctrl-alt-b");
    draw(cx);
    assert!(!properties_show(&studio, cx));
    studio.update_in(cx, |studio, _, cx| {
        studio
            .document
            .editable_mut()
            .unwrap()
            .select_steps(&call, false, false);
        cx.notify();
    });
    draw(cx);
    cx.simulate_keystrokes("ctrl-alt-b");
    draw(cx);
    assert!(cx.debug_bounds("call-inputs").is_some());
    assert!(cx.debug_bounds("edit-call-inputs").is_none());
    cx.update(|window, cx| {
        let studio = studio.read(cx);
        let first = form(studio).controls(cx)[0].clone();
        assert!(first.is_rendered(window) && first.is_focused(window));
    });
}

#[gpui::test]
fn call_form_edits_existing_call_through_native_properties(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture());
    let original = call(&fixture());

    click(cx, "edit-call-inputs");
    click(cx, "call-control-in-text-variable");
    assert!(cx.debug_bounds("call-choice-in-text-team").is_some());
    assert!(cx.debug_bounds("call-choice-in-text-count").is_none());
    click(cx, "call-choice-in-text-backup");
    click(cx, "cancel-insert");
    studio.read_with(cx, |studio, _| {
        assert!(studio.no_open_form());
        assert_eq!(call(studio.document.editable().unwrap()), original);
    });

    click(cx, "edit-call-inputs");
    click(cx, "call-control-in-text-fixed");
    click(cx, "call-control-in-count-fixed");
    cx.simulate_input("oops");
    click(cx, "commit-insert");
    assert!(cx.update(|window, _| {
        window
            .debug_a11y_tree_json()
            .unwrap()
            .contains("Enter a whole number in the Integer range.")
    }));
    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft), original);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    click(cx, "call-control-in-count-fixed");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("0");
    click(cx, "call-control-in-flag-fixed");
    click(cx, "call-control-in-flag-false");
    click(cx, "commit-insert");
    studio.read_with(cx, |studio, _| {
        assert!(studio.no_open_form());
        let draft = studio.document.editable().unwrap();
        let (inputs, outputs) = call(draft);
        assert_eq!(inputs[&id("in-count")], Input::Integer(0));
        assert_eq!(inputs[&id("in-flag")], Input::Boolean(false));
        assert_eq!(inputs[&id("in-text")], Input::Text(String::new()));
        assert_eq!(inputs[&id("in-mixed")], original.0[&id("in-mixed")]);
        assert_eq!(outputs, original.1);
        assert_eq!(draft.editor().undo_depth(), 1);
        let saved: Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
        assert_eq!(saved["variables"][2]["default"]["value"], 7);
    });

    click(cx, "edit-call-inputs");
    click(cx, "call-control-in-text-variable");
    click(cx, "call-choice-in-text-backup");
    click(cx, "commit-insert");
    studio.read_with(cx, |studio, _| {
        let (inputs, _) = call(studio.document.editable().unwrap());
        assert_eq!(inputs[&id("in-text")], Input::Variable(id("backup")));
    });
}

fn form(studio: &Studio) -> &CallForm {
    let Phase::Call(form) = &studio.picker.as_ref().unwrap().phase else {
        panic!("open Call form");
    };
    form
}

#[gpui::test]
fn call_form_compact_scrolls_by_wheel_and_reveals_final_keyboard_control(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture());
    click(cx, "edit-call-inputs");
    assert!(cx.debug_bounds("call-scrollbar").is_none());

    cx.simulate_resize(size(px(640.), px(430.)));
    draw(cx);
    click(cx, "edit-call-inputs");
    let viewport = cx.debug_bounds("call-inputs").unwrap();
    let rail = cx.debug_bounds("call-scrollbar").unwrap();
    assert_eq!(rail.top(), viewport.top());
    assert_eq!(rail.bottom(), viewport.bottom());
    assert_eq!(rail.right(), viewport.right());
    // Nothing changed, so there is nothing to take back or apply.
    assert!(cx.debug_bounds("cancel-insert").is_none());
    assert!(cx.debug_bounds("commit-insert").is_none());

    let final_unset = "call-control-in-flag-unset";
    assert!(cx.debug_bounds(final_unset).unwrap().bottom() > viewport.bottom());
    for delta in [-500., 500.] {
        cx.simulate_event(ScrollEvent {
            position: viewport.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        draw(cx);
        let offset = studio.read_with(cx, |studio, _| form(studio).scroll.offset().y);
        if delta < 0. {
            assert!(offset < px(0.));
            assert!(cx.debug_bounds(final_unset).unwrap().bottom() <= viewport.bottom());
        } else {
            assert_eq!(offset, px(0.));
        }
    }

    let (steps, last_fixed) = studio.read_with(cx, |studio, cx| {
        let form = form(studio);
        let last = &form.ports.last().unwrap().fixed;
        let index = form
            .controls(cx)
            .iter()
            .position(|stop| stop == last)
            .unwrap();
        (index, last.clone())
    });
    for _ in 0..steps {
        cx.simulate_keystrokes("tab");
        draw(cx);
    }
    assert!(cx.update(|window, _| last_fixed.is_focused(window)));
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.update(|window, cx| {
        let form = form(studio.read(cx));
        assert!(form.ports.last().unwrap().boolean_focus[1].is_focused(window));
        assert!(form.scroll.offset().y < px(0.));
    });
    let viewport = cx.debug_bounds("call-inputs").unwrap();
    let cancel = cx.debug_bounds("cancel-insert").unwrap();
    let apply = cx.debug_bounds("commit-insert").unwrap();
    for button in [cancel, apply] {
        assert!(button.top() >= viewport.bottom() && button.bottom() <= px(430.));
    }
    let focused = cx.debug_bounds("call-control-in-flag-true").unwrap();
    let clearance = px(metrics::FOCUS * 2.);
    assert!(focused.top() - clearance >= viewport.top());
    assert!(focused.bottom() + clearance <= viewport.bottom());
    assert!(focused.right() + clearance <= rail.left());

    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(cx.update(|window, cx| {
        studio
            .read(cx)
            .picker
            .as_ref()
            .unwrap()
            .cancel
            .is_focused(window)
    }));
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(cx.update(|window, cx| {
        studio
            .read(cx)
            .picker
            .as_ref()
            .unwrap()
            .submit
            .is_focused(window)
    }));
    assert_eq!(cx.debug_bounds("cancel-insert"), Some(cancel));
    assert_eq!(cx.debug_bounds("commit-insert"), Some(apply));

    cx.simulate_resize(size(px(1440.), px(900.)));
    draw(cx);
    assert!(cx.debug_bounds("call-scrollbar").is_none());
    studio.read_with(cx, |studio, _| {
        let scroll = &form(studio).scroll;
        assert_eq!(scroll.max_offset().y, px(0.));
        assert_eq!(scroll.offset().y, px(0.));
    });
}

#[gpui::test]
fn call_form_shares_choices_and_retires_focus_when_switching_ports(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture());
    let original = call(&fixture());
    click(cx, "edit-call-inputs");
    let base_controls = studio.read_with(cx, |studio, cx| {
        let form = form(studio);
        let [mixed, text, count, _] = form.ports.as_slice() else {
            panic!("expected fixture ports");
        };
        assert!(Rc::ptr_eq(&mixed.choices, &text.choices));
        assert_ne!(text.choices.as_ref(), count.choices.as_ref());
        assert_eq!(text.choices.len(), 2);
        assert_eq!(form.variable_labels.len(), 5);
        assert!(form.variable_picker.is_none());
        form.controls(cx).len()
    });
    cx.update(|window, _| {
        let tree = window.debug_a11y_tree_json().unwrap();
        assert!(tree.contains("Message · in-mixed"));
        assert!(tree.contains("Message · in-text"));
    });

    click(cx, "call-control-in-text-variable");
    let stale = studio.read_with(cx, |studio, _| {
        form(studio).variable_picker.as_ref().unwrap().controls[1].clone()
    });
    for _ in 0..3 {
        click(cx, "call-control-in-mixed-variable");
        assert!(cx.debug_bounds("call-choice-in-text-backup").is_none());
        assert!(cx.debug_bounds("call-choice-in-mixed-backup").is_some());
        studio.read_with(cx, |studio, cx| {
            let form = form(studio);
            assert_eq!(form.controls(cx).len(), base_controls + 2);
            assert!(!form.controls(cx).contains(&stale));
        });
        click(cx, "call-control-in-text-variable");
        assert!(cx.debug_bounds("call-choice-in-mixed-backup").is_none());
        assert!(cx.debug_bounds("call-choice-in-text-backup").is_some());
    }
    studio.update_in(cx, |studio, window, cx| {
        studio.change_call_control(&id("in-text"), &stale, &Edit::PickVariable(1), window, cx);
        let form = form(studio);
        assert_eq!(form.controls(cx).len(), base_controls + 2);
        assert!(!form.controls(cx).contains(&stale));
        assert_eq!(form.values(cx).unwrap(), original.0);
    });
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    studio.update_in(cx, |studio, window, _| {
        assert!(form(studio).variable_picker.as_ref().unwrap().controls[1].is_focused(window));
    });
    cx.simulate_keystrokes("enter");
    draw(cx);
    studio.update_in(cx, |studio, window, cx| {
        let form = form(studio);
        assert!(form.variable_picker.is_none());
        assert_eq!(form.controls(cx).len(), base_controls);
        assert!(form.ports[1].choose.is_focused(window));
        assert_eq!(
            form.values(cx).unwrap()[&id("in-text")],
            Input::Variable(id("backup"))
        );
        assert_eq!(call(studio.document.editable().unwrap()), original);
    });
    click(cx, "commit-insert");
    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft).0[&id("in-text")], Input::Variable(id("backup")));
        assert_eq!(call(draft).0[&id("in-mixed")], original.0[&id("in-mixed")]);
        assert_eq!(draft.editor().undo_depth(), 1);
    });
}

fn field(studio: &Studio, port: &str) -> Entity<TextInput> {
    form(studio)
        .ports
        .iter()
        .find(|p| p.id.as_str() == port)
        .unwrap()
        .field
        .clone()
        .unwrap()
}

#[gpui::test]
fn call_form_mixed_pickers_share_sources_and_only_allocate_for_the_active_port(
    app: &mut TestAppContext,
) {
    const EXTRA: usize = 24;
    let mut wire: Value = serde_json::from_slice(&fixture().workflow_bytes()).unwrap();
    for index in 0..EXTRA {
        wire["variables"].as_array_mut().unwrap().push(json!({
            "id": format!("source-{index}"), "name": format!("Source {index}"),
            "type": "Text", "scope": "input"
        }));
        wire["subflows"][0]["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "id": format!("port-{index}"), "name": format!("Port {index}"),
                "type": "Text", "scope": "input"
            }));
    }
    let draft = draft_from_bytes(&serde_json::to_vec(&wire).unwrap());
    let original = call(&draft);
    let (studio, cx) = mount(app, draft);
    click(cx, "edit-call-inputs");
    studio.read_with(cx, |studio, _| {
        let form = form(studio);
        let first = form.ports[0].text.as_ref().unwrap();
        assert_eq!(first.control_counts(), (7, 0)); // Two chips and three slots.
        let editors: Vec<_> = form
            .ports
            .iter()
            .filter_map(|port| port.text.as_ref())
            .collect();
        assert_eq!(editors.len(), EXTRA + 2);
        for editor in &editors[1..] {
            assert!(first.shares_choices(editor));
            assert_eq!(editor.control_counts(), (3, 0));
        }
    });

    // Open a typed query on the first port, then switch to the second port's
    // whole-variable picker. The retired query's callback cannot insert.
    click(cx, "call-control-in-mixed-fixed");
    cx.simulate_input("{");
    cx.simulate_input("team");
    draw(cx);
    assert!(cx.debug_bounds("call-text-in-mixed-choice-0").is_some());
    let (mixed, stale) = studio.read_with(cx, |studio, cx| {
        let input = field(studio, "in-mixed");
        let text = studio.call_text(&input, cx).unwrap();
        assert_eq!(text.control_counts(), (7, EXTRA + 4));
        (input, text.visit())
    });
    click(cx, "call-control-in-text-variable");
    assert!(cx.debug_bounds("call-text-in-mixed-choice-0").is_none());
    studio.update_in(cx, |studio, window, cx| {
        studio.change_call_text(log_parts::Change::Pick(0), &mixed, &stale, window, cx);
        let form = form(studio);
        assert_eq!(
            form.ports[0].text.as_ref().unwrap().control_counts(),
            (7, 0)
        );
        assert_eq!(
            form.variable_picker.as_ref().unwrap().controls.len(),
            EXTRA + 2
        );
        assert!(form.text_picker_port.is_none());
    });

    // Switch from a mixed manual picker to a typed query in another fixed
    // field without changing modes while the manual picker is open.
    click(cx, "call-control-in-text-fixed");
    click(cx, "call-text-in-text-insert-0");
    assert!(cx.debug_bounds("call-text-in-text-choice-0").is_some());
    studio.update_in(cx, |studio, window, cx| {
        let mixed = field(studio, "in-mixed");
        window.focus(&mixed.focus_handle(cx), cx);
    });
    cx.simulate_input("{");
    cx.simulate_input("backup");
    draw(cx);
    assert!(cx.debug_bounds("call-text-in-text-choice-0").is_none());
    studio.read_with(cx, |studio, _| {
        let form = form(studio);
        assert!(form.variable_picker.is_none());
        assert_eq!(form.text_picker_port, Some(0));
        assert_eq!(
            form.ports[0].text.as_ref().unwrap().control_counts(),
            (7, EXTRA + 4)
        );
        assert_eq!(
            form.ports[1].text.as_ref().unwrap().control_counts(),
            (3, 0)
        );
    });
    cx.simulate_keystrokes("enter");
    draw(cx);
    studio.read_with(cx, |studio, _| {
        let form = form(studio);
        assert!(form.text_picker_port.is_none());
        assert_eq!(
            form.ports[0].text.as_ref().unwrap().control_counts(),
            (9, 0)
        );
    });
    click(cx, "cancel-insert");
    studio.read_with(cx, |studio, _| {
        assert!(studio.no_open_form());
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft), original);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn call_form_composes_two_text_ports_and_applies_and_undoes_once(app: &mut TestAppContext) {
    use MessagePart::{Literal, Text};

    let (studio, cx) = mount(app, fixture());
    let original = call(&fixture());
    click(cx, "edit-call-inputs");
    assert!(cx.debug_bounds("call-text-in-mixed-chip-1").is_some());
    click(cx, "call-text-in-mixed-chip-1");
    cx.simulate_input(" Ω");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("Đội");
    draw(cx);

    click(cx, "call-control-in-text-fixed");
    cx.simulate_input("A");
    cx.simulate_input("{");
    cx.simulate_input("tea");
    draw(cx);
    assert!(cx.debug_bounds("call-text-in-text-choice-0").is_some());
    assert!(cx.debug_bounds("call-text-in-text-choice-2").is_none());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("call-text-in-text-choice-0").is_none());
    cx.simulate_input("B");
    cx.simulate_keystrokes("left tab enter");
    draw(cx);
    assert!(cx.debug_bounds("call-text-in-text-choice-0").is_some());
    cx.simulate_keystrokes("enter");
    draw(cx);
    cx.simulate_input(" / ");
    cx.simulate_input("{");
    cx.simulate_input("team");
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(cx.debug_bounds("call-text-in-text-chip-1").is_some());
    cx.simulate_keystrokes("backspace");
    draw(cx);
    assert!(cx.debug_bounds("call-text-in-text-chip-1").is_none());
    cx.simulate_input("{");
    cx.simulate_input("team");
    draw(cx);
    click(cx, "call-text-in-text-choice-0");

    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft), original);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    click(cx, "commit-insert");
    let applied = studio.read_with(cx, |studio, _| {
        assert!(studio.no_open_form());
        let draft = studio.document.editable().unwrap();
        let (inputs, outputs) = call(draft);
        assert_eq!(
            inputs[&id("in-text")],
            Input::TextParts(vec![
                Literal("A{tea".into()),
                Text(id("team")),
                Literal(" / ".into()),
                Text(id("team")),
                Literal("B".into()),
            ])
        );
        assert_eq!(
            inputs[&id("in-mixed")],
            Input::TextParts(vec![
                Text(id("team")),
                Literal(
                    "{Team} Ω
Đội"
                    .into()
                ),
            ])
        );
        assert_eq!(outputs, original.1);
        assert_eq!(draft.editor().undo_depth(), 1);
        (inputs, outputs)
    });
    click(cx, "edit-call-inputs");
    assert!(cx.debug_bounds("call-text-in-text-chip-1").is_some());
    click(cx, "commit-insert");
    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft), applied);
        assert_eq!(draft.editor().undo_depth(), 1);
    });
    studio.update_in(cx, |studio, window, cx| {
        studio.execute(palette::Command::Undo, window, cx);
    });
    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft), original);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn call_form_composes_prior_scalars_with_only_a_text_input(app: &mut TestAppContext) {
    use MessagePart::{Boolean, Date, Integer, Literal};

    let set = |step, destination, ty, value: Value| {
        json!({"id":step,"kind":"action","action":"var.set","version":2,
            "inputs":{"value":{"kind":"literal","value":{"type":ty,"value":value}}},
            "outputs":{"value":destination}})
    };
    let wire = json!({
        "schema_version":1,"workflow_id":"flow","name":"Review","revision":1,
        "layout":{"positions":{}},"resources":[],
        "variables":[
            {"id":"count","name":"Count","type":"Integer","scope":"local"},
            {"id":"flag","name":"Flag","type":"Boolean","scope":"output"},
            {"id":"day","name":"Day","type":"Date","scope":"local"},
            {"id":"later","name":"Later","type":"Integer","scope":"local"},
            {"id":"conditional","name":"Conditional","type":"Boolean","scope":"local"},
            {"id":"own","name":"Own destination","type":"Integer","scope":"local"},
            {"id":"path","name":"Path","type":"FilePath","scope":"input"}
        ],
        "subflows":[{
            "id":"review","name":"Review queue","layout":{"positions":{}},
            "variables":[
                {"id":"in-text","name":"Message","type":"Text","scope":"input"},
                {"id":"out-count","name":"Output","type":"Integer","scope":"output"}
            ],
            "body":[set("set-out","out-count","Integer",json!(9))]
        }],
        "body":[
            set("set-count","count","Integer",json!(7)),
            set("set-flag","flag","Boolean",json!(true)),
            {"id":"parse-day","kind":"action","action":"date.parse","version":1,
                "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":"2024-02-29"}},
                    "format":{"kind":"literal","value":{"type":"Text","value":"yyyy-MM-dd"}}
                },"outputs":{"date":"day"}},
            {"id":"branch","kind":"if","version":2,
                "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
                "then":[set("set-conditional","conditional","Boolean",json!(true))],"else":[]},
            set("set-own","own","Integer",json!(8)),
            {"id":"call","kind":"call","version":1,"subflow":"review",
                "inputs":{},"outputs":{"out-count":"own"}},
            set("set-later","later","Integer",json!(10))
        ]
    });
    let draft = draft_from_bytes(&serde_json::to_vec(&wire).unwrap());
    let outputs = call(&draft).1;
    let (studio, cx) = mount(app, draft);

    click(cx, "edit-call-inputs");
    assert!(cx.debug_bounds("call-control-in-text-variable").is_none());
    click(cx, "call-control-in-text-fixed");
    cx.simulate_input("Review ");
    for choice in [
        "call-text-in-text-choice-0",
        "call-text-in-text-choice-1",
        "call-text-in-text-choice-2",
        "call-text-in-text-choice-0",
    ] {
        click(cx, "call-text-in-text-insert-0");
        assert!(cx.debug_bounds("call-text-in-text-choice-3").is_none());
        click(cx, choice);
    }
    assert!(cx.debug_bounds("call-text-in-text-chip-3").is_some());
    click(cx, "commit-insert");
    let expected = (
        BTreeMap::from([(
            id("in-text"),
            Input::TextParts(vec![
                Literal("Review ".into()),
                Integer(id("count")),
                Boolean(id("flag")),
                Date(id("day")),
                Integer(id("count")),
            ]),
        )]),
        outputs,
    );
    let saved = studio.read_with(cx, |studio, _| {
        assert!(studio.no_open_form());
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft), expected);
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.workflow_bytes()
    });
    let reopened = draft_from_bytes(&saved);
    assert_eq!(call(&reopened), expected);
    studio.update_in(cx, |studio, window, cx| {
        studio.replace_document(Document::Editable(Box::new(reopened)), "", window, cx);
        studio.document.editable_mut().unwrap().selected = Some(id("call"));
        cx.notify();
    });
    draw(cx);
    click(cx, "edit-call-inputs");
    assert!(cx.debug_bounds("call-text-in-text-chip-3").is_some());
    click(cx, "commit-insert");
    studio.read_with(cx, |studio, _| {
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft), expected);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn call_form_retires_stale_text_query_and_ime_then_can_cancel(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture());
    let original = call(&fixture());
    click(cx, "edit-call-inputs");
    click(cx, "call-control-in-text-fixed");
    cx.simulate_input("A");
    cx.simulate_input("{");
    cx.simulate_input("tea");
    draw(cx);
    let (input, stale) = studio.read_with(cx, |studio, cx| {
        let input = field(studio, "in-text");
        let stale = studio.call_text(&input, cx).unwrap().visit();
        (input, stale)
    });
    cx.simulate_keystrokes("home");
    studio.update_in(cx, |studio, window, cx| {
        studio.change_call_text(log_parts::Change::Pick(0), &input, &stale, window, cx);
        assert_eq!(input.read(cx).value(), "A{tea");
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "Độ", None, window, cx);
        });
    });
    draw(cx);
    cx.simulate_keystrokes("enter escape");
    click(cx, "commit-insert");
    studio.read_with(cx, |studio, cx| {
        assert!(studio.picker.is_some());
        assert!(input.read(cx).is_composing());
        assert_eq!(call(studio.document.editable().unwrap()), original);
    });
    studio.update_in(cx, |_, window, cx| {
        input.update(cx, |input, cx| input.unmark_text(window, cx));
    });
    draw(cx);
    assert!(cx.debug_bounds("call-text-in-text-suggestion-3").is_some());
    click(cx, "call-text-in-text-suggestion-3");
    assert!(cx.debug_bounds("call-text-in-text-suggestion-3").is_none());
    click(cx, "call-text-in-text-insert-0");
    assert!(cx.debug_bounds("call-text-in-text-choice-3").is_some());
    click(cx, "cancel-insert");
    studio.read_with(cx, |studio, _| {
        assert!(studio.no_open_form());
        let draft = studio.document.editable().unwrap();
        assert_eq!(call(draft), original);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
}

fn canvas_fixture() -> Draft {
    let mut wire: Value = serde_json::from_slice(&fixture().workflow_bytes()).unwrap();
    let hidden = json!({"kind":"literal","value":{"type":"Text","value":"hidden-synthetic-value"}});
    wire["subflows"][0]["body"] = json!([
        {"id":"prepare","kind":"action","action":"system.log","version":1,
         "inputs":{"message":hidden},"outputs":{}},
        {"id":"finish","kind":"action","action":"var.set","version":2,
         "inputs":{"value":{"kind":"variable","id":"in-text"}},"outputs":{"value":"out-text"}}
    ]);
    wire["subflows"].as_array_mut().unwrap().push(json!({
        "id":"sibling","name":"Fallback","layout":{"positions":{}},"variables":[],
        "body":[{"id":"choose","kind":"if","version":2,
            "condition":{"kind":"literal","value":{"type":"Boolean","value":true}},
            "then":[{"id":"nested","kind":"call","version":1,"subflow":"review",
                "inputs":{"in-mixed":hidden},"outputs":{}}],"else":[]}]
    }));
    wire["body"][1]["inputs"] = json!({"in-text":hidden});
    wire["body"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"indirect","kind":"call","version":1,
        "subflow":"sibling","inputs":{},"outputs":{}}));
    draft_from_bytes(&serde_json::to_vec(&wire).unwrap())
}

#[gpui::test]
fn subflow_canvas_keeps_parent_history_selection_zoom_and_hides_values(app: &mut TestAppContext) {
    let mut draft = canvas_fixture();
    let target = draft.binding_target().unwrap();
    let mut inputs = call(&draft).0;
    inputs.insert(id("in-count"), Input::Integer(0));
    inputs.insert(id("in-flag"), Input::Boolean(false));
    assert_eq!(draft.set_call_inputs(&target, inputs), Ok(true));
    let (studio, cx) = mount(app, draft);
    let (pin, bytes) = studio.update_in(cx, |s, _, c| {
        s.camera = Camera::Manual(1.35);
        c.notify();
        (
            DraftPin::current(s).unwrap(),
            s.document.editable().unwrap().workflow_bytes(),
        )
    });
    draw(cx);
    click(cx, "open-subflow");
    assert!(cx.debug_bounds("subflow-canvas").is_some());
    assert!(cx.debug_bounds("subflow-data").is_some());
    assert!(cx.debug_bounds("edit-call-inputs").is_none());
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    for text in [
        "View only",
        "Review queue",
        "prepare",
        "finish",
        "Direct calls · 3",
        "Fixed value → Message (in-mixed)",
        "Fixed value → Message (in-text)",
        "Fixed value → Limit (in-count)",
        "Fixed value → Enabled (in-flag)",
        "Output (out-text) → result",
        "Fallback",
        "nested",
    ] {
        assert!(tree.contains(text), "missing {text}");
    }
    assert!(!tree.contains("hidden-synthetic-value") && !tree.contains("indirect"));
    cx.simulate_keystrokes("ctrl-z delete ctrl-s f5");
    draw(cx);
    studio.update_in(cx, |s, w, c| {
        assert!(s.blocked(c) && !s.can_open_in_memory(c));
        s.save_file(true, w, c);
        s.open_in_memory(Some(&pin), w, c);
        assert!(s.in_memory.is_none() && !s.file_busy);
    });
    click(cx, "back-to-call");
    cx.update(|w, c| {
        let s = studio.read(c);
        let parent = s.document.editable().unwrap();
        assert!(pin.matches(s) && s.camera == Camera::Manual(1.35));
        assert_eq!(parent.selected, Some(id("call")));
        assert_eq!(parent.workflow_bytes(), bytes);
        assert_eq!(parent.editor().undo_depth(), 1);
        assert!(s.open_subflow_focus.is_focused(w));
    });
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(cx.debug_bounds("back-to-call").is_some());
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds("open-subflow").is_some());
}

/// The card is the way in and the place to come back to.
#[gpui::test]
fn the_card_opens_its_subflow_and_gets_the_keyboard_back(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, canvas_fixture());
    assert!(cx.debug_bounds("flowchart-inside-call").is_some());
    studio.update_in(cx, |s, w, c| {
        s.camera = Camera::Manual(1.35);
        s.focus_selection(w, c);
    });
    draw(cx);
    let seen = |cx: &mut VisualTestContext| {
        let card = cx.debug_bounds("flowchart-selection-call").unwrap();
        studio.read_with(cx, |s, _| (s.camera, s.scroll.offset(), card))
    };
    let before = seen(cx);
    let zooms = |cx: &mut VisualTestContext| studio.read_with(cx, |s, _| s.zoom.is_some());
    for still in [false, true] {
        cx.update(|_, c| c.set_reduce_motion(still));
        cx.simulate_keystrokes("enter");
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        draw(cx);
        assert_eq!(
            zooms(cx),
            !still,
            "it grows out of the card, or is there at once"
        );
        assert!(cx.debug_bounds("subflow-frame").is_some());
        // The step before it is the start, and the next one stands below.
        assert!(cx.debug_bounds("subflow-given").is_some(), "what comes in");
        assert!(cx.debug_bounds("subflow-gives").is_some(), "what goes out");
        assert!(cx.debug_bounds("call-form").is_none());
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(zooms(cx), !still);
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(1));
        draw(cx);
        assert!(!zooms(cx));
        assert!(seen(cx) == before, "the canvas is as it was");
        cx.update(|w, c| {
            let controls = studio.read(c).canvas_controls.borrow();
            assert!(controls["node-call"].focus.is_focused(w));
        });
    }
}

#[gpui::test]
fn subflow_canvas_retires_on_same_wire_document_replacement(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture());
    click(cx, "open-subflow");
    assert!(cx.debug_bounds("subflow-canvas").is_some());
    studio.update_in(cx, |s, w, c| {
        s.replace_document(Document::Editable(Box::new(fixture())), "", w, c);
        assert!(s.subflow_canvas.is_none());
    });
    draw(cx);
    assert!(cx.debug_bounds("subflow-canvas").is_none());
}

#[gpui::test]
fn subflow_canvas_refuses_invalid_parent_data_before_close(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture());
    click(cx, "data-tab");
    click(cx, "data-item-count");
    click(cx, "data-saved");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("2 5");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(cx.debug_bounds("data-saved-wrong").is_some());
    // Properties keep their place beside it, and the call does not open yet.
    click(cx, "open-subflow");
    assert!(cx.debug_bounds("subflow-canvas").is_none());
    assert!(cx.debug_bounds("data-saved-wrong").is_some());
    assert!(!studio.update_in(cx, |s, w, c| {
        let parent = s.document.editable().unwrap();
        assert!(s.subflow_canvas.is_none() && !parent.is_dirty());
        assert_eq!(parent.selected, Some(id("call")));
        assert_eq!(parent.editor().undo_depth(), 0);
        s.should_close(w, c)
    }));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    draw(cx);
    assert!(cx.debug_bounds("data-saved-wrong").is_some());
    click(cx, "data-saved");
    // Remove the space from the original draft, which survived both refusals.
    cx.simulate_keystrokes("home right delete");
    draw(cx);
    click(cx, "open-subflow");
    assert!(cx.debug_bounds("subflow-canvas").is_some());
    click(cx, "back-to-call");
    studio.read_with(cx, |s, _| {
        let parent = s.document.editable().unwrap();
        assert_eq!(
            parent.document().saved_value(&id("count")),
            Some(&lensweft_editor::SavedValue::Integer(25))
        );
        assert_eq!(parent.editor().undo_depth(), 1);
    });
}

#[gpui::test]
fn subflow_canvas_close_offers_working_parent_save(app: &mut TestAppContext) {
    let mut draft = fixture();
    let target = draft.binding_target().unwrap();
    let mut inputs = call(&draft).0;
    inputs.insert(id("in-count"), Input::Integer(0));
    assert_eq!(draft.set_call_inputs(&target, inputs), Ok(true));
    let bytes = draft.workflow_bytes();
    let (studio, cx) = mount(app, draft);
    let pin = studio.update_in(cx, |s, _, c| {
        s.camera = Camera::Manual(1.25);
        c.notify();
        DraftPin::current(s).unwrap()
    });
    draw(cx);
    click(cx, "open-subflow");
    assert!(cx.debug_bounds("subflow-canvas").is_some());
    assert!(!studio.update_in(cx, |s, w, c| s.should_close(w, c)));
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Save");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    draw(cx);
    studio.read_with(cx, |s, _| {
        assert!(s.subflow_canvas.is_none() && !s.file_busy && pin.matches(s));
        let parent = s.document.editable().unwrap();
        assert!(parent.is_dirty() && s.camera == Camera::Manual(1.25));
        assert_eq!(parent.selected, Some(id("call")));
        assert_eq!(parent.editor().undo_depth(), 1);
        assert_eq!(parent.workflow_bytes(), bytes);
    });
}

#[gpui::test]
fn subflow_canvas_keeps_pending_call_rename_before_pinning(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture());
    studio.update_in(cx, |s, w, c| s.focus_selection(w, c));
    draw(cx);
    cx.simulate_keystrokes("f2");
    draw(cx);
    assert!(cx.debug_bounds("step-name").is_some());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Review urgent cases");
    draw(cx);
    click(cx, "open-subflow");
    assert!(cx.debug_bounds("subflow-canvas").is_some());
    click(cx, "back-to-call");
    studio.read_with(cx, |s, _| {
        let parent = s.document.editable().unwrap();
        assert!(s.step_name.is_none());
        assert_eq!(parent.selected, Some(id("call")));
        assert_eq!(
            parent.node_title(parent.selected_node().unwrap()),
            "Review urgent cases"
        );
        assert_eq!(parent.editor().undo_depth(), 1);
    });
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    studio.read_with(cx, |s, _| {
        let parent = s.document.editable().unwrap();
        assert_eq!(
            parent.node_title(parent.node(&id("call")).unwrap()),
            "Review queue"
        );
        assert_eq!(parent.editor().undo_depth(), 0);
    });
}

fn child_wire(draft: &Draft) -> Value {
    let mut wire: Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
    wire.as_object_mut().unwrap().remove("revision");
    wire
}

#[gpui::test]
fn subflow_child_edit_keeps_dirty_call_and_undo_restores_only_child(app: &mut TestAppContext) {
    let mut draft = canvas_fixture();
    let mut inputs = call(&draft).0;
    inputs.insert(id("in-count"), Input::Integer(31));
    assert_eq!(
        draft.set_call_inputs(&draft.binding_target().unwrap(), inputs),
        Ok(true)
    );
    let before = child_wire(&draft);
    let (studio, cx) = mount(app, draft);
    click(cx, "open-subflow");
    click(cx, "child-finish");
    assert!(cx.debug_bounds("apply-child").is_none());
    click(cx, "child-prepare");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Revised text");
    cx.simulate_keystrokes("ctrl-s f5");
    draw(cx);
    studio.update_in(cx, |s, w, c| {
        assert!(!s.should_close(w, c));
        assert!(s.in_memory.is_none() && !s.file_busy);
        assert_eq!(child_wire(s.document.editable().unwrap()), before);
    });
    click(cx, "apply-child");
    let mut expected = before.clone();
    expected["subflows"][0]["body"][0]["inputs"]["message"]["value"]["value"] =
        json!("Revised text");
    studio.read_with(cx, |s, _| {
        let parent = s.document.editable().unwrap();
        assert!(s.subflow_canvas.is_none() && parent.is_dirty());
        assert_eq!(parent.selected, Some(id("call")));
        assert_eq!(parent.editor().undo_depth(), 2);
        assert_eq!(
            child_wire(&draft_from_bytes(&parent.workflow_bytes())),
            expected
        );
    });
    cx.simulate_keystrokes("ctrl-z");
    draw(cx);
    studio.read_with(cx, |s, _| {
        let parent = s.document.editable().unwrap();
        assert_eq!(parent.selected, Some(id("call")));
        assert!(parent.is_dirty());
        assert_eq!(parent.editor().undo_depth(), 1);
        assert_eq!(child_wire(parent), before);
    });
}

#[gpui::test]
fn subflow_child_edit_cancel_invalid_noop_and_stale_parent(app: &mut TestAppContext) {
    let draft = canvas_fixture();
    let before = draft.workflow_bytes();
    let (studio, cx) = mount(app, draft);
    click(cx, "open-subflow");
    click(cx, "child-prepare");
    cx.simulate_keystrokes("ctrl-a backspace");
    draw(cx);
    click(cx, "apply-child");
    assert!(cx.debug_bounds("child-error").is_some());
    click(cx, "cancel-child");
    cx.simulate_keystrokes("enter");
    draw(cx);
    click(cx, "apply-child");
    assert!(cx.debug_bounds("subflow-canvas").is_some());
    click(cx, "child-prepare");
    cx.simulate_keystrokes("ctrl-a");
    check_stale_child(studio, cx, before, "Keep this log message");
}

fn check_stale_child(
    studio: Entity<Studio>,
    cx: &mut VisualTestContext,
    before: Vec<u8>,
    text: &str,
) {
    cx.simulate_input(text);
    draw(cx);
    let changed = studio.update_in(cx, |s, w, c| {
        let parent = s.document.editable_mut().unwrap();
        assert_eq!(parent.workflow_bytes(), before);
        assert_eq!(parent.editor().undo_depth(), 0);
        let mut inputs = call(parent).0;
        inputs.insert(id("in-count"), Input::Integer(19));
        assert_eq!(
            parent.set_call_inputs(&parent.binding_target().unwrap(), inputs),
            Ok(true)
        );
        let changed = parent.workflow_bytes();
        // Close can arrive before Studio draws the stale warning.
        assert!(!s.should_close(w, c));
        c.notify();
        changed
    });
    draw(cx);
    assert!(cx.debug_bounds("child-stale").is_some());
    assert!(cx.debug_bounds("apply-child").is_none());
    let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
    assert!(tree.contains("The parent workflow changed"));
    cx.simulate_keystrokes("escape ctrl-s ctrl-o f5 ctrl-a ctrl-c");
    draw(cx);
    studio.update_in(cx, |s, w, c| {
        assert_eq!(c.read_from_clipboard().unwrap().text().unwrap(), text);
        assert!(!s.should_close(w, c));
        s.open_file(w, c);
        s.replace_document(Document::Editable(Box::new(fixture())), "", w, c);
        assert!(!s.file_busy && s.in_memory.is_none());
        assert_eq!(s.document.editable().unwrap().workflow_bytes(), changed);
    });
    draw(cx);
    assert!(!cx.has_pending_prompt());
    click(cx, "cancel-child");
    assert!(cx.debug_bounds("open-subflow").is_some());
    studio.read_with(cx, |s, _| {
        let parent = s.document.editable().unwrap();
        assert!(s.subflow_canvas.is_none() && parent.is_dirty());
        assert_eq!(parent.selected, Some(id("call")));
        assert_eq!(parent.editor().undo_depth(), 1);
        assert_eq!(parent.workflow_bytes(), changed);
    });
}

fn child_json_fixture() -> Draft {
    let mut wire = child_wire(&canvas_fixture());
    wire["revision"] = json!(1);
    wire["subflows"][0]["variables"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"parsed","name":"Parsed","type":"JSON","scope":"local"}));
    wire["subflows"][0]["body"][0] = json!({"id":"parse","kind":"action","action":"data.parse_json","version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"null"}}},"outputs":{"value":"parsed"}});
    draft_from_bytes(&serde_json::to_vec(&wire).unwrap())
}

#[gpui::test]
fn subflow_child_json_keeps_stale_text_until_cancel(app: &mut TestAppContext) {
    let draft = child_json_fixture();
    let before = draft.workflow_bytes();
    let (studio, cx) = mount(app, draft);
    click(cx, "open-subflow");
    click(cx, "child-parse");
    cx.simulate_keystrokes("ctrl-a");
    check_stale_child(studio, cx, before, r#"{"queue":42}"#);
}

#[gpui::test]
fn subflow_child_json_preserves_output_and_admits_literal_text(app: &mut TestAppContext) {
    let draft = child_json_fixture();
    let mut expected = child_wire(&draft);
    let (studio, cx) = mount(app, draft);
    click(cx, "open-subflow");
    click(cx, "child-parse");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("{");
    draw(cx);
    click(cx, "apply-child");
    expected["subflows"][0]["body"][0]["inputs"]["text"]["value"]["value"] = json!("{");
    studio.read_with(cx, |s, _| {
        let parent = s.document.editable().unwrap();
        assert_eq!(parent.editor().undo_depth(), 1);
        assert_eq!(child_wire(parent), expected);
    });
}
