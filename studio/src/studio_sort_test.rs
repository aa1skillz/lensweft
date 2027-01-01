use super::*;
use crate::studio::table_form::presses;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};

const INPUT: &[u8] = br#"{
  "schema_version":1,"workflow_id":"sort_fixture","name":"Sort fixture",
  "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
  "body":[],"variables":[
    {"id":"source","name":"Input rows","type":"DataTable","scope":"input"},
    {"id":"destination","name":"Sorted rows","type":"DataTable","scope":"local"}
  ]
}"#;

const TWO_TABLES: &[u8] = br#"{
  "schema_version":1,"workflow_id":"sibling_sort","name":"Sibling Sort fixture",
  "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
  "body":[],"variables":[
    {"id":"source","name":"Same table","type":"DataTable","scope":"input"},
    {"id":"sibling","name":"Same table","type":"DataTable","scope":"input"},
    {"id":"destination","name":"Sorted rows","type":"DataTable","scope":"local"}
  ]
}"#;

fn fresh_document() -> Document {
    document_from(INPUT)
}

fn document_from(wire: &[u8]) -> Document {
    let OpenedWorkflow::Editable(decoded) = decode(wire).unwrap() else {
        panic!("Sort fixture must be editable before authoring");
    };
    Document::Editable(Box::new(Draft::new(decoded)))
}

fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
            w.simulate_next_frame(app);
        });
    }
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let p = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("Expected mounted Sort control: {selector}"));
    assert!(p.size.width > px(0.) && p.size.height > px(0.));
    cx.simulate_click(p.center(), Modifiers::default());
    settle(cx);
}

fn wire(s: &Studio) -> (Vec<u8>, usize) {
    let draft = s.document.editable().unwrap();
    (draft.workflow_bytes(), draft.editor().undo_depth())
}

fn fixture(cx: &mut TestAppContext, locale: Locale) -> (Entity<Studio>, &mut VisualTestContext) {
    fixture_for(cx, locale, INPUT)
}

fn fixture_for<'a>(
    cx: &'a mut TestAppContext,
    locale: Locale,
    authored: &[u8],
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
    let (width, height) = if locale == Locale::En {
        (960., 680.)
    } else {
        (640., 480.)
    };
    cx.simulate_resize(size(px(width), px(height)));
    studio.update_in(cx, |s, w, app| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, app);
        s.replace_document(document_from(authored), "Exact typed Sort fixture", w, app);
        w.activate_window();
        s.open_variables(w, app);
    });
    cx.simulate_keystrokes("alt-i");
    settle(cx);
    (studio, cx)
}

fn define_columns(cx: &mut VisualTestContext) {
    click(cx, "define-columns-source");
    for name in ["Alpha", "Beta"] {
        click(cx, "schema-add");
        cx.simulate_input(name);
        settle(cx);
    }
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("define-columns-dialog").is_none());
}

fn picker(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("a");
    settle(cx);
}

/// The form with one key: the first column, or the second one from Z to A.
fn fill(studio: &Entity<Studio>, cx: &mut VisualTestContext, alternate: bool) {
    click(cx, "picker-sort-authorized");
    assert!(cx.debug_bounds("table-form").is_some());
    presses::first_key(studio, cx, usize::from(alternate), 0);
    if alternate {
        presses::sort_direction(studio, cx, 1);
    }
}

#[gpui::test]
fn native_sort_defines_stages_applies_saves_undoes_and_cold_opens_without_authority(
    cx: &mut TestAppContext,
) {
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = fixture_for(cx, locale, TWO_TABLES);
        let before = studio.read_with(cx, |s, _| wire(s));
        define_columns(cx);
        assert_eq!(studio.read_with(cx, |s, _| wire(s)), before);
        let use_column = studio.read_with(cx, |s, _| {
            let seed = s.begin_define_columns(&Id::new("source").unwrap()).unwrap();
            assert_eq!(seed.columns.len(), 2);
            seed.columns[1].0.clone()
        });

        // Stage and Apply with two live descriptions on the genuine issuer,
        // not merely with two declarations and an undefined sibling.
        click(cx, "define-columns-sibling");
        click(cx, "schema-add");
        cx.simulate_input("Sibling only");
        settle(cx);
        click(cx, "schema-apply");
        assert!(cx.debug_bounds("define-columns-dialog").is_none());
        studio.read_with(cx, |s, _| {
            let seed = s
                .begin_define_columns(&Id::new("sibling").unwrap())
                .unwrap();
            assert_eq!(seed.columns.len(), 1);
            assert_eq!(seed.columns[0].1.caption, "Sibling only");
            assert_ne!(seed.columns[0].0, use_column);
            assert_eq!(wire(s), before);
        });
        cx.simulate_keystrokes("escape");
        settle(cx);
        picker(cx);
        fill(&studio, cx, true);
        assert_eq!(studio.read_with(cx, |s, _| wire(s)), before);
        click(cx, "table-form-apply");
        let committed = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.no_open_form());
            assert_eq!(draft.editor().undo_depth(), before.1 + 1);
            let body = draft.document().body();
            let Node::Action { id, action } = &body[0] else {
                panic!("expected persisted Sort Action")
            };
            assert_eq!((action.id(), action.version()), ("data.sort", 2));
            assert_eq!(draft.selected_node().map(Node::id), Some(id));
            let bytes = draft.workflow_bytes();
            let saved: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let action = &saved["body"][0];
            assert_eq!(action["inputs"]["table"]["id"], "source");
            assert_eq!(action["outputs"]["table"], "destination");
            use lensweft_editor::workflow::typed_table::{
                CellCompare, TypedTableConfig, saved_typed_table,
            };
            let Node::Action {
                action: Action::Catalog(node),
                ..
            } = &draft.document().body()[0]
            else {
                panic!("a step of the catalog")
            };
            let Some(TypedTableConfig::Sort(keys)) = saved_typed_table(node) else {
                panic!("the keys of a Sort")
            };
            // "A to Z" as a reader means it.
            assert_eq!(keys[0].compare, CellCompare::Text { ignore_case: true });
            assert_eq!(keys.len(), 1);
            assert!(keys[0].column.matches_column_id(use_column.as_str()));
            assert_eq!(
                keys[0].direction,
                lensweft_editor::workflow::column_identity::SortDirection::Desc
            );
            bytes
        });
        // Private, synthetic workflow only; no table data or runtime access.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("native-sort-synthetic.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        assert!(cx.did_prompt_for_new_path());
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        settle(cx);
        assert_eq!(std::fs::read(&path).unwrap(), committed);
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.document().body().is_empty());
            assert_eq!(draft.editor().undo_depth(), before.1);
        });
        cx.simulate_keystrokes("ctrl-o");
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        settle(cx);
        if cx.has_pending_prompt() {
            cx.simulate_prompt_answer(locale.label(Msg::Discard));
            settle(cx);
        }
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let draft = s
                .document
                .editable()
                .expect("exact saved form reopens without any provider");
            assert_eq!(draft.workflow_bytes(), committed);
            assert_eq!(draft.editor().undo_depth(), 0);
            assert!(s.tabular_metadata.is_none() && s.no_open_form());
        });
        assert_eq!(std::fs::read(path).unwrap(), committed);
    }
}

#[gpui::test]
fn native_sort_cancel_revocation_and_same_wire_replacement_refuse_stale_apply(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = fixture(cx, Locale::En);
    let before = studio.read_with(cx, |s, _| wire(s));
    define_columns(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    picker(cx);
    fill(&studio, cx, false);
    click(cx, "cancel-insert");
    assert!(cx.debug_bounds("table-form").is_none());
    assert_eq!(studio.read_with(cx, |s, _| wire(s)), before);
    picker(cx);
    fill(&studio, cx, false);
    let target = cx.debug_bounds("table-form-apply").unwrap().center();
    cx.simulate_mouse_down(target, MouseButton::Left, Modifiers::default());
    // Model the UI host revoking the exact issued visit while its Add press
    // remains in flight. This is the genuine lower revocation, not mock proof.
    presses::revoke(&studio, cx);
    cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
    settle(cx);
    assert_eq!(studio.read_with(cx, |s, _| wire(s)), before);
    cx.simulate_keystrokes("escape");
    settle(cx);
    picker(cx);
    fill(&studio, cx, false);
    let screen = cx.debug_bounds("table-form-apply").unwrap().center();
    cx.simulate_mouse_down(screen, MouseButton::Left, Modifiers::default());
    studio.update_in(cx, |s, window, c| {
        s.replace_document(fresh_document(), "Same wire, different instance", window, c);
    });
    cx.simulate_mouse_up(screen, MouseButton::Left, Modifiers::default());
    settle(cx);
    assert_eq!(studio.read_with(cx, |s, _| wire(s)), before);
    picker(cx);
    assert!(cx.debug_bounds("picker-sort-authorized").is_none());
    assert!(cx.debug_bounds("table-form").is_none());
    assert_eq!(studio.read_with(cx, |s, _| wire(s)), before);
}

#[gpui::test]
fn native_sort_sibling_schema_uses_same_issuer_and_never_inherits_sort_authority(
    cx: &mut TestAppContext,
) {
    use lensweft_editor::workflow::column_identity::authoring_provider::MetadataError;

    let origin = Id::new("source").unwrap();
    let sibling = Id::new("sibling").unwrap();
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = fixture_for(cx, locale, TWO_TABLES);
        let before = studio.read_with(cx, |s, _| wire(s));
        define_columns(cx);
        let schema_at = |cx: &mut VisualTestContext, id| {
            studio.read_with(cx, |s, _| {
                let seed = s.begin_define_columns(id).unwrap();
                assert_eq!(wire(s), before, "session schema must not edit .lwflow");
                (seed.revision, seed.columns)
            })
        };
        let origin_schema = schema_at(cx, &origin);
        let define_sibling = |cx: &mut VisualTestContext| {
            click(cx, "define-columns-sibling");
            assert!(
                cx.debug_bounds("define-columns-dialog").is_some(),
                "NATIVE_SIBLING_DEFINE_REFUSED"
            );
            assert!(cx.debug_bounds("schema-column-0").is_none());
            click(cx, "schema-add");
            cx.simulate_input("Gamma");
            settle(cx);
            click(cx, "schema-apply");
            assert!(cx.debug_bounds("define-columns-dialog").is_none());
            let row = cx.debug_bounds("define-columns-sibling").unwrap();
            let count = cx.debug_bounds("variables-schema-defined-count").unwrap();
            assert!(row.contains(&count.center()));
        };
        // Capture a real lower consumer receipt from the production issuer
        // installed by the mounted origin Define. The probe opens no second
        // issuer and does not change schema or the wire.
        let borrow_origin = |cx: &mut VisualTestContext| {
            studio.update(cx, |s, _| {
                let doc = s.document.editable().unwrap().document();
                let attachment = &mut s.tabular_metadata.as_mut().unwrap().attachment;
                let visit = attachment
                    .begin_sort_visit(doc, &s.document_session)
                    .unwrap();
                let lease = attachment
                    .sort_lease(doc, &s.document_session, &visit, &origin)
                    .unwrap();
                assert!(matches!(
                    attachment.sort_lease(doc, &s.document_session, &visit, &sibling),
                    Err(MetadataError::InvalidTable)
                ));
                (visit, lease)
            })
        };
        let (visit, lease) = borrow_origin(cx);
        define_sibling(cx);
        let sibling_schema = schema_at(cx, &sibling);
        assert!(sibling_schema.0.is_some());
        assert_eq!(sibling_schema.1.len(), 1);
        assert_eq!(sibling_schema.1[0].1.caption, "Gamma");
        assert!(
            origin_schema
                .1
                .iter()
                .all(|(id, _)| id != &sibling_schema.1[0].0)
        );
        assert_eq!(schema_at(cx, &origin), origin_schema);
        studio.read_with(cx, |s, _| {
            let doc = s.document.editable().unwrap().document();
            let native = s.tabular_metadata.as_ref().unwrap();
            assert_eq!(native.table, origin);
            assert!(matches!(
                native.attachment.authenticated_schema(
                    doc,
                    &s.document_session,
                    &visit,
                    &origin,
                    &lease
                ),
                Err(MetadataError::ForeignSession)
            ));
        });

        // Undo a fresh sibling Define: retire only that table, not the origin.
        click(cx, "define-columns-sibling");
        click(cx, "schema-undo");
        assert!(cx.debug_bounds("variables-schema-defined-count").is_none());
        assert_eq!(schema_at(cx, &sibling), (None, Vec::new()));
        assert_eq!(schema_at(cx, &origin), origin_schema);

        // Reusing the same captions must not reuse retired column identity.
        define_sibling(cx);
        let redefined = schema_at(cx, &sibling);
        assert_ne!(redefined.0, sibling_schema.0);
        assert_ne!(redefined.1[0].0, sibling_schema.1[0].0);
        let (visit, lease) = borrow_origin(cx);
        click(cx, "define-columns-sibling");
        click(cx, "schema-apply"); // Identical metadata must not revoke a visit.
        assert_eq!(schema_at(cx, &sibling), redefined);
        studio.read_with(cx, |s, _| {
            let doc = s.document.editable().unwrap().document();
            let native = s.tabular_metadata.as_ref().unwrap();
            assert_eq!(native.table, origin);
            let auth = native
                .attachment
                .authenticated_schema(doc, &s.document_session, &visit, &origin, &lease)
                .unwrap();
            assert_eq!(auth.text_column_choices().unwrap().len(), 2);
        });

        click(cx, "define-columns-sibling");
        click(cx, "schema-nullable");
        click(cx, "schema-apply");
        let replaced = schema_at(cx, &sibling);
        assert_eq!(replaced.1[0].0, redefined.1[0].0);
        assert_ne!(replaced.0, redefined.0);
        assert_ne!(replaced.1[0].1.nullable, redefined.1[0].1.nullable);
        assert_eq!(schema_at(cx, &origin), origin_schema);
        studio.read_with(cx, |s, _| {
            let doc = s.document.editable().unwrap().document();
            let attachment = &s.tabular_metadata.as_ref().unwrap().attachment;
            assert!(matches!(
                attachment.authenticated_schema(doc, &s.document_session, &visit, &origin, &lease),
                Err(MetadataError::ForeignSession)
            ));
        });
        click(cx, "define-columns-sibling");
        click(cx, "schema-undo");
        let restored = schema_at(cx, &sibling);
        assert_eq!(restored.1, redefined.1);
        assert_ne!(restored.0, replaced.0);
        assert_ne!(restored.0, redefined.0);
        assert_eq!(schema_at(cx, &origin), origin_schema);

        // Native Picker still offers the origin and only its two text choices.
        cx.simulate_keystrokes("escape");
        settle(cx);
        picker(cx);
        fill(&studio, cx, true);
        click(cx, "cancel-insert");
        assert_eq!(studio.read_with(cx, |s, _| wire(s)), before);
    }
}
