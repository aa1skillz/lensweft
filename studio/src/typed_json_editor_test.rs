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
    cx.simulate_keystrokes("alt-o home enter");
    repaint(cx);
    if cx.debug_bounds("edit-typed-json-literal").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        repaint(cx);
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        repaint(cx);
    }
    assert!(cx.debug_bounds("properties-scroll").is_some());
    assert!(cx.debug_bounds("edit-typed-json-literal").is_some());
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
    // Debug bounds can exist for a row outside a scroller's clip. Require
    // the real opener to fit the viewport before the unchanged pointer path.
    let viewport =
        cx.update(|w, _| gpui::Bounds::new(gpui::point(px(0.), px(0.)), w.viewport_size()));
    let fields = cx.debug_bounds("properties-scroll").unwrap();
    let opener = cx.debug_bounds("edit-typed-json-literal").unwrap();
    assert!(
        viewport.contains(&opener.origin)
            && opener.right() <= viewport.right()
            && opener.bottom() <= viewport.bottom()
            && opener.left() >= fields.left()
            && opener.right() <= fields.right()
            && opener.bottom() <= fields.top(),
        "typed JSON opener {opener:?} must fit above fields {fields:?} in {viewport:?}"
    );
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
    let viewport =
        cx.update(|w, _| gpui::Bounds::new(gpui::point(px(0.), px(0.)), w.viewport_size()));
    let opener = cx.debug_bounds("edit-extract-json-path").unwrap();
    let fields = cx.debug_bounds("properties-scroll").unwrap();
    assert!(viewport.contains(&opener.origin) && opener.right() <= fields.right());
    assert!(opener.bottom() <= fields.top() && opener.left() >= fields.left());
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
