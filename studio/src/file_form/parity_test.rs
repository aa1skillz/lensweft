use super::*;

fn parity_wire() -> Value {
    json!({
        "schema_version": 1,
        "workflow_id": "text_parity",
        "name": "Text parity",
        "revision": 7,
        "resources": [],
        "subflows": [],
        "layout": {"positions": {}},
        "variables": [
            {"id":"input_text","name":"Shared text","type":"Text","scope":"input"},
            {"id":"prior_output","name":"Shared text","type":"Text","scope":"output"},
            {"id":"future_output","name":"Shared text","type":"Text","scope":"output"},
            {"id":"local_text","name":"Shared text","type":"Text","scope":"local"},
            {"id":"trim_result","name":"Trim result","type":"Text","scope":"local"},
            {"id":"replace_result","name":"Replace result","type":"Text","scope":"local"}
        ],
        "body": [
            {"kind":"action","id":"producer","action":"text.trim","version":1,
             "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"  before  "}}},
             "outputs":{"text":"prior_output"}},
            {"kind":"action","id":"trim","action":"text.trim","version":1,
             "inputs":{"text":{"kind":"variable","id":"prior_output"}},
             "outputs":{"text":"trim_result"}},
            {"kind":"action","id":"replace","action":"text.replace","version":1,
             "inputs":{"text":{"kind":"variable","id":"prior_output"},
                      "from":{"kind":"literal","value":{"type":"Text","value":"before"}},
                      "to":{"kind":"literal","value":{"type":"Text","value":"after"}}},
             "outputs":{"text":"replace_result"}},
            {"kind":"action","id":"future","action":"text.trim","version":1,
             "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" later "}}},
             "outputs":{"text":"future_output"}}
        ]
    })
}

fn mount_parity(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    selected: &str,
) {
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&parity_wire()).unwrap())
        .unwrap()
    else {
        panic!("synthetic text parity fixture")
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new(selected).unwrap());
        s.replace_document(Document::Editable(Box::new(draft)), "Text parity", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("alt-3 home");
    cx.run_until_parked();
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("properties-scroll").is_some());
}

fn source_ids(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        dv21_form(s).rows[0]
            .choices
            .iter()
            .map(|(id, _)| id.as_str().to_owned())
            .collect()
    })
}

fn select_step(cx: &mut VisualTestContext, key: &'static str, control: bool, shift: bool) {
    let hit = cx.debug_bounds(key).unwrap_or_else(|| panic!("{key}"));
    cx.simulate_click(
        hit.center(),
        gpui::Modifiers {
            control,
            shift,
            ..Default::default()
        },
    );
    cx.run_until_parked();
}

fn open_properties(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    studio.update_in(cx, |s, w, c| {
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
    });
    cx.run_until_parked();
}

fn assert_text_sources(studio: &Entity<Studio>, cx: &mut VisualTestContext, prior_output: bool) {
    let ids = source_ids(studio, cx);
    assert!(ids.contains(&"input_text".to_owned()), "Input source missing: {ids:?}");
    assert_eq!(ids.contains(&"prior_output".to_owned()), prior_output, "prior Output policy changed: {ids:?}");
    assert!(!ids.contains(&"future_output".to_owned()), "future Output leaked: {ids:?}");
    assert!(!ids.contains(&"local_text".to_owned()), "unproven Local leaked: {ids:?}");
}

#[gpui::test]
fn trim_replace_text_sources_match_add_edit_and_batch_and_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);

    // Saved Edit All exposes the saved Text source policy.
    mount_parity(&studio, cx, "trim");
    crate::studio::step_menu::test_presses::choose(cx, "step.all-fields");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| assert_eq!(dv21_form(s).entry.id, "text.trim"));
    assert_text_sources(&studio, cx, false);
    dv21_click(cx, "cancel-insert");

    // Batch Properties uses the same source policy for Trim and Replace.
    mount_parity(&studio, cx, "trim");
    select_step(cx, "steps-title-trim", false, false);
    select_step(cx, "steps-title-replace", true, false);
    open_properties(&studio, cx);
    dv21_click(cx, "shared-field-0");
    studio.read_with(cx, |s, _| assert_eq!(dv21_form(s).entry.id, "text.trim"));
    assert_text_sources(&studio, cx, false);
    dv21_click(cx, "cancel-insert");
    cx.simulate_keystrokes("escape");

    // Add at the producer sees the same prior result and excludes future and Local.
    mount_parity(&studio, cx, "producer");
    cx.simulate_keystrokes("a t r i m enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| assert_eq!(dv21_form(s).entry.id, "text.trim"));
    assert_text_sources(&studio, cx, true);

    let before = snapshot(&studio, cx);
    add_after_live_insert_destination(&studio, cx, "text.trim", "space", "trim_result");
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);
    cx.simulate_keystrokes("ctrl-z");
    cx.run_until_parked();
    assert_eq!(snapshot(&studio, cx).1, before.1);
    assert_eq!(snapshot(&studio, cx).0, before.0);

    mount_parity(&studio, cx, "producer");
    cx.simulate_keystrokes("a r e p l a c e enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| assert_eq!(dv21_form(s).entry.id, "text.replace"));
    assert_text_sources(&studio, cx, true);
}
