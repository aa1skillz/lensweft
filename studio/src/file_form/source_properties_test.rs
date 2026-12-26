use super::*;
use std::time::Duration;

fn mount(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1440.), px(900.)));
    cx.simulate_accessibility_activation();
    (studio, cx)
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.simulate_next_frame(c);
            w.draw(c).clear(c);
        });
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).expect(selector).center();
    cx.simulate_click(at, Default::default());
    settle(cx);
}

fn show(studio: &Entity<Studio>, cx: &mut VisualTestContext, draft: Draft, locale: Locale) {
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
        w.activate_window();
        w.focus(&s.focus, c);
        if !s.show_panel(Panel::Properties, w) {
            s.toggle_panel(Panel::Properties, w, c);
        }
    });
    settle(cx);
}

#[gpui::test]
fn log_message_source_uses_saved_input_without_asking_and_undoes_once(app: &mut TestAppContext) {
    let (studio, cx) = mount(app);
    let body = ["first", "second", "third", "last"].map(|id| {
        json!({
            "kind":"action","id":id,"action":"system.log","version":1,"outputs":{},
            "inputs":{"message":{"kind":"literal","value":{"type":"Text","value":id}}}
        })
    });
    let wire = json!({
        "schema_version":1,"workflow_id":"messages","name":"Messages","revision":1,
        "resources":[],"subflows":[],"layout":{"positions":{}},"variables":[],"body":body
    });
    let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable messages");
    };
    let mut draft = Draft::new(flow);
    draft.selected = Some(Id::new("first").unwrap());
    show(&studio, cx, draft, Locale::En);
    click(cx, "lower-data");
    click(cx, "data-new");
    cx.simulate_input("Team");
    settle(cx);
    click(cx, "data-name-asks");
    click(cx, "data-name-keep");
    cx.simulate_input("Sales north");
    settle(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    let team = studio.update_in(cx, |s, _, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(Id::new("second").unwrap());
        let doc = draft.document();
        let team = doc.variables().iter().find(|v| v.name == "Team").unwrap();
        assert_eq!(
            doc.saved_value(&team.id),
            Some(&lensweft_editor::SavedValue::Text("Sales north".into()))
        );
        c.notify();
        team.id.clone()
    });
    settle(cx);
    let before = snapshot(&studio, cx);
    click(cx, "log-message-source");
    click(cx, "log-message-choice");
    studio.read_with(cx, |s, _| {
        assert_eq!(dv21_form(s).rows[0].selected().unwrap().0, team)
    });
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "commit-insert");
    let (bytes, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    let saved: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        saved["body"][1]["inputs"]["message"],
        json!({"kind":"variable","id":team.as_str()})
    );

    cx.simulate_keystrokes("ctrl-f5");
    settle(cx);
    assert!(cx.debug_bounds("runtime-v1-setup-aperture").is_none());
    for _ in 0..40 {
        if studio.read_with(cx, |s, _| s.last_report().is_some()) {
            break;
        }
        cx.executor().advance_clock(Duration::from_millis(50));
        settle(cx);
    }
    studio.update_in(cx, |s, w, c| {
        let report = s.last_report().unwrap();
        assert_eq!(
            report.terminal,
            lensweft_runtime::runtime_v1::Terminal::Succeeded
        );
        assert_eq!(report.log.entries[1].text, "Sales north");
        w.focus(&s.focus, c);
    });
    settle(cx);
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    let (bytes, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1);
    let restored: Value = serde_json::from_slice(&bytes).unwrap();
    let original: Value = serde_json::from_slice(&before.0).unwrap();
    assert_eq!(restored["body"], original["body"]);
    assert_eq!(restored["variables"], original["variables"]);
}

#[gpui::test]
fn saved_set_scalar_shows_only_proven_integer_sources(app: &mut TestAppContext) {
    use crate::studio::onboarding::Example;
    let (studio, cx) = mount(app);
    let bill = Draft::new(Example::Bill.draft().unwrap());
    let mut wire: Value = serde_json::from_slice(&bill.workflow_bytes()).unwrap();
    wire["body"][1] = json!({
        "kind":"action","id":"copy","action":"var.set","version":2,
        "inputs":{"value":{"kind":"variable","id":"goods"}},"outputs":{"value":"total"}
    });
    wire["variables"].as_array_mut().unwrap().push(json!({
        "id":"unused","name":"Unused","type":"Integer","scope":"local"
    }));
    for locale in [Locale::En, Locale::Vi] {
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable scalar assignment");
        };
        let mut draft = Draft::new(flow);
        draft.selected = Some(Id::new("copy").unwrap());
        let Some(Node::Action {
            action: action @ Action::Catalog(step),
            ..
        }) = draft.selected_node()
        else {
            panic!("saved assignment");
        };
        let entry = binding_entry(action).unwrap();
        let [input, _] = lensweft_editor::set_variable_scalar_fields().unwrap();
        let vars = draft.document().variables();
        for variable in vars.iter().filter(|v| v.id.as_str() != "goods") {
            assert!(
                prior_text_picker::saved_source(&draft, entry, input, variable, locale).is_none()
            );
        }
        // Without an earlier writer, a matching type alone must not hide the warning.
        let mut invalid = step.bindings().clone();
        invalid
            .inputs
            .insert("value".into(), Input::Variable(Id::new("unused").unwrap()));
        assert_eq!(
            binding_display(input, &invalid, vars, &name_counts(vars), locale),
            (locale.label(Msg::BindingUnavailable).to_owned(), None)
        );
        show(&studio, cx, draft, locale);
        let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
        assert!(tree.contains("{Goods} · Integer · "));
        assert!(tree.contains("{Total} · Integer · "));
        assert!(!tree.contains(locale.label(Msg::BindingUnavailable)));
    }
}

#[gpui::test]
fn template_properties_show_only_proven_earlier_sources(app: &mut TestAppContext) {
    use crate::studio::onboarding::Example;
    let (studio, cx) = mount(app);
    for (example, source, kind) in [
        (Example::DueDate, "Due date", "Date"),
        (Example::Bill, "Goods", "Integer"),
        (Example::ReadJson, "Order", "JSON"),
        (Example::CleanCode, "Without dashes", "Text"),
    ] {
        for locale in [Locale::En, Locale::Vi] {
            let mut draft = Draft::new(example.draft().unwrap());
            let node = draft.document().body().last().unwrap();
            draft.selected = Some(node.id().clone());
            let Some(Node::Action {
                action: action @ Action::Catalog(step),
                ..
            }) = draft.selected_node()
            else {
                panic!("template consumer");
            };
            let entry = binding_entry(action).unwrap();
            let field = entry
                .fields()
                .find(|f| {
                    f.role != FieldRole::Output
                        && matches!(step.bindings().inputs.get(f.key), Some(Input::Variable(_)))
                })
                .unwrap();
            let result = draft
                .document()
                .variables()
                .iter()
                .find(|v| v.scope == Scope::Output)
                .unwrap();
            assert!(
                prior_text_picker::saved_source(&draft, entry, field, result, locale).is_none()
            );
            show(&studio, cx, draft, locale);
            let tree = cx.update(|w, _| w.debug_a11y_tree_json().unwrap());
            let expected = format!("{{{source}}} · {kind} · ");
            assert!(tree.contains(&expected), "{expected}");
            assert!(!tree.contains(locale.label(Msg::BindingUnavailable)));
        }
    }
}
