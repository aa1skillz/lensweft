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

#[cfg(debug_assertions)]
#[gpui::test]
fn extract_json_declaration_in_data_lens_is_passive_and_uses_exact_id(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};

    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    let fixture = br#"{
      "schema_version":1,"workflow_id":"extract_lens","name":"Authoring",
      "revision":3,"resources":[],"subflows":[],"layout":{"positions":{}},
      "variables":[
        {"id":"extracted_json","name":"Same caption","type":"JSON","scope":"local"},
        {"id":"parsed_json","name":"Same caption","type":"JSON","scope":"local"},
        {"id":"other_json","name":"Same caption","type":"JSON","scope":"local"}
      ],
      "body":[
        {"id":"p","kind":"action","action":"data.parse_json","version":1,
         "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"RAW-PARSE-SENTINEL"}}},
         "outputs":{"value":"parsed_json"}},
        {"id":"e","kind":"action","action":"data.extract_json","version":1,
         "inputs":{
           "value":{"kind":"literal","value":{"type":"JSON","value":{"payload":"RAW-EXTRACT-SENTINEL"}}},
           "path":{"kind":"literal","value":{"type":"Text","value":"opaque PATH-SENTINEL"}}
         },
         "outputs":{"value":"extracted_json"}}
      ]
    }"#;
    for (locale, copy) in [
        (
            Locale::En,
            "Extract JSON value declares this variable as its output. No value was inspected.",
        ),
        (
            Locale::Vi,
            "Biến này được khai báo là đầu ra của bước Trích xuất giá trị JSON. Không đọc giá trị của biến.",
        ),
    ] {
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_resize(size(px(640.), px(430.)));
        cx.simulate_accessibility_activation();
        let OpenedWorkflow::Editable(workflow) = decode(fixture).unwrap() else {
            panic!("exact in-memory Extract and Parse workflow");
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            s.replace_document(
                Document::Editable(Box::new(Draft::new(workflow))),
                "in-memory Extract provenance",
                w,
                c,
            );
            w.focus(&s.search_trigger, c);
            w.activate_window();
        });
        let snapshot = |s: &Studio, _: &App| {
            let draft = s.document.editable().expect("same in-memory JSON draft");
            assert!(draft.path().is_none());
            assert_eq!(draft.editor().undo_depth(), 0);
            assert!(!draft.is_dirty());
            (
                draft.workflow_bytes(),
                draft.selected.clone(),
                draft.editor().history_state(),
            )
        };
        let before = studio.read_with(cx, snapshot);

        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.variables");
        cx.simulate_keystrokes("enter tab tab tab tab tab");
        assert_variable_list_focus(&studio, cx);
        let inspect = |cx: &mut VisualTestContext, keys: &str, id: &str| {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
            cx.update(|w, c| {
                let s = studio.read(c);
                let view = s.binding_lens.as_ref().expect("declared JSON Lens");
                assert_eq!(view.lens.variable.id.as_str(), id);
                assert_eq!(view.lens.total, 0);
                assert!(view.lens.uses.is_empty() && view.rows.is_empty());
                assert!(view.close.is_focused(w), "provenance has no actionable row");
                assert_eq!(snapshot(s, c), before);
            });
        };
        inspect(cx, "home enter", "extracted_json");
        assert!(
            cx.debug_bounds("binding-lens-extract-json-target")
                .is_some(),
            "existing Lens must not say an authored Extract JSON destination is unwritten"
        );
        assert!(cx.debug_bounds("binding-lens-json-target").is_none());
        assert!(cx.debug_bounds("binding-lens-empty").is_none());
        assert!(cx.debug_bounds("binding-lens-value-withheld").is_some());
        cx.update(|w, _| {
            let raw = w.debug_a11y_tree_json().expect("active accessibility tree");
            let tree: serde_json::Value = serde_json::from_str(&raw).unwrap();
            assert!(
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|node| { node["aria"]["label"] == copy })
            );
            for private in [
                "RAW-PARSE-SENTINEL",
                "RAW-EXTRACT-SENTINEL",
                "PATH-SENTINEL",
            ] {
                assert!(
                    !raw.contains(private),
                    "a passive caption exposed authored content"
                );
            }
        });

        inspect(cx, "escape down enter", "parsed_json");
        assert!(cx.debug_bounds("binding-lens-json-target").is_some());
        assert!(
            cx.debug_bounds("binding-lens-extract-json-target")
                .is_none()
        );
        assert!(cx.debug_bounds("binding-lens-empty").is_none());
        inspect(cx, "escape end enter", "other_json");
        assert!(cx.debug_bounds("binding-lens-json-target").is_none());
        assert!(
            cx.debug_bounds("binding-lens-extract-json-target")
                .is_none()
        );
        assert!(cx.debug_bounds("binding-lens-empty").is_some());
        cx.simulate_keystrokes("escape");
        assert_variable_list_focus(&studio, cx);
        assert_eq!(studio.read_with(cx, snapshot), before);
    }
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

#[gpui::test]
fn contextual_field_lens_preserves_real_workbench_without_granting_background_input(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, wide) in [(Locale::En, 1440.), (Locale::Vi, 1024.)] {
        let lensweft_editor::workflow::OpenedWorkflow::Editable(doc) =
            lensweft_editor::workflow::decode(include_bytes!("../samples/typed-provenance.lwflow"))
                .unwrap()
        else {
            panic!("approved typed-provenance fixture is editable");
        };
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        test.simulate_resize(size(px(wide), px(820.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            s.replace_document(
                Document::Editable(Box::new(Draft::new(doc))),
                "fixture",
                w,
                app,
            );
            w.activate_window();
        });
        settle(test);
        let card = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(card, gpui::Modifiers::default());
        settle(test);
        let source = test
            .debug_bounds("binding-lens-0")
            .expect("actual Properties field");
        let (before, pin) = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert!(s.binding_scroll.scroll.bounds().contains(&source.center()));
            (draft.workflow_bytes(), DraftPin::current(s).unwrap())
        });
        test.simulate_click(source.center(), gpui::Modifiers::default());
        settle(test);
        let overlay = test.debug_bounds("binding-lens-contextual").expect(
            "CONTEXTUAL_LENS_MISSING: field inspection must preserve the mounted workbench",
        );
        let dialog = test.debug_bounds("binding-lens-dialog").unwrap();
        let canvas = test.debug_bounds("designer-canvas-header").unwrap();
        assert!(overlay.contains(&dialog.center()) && canvas.left() < dialog.left());
        assert!(
            test.debug_bounds("binding-lens-contextual-origin")
                .is_some()
        );
        let outside = gpui::point(canvas.left() + px(20.), canvas.top() + px(10.));
        assert!(overlay.contains(&outside) && !dialog.contains(&outside));
        test.simulate_click(outside, gpui::Modifiers::default());
        // Negative control: a stale accessibility/programmatic focus request
        // must not grant the real background root its editing shortcuts.
        studio.update_in(test, |s, w, app| w.focus(&s.focus, app));
        test.simulate_keystrokes("ctrl-d delete");
        settle(test);
        studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(pin.matches(s) && s.binding_lens.is_some());
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
        test.simulate_resize(size(px(640.), px(430.)));
        settle(test);
        assert!(test.debug_bounds("binding-lens-contextual").is_none());
        assert!(test.debug_bounds("designer-canvas-header").is_none());
        assert!(test.debug_bounds("binding-lens-dialog").is_some());
        test.simulate_resize(size(px(wide), px(820.)));
        settle(test);
        test.simulate_keystrokes("escape");
        settle(test);
        test.update(|w, app| {
            let s = studio.read(app);
            assert!(s.binding_lens.is_none() && s.lens_focus[0].is_focused(w));
            assert_eq!(s.document.editable().unwrap().workflow_bytes(), before);
        });
    }
}

#[test]
fn contextual_background_marks_the_whole_workbench_accesskit_subtree_hidden() {
    let backdrop = ContextualBackground(div().id("authored-workbench").role(Role::Application));
    let mut node = AccessibleNode::new(backdrop.a11y_role().unwrap());
    backdrop.write_a11y_info(&mut node);
    assert_eq!(node.role(), Role::Application);
    assert!(node.is_hidden());
}

#[gpui::test]
fn contextual_lens_expands_and_docks_with_exact_usage_then_returns_to_properties(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width) in [(Locale::En, 1440.), (Locale::Vi, 1024.)] {
        let lensweft_editor::workflow::OpenedWorkflow::Editable(doc) =
            lensweft_editor::workflow::decode(include_bytes!("../samples/typed-provenance.lwflow"))
                .unwrap()
        else {
            panic!("approved fixture is editable");
        };
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        test.simulate_resize(size(px(width), px(820.)));
        studio.update_in(test, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            s.replace_document(
                Document::Editable(Box::new(Draft::new(doc))),
                "fixture",
                w,
                app,
            );
            w.activate_window();
        });
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        settle(test);
        let card = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(card, gpui::Modifiers::default());
        settle(test);
        let opener = test
            .debug_bounds("binding-lens-0")
            .expect("real authored Properties field");
        let (before, pin, caller) = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert!(s.binding_scroll.scroll.bounds().contains(&opener.center()));
            (
                draft.workflow_bytes(),
                DraftPin::current(s).unwrap(),
                s.lens_focus[0].clone(),
            )
        });
        test.simulate_click(opener.center(), gpui::Modifiers::default());
        settle(test);
        test.simulate_keystrokes("end");
        settle(test);
        let (index, row, node) = test.update(|w, app| {
            let p = studio.read(app).binding_lens.as_ref().unwrap();
            let row = p.rows[p.selected].clone();
            assert!(row.is_focused(w) && row.is_rendered(w));
            (p.selected, row, p.lens.uses[p.selected].node.clone())
        });
        assert_eq!(node.as_str(), "sanitize");
        let contextual = test.debug_bounds("binding-lens-dialog").unwrap();
        test.debug_bounds("binding-lens-presentation-toggle")
            .expect("FULL_AUTHORED_LENS_MISSING: contextual view needs a real expand action");
        test.simulate_keystrokes("shift-tab enter");
        settle(test);
        let full = test.debug_bounds("binding-lens-dialog").unwrap();
        assert!(full.size.width > contextual.size.width);
        assert!(test.debug_bounds("binding-lens-contextual").is_none());
        assert!(test.debug_bounds("designer-canvas-header").is_none());
        let same_usage = |test: &mut VisualTestContext| {
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(pin.matches(s));
                assert_eq!(p.selected, index);
                assert_eq!(p.lens.uses[index].node, node);
                assert_eq!(p.rows[index], row);
                assert!(row.is_focused(w) && row.is_rendered(w));
            });
        };
        same_usage(test);
        let dock = test
            .debug_bounds("binding-lens-presentation-toggle")
            .unwrap();
        test.simulate_click(dock.center(), gpui::Modifiers::default());
        settle(test);
        assert!(test.debug_bounds("designer-canvas-header").is_some());
        same_usage(test);
        test.simulate_resize(size(px(640.), px(430.)));
        settle(test);
        assert!(
            test.debug_bounds("binding-lens-presentation-toggle")
                .is_none()
        );
        assert!(test.debug_bounds("binding-lens-dialog").is_some());
        assert!(test.debug_bounds("binding-lens-contextual").is_none());
        same_usage(test);
        test.simulate_resize(size(px(width), px(820.)));
        settle(test);
        test.simulate_keystrokes("shift-tab enter");
        settle(test);
        assert!(test.debug_bounds("binding-lens-contextual").is_none());
        let back = test.debug_bounds("binding-lens-close").unwrap();
        test.simulate_click(back.center(), gpui::Modifiers::default());
        settle(test);
        test.update(|w, app| {
            let s = studio.read(app);
            let draft = s.document.editable().unwrap();
            assert!(s.binding_lens.is_none() && pin.matches(s));
            assert!(caller.is_focused(w) && caller.is_rendered(w));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}
#[gpui::test]
fn contextual_lens_keeps_late_authored_use_visible_through_expand_and_dock(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width) in [(Locale::En, 1440.), (Locale::Vi, 1024.)] {
        let mut fixture: serde_json::Value =
            serde_json::from_slice(include_bytes!("../samples/typed-provenance.lwflow")).unwrap();
        let body = fixture["body"].as_array_mut().unwrap();
        let template = body[0].clone();
        for i in 0..18 {
            let mut row = template.clone();
            row["id"] = serde_json::json!(format!("additional-use-{i:02}"));
            body.push(row);
        }
        let lensweft_editor::workflow::OpenedWorkflow::Editable(doc) =
            lensweft_editor::workflow::decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("synthetic authored-use fixture is editable");
        };
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        test.simulate_resize(size(px(width), px(820.)));
        studio.update_in(test, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            s.replace_document(
                Document::Editable(Box::new(Draft::new(doc))),
                "fixture",
                w,
                app,
            );
            w.activate_window();
        });
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        settle(test);
        let card = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(card, gpui::Modifiers::default());
        settle(test);
        let opener = test
            .debug_bounds("binding-lens-0")
            .expect("real authored Properties field");
        let (before, pin, caller) = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert!(s.binding_scroll.scroll.bounds().contains(&opener.center()));
            (
                draft.workflow_bytes(),
                DraftPin::current(s).unwrap(),
                s.lens_focus[0].clone(),
            )
        });
        test.simulate_click(opener.center(), gpui::Modifiers::default());
        settle(test);
        test.simulate_keystrokes("end");
        settle(test);
        let (index, row, node) = test.update(|w, app| {
            let p = studio.read(app).binding_lens.as_ref().unwrap();
            let row = p.rows[p.selected].clone();
            assert!(row.is_focused(w) && row.is_rendered(w));
            (p.selected, row, p.lens.uses[p.selected].node.clone())
        });
        assert_eq!(index, 20);
        assert_eq!(node.as_str(), "additional-use-17");
        let initial = test.debug_bounds("binding-use-20").unwrap();
        assert!(
            studio.read_with(test, |s, _| s
                .binding_lens
                .as_ref()
                .unwrap()
                .scroll
                .bounds()
                .contains(&initial.center())),
            "END_DID_NOT_REVEAL_LATE_USE"
        );
        let contextual = test.debug_bounds("binding-lens-dialog").unwrap();
        let expand = test
            .debug_bounds("binding-lens-presentation-toggle")
            .expect("FULL_AUTHORED_LENS_MISSING: contextual view needs a real expand action");
        test.simulate_click(expand.center(), gpui::Modifiers::default());
        settle(test);
        let full = test.debug_bounds("binding-lens-dialog").unwrap();
        assert!(full.size.width > contextual.size.width);
        assert!(test.debug_bounds("binding-lens-contextual").is_none());
        assert!(test.debug_bounds("designer-canvas-header").is_none());
        let same_usage = |test: &mut VisualTestContext, require_visible: bool| {
            let late = test
                .debug_bounds("binding-use-20")
                .expect("exact late mounted row");
            test.update(|w, app| {
                let s = studio.read(app);
                let p = s.binding_lens.as_ref().unwrap();
                assert!(pin.matches(s));
                assert_eq!(p.selected, index);
                assert_eq!(p.lens.uses[index].node, node);
                assert_eq!(p.rows[index], row);
                assert!(row.is_focused(w) && row.is_rendered(w));
                assert!(
                    !require_visible || p.scroll.bounds().contains(&late.center()),
                    "LENS_LATE_ROW_CLIPPED_AFTER_REPRESENTATION"
                );
            });
        };
        same_usage(test, true);
        let dock = test
            .debug_bounds("binding-lens-presentation-toggle")
            .unwrap();
        test.simulate_click(dock.center(), gpui::Modifiers::default());
        settle(test);
        assert!(test.debug_bounds("designer-canvas-header").is_some());
        same_usage(test, true);
        test.simulate_resize(size(px(640.), px(430.)));
        settle(test);
        assert!(
            test.debug_bounds("binding-lens-presentation-toggle")
                .is_none()
        );
        assert!(test.debug_bounds("binding-lens-dialog").is_some());
        assert!(test.debug_bounds("binding-lens-contextual").is_none());
        same_usage(test, false);
        test.simulate_resize(size(px(width), px(820.)));
        settle(test);
        let expand = test
            .debug_bounds("binding-lens-presentation-toggle")
            .unwrap();
        test.simulate_click(expand.center(), gpui::Modifiers::default());
        settle(test);
        assert!(test.debug_bounds("binding-lens-contextual").is_none());
        let back = test.debug_bounds("binding-lens-close").unwrap();
        test.simulate_click(back.center(), gpui::Modifiers::default());
        settle(test);
        test.update(|w, app| {
            let s = studio.read(app);
            let draft = s.document.editable().unwrap();
            assert!(s.binding_lens.is_none() && pin.matches(s));
            assert!(caller.is_focused(w) && caller.is_rendered(w));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn authored_field_lens_inspects_exact_declaration_and_returns_to_occurrence_then_origin(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width) in [(Locale::En, 1440.), (Locale::Vi, 1024.)] {
        let lensweft_editor::workflow::OpenedWorkflow::Editable(doc) =
            lensweft_editor::workflow::decode(include_bytes!("../samples/typed-provenance.lwflow"))
                .unwrap()
        else {
            panic!("approved fixture is editable");
        };
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        test.simulate_resize(size(px(width), px(820.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            s.replace_document(
                Document::Editable(Box::new(Draft::new(doc))),
                "fixture",
                w,
                app,
            );
            w.activate_window();
        });
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        settle(test);
        let card = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(card, gpui::Modifiers::default());
        settle(test);
        let opener = test
            .debug_bounds("binding-lens-0")
            .expect("real authored Properties field");
        let (before, pin, caller) = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert!(s.binding_scroll.scroll.bounds().contains(&opener.center()));
            (
                draft.workflow_bytes(),
                DraftPin::current(s).unwrap(),
                s.lens_focus[0].clone(),
            )
        });
        test.simulate_click(opener.center(), gpui::Modifiers::default());
        settle(test);
        test.simulate_keystrokes("end");
        settle(test);
        let (index, row, node) = test.update(|w, app| {
            let p = studio.read(app).binding_lens.as_ref().unwrap();
            let row = p.rows[p.selected].clone();
            assert!(row.is_focused(w) && row.is_rendered(w));
            (p.selected, row, p.lens.uses[p.selected].node.clone())
        });
        assert_eq!(node.as_str(), "sanitize");
        let details = test
            .debug_bounds("binding-lens-declaration-details")
            .expect("LENS_DECLARATION_DETAILS_MISSING");
        let dialog = test.debug_bounds("binding-lens-dialog").unwrap();
        assert!(dialog.contains(&details.center()));
        if locale == Locale::En {
            // XVIII ring: reverse through Expand, Declaration, then Find.
            test.simulate_keystrokes("shift-tab shift-tab shift-tab");
            test.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                assert!(panel.find_button.is_rendered(w) && panel.find_button.is_focused(w));
            });
            test.simulate_keystrokes("tab");
            test.update(|w, app| {
                let panel = studio.read(app).binding_lens.as_ref().unwrap();
                assert!(
                    panel.declaration_button.is_rendered(w)
                        && panel.declaration_button.is_focused(w)
                );
            });
            test.simulate_keystrokes("enter");
        } else {
            test.simulate_click(details.center(), gpui::Modifiers::default());
        }
        settle(test);
        assert!(test.debug_bounds("binding-lens-contextual").is_some());
        assert!(
            test.debug_bounds("binding-lens-declaration-dialog")
                .is_some()
        );
        assert!(test.debug_bounds("binding-use-0").is_none());
        test.update(|w, app| {
            let s = studio.read(app);
            let lens = s.binding_lens.as_ref().unwrap();
            let id = lens.lens.variable.id.as_str();
            let tree: serde_json::Value =
                serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["label"].as_str().is_some_and(|label| {
                    label.contains(id) && label.contains(&format!("{:?}", lens.lens.variable.ty))
                })
            }));
        });
        test.simulate_resize(size(px(640.), px(430.)));
        settle(test);
        assert!(
            test.debug_bounds("binding-lens-declaration-dialog")
                .is_some()
        );
        assert!(test.debug_bounds("binding-lens-contextual").is_none());
        test.simulate_keystrokes("escape");
        settle(test);
        test.update(|w, app| {
            let s = studio.read(app);
            let lens = s.binding_lens.as_ref().unwrap();
            assert_eq!(lens.selected, index);
            assert_eq!(lens.lens.uses[index].node, node);
            assert_eq!(lens.rows[index], row);
            assert!(row.is_rendered(w) && row.is_focused(w));
        });
        test.simulate_resize(size(px(width), px(820.)));
        settle(test);
        test.simulate_keystrokes("escape");
        settle(test);
        test.update(|w, app| {
            let s = studio.read(app);
            let draft = s.document.editable().unwrap();
            assert!(s.binding_lens.is_none() && pin.matches(s));
            assert!(caller.is_focused(w) && caller.is_rendered(w));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn authored_declaration_details_can_return_directly_to_exact_properties_field(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        super::super::bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width) in [(Locale::En, 1440.), (Locale::Vi, 1024.)] {
        let lensweft_editor::workflow::OpenedWorkflow::Editable(doc) =
            lensweft_editor::workflow::decode(include_bytes!("../samples/typed-provenance.lwflow"))
                .unwrap()
        else {
            panic!("approved fixture is editable");
        };
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        test.simulate_resize(size(px(width), px(820.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            s.replace_document(
                Document::Editable(Box::new(Draft::new(doc))),
                "fixture",
                w,
                app,
            );
            w.activate_window();
        });
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        settle(test);
        let card = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(card, gpui::Modifiers::default());
        settle(test);
        let opener = test
            .debug_bounds("binding-lens-0")
            .expect("real authored Properties field");
        let (before, pin, caller) = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert!(s.binding_scroll.scroll.bounds().contains(&opener.center()));
            (
                draft.workflow_bytes(),
                DraftPin::current(s).unwrap(),
                s.lens_focus[0].clone(),
            )
        });
        test.simulate_click(opener.center(), gpui::Modifiers::default());
        settle(test);
        test.simulate_keystrokes("end");
        settle(test);
        let details = test
            .debug_bounds("binding-lens-declaration-details")
            .unwrap();
        test.simulate_click(details.center(), gpui::Modifiers::default());
        settle(test);
        assert!(
            test.debug_bounds("binding-lens-declaration-dialog")
                .is_some()
        );
        test.simulate_resize(size(px(640.), px(430.)));
        settle(test);
        let back = test
            .debug_bounds("binding-lens-declaration-back-field")
            .expect("DECLARATION_DIRECT_FIELD_RETURN_MISSING");
        let dialog = test
            .debug_bounds("binding-lens-declaration-dialog")
            .unwrap();
        assert!(dialog.contains(&back.center()));
        if locale == Locale::En {
            test.simulate_keystrokes("tab enter");
        } else {
            test.simulate_click(back.center(), gpui::Modifiers::default());
        }
        settle(test);
        test.update(|w, app| {
            let s = studio.read(app);
            let draft = s.document.editable().unwrap();
            assert!(s.binding_lens.is_none() && pin.matches(s));
            assert!(caller.is_focused(w) && caller.is_rendered(w));
            assert_eq!(draft.selected.as_ref().unwrap().as_str(), "replace");
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        });
    }
}

#[gpui::test]
fn r4_authored_lens_summary_keeps_identity_value_boundary_and_rows_readable_wide_and_compact(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let lensweft_editor::workflow::OpenedWorkflow::Editable(doc) =
            lensweft_editor::workflow::decode(include_bytes!("../samples/typed-provenance.lwflow"))
                .unwrap()
        else {
            panic!("approved fixture")
        };
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(Draft::new(doc))), "", w, c);
            w.activate_window();
            c.notify();
        });
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
        };
        settle(test);
        let card = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(card, Modifiers::default());
        settle(test);
        let before = studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            (draft.workflow_bytes(), draft.editor().undo_depth())
        });
        let opener = test
            .debug_bounds("binding-lens-0")
            .expect("actual authored Properties Lens");
        test.simulate_click(opener.center(), Modifiers::default());
        settle(test);
        for viewport in [size(px(1440.), px(900.)), size(px(640.), px(430.))] {
            test.simulate_resize(viewport);
            settle(test);
            let dialog = test.debug_bounds("binding-lens-dialog").unwrap();
            let summary = test.debug_bounds("binding-lens-authored-summary").unwrap();
            let name = test.debug_bounds("binding-lens-declaration-name").unwrap();
            let scope = test
                .debug_bounds("binding-lens-declaration-scope-type")
                .unwrap();
            let provenance = test.debug_bounds("binding-lens-provenance").unwrap();
            let withheld = test.debug_bounds("binding-lens-value-withheld").unwrap();
            let count = test.debug_bounds("binding-lens-usage-count").unwrap();
            let row = test.debug_bounds("binding-use-0").unwrap();
            let close = test.debug_bounds("binding-lens-close").unwrap();
            for bounds in [name, scope, provenance, withheld] {
                assert!(summary.contains(&bounds.center()));
            }
            assert!(name.bottom() <= scope.top());
            assert!(summary.bottom() <= count.top() && count.bottom() <= row.top());
            assert!(dialog.contains(&summary.center()) && dialog.contains(&close.center()));
            test.update(|w, c| {
                let s = studio.read(c);
                let lens = s.binding_lens.as_ref().unwrap();
                assert_eq!(lens.lens.variable.id.as_str(), "src");
                let tree: serde_json::Value =
                    serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                let nodes = tree["nodes"].as_object().unwrap();
                for expected in [
                    lens.declaration.as_str(),
                    locale.label(Msg::Dv21ProvenanceDeclaration),
                    locale.label(Msg::Dv21ValueWithheld),
                ] {
                    assert!(
                        nodes.values().any(|node| node["aria"]["label"] == expected),
                        "exact authored identity/provenance semantic label"
                    );
                }
                assert_eq!(s.document.editable().unwrap().workflow_bytes(), before.0);
            });
        }
        let details = test
            .debug_bounds("binding-lens-declaration-details")
            .unwrap();
        test.simulate_click(details.center(), Modifiers::default());
        settle(test);
        let identity = test
            .debug_bounds("binding-lens-declaration-stable-id")
            .unwrap();
        let summary = test.debug_bounds("binding-lens-authored-summary").unwrap();
        assert!(summary.bottom() <= identity.top());
        test.simulate_keystrokes("escape");
        settle(test);
        assert!(test.debug_bounds("binding-use-0").is_some());
        test.simulate_keystrokes("escape");
        settle(test);
        studio.read_with(test, |s, _| {
            assert!(s.binding_lens.is_none());
            let draft = s.document.editable().unwrap();
            assert_eq!(
                (draft.workflow_bytes(), draft.editor().undo_depth()),
                before
            );
        });
    }
}

#[gpui::test]
fn r4_contextual_lens_footer_controls_keep_focus_and_compact_authored_rows_keep_navigation(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (locale, viewport) in [
        (Locale::En, size(px(1440.), px(900.))),
        (Locale::Vi, size(px(640.), px(430.))),
    ] {
        let lensweft_editor::workflow::OpenedWorkflow::Editable(doc) =
            lensweft_editor::workflow::decode(include_bytes!("../samples/typed-provenance.lwflow"))
                .unwrap()
        else {
            panic!("approved fixture")
        };
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(Draft::new(doc))), "", w, c);
            w.activate_window();
            c.notify();
        });
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
        };
        settle(test);
        let card = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(card, Modifiers::default());
        settle(test);
        let opener = test.debug_bounds("binding-lens-0").unwrap();
        test.simulate_click(opener.center(), Modifiers::default());
        settle(test);
        test.simulate_resize(viewport);
        settle(test);
        let first = test.debug_bounds("binding-use-0").unwrap();
        assert_eq!(
            first.size.height,
            px(if locale == Locale::En { 48. } else { 42. })
        );
        let (before, row, close, details, presentation) = studio.read_with(test, |s, _| {
            let p = s.binding_lens.as_ref().unwrap();
            (
                (
                    s.document.editable().unwrap().workflow_bytes(),
                    s.document.editable().unwrap().editor().undo_depth(),
                ),
                p.rows[p.selected].clone(),
                p.close.clone(),
                p.declaration_button.clone(),
                p.presentation_button.clone(),
            )
        });
        let navigate_to = |test: &mut VisualTestContext, focus: &FocusHandle| {
            for _ in 0..16 {
                if test.update(|w, _| focus.is_focused(w)) {
                    return;
                }
                test.simulate_keystrokes("tab");
                settle(test);
            }
            panic!("native control must be keyboard reachable");
        };
        for focus in [
            Some(close),
            Some(details.clone()),
            (locale == Locale::En).then_some(presentation),
        ]
        .into_iter()
        .flatten()
        {
            navigate_to(test, &focus);
            for key in ["end", "home", "down", "up"] {
                test.simulate_keystrokes(key);
                settle(test);
                test.update(|w, c| {
                    let p = studio.read(c).binding_lens.as_ref().unwrap();
                    assert!(
                        focus.is_focused(w) && focus.is_rendered(w),
                        "footer cannot delegate navigation to a hidden row"
                    );
                    assert_eq!(p.rows[p.selected], row);
                });
            }
        }
        navigate_to(test, &details);
        test.simulate_keystrokes("end enter");
        settle(test);
        assert!(
            test.debug_bounds("binding-lens-declaration-dialog")
                .is_some(),
            "End does not turn subsequent Enter into Go to field"
        );
        test.simulate_keystrokes("escape");
        settle(test);
        navigate_to(test, &row);
        test.simulate_keystrokes("end");
        settle(test);
        studio.read_with(test, |s, _| {
            let p = s.binding_lens.as_ref().unwrap();
            assert_eq!(p.lens.uses[p.selected].node.as_str(), "sanitize");
        });
        test.simulate_keystrokes("escape");
        settle(test);
        studio.read_with(test, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.binding_lens.is_none());
            assert_eq!(
                (draft.workflow_bytes(), draft.editor().undo_depth()),
                before
            );
        });
    }
}

#[gpui::test]
fn r4_contextual_lens_is_measured_nonoverlapping_sibling_with_current_readonly_workbench(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        super::super::bind_keys(c);
        crate::input::bind_keys(c);
    });
    for locale in [Locale::En, Locale::Vi] {
        let lensweft_editor::workflow::OpenedWorkflow::Editable(doc) =
            lensweft_editor::workflow::decode(include_bytes!("../samples/typed-provenance.lwflow"))
                .unwrap()
        else {
            panic!("approved authored fixture")
        };
        let (studio, test) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        test.simulate_resize(size(px(1440.), px(900.)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, c| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            s.replace_document(Document::Editable(Box::new(Draft::new(doc))), "", w, c);
            w.activate_window();
            c.notify();
        });
        let settle = |test: &mut VisualTestContext| {
            for _ in 0..3 {
                test.run_until_parked();
                test.update(|w, c| {
                    w.simulate_next_frame(c);
                    w.refresh();
                    w.draw(c).clear(c);
                });
            }
        };
        settle(test);
        let node = studio.read_with(test, |s, _| {
            s.canvas_controls.borrow()["node-replace"]
                .bounds
                .get()
                .center()
        });
        test.simulate_click(node, Modifiers::default());
        settle(test);
        let opener = test.debug_bounds("binding-lens-0").unwrap();
        let (before, origin) = studio.read_with(test, |s, _| {
            let d = s.document.editable().unwrap();
            (
                (d.workflow_bytes(), d.editor().undo_depth()),
                s.lens_focus[0].clone(),
            )
        });
        test.simulate_click(opener.center(), Modifiers::default());
        settle(test);
        test.simulate_keystrokes("end");
        settle(test);
        let (pin, index, row, target) = studio.read_with(test, |s, _| {
            let p = s.binding_lens.as_ref().unwrap();
            (
                DraftPin::current(s).unwrap(),
                p.selected,
                p.rows[p.selected].clone(),
                p.lens.uses[p.selected].node.clone(),
            )
        });
        for viewport in [size(px(1440.), px(900.)), size(px(1024.), px(768.))] {
            test.simulate_resize(viewport);
            settle(test);
            let workbench = test
                .debug_bounds("binding-lens-authored-workbench")
                .unwrap();
            let dock = test.debug_bounds("binding-lens-side-dock").unwrap();
            let canvas = test.debug_bounds("designer-canvas-header").unwrap();
            let dialog = test.debug_bounds("binding-lens-dialog").unwrap();
            let list = test.debug_bounds("binding-lens-uses-list").unwrap();
            let close = test.debug_bounds("binding-lens-close").unwrap();
            assert!(workbench.right() <= dock.left() && canvas.right() <= dock.left());
            assert!(dock.contains(&dialog.center()) && dock.contains(&close.center()));
            assert!(list.size.height > px(320.) && list.bottom() <= close.bottom());
            assert!(workbench.size.width + dock.size.width <= viewport.width);
            test.simulate_click(
                point(canvas.left() + px(12.), canvas.top() + px(6.)),
                Modifiers::default(),
            );
            settle(test);
            test.update(|w, c| {
                let s = studio.read(c);
                let p = s.binding_lens.as_ref().unwrap();
                let d = s.document.editable().unwrap();
                assert!(pin.matches(s));
                assert_eq!(p.selected, index);
                assert_eq!(p.lens.uses[index].node, target);
                assert_eq!(p.rows[index], row);
                assert!(row.is_rendered(w) && row.is_focused(w));
                assert_eq!(d.selected.as_ref().unwrap().as_str(), "replace");
                assert_eq!((d.workflow_bytes(), d.editor().undo_depth()), before);
            });
        }
        test.simulate_resize(size(px(640.), px(430.)));
        settle(test);
        assert!(test.debug_bounds("binding-lens-side-dock").is_none());
        assert!(test.debug_bounds("binding-lens-dialog").is_some());
        test.simulate_resize(size(px(1440.), px(900.)));
        settle(test);
        assert!(test.debug_bounds("binding-lens-side-dock").is_some());
        test.simulate_keystrokes("escape");
        settle(test);
        test.update(|w, c| {
            let s = studio.read(c);
            let d = s.document.editable().unwrap();
            assert!(s.binding_lens.is_none() && origin.is_focused(w) && origin.is_rendered(w));
            assert!(pin.matches(s));
            assert_eq!((d.workflow_bytes(), d.editor().undo_depth()), before);
        });
    }
}
