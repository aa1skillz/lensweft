use super::*;
use gpui::{TestAppContext, VisualTestContext};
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
                {"id":"in-text","name":"Note","type":"Text","scope":"input"},
                {"id":"in-count","name":"Limit","type":"Integer","scope":"input"},
                {"id":"in-flag","name":"Enabled","type":"Boolean","scope":"input"},
                {"id":"out-text","name":"Output","type":"Text","scope":"output"}
            ],
            "body":[]
        }],
        "body":[
            {"id":"call","kind":"call","version":1,"subflow":"review","inputs":{
                "in-mixed":{"kind":"text_parts","parts":[
                    {"kind":"text","id":"team"},{"kind":"literal","value":"{Team}"},
                    {"kind":"text","id":"team"}]},
                "in-text":{"kind":"variable","id":"team"},
                "in-count":{"kind":"variable","id":"count"},
                "in-flag":{"kind":"variable","id":"flag"}
            },"outputs":{"out-text":"result"}},
            {"id":"other","kind":"call","version":1,"subflow":"review","inputs":{},"outputs":{}}
        ]
    });
    let opened = decode(&serde_json::to_vec(&wire).unwrap()).unwrap();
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
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not rendered"));
    cx.simulate_click(bounds.center(), Default::default());
    draw(cx);
}

#[gpui::test]
fn call_form_edits_existing_call_through_native_properties(app: &mut TestAppContext) {
    app.update(|cx| {
        crate::ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    let original = call(&fixture());
    studio.update_in(cx, |studio, window, cx| {
        studio.replace_document(Document::Editable(Box::new(fixture())), "", window, cx);
        studio.document.editable_mut().unwrap().selected = Some(id("call"));
        window.activate_window();
        cx.notify();
    });
    draw(cx);

    click(cx, "edit-call-inputs");
    click(cx, "call-control-in-text-variable");
    assert!(cx.debug_bounds("call-choice-in-text-team").is_some());
    assert!(cx.debug_bounds("call-choice-in-text-count").is_none());
    click(cx, "call-choice-in-text-backup");
    click(cx, "cancel-insert");
    studio.read_with(cx, |studio, _| {
        assert!(studio.picker.is_none());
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
        assert!(studio.picker.is_none());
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
