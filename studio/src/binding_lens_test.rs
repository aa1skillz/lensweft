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
    cx.simulate_keystrokes("end enter");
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
    cx.simulate_keystrokes("end enter");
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
