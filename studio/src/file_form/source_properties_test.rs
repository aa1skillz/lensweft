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

fn log_with_team(app: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext, Id) {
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
    (studio, cx, team)
}

fn double_click_second_log(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let at = studio.read_with(cx, |s, _| {
        s.canvas_controls.borrow()["node-second"]
            .bounds
            .get()
            .center()
    });
    cx.simulate_event(gpui::MouseDownEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    cx.simulate_event(gpui::MouseUpEvent {
        position: at,
        button: MouseButton::Left,
        click_count: 2,
        ..Default::default()
    });
    settle(cx);
}

#[gpui::test]
fn log_double_click_waits_for_the_data_draft_to_be_valid(app: &mut TestAppContext) {
    let (studio, cx, _) = log_with_team(app);
    click(cx, "data-new");
    cx.simulate_input("Count");
    settle(cx);
    click(cx, "data-name-type-select");
    click(cx, "data-kind-1");
    click(cx, "data-name-asks");
    click(cx, "data-name-keep");
    click(cx, "data-saved");
    let field = cx.update(|w, c| w.focused(c).unwrap());
    let before = snapshot(&studio, cx);
    cx.simulate_input("2 5");
    settle(cx);

    double_click_second_log(&studio, cx);
    assert!(cx.debug_bounds("data-saved-wrong").is_some());
    cx.update(|w, _| assert!(field.is_rendered(w) && field.is_focused(w)));
    studio.read_with(cx, |s, _| assert!(s.property.is_none()));
    assert_eq!(snapshot(&studio, cx), before);

    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("25");
    settle(cx);
    double_click_second_log(&studio, cx);
    assert!(cx.debug_bounds("data-page").is_none());
    assert!(cx.debug_bounds("apply-message").is_some());
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);
    studio.update_in(cx, |s, w, c| {
        let input = s.property.as_ref().unwrap().input.read(c);
        assert_eq!(input.value(), "second");
        let focus = input.focus_handle(c);
        assert!(focus.is_rendered(w) && focus.is_focused(w));
    });
}

#[gpui::test]
fn log_parts_moving_past_existing_text_retires_query_and_cancel_drops_picker(
    app: &mut TestAppContext,
) {
    let (studio, cx, _) = log_with_team(app);
    let before = snapshot(&studio, cx);
    assert!(cx.debug_bounds("data-page").is_some());
    double_click_second_log(&studio, cx);
    assert!(cx.debug_bounds("data-page").is_none());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Team");
    cx.simulate_keystrokes("home");
    cx.simulate_input("{");
    settle(cx);
    cx.simulate_keystrokes("end");
    settle(cx);
    studio.read_with(cx, |s, c| {
        assert!(
            s.property
                .as_ref()
                .unwrap()
                .input
                .read(c)
                .typed_query()
                .is_none()
        )
    });
    assert!(cx.debug_bounds("log-choice-0").is_none());
    cx.simulate_input("{");
    settle(cx);
    click(cx, "cancel-message");
    studio.read_with(cx, |s, _| assert!(s.property.is_none()));
    assert_eq!(snapshot(&studio, cx), before);
}

#[gpui::test]
fn log_parts_old_choice_is_stale_after_caret_dismissal_and_reopen(app: &mut TestAppContext) {
    let (studio, cx, _) = log_with_team(app);
    click(cx, "lower-results");
    assert!(cx.debug_bounds("results-none").is_some());
    double_click_second_log(&studio, cx);
    assert!(cx.debug_bounds("results-none").is_none());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("A{tea");
    settle(cx);
    let old_choice = cx.debug_bounds("log-choice-0").unwrap().center();

    cx.simulate_keystrokes("home");
    cx.simulate_click(old_choice, Default::default());
    settle(cx);
    studio.read_with(cx, |s, c| {
        let edit = s.property.as_ref().unwrap();
        assert_eq!(edit.input.read(c).value(), "A{tea");
    });
    assert!(cx.debug_bounds("log-chip-0").is_none());

    studio.update_in(cx, |s, w, c| {
        let input = s.property.as_ref().unwrap().input.clone();
        w.focus(&input.focus_handle(c), c);
    });
    cx.simulate_input("{tea");
    settle(cx);
    click(cx, "log-choice-0");
    assert!(cx.debug_bounds("log-chip-0").is_some());
}

#[gpui::test]
fn log_parts_keyboard_preserves_braces_and_inserts_before_tail(app: &mut TestAppContext) {
    let (studio, cx, team) = log_with_team(app);
    click(cx, "right-properties-tab");
    click(cx, "edit-message");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("A");
    cx.simulate_input("{");
    cx.simulate_input("tea");
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(cx.debug_bounds("log-choice-0").is_none());
    cx.simulate_input("B");
    cx.simulate_keystrokes("left tab enter");
    settle(cx);
    assert!(cx.debug_bounds("log-choice-0").is_some());
    cx.simulate_keystrokes("enter");
    settle(cx);
    cx.simulate_input("C");
    cx.simulate_keystrokes("enter");
    settle(cx);
    studio.read_with(cx, |s, _| {
        use lensweft_editor::MessagePart::{Literal, Text};
        assert_eq!(
            crate::studio::log_parts::saved(s.document.editable().unwrap()).unwrap(),
            &[Literal("A{tea".into()), Text(team), Literal("CB".into())]
        );
    });
}

#[gpui::test]
fn log_parts_keep_repeated_references_and_undo_once(app: &mut TestAppContext) {
    let (studio, cx, team) = log_with_team(app);
    let before = snapshot(&studio, cx);

    click(cx, "right-properties-tab");
    click(cx, "edit-message");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("Team ");
    cx.simulate_input("{");
    cx.simulate_input("tea");
    settle(cx);
    click(cx, "log-choice-0");
    assert!(cx.debug_bounds("log-suggestion-0").is_none());
    cx.simulate_input(" / ");
    settle(cx);
    click(cx, "log-insert-0");
    click(cx, "log-choice-0");
    assert_eq!(snapshot(&studio, cx), before);
    click(cx, "apply-message");
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);
    studio.read_with(cx, |s, _| {
        use lensweft_editor::MessagePart::{Literal, Text};
        let draft = s.document.editable().unwrap();
        assert_eq!(
            crate::studio::data_page::uses(draft.document())[&team]
                .readers
                .len(),
            1
        );
        assert_eq!(
            crate::studio::log_parts::summary(
                draft,
                crate::studio::log_parts::saved(draft).unwrap(),
                Locale::En
            ),
            "Team [Team] / [Team]"
        );
        assert_eq!(
            crate::studio::log_parts::saved(draft).unwrap(),
            &[
                Literal("Team ".into()),
                Text(team.clone()),
                Literal(" / ".into()),
                Text(team)
            ]
        );
    });
    click(cx, "edit-message");
    assert!(cx.debug_bounds("log-chip-1").is_some());
    cx.simulate_keystrokes("backspace");
    settle(cx);
    assert!(cx.debug_bounds("log-chip-1").is_none());
    cx.simulate_input("Ω");
    cx.simulate_keystrokes("shift-enter");
    cx.simulate_input("Đội");
    settle(cx);
    studio.read_with(cx, |s, c| {
        assert_eq!(
            s.property.as_ref().unwrap().input.read(c).value(),
            " / Ω\nĐội"
        )
    });
    click(cx, "cancel-message");
    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    cx.simulate_keystrokes("ctrl-z");
    settle(cx);
    assert_eq!(snapshot(&studio, cx).1, before.1);
}

#[gpui::test]
fn log_message_source_uses_saved_input_without_asking_and_undoes_once(app: &mut TestAppContext) {
    let (studio, cx, team) = log_with_team(app);
    let before = snapshot(&studio, cx);
    click(cx, "right-properties-tab");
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
