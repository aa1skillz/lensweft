use super::*;
use gpui::{ClipboardItem, Entity, Keystroke, TestAppContext, VisualTestContext};
use lensweft_editor::{
    Action, Input, Node,
    workflow::{OpenedWorkflow, decode},
};

const JSON: &[u8] = br#"{
 "schema_version":1,"workflow_id":"typed_json_fixture","name":"Typed JSON authoring","revision":7,
 "variables":[{"id":"destination","name":"Destination","type":"JSON","scope":"local"}],
 "resources":[],"subflows":[],"layout":{"positions":{}},"body":[{
   "id":"extract","kind":"action","action":"data.extract_json","version":1,
   "inputs":{
     "value":{"kind":"literal","value":{"type":"JSON","value":{"n":9007199254740993.0100}}},
     "path":{"kind":"literal","value":{"type":"Text","value":"  opaque $.location  "}}
   },
   "outputs":{"value":"destination"}
 }]
}"#;
const EDIT: &str = r#" { "n": 9007199254740993123456789, "d": 9007199254740993.0100, "x": null } "#;
const DUPLICATE: &str = r#"{"d":1,"d":2}"#;

fn repaint(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|w, c| {
        w.refresh();
        w.draw(c).clear(c);
    });
}

fn fixture(cx: &mut TestAppContext, compact: bool) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|cx| {
        ui::init_studio_kit(cx);
        assert!(ui::studio_kit_ready(cx));
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(if compact {
        size(px(352.), px(320.))
    } else {
        size(px(1320.), px(820.))
    });
    load(&studio, cx, compact);
    (studio, cx)
}

fn load(studio: &Entity<Studio>, cx: &mut VisualTestContext, compact: bool) {
    let OpenedWorkflow::Editable(model) = decode(JSON).unwrap() else {
        panic!("canonical exact schema-v1 typed fixture");
    };
    studio.update_in(cx, |s, w, c| {
        s.document = Document::Editable(Box::new(Draft::new(model)));
        s.document_session = Rc::new(());
        s.locale = if compact { Locale::Vi } else { Locale::En };
        s.apply_theme(compact, c);
        w.focus(&s.search_trigger, c);
        c.notify();
    });
    repaint(cx);
}

fn click(cx: &mut VisualTestContext, debug: &'static str) {
    let bounds = cx.debug_bounds(debug).expect("actual mounted target");
    assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
    cx.simulate_click(bounds.center(), Default::default());
    repaint(cx);
}

fn select_from_inspector(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("alt-3 alt-3 home");
    repaint(cx);
    if cx.debug_bounds("edit-typed-json-literal").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        repaint(cx);
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        repaint(cx);
    }
    assert!(cx.debug_bounds("edit-typed-json-literal").is_some());
}

fn assert_opener_fits(cx: &mut VisualTestContext, kind: EditKind) {
    // Debug bounds can exist outside the visible clip.
    let viewport =
        cx.update(|w, _| gpui::Bounds::new(gpui::point(px(0.), px(0.)), w.viewport_size()));
    let fields = cx.debug_bounds("properties-scroll").unwrap();
    let opener = cx.debug_bounds(kind.selector()).unwrap();
    assert!(
        viewport.contains(&opener.origin)
            && opener.right() <= viewport.right()
            && opener.bottom() <= viewport.bottom()
            && opener.left() >= fields.left()
            && opener.right() <= fields.right()
            && opener.bottom() <= fields.top(),
        "typed JSON opener {opener:?} must fit above fields {fields:?} in {viewport:?}"
    );
}

fn paste(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
    cx.simulate_keystrokes("ctrl-a ctrl-v");
    repaint(cx);
}

fn modal_escape(cx: &mut VisualTestContext, studio: &Entity<Studio>) {
    let keystroke = Keystroke::parse("escape").unwrap();
    for is_held in [false, true] {
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
        assert!(studio.read_with(cx, |s, _| s.typed_json_edit.is_some()));
    }
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
    repaint(cx);
    assert!(studio.read_with(cx, |s, _| s.typed_json_edit.is_none()));
}

fn inspect(draft: &Draft) -> (String, String, Id, u64, usize) {
    let Some(Node::Action {
        action: action @ Action::Catalog(node),
        ..
    }) = draft.selected_node()
    else {
        panic!("actual stable selected Extract JSON node");
    };
    assert_eq!((action.id(), action.version()), ("data.extract_json", 1));
    let Input::Json(value) = &node.bindings().inputs["value"] else {
        panic!("value remains typed JSON");
    };
    let Input::Text(path) = &node.bindings().inputs["path"] else {
        panic!("path stays opaque Text");
    };
    (
        serde_json::to_string(value.as_value()).unwrap(),
        path.clone(),
        node.bindings().outputs["value"].clone(),
        draft.document().revision(),
        draft.editor().undo_depth(),
    )
}

fn roundtrip_journey(cx: &mut TestAppContext, compact: bool) {
    let (studio, cx) = fixture(cx, compact);
    select_from_inspector(cx);
    let before = studio.read_with(cx, |s, _| inspect(s.document.editable().unwrap()));
    assert_opener_fits(cx, EditKind::Json);
    click(cx, "edit-typed-json-literal");
    let modal = cx.debug_bounds("typed-json-editor").unwrap();
    for name in ["typed-json-cancel", "typed-json-apply"] {
        assert!(modal.contains(&cx.debug_bounds(name).unwrap().center()));
    }
    paste(cx, DUPLICATE);
    cx.simulate_keystrokes("ctrl-enter");
    repaint(cx);
    assert!(cx.debug_bounds("typed-json-error").is_some());
    cx.update(|w, c| {
        let s = studio.read(c);
        let edit = s.typed_json_edit.as_ref().unwrap();
        let EditDraft::Json(editor) = &edit.draft else {
            panic!("the original JSON literal still uses the JSON editor");
        };
        assert_eq!(
            editor.apply(c).unwrap(),
            Source::Code(Language::Json, DUPLICATE.into())
        );
        assert!(edit.draft.focus_handle(c).is_focused(w));
        assert!(edit.error.is_some());
        assert_eq!(inspect(s.document.editable().unwrap()), before);
    });

    cx.simulate_keystrokes("ctrl-o f5");
    assert!(!cx.has_pending_prompt());
    studio.read_with(cx, |s, _| {
        assert!(s.typed_json_edit.is_some() && !s.file_busy && s.test_panel.is_none());
    });
    modal_escape(cx, &studio);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.typed_json_focus.is_focused(w) && s.typed_json_focus.is_rendered(w));
        assert_eq!(inspect(s.document.editable().unwrap()), before);
    });

    click(cx, "edit-typed-json-literal");
    paste(cx, EDIT);
    studio.read_with(cx, |s, _| {
        assert_eq!(inspect(s.document.editable().unwrap()), before)
    });
    if compact {
        click(cx, "typed-json-apply");
    } else {
        cx.simulate_keystrokes("ctrl-enter");
        repaint(cx);
    }
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        let after = inspect(d);
        assert!(s.typed_json_edit.is_none());
        assert!(
            after.0.contains("9007199254740993123456789")
                && after.0.contains("9007199254740993.0100")
        );
        assert_eq!((&after.1, &after.2), (&before.1, &before.2));
        assert_eq!((after.3, after.4), (before.3 + 1, 1));
        let OpenedWorkflow::Editable(reopened) = decode(&d.workflow_bytes()).unwrap() else {
            panic!("same canonical decoder for in-memory reopen proof");
        };
        assert_eq!(reopened.editor().document().body(), d.document().body());
    });
    cx.simulate_keystrokes("ctrl-z");
    repaint(cx);
    studio.read_with(cx, |s, _| {
        let after = inspect(s.document.editable().unwrap());
        assert_eq!(
            (&after.0, &after.1, &after.2, after.4),
            (&before.0, &before.1, &before.2, 0)
        );
    });
}

#[gpui::test]
fn typed_json_literal_properties_rejects_duplicate_and_undoes_exact_value_en_wide(
    cx: &mut TestAppContext,
) {
    roundtrip_journey(cx, false);
}

#[gpui::test]
fn typed_json_literal_properties_rejects_duplicate_and_undoes_exact_value_vi_compact(
    cx: &mut TestAppContext,
) {
    roundtrip_journey(cx, true);
}

#[gpui::test]
fn saved_json_openers_fit_compact_dock_and_overlay_in_both_locales(app: &mut TestAppContext) {
    use crate::workbench::{Mode, Side};

    for (width, mode) in [(340., Mode::Overlay), (352., Mode::Docked)] {
        for (locale, labels) in [
            (Locale::En, ["Edit JSON literal", "Edit JSON path"]),
            (Locale::Vi, ["Sửa giá trị JSON", "Sửa đường dẫn JSON"]),
        ] {
            let (studio, cx) = fixture(app, true);
            cx.simulate_accessibility_activation();
            cx.simulate_resize(size(px(width), px(320.)));
            studio.update(cx, |s, c| {
                s.locale = locale;
                c.notify();
            });
            repaint(cx);
            select_from_inspector(cx);
            let tree: serde_json::Value = cx.update(|w, c| {
                let shell = studio.read(c).measure_shell(w, c.text_scale_factor());
                assert_eq!(shell.layout.panel(Side::Right).mode, mode);
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap()
            });
            let nodes = tree["nodes"].as_object().unwrap();
            for (kind, label) in [EditKind::Json, EditKind::Path].into_iter().zip(labels) {
                assert_opener_fits(cx, kind);
                assert!(nodes.values().any(|n| n["aria"]["label"] == label));
                click(cx, kind.selector());
                modal_escape(cx, &studio);
                cx.update(|w, c| {
                    let focus = kind.focus(studio.read(c));
                    assert!(focus.is_rendered(w) && focus.is_focused(w));
                });
            }
        }
    }
}

#[gpui::test]
fn staged_json_edit_retires_previous_validation_without_committing(cx: &mut TestAppContext) {
    for compact in [false, true] {
        let (studio, cx) = fixture(cx, compact);
        select_from_inspector(cx);
        let (before, wire, history) = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            (
                inspect(draft),
                draft.workflow_bytes(),
                draft.editor().history_state(),
            )
        });
        click(cx, "edit-typed-json-literal");
        paste(cx, DUPLICATE);
        cx.simulate_keystrokes("ctrl-enter");
        repaint(cx);
        let (visit, field, rejected) = cx.update(|w, c| {
            let s = studio.read(c);
            let edit = s.typed_json_edit.as_ref().expect("actual Kit JSON modal");
            let error = s.locale.label(Msg::Source(
                "Use valid JSON with unique object keys.",
                "Dùng JSON hợp lệ với các khóa không trùng lặp.",
            ));
            assert_eq!(edit.error.as_deref(), Some(error));
            let field = edit.draft.focus_handle(c);
            assert!(field.is_focused(w) && field.is_rendered(w));
            assert_eq!(inspect(s.document.editable().unwrap()), before);
            (edit.visit.clone(), field, error)
        });
        assert!(cx.debug_bounds("typed-json-error").is_some());
        cx.simulate_keystrokes("left");
        repaint(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let edit = s.typed_json_edit.as_ref().unwrap();
            assert!(Rc::ptr_eq(&edit.visit, &visit) && field.is_focused(w));
            assert_eq!(edit.error.as_deref(), Some(rejected));
        });
        assert!(
            cx.debug_bounds("typed-json-error").is_some(),
            "caret-only move is not an edit"
        );
        paste(cx, DUPLICATE);
        assert!(
            cx.debug_bounds("typed-json-error").is_some(),
            "identical replacement is not new input"
        );
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.typed_json_edit.as_ref().unwrap().error.as_deref(),
                Some(rejected)
            )
        });

        paste(cx, EDIT);
        cx.update(|w, c| {
            let s = studio.read(c);
            let draft = s.document.editable().unwrap();
            let modal = s.typed_json_edit.as_ref().unwrap();
            assert!(Rc::ptr_eq(&modal.visit, &visit) && field.is_focused(w));
            let EditDraft::Json(editor) = &modal.draft else {
                panic!("same Kit buffer")
            };
            assert_eq!(
                editor.apply(c).unwrap(),
                Source::Code(Language::Json, EDIT.into())
            );
            assert_eq!(draft.workflow_bytes(), wire);
            assert_eq!(draft.editor().history_state(), history);
            assert!(
                modal.error.is_none(),
                "new staged JSON still shows the previous Apply diagnostic"
            );
        });
        assert!(cx.debug_bounds("typed-json-error").is_none());

        if compact {
            click(cx, "typed-json-apply");
        } else {
            cx.simulate_keystrokes("ctrl-enter");
            repaint(cx);
        }
        cx.update(|w, c| {
            let s = studio.read(c);
            let after = inspect(s.document.editable().unwrap());
            assert!(s.typed_json_edit.is_none() && s.typed_json_focus.is_focused(w));
            assert!(after.0.contains("9007199254740993123456789"));
            assert_eq!((&after.1, &after.2), (&before.1, &before.2));
            assert_eq!((after.3, after.4), (before.3 + 1, before.4 + 1));
        });
        cx.simulate_keystrokes("ctrl-z");
        repaint(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let after = inspect(draft);
            assert_eq!(
                (&after.0, &after.1, &after.2, after.4),
                (&before.0, &before.1, &before.2, before.4)
            );
            assert_eq!(draft.editor().history_state(), history);
        });
    }
}

#[gpui::test]
fn typed_json_literal_properties_refuses_same_revision_replacement(cx: &mut TestAppContext) {
    let (studio, cx) = fixture(cx, false);
    select_from_inspector(cx);
    click(cx, "edit-typed-json-literal");
    paste(cx, EDIT);
    studio.update(cx, |s, c| {
        let wire = s.document.editable().unwrap().workflow_bytes();
        let OpenedWorkflow::Editable(model) = decode(&wire).unwrap() else {
            panic!("same wire/revision synthetic session replacement");
        };
        let selected = s.document.editable().unwrap().selected.clone();
        let mut replacement = Draft::new(model);
        replacement.selected = selected;
        s.document = Document::Editable(Box::new(replacement));
        s.document_session = Rc::new(());
        c.notify();
    });
    repaint(cx);
    click(cx, "typed-json-apply");
    studio.read_with(cx, |s, _| {
        assert!(s.typed_json_edit.is_none());
        let current = inspect(s.document.editable().unwrap());
        assert!(current.0.contains("9007199254740993.0100"));
        assert!(!current.0.contains("9007199254740993123456789"));
        assert_eq!((current.3, current.4), (7, 0));
    });
}

#[gpui::test]
fn saved_extract_json_path_updates_only_the_literal_and_restores_the_origin(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = fixture(cx, true);
    select_from_inspector(cx);
    let before = studio.read_with(cx, |s, _| inspect(s.document.editable().unwrap()));
    assert_opener_fits(cx, EditKind::Path);
    click(cx, "edit-extract-json-path");
    studio.read_with(cx, |s, c| {
        let edit = s.typed_json_edit.as_ref().unwrap();
        let EditDraft::Path(input) = &edit.draft else {
            panic!("Path opens the native Text field, not JSON or a chooser");
        };
        assert_eq!(input.read(c).value(), before.1);
    });
    let changed = "  opaque ./[not a file] · đường  ";
    paste(cx, changed);
    modal_escape(cx, &studio);
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.typed_json_path_focus.is_focused(w));
        assert_eq!(inspect(s.document.editable().unwrap()), before);
    });

    click(cx, "edit-extract-json-path");
    paste(cx, changed);
    click(cx, "typed-json-apply");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let after = inspect(draft);
        assert_eq!(
            (&after.0, after.1.as_str(), &after.2),
            (&before.0, changed, &before.2)
        );
        assert_eq!((after.3, after.4), (before.3 + 1, 1));
        assert!(s.typed_json_edit.is_none());
    });
    cx.simulate_keystrokes("ctrl-z");
    repaint(cx);
    studio.read_with(cx, |s, _| {
        let after = inspect(s.document.editable().unwrap());
        assert_eq!(
            (&after.0, &after.1, &after.2, after.4),
            (&before.0, &before.1, &before.2, 0),
        );
    });
}

#[gpui::test]
fn saved_extract_json_path_keeps_edit_and_paint_identity_with_their_document(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = fixture(cx, false);
    select_from_inspector(cx);
    let origin = studio.read_with(cx, |s, _| {
        Paint::project(s, s.document.editable().unwrap()).unwrap()
    });
    let id = EditKind::Path.button_id(&origin);
    click(cx, "edit-extract-json-path");
    paste(cx, "only in the abandoned field draft");
    let wire = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    studio.update(cx, |s, c| {
        let OpenedWorkflow::Editable(model) = decode(&wire).unwrap() else {
            panic!("valid synthetic workflow");
        };
        let selected = s.document.editable().unwrap().selected.clone();
        let mut replacement = Draft::new(model);
        replacement.selected = selected;
        s.document = Document::Editable(Box::new(replacement));
        s.document_session = Rc::new(());
        c.notify();
    });
    repaint(cx);
    studio.read_with(cx, |s, _| {
        let current = Paint::project(s, s.document.editable().unwrap()).unwrap();
        assert!(!origin.matches(s));
        assert_ne!(id, EditKind::Path.button_id(&current));
    });
    click(cx, "typed-json-apply");
    studio.read_with(cx, |s, _| {
        let current = s.document.editable().unwrap();
        assert_eq!(current.workflow_bytes(), wire);
        assert_eq!(current.editor().undo_depth(), 0);
        assert!(s.typed_json_edit.is_none());
    });
    click(cx, "edit-extract-json-path");
    studio.read_with(cx, |s, _| {
        assert!(matches!(
            &s.typed_json_edit.as_ref().unwrap().draft,
            EditDraft::Path(_)
        ));
    });
}

#[gpui::test]
fn restore_original_extract_json_then_save_and_reopen_exact_authored_value(
    cx: &mut TestAppContext,
) {
    for compact in [false, true] {
        let (studio, cx) = fixture(cx, compact);
        cx.update(|w, _| w.activate_window());
        select_from_inspector(cx);
        let (before, original) = studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (d.workflow_bytes(), inspect(d))
        });
        click(cx, "edit-typed-json-literal");
        paste(cx, DUPLICATE);
        cx.simulate_keystrokes("ctrl-enter");
        repaint(cx);
        assert!(cx.debug_bounds("typed-json-error").is_some());
        let old = studio.read_with(cx, |s, _| s.typed_json_edit.as_ref().unwrap().visit.clone());
        if compact {
            let dialog = cx.debug_bounds("typed-json-editor").unwrap();
            let restore = cx.debug_bounds("typed-json-restore-original").unwrap();
            assert!(dialog.contains(&restore.center()));
            click(cx, "typed-json-restore-original");
        } else {
            cx.simulate_keystrokes("alt-r");
            repaint(cx);
        }
        assert!(cx.debug_bounds("typed-json-error").is_none());
        studio.update_in(cx, |s, w, app| {
            s.typed_json_request(&old, Request::Apply, w, app);
            let current = s.typed_json_edit.as_ref().unwrap();
            assert!(!Rc::ptr_eq(&old, &current.visit));
            let EditDraft::Json(buffer) = &current.draft else {
                panic!("the current native JSON editor remains mounted")
            };
            assert!(buffer.focus_handle(app).is_focused(w));
            assert!(
                matches!(buffer.apply(app), Ok(Source::Code(Language::Json, text))
                if text == original.0)
            );
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });

        paste(cx, EDIT);
        click(cx, "typed-json-apply");
        assert!(studio.read_with(cx, |s, _| s.typed_json_edit.is_none()));
        let authored = studio.read_with(cx, |s, _| inspect(s.document.editable().unwrap()));
        assert!(authored.0.contains("9007199254740993123456789"));
        assert!(authored.0.contains("9007199254740993.0100"));
        assert_eq!((&authored.1, &authored.2), (&original.1, &original.2));
        assert_eq!(authored.4, original.4 + 1);

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("restored-extract-json.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        repaint(cx);
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path]));
        repaint(cx);
        select_from_inspector(cx);
        let reopened = studio.read_with(cx, |s, _| inspect(s.document.editable().unwrap()));
        assert_eq!(
            (&reopened.0, &reopened.1, &reopened.2),
            (&authored.0, &authored.1, &authored.2)
        );
        assert_eq!(reopened.4, 0);
    }
}

fn mounted_extract_encoded_budget(
    cx: &mut TestAppContext,
    kind: EditKind,
    locale: Locale,
    error: &str,
) {
    use lensweft_editor::workflow::{DraftEditError, MAX_WORKFLOW_BYTES};
    use serde_json::{Value, json};

    // Derive layout padding from the same decoder/compact encoder used by
    // the live workflow. Never put the large filler in a visible control.
    let editable = |wire: &[u8]| {
        let OpenedWorkflow::Editable(draft) = decode(wire).unwrap() else {
            panic!("exact Extract JSON v1 remains editable");
        };
        draft
    };
    let mut seed_model: Value = serde_json::from_slice(JSON).unwrap();
    seed_model["layout"]["groups"] = json!([{"id":"padding","name":"p","members":[]}]);
    seed_model["body"][0]["inputs"]["value"]["value"]["value"] = json!(0);
    seed_model["body"][0]["inputs"]["path"]["value"]["value"] = json!("x");
    let canonical = editable(&serde_json::to_vec(&seed_model).unwrap())
        .to_bytes()
        .unwrap();
    let mut seed: Value = serde_json::from_slice(&canonical).unwrap();
    let frame = serde_json::to_vec(&seed).unwrap().len() - 1; // subtract the padding seed
    seed["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - 1 - frame));
    let compact = serde_json::to_vec(&seed).unwrap();
    assert_eq!(compact.len(), MAX_WORKFLOW_BYTES - 1);
    let workflow = editable(&compact);
    let wire = workflow.to_bytes().unwrap();
    assert_eq!(wire.len(), MAX_WORKFLOW_BYTES);
    assert!(wire.strip_suffix(b"\n") == Some(compact.as_slice()));
    let history = workflow.editor().history_state();
    let target = workflow.editor().document().id().clone();
    let node = Id::new("extract").unwrap();
    let rev = workflow.editor().document().revision();
    assert_eq!(rev, 7);
    let long_json = r#"{"exact":9007199254740993.0100}"#;
    let (oversize_text, retry_text, field, oversized, retry) = match kind {
        EditKind::Json => (
            long_json,
            "1",
            "value",
            serde_json::from_str::<Value>(long_json).unwrap(),
            json!(1),
        ),
        // Quotes increase the encoded size as well as the Text length.
        EditKind::Path => ("\"\"", "y", "path", json!("\"\""), json!("y")),
    };
    let projected = |value: Value| {
        let mut changed = seed.clone();
        changed["revision"] = json!(8);
        changed["body"][0]["inputs"][field]["value"]["value"] = value;
        serde_json::to_vec(&changed).unwrap()
    };
    assert!(projected(oversized).len() > MAX_WORKFLOW_BYTES);
    let mut expected = projected(retry);
    assert_eq!(expected.len(), MAX_WORKFLOW_BYTES - 1);
    expected.push(b'\n');

    let mut trial = editable(&wire);
    let binding = match kind {
        EditKind::Json => typed_json_binding::change(oversize_text).unwrap(),
        EditKind::Path => typed_json_binding::path_change(oversize_text),
    };
    assert_eq!(
        trial.dispatch_with_diagnostic(lensweft_editor::Command::SetBinding {
            workflow: target,
            revision: rev,
            node_id: node,
            binding,
        }),
        Err(DraftEditError::WireTooLarge)
    );
    assert!(trial.to_bytes().unwrap() == wire);
    assert_eq!(trial.editor().history_state(), history);

    let (studio, cx) = fixture(cx, false);
    cx.simulate_accessibility_activation();
    cx.update(|w, _| w.activate_window());
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.replace_document(
            Document::Editable(Box::new(Draft::new(workflow))),
            "Synthetic",
            w,
            c,
        );
    });
    repaint(cx);
    select_from_inspector(cx);
    let before = studio.read_with(cx, |s, _| inspect(s.document.editable().unwrap()));
    click(cx, kind.selector());
    let visit = studio.read_with(cx, |s, _| s.typed_json_edit.as_ref().unwrap().visit.clone());
    // Actual window keyboard text entry; do not use a clipboard provider.
    let type_exact = |cx: &mut VisualTestContext, text: &str| {
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input(text);
        repaint(cx);
        studio.read_with(cx, |s, c| {
            let edit = s.typed_json_edit.as_ref().expect("current mounted editor");
            match &edit.draft {
                EditDraft::Json(editor) => assert_eq!(
                    editor.apply(c).unwrap(),
                    Source::Code(Language::Json, text.into()),
                    "keyboard input must preserve exact JSON spelling before Apply"
                ),
                EditDraft::Path(input) => assert_eq!(
                    input.read(c).value(),
                    text,
                    "keyboard input must preserve exact opaque Path before Apply"
                ),
            }
        });
    };
    type_exact(cx, oversize_text);
    click(cx, "typed-json-apply");
    assert!(cx.debug_bounds("typed-json-error").is_some());
    cx.update(|w, c| {
        let s = studio.read(c);
        let draft = s.document.editable().unwrap();
        let staged = s
            .typed_json_edit
            .as_ref()
            .expect("recoverable refusal must not close the editor");
        assert!(Rc::ptr_eq(&visit, &staged.visit));
        assert!(
            draft.workflow_bytes() == wire,
            "refusal leaves bytes unchanged"
        );
        assert_eq!(draft.editor().history_state(), history);
        assert_eq!(inspect(draft), before);
        assert!(staged.draft.focus_handle(c).is_focused(w));
        match &staged.draft {
            EditDraft::Json(editor) => assert_eq!(
                editor.apply(c).unwrap(),
                Source::Code(Language::Json, oversize_text.into())
            ),
            EditDraft::Path(input) => assert_eq!(input.read(c).value(), oversize_text),
        }
        assert_eq!(
            staged.error.as_deref(),
            Some(error),
            "show the actual workflow encoding limit"
        );
    });

    if let EditKind::Path = kind {
        use gpui::EntityInputHandler;

        // Caret-only notifications and byte-identical marked/committed text
        // do not supersede the refusal for the still-oversized Path.
        cx.simulate_keystrokes("left");
        repaint(cx);
        assert!(cx.debug_bounds("typed-json-error").is_some());
        let input = studio.read_with(cx, |s, _| {
            let EditDraft::Path(input) = &s.typed_json_edit.as_ref().unwrap().draft else {
                panic!("the same live Path editor");
            };
            input.clone()
        });
        cx.update(|w, c| {
            input.update(c, |text, c| {
                let end = text.value().encode_utf16().count();
                text.replace_and_mark_text_in_range(Some(0..end), oversize_text, None, w, c);
                assert!(text.is_composing());
            });
        });
        repaint(cx);
        assert!(cx.debug_bounds("typed-json-error").is_some());
        cx.update(|w, c| input.update(c, |text, c| text.unmark_text(w, c)));
        repaint(cx);
        assert!(cx.debug_bounds("typed-json-error").is_some());
    }
    type_exact(cx, retry_text);
    if let EditKind::Path = kind {
        assert!(
            cx.debug_bounds("typed-json-error").is_none(),
            "a committed repair must retire the previous Path refusal before Apply"
        );
        cx.update(|w, c| {
            let s = studio.read(c);
            let staged = s.typed_json_edit.as_ref().expect("same Path draft");
            assert!(Rc::ptr_eq(&visit, &staged.visit));
            assert!(staged.draft.focus_handle(c).is_focused(w));
            assert!(staged.error.is_none());
            let draft = s.document.editable().unwrap();
            assert!(draft.workflow_bytes() == wire);
            assert_eq!(draft.editor().history_state(), history);
            assert_eq!(inspect(draft), before);
        });
    }
    click(cx, "typed-json-apply");
    studio.read_with(cx, |s, _| {
        assert!(s.typed_json_edit.is_none());
        let draft = s.document.editable().unwrap();
        assert!(draft.workflow_bytes() == expected);
        let after = inspect(draft);
        assert_eq!((after.2, after.3, after.4), (before.2.clone(), rev + 1, 1));
    });
    // Verify the retried wire with the same decoder and encoder, without a path prompt.
    let reopened = editable(&expected);
    assert_eq!(reopened.to_bytes().unwrap(), expected);
    cx.simulate_keystrokes("ctrl-z");
    repaint(cx);
    studio.read_with(cx, |s, _| {
        let after_undo = inspect(s.document.editable().unwrap());
        assert_eq!(
            (&after_undo.0, &after_undo.1, &after_undo.2, after_undo.4),
            (&before.0, &before.1, &before.2, before.4),
        );
    });
    studio.update_in(cx, |s, w, c| {
        s.replace_document(
            Document::Editable(Box::new(Draft::new(reopened))),
            "Synthetic",
            w,
            c,
        );
    });
    repaint(cx);
    select_from_inspector(cx);
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.workflow_bytes() == expected);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
    assert!(!cx.did_prompt_for_new_path() && !cx.did_prompt_for_paths());
}

#[gpui::test]
fn saved_extract_value_reports_workflow_budget_and_retries_same_input_en_in_memory(
    cx: &mut TestAppContext,
) {
    mounted_extract_encoded_budget(
        cx,
        EditKind::Json,
        Locale::En,
        "This edit would exceed the workflow size limit. Remove some content and try again.",
    );
}

#[gpui::test]
fn saved_extract_path_reports_workflow_budget_and_retries_same_input_vi_in_memory(
    cx: &mut TestAppContext,
) {
    mounted_extract_encoded_budget(
        cx,
        EditKind::Path,
        Locale::Vi,
        "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
    );
}
