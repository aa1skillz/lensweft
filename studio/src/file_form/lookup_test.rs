//! Focused GPUI test for the underlying Lookup binding rows, not execution.
use super::*;
use gpui::TestAppContext;

fn apply_saved_lookup_by_keyboard(studio: &Entity<Studio>, cx: &mut gpui::VisualTestContext) {
    let controls = cx.update(|window, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("expected saved Lookup binding");
        };
        let [row] = form.rows.as_slice() else {
            panic!("expected one Lookup binding row");
        };
        assert!(row.focus.is_focused(window), "start on the Lookup choice");
        let filter = form.destination_filter.as_ref().unwrap();
        assert!(filter.input.read(app).value().is_empty());
        let mut controls = vec![(filter.input.focus_handle(app), "Lookup search")];
        // Only the output row can create its own Local.
        controls.extend(
            form.saved_local
                .as_ref()
                .map(|local| (local.toggle.clone(), "Create local data item")),
        );
        controls.extend([
            (picker.cancel.clone(), "Cancel"),
            (picker.submit.clone(), "Apply"),
        ]);
        controls
    });
    for (focus, label) in controls {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, _| assert!(focus.is_focused(window), "expected focus on {label}"));
    }
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

#[gpui::test]
fn lookup_requires_directional_typed_references_in_both_locales(cx: &mut TestAppContext) {
    let (studio, cx) = cx.add_window_view(Studio::new);
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    let vars = [
        ("table", Scalar::DataTable, Scope::Input),
        ("source_key", Scalar::Record, Scope::Input),
        ("wrong_input", Scalar::Text, Scope::Input),
        ("local_value", Scalar::Record, Scope::Local),
        ("output_value", Scalar::Record, Scope::Output),
    ]
    .map(|(name, ty, scope)| Variable {
        id: Id::new(name).unwrap(),
        name: name.into(),
        ty,
        scope,
    });
    studio.update(cx, |s, app| {
        let theme = s.theme();
        let lookup = Filter::default().results("data.lookup")[0];
        assert_eq!((lookup.id, lookup.version), ("data.lookup", 1));
        let labels = name_counts(&vars);
        for locale in [Locale::En, Locale::Vi] {
            let mut rows: Vec<_> = lookup
                .fields()
                .map(|f| Row::new(f, &vars, &labels, None, theme, locale, app))
                .collect();
            let [table, key, record] = rows.as_mut_slice() else {
                panic!("exact fields");
            };
            assert!(table.input.is_none() && key.input.is_none() && record.input.is_none());
            assert_eq!(table.choices[0].0, vars[0].id);
            assert_eq!(key.choices[0].0, vars[1].id);
            assert_eq!(record.choices[0].0, vars[3].id);
            assert_eq!(record.choices[1].0, vars[4].id);
            assert_eq!(
                [table.choices.len(), key.choices.len(), record.choices.len()],
                [1, 1, 2]
            );
            assert_eq!(
                key.change(locale, app),
                Err(locale.label(Msg::FormVariable))
            );
            table.index = 1;
            key.index = 1;
            record.index = 2;
            assert_eq!(
                table.change(locale, app),
                Ok(Change::Input {
                    key: "table".into(),
                    value: Some(Input::Variable(vars[0].id.clone()))
                })
            );
            assert_eq!(
                key.change(locale, app),
                Ok(Change::Input {
                    key: "key".into(),
                    value: Some(Input::Variable(vars[1].id.clone()))
                })
            );
            assert_eq!(
                record.change(locale, app),
                Ok(Change::Output {
                    key: "record".into(),
                    value: Some(vars[4].id.clone())
                })
            );
        }
    });
}

#[gpui::test]
fn lookup_keyboard_edit_save_reopen_and_undo(cx: &mut TestAppContext) {
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(800.), px(600.)));
    studio.update(cx, |s, _| s.library_show_all = true);
    cx.simulate_keystrokes("a");
    // The word alone finds the steps that this version can run first.
    cx.simulate_input("data.lookup@1");
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        assert!(picker.searching());
        assert_eq!(
            picker.error,
            Some(s.locale.label(Msg::Source(
                "Add a table in Data first, under Workflow input. Esc closes this form.",
                "Hãy thêm một bảng ở Dữ liệu, mục Đầu vào quy trình, trước. Esc để đóng.",
            )))
        );
    });
    cx.simulate_keystrokes("escape");

    let vars = [
        ("table", Scalar::DataTable, Scope::Input),
        ("primary", Scalar::Record, Scope::Input),
        ("alternate", Scalar::Record, Scope::Input),
        ("result", Scalar::Record, Scope::Local),
    ]
    .map(|(name, ty, scope)| Variable {
        id: Id::new(name).unwrap(),
        name: name.into(),
        ty,
        scope,
    });
    let seeded = WorkflowDraft::new(
        "Lookup source only",
        EditorSession::new(
            WorkflowDocument::with_variables(Id::new("flow").unwrap(), 0, vec![], vars.into())
                .unwrap(),
        ),
    );
    studio.update_in(cx, |s, window, app| {
        s.document = Document::Editable(Box::new(Draft::new(seeded)));
        window.focus(&s.search_trigger, app);
        app.notify();
    });
    // Exercise the combined taxonomy route, not a naked action ID.
    cx.simulate_keystrokes("a");
    cx.simulate_input("data/lookup");
    cx.run_until_parked();
    cx.update(|w, app| {
        w.refresh();
        w.draw(app).clear(app);
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("taxonomy query did not open a binding form");
        };
        assert_eq!(form.entry.id, "data.lookup");
    });
    // Enter on a choice cycles it; activate Add only from the real footer.
    let (table, key, record, back, cancel, add) = cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("expected the live Lookup Insert");
        };
        let [table, key, record] = form.rows.as_slice() else {
            panic!("expected the exact Lookup fields");
        };
        assert_eq!(
            [table.field.key, key.field.key, record.field.key],
            ["table", "key", "record"]
        );
        (
            table.focus.clone(),
            key.focus.clone(),
            record.focus.clone(),
            s.configuration_back_focus(w, app)
                .expect("rendered Back to results in live Lookup Insert"),
            picker.cancel.clone(),
            picker.submit.clone(),
        )
    });
    for (keys, expected, name) in [
        (None, &table, "Table"),
        (Some("space tab"), &key, "Key"),
        (Some("space tab"), &record, "Record destination"),
        (Some("space tab"), &cancel, "Cancel"),
        (Some("tab"), &add, "Add"),
        // The way back stands in the head, before the first field.
        (Some("tab"), &back, "Back to results"),
        (Some("shift-tab"), &add, "Add"),
    ] {
        if let Some(keys) = keys {
            cx.simulate_keystrokes(keys);
            cx.run_until_parked();
        }
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            assert!(picker.cancel == cancel && picker.submit == add);
            assert!(
                expected.is_rendered(w) && expected.is_focused(w),
                "Lookup keyboard must reach the rendered {name}"
            );
        });
    }
    cx.simulate_keystrokes("enter");
    studio.update_in(cx, |s, window, app| {
        let draft = s.document.editable().unwrap();
        let Some(Node::Action {
            action: step @ Action::Catalog(node),
            ..
        }) = draft.selected_node()
        else {
            panic!("exact typed Lookup");
        };
        assert_eq!(draft.editor().undo_depth(), 1);
        assert_eq!(
            node.bindings().inputs["key"],
            Input::Variable(Id::new("primary").unwrap())
        );
        let entry = binding_entry(step).unwrap();
        let key = entry.fields().find(|f| f.key == "key").unwrap();
        s.edit_fields(
            entry,
            FormMode::Single(key),
            s.file_focus[1].clone(),
            window,
            app,
        );
    });
    cx.simulate_keystrokes("space");
    apply_saved_lookup_by_keyboard(&studio, cx);
    let dir = tempfile::tempdir().unwrap();
    let saved = dir.path().join("lookup.lwflow");
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(saved.clone()));
    cx.run_until_parked();
    let read_key = |draft: &Draft| {
        let [
            Node::Action {
                action: Action::Catalog(node),
                ..
            },
        ] = draft.document().body()
        else {
            panic!("one Lookup");
        };
        node.bindings().inputs["key"].clone()
    };
    let reopened = Document::open(saved.clone()).unwrap();
    assert_eq!(
        read_key(reopened.editable().unwrap()),
        Input::Variable(Id::new("alternate").unwrap())
    );
    let bytes = std::fs::read(&saved).unwrap();
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            read_key(s.document.editable().unwrap()),
            Input::Variable(Id::new("primary").unwrap())
        );
    });
    assert_eq!(std::fs::read(&saved).unwrap(), bytes);
    assert_eq!(
        lensweft_catalog::availability("data.lookup", Some(1)),
        lensweft_catalog::Availability::Unsupported
    );
}

#[gpui::test]
fn lookup_inserts_and_undoes_new_record_destination_as_one_change(cx: &mut TestAppContext) {
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    cx.simulate_resize(size(px(800.), px(600.)));
    let vars = [
        ("table", Scalar::DataTable, Scope::Input),
        ("key", Scalar::Record, Scope::Input),
    ]
    .map(|(name, ty, scope)| Variable {
        id: Id::new(name).unwrap(),
        name: name.into(),
        ty,
        scope,
    });
    let lookup = Filter::default().results("data.lookup")[0];
    let output = lookup.fields().find(|field| field.key == "record").unwrap();
    assert_eq!(own_result::value_type(lookup, output), Some(Scalar::Record));

    let authoring = WorkflowDraft::new(
        "Lookup result",
        EditorSession::new(
            WorkflowDocument::with_variables(Id::new("flow").unwrap(), 0, vec![], vars.to_vec())
                .unwrap(),
        ),
    );
    studio.update_in(cx, |s, window, app| {
        s.library_show_all = true;
        s.document = Document::Editable(Box::new(Draft::new(authoring)));
        window.focus(&s.search_trigger, app);
        app.notify();
    });
    cx.simulate_keystrokes("a l o o k u p enter space tab space tab ctrl-a");
    cx.simulate_input("Khớp");
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        let [
            Node::Action {
                action: step @ Action::Catalog(node),
                ..
            },
        ] = draft.document().body()
        else {
            panic!("expected sole Lookup");
        };
        assert_eq!(step.id(), "data.lookup");
        let expected = &draft.document().variables()[2];
        assert_eq!(
            (expected.name.as_str(), expected.ty, expected.scope),
            ("Khớp", Scalar::Record, Scope::Local)
        );
        assert_eq!(node.bindings().outputs["record"], expected.id);
        assert_eq!(draft.editor().undo_depth(), 1);
    });
    cx.simulate_keystrokes("ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.document().variables(), vars);
        assert!(draft.document().body().is_empty());
        assert_eq!(draft.editor().undo_depth(), 0);
    });
}
// Reserved DOT6 Lookup test preparation only. These are detached QA oracles;
// they must not be committed or applied to frozen R1 while the form is on HOLD.
#[cfg(any(target_os = "linux", windows))]
#[derive(Clone, Copy)]
enum LookupGuidanceCase {
    Blank,
    MissingKey,
    UnselectedEligibleKey,
}

#[cfg(any(target_os = "linux", windows))]
fn mounted_lookup_guidance(cx: &mut TestAppContext, locale: Locale, case: LookupGuidanceCase) {
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    let mut vars = vec![];
    let mut variable = |key, ty, scope| {
        vars.push(Variable {
            id: Id::new(key).unwrap(),
            name: key.into(),
            ty,
            scope,
        })
    };
    if !matches!(case, LookupGuidanceCase::Blank) {
        variable("invoice_table", Scalar::DataTable, Scope::Input);
        variable("wrong_text_key", Scalar::Text, Scope::Input);
        variable("local_record", Scalar::Record, Scope::Local);
    }
    if matches!(case, LookupGuidanceCase::UnselectedEligibleKey) {
        variable("invoice_key", Scalar::Record, Scope::Input);
    }
    let expected = locale.label(match case {
        LookupGuidanceCase::Blank => Msg::Source(
            "Add a table in Data first, under Workflow input. Esc closes this form.",
            "Hãy thêm một bảng ở Dữ liệu, mục Đầu vào quy trình, trước. Esc để đóng.",
        ),
        LookupGuidanceCase::MissingKey => Msg::Source(
            "Add a record in Data first, under Workflow input. Esc closes this form.",
            "Hãy thêm một bản ghi ở Dữ liệu, mục Đầu vào quy trình, trước. Esc để đóng.",
        ),
        LookupGuidanceCase::UnselectedEligibleKey => Msg::FormVariable,
    });

    let fixture = WorkflowDraft::new(
        "Synthetic Lookup diagnostic fixture",
        EditorSession::new(
            WorkflowDocument::with_variables(Id::new("lookup_guidance").unwrap(), 0, vec![], vars)
                .unwrap(),
        ),
    );
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) =
        cx.add_window_view(|window, app| Studio::with_preferences(window, app, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(352.), px(320.)));
    studio.update_in(cx, |s, window, app| {
        s.locale = locale;
        s.library_show_all = true;
        s.document = Document::Editable(Box::new(Draft::new(fixture)));
        window.focus(&s.search_trigger, app);
        app.notify();
    });
    cx.run_until_parked();
    let caller = cx.update(|window, app| window.focused(app).unwrap());
    let snapshot = |cx: &mut gpui::VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().undo_depth(),
                d.selected.clone(),
                d.is_dirty(),
            )
        })
    };
    let original = snapshot(cx);
    assert_eq!(original.1, 0);
    cx.simulate_keystrokes("a");
    cx.simulate_input("data.lookup@1");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();

    let observed = match case {
        LookupGuidanceCase::Blank => cx.update(|window, app| {
            let s = studio.read(app);
            let picker = s.picker.as_ref().unwrap();
            assert!(
                picker.searching(),
                "an empty search must not open an inoperable form"
            );
            assert!(
                picker.phase.focus_handle(app).is_focused(window),
                "search retains focus"
            );
            picker
                .error
                .expect("missing input reason exposed by picker alert")
        }),
        LookupGuidanceCase::MissingKey => {
            // Before the eligible table is selected, use existing "choose a data item".
            cx.simulate_keystrokes("shift-tab shift-tab enter");
            cx.update(|window, app| {
                let s = studio.read(app);
                let picker = s.picker.as_ref().unwrap();
                let Phase::Bindings(form) = &picker.phase else {
                    panic!("table and result controls are mounted");
                };
                assert_eq!(picker.error, Some(locale.label(Msg::FormVariable)));
                assert!(form.rows[0].focus.is_focused(window));
                assert_eq!(form.rows[0].choices[0].0.as_str(), "invoice_table");
                let key = &form.rows[1];
                assert_eq!(key.field.key, "key");
                assert_eq!(key.field.ty, FieldType::Record);
                assert!(key.choices.is_empty() && key.literal().is_none());
                assert!(
                    !key.focus.is_rendered(window),
                    "no focus can be sent to an absent control"
                );
                assert_eq!(form.rows[2].choices[0].0.as_str(), "local_record");
            });
            assert_eq!(snapshot(cx), original);
            let (table, record, back, cancel, add) = cx.update(|w, c| {
                let s = studio.read(c);
                let picker = s.picker.as_ref().unwrap();
                let Phase::Bindings(form) = &picker.phase else {
                    panic!("the eligible table opens real Lookup binding rows");
                };
                assert_eq!(form.entry.id, "data.lookup");
                assert!(!form.editing());
                (
                    form.rows[0].focus.clone(),
                    form.rows[2].focus.clone(),
                    s.configuration_back_focus(w, c)
                        .expect("painted Back to results in the current Lookup Insert"),
                    picker.cancel.clone(),
                    picker.submit.clone(),
                )
            });
            for (keys, expected, control) in [
                (None, &table, "Table"),
                (Some("space tab"), &record, "Record destination"),
                (Some("space tab"), &cancel, "Cancel"),
                (Some("tab"), &add, "Add"),
                // The way back stands in the head, before the first field.
                (Some("tab"), &back, "Back to results"),
                (Some("shift-tab"), &add, "Add"),
            ] {
                if let Some(keys) = keys {
                    cx.simulate_keystrokes(keys);
                    cx.run_until_parked();
                }
                cx.update(|w, c| {
                    let picker = studio.read(c).picker.as_ref().unwrap();
                    assert!(picker.cancel == cancel && picker.submit == add);
                    assert!(
                        expected.is_focused(w) && expected.is_rendered(w),
                        "physical traversal must reach the rendered {control}"
                    );
                });
            }
            cx.simulate_keystrokes("enter");
            studio.read_with(cx, |s, _| {
                let picker = s.picker.as_ref().unwrap();
                let Phase::Bindings(form) = &picker.phase else {
                    panic!("retain the refused form");
                };
                assert_eq!(form.entry.id, "data.lookup");
                assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "invoice_table");
                assert!(form.rows[1].selected().is_none());
                assert_eq!(form.rows[2].selected().unwrap().0.as_str(), "local_record");
                picker
                    .error
                    .expect("missing Record diagnostics exposed by picker alert")
            })
        }
        LookupGuidanceCase::UnselectedEligibleKey => {
            cx.simulate_keystrokes("space shift-tab shift-tab enter");
            cx.update(|window, app| {
                let s = studio.read(app);
                let picker = s.picker.as_ref().unwrap();
                let Phase::Bindings(form) = &picker.phase else {
                    panic!("retain the form");
                };
                let key = &form.rows[1];
                assert_eq!(
                    key.choices.len(),
                    1,
                    "wrong Text and Local Record are ineligible"
                );
                assert_eq!(key.choices[0].0.as_str(), "invoice_key");
                assert!(key.selected().is_none() && key.focus.is_focused(window));
                picker.error.expect("select existing eligible key")
            })
        }
    };

    assert_eq!(
        snapshot(cx),
        original,
        "refusal cannot change wire, Undo, selection, or dirtiness"
    );
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(snapshot(cx), original);
    cx.update(|window, app| {
        assert!(studio.read(app).no_open_form() && caller.is_focused(window));
    });
    // Compare the copy last. On frozen R1 the four intended RED selectors
    // must first satisfy every structural, eligibility, and Cancel assertion.
    assert_eq!(
        observed, expected,
        "Lookup should give the specific missing Workflow Input, and never claim an eligible unselected input is absent"
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn compact_lookup_apply_reveals_the_explanatory_record_row_without_stealing_focus(
    cx: &mut TestAppContext,
) {
    use gpui::VisualTestContext;
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
        let variables = [
            ("table", Scalar::DataTable, Scope::Input),
            ("wrong_kind", Scalar::Text, Scope::Input),
            ("not_an_input", Scalar::Record, Scope::Local),
        ]
        .map(|(name, ty, scope)| Variable {
            id: Id::new(name).unwrap(),
            name: name.into(),
            ty,
            scope,
        });
        let doc = WorkflowDocument::with_variables(
            Id::new("lookup-reveal").unwrap(),
            9,
            Vec::new(),
            variables.into(),
        )
        .unwrap();
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(size(px(352.), px(320.)));
        let (before, history, caller) = studio.update_in(cx, |s, w, c| {
            s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                "Lookup error reveal",
                EditorSession::new(doc),
            ))));
            s.locale = locale;
            s.library_show_all = true;
            s.apply_theme(dark, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                s.search_trigger.clone(),
            )
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        draw(cx);
        cx.simulate_keystrokes("a");
        cx.simulate_input("data.lookup");
        draw(cx);
        cx.simulate_keystrokes("enter");
        draw(cx);
        let (table, record, back, cancel, add) = cx.update(|w, c| {
            let s = studio.read(c);
            let picker = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("the eligible table opens real Lookup binding rows");
            };
            assert_eq!(form.entry.id, "data.lookup");
            assert!(!form.editing());
            (
                form.rows[0].focus.clone(),
                form.rows[2].focus.clone(),
                s.configuration_back_focus(w, c)
                    .expect("painted Back to results in the current Lookup Insert"),
                picker.cancel.clone(),
                picker.submit.clone(),
            )
        });
        for (keys, expected, control) in [
            (None, &table, "Table"),
            (Some("space tab"), &record, "Record destination"),
            (Some("space tab"), &cancel, "Cancel"),
            (Some("tab"), &add, "Add"),
            // The way back stands in the head, before the first field.
            (Some("tab"), &back, "Back to results"),
            (Some("shift-tab"), &add, "Add"),
        ] {
            if let Some(keys) = keys {
                cx.simulate_keystrokes(keys);
                draw(cx);
            }
            cx.update(|w, c| {
                let picker = studio.read(c).picker.as_ref().unwrap();
                assert!(picker.cancel == cancel && picker.submit == add);
                assert!(
                    expected.is_focused(w) && expected.is_rendered(w),
                    "physical traversal must reach the rendered {control}"
                );
            });
        }
        let submit = cx.update(|w, c| {
            let picker = studio.read(c).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("the eligible table opens real Lookup binding rows");
            };
            assert!(picker.submit.is_focused(w) && picker.submit.is_rendered(w));
            assert_eq!(form.entry.id, "data.lookup");
            assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "table");
            assert_eq!(form.rows[1].field.ty, FieldType::Record);
            assert!(form.rows[1].choices.is_empty() && !form.rows[1].focus.is_rendered(w));
            assert_eq!(form.rows[2].selected().unwrap().0.as_str(), "not_an_input");
            picker.submit.clone()
        });
        let mut clipped = false;
        for height in [320., 288., 268.] {
            cx.simulate_resize(size(px(352.), px(height)));
            draw(cx);
            // Test fixture positioning only. Validation still enters through
            // the same focused public Add control, not an injected error.
            studio.update(cx, |s, c| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!()
                };
                form.scroll.set_offset(point(px(0.), px(0.)));
                c.notify();
            });
            draw(cx);
            clipped = studio.read_with(cx, |s, _| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!()
                };
                let row = form.scroll.bounds_for_item(2).unwrap();
                let aperture = form.scroll.bounds();
                row.bottom() + form.scroll.offset().y > aperture.bottom()
            });
            if clipped {
                break;
            }
        }
        assert!(
            clipped,
            "fixture must not already show the full explanatory row"
        );

        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            let picker = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!()
            };
            let message = locale.label(Msg::Source(
                "Add a record in Data first, under Workflow input. Esc closes this form.",
                "Hãy thêm một bản ghi ở Dữ liệu, mục Đầu vào quy trình, trước. Esc để đóng.",
            ));
            assert_eq!(picker.error, Some(message));
            assert!(submit.is_focused(w) && submit.is_rendered(w));
            assert!(!form.rows[1].focus.is_focused(w) && !form.rows[1].focus.is_rendered(w));
            let row = form.scroll.bounds_for_item(2).unwrap();
            let aperture = form.scroll.bounds();
            let offset = form.scroll.offset();
            assert_eq!(offset.x, px(0.));
            assert!(offset.y < px(0.));
            assert!(row.top() + offset.y >= aperture.top() - px(1.));
            assert!(row.bottom() + offset.y <= aperture.bottom() + px(1.));
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.document().revision(), 9);
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().history_state(), history);
        });
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|w, c| {
            assert!(studio.read(c).no_open_form() && caller.is_focused(w));
        });
    }
}

#[cfg(any(target_os = "linux", windows))]
#[gpui::test]
fn r1_lookup_blank_requires_datatable_guidance_en(cx: &mut TestAppContext) {
    mounted_lookup_guidance(cx, Locale::En, LookupGuidanceCase::Blank);
}

#[cfg(any(target_os = "linux", windows))]
#[gpui::test]
fn r1_lookup_blank_requires_datatable_guidance_vi(cx: &mut TestAppContext) {
    mounted_lookup_guidance(cx, Locale::Vi, LookupGuidanceCase::Blank);
}

#[cfg(any(target_os = "linux", windows))]
#[gpui::test]
fn r1_lookup_partial_requires_record_guidance_en(cx: &mut TestAppContext) {
    mounted_lookup_guidance(cx, Locale::En, LookupGuidanceCase::MissingKey);
}

#[cfg(any(target_os = "linux", windows))]
#[gpui::test]
fn r1_lookup_partial_requires_record_guidance_vi(cx: &mut TestAppContext) {
    mounted_lookup_guidance(cx, Locale::Vi, LookupGuidanceCase::MissingKey);
}

#[cfg(any(target_os = "linux", windows))]
#[gpui::test]
fn r1_lookup_eligible_key_not_selected_keeps_selection_prompt_en(cx: &mut TestAppContext) {
    mounted_lookup_guidance(cx, Locale::En, LookupGuidanceCase::UnselectedEligibleKey);
}

#[cfg(any(target_os = "linux", windows))]
#[gpui::test]
fn r1_lookup_eligible_key_not_selected_keeps_selection_prompt_vi(cx: &mut TestAppContext) {
    mounted_lookup_guidance(cx, Locale::Vi, LookupGuidanceCase::UnselectedEligibleKey);
}

#[gpui::test]
fn lookup_single_record_scope_disambiguates_existing_targets_before_apply(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    const WIRE: &[u8] = br#"{
      "schema_version":1,"workflow_id":"lookup_scope","name":"Lookup fixture","revision":7,
      "variables":[
        {"id":"table","name":"Table","type":"DataTable","scope":"input"},
        {"id":"key","name":"Key","type":"Record","scope":"input"},
        {"id":"local","name":"Same record","type":"Record","scope":"local"},
        {"id":"wrong_type","name":"Same record","type":"Text","scope":"output"},
        {"id":"read_only","name":"Same record","type":"Record","scope":"input"},
        {"id":"out","name":"Same record","type":"Record","scope":"output"}
      ],"resources":[],"subflows":[],"layout":{"positions":{}},
      "body":[{"kind":"action","id":"lookup","action":"data.lookup","version":1,
      "inputs":{"table":{"kind":"variable","id":"table"},"key":{"kind":"variable","id":"key"}},
      "outputs":{"record":"local"}}]
    }"#;
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let (studio, cx) =
        cx.add_window_view(|window, app| Studio::with_preferences(window, app, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    cx.simulate_accessibility_activation();
    for locale in Locale::ALL {
        studio.update_in(cx, |s, window, app| {
            let OpenedWorkflow::Editable(workflow) = decode(WIRE).unwrap() else {
                panic!()
            };
            s.locale = locale;
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            s.document.editable_mut().unwrap().selected = Some(Id::new("lookup").unwrap());
            if !s.show_panel(Panel::Properties, window) {
                s.toggle_panel(Panel::Properties, window, app);
            }
            window.focus(&s.file_focus[2], app);
            app.notify();
        });
        let snap = |cx: &mut gpui::VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                (draft.workflow_bytes(), draft.editor().undo_depth())
            })
        };
        let initial = snap(cx);
        let open = |cx: &mut gpui::VisualTestContext| {
            studio.update_in(cx, |s, window, app| window.focus(&s.file_focus[2], app));
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        };
        let choice = |cx: &mut gpui::VisualTestContext, expected: &str, caption: Msg| {
            #[cfg(debug_assertions)]
            {
                assert!(cx.debug_bounds("lookup-record-destination").is_some());
                assert!(cx.debug_bounds("lookup-record-destination-scope").is_some());
                cx.update(|window, app| {
                    let Phase::Bindings(form) = &studio.read(app).picker.as_ref().unwrap().phase
                    else {
                        panic!("expected mounted single Lookup binding");
                    };
                    let label = format!(
                        "{} · {{Same record · {expected}}} · {}",
                        locale.label(binding_label(form.entry.id, form.rows[0].field).unwrap()),
                        locale.label(caption)
                    );
                    let tree: serde_json::Value =
                        serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
                    assert!(
                        tree["nodes"].as_object().unwrap().values().any(|node| {
                            node["aria"]["role"] == "Button" && node["aria"]["label"] == label
                        }),
                        "actual exposed scope and stable ID: {label}"
                    );
                });
            }
            studio.read_with(cx, |s, _| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!()
                };
                let [row] = form.rows.as_slice() else {
                    panic!()
                };
                assert_eq!(
                    row.choices
                        .iter()
                        .map(|(id, _)| id.as_str())
                        .collect::<Vec<_>>(),
                    ["local", "out"]
                );
                assert!(row.new_local.is_none());
                assert_eq!(row.selected().unwrap().0.as_str(), expected);
                assert_eq!(row.selected_lookup_scope(), Some(locale.label(caption)));
            });
        };
        open(cx);
        choice(cx, "local", Msg::BindingLocal);
        cx.simulate_keystrokes("space");
        choice(cx, "out", Msg::BindingOutput);
        assert_eq!(snap(cx), initial);
        cx.simulate_keystrokes("escape");
        assert_eq!(snap(cx), initial);
        open(cx);
        cx.simulate_keystrokes("space");
        apply_saved_lookup_by_keyboard(&studio, cx);
        let after = snap(cx);
        assert_eq!(after.1, 1);
        let before: serde_json::Value = serde_json::from_slice(&initial.0).unwrap();
        let mut expected = before.clone();
        expected["revision"] = serde_json::json!(8);
        expected["body"][0]["outputs"]["record"] = serde_json::json!("out");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&after.0).unwrap(),
            expected
        );
        let OpenedWorkflow::Editable(reopened) = decode(&after.0).unwrap() else {
            panic!()
        };
        assert_eq!(reopened.to_bytes().unwrap(), after.0);
        cx.simulate_keystrokes("ctrl-z");
        let (undone, depth) = snap(cx);
        assert_eq!(depth, 0);
        let undone: serde_json::Value = serde_json::from_slice(&undone).unwrap();
        assert_eq!(undone["body"], before["body"]);
        open(cx);
        cx.simulate_keystrokes("space");
        studio.update(cx, |s, app| {
            let draft = s.document.editable_mut().unwrap();
            let selected = draft.selected.clone();
            draft
                .insert(&draft.target_after_selection(), &LOG, "temporary revision")
                .unwrap();
            draft.undo().unwrap();
            draft.selected = selected;
            app.notify();
        });
        let stale = snap(cx);
        apply_saved_lookup_by_keyboard(&studio, cx);
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::FormStale))
        );
        cx.simulate_keystrokes("escape");
        assert_eq!(snap(cx), stale);
    }
}
