use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{DurationLiteral, WorkflowDraft, browser};
use lensweft_editor::{BrowserLocator, EditorSession, TargetRef, WorkflowDocument};
use serde_json::Value;

const ACTIONS: [(&str, &str, Option<&str>); 3] = [
    (browser::WAIT_ID, "wait_invoice", None),
    (
        browser::GET_TEXT_ID,
        "get_invoice",
        Some("Read invoice status"),
    ),
    (
        browser::EXTRACT_TABLE_ID,
        "extract_invoices",
        Some("Collect approved invoice lines for the current reconciliation"),
    ),
];

fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

fn fixture() -> Draft {
    let action = |step, action, bindings| Node::Action {
        id: id(step),
        action: Action::catalog(action, 1, bindings).unwrap(),
    };
    let mut body = vec![action(
        "open_invoices",
        browser::LAUNCH_ID,
        Bindings {
            inputs: [
                ("profile".into(), Input::Text("Synthetic".into())),
                ("headless".into(), Input::Boolean(true)),
            ]
            .into(),
            outputs: [("session".into(), id("session"))].into(),
        },
    )];
    let target = TargetRef::new(
        "https://invoices.example".into(),
        "invoice_tab".into(),
        Some("invoice_frame".into()),
        BrowserLocator::TestId("invoice-status".into()),
    )
    .unwrap();
    for (kind, step, _) in ACTIONS {
        let mut bindings = Bindings {
            inputs: [
                ("session".into(), Input::Variable(id("session"))),
                ("target".into(), Input::TargetRef(target.clone())),
            ]
            .into(),
            ..Bindings::default()
        };
        match kind {
            browser::WAIT_ID => {
                bindings.inputs.insert(
                    "timeout".into(),
                    Input::Duration(DurationLiteral::from_wire("1000").unwrap()),
                );
            }
            browser::GET_TEXT_ID => {
                bindings.outputs.insert("text".into(), id("invoice_text"));
            }
            browser::EXTRACT_TABLE_ID => {
                bindings.outputs.insert("table".into(), id("invoice_table"));
            }
            _ => unreachable!(),
        }
        body.push(action(step, kind, bindings));
    }
    let variables = [
        (
            "session",
            "Invoice browser",
            Scalar::BrowserSession,
            Scope::Local,
        ),
        ("invoice_text", "Status", Scalar::Text, Scope::Output),
        (
            "invoice_table",
            "Invoices",
            Scalar::DataTable,
            Scope::Output,
        ),
    ]
    .into_iter()
    .map(|(key, name, ty, scope)| Variable {
        id: id(key),
        name: name.into(),
        ty,
        scope,
    })
    .collect();
    let document = WorkflowDocument::with_variables(id("invoices"), 1, body, variables).unwrap();
    let mut draft = Draft::new(WorkflowDraft::new("Invoices", EditorSession::new(document)));
    for (_, step, name) in ACTIONS {
        if let Some(name) = name {
            draft
                .edit_steps(lensweft_editor::Command::RenameStep {
                    workflow: draft.document().id().clone(),
                    revision: draft.document().revision(),
                    node_id: id(step),
                    label: Some(name.into()),
                })
                .unwrap();
        }
    }
    draft.selected = Some(id("wait_invoice"));
    draft
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

fn assert_header(cx: &mut VisualTestContext, title: &str, description: Option<&str>) {
    cx.update(|window, app| {
        window.refresh();
        window.draw(app).clear(app);
        let tree: Value =
            serde_json::from_str(&window.debug_a11y_tree_json().expect("mounted AX tree")).unwrap();
        let nodes = tree["nodes"].as_object().unwrap();
        let dialog = nodes
            .values()
            .map(|node| &node["aria"])
            .find(|aria| aria["role"] == "Dialog")
            .expect("mounted picker dialog");
        assert_eq!(dialog["label"], title);
        assert_eq!(dialog["description"].as_str(), description);
    });
    let aperture = cx.debug_bounds("r4-config-fields-aperture").unwrap();
    let title = cx.debug_bounds("browser-picker-title").unwrap();
    assert!(title.bottom() <= aperture.top());
    let context = cx.debug_bounds("browser-picker-context");
    assert_eq!(context.is_some(), description.is_some());
    if let Some(context) = context {
        assert!(title.bottom() <= context.top() && context.bottom() <= aperture.top());
    }
    assert!(cx.debug_bounds("r4-config-action-header").is_none());
}

#[gpui::test]
fn browser_picker_retains_action_field_and_step_context(app: &mut TestAppContext) {
    app.update(|cx| {
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_resize(size(px(1280.), px(720.)));
    cx.simulate_accessibility_activation();

    for locale in [Locale::En, Locale::Vi] {
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(Document::Editable(Box::new(fixture())), "Invoices", w, c);
            w.activate_window();
            s.show_properties_dock(w, c);
            c.notify();
        });
        cx.run_until_parked();

        for (kind, _, _) in ACTIONS {
            let entry = crate::catalog::registered_entry(kind, 1).unwrap();
            studio.update_in(cx, |s, w, c| {
                let slot = s.document.editable().unwrap().target_after_selection();
                s.open_picker(slot, None, true, w, c);
                s.choose_entry(entry, w, c);
            });
            cx.run_until_parked();
            let context = match locale {
                Locale::En => format!(
                    "After step 2, {}",
                    locale.label(
                        crate::catalog::registered_entry(browser::WAIT_ID, 1)
                            .unwrap()
                            .title
                    )
                ),
                Locale::Vi => format!(
                    "Sau bước 2, {}",
                    locale.label(
                        crate::catalog::registered_entry(browser::WAIT_ID, 1)
                            .unwrap()
                            .title
                    )
                ),
            };
            let title = format!(
                "{} · {}",
                locale.label(Msg::AddAction),
                locale.label(entry.title)
            );
            assert_header(cx, &title, Some(&context));
            click(cx, "cancel-insert");
        }

        for (index, (kind, step, name)) in ACTIONS.into_iter().enumerate() {
            let entry = crate::catalog::registered_entry(kind, 1).unwrap();
            let action = locale.label(entry.title);
            studio.update_in(cx, |s, w, c| {
                s.document
                    .editable_mut()
                    .unwrap()
                    .select_steps(&id(step), false, false);
                s.show_properties_dock(w, c);
                c.notify();
            });
            cx.run_until_parked();

            let (field_index, field) = entry
                .fields()
                .enumerate()
                .find(|(_, field)| field.role == FieldRole::Input && field.key == "target")
                .unwrap();
            click(cx, &format!("file-edit-{field_index}"));
            let title = format!(
                "{} · {} · {action}",
                locale.label(Msg::FormEditBinding),
                form_label(entry, field, locale)
            );
            assert_header(cx, &title, None);
            click(cx, "cancel-insert");

            if kind == browser::WAIT_ID {
                click(cx, "browser-wait-options");
            } else {
                studio.update_in(cx, |s, w, c| s.focus_all_fields(w, c));
                cx.run_until_parked();
                cx.simulate_keystrokes("enter");
                cx.run_until_parked();
            }
            let title = format!("{} · {action}", locale.label(Msg::FormEditAll));
            let position = locale.format(Pattern::StepPosition { row: index + 2 });
            let context = match name {
                Some(name) => format!("{position} · {name}"),
                None => position,
            };
            assert_header(cx, &title, Some(&context));

            if kind == browser::EXTRACT_TABLE_ID {
                cx.simulate_resize(size(px(1280.), px(530.)));
                cx.run_until_parked();
                let scroll = studio.read_with(cx, |s, _| {
                    let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                        panic!("browser binding form");
                    };
                    form.scroll.clone()
                });
                assert!(scroll.max_offset().y > px(0.));
                scroll.scroll_to_bottom();
                studio.update(cx, |_, c| c.notify());
                cx.run_until_parked();
                assert!(scroll.offset().y < px(0.));
                assert_header(cx, &title, Some(&context));
                cx.simulate_resize(size(px(1280.), px(720.)));
                cx.run_until_parked();
            }
            click(cx, "cancel-insert");
        }
    }

    studio.update_in(cx, |s, w, c| {
        let slot = s.document.editable().unwrap().target_after_selection();
        s.open_picker(slot, None, true, w, c);
        s.choose_entry(
            crate::catalog::registered_entry("text.replace", 1).unwrap(),
            w,
            c,
        );
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("browser-picker-title").is_none());
    assert!(cx.debug_bounds("r4-config-action-header").is_some());
}
