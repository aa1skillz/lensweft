use super::super::dismiss_test::{add, click, form, mount, settle, target};
use super::*;
use gpui::{EntityInputHandler, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{DurationLiteral, WorkflowDraft};
use lensweft_editor::{EditorSession, WorkflowDocument};

const COPY_TRIGGER: &str = "browser-target-copy";
const OPTIONS: &str = "browser-target-copy-options";
const FIRST: &str = "browser-target-copy-option-0";
const SECOND: &str = "browser-target-copy-option-1";

fn id(words: &str) -> Id {
    Id::new(words).unwrap()
}

fn configured_target(session: &str, label: &str, kind: LocatorKind) -> TargetRef {
    let locator = match kind {
        LocatorKind::TestId => BrowserLocator::TestId(label.into()),
        LocatorKind::Text => BrowserLocator::Text(label.into()),
        LocatorKind::RoleName => BrowserLocator::RoleName {
            role: "status".into(),
            name: label.into(),
        },
    };
    TargetRef::new(
        "https://invoices.example".into(),
        format!("{session}_tab"),
        Some(format!("{session}_details")),
        locator,
    )
    .unwrap()
}

fn expected_wait() -> TargetRef {
    configured_target("a", " Trạng thái hóa đơn ", LocatorKind::RoleName)
}

fn session_bindings(session: &str) -> Bindings {
    let mut bindings = Bindings::default();
    bindings
        .inputs
        .insert("session".into(), Input::Variable(id(session)));
    bindings
}

fn step(name: &str, action: &str, bindings: Bindings) -> Node {
    Node::Action {
        id: id(name),
        action: Action::catalog(action, 1, bindings).unwrap(),
    }
}

fn launch(name: &str, session: &str) -> Node {
    let mut bindings = Bindings::default();
    bindings.inputs.extend([
        ("profile".into(), Input::Text("Synthetic".into())),
        ("headless".into(), Input::Boolean(true)),
    ]);
    bindings.outputs.insert("session".into(), id(session));
    step(name, browser::LAUNCH_ID, bindings)
}

fn wait(name: &str, session: &str, target: TargetRef) -> Node {
    let mut bindings = session_bindings(session);
    bindings.inputs.extend([
        ("target".into(), Input::TargetRef(target)),
        (
            "timeout".into(),
            Input::Duration(DurationLiteral::from_wire("1000").unwrap()),
        ),
    ]);
    step(name, browser::WAIT_ID, bindings)
}

fn read_kind(action: &str) -> (&'static str, &'static str, Scalar) {
    match action {
        browser::GET_TEXT_ID => ("text", "invoice_text", Scalar::Text),
        browser::EXTRACT_TABLE_ID => ("table", "invoice_table", Scalar::DataTable),
        _ => unreachable!(),
    }
}

fn fixture(saved: bool) -> Draft {
    let mut navigation = session_bindings("a");
    navigation.inputs.insert(
        "url".into(),
        Input::Text("https://invoices.example/current".into()),
    );
    let mut body = vec![
        launch("launch_invoices", "a"),
        launch("launch_reports", "b"),
        wait(
            "old_invoice",
            "a",
            configured_target("a", "archived", LocatorKind::TestId),
        ),
        wait(
            "report",
            "b",
            configured_target("b", "Report ready", LocatorKind::Text),
        ),
        step("open_current_invoices", browser::NAVIGATE_ID, navigation),
        wait("invoice_status", "a", expected_wait()),
        wait(
            "recent_invoice",
            "a",
            configured_target("a", "Invoice details", LocatorKind::Text),
        ),
    ];
    let mut vars = [
        ("a", "Invoice browser", Scalar::BrowserSession, Scope::Local),
        ("b", "Report browser", Scalar::BrowserSession, Scope::Local),
        (
            "alternate_text",
            "Alternate invoice text",
            Scalar::Text,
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
    .collect::<Vec<_>>();
    for (action, name) in [
        (browser::GET_TEXT_ID, "Read invoice status"),
        (browser::EXTRACT_TABLE_ID, "Extract invoice rows"),
    ] {
        let (key, destination, ty) = read_kind(action);
        vars.push(Variable {
            id: id(destination),
            name: name.into(),
            ty,
            scope: Scope::Output,
        });
        if saved {
            let mut bindings = session_bindings("a");
            bindings.inputs.insert(
                "target".into(),
                Input::TargetRef(configured_target("a", "manual-target", LocatorKind::TestId)),
            );
            bindings.outputs.insert(key.into(), id(destination));
            body.push(step(destination, action, bindings));
        }
    }
    body.push(wait(
        "later",
        "a",
        configured_target("a", "future", LocatorKind::TestId),
    ));
    let doc = WorkflowDocument::with_variables(id("invoices"), 7, body, vars).unwrap();
    let mut draft = Draft::new(WorkflowDraft::new(
        "Collect invoice data",
        EditorSession::new(doc),
    ));
    let name = lensweft_editor::Command::RenameStep {
        workflow: draft.document().id().clone(),
        revision: draft.document().revision(),
        node_id: id("invoice_status"),
        label: Some("Wait for billing status".into()),
    };
    draft.edit_steps(name).unwrap();
    draft.selected = Some(id("recent_invoice"));
    draft
}

fn keys(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    settle(cx);
}

fn focus(studio: &Entity<Studio>, cx: &mut VisualTestContext, handle: &FocusHandle) {
    studio.update_in(cx, |s, w, c| {
        w.focus(handle, c);
        form(s).reveal_focus(w, c);
        c.notify();
    });
    settle(cx);
}

fn select_choice(studio: &Entity<Studio>, cx: &mut VisualTestContext, key: &str, value: &str) {
    let (handle, count) = studio.read_with(cx, |s, _| {
        let row = form(s)
            .rows
            .iter()
            .find(|row| row.field.key == key)
            .unwrap();
        (row.focus.clone(), row.choices.len())
    });
    for _ in 0..=count {
        focus(studio, cx, &handle);
        if studio.read_with(cx, |s, _| form(s).test_choice_id(key) == Some(value)) {
            return;
        }
        keys(cx, "space");
    }
    panic!("could not stage {key} as {value}");
}

fn state(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<u8>, usize) {
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        (draft.workflow_bytes(), draft.editor().undo_depth())
    })
}

fn assert_stage(studio: &Entity<Studio>, cx: &mut VisualTestContext, expected: &TargetRef) {
    studio.read_with(cx, |s, c| {
        assert_eq!(
            target(s).parse(c).ok(),
            Some(Input::TargetRef(expected.clone()))
        );
    });
}

fn assert_saved(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    action: &str,
    expected: &TargetRef,
    destination: &str,
) {
    let (key, _, _) = read_kind(action);
    studio.read_with(cx, |s, _| {
        assert!(
            s.no_open_form(),
            "picker error {:?}",
            s.picker.as_ref().and_then(|p| p.error)
        );
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(saved),
            ..
        }) = draft.document().body().iter().find(
            |node| matches!(node, Node::Action { action: authored, .. } if authored.id() == action),
        )
        else {
            panic!("missing saved {action}");
        };
        assert_eq!(saved.bindings().inputs["session"], Input::Variable(id("a")));
        assert_eq!(
            saved.bindings().inputs["target"],
            Input::TargetRef(expected.clone())
        );
        assert_eq!(saved.bindings().outputs[key], id(destination));
        assert!(s.in_memory.is_none() && s.results.is_none());
    });
}

fn options(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Vec<String> {
    studio.read_with(cx, |s, _| {
        let reuse = target(s).reuse.as_ref().unwrap();
        reuse
            .menu
            .borrow()
            .as_ref()
            .unwrap()
            .offer
            .as_ref()
            .map_or_else(Vec::new, |offer| {
                offer
                    .choices
                    .iter()
                    .map(|choice| choice.step.as_str().to_owned())
                    .collect()
            })
    })
}

fn select_step(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    studio.update_in(cx, |s, w, c| {
        s.document
            .editable_mut()
            .unwrap()
            .select_steps(&id(name), false, false);
        s.close_results(w, c);
        c.notify();
    });
    settle(cx);
}

fn edit_all(studio: &Entity<Studio>, cx: &mut VisualTestContext, name: &str) {
    select_step(studio, cx, name);
    studio.update_in(cx, |s, w, c| s.focus_all_fields(w, c));
    settle(cx);
    keys(cx, "enter");
    studio.read_with(cx, |s, _| assert!(form(s).editing()));
}

#[gpui::test]
fn browser_target_keeps_invoice_name_readable_before_apply(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture(true));
    cx.simulate_accessibility_activation();
    studio.update(cx, |s, c| {
        s.locale = Locale::Vi;
        c.notify();
    });
    let before = state(&studio, cx);

    for (step, width, height) in [
        ("invoice_table", 1366., 768.),
        ("invoice_text", 1280., 720.),
        ("invoice_status", 1280., 720.),
    ] {
        cx.simulate_resize(size(px(width), px(height)));
        edit_all(&studio, cx, step);
        if step != "invoice_status" {
            click(cx, COPY_TRIGGER);
            keys(cx, "end enter");
        }
        assert_stage(&studio, cx, &expected_wait());
        let (role, name) =
            studio.read_with(cx, |s, _| (target(s).role.clone(), target(s).name.clone()));
        let (role_focus, name_focus, value) = studio.read_with(cx, |_, c| {
            (
                role.focus_handle(c),
                name.focus_handle(c),
                name.read(c).value().to_owned(),
            )
        });
        let field = cx.debug_bounds("browser-target-name").unwrap();
        let role_field = cx.debug_bounds("browser-target-role").unwrap();
        assert!(
            field.top() >= role_field.bottom() || field.size.width > role_field.size.width,
            "{step}: {field:?} / {role_field:?}"
        );
        assert!(!cx.update(|w, _| name_focus.is_focused(w)));
        let len = value.encode_utf16().count();
        let ink = studio.update_in(cx, |_, w, c| {
            name.update(c, |input, c| {
                input.bounds_for_range(0..len, field, w, c).unwrap()
            })
        });
        assert!(
            field.left() + px(12.) <= ink.left() && ink.right() <= field.right() - px(9.),
            "{step}: full name {ink:?} must fit inside {field:?}"
        );
        assert!(cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(&value)));

        focus(&studio, cx, &role_focus);
        keys(cx, "tab end");
        assert!(cx.update(|w, _| name_focus.is_focused(w)));
        studio.update_in(cx, |_, w, c| {
            name.update(c, |input, c| {
                assert_eq!(
                    input.selected_text_range(false, w, c).unwrap().range,
                    len..len,
                );
            });
        });
        assert_stage(&studio, cx, &expected_wait());
        assert_eq!(state(&studio, cx), before);
        click(cx, "cancel-insert");
    }
}

#[gpui::test]
fn browser_copy_add_uses_only_the_current_session_and_navigation_span(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture(false));
    cx.simulate_accessibility_activation();

    keys(cx, "a");
    cx.simulate_input(browser::GET_TEXT_ID);
    settle(cx);
    if cx.debug_bounds("picker-browser.get_text").is_none() {
        click(cx, "picker-show-every");
    }
    click(cx, "picker-browser.get_text");
    let before = state(&studio, cx);
    click(cx, COPY_TRIGGER);
    assert!(options(&studio, cx).is_empty());
    keys(cx, "escape");

    select_choice(&studio, cx, "session", "b");
    click(cx, COPY_TRIGGER);
    assert_eq!(options(&studio, cx), ["report"]);
    keys(cx, "escape");
    select_choice(&studio, cx, "session", "a");
    keys(cx, "tab");
    let copy_focus = studio.read_with(cx, |s, _| target(s).reuse.as_ref().unwrap().trigger.clone());
    assert!(cx.update(|w, _| copy_focus.is_focused(w)));
    keys(cx, "space");
    assert_eq!(options(&studio, cx), ["recent_invoice", "invoice_status"]);
    let tree: serde_json::Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let active = tree["active_descendant_focus"].as_str().unwrap();
    let row = &tree["nodes"][active]["aria"];
    assert_eq!(row["role"], "ListBoxOption");
    assert_eq!(row["label"], "Step 7 · Wait for the page");
    let description = row["description"].as_str().unwrap();
    assert!(description.contains("Invoice details") && description.contains("a_details"));
    keys(cx, "end");
    let tree: serde_json::Value =
        cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
    let active = tree["active_descendant_focus"].as_str().unwrap();
    assert_eq!(
        tree["nodes"][active]["aria"]["label"],
        "Step 6 · Wait for billing status"
    );
    keys(cx, "enter");
    assert_stage(&studio, cx, &expected_wait());
    assert!(cx.debug_bounds(OPTIONS).is_none());
    select_choice(&studio, cx, "text", "invoice_text");
    assert_eq!(state(&studio, cx), before);
    click(cx, "commit-insert");
    assert_saved(
        &studio,
        cx,
        browser::GET_TEXT_ID,
        &expected_wait(),
        "invoice_text",
    );
    let after_add = state(&studio, cx);
    assert_eq!(after_add.1, before.1 + 1);
    keys(cx, "ctrl-z");
    assert_eq!(state(&studio, cx).1, before.1);
    keys(cx, "ctrl-shift-z");
    assert_saved(
        &studio,
        cx,
        browser::GET_TEXT_ID,
        &expected_wait(),
        "invoice_text",
    );

    select_step(&studio, cx, "recent_invoice");
    add(&studio, cx, browser::EXTRACT_TABLE_ID);
    select_choice(&studio, cx, "session", "a");
    select_choice(&studio, cx, "table", "invoice_table");
    click(cx, COPY_TRIGGER);
    assert_eq!(options(&studio, cx), ["recent_invoice", "invoice_status"]);
    click(cx, SECOND);
    assert_stage(&studio, cx, &expected_wait());
    click(cx, "commit-insert");
    assert_saved(
        &studio,
        cx,
        browser::EXTRACT_TABLE_ID,
        &expected_wait(),
        "invoice_table",
    );
    assert_eq!(state(&studio, cx).1, before.1 + 2);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("invoices.lwflow");
    keys(cx, "ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(path.clone()));
    settle(cx);
    keys(cx, "ctrl-o");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![path]));
    settle(cx);
    assert_saved(
        &studio,
        cx,
        browser::GET_TEXT_ID,
        &expected_wait(),
        "invoice_text",
    );
    assert_saved(
        &studio,
        cx,
        browser::EXTRACT_TABLE_ID,
        &expected_wait(),
        "invoice_table",
    );
    assert_eq!(state(&studio, cx).1, 0);

    studio.update_in(cx, |s, _, c| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(id("invoice_status"));
        let saved = draft.binding_target().unwrap();
        draft
            .set_binding(
                &saved,
                Binding::Field {
                    action: browser::WAIT_ID.into(),
                    version: 1,
                    change: Change::Input {
                        key: "target".into(),
                        value: Some(Input::TargetRef(configured_target(
                            "a",
                            "Changed source",
                            LocatorKind::Text,
                        ))),
                    },
                },
            )
            .unwrap();
        c.notify();
    });
    settle(cx);
    assert_saved(
        &studio,
        cx,
        browser::GET_TEXT_ID,
        &expected_wait(),
        "invoice_text",
    );
    assert_saved(
        &studio,
        cx,
        browser::EXTRACT_TABLE_ID,
        &expected_wait(),
        "invoice_table",
    );
}

#[gpui::test]
fn browser_copy_saved_edit_reset_cancel_apply_and_single_target(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture(true));
    let manual = configured_target("a", "manual-target", LocatorKind::TestId);
    let before = state(&studio, cx);

    edit_all(&studio, cx, "invoice_text");
    assert_stage(&studio, cx, &manual);
    select_choice(&studio, cx, "text", "alternate_text");
    click(cx, COPY_TRIGGER);
    click(cx, SECOND);
    assert_stage(&studio, cx, &expected_wait());
    click(cx, "field-reset-1");
    assert_stage(&studio, cx, &manual);
    studio.read_with(cx, |s, _| {
        assert_eq!(form(s).test_choice_id("text"), Some("alternate_text"))
    });
    click(cx, COPY_TRIGGER);
    click(cx, SECOND);
    click(cx, "cancel-insert");
    assert_eq!(state(&studio, cx), before);

    edit_all(&studio, cx, "invoice_text");
    click(cx, COPY_TRIGGER);
    click(cx, SECOND);
    click(cx, "commit-insert");
    assert_saved(
        &studio,
        cx,
        browser::GET_TEXT_ID,
        &expected_wait(),
        "invoice_text",
    );
    assert_eq!(state(&studio, cx).1, before.1 + 1);
    keys(cx, "ctrl-z");
    assert_saved(&studio, cx, browser::GET_TEXT_ID, &manual, "invoice_text");
    keys(cx, "ctrl-shift-z");
    assert_saved(
        &studio,
        cx,
        browser::GET_TEXT_ID,
        &expected_wait(),
        "invoice_text",
    );

    select_step(&studio, cx, "invoice_table");
    click(cx, "file-edit-1");
    studio.read_with(cx, |s, _| assert_eq!(form(s).rows.len(), 1));
    click(cx, COPY_TRIGGER);
    assert_eq!(options(&studio, cx), ["recent_invoice", "invoice_status"]);
    click(cx, SECOND);
    click(cx, "commit-insert");
    assert_saved(
        &studio,
        cx,
        browser::EXTRACT_TABLE_ID,
        &expected_wait(),
        "invoice_table",
    );
    assert_eq!(state(&studio, cx).1, before.1 + 2);

    select_step(&studio, cx, "invoice_table");
    click(cx, "file-edit-1");
    click(cx, COPY_TRIGGER);
    click(cx, SECOND);
    click(cx, "commit-insert");
    assert_eq!(state(&studio, cx).1, before.1 + 2, "same target is a no-op");
}

#[gpui::test]
fn browser_copy_refuses_stale_choice_and_keeps_edits(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture(true));
    for stale in [
        "session",
        "gap",
        "document",
        "edited step",
        "revision",
        "draft text",
    ] {
        let editing = matches!(stale, "edited step" | "revision");
        if editing {
            edit_all(&studio, cx, "invoice_text");
        } else {
            select_step(&studio, cx, "recent_invoice");
            add(&studio, cx, browser::GET_TEXT_ID);
            select_choice(&studio, cx, "session", "a");
        }
        let value = studio.read_with(cx, |s, _| target(s).value.clone());
        studio.update_in(cx, |_, w, c| {
            value.update(c, |value, c| value.restore_value("keep-edit", w, c));
        });
        settle(cx);
        click(cx, COPY_TRIGGER);

        studio.update_in(cx, |s, w, c| {
            match stale {
                "session" => {
                    let Phase::Bindings(form) = &mut s.picker.as_mut().unwrap().phase else {
                        unreachable!();
                    };
                    let row = &mut form.rows[0];
                    row.index = row
                        .choices
                        .iter()
                        .position(|(id, _)| id.as_str() == "b")
                        .unwrap()
                        + 1;
                }
                "gap" => {
                    s.picker.as_mut().unwrap().target.slot =
                        s.document.editable().unwrap().root().target(1).slot;
                }
                "document" => s.document_session = Rc::new(()),
                "edited step" => {
                    s.document.editable_mut().unwrap().selected = Some(id("invoice_table"))
                }
                "revision" => {
                    let draft = s.document.editable_mut().unwrap();
                    let edit = draft.binding_target().unwrap();
                    draft
                        .set_binding(
                            &edit,
                            Binding::Field {
                                action: browser::GET_TEXT_ID.into(),
                                version: 1,
                                change: Change::Input {
                                    key: "target".into(),
                                    value: Some(Input::TargetRef(configured_target(
                                        "a",
                                        "changed",
                                        LocatorKind::Text,
                                    ))),
                                },
                            },
                        )
                        .unwrap();
                }
                "draft text" => value.update(c, |value, c| value.restore_value("newer-edit", w, c)),
                _ => unreachable!(),
            }
            c.notify();
        });
        settle(cx);
        let expected = if stale == "draft text" {
            "newer-edit"
        } else {
            "keep-edit"
        };
        let before = state(&studio, cx);
        click(cx, FIRST);
        assert!(
            cx.debug_bounds("browser-target-copy-stale").is_some(),
            "{stale}"
        );
        assert!(cx.debug_bounds(OPTIONS).is_none());
        studio.read_with(cx, |_, c| assert_eq!(value.read(c).value(), expected));
        assert_eq!(state(&studio, cx), before);
        click(cx, "cancel-insert");
    }
}

#[gpui::test]
fn browser_copy_rejects_retired_visit_and_respects_composition(app: &mut TestAppContext) {
    let (studio, cx) = mount(app, fixture(true));
    edit_all(&studio, cx, "invoice_text");
    click(cx, COPY_TRIGGER);
    let (old_trigger, old_offer) = studio.read_with(cx, |s, _| {
        let reuse = target(s).reuse.as_ref().unwrap();
        let menu = reuse.menu.borrow();
        (
            reuse.trigger.clone(),
            menu.as_ref().unwrap().offer.as_ref().unwrap().clone(),
        )
    });
    click(cx, "cancel-insert");

    edit_all(&studio, cx, "invoice_text");
    click(cx, COPY_TRIGGER);
    let before = state(&studio, cx);
    studio.update_in(cx, |s, w, c| {
        s.pick_browser_reuse(1, &old_trigger, &old_offer, 0, w, c)
    });
    assert!(cx.debug_bounds(OPTIONS).is_some());

    let value = studio.read_with(cx, |s, _| target(s).value.clone());
    studio.update_in(cx, |_, w, c| {
        value.update(c, |value, c| {
            value.replace_and_mark_text_in_range(None, "待ち", None, w, c);
        })
    });
    settle(cx);
    cx.update(|w, c| w.dispatch_action(Box::new(Dismiss), c));
    settle(cx);
    assert!(cx.debug_bounds(OPTIONS).is_some());
    studio.read_with(cx, |s, c| assert!(form(s).composing(c)));
    click(cx, FIRST);
    assert!(cx.debug_bounds(OPTIONS).is_some());
    studio.update_in(cx, |_, w, c| {
        value.update(c, |value, c| value.unmark_text(w, c))
    });
    settle(cx);
    let cancel = studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().cancel.clone());
    cx.update(|w, c| w.focus(&cancel, c));
    settle(cx);
    keys(cx, "escape");
    assert!(cx.debug_bounds(OPTIONS).is_none());
    assert!(cx.update(|w, _| cancel.is_focused(w)));
    keys(cx, "escape");
    assert_eq!(state(&studio, cx), before);
    studio.read_with(cx, |s, _| assert!(s.no_open_form()));
}

#[cfg(target_os = "linux")]
#[path = "browser_page_test.rs"]
mod page;
