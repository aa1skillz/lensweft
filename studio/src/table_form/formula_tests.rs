//! The form that calculates a value: the line, its suggestions, the examples,
//! one edit, and a step that is there already.
use super::super::formula::Tried;
use super::*;
use lensweft_editor::formula::formula_step;

/// The form for a new step, in a workflow with these values.
fn opened(app: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, locale);
    exit(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    settle(cx);
    let variable = |id: &str, name: &str, ty: &str, scope: &str| json!({"id": id, "name": name, "type": ty, "scope": scope});
    let wire = json!({"schema_version": 1, "workflow_id": "sums", "name": "Sums", "revision": 1,
    "resources": [], "subflows": [], "layout": {"positions": {}}, "body": [],
    "variables": [
        variable("who", "Customer", "Text", "input"),
        variable("count", "Orders", "Integer", "input"),
        variable("due", "Due date", "Date", "input"),
        variable("yes", "Paid", "Boolean", "input"),
        variable("note", "Note", "Text", "local"),
        variable("total", "Total", "Integer", "local"),
    ]});
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Sums", w, c);
    });
    settle(cx);
    picker(cx);
    cx.simulate_input(match locale {
        Locale::En => "Calculate a value",
        Locale::Vi => "Tính một giá trị",
    });
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("formula-line").is_some());
    (studio, cx)
}

fn line(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> String {
    form(studio, cx, |form, cx| {
        let formula = form.formula().unwrap();
        formula.text.input.read(cx).value().to_owned()
    })
}

fn write(studio: &Entity<Studio>, cx: &mut VisualTestContext, text: &str) {
    let field = form(studio, cx, |form, cx| {
        form.formula().unwrap().line_focus(cx)
    });
    cx.update(|w, c| w.focus(&field, c));
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    settle(cx);
}

fn press_enter(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("enter");
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    settle(cx);
}

fn answer(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Option<String> {
    form(studio, cx, |form, _| {
        match &form.formula().unwrap().answer {
            Tried::Value(value) => Some(results::shown_text(value, Locale::En)),
            _ => None,
        }
    })
}

/// The formula of the selected step, the variable it fills and its type.
fn saved(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (String, String, Scalar) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action { action, .. }) = draft.selected_node() else {
            panic!("the step is selected")
        };
        let Action::Catalog(node) = action else {
            panic!("a step of the catalog")
        };
        let (formula, result) = formula_step(node.bindings()).unwrap();
        let mut variables = draft.document().variables().iter();
        let result = variables.find(|one| one.id == *result).unwrap();
        let text = formula.write(&|id| id.as_str().to_owned());
        (text, result.name.clone(), result.ty)
    })
}

fn revision(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> u64 {
    studio.read_with(cx, |s, _| {
        s.document.editable().unwrap().document().revision()
    })
}

#[gpui::test]
fn a_formula_is_one_step_that_comes_back_as_it_was(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::Vi);
    let before = revision(&studio, cx);
    click(cx, APPLY);
    assert_eq!(problem(&studio, cx).unwrap().0, Some(0));
    assert!(cx.debug_bounds("formula-problem").is_some());
    write(&studio, cx, "UPPER([Customer]) & \"-\" & [Orders]");
    assert!(cx.debug_bounds("formula-problem").is_none());
    assert_eq!(answer(&studio, cx), Some("CUSTOMER-1".to_owned()));
    assert_eq!(revision(&studio, cx), before, "nothing is changed so far");
    assert_eq!(presses::apply(&studio, cx), None);
    let first = saved(&studio, cx);
    assert_eq!(first.1, "Giá trị");
    assert_eq!(first.2, Scalar::Text);
    assert!(
        first.0.contains("[who]") && first.0.contains("[count]"),
        "{first:?}"
    );
    assert_eq!(revision(&studio, cx), before + 1);

    // The same step again, and Apply changes nothing in it.
    assert!(presses::closed(cx));
    click(cx, "saved-formula-edit");
    assert!(line(&studio, cx).contains("[Customer]"));
    assert_eq!(presses::apply(&studio, cx), None);
    assert_eq!(saved(&studio, cx), first);
    assert_eq!(revision(&studio, cx), before + 1);
}

#[gpui::test]
fn suggestions_are_picked_with_the_keyboard(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    write(&studio, cx, "tri");
    assert!(cx.debug_bounds("formula-offer-0").is_some());
    cx.simulate_keystrokes("tab");
    press_enter(cx);
    assert_eq!(line(&studio, cx), "TRIM(");
    // The typing goes on after it.
    cx.simulate_input("cus");
    settle(cx);
    click(cx, "formula-offer-0");
    assert_eq!(line(&studio, cx), "TRIM([Customer]");
    cx.simulate_input(")");
    settle(cx);
    assert!(cx.debug_bounds("formula-offers").is_none());
    assert_eq!(answer(&studio, cx), Some("Customer".to_owned()));

    // The lists put their words at the caret, and what is there stays.
    cx.simulate_input(" & ");
    choose(&studio, cx, Open::Option(0), 1);
    assert_eq!(line(&studio, cx), "TRIM([Customer]) & [Orders]");
    cx.simulate_input(" & ");
    choose(&studio, cx, Open::Option(1), 5);
    assert_eq!(line(&studio, cx), "TRIM([Customer]) & [Orders] & UPPER(");
}

#[gpui::test]
fn values_that_are_not_made_before_are_refused(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    write(&studio, cx, "[No");
    assert!(
        cx.debug_bounds("formula-offers").is_none(),
        "Note is not made"
    );
    write(&studio, cx, "[Note]");
    click(cx, APPLY);
    let (at, words) = problem(&studio, cx).unwrap();
    assert_eq!(at, Some(0));
    assert!(words.starts_with("No step before"), "{words}");
    write(&studio, cx, "[Nobody]");
    click(cx, APPLY);
    assert!(
        problem(&studio, cx)
            .unwrap()
            .1
            .contains("no value with this name")
    );
}

#[gpui::test]
fn the_result_has_the_kind_that_the_formula_gives(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    write(&studio, cx, "[Orders] + 1");
    let total = |form: &mut TableForm| form.result[0].variable = Some(Id::new("total").unwrap());
    studio.update_in(cx, |s, w, c| {
        s.change_table_form(w, c, |form, _, _| total(form))
    });
    write(&studio, cx, "\"a\"");
    let kind = form(&studio, cx, |form, _| form.kind.gives_a());
    assert_eq!(kind, Scalar::Text);
    click(cx, APPLY);
    let at = form(&studio, cx, |form, _| {
        form.problem.as_ref().map(|one| one.at)
    });
    assert_eq!(at, Some(Spot::Result(0)));
    write(&studio, cx, "[Orders] + 1");
    assert_eq!(presses::apply(&studio, cx), None);
    let (_, name, ty) = saved(&studio, cx);
    assert_eq!((name.as_str(), ty), ("Total", Scalar::Integer));
}

#[gpui::test]
fn the_examples_decide_what_is_shown(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    write(&studio, cx, "IF([Paid], [Orders], 0)");
    assert_eq!(answer(&studio, cx), Some("1".to_owned()));
    click(cx, "formula-example-0-no");
    assert_eq!(answer(&studio, cx), Some("0".to_owned()));
    // An example that is no number says so, and there is no result.
    write(&studio, cx, "[Orders] + 1");
    let field = form(&studio, cx, |form, cx| {
        form.formula().unwrap().side_stops(cx)
    });
    assert_eq!(field.len(), 1);
    cx.update(|w, c| w.focus(&field[0], c));
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("x");
    settle(cx);
    assert!(cx.debug_bounds("formula-example-problem").is_some());
    assert_eq!(answer(&studio, cx), None);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("41");
    settle(cx);
    assert_eq!(answer(&studio, cx), Some("42".to_owned()));
}

#[gpui::test]
fn every_control_of_a_formula_is_reached_with_tab(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    for (width, height) in SIZES {
        cx.simulate_resize(size(px(width), px(height)));
        settle(cx);
        // Two suggestions: LEFT and LEN.
        write(&studio, cx, "le");
        let stops: Vec<_> = form(&studio, cx, |form, c| form.kind.blocks(c)).concat();
        assert_eq!(stops.len(), 5);
        cx.update(|w, c| w.focus(&stops[0], c));
        settle(cx);
        for (at, stop) in stops.iter().enumerate() {
            assert!(
                cx.update(|w, _| stop.is_focused(w) && stop.is_rendered(w)),
                "stop {at} at {width}x{height}"
            );
            cx.simulate_keystrokes("tab");
            settle(cx);
        }
    }
}

#[gpui::test]
fn form_switch_formula_ignores_parse_refresh(app: &mut TestAppContext) {
    let (studio, cx) = opened(app, Locale::En);
    write(&studio, cx, "[Orders] + 1");
    assert_eq!(presses::apply(&studio, cx), None);
    studio.update_in(cx, |s, w, c| {
        let mut wire: Value =
            serde_json::from_slice(&s.document.editable().unwrap().workflow_bytes()).unwrap();
        let id = wire["body"][0]["id"].as_str().unwrap().to_owned();
        wire["body"]
            .as_array_mut()
            .unwrap()
            .push(json!({"kind":"stop","id":"finish","version":1}));
        s.replace_document(
            fresh_document(&serde_json::to_vec(&wire).unwrap()),
            "Sums",
            w,
            c,
        );
        let draft = s.document.editable_mut().unwrap();
        draft.view = View::Steps;
        draft.selected = Some(Id::new(&id).unwrap());
        s.edit_step(w, c);
    });
    settle(cx);
    let before = studio.read_with(cx, |s, _| snapshot(s));
    press_step_for_switch(&studio, cx, "finish");
    assert!(presses::closed(cx));
    let after = studio.read_with(cx, |s, _| snapshot(s));
    assert_eq!((after.0, after.1, after.2), (before.0, before.1, before.2));
    assert_eq!(after.3, Some(Id::new("finish").unwrap()));
}

#[gpui::test]
fn var_set_v3_does_not_offer_the_loop_item(app: &mut TestAppContext) {
    app.update(crate::ui::init_studio_kit);
    let (studio, cx) = fixture(app, Locale::En);
    exit(cx);
    cx.simulate_resize(size(px(1440.), px(900.)));
    let wire = json!({
        "schema_version":1,"workflow_id":"rows","name":"Rows","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},
        "variables":[
            {"id":"items","name":"Items","type":"List","scope":"local"},
            {"id":"item","name":"Loop item","type":"Text","scope":"local"},
            {"id":"target","name":"Destination","type":"Text","scope":"local"}
        ],
        "body":[
            {"id":"split","kind":"action","action":"text.split","version":1,
                "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"a,b"}},
                          "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}},
                "outputs":{"parts":"items"}},
            {"id":"loop","kind":"for_each","items":"items","item":"item","body":[
                {"id":"inside","kind":"action","action":"system.log","version":1,
                    "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":"inside"}}},
                    "outputs":{}}
            ]}
        ]
    });
    studio.update_in(cx, |s, w, c| {
        let document = fresh_document(&serde_json::to_vec(&wire).unwrap());
        s.replace_document(document, "Rows", w, c);
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("inside").unwrap());
        let target = draft.target_after_selection();
        assert_eq!(target.slot.scope.len(), 1);
    });
    settle(cx);
    picker(cx);
    cx.simulate_input("Calculate a value");
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    assert!(cx.debug_bounds("formula-line").is_some());
    write(&studio, cx, "\"a\"");
    assert_eq!(form(&studio, cx, |f, _| f.kind.gives_a()), Scalar::Text);
    let candidates = form(&studio, cx, |f, _| f.results.clone());
    assert!(candidates.iter().any(|(id, _)| id.as_str() == "target"));
    choose(&studio, cx, Open::Result(0), 0);
    let chosen = form(&studio, cx, |f, _| f.result[0].variable.clone());
    assert_ne!(
        chosen,
        Some(Id::new("item").unwrap()),
        "keyboard selects the loop's own item as the destination"
    );
}
