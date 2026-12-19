use super::*;
use gpui::{TestAppContext, VisualTestContext};

fn assert_variable_list_focus(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    cx.update(|w, c| {
        let form = studio.read(c).variables.as_ref().expect("open Variables");
        assert!(
            form.list.is_focused(w),
            "Tab must cross all four declared type controls before reaching the list"
        );
    });
}
use lensweft_editor::Id;

fn choose_sanitize_binding_and_settle(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    index: usize,
    role: &FieldRole,
    key: &str,
    declaration: &str,
) {
    let (pin, target) = studio.read_with(cx, |s, _| {
        (DraftPin::current(s).unwrap(), s.file_focus[index].clone())
    });
    cx.simulate_keystrokes("end enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.binding_lens.is_none() && s.variables.is_none());
        assert!(
            pin.matches(s),
            "the navigation stays in the same draft session"
        );
        assert!(
            s.focus.is_focused(w) && !target.is_focused(w),
            "Properties focus is parked until the chosen field renders"
        );
        let draft = s.document.editable().unwrap();
        let Some(Node::Action { id, action }) = draft.selected_node() else {
            panic!("the chosen Lens use must select its authored action");
        };
        assert_eq!(id.as_str(), "sanitize");
        let entry = crate::catalog::binding_entry(action).unwrap();
        assert_eq!((entry.id, entry.version), ("text.sanitize_filename", 1));
        let field = entry.fields().nth(index).unwrap();
        assert_eq!((&field.role, field.key), (role, key));
        assert_eq!(
            inspectable_variable(draft, index).map(|variable| variable.id.as_str()),
            Some(declaration)
        );
    });
    // The first delivery can still see the old overlay's rendered tree. One
    // bounded recheck follows the paint, then reveal can request its own frame.
    // TestApp keystrokes do not pump platform frames.
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.simulate_next_frame(c);
            w.refresh();
            w.draw(c).clear(c);
        });
    }
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(pin.matches(s));
        assert_eq!(s.file_focus[index], target);
        assert!(
            target.is_rendered(w) && target.is_focused(w),
            "the exact authored Properties field must take rendered focus after its frame"
        );
    });
}

#[gpui::test]
fn data_lens_follows_reopened_bindings_without_editing_them(cx: &mut TestAppContext) {
    cx.update(|cx| {
        super::super::bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(1320.), px(820.)));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("authored.lwflow");
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/typed-provenance.lwflow");
    std::fs::copy(sample, &path).unwrap();
    studio.update_in(cx, |s, w, c| {
        s.load_file(path.clone(), w, c);
        s.document.editable_mut().unwrap().selected = Some(Id::new("replace").unwrap());
        w.focus(&s.file_focus[1], c);
        c.notify();
    });
    // Make a real edit in the literal Find field, save, then reopen from disk.
    cx.simulate_keystrokes("enter ctrl-a z enter");
    let wire = studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert!(draft.is_dirty());
        assert_eq!(draft.editor().undo_depth(), 1);
        draft.workflow_bytes()
    });
    cx.simulate_keystrokes("ctrl-s");
    studio.update_in(cx, |s, w, c| {
        assert!(!s.document.editable().unwrap().is_dirty());
        s.load_file(path.clone(), w, c);
        s.document.editable_mut().unwrap().selected = Some(Id::new("replace").unwrap());
        w.focus(&s.edit_all_focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("tab enter");
    studio.read_with(cx, |s, _| {
        let panel = s.binding_lens.as_ref().unwrap();
        assert_eq!(panel.declaration, "Result · src");
        assert_eq!(panel.lens.total, 3);
    });
    cx.simulate_keystrokes("f5 ctrl-z tab shift-tab escape");
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.binding_lens.is_none() && s.test_panel.is_none());
        assert!(s.lens_focus[0].is_focused(w));
    });
    // Skip both literal fields. The output and the input have the same key.
    cx.simulate_keystrokes("tab space");
    studio.read_with(cx, |s, _| {
        let panel = s.binding_lens.as_ref().unwrap();
        assert_eq!(panel.declaration, "Result · dest");
        assert!(matches!(panel.lens.origin, Origin::Field { index: 3, .. }));
        assert_eq!(panel.lens.total, 2);
    });
    cx.simulate_resize(size(px(640.), px(430.)));
    choose_sanitize_binding_and_settle(&studio, cx, 1, &FieldRole::Output, "name", "dest");
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.binding_lens.is_none() && s.file_focus[1].is_focused(w));
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "sanitize");
        assert_eq!(draft.workflow_bytes(), wire);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(!draft.is_dirty());
    });
    assert_eq!(std::fs::read(path).unwrap(), wire);
}

#[gpui::test]
fn variables_open_data_lens_without_a_step_and_jump_to_the_exact_binding(cx: &mut TestAppContext) {
    cx.update(|cx| {
        super::super::bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(640.), px(430.)));
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/typed-provenance.lwflow");
    let wire = studio.update_in(cx, |s, w, c| {
        s.load_file(sample.clone(), w, c);
        let draft = s.document.editable_mut().unwrap();
        draft.selected = None;
        let wire = draft.workflow_bytes();
        s.open_variables(w, c);
        wire
    });
    // A duplicate display name, two different roles. Local uses its target,
    // while the workflow input has three authored sources across both arms.
    cx.simulate_keystrokes("tab tab tab tab tab");
    assert_variable_list_focus(&studio, cx);
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let panel = s.binding_lens.as_ref().unwrap();
        assert_eq!(panel.declaration, "Result · local");
        assert_eq!(panel.lens.uses.len(), 1);
        assert_eq!(panel.lens.uses[0].node.as_str(), "trim");
        assert_eq!(panel.lens.uses[0].field_index, 1);
    });
    cx.simulate_keystrokes("escape");
    cx.update(|w, c| {
        assert!(
            studio
                .read(c)
                .variables
                .as_ref()
                .unwrap()
                .list
                .is_focused(w)
        )
    });
    cx.simulate_keystrokes("alt-i tab tab tab tab tab");
    assert_variable_list_focus(&studio, cx);
    cx.simulate_keystrokes("space");
    studio.read_with(cx, |s, _| {
        let panel = s.binding_lens.as_ref().unwrap();
        assert_eq!(panel.declaration, "Result · src");
        assert_eq!(panel.lens.total, 3);
    });
    choose_sanitize_binding_and_settle(&studio, cx, 0, &FieldRole::Input, "text", "src");
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.variables.is_none() && s.binding_lens.is_none());
        assert!(s.file_focus[0].is_focused(w));
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref().unwrap().as_str(), "sanitize");
        assert_eq!(draft.workflow_bytes(), wire);
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(!draft.is_dirty());
    });
}

#[gpui::test]
fn unbound_declaration_has_no_jump_and_stale_selection_cannot_navigate(cx: &mut TestAppContext) {
    cx.update(|cx| {
        super::super::bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(352.), px(320.)));
    studio.update_in(cx, |s, w, c| {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/typed-provenance.lwflow");
        s.load_file(sample, w, c);
        s.locale = Locale::Vi;
        s.open_variables(w, c);
    });
    cx.simulate_keystrokes("alt-i n e w enter");
    studio.update_in(cx, |s, w, c| s.open_variables(w, c));
    cx.simulate_keystrokes("alt-i tab tab tab tab tab");
    assert_variable_list_focus(&studio, cx);
    cx.simulate_keystrokes("end enter tab shift-tab end");
    cx.update(|w, c| {
        let s = studio.read(c);
        let panel = s.binding_lens.as_ref().unwrap();
        assert!(panel.close.is_focused(w));
        assert_eq!(panel.lens.variable.name, "new");
        assert_eq!(panel.lens.total, 0);
        assert!(panel.rows.is_empty());
    });
    cx.simulate_keystrokes("enter home enter");
    let selection = studio.update_in(cx, |s, _, _| {
        assert_eq!(s.binding_lens.as_ref().unwrap().lens.total, 3);
        let draft = s.document.editable_mut().unwrap();
        draft.undo().unwrap();
        draft.selected.clone()
    });
    cx.simulate_keystrokes("end enter");
    cx.update(|w, c| {
        let s = studio.read(c);
        assert!(s.binding_lens.is_none());
        assert!(s.variables.as_ref().unwrap().list.is_focused(w));
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected, selection);
        assert_eq!(draft.editor().undo_depth(), 0);
    });
}

#[gpui::test]
fn imported_json_declaration_is_read_only_localized_and_current(cx: &mut TestAppContext) {
    use lensweft_editor::{Binding, Change, Input};

    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let fixture = br#"{
      "schema_version": 1, "workflow_id": "inspect_json", "name": "JSON Lens",
      "revision": 3, "variables": [
        {"id":"bound_json","name":"Same name","type":"JSON","scope":"local"},
        {"id":"other_json","name":"Same name","type":"JSON","scope":"local"}
      ],
      "resources": [], "subflows": [], "layout": {"positions": {}},
      "body": [{
        "id":"parse","kind":"action","action":"data.parse_json","version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"not JSON | private fixture"}}},
        "outputs":{"value":"bound_json"}
      }]
    }"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lens.lwflow");
    std::fs::write(&path, fixture).unwrap();

    for (locale, copy) in [
        (
            Locale::En,
            "Parse JSON declares this variable as its output. No value was inspected.",
        ),
        (
            Locale::Vi,
            "Biến này được khai báo là đầu ra của bước Phân tích JSON. Không đọc giá trị của biến.",
        ),
    ] {
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(640.), px(430.)));
        studio.update_in(cx, |s, _, c| {
            s.locale = locale;
            c.notify();
        });
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        cx.run_until_parked();
        let (wire, selection) = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().expect("actual opened JSON draft");
            assert_eq!(draft.path(), Some(path.as_path()));
            (draft.workflow_bytes(), draft.selected.clone())
        });
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.variables");
        cx.simulate_keystrokes("enter tab tab tab tab tab");
        assert_variable_list_focus(&studio, cx);
        cx.simulate_keystrokes("home enter");
        cx.update(|w, c| {
            let s = studio.read(c);
            let lens = s.binding_lens.as_ref().expect("bound declaration Lens");
            assert_eq!(lens.lens.variable.id.as_str(), "bound_json");
            assert!(lens.lens.json_declared_target);
            assert!(lens.rows.is_empty() && lens.close.is_focused(w));
            assert_eq!(s.locale.label(Msg::JsonLiteralDeclaredOutput), copy);
        });
        #[cfg(debug_assertions)]
        assert!(cx.debug_bounds("binding-lens-json-target").is_some());

        cx.simulate_keystrokes("escape end enter");
        studio.read_with(cx, |s, _| {
            let lens = s.binding_lens.as_ref().expect("second declaration Lens");
            assert_eq!(lens.lens.variable.id.as_str(), "other_json");
            assert!(!lens.lens.json_declared_target && lens.rows.is_empty());
        });
        #[cfg(debug_assertions)]
        assert!(cx.debug_bounds("binding-lens-json-target").is_none());
        cx.simulate_keystrokes("escape home enter");
        studio.update_in(cx, |s, _, c| {
            let lens = s.binding_lens.as_ref().expect("bound declaration Lens");
            assert!(lens.lens.json_declared_target);
            let draft = s.document.editable_mut().unwrap();
            assert_eq!(draft.selected, selection);
            assert_eq!(draft.workflow_bytes(), wire);
            assert_eq!(draft.editor().undo_depth(), 0);
            assert!(!draft.is_dirty());

            // Advance the draft through the existing editor command while the
            // old Lens is held. No user editing is possible through this modal.
            draft.selected = Some(Id::new("parse").unwrap());
            let target = draft.binding_target().unwrap();
            assert!(
                draft
                    .set_binding(
                        &target,
                        Binding::Field {
                            action: "data.parse_json".into(),
                            version: 1,
                            change: Change::Input {
                                key: "text".into(),
                                value: Some(Input::Text("true".into())),
                            },
                        },
                    )
                    .unwrap()
            );
            assert!(!lens.lens.is_current(draft));
            c.notify();
        });
        cx.run_until_parked();
        #[cfg(debug_assertions)]
        assert!(cx.debug_bounds("binding-lens-json-target").is_none());
        cx.simulate_keystrokes("escape");
        assert_variable_list_focus(&studio, cx);
        assert_eq!(std::fs::read(&path).unwrap(), fixture);
    }
}

#[gpui::test]
fn dv21_lens_ownership_survives_duplicate_labels_without_inspecting_values(
    cx: &mut TestAppContext,
) {
    use gpui::ClipboardItem;
    cx.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    let dir = tempfile::tempdir().unwrap();
    let same = dir.path().join("same.lwflow");
    let different = dir.path().join("different.lwflow");
    let fixture = include_str!("../samples/typed-provenance.lwflow");
    std::fs::write(&same, fixture).unwrap();
    let replacement = fixture.replace("\"src\"", "\"src_replaced\"");
    std::fs::write(&different, &replacement).unwrap();
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(640.), px(430.)));
        let node = Id::new("replace").unwrap();
        let source = Id::new("src").unwrap();
        let prior_lens = studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.load_file(same.clone(), w, c);
            let draft = s.document.editable_mut().unwrap();
            draft.selected = Some(node.clone());
            let lens = inspect(draft, 0).unwrap();
            assert_eq!(lens.variable.id, source);
            assert_eq!(inspect(draft, 3).unwrap().variable.id.as_str(), "dest");
            assert_eq!(lens.total, 3);
            let panel_lens = inspect(draft, 0).unwrap();
            s.show_binding_lens(panel_lens, w, c);
            c.write_to_clipboard(ClipboardItem::new_string("clipboard unchanged".into()));
            lens
        });
        cx.run_until_parked();
        #[cfg(debug_assertions)]
        {
            assert!(cx.debug_bounds("binding-lens-provenance").is_some());
            assert!(cx.debug_bounds("binding-lens-value-withheld").is_some());
            assert!(cx.debug_bounds("binding-use-0").is_some());
        }
        cx.simulate_keystrokes("ctrl-c");
        cx.update(|_, c| {
            assert_eq!(
                c.read_from_clipboard().unwrap().text().unwrap(),
                "clipboard unchanged"
            )
        });

        // Fault injection only: normal load drops the prior mounted panel.
        studio.update_in(cx, |s, w, c| {
            let old = s.binding_lens.take().unwrap();
            s.load_file(same.clone(), w, c);
            assert!(s.binding_lens.is_none());
            let draft = s.document.editable_mut().unwrap();
            draft.selected = Some(node.clone());
            assert!(old.lens.is_current(draft));
            assert!(!old.pin.matches(s));
            assert!(!s.binding_lens_current(&old));
            s.binding_lens = Some(old);
            c.notify();
        });
        cx.run_until_parked();
        #[cfg(debug_assertions)]
        {
            assert!(
                cx.debug_bounds("binding-lens-provenance-unavailable")
                    .is_some()
            );
            assert!(cx.debug_bounds("binding-lens-provenance").is_none());
            assert!(cx.debug_bounds("binding-use-0").is_none());
        }
        studio.update_in(cx, |s, w, c| s.close_binding_lens(Some(2), w, c));
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref(), Some(&node));
            assert!(!draft.is_dirty());
            assert_eq!(draft.editor().undo_depth(), 0);
        });
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![different.clone()]));
        cx.run_until_parked();
        studio.update_in(cx, |s, _, _| {
            assert!(s.binding_lens.is_none());
            let draft = s.document.editable_mut().unwrap();
            assert_eq!(
                draft.path(),
                Some(different.canonicalize().unwrap().as_path())
            );
            assert_eq!(draft.document().id(), &prior_lens.workflow);
            assert_eq!(draft.document().revision(), prior_lens.revision);
            draft.selected = Some(node.clone());
            assert!(!prior_lens.is_current(draft));
            let current = inspect(draft, 0).unwrap();
            assert_eq!(current.variable.name, prior_lens.variable.name);
            assert_eq!(current.variable.id.as_str(), "src_replaced");
            assert!(!draft.is_dirty());
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
    assert_eq!(std::fs::read_to_string(same).unwrap(), fixture);
    assert_eq!(std::fs::read_to_string(different).unwrap(), replacement);
}

#[gpui::test]
fn dv21_structured_lens_marks_directed_metadata_without_values(cx: &mut TestAppContext) {
    use gpui::ClipboardItem;
    use lensweft_editor::{
        Action, Binding, Bindings, Change, EditorSession, Input, Node, Scalar, Variable,
        WorkflowDocument, workflow::WorkflowDraft,
    };

    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let id = |s: &str| Id::new(s).unwrap();
    let var = |key, ty, scope| Variable {
        id: id(key),
        name: "Same".into(),
        ty,
        scope,
    };
    let vars = vec![
        var("table", Scalar::DataTable, Scope::Input),
        var("key", Scalar::Record, Scope::Input),
        var("key_alt", Scalar::Record, Scope::Input),
        var("record", Scalar::Record, Scope::Local),
        var("parts", Scalar::List, Scope::Local),
    ];
    let lookup = Node::Action {
        id: id("lookup"),
        action: Action::catalog(
            "data.lookup",
            1,
            Bindings {
                inputs: [
                    ("table".into(), Input::Variable(id("table"))),
                    ("key".into(), Input::Variable(id("key"))),
                ]
                .into(),
                outputs: [("record".into(), id("record"))].into(),
            },
        )
        .unwrap(),
    };
    let split = Node::Action {
        id: id("split"),
        action: Action::catalog(
            "text.split",
            1,
            Bindings {
                inputs: [
                    ("text".into(), Input::Text("fixture-only:comma".into())),
                    ("delimiter".into(), Input::Text(":".into())),
                ]
                .into(),
                outputs: [("parts".into(), id("parts"))].into(),
            },
        )
        .unwrap(),
    };
    let doc =
        WorkflowDocument::with_variables(id("structured"), 11, vec![lookup, split], vars).unwrap();
    let draft = Draft::new(WorkflowDraft::new(
        "Structured Lens",
        EditorSession::new(doc),
    ));
    let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
    cx.simulate_resize(size(px(640.), px(430.)));
    let initial_wire = studio.update_in(cx, |s, w, app| {
        s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
        app.write_to_clipboard(ClipboardItem::new_string("keep".into()));
        s.document.editable().unwrap().workflow_bytes()
    });

    for (node, field_index, key, role, hint, locale) in [
        (
            "lookup",
            0,
            "table",
            FieldRole::Input,
            "DataTable",
            Locale::En,
        ),
        ("lookup", 1, "key", FieldRole::Input, "Record", Locale::Vi),
        (
            "lookup",
            2,
            "record",
            FieldRole::Output,
            "Record",
            Locale::En,
        ),
        ("split", 2, "parts", FieldRole::Output, "List", Locale::Vi),
    ] {
        studio.update_in(cx, |s, window, app| {
            s.locale = locale;
            let draft = s.document.editable_mut().unwrap();
            draft.selected = Some(id(node));
            let lens = inspect(draft, field_index).expect("existing directed declaration");
            assert_eq!(lens.variable.id, id(key));
            assert_eq!(lens.uses.len(), 1);
            let use_site = &lens.uses[0];
            let field = use_site.entry.fields().nth(use_site.field_index).unwrap();
            assert_eq!(field.role, role);
            assert_eq!(structured_hint(field), Some(hint));
            s.show_binding_lens(lens, window, app);
        });
        #[cfg(debug_assertions)]
        {
            assert!(cx.debug_bounds("binding-use-structured-0").is_some());
            assert!(cx.debug_bounds("binding-lens-value-withheld").is_some());
        }
        cx.simulate_keystrokes("ctrl-c escape");
        cx.update(|_, app| assert_eq!(app.read_from_clipboard().unwrap().text().unwrap(), "keep"));
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), initial_wire);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }

    // Same-label replacement through Editor while the old modal is retained:
    // an exact different ID and next revision must hide the typed badge.
    studio.update_in(cx, |s, window, app| {
        let draft = s.document.editable_mut().unwrap();
        draft.selected = Some(id("lookup"));
        let lens = inspect(draft, 1).unwrap();
        s.show_binding_lens(lens, window, app);
        let draft = s.document.editable_mut().unwrap();
        let target = draft.binding_target().unwrap();
        assert!(
            draft
                .set_binding(
                    &target,
                    Binding::Field {
                        action: "data.lookup".into(),
                        version: 1,
                        change: Change::Input {
                            key: "key".into(),
                            value: Some(Input::Variable(id("key_alt")))
                        },
                    }
                )
                .unwrap()
        );
        assert_eq!(inspect(draft, 1).unwrap().variable.id, id("key_alt"));
        app.notify();
    });
    #[cfg(debug_assertions)]
    {
        assert!(
            cx.debug_bounds("binding-lens-provenance-unavailable")
                .is_some()
        );
        assert!(cx.debug_bounds("binding-use-structured-0").is_none());
        assert!(cx.debug_bounds("binding-use-0").is_none());
    }
    let after_edit = studio.read_with(cx, |s, _| s.document.editable().unwrap().workflow_bytes());
    studio.update_in(cx, |s, w, app| s.close_binding_lens(Some(0), w, app));
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.selected.as_ref(), Some(&id("lookup")));
        assert_eq!(draft.workflow_bytes(), after_edit);
        assert_eq!(draft.editor().undo_depth(), 1);
    });
}
