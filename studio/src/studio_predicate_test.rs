//! Native authenticated Filter/Validate producer witnesses. No row data or
//! Runtime capability: the real Variables Define path is the sole issuer.
use super::*;
use gpui::{Modifiers, TestAppContext, VisualTestContext};
use lensweft_editor::{
    HistoryStateId,
    workflow::{
        OpenedWorkflow,
        column_identity::authoring_provider::{
            ColumnId, ColumnSpec, MetadataError, NativePredicateOperation,
        },
        decode,
    },
};
use serde_json::{Value, json};

pub(super) const INPUT: &[u8] = br#"{
    "schema_version":1,"workflow_id":"predicate_studio_fixture","name":"Predicate fixture",
    "revision":7,"resources":[],"subflows":[],"layout":{"positions":{}},
    "body":[],"variables":[
        {"id":"source","name":"Input rows","type":"DataTable","scope":"input"},
        {"id":"valid","name":"Same output name","type":"DataTable","scope":"local"},
        {"id":"errors","name":"Same output name","type":"DataTable","scope":"local"}
    ]
}"#;

const FORM: &str = "native-predicate-form";
const STAGED: &str = "native-predicate-staged";
const SUBMIT: &str = "native-predicate-submit";
const FIRST_TEXT: &str = "  Bắc ";
const SECOND_TEXT: &str = " South  ";
const FILTER: NativePredicateOperation = NativePredicateOperation::Filter;
const VALIDATE: NativePredicateOperation = NativePredicateOperation::Validate;

fn offer(operation: NativePredicateOperation) -> &'static str {
    match operation {
        FILTER => "picker-filter-authorized",
        VALIDATE => "picker-validate-authorized",
    }
}

pub(super) fn fresh_document(wire: &[u8]) -> Document {
    let OpenedWorkflow::Editable(draft) = decode(wire).unwrap() else {
        panic!("Synthetic input must be editable before authenticated Predicate authoring");
    };
    Document::Editable(Box::new(Draft::new(draft)))
}

pub(super) fn settle(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|w, c| {
            w.refresh();
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
    }
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("expected mounted Predicate control: {selector}"));
    let viewport = cx.update(|w, _| w.viewport_size());
    let point = bounds.center();
    assert!(
        bounds.size.width > px(0.)
            && bounds.size.height > px(0.)
            && point.x >= px(0.)
            && point.y >= px(0.)
            && point.x < viewport.width
            && point.y < viewport.height,
        "Predicate control {selector} must be physically reachable: {bounds:?} in {viewport:?}",
    );
    cx.simulate_click(point, Modifiers::default());
    settle(cx);
}

pub(super) fn snapshot(studio: &Studio) -> (Vec<u8>, HistoryStateId, usize, Option<Id>) {
    let draft = studio.document.editable().unwrap();
    (
        draft.workflow_bytes(),
        draft.editor().history_state(),
        draft.editor().undo_depth(),
        draft.selected.clone(),
    )
}

pub(super) fn fixture(
    cx: &mut TestAppContext,
    locale: Locale,
) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
    // VI exercises the compact width with enough height to paint all the
    // filled form controls; the test clicks only actual on-screen bounds.
    cx.simulate_resize(size(
        px(if locale == Locale::En { 1024. } else { 640. }),
        px(720.),
    ));
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.apply_theme(locale == Locale::Vi, c);
        s.replace_document(fresh_document(INPUT), "Predicate authoring fixture", w, c);
        w.activate_window();
        s.open_variables(w, c);
    });
    cx.simulate_keystrokes("alt-i");
    settle(cx);
    (studio, cx)
}

/// What a step saves for one defined column: its identity, then its name.
fn saved_token((id, spec): &(ColumnId, ColumnSpec)) -> String {
    format!("{}:{}", id.as_str(), spec.caption)
}

pub(super) fn define(cx: &mut VisualTestContext) {
    click(cx, "define-columns-source");
    for caption in ["Alpha", "Beta"] {
        click(cx, "schema-add");
        cx.simulate_input(caption);
        settle(cx);
    }
    click(cx, "schema-apply");
    assert!(cx.debug_bounds("define-columns-dialog").is_none());
}

pub(super) fn picker(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("a");
    settle(cx);
}

pub(super) fn exit(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("escape");
    settle(cx);
}

fn open_operation(cx: &mut VisualTestContext, operation: NativePredicateOperation) {
    picker(cx);
    click(cx, offer(operation));
    assert!(cx.debug_bounds(FORM).is_some());
    assert!(cx.debug_bounds(STAGED).is_none());
}

fn add_rule(studio: &Entity<Studio>, cx: &mut VisualTestContext, text: &str) {
    let field = cx.debug_bounds("native-predicate-text").unwrap();
    // The footer of the labelled wrapper is the actual rendered TextInput.
    // Target it rather than the label or the gap above the control.
    let input = gpui::point(field.center().x, field.bottom() - px(10.));
    let viewport = cx.update(|w, _| w.viewport_size());
    assert!(field.contains(&input) && input.y < viewport.height);
    cx.simulate_click(input, Modifiers::default());
    settle(cx);
    cx.update(|w, app| {
        let state = studio
            .read(app)
            .picker
            .as_ref()
            .unwrap()
            .predicate
            .as_ref()
            .unwrap();
        let focuses = state.focus_controls(app);
        assert!(focuses[2].is_rendered(w) && focuses[2].is_focused(w));
    });
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(text);
    settle(cx);
    click(cx, "native-predicate-add-rule");
}

fn stage(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    operation: NativePredicateOperation,
    two_rules: bool,
) {
    if two_rules {
        click(cx, "native-predicate-column"); // Alpha → Beta
        click(cx, "native-predicate-operator"); // Eq → Ne
        click(cx, "native-predicate-operator"); // Ne → StartsWith
        add_rule(studio, cx, FIRST_TEXT);
        assert!(cx.debug_bounds("native-predicate-rule-0").is_some());
        click(cx, "native-predicate-column"); // Beta → Alpha
        click(cx, "native-predicate-operator"); // StartsWith → Contains
        add_rule(studio, cx, SECOND_TEXT);
        assert!(cx.debug_bounds("native-predicate-rule-1").is_some());
    } else {
        add_rule(studio, cx, FIRST_TEXT);
    }
    click(cx, "native-predicate-destination");
    if operation == VALIDATE {
        click(cx, "native-predicate-errors");
    }
    click(cx, SUBMIT);
    assert!(
        cx.debug_bounds(STAGED).is_some(),
        "configured Predicate must produce a staged receipt before any Apply"
    );
}

#[gpui::test]
fn native_validate_define_stage_save_undo_and_cold_open_exact_wire(cx: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        {
            let operation = VALIDATE;
            let (studio, cx) = fixture(cx, locale);
            let before = studio.read_with(cx, |s, _| snapshot(s));
            define(cx);
            let source = Id::new("source").unwrap();
            let seed = studio.read_with(cx, |s, _| {
                assert_eq!(snapshot(s), before, "Define is authoring metadata only");
                s.begin_define_columns(&source).unwrap()
            });
            let [first, second] = seed.columns.as_slice() else {
                panic!("two live Text columns expected");
            };
            assert_eq!((&*first.1.caption, &*second.1.caption), ("Alpha", "Beta"));
            assert_ne!(first.0, second.0);
            let schema_revision = seed.revision.as_ref().unwrap().as_str();
            // This is the real, mounted issuer. A separate genuine Sort
            // borrow must become unusable upon opening the Predicate visit.
            let (sort_visit, sort_lease) = studio.update(cx, |s, _| {
                let doc = s.document.editable().unwrap().document();
                let attachment = &mut s.tabular_metadata.as_mut().unwrap().attachment;
                let visit = attachment
                    .begin_sort_visit(doc, &s.document_session)
                    .unwrap();
                let lease = attachment
                    .sort_lease(doc, &s.document_session, &visit, &source)
                    .unwrap();
                (visit, lease)
            });
            exit(cx);
            open_operation(cx, operation);
            studio.read_with(cx, |s, _| {
                let doc = s.document.editable().unwrap().document();
                let attachment = &s.tabular_metadata.as_ref().unwrap().attachment;
                assert!(matches!(
                    attachment.authenticated_schema(
                        doc,
                        &s.document_session,
                        &sort_visit,
                        &source,
                        &sort_lease,
                    ),
                    Err(MetadataError::ForeignSession)
                ));
            });
            stage(&studio, cx, operation, true);
            assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
            click(cx, SUBMIT); // Fresh event, not the Stage click or a held repeat.
            let committed = studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert!(s.picker.is_none());
                assert_eq!(draft.editor().undo_depth(), before.2 + 1);
                assert_ne!(draft.editor().history_state(), before.1);
                let [Node::Action { id, action }] = draft.document().body() else {
                    panic!("one exact persisted authored Predicate");
                };
                let (expected, input, outputs) = match operation {
                    FILTER => ("data.filter", "condition", json!({"table":"valid"})),
                    VALIDATE => (
                        "data.validate",
                        "schema",
                        json!({"valid":"valid", "errors":"errors"}),
                    ),
                };
                assert_eq!((action.id(), action.version()), (expected, 1));
                assert_eq!(draft.selected_node().map(Node::id), Some(id));
                assert_eq!(
                    lensweft_catalog::availability(expected, Some(1)),
                    lensweft_catalog::Availability::Unsupported,
                );
                let bytes = draft.workflow_bytes();
                let parsed: Value = serde_json::from_slice(&bytes).unwrap();
                let saved = &parsed["body"][0];
                assert_eq!(saved["id"], id.as_str());
                assert_eq!(
                    saved["inputs"]["table"],
                    json!({"kind":"variable","id":"source"})
                );
                assert_eq!(saved["outputs"], outputs);
                let binding = &saved["inputs"][input];
                assert_eq!(binding["kind"], "literal");
                assert_eq!(binding["value"]["type"], "JSON");
                let rules = binding["value"]["value"]["all"].as_array().unwrap();
                assert_eq!(rules.len(), 2);
                for (rule, (column, op, text)) in rules.iter().zip([
                    (second, "starts_with", FIRST_TEXT),
                    (first, "contains", SECOND_TEXT),
                ]) {
                    assert_eq!(rule["column"]["table_id"], "source");
                    assert_eq!(rule["column"]["schema_revision"], schema_revision);
                    assert_eq!(rule["column"]["column_id"], saved_token(column));
                    assert_eq!(rule["op"], op);
                    assert_eq!(rule["text"], text);
                }
                bytes
            });
            // Owned synthetic .lwflow only, no provider data/fixtures or Runtime.
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("native-predicate-synthetic.lwflow");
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
                assert_eq!(draft.editor().undo_depth(), before.2);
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
                assert!(s.tabular_metadata.is_none() && s.picker.is_none());
            });
            assert_eq!(std::fs::read(path).unwrap(), committed);
        }
    }
}

#[gpui::test]
fn native_validate_cancel_and_revoked_apply_cannot_change_the_draft(cx: &mut TestAppContext) {
    for (locale, operation) in [(Locale::En, VALIDATE), (Locale::Vi, VALIDATE)] {
        let (studio, cx) = fixture(cx, locale);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        define(cx);
        exit(cx);
        open_operation(cx, operation);
        stage(&studio, cx, operation, false);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        click(cx, "cancel-insert");
        assert!(cx.debug_bounds(FORM).is_none() && cx.debug_bounds(STAGED).is_none());
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        open_operation(cx, operation);
        stage(&studio, cx, operation, false);
        let point = cx.debug_bounds(SUBMIT).unwrap().center();
        cx.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
        studio.update(cx, |s, c| {
            // The already-installed issuer, not a substitute or a test mint.
            s.tabular_metadata
                .as_mut()
                .unwrap()
                .attachment
                .invalidate_sort_visits();
            c.notify();
        });
        cx.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
        settle(cx);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        if studio.read_with(cx, |s, _| s.picker.is_some()) {
            exit(cx);
        }
        open_operation(cx, operation);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        click(cx, "cancel-insert");
    }
}

#[gpui::test]
fn native_validate_same_wire_replacement_retires_painted_apply(cx: &mut TestAppContext) {
    for (locale, operation) in [(Locale::En, VALIDATE), (Locale::Vi, VALIDATE)] {
        let (studio, cx) = fixture(cx, locale);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        define(cx);
        exit(cx);
        open_operation(cx, operation);
        stage(&studio, cx, operation, false);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        let point = cx.debug_bounds(SUBMIT).unwrap().center();
        cx.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
        studio.update_in(cx, |s, w, c| {
            let old_session = s.document_session.clone();
            s.replace_document(fresh_document(&before.0), "Same wire, new draft", w, c);
            assert!(!Rc::ptr_eq(&s.document_session, &old_session));
        });
        cx.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
        settle(cx);
        studio.read_with(cx, |s, _| {
            let after = snapshot(s);
            assert_eq!(
                (&after.0, after.2, &after.3),
                (&before.0, before.2, &before.3)
            );
            assert!(s.tabular_metadata.is_none() && s.picker.is_none());
        });
        picker(cx);
        assert!(cx.debug_bounds(offer(FILTER)).is_none());
        assert!(cx.debug_bounds(offer(VALIDATE)).is_none());
        assert!(cx.debug_bounds(FORM).is_none() && cx.debug_bounds(STAGED).is_none());
        exit(cx);
    }
}

#[gpui::test]
fn native_predicate_exact_version_search_requires_the_authored_schema(cx: &mut TestAppContext) {
    for (locale, op, id, other) in [
        (Locale::En, FILTER, "data.filter", VALIDATE),
        (Locale::Vi, VALIDATE, "data.validate", FILTER),
    ] {
        let (studio, cx) = fixture(cx, locale);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        let query = |cx: &mut VisualTestContext, text: &str| {
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(text);
            settle(cx);
        };
        exit(cx);
        picker(cx);
        query(cx, &format!("{id}@1"));
        assert!(
            cx.debug_bounds(offer(op)).is_none(),
            "a version string grants no schema"
        );
        exit(cx);
        studio.update_in(cx, |s, w, c| s.open_variables(w, c));
        cx.simulate_keystrokes("alt-i");
        settle(cx);
        define(cx);
        exit(cx);
        picker(cx);
        query(cx, &format!("{id}@2"));
        assert!(
            cx.debug_bounds(offer(op)).is_none(),
            "unsupported version must refuse"
        );
        assert!(cx.debug_bounds(offer(other)).is_none());
        query(cx, &format!("{id}@1"));
        assert!(
            cx.debug_bounds(offer(op)).is_some(),
            "PREDICATE_EXACT_V1_OFFER_MISSING"
        );
        assert!(
            cx.debug_bounds(offer(other)).is_none(),
            "exact lookup must not match the other operation"
        );
        click(cx, offer(op));
        if op == FILTER {
            assert!(cx.debug_bounds("table-form").is_some());
            click(cx, "table-form-close");
        } else {
            assert!(cx.debug_bounds(FORM).is_some());
            assert!(cx.debug_bounds(STAGED).is_none());
            click(cx, "cancel-insert");
        }
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
    }
}

#[gpui::test]
fn predicate_author_can_remove_one_middle_rule_and_restage_exact_remaining_order(
    app: &mut TestAppContext,
) {
    const DELETE_MIDDLE: &str = "native-predicate-delete-rule-1";
    let retained = [FIRST_TEXT, SECOND_TEXT];
    for (locale, operation) in [(Locale::En, VALIDATE), (Locale::Vi, VALIDATE)] {
        let (studio, cx) = fixture(app, locale);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        define(cx);
        exit(cx);
        open_operation(cx, operation);
        add_rule(&studio, cx, FIRST_TEXT);
        click(cx, "native-predicate-column"); // Use another authenticated column for the removed rule.
        add_rule(&studio, cx, "remove only this middle rule");
        click(cx, "native-predicate-operator"); // Eq → Ne for the final retained rule.
        add_rule(&studio, cx, SECOND_TEXT);
        click(cx, "native-predicate-destination");
        if operation == VALIDATE {
            click(cx, "native-predicate-errors");
        }
        click(cx, SUBMIT);
        assert!(cx.debug_bounds(STAGED).is_some());
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        assert!(
            cx.debug_bounds(DELETE_MIDDLE).is_some(),
            "PREDICATE_EXACT_MIDDLE_RULE_REMOVE_MISSING"
        );
        let base = 6 + usize::from(operation == VALIDATE);
        for _ in 0..base + 1 {
            cx.simulate_keystrokes("tab");
        }
        settle(cx);
        let successor = cx.update(|w, c| {
            let form = studio
                .read(c)
                .picker
                .as_ref()
                .unwrap()
                .predicate
                .as_ref()
                .unwrap();
            let focus = form.focus_controls(c);
            assert!(focus[base + 1].is_focused(w) && focus[base + 1].is_rendered(w));
            focus[base + 2].clone()
        });
        if locale == Locale::En {
            cx.simulate_keystrokes("enter");
            settle(cx);
        } else {
            click(cx, DELETE_MIDDLE);
        }
        assert!(cx.debug_bounds(STAGED).is_none());
        cx.update(|w, c| {
            let s = studio.read(c);
            let form = s.picker.as_ref().unwrap().predicate.as_ref().unwrap();
            assert_eq!(form.draft_choices_for_test().1, 2);
            assert!(successor.is_focused(w) && successor.is_rendered(w));
            assert_eq!(snapshot(s), before);
        });

        click(cx, SUBMIT);
        assert!(cx.debug_bounds(STAGED).is_some());
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        click(cx, SUBMIT);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let value: Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
            let field = if operation == FILTER {
                "condition"
            } else {
                "schema"
            };
            let rules = value["body"][0]["inputs"][field]["value"]["value"]["all"]
                .as_array()
                .unwrap();
            assert_eq!(rules.len(), 2);
            for (rule, exact) in rules.iter().zip(retained) {
                assert_eq!(rule["text"], exact);
            }
            assert_eq!(rules[0]["op"], "eq");
            assert_eq!(rules[1]["op"], "ne");
            assert_ne!(
                rules[0]["column"]["column_id"],
                rules[1]["column"]["column_id"]
            );
            assert_eq!(draft.editor().undo_depth(), before.2 + 1);
        });
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.document().body().is_empty());
            assert_eq!(draft.editor().undo_depth(), before.2);
        });
        assert!(
            !cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path() && !cx.has_pending_prompt()
        );
    }
}

#[gpui::test]
fn native_validate_can_swap_occupied_outputs_without_restarting_rules(cx: &mut TestAppContext) {
    for locale in [Locale::En, Locale::Vi] {
        let (studio, cx) = fixture(cx, locale);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        define(cx);
        exit(cx);
        open_operation(cx, VALIDATE);
        add_rule(&studio, cx, FIRST_TEXT);
        let valid = "native-predicate-destination";
        let errors = "native-predicate-errors";
        click(cx, valid);
        click(cx, errors);
        let state = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let form = s.picker.as_ref().unwrap().predicate.as_ref().unwrap();
                form.draft_choices_for_test()
            })
        };
        assert_eq!(state(cx), ([Some(0), Some(1)], 1));
        click(cx, valid);
        assert_eq!(
            state(cx),
            ([None, Some(1)], 1),
            "VALIDATE_CANNOT_RELEASE_OCCUPIED_DESTINATION"
        );
        click(cx, errors); // Clear last choice before selecting the other.
        click(cx, errors);
        click(cx, valid);
        assert_eq!(state(cx), ([Some(1), Some(0)], 1));
        click(cx, SUBMIT);
        assert!(cx.debug_bounds(STAGED).is_some());
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        exit(cx);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
    }
}

#[gpui::test]
fn native_predicate_destination_keys_restage_exact_output_without_reentering_rules(
    app: &mut TestAppContext,
) {
    for (locale, operation) in [(Locale::En, VALIDATE), (Locale::Vi, VALIDATE)] {
        let (studio, cx) = fixture(app, locale);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        define(cx);
        exit(cx);
        open_operation(cx, operation);
        add_rule(&studio, cx, FIRST_TEXT);
        let choices = |cx: &mut VisualTestContext, focus_index: usize| {
            cx.update(|w, c| {
                let s = studio.read(c);
                let form = s.picker.as_ref().unwrap().predicate.as_ref().unwrap();
                let focus = &form.focus_controls(c)[focus_index];
                assert!(focus.is_rendered(w) && focus.is_focused(w));
                assert_eq!(snapshot(s), before);
                let (choice, rules) = form.draft_choices_for_test();
                assert_eq!(rules, 1);
                choice
            })
        };
        for _ in 0..3 {
            cx.simulate_keystrokes("tab");
        }
        settle(cx);
        assert_eq!(choices(cx, 5), [None, None]);
        for (key, expected) in [
            ("end", Some(1)),
            ("up", Some(0)),
            ("up", None),
            ("down", Some(0)),
        ] {
            cx.simulate_keystrokes(key);
            settle(cx);
            assert_eq!(
                choices(cx, 5),
                [expected, None],
                "PREDICATE_DESTINATION_DIRECTION_KEYS_MISSING: {key}"
            );
        }
        let (position, ready, unset) = if operation == VALIDATE {
            cx.simulate_keystrokes("tab");
            cx.simulate_keystrokes("home");
            settle(cx);
            assert_eq!(
                choices(cx, 6),
                [Some(0), Some(1)],
                "Home must skip the exact other output"
            );
            (6, [Some(0), Some(1)], [Some(0), None])
        } else {
            (5, [Some(0), None], [None, None])
        };
        click(cx, SUBMIT);
        assert!(cx.debug_bounds(STAGED).is_some());
        for _ in 0..position {
            cx.simulate_keystrokes("tab");
        }
        cx.simulate_keystrokes("home");
        settle(cx);
        assert_eq!(choices(cx, position), ready);
        assert!(cx.debug_bounds(STAGED).is_some());
        cx.simulate_keystrokes("up");
        settle(cx);
        assert_eq!(choices(cx, position), unset);
        assert!(cx.debug_bounds(STAGED).is_none());
        cx.simulate_keystrokes("home");
        settle(cx);
        assert_eq!(choices(cx, position), ready);
        click(cx, SUBMIT);
        assert!(cx.debug_bounds(STAGED).is_some());
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        click(cx, SUBMIT);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let wire: Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
            let (field, expected) = if operation == VALIDATE {
                ("schema", json!({"valid":"valid","errors":"errors"}))
            } else {
                ("condition", json!({"table":"valid"}))
            };
            let saved = &wire["body"][0];
            assert_eq!(saved["outputs"], expected);
            assert_eq!(
                saved["inputs"][field]["value"]["value"]["all"][0]["text"],
                FIRST_TEXT
            );
            assert_eq!(draft.editor().undo_depth(), before.2 + 1);
        });
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.document().body().is_empty());
            assert_eq!(draft.editor().undo_depth(), before.2);
        });
    }
}

#[gpui::test]
fn native_group_and_deduplicate_use_live_ordered_keys_and_one_atomic_apply(
    app: &mut TestAppContext,
) {
    const SUBMIT: &str = "native-grouping-submit";
    const STAGED: &str = "native-grouping-staged";
    const ALIAS: &str = "  Số hàng  ";
    for (locale, id, query, offer, dedup) in [
        (
            Locale::En,
            "data.group",
            "data.group@1",
            "picker-group-authorized",
            false,
        ),
        (
            Locale::Vi,
            "data.deduplicate",
            "data.deduplicate@1",
            "picker-deduplicate-authorized",
            true,
        ),
    ] {
        let (studio, cx) = fixture(app, locale);
        let before = studio.read_with(cx, |s, _| snapshot(s));
        define(cx);
        let seed = studio.read_with(cx, |s, _| {
            s.begin_define_columns(&Id::new("source").unwrap()).unwrap()
        });
        let order = [1, 0].map(|index| saved_token(&seed.columns[index]));
        exit(cx);

        let open = |cx: &mut VisualTestContext| {
            picker(cx);
            cx.simulate_input(query);
            settle(cx);
            assert!(
                cx.debug_bounds(offer).is_some(),
                "NATIVE_GROUPING_AUTHORIZED_OFFER_MISSING"
            );
            click(cx, offer);
        };
        let form = |cx: &mut VisualTestContext| {
            let selectors = [
                "native-grouping-column",
                "native-grouping-add-key",
                "native-grouping-column",
                "native-grouping-add-key",
                "native-grouping-result",
            ];
            for selector in selectors {
                click(cx, selector);
            }
            if dedup {
                click(cx, "native-grouping-duplicates");
            } else {
                let bounds = cx.debug_bounds("native-grouping-alias").unwrap();
                cx.simulate_click(
                    gpui::point(bounds.center().x, bounds.bottom() - px(10.)),
                    Modifiers::default(),
                );
                cx.simulate_input(ALIAS);
                settle(cx);
            }
            assert!(cx.debug_bounds(STAGED).is_none());
            click(cx, SUBMIT);
            assert!(cx.debug_bounds(STAGED).is_some());
        };

        // A live schema still cannot make an unsupported version actionable.
        picker(cx);
        cx.simulate_input(if dedup {
            "data.deduplicate@2"
        } else {
            "data.group@2"
        });
        settle(cx);
        assert!(cx.debug_bounds(offer).is_none());
        exit(cx);

        open(cx);
        form(cx);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        click(cx, "cancel-insert");
        assert!(cx.debug_bounds("native-grouping-form").is_none());
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);

        open(cx);
        form(cx);
        let point = cx.debug_bounds(SUBMIT).unwrap().center();
        cx.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
        studio.update(cx, |s, c| {
            // Revoke the genuine installed issuer between physical press/release.
            s.tabular_metadata
                .as_mut()
                .unwrap()
                .attachment
                .invalidate_sort_visits();
            c.notify();
        });
        cx.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
        settle(cx);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        if studio.read_with(cx, |s, _| s.picker.is_some()) {
            exit(cx);
        }

        open(cx);
        form(cx);
        assert_eq!(studio.read_with(cx, |s, _| snapshot(s)), before);
        click(cx, SUBMIT);
        let committed = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(s.picker.is_none());
            assert_eq!(draft.editor().undo_depth(), before.2 + 1);
            let bytes = draft.workflow_bytes();
            let wire: Value = serde_json::from_slice(&bytes).unwrap();
            let step = &wire["body"][0];
            assert_eq!(wire["body"].as_array().unwrap().len(), 1);
            assert_eq!(step["action"], id);
            assert_eq!(step["version"], 1);
            assert_eq!(
                step["inputs"]["table"],
                json!({"kind":"variable","id":"source"})
            );
            let keys = &step["inputs"]["keys"]["value"];
            assert_eq!(keys["type"], "List");
            let keys = keys["value"].as_array().unwrap();
            assert_eq!(keys.len(), 2);
            for (key, column) in keys.iter().zip(order) {
                assert_eq!(key["type"], "Record");
                assert_eq!(key["value"]["column_id"]["value"], column);
                assert_eq!(key["value"]["table_id"]["value"], "source");
            }
            if dedup {
                assert_eq!(step["inputs"]["policy"]["value"]["value"], "keep_first");
                assert_eq!(
                    step["outputs"],
                    json!({"table":"valid","duplicates":"errors"})
                );
            } else {
                assert_eq!(
                    step["inputs"]["aggregations"]["value"]["value"],
                    json!({"op":"count_rows","alias":ALIAS})
                );
                assert_eq!(step["outputs"], json!({"table":"valid"}));
            }
            assert_eq!(
                lensweft_catalog::availability(id, Some(1)),
                lensweft_catalog::Availability::Unsupported
            );
            bytes
        });
        let OpenedWorkflow::ReadOnly(cold) = decode(&committed).unwrap() else {
            panic!("cold Open must not mint grouping authority");
        };
        assert_eq!(cold.original_bytes(), committed);
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert!(draft.document().body().is_empty());
            assert_eq!(draft.editor().undo_depth(), before.2);
            assert_eq!(draft.editor().history_state(), before.1);
        });
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[path = "review2_tabular_test.rs"]
mod review2_tabular;
#[path = "tabular_authoring/saved_test.rs"]
mod saved_table;
