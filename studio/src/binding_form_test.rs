use super::*;
use gpui::{TestAppContext, VisualTestContext};
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_runtime::simulation::{Plan, Problem};
use serde_json::{Value, json};

fn setup(cx: &mut TestAppContext) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|cx| {
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    (studio, cx)
}

/// For tests about the full form: Properties opens a plain value in its row,
/// and the dialog takes over the same staged field. Nothing else changes.
pub(in crate::studio) fn full_form(cx: &mut VisualTestContext) {
    cx.update(|w, app| {
        let studio = w.root::<Studio>().flatten().expect("Studio window");
        studio.update(app, |s, c| s.continue_inline_in_dialog(w, c));
    });
    cx.run_until_parked();
}

fn snapshot(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> (Vec<u8>, usize, Option<Id>) {
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        (
            d.workflow_bytes(),
            d.editor().undo_depth(),
            d.selected.clone(),
        )
    })
}

#[cfg(debug_assertions)]
#[gpui::test]
fn properties_scrollbar_reaches_compact_typed_fields_without_stealing_focus(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let settle = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
        });
        // TestApp has no platform frame pump. After the first layout, deliver
        // ordinary next-frame callbacks, then paint without another refresh.
        cx.update(|w, app| {
            w.simulate_next_frame(app);
        });
        cx.run_until_parked();
        cx.update(|w, app| {
            w.draw(app).clear(app);
        });
    };
    for (locale, dark) in [(Locale::En, false), (Locale::Vi, true)] {
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
        else {
            panic!("existing synthetic typed authoring fixture");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(size(px(352.), px(320.)));
        let (history, source, pin) = studio.update_in(cx, |s, w, c| {
            let mut d = Draft::new(workflow);
            d.selected = Some(Id::new("clean_label").unwrap());
            let history = d.editor().history_state();
            s.document = Document::Editable(Box::new(d));
            s.document_session = Rc::new(());
            s.locale = locale;
            s.apply_theme(dark, c);
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
            w.activate_window();
            c.notify();
            (
                history,
                s.file_focus[0].clone(),
                DraftPin::current(s).unwrap(),
            )
        });
        let before = snapshot(&studio, cx);
        settle(cx);
        let aperture = cx.debug_bounds("properties-scroll").unwrap();
        assert!(
            studio.read_with(cx, |s, _| s.binding_scroll.scroll.max_offset().y) > px(24.),
            "the compact typed form really has unshown content"
        );
        let track = cx
            .debug_bounds("properties-scrollbar-track")
            .expect("overflowing Properties offers its native pointer scrollbar");
        assert!(track.left() >= aperture.right() && track.right() <= px(352.));
        assert_eq!(track.top(), aperture.top());
        assert_eq!(track.bottom(), aperture.bottom());
        let field = cx.debug_bounds("file-edit-0").unwrap();
        assert!(field.right() <= aperture.right());

        cx.update(|w, app| {
            assert!(source.is_rendered(w));
            w.focus(&source, app);
        });
        settle(cx);
        let y = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| s.binding_scroll.scroll.offset().y)
        };
        let start = y(cx);
        let target = point(track.center().x, track.bottom() - px(2.));
        let report = |label: &str, cx: &mut VisualTestContext| {
            cx.update(|w, app| {
                let s = studio.read(app);
                eprintln!(
                    "Properties rail {locale:?} {label}: active={} any_focused={} source_rendered={} source_focused={} properties_focused={} shell_focused={} y={:?}",
                    w.is_window_active(),
                    w.focused(app).is_some(),
                    source.is_rendered(w),
                    source.is_focused(w),
                    s.panel_focus[Panel::Properties as usize].is_focused(w),
                    s.focus.is_focused(w),
                    s.binding_scroll.scroll.offset().y,
                );
                source.is_focused(w)
            })
        };
        assert!(
            report("before-down", cx),
            "source focus is real before clicking rail"
        );
        cx.simulate_mouse_down(target, MouseButton::Left, Default::default());
        report("after-down", cx);
        cx.simulate_mouse_up(target, MouseButton::Left, Default::default());
        report("after-up", cx);
        settle(cx);
        report("after-frame", cx);
        let end = y(cx);
        assert!(
            end < start - px(24.),
            "the real scrollbar track moves the canonical viewport"
        );
        cx.update(|w, _| assert!(source.is_focused(w), "scrolling does not focus the rail"));

        cx.simulate_click(
            point(track.center().x, track.top() + px(2.)),
            Default::default(),
        );
        settle(cx);
        assert!(
            y(cx) > end + px(24.),
            "the same track returns toward the start"
        );
        cx.update(|w, app| {
            assert!(source.is_focused(w));
            let s = studio.read(app);
            assert!(pin.matches(s));
            assert!(s.no_open_form() && s.property.is_none());
            assert_eq!(
                s.document.editable().unwrap().editor().history_state(),
                history
            );
        });
        assert_eq!(snapshot(&studio, cx), before);

        let thumb = point(track.center().x, track.top() + px(4.));
        let moved = point(track.center().x, track.center().y);
        assert!(y(cx) >= -px(1.), "the thumb has returned to the top");
        cx.simulate_mouse_down(thumb, MouseButton::Left, Default::default());
        cx.simulate_mouse_move(moved, Some(MouseButton::Left), Default::default());
        cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
        settle(cx);
        assert!(y(cx) < -px(24.), "the real thumb also drags");
        cx.simulate_click(
            point(track.center().x, track.top() + px(2.)),
            Default::default(),
        );
        settle(cx);
        assert!(y(cx) >= -px(1.));

        // Negative: a down received by the original thumb cannot carry
        // drag ownership across a byte/revision-identical document visit.
        cx.simulate_mouse_down(thumb, MouseButton::Left, Default::default());
        studio.update(cx, |s, c| {
            s.document_session = Rc::new(());
            c.notify();
        });
        settle(cx);
        assert!(!studio.read_with(cx, |s, _| pin.matches(s)));
        let held = y(cx);
        cx.simulate_mouse_move(moved, Some(MouseButton::Left), Default::default());
        cx.simulate_mouse_up(moved, MouseButton::Left, Default::default());
        settle(cx);
        assert_eq!(
            y(cx),
            held,
            "replacement visit cannot inherit the old thumb press"
        );
        assert_eq!(snapshot(&studio, cx), before);

        cx.simulate_resize(size(px(1320.), px(1024.)));
        settle(cx);
        assert!(
            cx.debug_bounds("properties-scroll").is_some(),
            "same actual panel"
        );
        assert!(
            studio.read_with(cx, |s, _| s.binding_scroll.scroll.max_offset().y) < px(1.),
            "the wide typed form now fits"
        );
        assert!(
            cx.debug_bounds("properties-scrollbar-track").is_none(),
            "no inert track"
        );
        assert_eq!(snapshot(&studio, cx), before);
    }
}

fn setup_insert_footer_witness(
    cx: &mut TestAppContext,
) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    // Same sample draft and geometry as setup, without the preferences TempDir.
    let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    (studio, cx)
}

fn open_live_insert_for_footer_witness(cx: &mut VisualTestContext, keys: &str) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
    cx.update(|w, app| {
        w.refresh();
        w.draw(app).clear(app);
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn add_after_live_insert_destination(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    action: &str,
    choices: &str,
    destination_id: &str,
) {
    let before = snapshot(studio, cx);
    let (back, cancel, add) = cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("expected the live Insert form for {action}");
        };
        assert_eq!((form.entry.id, form.entry.version), (action, 1));
        assert!(!form.editing());
        let destination = form.rows.last().unwrap();
        assert_eq!(destination.field.role, FieldRole::Output);
        assert!(destination.focus.is_rendered(w) && destination.focus.is_focused(w));
        (
            s.configuration_back_focus(w, app)
                .expect("rendered Back to results in live Insert"),
            picker.cancel.clone(),
            picker.submit.clone(),
        )
    });
    cx.simulate_keystrokes(choices);
    if action == "excel.read_file" {
        // This list opens when the key is let go, as a button does.
        let keystroke = gpui::Keystroke::parse("space").unwrap();
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("selecting the destination retains the Insert form");
        };
        assert_eq!(
            form.rows.last().unwrap().selected().unwrap().0.as_str(),
            destination_id
        );
    });
    // The way back stands in the head, before the first field.
    for (key, expected, name) in [
        ("tab", &cancel, "Cancel"),
        ("tab", &add, "Add"),
        ("tab", &back, "Back to results"),
        ("shift-tab", &add, "Add"),
    ] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            assert!(picker.cancel == cancel && picker.submit == add);
            assert!(
                expected.is_rendered(w) && expected.is_focused(w),
                "{action}: keyboard must reach the rendered {name}"
            );
        });
    }
    assert_eq!(snapshot(studio, cx), before);
    cx.simulate_keystrokes("enter");
}

#[gpui::test]
fn required_path_and_destination_reveal_the_actionable_control(cx: &mut TestAppContext) {
    let (studio, cx) = setup_insert_footer_witness(cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    let before = snapshot(&studio, cx);
    open_live_insert_for_footer_witness(cx, "a e x c e l . r e a d");
    // Past the way back in the head, to Add.
    cx.simulate_keystrokes("shift-tab shift-tab enter");
    let assert_row = |cx: &mut VisualTestContext, index: usize, control: usize, expected: &str| {
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("expected a binding form");
            };
            assert_eq!(picker.error, Some(expected));
            assert!(form.controls(app)[control].is_focused(w), "field {index}");
            let row = form.scroll.bounds_for_item(index + 1).unwrap();
            let offset = form.scroll.offset().y;
            assert!(row.top() + offset >= form.scroll.bounds().top());
            assert!(row.bottom() + offset <= form.scroll.bounds().bottom());
        });
        assert_eq!(snapshot(&studio, cx), before);
    };
    assert_row(cx, 0, 0, "Enter a file path.");
    cx.simulate_keystrokes("x enter");
    // The path row has a second control, its file dialog.
    assert_row(cx, 1, 2, "Enter a worksheet.");
    cx.simulate_keystrokes("s enter");
    assert_row(cx, 3, 4, "Choose where to keep the table.");
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("expected the existing Excel destination selector");
        };
        assert_eq!(form.rows[3].choices.len(), 1);
        assert_eq!(form.rows[3].choices[0].0.as_str(), "csv_rows");
        assert!(form.rows[3].new_local.is_none());
    });
    add_after_live_insert_destination(&studio, cx, "excel.read_file", "space", "csv_rows");
    let (wire, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    let document: Value = serde_json::from_slice(&wire).unwrap();
    let step = document["body"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["action"] == "excel.read_file")
        .unwrap();
    assert_eq!(step["inputs"]["path"]["value"]["value"], "x");
    assert_eq!(step["outputs"]["table"], "csv_rows");
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(snapshot(&studio, cx).1, 0);
}

#[gpui::test]
fn unavailable_destination_keeps_focus_on_a_rendered_control(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut doc: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    doc["variables"] = json!([]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!("expected editable workflow");
    };
    studio.update(cx, |s, cx| {
        s.locale = Locale::Vi;
        s.library_show_all = true;
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        cx.notify();
    });
    let before = snapshot(&studio, cx);
    // File Checksum and Read Text still require an existing writable Text
    // destination. Preserve the pre-existing focus-and-Cancel negative.
    for id in ["file.checksum", "file.read_text"] {
        cx.simulate_keystrokes("a");
        cx.simulate_input(id);
        cx.simulate_keystrokes("enter x enter");
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("expected File bindings for {id}");
            };
            assert_eq!(form.entry.id, id);
            assert!(form.rows.last().unwrap().new_local.is_none());
            assert_eq!(picker.error, Some("Chưa có mục dữ liệu cho văn bản"));
            let input = picker.phase.focus_handle(app);
            assert!(input.is_rendered(w) && input.is_focused(w));
        });
        cx.simulate_keystrokes("escape");
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        assert_eq!(snapshot(&studio, cx), before);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn compact_date_parse_reveals_unavailable_output_without_stealing_focus(cx: &mut TestAppContext) {
    use lensweft_editor::{EditorSession, WorkflowDocument, workflow::WorkflowDraft};

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, dark) in [(Locale::Vi, true), (Locale::En, false)] {
        // A Workflow Input of the exact Date type is not a writable destination.
        // Unlike CSV Insert, this form does not offer Create Local.
        let doc = WorkflowDocument::with_variables(
            Id::new("authoring_only").unwrap(),
            4,
            vec![],
            vec![Variable {
                id: Id::new("incoming_date").unwrap(),
                name: "Input date".into(),
                ty: Scalar::Date,
                scope: Scope::Input,
            }],
        )
        .unwrap();
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(size(px(352.), px(320.)));
        let (before, history, pin, caller) = studio.update_in(cx, |s, w, c| {
            s.document = Document::Editable(Box::new(Draft::new(WorkflowDraft::new(
                "Author Date destination",
                EditorSession::new(doc),
            ))));
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            let draft = s.document.editable().unwrap();
            (
                draft.workflow_bytes(),
                draft.editor().history_state(),
                DraftPin::current(s).unwrap(),
                s.search_trigger.clone(),
            )
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
            });
        };
        draw(cx);
        cx.simulate_keystrokes("a");
        cx.simulate_input("date.parse");
        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.simulate_input("2026-12-19");
        cx.simulate_keystrokes("tab");
        cx.simulate_input("yyyy-MM-dd");
        cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
        draw(cx);
        let submit = cx.update(|w, app| {
            let s = studio.read(app);
            let picker = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("actual Date Parse binding form");
            };
            assert_eq!(form.entry.id, "date.parse");
            assert!(picker.submit.is_focused(w) && picker.submit.is_rendered(w));
            assert_eq!(form.rows.len(), 4);
            assert!(form.rows[2].literal().is_none() && form.rows[2].selected().is_none());
            assert_eq!(form.rows[3].field.key, "date");
            assert_eq!(form.rows[3].field.ty, FieldType::Date);
            assert!(!form.rows[3].has_choices() && form.rows[3].new_local.is_none());
            assert_eq!(form.rows[3].field.role, FieldRole::Output);
            assert!(!form.rows[3].focus.is_rendered(w));
            picker.submit.clone()
        });
        let mut clipped = false;
        for h in [320., 288., 268., 244., 220.] {
            cx.simulate_resize(size(px(352.), px(h)));
            draw(cx);
            // Test fixture positions the scroll only. The actual public
            // Add control, not the harness, owns validation and reveal.
            studio.update(cx, |s, app| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!("same pending form")
                };
                form.scroll.set_offset(point(px(0.), px(0.)));
                app.notify();
            });
            draw(cx);
            clipped = studio.read_with(cx, |s, _| {
                let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                    panic!("same pending form")
                };
                let output = form.scroll.bounds_for_item(4).unwrap();
                output.bottom() + form.scroll.offset().y > form.scroll.bounds().bottom()
            });
            if clipped {
                break;
            }
        }
        assert!(clipped, "setup: real destination row is vertically clipped");
        cx.simulate_keystrokes("enter");
        draw(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            let picker = s.picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("the actual blocked form must remain open");
            };
            assert_eq!(
                picker.error,
                Some(locale.label(Msg::Source(
                    "No writable Date data item",
                    "Không có mục dữ liệu Date có thể ghi",
                )))
            );
            assert!(submit.is_focused(w) && submit.is_rendered(w));
            assert!(!form.rows[3].focus.is_rendered(w) && !form.rows[3].focus.is_focused(w));
            let row = form.scroll.bounds_for_item(4).unwrap();
            let mask = form.scroll.bounds();
            let offset = form.scroll.offset();
            assert_eq!(offset.x, px(0.));
            assert!(
                row.top() + offset.y >= mask.top() - px(1.)
                    && row.bottom() + offset.y <= mask.bottom() + px(1.),
                "the blocked Date Output explanation must come into view"
            );
            let draft = s.document.editable().unwrap();
            assert!(pin.matches(s));
            assert_eq!(draft.workflow_bytes(), before);
            assert_eq!(draft.editor().history_state(), history);
        });
        assert!(!cx.has_pending_prompt());
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.no_open_form() && caller.is_focused(w) && pin.matches(s));
            let d = s.document.editable().unwrap();
            assert_eq!(d.workflow_bytes(), before);
            assert_eq!(d.editor().history_state(), history);
        });
    }
}

fn list_without_writable_destination(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    locale: Locale,
) {
    let mut doc: Value = serde_json::from_slice(&snapshot(studio, cx).0).unwrap();
    doc["variables"] = json!([
        {"id": "input_rows", "name": "Upstream", "type": "DataTable", "scope": "input"},
        {"id": "wrong_type", "name": "Taken", "type": "Text", "scope": "local"}
    ]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!("expected editable authoring fixture");
    };
    studio.update_in(cx, |s, w, c| {
        s.locale = locale;
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        w.focus(&s.focus, c);
        c.notify();
    });
}

fn stage_list_create_local(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let before = snapshot(studio, cx);
    cx.simulate_keystrokes("a t e x t . s p l i t enter x tab y tab");
    cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("expected real Split bindings");
        };
        assert_eq!(form.entry.id, "text.split");
        assert_eq!(form.rows.len(), 3, "text, separator and parts");
        let output = &form.rows[2];
        assert_eq!(output.field.key, "parts");
        assert!(
            output.choices.is_empty(),
            "reject Input scope and wrong type"
        );
        assert_eq!(picker.error, None);
        let local = form.rows[2].active_local().unwrap();
        assert_eq!(local.declaration.ty, Scalar::List);
        assert_eq!(local.declaration.scope, Scope::Local);
        let focus = local.name.focus_handle(app);
        assert!(focus.is_rendered(w) && focus.is_focused(w));
        assert_eq!(
            local.name.read(app).value(),
            s.locale.label(Msg::Source("parts", "các phần"))
        );
    });
    assert_eq!(snapshot(studio, cx), before);
    cx.simulate_keystrokes("ctrl-a backspace");
}

#[gpui::test]
fn list_opt_in_local_destination_is_atomic_and_reopens(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    cx.simulate_accessibility_activation();
    for (locale, invalid_name) in [
        (Locale::En, "Give the result a name."),
        (Locale::Vi, "Hãy đặt tên cho kết quả."),
    ] {
        list_without_writable_destination(&studio, cx, locale);
        let before = snapshot(&studio, cx);
        stage_list_create_local(&studio, cx);
        let taken = locale.label(Msg::Source(
            "Another value has this name. Choose a different one.",
            "Đã có giá trị khác mang tên này. Hãy chọn tên khác.",
        ));
        for (keys, wrong) in [("enter", invalid_name), ("t a k e n enter", taken)] {
            cx.simulate_keystrokes(keys);
            assert_eq!(
                studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
                Some(wrong)
            );
            assert_eq!(snapshot(&studio, cx), before);
        }
        cx.simulate_keystrokes("escape");
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        assert_eq!(snapshot(&studio, cx), before);

        stage_list_create_local(&studio, cx);
        cx.simulate_keystrokes("r e s u l t enter");
        let (wire, undo_depth, _) = snapshot(&studio, cx);
        assert_eq!(undo_depth, before.1 + 1);
        let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
            panic!("saved wire must reopen in Editor");
        };
        assert_eq!(reopened.to_bytes().unwrap(), wire);
        assert_eq!(reopened.editor().undo_depth(), 0);
        let document = reopened.editor().document();
        let Node::Action {
            action: Action::Catalog(node),
            ..
        } = document
            .body()
            .iter()
            .find(|node| matches!(node, Node::Action { action, .. } if action.id() == "text.split"))
            .unwrap()
        else {
            panic!("expected saved Split action")
        };
        assert_eq!(
            node.bindings().inputs.len(),
            2,
            "do not fill optional defaults"
        );
        assert_eq!(node.bindings().inputs["text"], Input::Text("x".into()));
        let id = &node.bindings().outputs["parts"];
        let variable = document.variables().iter().find(|v| &v.id == id).unwrap();
        assert_eq!(
            (variable.name.as_str(), variable.ty, variable.scope),
            ("result", Scalar::List, Scope::Local)
        );
        assert_eq!(document.variables().len(), 3);

        cx.simulate_keystrokes("ctrl-z");
        let (undone, depth, _) = snapshot(&studio, cx);
        assert_eq!(depth, before.1);
        let before: Value = serde_json::from_slice(&before.0).unwrap();
        let undone: Value = serde_json::from_slice(&undone).unwrap();
        assert_eq!(undone["variables"], before["variables"]);
        assert_eq!(undone["body"], before["body"]);
    }
}

#[gpui::test]
fn list_staged_local_refuses_a_stale_insertion_without_a_declaration(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    cx.simulate_accessibility_activation();
    list_without_writable_destination(&studio, cx, Locale::En);
    stage_list_create_local(&studio, cx);
    cx.simulate_keystrokes("r e s u l t");
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        draft
            .insert(
                &draft.target_after_selection(),
                &LOG,
                "temporarily change revision",
            )
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
        c.notify();
    });
    let before = snapshot(&studio, cx);
    cx.simulate_keystrokes("enter");
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::En.label(Msg::FormStale))
    );
    cx.simulate_keystrokes("escape");
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    assert_eq!(snapshot(&studio, cx), before);
}

#[gpui::test]
fn validation_reveals_the_name_of_the_value_that_the_step_makes(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    cx.simulate_resize(size(px(352.), px(320.)));
    cx.simulate_accessibility_activation();
    let mut doc: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    doc["variables"] = json!([]);
    for (locale, message) in [
        (Locale::En, "Give the result a name."),
        (Locale::Vi, "Hãy đặt tên cho kết quả."),
    ] {
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
        else {
            panic!("expected editable workflow");
        };
        studio.update(cx, |s, cx| {
            s.locale = locale;
            s.document = Document::Editable(Box::new(Draft::new(workflow)));
            cx.notify();
        });
        let before = snapshot(&studio, cx);
        cx.simulate_keystrokes("a r e p l a c e enter x tab y tab z tab ctrl-a backspace enter");
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("expected Replace bindings");
            };
            let output = &form.rows[3];
            let name = output.active_local().unwrap().name.focus_handle(app);
            assert!(name.is_rendered(w) && name.is_focused(w));
            assert_eq!(picker.error, Some(message));
            let bounds = form.scroll.bounds_for_item(4).unwrap();
            let offset = form.scroll.offset().y;
            assert!(bounds.top() + offset >= form.scroll.bounds().top());
            assert!(bounds.bottom() + offset <= form.scroll.bounds().bottom());
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            let nodes = tree["nodes"].as_object().unwrap();
            let alert =
                |node: &Value| node["aria"]["role"] == "Alert" && node["aria"]["label"] == message;
            assert!(nodes.values().any(alert), "{message}");
        });
        assert_eq!(snapshot(&studio, cx), before);
        // Typing a name takes the reason away.
        cx.simulate_keystrokes("n");
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            let Phase::Bindings(form) = &picker.phase else {
                panic!("expected Replace bindings");
            };
            assert_eq!(picker.error, None);
            let name = form.rows[3].active_local().unwrap().name.focus_handle(app);
            assert!(name.is_rendered(w) && name.is_focused(w));
        });
        cx.simulate_keystrokes("escape");
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.no_open_form() && s.focus.is_focused(w));
        });
        assert_eq!(snapshot(&studio, cx), before);
    }
}

#[gpui::test]
fn missing_optional_field_noop_must_still_match_its_editor_target(cx: &mut TestAppContext) {
    let (studio, cx) = setup_insert_footer_witness(cx);
    open_live_insert_for_footer_witness(cx, "a r e a d");
    cx.simulate_keystrokes("x tab tab tab");
    add_after_live_insert_destination(&studio, cx, "file.read_text", "space", "file_result");
    let open_encoding = |cx: &mut VisualTestContext| {
        let focus = studio.read_with(cx, |s, _| s.file_focus[1].clone());
        cx.update(|w, app| w.focus(&focus, app));
        cx.simulate_keystrokes("enter");
        full_form(cx);
        studio.read_with(cx, |s, _| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("expected an encoding field");
            };
            assert_eq!(form.rows[0].field.key, "encoding");
        });
    };
    let before = snapshot(&studio, cx);
    open_encoding(cx);
    cx.simulate_keystrokes("enter");
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    assert_eq!(snapshot(&studio, cx), before);
    open_encoding(cx);
    studio.update(cx, |s, _| {
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        draft
            .insert(&draft.target_after_selection(), &LOG, "temporary")
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
    });
    let changed = snapshot(&studio, cx);
    assert_ne!(changed.0, before.0);
    assert_eq!(changed.2, before.2);
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().expect("must retain the stale form");
        assert_eq!(picker.error, Some("Workflow changed. Reopen the form."));
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), changed);
}

#[gpui::test]
fn text_forms_keep_wire_identity_and_do_not_enable_simulation(cx: &mut TestAppContext) {
    let (studio, cx) = setup_insert_footer_witness(cx);
    for (action, keys, output) in [
        ("text.replace", "a r e p l a c e enter", "text"),
        ("text.sanitize_filename", "a s a n i t i z e enter", "name"),
        ("text.trim", "a t r i m enter", "text"),
    ] {
        let original = snapshot(&studio, cx);
        open_live_insert_for_footer_witness(cx, keys.strip_suffix(" enter").unwrap());
        cx.simulate_keystrokes("x shift-enter y enter");
        assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
        assert_eq!(snapshot(&studio, cx), original);
        if action == "text.replace" {
            cx.simulate_keystrokes("x tab tab");
        }
        // Validation already focused the missing destination on the two
        // single-input forms. Replace first needed a Find literal.
        add_after_live_insert_destination(&studio, cx, action, "space", "file_result");
        cx.simulate_keystrokes("alt-3");
        let (bytes, depth, id) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        let index = doc["body"]
            .as_array()
            .unwrap()
            .iter()
            .position(|n| n["id"] == id.as_ref().unwrap().as_str())
            .unwrap();
        let step = &doc["body"][index];
        assert_eq!(step["action"], action);
        assert_eq!(step["version"], 1);
        let literal = |s: &str| json!({"kind":"literal","value":{"type":"Text","value":s}});
        let mut inputs = json!({"text":literal("x\ny")});
        if action == "text.replace" {
            inputs["from"] = literal("x");
            inputs["to"] = literal("");
        }
        assert_eq!(step["inputs"], inputs);
        assert_eq!(step["outputs"], json!({(output):"file_result"}));
        let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
            panic!()
        };
        let document = reopened.editor().document();
        let Err(problems) = Plan::validate_all(document, &crate::model::SAMPLE_MESSAGES) else {
            panic!("unexpected simulation plan for {action}")
        };
        assert!(matches!(problems.as_slice(),
            [Problem::Unsupported(node, name)] if Some(node) == id.as_ref() && *name == action));
        let mut missing = inputs.clone();
        missing
            .as_object_mut()
            .unwrap()
            .remove(if action == "text.replace" {
                "to"
            } else {
                "text"
            });
        for (key, value) in [
            ("version", json!(2)),
            ("inputs", missing),
            ("outputs", json!({(output): "file_exists"})),
        ] {
            let mut invalid = doc.clone();
            invalid["body"][index][key] = value;
            let wire = serde_json::to_vec(&invalid).unwrap();
            let OpenedWorkflow::ReadOnly(view) = decode(&wire).unwrap() else {
                panic!()
            };
            assert_eq!(view.original_bytes(), wire);
        }
        let focus = studio.read_with(cx, |s, _| s.file_focus[0].clone());
        cx.update(|w, app| w.focus(&focus, app));
        cx.simulate_keystrokes("enter ctrl-a z escape");
        cx.update(|w, _| assert!(focus.is_focused(w)));
        assert_eq!(snapshot(&studio, cx), (bytes, depth, id.clone()));
        cx.simulate_keystrokes("enter ctrl-a z enter");
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.editor().undo_depth(), 2);
            assert_eq!(d.selected, id);
            let Some(Node::Action {
                action: Action::Catalog(node),
                ..
            }) = d.selected_node()
            else {
                panic!()
            };
            assert_eq!(node.bindings().inputs["text"], Input::Text("z".into()));
            assert_eq!(node.bindings().outputs[output].as_str(), "file_result");
        });
        cx.simulate_keystrokes("alt-1 ctrl-z");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.document.editable().unwrap().document().body(),
                document.body()
            )
        });
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(snapshot(&studio, cx).1, 0);
        assert!(studio.read_with(cx, |s, _| !s.document.editable().unwrap().is_dirty()));
    }
}

fn setup_replace_focus_witness(
    cx: &mut TestAppContext,
) -> (Entity<Studio>, &mut VisualTestContext) {
    cx.update(|cx| {
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    // Same sample draft and window as setup, without a real preferences TempDir.
    let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
    crate::studio::step_shown::one_field_at_a_time::turn_on();
    cx.simulate_resize(size(px(1320.), px(820.)));
    (studio, cx)
}

fn stage_replace_at_add(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    fill_find: bool,
) -> (FocusHandle, FocusHandle) {
    cx.simulate_keystrokes("a r e p l a c e");
    cx.run_until_parked();
    cx.update(|w, app| {
        w.refresh();
        w.draw(app).clear(app);
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let (source, find, replacement, destination, back, cancel, add) = cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().expect("retain the current Picker");
        let Phase::Bindings(form) = &picker.phase else {
            panic!("Search must enter actual Replace bindings");
        };
        assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
        assert!(!form.editing());
        let [source, find, replacement, destination] = form.rows.as_slice() else {
            panic!("expected the exact Replace fields");
        };
        assert_eq!(
            [
                source.field.key,
                find.field.key,
                replacement.field.key,
                destination.field.key,
            ],
            ["text", "from", "to", "text"]
        );
        assert_eq!(destination.field.role, FieldRole::Output);
        (
            source.literal().unwrap().focus_handle(app),
            find.literal().unwrap().focus_handle(app),
            replacement.literal().unwrap().focus_handle(app),
            destination.focus.clone(),
            s.configuration_back_focus(w, app)
                .expect("painted Back to results in the current Replace Insert"),
            picker.cancel.clone(),
            picker.submit.clone(),
        )
    });
    for (keys, expected, control) in [
        (None, &source, "Source"),
        (Some("x tab"), &find, "Find"),
        (
            Some(if fill_find { "y tab" } else { "tab" }),
            &replacement,
            "Replace with",
        ),
        (Some("tab"), &destination, "Text destination"),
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
                expected.is_focused(w) && expected.is_rendered(w),
                "physical keyboard traversal must reach the rendered {control}"
            );
        });
    }
    studio.read_with(cx, |s, app| {
        let picker = s.picker.as_ref().unwrap();
        let Phase::Bindings(form) = &picker.phase else {
            panic!("keep the staged Replace form until Enter");
        };
        let [source, find, replacement, destination] = form.rows.as_slice() else {
            panic!("expected the same Replace fields");
        };
        assert_eq!(source.literal().unwrap().read(app).value(), "x");
        assert_eq!(
            find.literal().unwrap().read(app).value(),
            if fill_find { "y" } else { "" }
        );
        assert_eq!(replacement.literal().unwrap().read(app).value(), "");
        assert_eq!(destination.selected().unwrap().0.as_str(), "file_result");
        assert_eq!(picker.error, None);
    });
    (cancel, add)
}

#[gpui::test]
fn text_form_stale_target_is_atomic_even_after_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup_replace_focus_witness(cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    let (cancel, add) = stage_replace_at_add(&studio, cx, true);
    studio.update(cx, |s, cx| {
        let d = s.document.editable_mut().unwrap();
        d.insert(&d.target_after_selection(), &LOG, "temporary")
            .unwrap();
        d.undo().unwrap();
        cx.notify();
    });
    let before = snapshot(&studio, cx);
    cx.run_until_parked();
    cx.update(|w, app| {
        let s = studio.read(app);
        let picker = s.picker.as_ref().expect("retain the stale Replace form");
        assert!(picker.cancel == cancel && picker.submit == add);
        assert_ne!(
            picker.target.slot.revision,
            s.document.editable().unwrap().document().revision()
        );
        assert!(s.configuration_back_focus(w, app).is_none());
        assert!(add.is_rendered(w) && add.is_focused(w));
    });
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let picker = s.picker.as_ref().expect("Add must refuse without closing");
        assert!(picker.cancel == cancel && picker.submit == add);
        assert_eq!(picker.error, Some(Locale::En.label(Msg::FormStale)));
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), before);
}

#[gpui::test]
fn text_form_keeps_input_and_output_ids_separate(cx: &mut TestAppContext) {
    let (studio, cx) = setup_insert_footer_witness(cx);
    let mut doc: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    doc["variables"].as_array_mut().unwrap().extend([
        json!({"id":"src","name":"Result","scope":"input","type":"Text"}),
        json!({"id":"dest","name":"Result","scope":"output","type":"Text"}),
    ]);
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!()
    };
    studio.update(cx, |s, cx| {
        s.locale = Locale::Vi;
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        cx.notify();
    });
    cx.simulate_resize(size(px(640.), px(430.)));
    // The guarded Insert source chooser accepts keys only from an active window.
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    cx.update(|w, _| assert!(w.is_window_active()));
    // Follow the rendered tab order to the stable Sanitize result. Newly
    // authorable action families can add earlier stops and passive rows.
    cx.simulate_keystrokes("a");
    let (sanitize, tab_limit) = studio.read_with(cx, |s, app| {
        let picker = s.picker.as_ref().unwrap();
        assert!(picker.searching());
        let rows = picker.search_results(app);
        assert!(
            rows.iter().any(|entry| {
                (entry.id, entry.version) == ("text.sanitize_filename", 1) && entry.can_insert()
            }),
            "Sanitize v1 is an actual authorable result"
        );
        (
            picker.results[&("text.sanitize_filename", 1)].clone(),
            rows.len() + 8,
        )
    });
    for _ in 0..tab_limit {
        if cx.update(|w, _| sanitize.is_focused(w)) {
            break;
        }
        cx.simulate_keystrokes("tab");
    }
    let before = cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        assert!(sanitize.is_rendered(w) && sanitize.is_focused(w));
        let results = picker.search_results(app);
        let index = results
            .iter()
            .position(|entry| (entry.id, entry.version) == ("text.sanitize_filename", 1))
            .unwrap();
        let scroll = &picker.results_scroll;
        let slot = picker_list::result_slot(&results, index);
        let row = scroll.bounds_for_item(slot).unwrap();
        assert!(row.top() + scroll.offset().y >= scroll.bounds().top());
        assert!(row.bottom() + scroll.offset().y <= scroll.bounds().bottom());
        picker.result_focus(results[index - 1]).clone()
    });
    cx.simulate_keystrokes("shift-tab");
    cx.update(|w, _| assert!(before.is_rendered(w) && before.is_focused(w)));
    let replace = studio.read_with(cx, |s, _| {
        s.picker.as_ref().unwrap().results[&("text.replace", 1)].clone()
    });
    for _ in 0..tab_limit {
        if cx.update(|w, _| replace.is_focused(w)) {
            break;
        }
        cx.simulate_keystrokes("tab");
    }
    cx.update(|w, _| assert!(replace.is_rendered(w) && replace.is_focused(w)));
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
            panic!("the keyboard must enter the Replace binding form");
        };
        assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
    });
    cx.simulate_keystrokes("tab space tab space tab x tab tab tab tab");
    add_after_live_insert_destination(&studio, cx, "text.replace", "space space", "dest");
    studio.read_with(cx, |s, _| {
        let d = s.document.editable().unwrap();
        let Some(Node::Action {
            action: Action::Catalog(node),
            ..
        }) = d.selected_node()
        else {
            panic!()
        };
        assert_eq!(
            node.bindings().inputs["text"],
            Input::Variable(Id::new("src").unwrap())
        );
        assert_eq!(node.bindings().inputs["from"], Input::Text("x".into()));
        assert_eq!(node.bindings().inputs["to"], Input::Text(String::new()));
        assert_eq!(node.bindings().outputs["text"].as_str(), "dest");
        assert_eq!(d.editor().undo_depth(), 1);
    });
}

#[gpui::test]
fn text_validation_reveals_the_exact_input_and_preserves_an_empty_replacement(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup_replace_focus_witness(cx);
    cx.simulate_resize(size(px(640.), px(430.)));
    let original = snapshot(&studio, cx);
    for keys in [
        "a s a n i t i z e enter",
        "a t r i m enter",
        "a r e p l a c e enter",
    ] {
        cx.simulate_keystrokes(keys);
        cx.simulate_input(" ");
        cx.simulate_keystrokes("enter");
        cx.update(|w, app| {
            let picker = studio.read(app).picker.as_ref().unwrap();
            assert_eq!(picker.error, Some(required(TextField::Source, Locale::En)));
            assert!(picker.phase.focus_handle(app).is_focused(w));
        });
        assert_eq!(snapshot(&studio, cx), original);
        cx.simulate_keystrokes("escape");
    }
    let (cancel, add) = stage_replace_at_add(&studio, cx, false);
    cx.simulate_keystrokes("enter");
    assert_eq!(snapshot(&studio, cx), original);
    cx.update(|w, app| {
        let picker = studio.read(app).picker.as_ref().unwrap();
        assert!(picker.cancel == cancel && picker.submit == add);
        let Phase::Bindings(form) = &picker.phase else {
            panic!()
        };
        assert_eq!(picker.error, Some(required(TextField::Find, Locale::En)));
        assert!(form.controls(app)[1].is_focused(w));
    });
    cx.simulate_input(" ");
    cx.simulate_keystrokes("enter");
    let (wire, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, 1);
    let doc: Value = serde_json::from_slice(&wire).unwrap();
    let step = doc["body"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["action"] == "text.replace")
        .unwrap();
    assert_eq!(step["inputs"]["from"]["value"]["value"], " ");
    assert_eq!(step["inputs"]["to"]["value"]["value"], "");
}

#[gpui::test]
fn inactive_text_repair_and_group_edit_keep_the_node_and_one_undo(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let bytes = include_bytes!("../samples/repair-text.lwflow");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("repair.lwflow");
    std::fs::write(&path, bytes).unwrap();
    cx.simulate_keystrokes("ctrl-o");
    cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
    cx.run_until_parked();
    studio.update(cx, |s, _| s.locale = Locale::Vi);
    let open_find = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("ctrl-alt-f5 down");
        // GPUI activates the focused test button on key up.
        let keystroke = gpui::Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
        cx.run_until_parked();
    };
    cx.simulate_keystrokes("alt-3");
    open_find(cx);
    let before = snapshot(&studio, cx);
    assert_eq!(before.1, 0);
    assert_eq!(before.2.as_ref().unwrap().as_str(), "clean_label");
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some(required(TextField::Find, Locale::Vi))
        );
    });
    cx.simulate_keystrokes("a escape");
    assert_eq!(snapshot(&studio, cx), before);
    open_find(cx);
    cx.simulate_keystrokes("x enter");
    let single = snapshot(&studio, cx);
    assert_eq!(single.1, 1);
    let inputs = |bytes: &[u8]| {
        serde_json::from_slice::<Value>(bytes).unwrap()["body"][0]["else"][0]["inputs"].clone()
    };
    assert_eq!(inputs(&single.0)["from"]["value"]["value"], "x");
    assert_eq!(inputs(&single.0)["text"]["value"]["value"], "");
    let focus = studio.read_with(cx, |s, _| s.properties_menu.clone());
    studio.update_in(cx, |s, w, c| s.focus_all_fields(w, c));
    cx.simulate_keystrokes("enter z tab ctrl-a y tab b tab space tab tab enter");
    let (updated, depth, selected) = snapshot(&studio, cx);
    assert_eq!((depth, selected), (2, before.2));
    let values = inputs(&updated);
    for (key, value) in [("text", "z"), ("from", "y"), ("to", "b")] {
        assert_eq!(values[key]["value"]["value"], value);
    }
    let step = &serde_json::from_slice::<Value>(&updated).unwrap()["body"][0]["else"][0];
    assert_eq!(step["outputs"]["text"], "clean");
    cx.update(|w, _| assert!(focus.is_focused(w)));
    // The menu, its first entry, and Apply.
    cx.simulate_keystrokes("enter enter enter");
    assert_eq!(snapshot(&studio, cx).1, 2, "unchanged Apply");
    cx.simulate_keystrokes("alt-1 ctrl-z");
    assert_eq!(inputs(&snapshot(&studio, cx).0), inputs(&single.0));
    cx.simulate_keystrokes("ctrl-z");
    assert_eq!(snapshot(&studio, cx).1, 0);
    assert!(studio.read_with(cx, |s, _| !s.document.editable().unwrap().is_dirty()));
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[cfg(debug_assertions)]
#[gpui::test]
fn the_menu_of_the_step_comes_into_view_and_cancel_goes_back_to_it(cx: &mut TestAppContext) {
    fn fits(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
        inner.size.height > px(0.)
            && inner.top() >= outer.top() - px(0.5)
            && inner.bottom() <= outer.bottom() + px(0.5)
            && inner.left() >= outer.left() - px(0.5)
            && inner.right() <= outer.right() + px(0.5)
    }

    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, dark, viewport, compact) in [
        (Locale::En, false, size(px(1280.), px(800.)), false),
        (Locale::Vi, true, size(px(352.), px(320.)), true),
    ] {
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
        else {
            panic!("existing admitted Text Replace fixture")
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(viewport);
        let (pin, first, menu, history) = studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("clean_label").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            (
                DraftPin::current(s).unwrap(),
                s.file_focus[0].clone(),
                s.properties_menu.clone(),
                s.document.editable().unwrap().editor().history_state(),
            )
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        let frame = |cx: &mut VisualTestContext| {
            draw(cx);
            cx.update(|w, c| w.simulate_next_frame(c));
            draw(cx);
        };
        draw(cx);
        if cx.debug_bounds("file-edit-3").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            draw(cx);
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            frame(cx);
        }
        let original = snapshot(&studio, cx);
        let aperture = cx
            .debug_bounds("properties-scroll")
            .expect("normal Properties viewport");
        let field = cx.debug_bounds("file-edit-0").expect("the first field");
        if compact {
            // Deterministic starting scroll only. Real Tab below is the only
            // operation that may bring the button into view after this setup.
            studio.update(cx, |s, c| {
                let scroll = &s.binding_scroll.scroll;
                let offset = scroll.offset();
                let delta = aperture.top() + px(3.) - field.top();
                scroll.set_offset(point(
                    offset.x,
                    (offset.y + delta).clamp(-scroll.max_offset().y, px(0.)),
                ));
                c.notify();
            });
        }
        cx.update(|w, c| {
            assert!(first.is_rendered(w));
            w.focus(&first, c);
        });
        frame(cx);
        let aperture = cx.debug_bounds("properties-scroll").unwrap();
        let output_rect = cx.debug_bounds("file-edit-0").unwrap();
        let offset = studio.read_with(cx, |s, _| s.binding_scroll.scroll.offset());
        assert!(
            fits(aperture, output_rect),
            "setup: preceding focus is actually visible"
        );
        // The menu of the step stands in the head, which does not scroll.
        back_to(cx, &menu);
        frame(cx);
        let aperture = cx.debug_bounds("properties-head").unwrap();
        let bulk = cx.debug_bounds("properties-menu").unwrap();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(menu.is_rendered(w) && menu.is_focused(w));
            assert!(s.no_open_form() && pin.matches(s));
            let after = s.binding_scroll.scroll.offset();
            eprintln!("STEP_MENU_FOCUS {locale:?} {viewport:?}: clip={aperture:?} control={bulk:?} offset={offset:?}->{after:?}");
            if !compact {
                assert_eq!(after, offset);
            }
        });
        assert!(
            fits(aperture, bulk),
            "Tab leaves the button clipped in Properties"
        );

        cx.simulate_keystrokes("enter");
        frame(cx);
        cx.simulate_keystrokes("enter");
        frame(cx);
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.rows.len(), 4, "actual typed all-fields BindingForm");
            assert_eq!(form.entry.id, "text.replace");
            assert!(s.property.is_none());
        });
        cx.simulate_keystrokes("escape");
        frame(cx);
        let aperture = cx.debug_bounds("properties-head").unwrap();
        let bulk = cx.debug_bounds("properties-menu").unwrap();
        cx.update(|w, c| {
            let s = studio.read(c);
            assert!(s.no_open_form() && menu.is_focused(w) && menu.is_rendered(w));
            assert!(pin.matches(s));
            assert_eq!(
                s.document.editable().unwrap().editor().history_state(),
                history
            );
        });
        assert!(
            fits(aperture, bulk),
            "Cancel restores the same visible existing control"
        );
        assert_eq!(snapshot(&studio, cx), original);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn long_authored_log_can_be_edited_from_compact_properties_without_losing_its_message(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    let stored = (1..=24)
        .map(|line| format!("Recorded field {line:02}"))
        .collect::<Vec<_>>()
        .join("\r\n");
    let target = Id::new("masked").unwrap();
    for (locale, dark, viewport) in [
        (Locale::En, false, size(px(1280.), px(800.))),
        (Locale::Vi, true, size(px(352.), px(320.))),
    ] {
        let mut fixture: Value =
            serde_json::from_slice(include_bytes!("../samples/repair-log.lwflow")).unwrap();
        fixture["body"][0]["else"][0]["inputs"]["message"]["value"]["value"] = json!(&stored);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("existing exact authored Log path");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_accessibility_activation();
        cx.simulate_resize(viewport);
        let (trigger, history) = studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(target.clone());
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            (
                s.message_focus.clone(),
                s.document.editable().unwrap().editor().history_state(),
            )
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
            });
        };
        let frame = |cx: &mut VisualTestContext| {
            draw(cx);
            cx.update(|w, c| w.simulate_next_frame(c));
            draw(cx);
        };
        draw(cx);
        if cx.debug_bounds("edit-message").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            draw(cx);
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            frame(cx);
        }
        let before = snapshot(&studio, cx);
        let edit_button = |cx: &mut VisualTestContext| {
            let clip = cx.debug_bounds("properties-scroll").unwrap();
            let control = cx.debug_bounds("edit-message").unwrap();
            assert!(
                control.size.height > px(0.)
                    && control.top() >= clip.top()
                    && control.bottom() <= clip.bottom()
                    && control.left() >= clip.left()
                    && control.right() <= clip.right(),
                "long authored Log hides its only Edit message control: {locale:?} {clip:?} {control:?}"
            );
            control
        };
        cx.update(|w, app| {
            let state = studio.read(app);
            assert!(trigger.is_rendered(w));
            assert!(state.show_panel(Panel::Properties, w));
            assert_eq!(state.binding_scroll.scroll.offset(), point(px(0.), px(0.)));
            assert_eq!(
                state
                    .document
                    .editable()
                    .unwrap()
                    .message_target()
                    .unwrap()
                    .1,
                &stored
            );
        });
        let control = edit_button(cx);
        cx.simulate_click(control.center(), Default::default());
        frame(cx);
        let check_editor = |cx: &mut VisualTestContext| {
            cx.update(|w, app| {
                let state = studio.read(app);
                let edit = state.property.as_ref().expect("actual inline Log editor");
                assert!(edit.json.is_none() && edit.file_info.is_none());
                let draft = state.document.editable().unwrap();
                assert_eq!(draft.selected.as_ref(), Some(&target));
                assert!(edit.target == draft.message_target().unwrap().0);
                let text = edit.input.read(app);
                assert_eq!(text.value(), &stored);
                assert!(text.focus_handle(app).is_focused(w));
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(
                    tree["nodes"].as_object().unwrap().values().any(|node| {
                        node["aria"]["role"] == "TextInput"
                            && node["aria"]["label"] == locale.label(Msg::MessageRequired)
                    }),
                    "existing inline Log input must announce its required label in {locale:?}"
                );
            });
        };
        check_editor(cx);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("discard this edit");
        cx.simulate_keystrokes("escape");
        frame(cx);
        assert_eq!(snapshot(&studio, cx), before);
        // The first line of the text opens the same editor as the middle of it.
        let clip = cx.debug_bounds("properties-scroll").unwrap();
        let message = cx.debug_bounds("edit-message").unwrap();
        if message.top() + px(6.) >= clip.bottom() {
            cx.simulate_event(gpui::ScrollEvent {
                position: clip.center(),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), clip.center().y - message.top())),
                ..Default::default()
            });
            frame(cx);
        }
        let message = cx.debug_bounds("edit-message").unwrap();
        let at = message.origin + point(px(10.), px(6.));
        assert!(clip.contains(&at), "{clip:?} {message:?}");
        cx.simulate_click(at, Default::default());
        frame(cx);
        check_editor(cx);
        cx.simulate_keystrokes("escape");
        frame(cx);
        assert_eq!(snapshot(&studio, cx), before);
        cx.update(|w, app| {
            let state = studio.read(app);
            assert!(state.property.is_none() && trigger.is_focused(w));
            assert_eq!(
                state.document.editable().unwrap().editor().history_state(),
                history
            );
        });
        edit_button(cx);
        cx.simulate_keystrokes("enter");
        frame(cx);
        check_editor(cx);
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Reviewed");
        cx.simulate_keystrokes("shift-enter");
        cx.simulate_input("Keep this line");
        cx.simulate_keystrokes("enter");
        frame(cx);
        cx.update(|w, app| {
            let state = studio.read(app);
            let draft = state.document.editable().unwrap();
            assert!(state.property.is_none() && trigger.is_focused(w));
            assert_eq!(draft.selected.as_ref(), Some(&target));
            assert_eq!(
                draft.message_target().unwrap().1,
                "Reviewed\nKeep this line"
            );
            assert_eq!(draft.editor().undo_depth(), before.1 + 1);
        });
        cx.simulate_keystrokes("ctrl-z");
        frame(cx);
        studio.read_with(cx, |state, _| {
            let draft = state.document.editable().unwrap();
            assert!(state.property.is_none() && !draft.is_dirty());
            assert_eq!(draft.selected.as_ref(), Some(&target));
            assert_eq!(draft.message_target().unwrap().1, &stored);
            assert_eq!(draft.editor().undo_depth(), before.1);
        });
    }
}

#[test]
fn stored_binding_labels_keep_direction_and_scope_in_both_languages() {
    use lensweft_editor::Scalar;

    let found = lensweft_catalog::resolve("text.trim", Some(1)).unwrap();
    let lensweft_catalog::Kind::Action(action) = &found.kind else {
        panic!("expected Text action");
    };
    let input = action
        .fields
        .iter()
        .find(|f| f.key == "text" && f.role == FieldRole::Input)
        .unwrap();
    let output = action
        .fields
        .iter()
        .find(|f| f.key == "text" && f.role == FieldRole::Output)
        .unwrap();
    let variable = |scope, ty| Variable {
        id: Id::new("sample_binding").unwrap(),
        name: "Synthetic".into(),
        ty,
        scope,
    };
    for (locale, from, local, out) in [
        (
            Locale::En,
            "From workflow input",
            "In this workflow",
            "Saves to a workflow result",
        ),
        (
            Locale::Vi,
            "Từ đầu vào quy trình",
            "Trong quy trình này",
            "Lưu vào kết quả của quy trình",
        ),
    ] {
        assert_eq!(
            binding_relationship(&variable(Scope::Input, Scalar::Text), input, locale),
            Some(from)
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Local, Scalar::Text), output, locale),
            Some(local)
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Output, Scalar::Text), output, locale),
            Some(out)
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Local, Scalar::Text), input, locale),
            None
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Input, Scalar::Text), output, locale),
            None
        );
        assert_eq!(
            binding_relationship(&variable(Scope::Input, Scalar::Boolean), input, locale),
            None
        );
    }
}

#[test]
fn same_key_output_never_inherits_input_literal() {
    let found = lensweft_catalog::resolve("text.trim", Some(1)).unwrap();
    let lensweft_catalog::Kind::Action(action) = &found.kind else {
        panic!("expected Text action");
    };
    let field = |role| {
        action
            .fields
            .iter()
            .find(|f| f.key == "text" && f.role == role)
            .unwrap()
    };
    let mut bindings = Bindings::default();
    bindings
        .inputs
        .insert("text".into(), Input::Text("  synthetic  ".into()));
    let names = name_counts(&[]);
    assert_eq!(
        binding_display(field(FieldRole::Input), &bindings, &[], &names, Locale::En),
        ("  synthetic  ".into(), None)
    );
    assert_eq!(
        binding_display(field(FieldRole::Output), &bindings, &[], &names, Locale::En),
        ("Not set".into(), None)
    );
    bindings
        .outputs
        .insert("text".into(), Id::new("missing_target").unwrap());
    assert_eq!(
        binding_display(field(FieldRole::Output), &bindings, &[], &names, Locale::En),
        ("Data item not found".into(), None)
    );
}

#[gpui::test]
fn author_text_without_predeclared_destination_and_undo_one_edit(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    crate::studio::step_shown::one_field_at_a_time::with_ready_results();
    let mut original: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    original["variables"] = json!([]);
    let OpenedWorkflow::Editable(workflow) =
        decode(&serde_json::to_vec(&original).unwrap()).unwrap()
    else {
        panic!()
    };
    studio.update(cx, |s, cx| {
        s.document = Document::Editable(Box::new(Draft::new(workflow)));
        cx.notify();
    });
    cx.simulate_resize(size(px(640.), px(430.)));
    let before = snapshot(&studio, cx);
    cx.simulate_keystrokes("a t r i m enter x tab z escape");
    assert_eq!(snapshot(&studio, cx), before);
    cx.simulate_keystrokes("a t r i m enter x tab ctrl-a backspace enter");
    assert_eq!(snapshot(&studio, cx), before);
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    cx.simulate_input("Clean result");
    cx.simulate_keystrokes("enter");
    let (bytes, undo_depth, selected) = snapshot(&studio, cx);
    assert_eq!(undo_depth, 1);
    let OpenedWorkflow::Editable(workflow) = decode(&bytes).unwrap() else {
        panic!()
    };
    let doc = workflow.editor().document();
    let [variable] = doc.variables() else {
        panic!()
    };
    assert_eq!(variable.name, "Clean result");
    assert_eq!(variable.ty, lensweft_editor::Scalar::Text);
    assert_eq!(variable.scope, lensweft_editor::Scope::Local);
    assert!(doc.body().iter().any(|node| {
        matches!(node, Node::Action { id, action: Action::Catalog(action) }
            if Some(id) == selected.as_ref() && action.bindings().outputs["text"] == variable.id)
    }));
    cx.simulate_keystrokes("ctrl-z");
    let (bytes, undo_depth, _) = snapshot(&studio, cx);
    assert_eq!(undo_depth, 0);
    let undone: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(undone["variables"], original["variables"]);
    assert_eq!(undone["body"], original["body"]);
}

#[gpui::test]
fn ea01_text_modes_apply_only_the_active_binding_and_restore_the_exact_id(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let mut doc: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    doc["variables"].as_array_mut().unwrap().extend([
        json!({"id":"ea_a","name":"Same","scope":"input","type":"Text"}),
        json!({"id":"ea_b","name":"Same","scope":"input","type":"Text"}),
        json!({"id":"ea_d","name":"Same","scope":"output","type":"Text"}),
    ]);
    doc["body"].as_array_mut().unwrap().push(json!({
        "kind":"action", "id":"ea_step", "action":"text.trim", "version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":" 0001 "}}},
        "outputs":{"text":"ea_d"}
    }));
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!("fixture must remain editable")
    };
    studio.update(cx, |s, cx| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("ea_step").unwrap());
        s.document = Document::Editable(Box::new(draft));
        cx.notify();
    });
    // The support disclosure ignores input to an inactive window.
    cx.update(|w, _| w.activate_window());
    cx.simulate_keystrokes("alt-3");
    let click = |cx: &mut VisualTestContext, selector: &'static str| {
        cx.run_until_parked();
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        cx.simulate_click(bounds.center(), Default::default());
        cx.run_until_parked();
    };
    let active = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            let Some(Node::Action {
                action: Action::Catalog(node),
                ..
            }) = d.selected_node()
            else {
                panic!("expected selected Trim")
            };
            assert_eq!(node.bindings().outputs["text"].as_str(), "ea_d");
            node.bindings().inputs["text"].clone()
        })
    };
    let open = |cx: &mut VisualTestContext| {
        click(cx, "file-edit-0");
        full_form(cx);
    };
    let mode = |cx: &mut VisualTestContext| click(cx, "ea-text-mode-0");
    let select = |cx: &mut VisualTestContext| click(cx, "ea-text-variable-0");
    let before = snapshot(&studio, cx);
    for locale in [Locale::En, Locale::Vi] {
        studio.update(cx, |s, cx| {
            s.locale = locale;
            cx.notify();
        });
        cx.run_until_parked();
        // What the action does is behind the menu of the step.
        let head = cx.debug_bounds("properties-head").unwrap();
        let toggle = cx.debug_bounds("properties-menu").unwrap();
        assert!(head.contains(&toggle.center()), "{toggle:?} {head:?}");
        crate::studio::step_menu::test_presses::choose(cx, "step.about");
        for selector in [
            "ea-support-action",
            "ea-support-step",
            "ea-support-effect",
            "ea-support-run",
        ] {
            assert!(cx.debug_bounds(selector).is_some(), "{selector}");
        }
        click(cx, "step-details-close");
        assert!(cx.debug_bounds("step-details").is_none());
    }

    open(cx);
    mode(cx);
    click(cx, "commit-insert");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "unselected Variable is invalid"
    );
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    select(cx);
    select(cx);
    mode(cx);
    mode(cx);
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), before);

    open(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(" 0017 ");
    mode(cx);
    select(cx);
    select(cx);
    mode(cx);
    click(cx, "commit-insert");
    assert_eq!(active(cx), Input::Text(" 0017 ".into()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);

    open(cx);
    mode(cx);
    select(cx);
    select(cx);
    mode(cx);
    mode(cx);
    click(cx, "commit-insert");
    assert_eq!(active(cx), Input::Variable(Id::new("ea_b").unwrap()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 2);

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ea01.lwflow");
    studio.update(cx, |s, _| {
        s.document.editable_mut().unwrap().save_as(&path).unwrap()
    });
    let wire: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let step = wire["body"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "ea_step")
        .unwrap();
    assert_eq!(step["outputs"]["text"], "ea_d");
    assert_eq!(step["inputs"]["text"]["id"], "ea_b");
    assert!(matches!(
        decode(&std::fs::read(&path).unwrap()).unwrap(),
        OpenedWorkflow::Editable(_)
    ));

    cx.simulate_keystrokes("alt-1 ctrl-z");
    assert_eq!(active(cx), Input::Text(" 0017 ".into()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);

    cx.simulate_keystrokes("alt-3");
    open(cx);
    mode(cx);
    select(cx);
    studio.update(cx, |s, cx| {
        let draft = s.document.editable_mut().unwrap();
        draft
            .insert(&draft.target_after_selection(), &LOG, "temporary")
            .unwrap();
        draft.undo().unwrap();
        cx.notify();
    });
    let stale = snapshot(&studio, cx);
    click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error.is_some()));
    assert_eq!(
        snapshot(&studio, cx),
        stale,
        "stale target cannot write the active draft"
    );
    click(cx, "cancel-insert");
    assert_eq!(snapshot(&studio, cx), stale);
}

fn dv21_trim_fixture(studio: &Entity<Studio>, cx: &mut VisualTestContext) -> Value {
    let mut wire: Value = serde_json::from_slice(&snapshot(studio, cx).0).unwrap();
    wire["revision"] = json!(1);
    wire["layout"] = json!({"positions": {}});
    wire["variables"] = json!([
        {"id":"source_a","name":"Same text","scope":"input","type":"Text"},
        {"id":"source_b","name":"Same text","scope":"input","type":"Text"},
        {"id":"trimmed","name":"Same text","scope":"output","type":"Text"},
    ]);
    wire["body"] = json!([{
        "kind":"action", "id":"trim", "action":"text.trim", "version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"  0007  "}}},
        "outputs":{"text":"trimmed"}
    }]);
    wire
}

fn dv21_open_trim(cx: &mut VisualTestContext, path: &std::path::Path) {
    cx.simulate_keystrokes("ctrl-o");
    assert!(cx.did_prompt_for_paths(), "open via the Studio command");
    cx.simulate_path_prompt_response(|_| Some(vec![path.to_owned()]));
    cx.run_until_parked();
    cx.simulate_keystrokes("alt-3 home");
    cx.simulate_keystrokes("alt-3");
    cx.run_until_parked();
    if cx.debug_bounds("properties-scroll").is_none() {
        cx.simulate_keystrokes("ctrl-k");
        cx.simulate_input("view.inspector");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("properties-scroll").is_some());
}

fn dv21_save_as(cx: &mut VisualTestContext, path: &std::path::Path) -> Value {
    cx.simulate_keystrokes("ctrl-shift-s");
    assert!(cx.did_prompt_for_new_path(), "save via the Studio command");
    cx.simulate_new_path_selection(|_| Some(path.to_owned()));
    cx.run_until_parked();
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn dv21_click(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
    // These tests cover the full form, which takes over a field from its row.
    full_form(cx);
}

fn dv21_check_focus(
    studio: &Entity<Studio>,
    cx: &mut VisualTestContext,
    expected: impl FnOnce(&Studio, &App) -> FocusHandle,
) {
    cx.update(|window, app| {
        let focus = expected(studio.read(app), app);
        assert!(focus.is_rendered(window), "keyboard control is rendered");
        assert!(
            focus.is_focused(window),
            "keyboard focus stays on the expected control"
        );
    });
}

/// A few steps back with the regular Tab order, the head is that near.
fn back_to(cx: &mut VisualTestContext, wanted: &FocusHandle) {
    for _ in 0..4 {
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
        if cx.update(|w, _| wanted.is_focused(w)) {
            return;
        }
    }
    panic!("Shift+Tab does not come back to it");
}

fn dv21_form(s: &Studio) -> &BindingForm {
    let Phase::Bindings(form) = &s.picker.as_ref().expect("Properties open").phase else {
        panic!("expected typed Properties");
    };
    form
}

#[cfg(debug_assertions)]
#[gpui::test]
fn shared_text_picker_keeps_controls_results_and_previews_reachable(app: &mut TestAppContext) {
    let (studio, cx) = setup(app);
    cx.simulate_accessibility_activation();
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
    };
    let assert_visible = |cx: &mut VisualTestContext, selector: &'static str| {
        let body = cx.debug_bounds("r4-config-fields-aperture").unwrap();
        let control = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector}"));
        let apply = cx.debug_bounds("commit-insert").unwrap();
        assert!(
            control.top() >= body.top()
                && control.bottom() <= body.bottom()
                && control.bottom() <= apply.top(),
            "{selector}: control {control:?}, body {body:?}, Apply {apply:?}"
        );
    };

    for (action, width, height) in [("text.trim", 640., 640.), ("text.replace", 1440., 900.)] {
        cx.simulate_resize(size(px(width), px(height)));
        let mut wire = dv21_trim_fixture(&studio, cx);
        wire["variables"][0]["name"] = json!("Customer label");
        wire["variables"][1]["name"] = json!("Customer label from international orders");
        wire["variables"][2]["name"] = json!("Clean label");
        wire["variables"].as_array_mut().unwrap().extend([
            json!({"id":"left","name":"Left","scope":"output","type":"Text"}),
            json!({"id":"right","name":"Right","scope":"output","type":"Text"}),
        ]);
        let steps = wire["body"].as_array_mut().unwrap();
        for (id, output) in [("first", "left"), ("second", "right")] {
            let mut step = steps[0].clone();
            step["id"] = json!(id);
            step["action"] = json!(action);
            step["outputs"]["text"] = json!(output);
            if action == "text.replace" {
                step["inputs"]["from"] =
                    json!({"kind":"literal","value":{"type":"Text","value":"0007"}});
                step["inputs"]["to"] =
                    json!({"kind":"literal","value":{"type":"Text","value":"done"}});
            }
            steps.push(step);
        }
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("editable Text batch");
        };
        studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.select_view(View::Steps);
            s.locale = Locale::En;
            s.apply_theme(action == "text.replace", c);
            s.replace_document(Document::Editable(Box::new(draft)), "Text batch", w, c);
            w.activate_window();
        });
        let show_properties = |cx: &mut VisualTestContext, show| {
            studio.update_in(cx, |s, w, c| {
                if s.show_panel(Panel::Properties, w) != show {
                    s.toggle_panel(Panel::Properties, w, c);
                }
            });
            settle(cx);
        };
        show_properties(cx, width >= 900.);
        dv21_click(cx, "steps-title-second");
        show_properties(cx, width >= 900.);
        let first_step = cx.debug_bounds("steps-title-first").unwrap().center();
        cx.simulate_click(
            first_step,
            gpui::Modifiers {
                control: true,
                ..Default::default()
            },
        );
        show_properties(cx, true);
        let before = snapshot(&studio, cx);

        dv21_click(cx, "shared-field-0");
        dv21_click(cx, "ea-text-mode-0");
        cx.simulate_keystrokes("tab tab");
        dv21_check_focus(&studio, cx, |s, app| {
            dv21_form(s)
                .destination_filter
                .as_ref()
                .unwrap()
                .input
                .focus_handle(app)
        });
        if action == "text.trim" {
            cx.simulate_keystrokes("alt-down");
        } else {
            cx.simulate_input("label");
        }
        settle(cx);
        assert_visible(cx, "ea-text-variable-0");
        assert_visible(cx, "binding-source-match-trimmed");
        assert_visible(cx, "shared-preview-1");

        if action == "text.replace" {
            cx.simulate_resize(size(px(640.), px(320.)));
            settle(cx);
            let apply = cx.debug_bounds("commit-insert").unwrap();
            let cancel = cx.debug_bounds("cancel-insert").unwrap();
            assert_visible(cx, "shared-text-search");
            let rail = cx
                .debug_bounds("shared-field-scrollbar")
                .expect("short form has a scroll bar");
            let body = cx.debug_bounds("r4-config-fields-aperture").unwrap();
            assert!(rail.bottom() <= apply.top() && apply.bottom() <= px(320.));
            cx.simulate_event(gpui::ScrollEvent {
                position: body.center(),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-1000.))),
                ..Default::default()
            });
            settle(cx);
            assert_visible(cx, "shared-preview-1");
            assert_eq!(cx.debug_bounds("commit-insert"), Some(apply));
            assert_eq!(cx.debug_bounds("cancel-insert"), Some(cancel));
            cx.simulate_keystrokes("tab tab tab");
            settle(cx);
            assert_visible(cx, "binding-source-match-trimmed");
            cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
            settle(cx);
            assert_visible(cx, "shared-text-search");
            cx.simulate_resize(size(px(width), px(height)));
            settle(cx);
        }
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("clean");
        settle(cx);
        dv21_mode_copy(cx, "1 match. Select a Text source to stage it.");
        assert_visible(cx, "binding-source-match-trimmed");
        assert_visible(cx, "shared-preview-1");
        dv21_click(cx, "binding-source-match-trimmed");
        settle(cx);
        assert_eq!(
            snapshot(&studio, cx),
            before,
            "search and staging leave the workflow alone"
        );
        dv21_click(cx, "commit-insert");
        let after = snapshot(&studio, cx);
        assert_eq!(after.1, before.1 + 1);
        let applied: Value = serde_json::from_slice(&after.0).unwrap();
        for node in &applied["body"].as_array().unwrap()[1..] {
            assert_eq!(node["inputs"]["text"]["id"], "trimmed");
        }
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        let undone = snapshot(&studio, cx);
        let restored: Value = serde_json::from_slice(&undone.0).unwrap();
        assert_eq!(undone.1, before.1);
        assert_eq!(restored["body"], wire["body"]);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn shared_text_picker_keyboard_stages_compact_replace_source(app: &mut TestAppContext) {
    let (studio, cx) = setup(app);
    cx.simulate_accessibility_activation();
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.simulate_next_frame(c);
                w.refresh();
                w.draw(c).clear(c);
            });
        }
    };
    cx.simulate_resize(size(px(1440.), px(900.)));
    let mut wire = dv21_trim_fixture(&studio, cx);
    wire["variables"][0]["name"] = json!("Customer label");
    wire["variables"][1]["name"] = json!("Customer label from international orders");
    wire["variables"][2]["name"] = json!("Clean label");
    wire["variables"].as_array_mut().unwrap().extend([
        json!({"id":"left","name":"Left","scope":"output","type":"Text"}),
        json!({"id":"right","name":"Right","scope":"output","type":"Text"}),
    ]);
    let steps = wire["body"].as_array_mut().unwrap();
    for (id, output) in [("first", "left"), ("second", "right")] {
        let mut step = steps[0].clone();
        step["id"] = json!(id);
        step["action"] = json!("text.replace");
        step["outputs"]["text"] = json!(output);
        step["inputs"]["from"] = json!({"kind":"literal","value":{"type":"Text","value":"0007"}});
        step["inputs"]["to"] = json!({"kind":"literal","value":{"type":"Text","value":"done"}});
        steps.push(step);
    }
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("editable Text batch");
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(workflow);
        draft.select_view(View::Steps);
        s.locale = Locale::En;
        s.apply_theme(true, c);
        s.replace_document(
            Document::Editable(Box::new(draft)),
            "Text keyboard batch",
            w,
            c,
        );
        w.activate_window();
    });
    let show_properties = |cx: &mut VisualTestContext| {
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
        });
        settle(cx);
    };
    show_properties(cx);
    dv21_click(cx, "steps-title-second");
    show_properties(cx);
    let first_step = cx.debug_bounds("steps-title-first").unwrap().center();
    cx.simulate_click(
        first_step,
        gpui::Modifiers {
            control: true,
            ..Default::default()
        },
    );
    show_properties(cx);
    let before = snapshot(&studio, cx);
    dv21_click(cx, "shared-field-0");
    dv21_click(cx, "ea-text-mode-0");
    cx.simulate_keystrokes("tab tab");
    dv21_check_focus(&studio, cx, |s, app| {
        dv21_form(s)
            .destination_filter
            .as_ref()
            .unwrap()
            .input
            .focus_handle(app)
    });
    cx.simulate_resize(size(px(640.), px(320.)));
    settle(cx);
    let assert_search_visible = |cx: &mut VisualTestContext| {
        let aperture = cx.debug_bounds("r4-config-fields-aperture").unwrap();
        let search = cx.debug_bounds("shared-text-search").unwrap();
        assert!(
            search.top() >= aperture.top() && search.bottom() <= aperture.bottom(),
            "Text search must stay inside the compact aperture: search={search:?}, aperture={aperture:?}"
        );
    };
    assert_search_visible(cx);
    cx.simulate_input("label");
    settle(cx);
    assert_search_visible(cx);
    let initial_search = cx.debug_bounds("shared-text-search").unwrap();
    let body = cx.debug_bounds("r4-config-fields-aperture").unwrap();
    cx.simulate_event(gpui::ScrollEvent {
        position: body.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-1000.))),
        ..Default::default()
    });
    settle(cx);
    assert!(cx.debug_bounds("shared-text-search").unwrap().top() < initial_search.top());
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("clean");
    settle(cx);
    let assert_result_in_aperture = |cx: &mut VisualTestContext| {
        let aperture = cx.debug_bounds("r4-config-fields-aperture").unwrap();
        let result = cx.debug_bounds("binding-source-match-trimmed").unwrap();
        assert!(
            result.top() >= aperture.top() && result.bottom() <= aperture.bottom(),
            "Text result must remain inside the compact aperture: result={result:?}, aperture={aperture:?}"
        );
    };
    assert_search_visible(cx);
    assert_result_in_aperture(cx);
    let trimmed_focus = studio.read_with(cx, |s, app| {
        let form = dv21_form(s);
        let filter = form.destination_filter.as_ref().unwrap();
        let index = form.rows[0]
            .choices
            .iter()
            .position(|(id, _)| id.as_str() == "trimmed")
            .unwrap();
        let _ = app;
        filter.result_focus[index].clone()
    });
    cx.simulate_keystrokes("tab");
    settle(cx);
    dv21_check_focus(&studio, cx, |_, _| trimmed_focus.clone());
    assert_search_visible(cx);
    assert_result_in_aperture(cx);
    cx.simulate_keystrokes("enter");
    settle(cx);
    studio.read_with(cx, |s, _| {
        let form = dv21_form(s);
        assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "trimmed");
    });
    assert_search_visible(cx);
    assert_result_in_aperture(cx);
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "keyboard staging is non-mutating"
    );
}

fn dv21_mode_copy(cx: &mut VisualTestContext, text: &str) {
    cx.update(|window, _| {
        let tree: Value = serde_json::from_str(&window.debug_a11y_tree_json().unwrap()).unwrap();
        assert!(
            tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["label"]
                    .as_str()
                    .is_some_and(|copy| copy.ends_with(text))
            }),
            "missing exact localized control suffix: {text}"
        );
    });
}

fn dv21_apply_staged_trim_variable(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    dv21_check_focus(studio, cx, |s, _| {
        let row = &dv21_form(s).rows[0];
        assert_eq!(row.selected().unwrap().0.as_str(), "source_b");
        row.variable_focus().unwrap().clone()
    });
    cx.simulate_keystrokes("tab");
    dv21_check_focus(studio, cx, |s, app| {
        let filter = dv21_form(s).destination_filter.as_ref().unwrap();
        assert!(filter.target == SavedFilterTarget::TrimSource);
        assert!(filter.input.read(app).value().is_empty());
        filter.input.focus_handle(app)
    });
    cx.simulate_keystrokes("tab");
    dv21_check_focus(studio, cx, |s, _| s.picker.as_ref().unwrap().cancel.clone());
    cx.simulate_keystrokes("tab");
    dv21_check_focus(studio, cx, |s, _| s.picker.as_ref().unwrap().submit.clone());
    cx.simulate_keystrokes("enter");
}

fn dv21_trim_roundtrip(cx: &mut TestAppContext, locale: Locale) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    studio.update(cx, |s, cx| {
        s.locale = locale;
        cx.notify();
    });
    let dir = tempfile::tempdir().unwrap();
    let seed = dir.path().join("seed.lwflow");
    let value = dir.path().join("value.lwflow");
    let variable = dir.path().join("variable.lwflow");
    let original = dv21_trim_fixture(&studio, cx);
    let seed_bytes = serde_json::to_vec(&original).unwrap();
    std::fs::write(&seed, &seed_bytes).unwrap();
    dv21_open_trim(cx, &seed);
    let check_stored = |cx: &mut VisualTestContext,
                        expected: &Input,
                        expected_path: &std::path::Path,
                        undo: usize| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(
                draft.path(),
                Some(expected_path.canonicalize().unwrap().as_path())
            );
            assert_eq!(draft.editor().undo_depth(), undo);
            let Some(Node::Action {
                id,
                action: Action::Catalog(node),
            }) = draft.selected_node()
            else {
                panic!("select reopened Trim in Steps");
            };
            assert_eq!(id.as_str(), "trim");
            assert_eq!(&node.bindings().inputs["text"], expected);
            assert_eq!(node.bindings().outputs["text"].as_str(), "trimmed");
        });
    };

    dv21_click(cx, "file-edit-0");
    dv21_mode_copy(cx, locale.label(Msg::EaModeValue));
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("  0017  ");
    cx.simulate_keystrokes("tab space tab");
    dv21_check_focus(&studio, cx, |s, _| {
        dv21_form(s).rows[0].variable_focus().unwrap().clone()
    });
    dv21_mode_copy(cx, locale.label(Msg::EaModeVariable));
    cx.simulate_keystrokes("space space shift-tab space shift-tab");
    dv21_check_focus(&studio, cx, |s, app| {
        dv21_form(s).rows[0].literal().unwrap().focus_handle(app)
    });
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            "  0017  "
        );
    });
    cx.simulate_keystrokes("tab space tab");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            dv21_form(s).rows[0].selected().unwrap().0.as_str(),
            "source_b"
        );
    });
    cx.simulate_keystrokes("shift-tab space tab tab enter");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());

    let expected_value = Input::Text("  0017  ".into());
    let value_wire = dv21_save_as(cx, &value);
    let mut expected_wire = original.clone();
    expected_wire["revision"] = json!(2);
    expected_wire["body"][0]["inputs"]["text"]["value"]["value"] = json!("  0017  ");
    assert_eq!(
        value_wire, expected_wire,
        "only committed Text Value is serialized"
    );
    dv21_open_trim(cx, &seed);
    check_stored(cx, &Input::Text("  0007  ".into()), &seed, 0);
    dv21_open_trim(cx, &value);
    check_stored(cx, &expected_value, &value, 0);

    dv21_click(cx, "file-edit-0");
    dv21_mode_copy(cx, locale.label(Msg::EaModeValue));
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            "  0017  "
        );
    });
    cx.simulate_keystrokes("tab space tab space space escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    check_stored(cx, &expected_value, &value, 0);

    let apply_variable = |cx: &mut VisualTestContext| {
        dv21_click(cx, "file-edit-0");
        cx.simulate_keystrokes("tab space tab space space");
        dv21_apply_staged_trim_variable(&studio, cx);
        dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    };
    let expected_variable = Input::Variable(Id::new("source_b").unwrap());
    apply_variable(cx);
    check_stored(cx, &expected_variable, &value, 1);
    cx.simulate_keystrokes("ctrl-z");
    check_stored(cx, &expected_value, &value, 0);
    apply_variable(cx);
    let variable_wire = dv21_save_as(cx, &variable);
    expected_wire["body"][0]["inputs"]["text"] = json!({"kind":"variable","id":"source_b"});
    // Edit, Undo and edit again each advance the revision.
    expected_wire["revision"] = json!(5);
    assert_eq!(
        variable_wire, expected_wire,
        "staged literal cannot leak into the saved Variable"
    );
    dv21_open_trim(cx, &value);
    check_stored(cx, &expected_value, &value, 0);
    dv21_open_trim(cx, &variable);
    check_stored(cx, &expected_variable, &variable, 0);
    dv21_click(cx, "file-edit-0");
    dv21_mode_copy(cx, locale.label(Msg::EaModeVariable));
    dv21_mode_copy(cx, "source_b}");
    cx.simulate_keystrokes("escape");
    assert_eq!(std::fs::read(&seed).unwrap(), seed_bytes);
    assert_eq!(
        serde_json::from_slice::<Value>(&std::fs::read(&value).unwrap()).unwrap(),
        value_wire
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn properties_recovers_a_truncated_bound_declaration_without_disclosing_literals(
    cx: &mut TestAppContext,
) {
    use std::time::Duration;

    const NAME: &str = "Incoming customer text declaration for invoice reconciliation";
    const LITERAL: &str = "not declaration metadata";
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (width, height, locale, dark) in [
        (1280., 800., Locale::En, false),
        (1440., 900., Locale::Vi, true),
        (352., 320., Locale::Vi, true),
    ] {
        let mut fixture: Value =
            serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
        fixture["variables"].as_array_mut().unwrap().extend([
            json!({"id":"source_a","name":NAME,"scope":"input","type":"Text"}),
            json!({"id":"source_b","name":NAME,"scope":"input","type":"Text"}),
        ]);
        let mut bound = fixture["body"][0]["else"][0].clone();
        bound["inputs"]["text"] = json!({"kind":"variable","id":"source_b"});
        bound["inputs"]["from"]["value"]["value"] = json!("replace this");
        let mut literal = bound.clone();
        literal["id"] = json!("literal_step");
        literal["inputs"]["text"] =
            json!({"kind":"literal","value":{"type":"Text","value":LITERAL}});
        fixture["body"] = json!([bound, literal]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&fixture).unwrap()).unwrap()
        else {
            panic!("exact admitted Text Replace references and literals");
        };
        let (studio, cx) = cx.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_accessibility_activation();
        cx.simulate_resize(size(px(width), px(height)));
        let (wire, history, input) = studio.update_in(cx, |s, w, c| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("clean_label").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            s.locale = locale;
            s.apply_theme(dark, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            let d = s.document.editable().unwrap();
            (
                d.workflow_bytes(),
                d.editor().history_state(),
                s.file_focus[0].clone(),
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
        if cx.debug_bounds("file-edit-0").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            draw(cx);
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            draw(cx);
        }
        // The R4 step header can push the field below a short aperture.
        let scroll = cx.debug_bounds("properties-scroll").unwrap();
        let field = cx.debug_bounds("file-edit-0").unwrap();
        if field.bottom() > scroll.bottom() {
            cx.simulate_event(gpui::ScrollEvent {
                position: scroll.center(),
                delta: gpui::ScrollDelta::Pixels(gpui::point(
                    px(0.),
                    scroll.bottom() - field.bottom() - px(2.),
                )),
                ..Default::default()
            });
        }
        draw(cx);
        let paint = cx
            .debug_bounds("file-edit-0")
            .expect("actual authored Source field");
        let viewport = cx.update(|w, _| w.viewport_size());
        assert!(paint.left() >= px(0.) && paint.right() <= viewport.width);
        assert!(
            paint.top() >= px(0.) && paint.bottom() <= viewport.height,
            "{paint:?} outside {viewport:?}"
        );
        // Past the leading R4 variable glyph, on the caption itself.
        let position = gpui::point(paint.left() + px(48.), paint.center().y);
        let accessible = |cx: &mut VisualTestContext, role: &str, label: &str| {
            cx.update(|w, _| {
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                tree["nodes"]
                    .as_object()
                    .unwrap()
                    .values()
                    .any(|node| node["aria"]["role"] == role && node["aria"]["label"] == label)
            })
        };
        let expected = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let Node::Action { action, .. } = draft.selected_node().unwrap() else {
                panic!("selected the authored step");
            };
            let entry = binding_entry(action).unwrap();
            let label = form_label(entry, entry.fields().next().unwrap(), locale);
            let scope = locale.label(Msg::BindingFromInput);
            let kind = locale.label(Msg::Source("Text", "Văn bản"));
            format!("{label} · {{{NAME} · source_b}} · {kind} · {scope}")
        });
        assert!(
            accessible(cx, "Button", &expected),
            "existing exact binding identity"
        );
        cx.update(|w, c| {
            assert!(input.is_rendered(w));
            w.focus(&input, c);
        });
        draw(cx);
        cx.simulate_mouse_move(position, None, Default::default());
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(600));
        draw(cx);
        let tip = cx
            .debug_bounds("properties-binding-tip")
            .expect("truncated bound declaration has a real full-name tooltip");
        assert!(tip.left() >= px(0.) && tip.right() <= viewport.width);
        assert!(tip.top() >= px(0.) && tip.bottom() <= viewport.height);
        assert!(
            tip.size.height > px(28.),
            "full authorized metadata wraps: {tip:?}"
        );
        assert!(accessible(cx, "Tooltip", &expected));
        cx.update(|w, c| {
            assert!(input.is_focused(w));
            let draft = studio.read(c).document.editable().unwrap();
            assert_eq!(draft.workflow_bytes(), wire);
            assert_eq!(draft.editor().history_state(), history);
        });

        // Real existing edit/cancel path must still use this same control.
        cx.simulate_keystrokes("enter");
        draw(cx);
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.rows.len(), 1);
            assert_eq!(form.rows[0].field.key, "text");
            assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "source_b");
        });
        assert!(cx.debug_bounds("properties-binding-tip").is_none());
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.update(|w, c| {
            assert!(studio.read(c).no_open_form() && input.is_focused(w));
        });

        // Replace only the selected field's owner while its tooltip is open.
        // This is a fault-injected selection change, not a shortcut or edit.
        cx.simulate_mouse_move(gpui::point(px(1.), px(1.)), None, Default::default());
        draw(cx);
        cx.simulate_mouse_move(position, None, Default::default());
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(600));
        draw(cx);
        assert!(cx.debug_bounds("properties-binding-tip").is_some());
        studio.update(cx, |s, c| {
            s.document.editable_mut().unwrap().selected = Some(Id::new("literal_step").unwrap());
            c.notify();
        });
        draw(cx);
        assert!(cx.debug_bounds("properties-binding-tip").is_none());
        let current = cx
            .debug_bounds("file-edit-0")
            .expect("live literal field at the same slot");
        cx.simulate_mouse_move(
            gpui::point(current.left() + px(48.), current.center().y),
            None,
            Default::default(),
        );
        draw(cx);
        cx.executor().advance_clock(Duration::from_millis(600));
        draw(cx);
        assert!(
            cx.debug_bounds("properties-binding-tip").is_none(),
            "literal text is not a declaration tooltip"
        );
        studio.read_with(cx, |s, _| {
            let d = s.document.editable().unwrap();
            assert_eq!(d.selected.as_ref().unwrap().as_str(), "literal_step");
            assert_eq!(d.workflow_bytes(), wire);
            assert_eq!(d.editor().history_state(), history);
        });
    }
}

#[gpui::test]
fn dv21_trim_value_and_variable_save_reopen_keyboard_en(cx: &mut TestAppContext) {
    dv21_trim_roundtrip(cx, Locale::En);
}

#[gpui::test]
fn dv21_trim_value_and_variable_save_reopen_keyboard_vi(cx: &mut TestAppContext) {
    dv21_trim_roundtrip(cx, Locale::Vi);
}

#[gpui::test]
fn dv21_trim_absent_variable_refuses_with_binding_target_unchanged(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    let original = dv21_trim_fixture(&studio, cx);
    let tmp = tempfile::tempdir().unwrap();
    let seed = tmp.path().join("seed.lwflow");
    std::fs::write(&seed, serde_json::to_vec(&original).unwrap()).unwrap();
    for replace in [true, false] {
        dv21_open_trim(cx, &seed);
        dv21_click(cx, "file-edit-0");
        cx.simulate_keystrokes("tab space tab space space");
        let mut current = original.clone();
        if replace {
            current["variables"][1]["id"] = json!("source_c");
        }
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&current).unwrap()).unwrap()
        else {
            panic!("valid test-only replacement");
        };
        // Studio has no public in-modal variable removal. Simulate a changed
        // variable inventory without changing the workflow/revision/node guard.
        studio.update(cx, |s, cx| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("trim").unwrap());
            let form = dv21_form(s);
            assert!(draft.binding_target() == form.edit);
            assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "source_b");
            assert_eq!(draft.document().variables()[1].name, "Same text");
            assert_eq!(
                draft
                    .document()
                    .variables()
                    .iter()
                    .any(|v| v.id.as_str() == "source_b"),
                !replace
            );
            s.document = Document::Editable(Box::new(draft));
            cx.notify();
        });
        let before = snapshot(&studio, cx);
        dv21_apply_staged_trim_variable(&studio, cx);
        if replace {
            assert_eq!(
                snapshot(&studio, cx),
                before,
                "no rename-by-display-name or literal fallback"
            );
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.picker.as_ref().unwrap().error,
                    Some(s.locale.label(Msg::FormStale))
                );
                assert_eq!(
                    dv21_form(s).rows[0].selected().unwrap().0.as_str(),
                    "source_b"
                );
            });
            cx.simulate_keystrokes("escape");
            dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
            assert_eq!(snapshot(&studio, cx), before);
        } else {
            studio.read_with(cx, |s, _| {
                assert!(s.no_open_form(), "same-ID control must apply");
                let draft = s.document.editable().unwrap();
                let Some(Node::Action {
                    action: Action::Catalog(node),
                    ..
                }) = draft.selected_node()
                else {
                    panic!("expected Trim");
                };
                assert_eq!(
                    node.bindings().inputs["text"],
                    Input::Variable(Id::new("source_b").unwrap())
                );
                assert_eq!(node.bindings().outputs["text"].as_str(), "trimmed");
                assert_eq!(draft.editor().undo_depth(), before.1 + 1);
            });
        }
    }
}

fn sanitize_single_fixture(studio: &Entity<Studio>, cx: &mut VisualTestContext) {
    let mut doc: Value = serde_json::from_slice(&snapshot(studio, cx).0).unwrap();
    doc["variables"] = json!([
        {"id":"source_a","name":"Same","type":"Text","scope":"input"},
        {"id":"source_b","name":"Same","type":"Text","scope":"input"},
        {"id":"not_input","name":"Same","type":"Text","scope":"local"},
        {"id":"wrong_type","name":"Same","type":"Boolean","scope":"input"},
        {"id":"result","name":"Same","type":"Text","scope":"output"}
    ]);
    doc["body"] = json!([{
        "kind":"action","id":"sanitize","action":"text.sanitize_filename","version":1,
        "inputs":{"text":{"kind":"literal","value":{"type":"Text","value":"  original/0007  "}}},
        "outputs":{"name":"result"}
    }]);
    doc["layout"] = json!({"positions":{}});
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&doc).unwrap()).unwrap()
    else {
        panic!("expected editable Sanitize fixture");
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("sanitize").unwrap());
        s.document = Document::Editable(Box::new(draft));
        s.locale = Locale::Vi;
        w.focus(&s.focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("alt-3");
}

#[gpui::test]
fn r6_sanitize_single_keeps_typed_mode_drafts_and_commits_one_field(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    sanitize_single_fixture(&studio, cx);
    let before = snapshot(&studio, cx);
    let open = |cx: &mut VisualTestContext| dv21_click(cx, "file-edit-0");
    let mode = |cx: &mut VisualTestContext| dv21_click(cx, "ea-text-mode-0");
    let variable = |cx: &mut VisualTestContext| dv21_click(cx, "ea-text-variable-0");
    let apply = |cx: &mut VisualTestContext| dv21_click(cx, "commit-insert");
    let binding = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let Node::Action {
                action: Action::Catalog(node),
                ..
            } = draft.selected_node().unwrap()
            else {
                panic!("expected Sanitize action");
            };
            assert_eq!(node.bindings().outputs["name"].as_str(), "result");
            node.bindings().inputs["text"].clone()
        })
    };
    for selector in ["ea-support-effect", "ea-support-run"] {
        assert!(
            cx.debug_bounds(selector).is_none(),
            "EA01 disclosures unchanged"
        );
    }
    open(cx);
    dv21_mode_copy(cx, Locale::Vi.label(Msg::EaModeValue));
    cx.simulate_keystrokes("ctrl-a backspace");
    cx.simulate_input("   ");
    apply(cx);
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::Vi.label(Msg::SourceRequired))
    );
    assert_eq!(snapshot(&studio, cx), before);
    cx.simulate_keystrokes("ctrl-a");
    let literal = "  cafe\u{301}/Đơn/0007  ";
    cx.simulate_input(literal);
    mode(cx);
    dv21_mode_copy(cx, Locale::Vi.label(Msg::EaModeVariable));
    studio.read_with(cx, |s, _| {
        let [row] = dv21_form(s).rows.as_slice() else {
            panic!("exact Single source");
        };
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["source_a", "source_b"]
        );
        assert!(row.selected().is_none() && row.literal().is_none());
    });
    apply(cx);
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "unselected Variable must not fall back to Value"
    );
    variable(cx);
    variable(cx);
    mode(cx);
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            literal
        );
    });
    mode(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            dv21_form(s).rows[0].selected().unwrap().0.as_str(),
            "source_b"
        );
    });
    cx.simulate_keystrokes("escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    assert_eq!(snapshot(&studio, cx), before);

    open(cx);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input(literal);
    mode(cx);
    variable(cx);
    variable(cx);
    mode(cx);
    apply(cx);
    assert_eq!(binding(cx), Input::Text(literal.into()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());

    open(cx);
    mode(cx);
    variable(cx);
    variable(cx);
    apply(cx);
    assert_eq!(binding(cx), Input::Variable(Id::new("source_b").unwrap()));
    let (wire, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 2);
    let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
        panic!("typed authored workflow wire must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), wire);
    assert_eq!(reopened.editor().undo_depth(), 0);
    open(cx);
    studio.read_with(cx, |s, _| {
        assert_eq!(
            dv21_form(s).rows[0].selected().unwrap().0.as_str(),
            "source_b"
        );
    });
    cx.simulate_keystrokes("escape ctrl-z");
    assert_eq!(binding(cx), Input::Text(literal.into()));
    assert_eq!(snapshot(&studio, cx).1, before.1 + 1);
}

#[gpui::test]
fn r6_sanitize_does_not_extend_other_modes_or_apply_stale_source(cx: &mut TestAppContext) {
    let (studio, cx) = setup(cx);
    sanitize_single_fixture(&studio, cx);
    let before = snapshot(&studio, cx);
    for (selector, rows) in [("file-edit-1", 1), ("step.all-fields", 2)] {
        if selector == "step.all-fields" {
            crate::studio::step_menu::test_presses::choose(cx, selector);
        } else {
            dv21_click(cx, selector);
        }
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.rows.len(), rows);
            assert!(form.rows.iter().all(|row| row.text_modes.is_none()));
        });
        cx.simulate_keystrokes("escape");
        assert_eq!(snapshot(&studio, cx), before);
    }
    studio.update_in(cx, |s, w, c| w.focus(&s.focus, c));
    cx.simulate_keystrokes("a");
    cx.simulate_input("text.sanitize_filename");
    cx.simulate_keystrokes("enter");
    studio.read_with(cx, |s, _| {
        let form = dv21_form(s);
        assert_eq!(form.entry.id, "text.sanitize_filename");
        assert!(!form.editing());
        assert!(form.rows.iter().all(|row| row.text_modes.is_none()));
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), before);

    dv21_click(cx, "file-edit-0");
    dv21_click(cx, "ea-text-mode-0");
    dv21_click(cx, "ea-text-variable-0");
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        draft
            .insert(
                &draft.target_after_selection(),
                &LOG,
                "change revision only",
            )
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
        c.notify();
    });
    let stale = snapshot(&studio, cx);
    dv21_click(cx, "commit-insert");
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::Vi.label(Msg::FormStale))
    );
    assert_eq!(snapshot(&studio, cx), stale);
    cx.simulate_keystrokes("escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    assert_eq!(snapshot(&studio, cx), stale);
}

#[gpui::test]
fn r6_split_single_source_reopens_stable_id_and_preserves_delimiter_and_parts(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let mut wire: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    wire["variables"] = json!([
        {"id":"source_a","name":"Lines","type":"Text","scope":"input"},
        {"id":"source_b","name":"Lines","type":"Text","scope":"input"},
        {"id":"wrong_scope","name":"Lines","type":"Text","scope":"local"},
        {"id":"parts","name":"Parts","type":"List","scope":"output"}
    ]);
    wire["body"] = json!([{
        "kind":"action","id":"split","action":"text.split","version":1,
        "inputs":{
            "text":{"kind":"variable","id":"source_b"},
            "delimiter":{"kind":"literal","value":{"type":"Text","value":" / "}}
        },
        "outputs":{"parts":"parts"}
    }]);
    wire["layout"] = json!({"positions":{}});
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("expected editable Split fixture");
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("split").unwrap());
        s.document = Document::Editable(Box::new(draft));
        s.locale = Locale::En;
        w.focus(&s.focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("alt-3");
    let before = snapshot(&studio, cx);
    for selector in ["file-edit-1", "file-edit-2", "step.all-fields"] {
        if selector == "step.all-fields" {
            crate::studio::step_menu::test_presses::choose(cx, selector);
        } else {
            dv21_click(cx, selector);
        }
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            if selector == "file-edit-1" {
                let [row] = form.rows.as_slice() else {
                    panic!("expected one saved delimiter row");
                };
                assert_eq!(
                    (&row.field.role, row.field.key),
                    (&FieldRole::Input, "delimiter")
                );
                assert!(
                    row.text_modes.is_some(),
                    "existing delimiter owns its independent drafts"
                );
            } else {
                assert!(form.rows.iter().all(|row| row.text_modes.is_none()));
            }
        });
        cx.simulate_keystrokes("escape");
    }
    assert_eq!(snapshot(&studio, cx), before);
    dv21_click(cx, "file-edit-1");
    cx.simulate_keystrokes("ctrl-a backspace");
    dv21_click(cx, "commit-insert");
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::En.label(Msg::SplitDelimiterRequired))
    );
    cx.simulate_keystrokes("escape");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "empty delimiter cannot alter the wire"
    );
    let open_source = |cx: &mut VisualTestContext| dv21_click(cx, "file-edit-0");
    let original_reference = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let [row] = dv21_form(s).rows.as_slice() else {
                panic!("exact Single source");
            };
            assert_eq!(
                row.choices
                    .iter()
                    .map(|(id, _)| id.as_str())
                    .collect::<Vec<_>>(),
                ["source_a", "source_b"]
            );
            assert_eq!(row.selected().unwrap().0.as_str(), "source_b");
            assert!(row.literal().is_none());
        });
    };
    open_source(cx);
    original_reference(cx);
    dv21_mode_copy(cx, Locale::En.label(Msg::EaModeVariable));
    dv21_click(cx, "ea-text-mode-0");
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            ""
        );
    });
    // Empty Text is allowed as Split source, unlike an empty delimiter.
    dv21_click(cx, "commit-insert");
    let (bytes, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    let mut expected: Value = serde_json::from_slice(&before.0).unwrap();
    expected["revision"] = json!(expected["revision"].as_u64().unwrap() + 1);
    expected["body"][0]["inputs"]["text"] =
        json!({"kind":"literal","value":{"type":"Text","value":""}});
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("typed Split workflow wire must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    cx.simulate_keystrokes("ctrl-z");
    let (undone, undo_depth, _) = snapshot(&studio, cx);
    assert_eq!(undo_depth, before.1);
    assert_eq!(
        serde_json::from_slice::<Value>(&undone).unwrap()["body"],
        serde_json::from_slice::<Value>(&before.0).unwrap()["body"]
    );

    open_source(cx);
    original_reference(cx);
    dv21_click(cx, "ea-text-mode-0");
    cx.simulate_keystrokes("shift-tab");
    let staged = "  cafe\u{301} / Đơn/0007  ";
    cx.simulate_input(staged);
    dv21_click(cx, "ea-text-mode-0");
    original_reference(cx);
    dv21_click(cx, "ea-text-mode-0");
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            staged
        );
    });
    cx.simulate_keystrokes("escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[0].clone());
    assert_eq!(snapshot(&studio, cx).0, undone);
}

#[gpui::test]
fn replace_edit_all_reports_wire_capacity_and_keeps_retryable_draft(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let (studio, cx) = setup(cx);
    let long = format!("result_{}", "x".repeat(74));
    for (locale, expected) in [
        (
            Locale::En,
            "This edit would exceed the workflow size limit. Remove some content and try again.",
        ),
        (
            Locale::Vi,
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        ),
    ] {
        let mut wire = json!({
            "schema_version":1,"workflow_id":"replace_edit_all","name":"Synthetic Replace",
            "revision":7,"resources":[],"subflows":[],
            "layout":{"positions":{},"groups":[{"id":"hidden_padding","name":"p","members":[]}]},
            "variables":[
                {"id":"dest","name":"Result","type":"Text","scope":"local"},
                {"id":long,"name":"Result","type":"Text","scope":"output"}
            ],
            "body":[{
                "kind":"action","id":"replace","action":"text.replace","version":1,
                "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":"  Đơn 0007  "}},
                    "from":{"kind":"literal","value":{"type":"Text","value":"00"}},
                    "to":{"kind":"literal","value":{"type":"Text","value":""}}
                },
                "outputs":{"text":"dest"}
            }]
        });
        let editable = |value: &Value| {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(value).unwrap()).unwrap()
            else {
                panic!("synthetic Replace fixture must reopen as editable");
            };
            workflow
        };
        // The encoder can fall back from pretty to compact JSON before
        // rejecting an edit. Calibrate against the compact frame plus newline.
        let compact: Value = serde_json::from_slice(&editable(&wire).to_bytes().unwrap()).unwrap();
        let framing = serde_json::to_vec(&compact).unwrap().len() - 1;
        wire["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - framing - 2));
        let workflow = editable(&wire);
        assert_eq!(workflow.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES - 1);
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("replace").unwrap());
            s.replace_document(
                Document::Editable(Box::new(draft)),
                "Synthetic Replace",
                w,
                c,
            );
            w.focus(&s.focus, c);
            c.notify();
        });
        cx.simulate_keystrokes("alt-3");
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        let selected = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let form = dv21_form(s);
                assert!(form.editing() && form.rows.len() == 4);
                let row = &form.rows[3];
                assert_eq!(
                    (&row.field.role, row.field.key),
                    (&lensweft_catalog::Role::Output, "text")
                );
                row.selected().map(|(id, _)| id.as_str().to_owned())
            })
        };
        let open_and_stage = |cx: &mut VisualTestContext| {
            crate::studio::step_menu::test_presses::choose(cx, "step.all-fields");
            assert_eq!(selected(cx).as_deref(), Some("dest"));
            studio.update_in(cx, |s, w, c| {
                let form = dv21_form(s);
                w.focus(&form.rows[3].focus, c);
                form.reveal_focus(w, c);
                c.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("space");
            cx.run_until_parked();
            assert_eq!(selected(cx).as_deref(), Some(long.as_str()));
        };
        open_and_stage(cx);
        dv21_click(cx, "commit-insert");
        assert!(
            snapshot(&studio, cx) == before,
            "the document and Undo must remain unchanged"
        );
        assert_eq!(selected(cx).as_deref(), Some(long.as_str()));
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(expected),
            "the actual over-budget Replace Edit All is not stale"
        );

        // Recover without changing the form or creating an Undo entry.
        studio.update_in(cx, |s, w, c| {
            let form = dv21_form(s);
            w.focus(&form.rows[3].focus, c);
            form.reveal_focus(w, c);
            c.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("space space");
        assert_eq!(selected(cx).as_deref(), Some("dest"));
        dv21_click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        assert!(
            snapshot(&studio, cx) == before,
            "the document and Undo must remain unchanged"
        );

        open_and_stage(cx);
        studio.update(cx, |s, c| {
            s.document.editable_mut().unwrap().selected = None;
            c.notify();
        });
        dv21_click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::FormStale))
        );
        cx.simulate_keystrokes("escape");
        assert_eq!(snapshot(&studio, cx), (before.0, before.1, None));
    }
}

#[gpui::test]
fn replace_single_capacity_keeps_value_and_reference_drafts(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let (studio, cx) = setup(cx);
    let long = format!("input_{}", "x".repeat(84));
    let literal = "  Đ ";
    for (locale, expected) in [
        (
            Locale::En,
            "This edit would exceed the workflow size limit. Remove some content and try again.",
        ),
        (
            Locale::Vi,
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        ),
    ] {
        let mut wire = json!({
            "schema_version":1,"workflow_id":"replace_single","name":"Synthetic Replace Single",
            "revision":7,"resources":[],"subflows":[],
            "layout":{"positions":{},"groups":[{"id":"hidden_padding","name":"p","members":[]}]},
            "variables":[
                {"id":long,"name":"Same","type":"Text","scope":"input"},
                {"id":"not_input","name":"Same","type":"Text","scope":"output"},
                {"id":"dest","name":"Result","type":"Text","scope":"local"}
            ],
            "body":[{
                "kind":"action","id":"replace","action":"text.replace","version":1,
                "inputs":{
                    "text":{"kind":"literal","value":{"type":"Text","value":literal}},
                    "from":{"kind":"literal","value":{"type":"Text","value":"00"}},
                    "to":{"kind":"literal","value":{"type":"Text","value":""}}
                },
                "outputs":{"text":"dest"}
            }]
        });
        let editable = |value: &Value| {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(value).unwrap()).unwrap()
            else {
                panic!("synthetic Replace fixture must reopen as editable");
            };
            workflow
        };
        let compact: Value = serde_json::from_slice(&editable(&wire).to_bytes().unwrap()).unwrap();
        let framing = serde_json::to_vec(&compact).unwrap().len() - 1;
        wire["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - framing - 2));
        let workflow = editable(&wire);
        assert_eq!(workflow.to_bytes().unwrap().len(), MAX_WORKFLOW_BYTES - 1);
        studio.update_in(cx, |s, w, c| {
            s.locale = locale;
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("replace").unwrap());
            s.replace_document(
                Document::Editable(Box::new(draft)),
                "Synthetic Replace",
                w,
                c,
            );
            w.focus(&s.focus, c);
        });
        cx.simulate_keystrokes("alt-3");
        studio.update_in(cx, |s, w, c| {
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, c);
            }
        });
        cx.run_until_parked();
        let before = snapshot(&studio, cx);
        let open_reference = |cx: &mut VisualTestContext| {
            dv21_click(cx, "file-edit-0");
            studio.read_with(cx, |s, c| {
                let form = dv21_form(s);
                let [row] = form.rows.as_slice() else {
                    panic!("expected one directed Replace input");
                };
                assert!(form.editing());
                assert_eq!(
                    (&row.field.role, row.field.key),
                    (&lensweft_catalog::Role::Input, "text")
                );
                assert_eq!(row.literal().unwrap().read(c).value(), literal);
                assert_eq!(row.choices.len(), 1);
                assert_eq!(row.choices[0].0.as_str(), long.as_str());
            });
            cx.simulate_keystrokes("tab space tab space");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let row = &dv21_form(s).rows[0];
                assert!(row.literal().is_none());
                assert_eq!(row.selected().unwrap().0.as_str(), long.as_str());
            });
        };

        open_reference(cx);
        dv21_click(cx, "commit-insert");
        assert!(
            snapshot(&studio, cx) == before,
            "capacity must not alter wire or Undo"
        );
        studio.read_with(cx, |s, _| {
            assert_eq!(
                dv21_form(s).rows[0].selected().unwrap().0.as_str(),
                long.as_str()
            );
            assert_eq!(s.picker.as_ref().unwrap().error, Some(expected));
        });

        dv21_click(cx, "ea-text-mode-0");
        studio.read_with(cx, |s, c| {
            assert_eq!(
                dv21_form(s).rows[0].literal().unwrap().read(c).value(),
                literal
            );
        });
        dv21_click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        assert!(
            snapshot(&studio, cx) == before,
            "unchanged Value is a no-op"
        );

        open_reference(cx);
        studio.update(cx, |s, c| {
            s.document.editable_mut().unwrap().selected = None;
            c.notify();
        });
        dv21_click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::FormStale))
        );
        cx.simulate_keystrokes("escape");
        assert!(snapshot(&studio, cx) == (before.0, before.1, None));
    }
}

#[gpui::test]
fn replace_insert_capacity_keeps_existing_destination_and_staged_text(cx: &mut TestAppContext) {
    use lensweft_editor::workflow::MAX_WORKFLOW_BYTES;

    let (studio, cx) = setup(cx);
    let literal = "  Đơn 0007  ";
    for (locale, expected) in [
        (
            Locale::En,
            "This edit would exceed the workflow size limit. Remove some content and try again.",
        ),
        (
            Locale::Vi,
            "Thao tác này sẽ vượt giới hạn dung lượng của quy trình. Hãy bớt nội dung rồi thử lại.",
        ),
    ] {
        let wire = json!({
            "schema_version":1,"workflow_id":"replace_insert","name":"Synthetic Replace Insert",
            "revision":7,"resources":[],"subflows":[],
            "layout":{"positions":{},"groups":[{"id":"hidden_padding","name":"p","members":[]}]},
            "variables":[{"id":"dest","name":"Result","type":"Text","scope":"local"}],
            "body":[]
        });
        let editable = |value: &Value| {
            let OpenedWorkflow::Editable(workflow) =
                decode(&serde_json::to_vec(value).unwrap()).unwrap()
            else {
                panic!("synthetic Replace fixture must reopen as editable");
            };
            workflow
        };
        let mut full = wire.clone();
        let compact: Value = serde_json::from_slice(&editable(&wire).to_bytes().unwrap()).unwrap();
        let framing = serde_json::to_vec(&compact).unwrap().len() - 1;
        full["layout"]["groups"][0]["name"] = json!("p".repeat(MAX_WORKFLOW_BYTES - framing - 2));
        assert_eq!(
            editable(&full).to_bytes().unwrap().len(),
            MAX_WORKFLOW_BYTES - 1
        );

        let load = |cx: &mut VisualTestContext, value: &Value| {
            let workflow = editable(value);
            studio.update_in(cx, |s, w, c| {
                s.locale = locale;
                s.replace_document(
                    Document::Editable(Box::new(Draft::new(workflow))),
                    "Replace",
                    w,
                    c,
                );
                w.focus(&s.search_trigger, c);
            });
            cx.run_until_parked();
        };
        let stage = |cx: &mut VisualTestContext| {
            cx.simulate_keystrokes("a");
            cx.simulate_input("text.replace");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            studio.read_with(cx, |s, _| {
                let form = dv21_form(s);
                assert!(!form.editing() && !form.entry.factory_insert_only());
                assert_eq!((form.entry.id, form.entry.version), ("text.replace", 1));
                assert_eq!(form.rows.len(), 4);
            });
            cx.simulate_input(literal);
            cx.simulate_keystrokes("tab");
            cx.simulate_input("00");
            cx.simulate_keystrokes("tab tab space");
            cx.run_until_parked();
            studio.read_with(cx, |s, c| {
                let row = &dv21_form(s).rows[3];
                assert_eq!(row.selected().unwrap().0.as_str(), "dest");
                assert!(row.active_local().is_none());
                assert_eq!(
                    dv21_form(s).rows[0].literal().unwrap().read(c).value(),
                    literal
                );
                assert_eq!(dv21_form(s).rows[2].literal().unwrap().read(c).value(), "");
            });
        };
        load(cx, &full);
        let before = snapshot(&studio, cx);
        stage(cx);
        dv21_click(cx, "commit-insert");
        assert!(
            snapshot(&studio, cx) == before,
            "capacity must not alter wire or Undo"
        );
        studio.read_with(cx, |s, c| {
            let form = dv21_form(s);
            assert_eq!(form.rows[0].literal().unwrap().read(c).value(), literal);
            assert_eq!(form.rows[3].selected().unwrap().0.as_str(), "dest");
            assert!(form.rows[3].active_local().is_none());
            assert_eq!(s.picker.as_ref().unwrap().error, Some(expected));
        });

        // Keep the painted picker but advance the actual document revision.
        let mut changed = full.clone();
        changed["revision"] = json!(8);
        studio.update(cx, |s, c| {
            s.document = Document::Editable(Box::new(Draft::new(editable(&changed))));
            c.notify();
        });
        let stale = snapshot(&studio, cx);
        dv21_click(cx, "commit-insert");
        assert_eq!(
            studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
            Some(locale.label(Msg::FormStale))
        );
        assert!(
            snapshot(&studio, cx) == stale,
            "stale Insert must not alter the revised draft"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        load(cx, &wire);
        let ordinary = snapshot(&studio, cx);
        stage(cx);
        dv21_click(cx, "commit-insert");
        assert!(studio.read_with(cx, |s, _| s.no_open_form()));
        let (bytes, depth, _) = snapshot(&studio, cx);
        assert_eq!(depth, 1);
        let doc: Value = serde_json::from_slice(&bytes).unwrap();
        let node = &doc["body"][0];
        assert_eq!(node["action"], "text.replace");
        assert_eq!(node["inputs"]["text"]["value"]["value"], literal);
        assert_eq!(node["inputs"]["to"]["value"]["value"], "");
        assert_eq!(node["outputs"]["text"], "dest");
        assert_eq!(doc["variables"], wire["variables"]);
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        let (bytes, depth, _) = snapshot(&studio, cx);
        let undone: Value = serde_json::from_slice(&bytes).unwrap();
        let mut original: Value = serde_json::from_slice(&ordinary.0).unwrap();
        original["revision"] = undone["revision"].clone();
        assert_eq!(undone, original);
        assert_eq!(depth, 0);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn long_bound_caption_wraps_without_replacing_the_existing_typed_editor(cx: &mut TestAppContext) {
    const NAME: &str =
        "Incoming customer reference declarations for cross branch invoice reconciliation";
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, width, height, dark) in [
        (Locale::En, 1320., 820., false),
        (Locale::Vi, 352., 320., true),
    ] {
        let mut wire: Value =
            serde_json::from_slice(include_bytes!("../samples/repair-text.lwflow")).unwrap();
        wire["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"source_long","name":NAME,"scope":"input","type":"Text"}));
        let mut replace = wire["body"][0]["else"][0].clone();
        replace["inputs"]["text"] = json!({"kind":"variable","id":"source_long"});
        replace["inputs"]["from"]["value"]["value"] = json!("private literal stays single line");
        wire["body"] = json!([replace]);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
        else {
            panic!("supported authored Text Replace with one declaration");
        };
        let (studio, test) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        test.simulate_resize(size(px(width), px(height)));
        test.simulate_accessibility_activation();
        studio.update_in(test, |s, w, app| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("clean_label").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
            s.locale = locale;
            s.apply_theme(dark, app);
            if !s.show_panel(Panel::Properties, w) {
                s.toggle_panel(Panel::Properties, w, app);
            }
            w.activate_window();
            app.notify();
        });
        let before = snapshot(&studio, test);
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
        let bound = test.debug_bounds("file-edit-0").unwrap();
        let literal = test.debug_bounds("file-edit-1").unwrap();
        let viewport = test.debug_bounds("properties-scroll").unwrap();
        assert!(
            bound.size.height > literal.size.height
                && bound.size.height <= px(50.)
                && literal.size.height == px(metrics::BUTTON),
            "COMPACT_BOUND_CAPTION_CLIPPED {locale:?}: bound={bound:?}, literal={literal:?}"
        );
        assert!(bound.left() >= viewport.left() && bound.right() <= viewport.right());
        let focus = studio.update_in(test, |s, w, app| {
            let source = s.file_focus[0].clone();
            assert!(source.is_rendered(w));
            w.focus(&source, app);
            source
        });
        test.update(|w, _| {
            let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
            assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                node["aria"]["role"] == "Button"
                    && node["aria"]["label"]
                        .as_str()
                        .is_some_and(|label| label.contains(NAME))
            }));
        });
        settle(test);
        test.simulate_keystrokes("enter");
        settle(test);
        studio.read_with(test, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.rows[0].field.key, "text");
            assert_eq!(form.rows[0].selected().unwrap().0.as_str(), "source_long");
        });
        test.simulate_keystrokes("escape");
        settle(test);
        test.update(|w, app| assert!(focus.is_focused(w) && studio.read(app).no_open_form()));
        assert_eq!(snapshot(&studio, test), before);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn single_field_cancel_after_dock_collapses_reopens_only_exact_properties_caller(
    cx: &mut TestAppContext,
) {
    cx.update(|app| {
        bind_keys(app);
        crate::input::bind_keys(app);
    });
    for (locale, pointer) in [(Locale::En, false), (Locale::Vi, true)] {
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
        else {
            panic!("exact authored Text Replace fixture");
        };
        let (studio, cx) = cx.add_window_view(|w, app| Studio::with_preferences(w, app, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(size(px(1320.), px(820.)));
        let field = studio.update_in(cx, |s, w, app| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("clean_label").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "fixture", w, app);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            w.activate_window();
            assert!(s.show_panel(Panel::Properties, w));
            s.file_focus[2].clone()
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
        let before = snapshot(&studio, cx);
        let persisted = studio.read_with(cx, |s, _| s.workbench.persisted);
        settle(cx);
        cx.update(|w, app| {
            assert!(field.is_rendered(w));
            w.focus(&field, app);
        });
        cx.simulate_keystrokes("enter");
        settle(cx);
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.rows.len(), 1);
            assert_eq!(form.rows[0].field.key, "to");
        });
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("staged but not applied");
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_resize(size(px(352.), px(320.)));
        settle(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.picker.is_some() && !s.show_panel(Panel::Properties, w));
            assert!(!field.is_rendered(w));
        });
        if pointer {
            let cancel = cx.debug_bounds("cancel-insert").unwrap();
            cx.simulate_click(cancel.center(), gpui::Modifiers::default());
        } else {
            cx.simulate_keystrokes("escape");
        }
        settle(cx);
        cx.update(|w, app| {
            let s = studio.read(app);
            assert!(s.no_open_form());
            assert!(
                field.is_rendered(w) && field.is_focused(w),
                "CANCEL_COLLAPSED_PROPERTIES_CALLER: compact Cancel must restore the exact field"
            );
            assert_eq!(s.workbench.drawer, Some(crate::workbench::Side::Right));
            assert_eq!(s.workbench.persisted, persisted);
        });
        let field_bounds = cx.debug_bounds("file-edit-2").unwrap();
        let aperture = cx.debug_bounds("properties-scroll").unwrap();
        assert!(field_bounds.top() >= aperture.top() && field_bounds.bottom() <= aperture.bottom());
        assert_eq!(snapshot(&studio, cx), before);
    }
}

#[gpui::test]
fn r6_split_single_delimiter_retains_both_drafts_and_serializes_only_the_active_binding(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let mut wire: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    wire["variables"] = json!([
        {"id":"separator_a","name":"Same separator","type":"Text","scope":"input"},
        {"id":"wrong_scope","name":"Same separator","type":"Text","scope":"local"},
        {"id":"wrong_type","name":"Same separator","type":"Boolean","scope":"input"},
        {"id":"wrong_output","name":"Same separator","type":"Text","scope":"output"},
        {"id":"separator_b","name":"Same separator","type":"Text","scope":"input"},
        {"id":"parts","name":"Parts","type":"List","scope":"output"}
    ]);
    wire["body"] = json!([{
        "kind":"action","id":"split","action":"text.split","version":1,
        "inputs":{
            "text":{"kind":"literal","value":{"type":"Text","value":"  Démo :: 0007  "}},
            "delimiter":{"kind":"literal","value":{"type":"Text","value":" / "}}
        },
        "outputs":{"parts":"parts"}
    }]);
    wire["layout"] = json!({"positions":{}});
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("expected editable Split delimiter fixture");
    };
    studio.update_in(cx, |s, w, c| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("split").unwrap());
        s.document = Document::Editable(Box::new(draft));
        s.locale = Locale::Vi;
        w.focus(&s.focus, c);
        c.notify();
    });
    cx.simulate_keystrokes("alt-3");
    let before = snapshot(&studio, cx);
    let open = |cx: &mut VisualTestContext| dv21_click(cx, "file-edit-1");
    let mode = |cx: &mut VisualTestContext| dv21_click(cx, "ea-text-mode-0");
    let variable = |cx: &mut VisualTestContext| dv21_click(cx, "ea-text-variable-0");
    let apply = |cx: &mut VisualTestContext| dv21_click(cx, "commit-insert");
    let assert_selected_b = |cx: &mut VisualTestContext| {
        studio.read_with(cx, |s, _| {
            let [row] = dv21_form(s).rows.as_slice() else {
                panic!("expected one delimiter row");
            };
            assert_eq!(row.field.key, "delimiter");
            assert_eq!(row.selected().unwrap().0.as_str(), "separator_b");
            assert!(row.literal().is_none());
        });
    };

    open(cx);
    dv21_mode_copy(cx, Locale::Vi.label(Msg::EaModeValue));
    cx.simulate_keystrokes("ctrl-a backspace");
    apply(cx);
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::Vi.label(Msg::SplitDelimiterRequired))
    );
    assert_eq!(snapshot(&studio, cx), before);
    let literal = " :: e\u{301} ";
    cx.simulate_input(literal);
    mode(cx);
    dv21_mode_copy(cx, Locale::Vi.label(Msg::EaModeVariable));
    studio.read_with(cx, |s, _| {
        let row = &dv21_form(s).rows[0];
        assert_eq!(
            row.choices
                .iter()
                .map(|(id, _)| id.as_str())
                .collect::<Vec<_>>(),
            ["separator_a", "separator_b"]
        );
        assert!(row.selected().is_none());
    });
    apply(cx);
    assert_eq!(snapshot(&studio, cx), before, "no implicit literal or ID");
    variable(cx);
    variable(cx);
    assert_selected_b(cx);
    mode(cx);
    studio.read_with(cx, |s, app| {
        assert_eq!(
            dv21_form(s).rows[0].literal().unwrap().read(app).value(),
            literal
        );
    });
    mode(cx);
    assert_selected_b(cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "Cancel preserves draft and history"
    );

    open(cx);
    apply(cx);
    assert_eq!(
        snapshot(&studio, cx),
        before,
        "unchanged literal is a no-op"
    );
    open(cx);
    mode(cx);
    variable(cx);
    variable(cx);
    apply(cx);
    let (encoded, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    let original: Value = serde_json::from_slice(&before.0).unwrap();
    let mut expected = original.clone();
    expected["revision"] = json!(expected["revision"].as_u64().unwrap() + 1);
    expected["body"][0]["inputs"]["delimiter"] = json!({"kind":"variable","id":"separator_b"});
    assert_eq!(serde_json::from_slice::<Value>(&encoded).unwrap(), expected);
    let OpenedWorkflow::Editable(reopened) = decode(&encoded).unwrap() else {
        panic!("encoded Split delimiter should reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), encoded);
    assert_eq!(reopened.editor().undo_depth(), 0);
    open(cx);
    assert_selected_b(cx);
    cx.simulate_keystrokes("escape ctrl-z");
    let (undone, undo_depth, _) = snapshot(&studio, cx);
    assert_eq!(undo_depth, before.1);
    assert_eq!(
        serde_json::from_slice::<Value>(&undone).unwrap()["body"],
        original["body"]
    );

    open(cx);
    mode(cx);
    variable(cx);
    studio.update(cx, |s, c| {
        let draft = s.document.editable_mut().unwrap();
        let selected = draft.selected.clone();
        draft
            .insert(
                &draft.target_after_selection(),
                &LOG,
                "change revision only",
            )
            .unwrap();
        draft.undo().unwrap();
        draft.selected = selected;
        c.notify();
    });
    let stale = snapshot(&studio, cx);
    apply(cx);
    assert_eq!(
        studio.read_with(cx, |s, _| s.picker.as_ref().unwrap().error),
        Some(Locale::Vi.label(Msg::FormStale))
    );
    assert_eq!(snapshot(&studio, cx), stale);
    cx.simulate_keystrokes("escape");
    dv21_check_focus(&studio, cx, |s, _| s.file_focus[1].clone());
}

#[gpui::test]
fn file_read_text_imported_empty_encoding_survives_supported_single_field_edits(
    cx: &mut TestAppContext,
) {
    let (studio, cx) = setup(cx);
    cx.simulate_accessibility_activation();
    let mut wire: Value = serde_json::from_slice(&snapshot(&studio, cx).0).unwrap();
    wire["variables"] = json!([
        {"id":"read_a","name":"Same","type":"Text","scope":"local"},
        {"id":"read_b","name":"Same","type":"Text","scope":"output"}
    ]);
    wire["body"] = json!([{
        "kind":"action","id":"read","action":"file.read_text","version":1,
        "inputs":{
            "path":{"kind":"literal","value":{"type":"FilePath","value":"  inert/e\u{301}/0007.txt  "}},
            "encoding":{"kind":"literal","value":{"type":"Text","value":""}}
        },
        "outputs":{"text":"read_a"}
    }]);
    wire["layout"] = json!({"positions":{}});
    let OpenedWorkflow::Editable(workflow) = decode(&serde_json::to_vec(&wire).unwrap()).unwrap()
    else {
        panic!("expected editable Read Text fixture");
    };
    studio.update_in(cx, |s, w, app| {
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("read").unwrap());
        s.document = Document::Editable(Box::new(draft));
        s.locale = Locale::En;
        w.focus(&s.focus, app);
        app.notify();
    });
    cx.simulate_keystrokes("alt-3");
    let before = snapshot(&studio, cx);

    dv21_click(cx, "file-edit-1");
    studio.read_with(cx, |s, app| {
        let [row] = dv21_form(s).rows.as_slice() else {
            panic!("expected only encoding");
        };
        assert_eq!(row.field.key, "encoding");
        assert_eq!(row.literal().unwrap().read(app).value(), "");
    });
    dv21_click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    assert_eq!(snapshot(&studio, cx), before, "unchanged Apply is a no-op");

    dv21_click(cx, "file-edit-1");
    cx.simulate_input("discard");
    cx.simulate_keystrokes("escape");
    assert_eq!(snapshot(&studio, cx), before);

    // The saved step also opens whole; this test edits one field at a time.
    assert!(
        crate::studio::step_menu::test_presses::offers_all_fields(cx),
        "Read Text offers its fields together as well as one by one"
    );
    dv21_click(cx, "file-edit-2");
    cx.update(|w, app| {
        let [row] = dv21_form(studio.read(app)).rows.as_slice() else {
            panic!("expected only the Text output");
        };
        assert_eq!(row.field.key, "text");
        assert_eq!(row.selected().unwrap().0.as_str(), "read_a");
        assert!(row.focus.is_rendered(w));
        let focus = row.focus.clone();
        w.focus(&focus, app);
    });
    cx.simulate_keystrokes("space");
    studio.read_with(cx, |s, _| {
        assert_eq!(
            dv21_form(s).rows[0].selected().unwrap().0.as_str(),
            "read_b"
        );
    });
    dv21_click(cx, "commit-insert");
    assert!(studio.read_with(cx, |s, _| s.no_open_form()));
    let (bytes, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1 + 1);
    let mut expected: Value = serde_json::from_slice(&before.0).unwrap();
    expected["revision"] = json!(expected["revision"].as_u64().unwrap() + 1);
    expected["body"][0]["outputs"]["text"] = json!("read_b");
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), expected);
    let OpenedWorkflow::Editable(reopened) = decode(&bytes).unwrap() else {
        panic!("Read Text workflow wire must reopen");
    };
    assert_eq!(reopened.to_bytes().unwrap(), bytes);
    cx.simulate_keystrokes("ctrl-z");
    let (undone, depth, _) = snapshot(&studio, cx);
    assert_eq!(depth, before.1);
    assert_eq!(
        serde_json::from_slice::<Value>(&undone).unwrap()["body"],
        serde_json::from_slice::<Value>(&before.0).unwrap()["body"]
    );
}

#[cfg(debug_assertions)]
#[gpui::test]
fn properties_edit_all_cancel_after_compact_reflow_reveals_only_the_exact_live_opener(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let frame = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
                w.simulate_next_frame(c);
            });
        }
    };
    let decode_fixture = || {
        let OpenedWorkflow::Editable(workflow) =
            decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
        else {
            panic!("admitted synthetic Text Replace fixture");
        };
        let mut draft = Draft::new(workflow);
        draft.selected = Some(Id::new("clean_label").unwrap());
        Document::Editable(Box::new(draft))
    };
    for (locale, compact) in [
        (Locale::En, size(px(640.), px(430.))),
        (Locale::Vi, size(px(352.), px(320.))),
    ] {
        for retired in [false, true] {
            let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            crate::studio::step_shown::one_field_at_a_time::turn_on();
            cx.simulate_resize(size(px(1280.), px(800.)));
            let (pin, edit_all, field, history) = studio.update_in(cx, |s, w, c| {
                s.replace_document(decode_fixture(), "", w, c);
                s.locale = locale;
                s.apply_theme(locale == Locale::Vi, c);
                w.activate_window();
                w.focus(&s.search_trigger, c);
                c.notify();
                (
                    DraftPin::current(s).unwrap(),
                    s.properties_menu.clone(),
                    s.file_focus[0].clone(),
                    s.document.editable().unwrap().editor().history_state(),
                )
            });
            frame(cx);
            if cx.debug_bounds("file-edit-3").is_none() {
                cx.simulate_keystrokes("ctrl-k");
                frame(cx);
                cx.simulate_input("view.inspector");
                cx.simulate_keystrokes("enter");
                frame(cx);
            }
            let original = snapshot(&studio, cx);
            cx.update(|w, c| {
                assert!(field.is_rendered(w));
                w.focus(&field, c);
            });
            frame(cx);
            back_to(cx, &edit_all);
            frame(cx);
            cx.update(|w, _| assert!(edit_all.is_rendered(w) && edit_all.is_focused(w)));
            // The menu, then its first entry.
            for _ in 0..2 {
                cx.simulate_keystrokes("enter");
                frame(cx);
            }
            studio.read_with(cx, |s, _| {
                let form = dv21_form(s);
                assert_eq!(form.entry.id, "text.replace");
                assert_eq!(form.rows.len(), 4);
                assert!(s.picker.as_ref().unwrap().restore_panel == Some(Panel::Properties));
            });
            cx.simulate_input("staged, not applied");
            frame(cx);
            studio.read_with(cx, |s, c| {
                assert_eq!(
                    dv21_form(s).rows[0].literal().unwrap().read(c).value(),
                    "staged, not applied"
                )
            });
            assert_eq!(snapshot(&studio, cx), original);
            cx.simulate_resize(compact);
            frame(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(Studio::compact(w) && s.picker.is_some());
                assert!(s.workbench.drawer.is_none() && !s.show_panel(Panel::Properties, w));
                assert!(
                    !edit_all.is_rendered(w),
                    "the wide opener must be unmounted"
                );
            });
            if retired {
                studio.update_in(cx, |s, w, c| {
                    s.replace_document(decode_fixture(), "", w, c);
                    let cancel = &s.picker.as_ref().unwrap().cancel;
                    assert!(cancel.is_rendered(w));
                    w.focus(cancel, c);
                });
                frame(cx);
                assert_eq!(snapshot(&studio, cx), original);
            }
            cx.simulate_keystrokes("escape");
            frame(cx);
            cx.update(|w, c| {
                let s = studio.read(c);
                assert!(s.no_open_form());
                if retired {
                    assert!(!pin.matches(s));
                    assert!(s.workbench.drawer.is_none() && !s.show_panel(Panel::Properties, w));
                    assert!(!edit_all.is_focused(w) && !edit_all.is_rendered(w));
                } else {
                    assert!(pin.matches(s));
                    assert_eq!(
                        s.document.editable().unwrap().editor().history_state(),
                        history
                    );
                    assert!(
                        s.show_panel(Panel::Properties, w)
                            && edit_all.is_rendered(w)
                            && edit_all.is_focused(w),
                        "EDIT_ALL_CANCEL_DROPPED_LIVE_OPENER_AFTER_COMPACT_REFLOW"
                    );
                }
            });
            if !retired {
                let aperture = cx.debug_bounds("properties-head").unwrap();
                let bounds = cx.debug_bounds("properties-menu").unwrap();
                assert!(
                    bounds.size.height > px(0.)
                        && bounds.top() >= aperture.top() - px(0.5)
                        && bounds.bottom() <= aperture.bottom() + px(0.5),
                    "restored Edit All must not be clipped: {bounds:?} in {aperture:?}"
                );
            }
            assert_eq!(snapshot(&studio, cx), original);
            assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
        }
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn properties_edit_all_replace_recovers_exact_required_inputs_without_reapplying(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let frame = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
                w.simulate_next_frame(c);
            });
        }
    };
    const SOURCE: &str = "  a b  ";
    const REPLACEMENT: &str = "  Kết quả  ";
    for (locale, size_px) in [
        (Locale::En, size(px(1280.), px(800.))),
        (Locale::Vi, size(px(640.), px(430.))),
    ] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(size_px);
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("existing synthetic Text Replace fixture");
            };
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("clean_label").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
        });
        frame(cx);
        if cx.debug_bounds("file-edit-3").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            frame(cx);
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            frame(cx);
        }
        let original = snapshot(&studio, cx);
        cx.update(|w, c| {
            let field = studio.read(c).file_focus[0].clone();
            assert!(field.is_rendered(w));
            w.focus(&field, c);
        });
        let menu = studio.read_with(cx, |s, _| s.properties_menu.clone());
        back_to(cx, &menu);
        frame(cx);
        dv21_check_focus(&studio, cx, |s, _| s.properties_menu.clone());
        // The menu, then its first entry.
        for _ in 0..2 {
            cx.simulate_keystrokes("enter");
            frame(cx);
        }
        let visit = studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert!(form.editing() && form.rows.len() == 4 && form.entry.id == "text.replace");
            s.picker.as_ref().unwrap().cancel.clone()
        });
        let assert_reason = |cx: &mut VisualTestContext, index: usize, reason: &'static str| {
            let selector = if index == 0 {
                "configuration-refusal-reason-0"
            } else {
                "configuration-refusal-reason-1"
            };
            assert!(
                cx.debug_bounds(selector).is_some(),
                "EDIT_ALL_REPLACE_MISSING_EXACT_REQUIRED_FIELD_REFUSAL: {selector}"
            );
            dv21_check_focus(&studio, cx, |s, c| {
                dv21_form(s).rows[index].literal().unwrap().focus_handle(c)
            });
            studio.read_with(cx, |s, _| {
                let picker = s.picker.as_ref().unwrap();
                assert!(picker.cancel == visit);
                assert_eq!(picker.error, Some(reason));
            });
        };
        let type_row = |cx: &mut VisualTestContext, index: usize, value: &str| {
            cx.update(|w, c| {
                let form = dv21_form(studio.read(c));
                let input = form.rows[index].literal().unwrap().focus_handle(c);
                assert!(input.is_rendered(w));
                w.focus(&input, c);
            });
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(value);
            frame(cx);
        };
        dv21_click(cx, "commit-insert");
        frame(cx);
        assert_reason(cx, 0, required(TextField::Source, locale));
        assert_eq!(snapshot(&studio, cx), original);
        // An unrelated field edit must keep the actual Source error current.
        type_row(cx, 2, REPLACEMENT);
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.picker.as_ref().unwrap().error,
                Some(required(TextField::Source, locale))
            )
        });
        type_row(cx, 0, SOURCE);
        studio.read_with(cx, |s, _| {
            assert_eq!(s.picker.as_ref().unwrap().error, None)
        });
        assert!(cx.debug_bounds("configuration-refusal-reason-0").is_none());
        assert_eq!(snapshot(&studio, cx), original);
        dv21_click(cx, "commit-insert");
        frame(cx);
        assert_reason(cx, 1, required(TextField::Find, locale));
        // Find intentionally permits a literal space. Keep this exact byte,
        // unlike the Source blank check, which rejects whitespace-only text.
        cx.simulate_input(" ");
        frame(cx);
        studio.read_with(cx, |s, _| {
            assert_eq!(s.picker.as_ref().unwrap().error, None)
        });
        assert!(cx.debug_bounds("configuration-refusal-reason-1").is_none());
        assert_eq!(snapshot(&studio, cx), original);
        dv21_click(cx, "commit-insert");
        frame(cx);
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form());
            let draft = s.document.editable().unwrap();
            let Some(Node::Action {
                action: Action::Catalog(node),
                ..
            }) = draft.selected_node()
            else {
                panic!("the same typed Replace step stays selected");
            };
            let bindings = node.bindings();
            assert_eq!(bindings.inputs["text"], Input::Text(SOURCE.into()));
            assert_eq!(bindings.inputs["from"], Input::Text(" ".into()));
            assert_eq!(bindings.inputs["to"], Input::Text(REPLACEMENT.into()));
            assert_eq!(bindings.outputs["text"].as_str(), "result");
            assert_eq!(draft.editor().undo_depth(), original.1 + 1);
        });
        cx.simulate_keystrokes("ctrl-z");
        frame(cx);
        let restored = snapshot(&studio, cx);
        let body = |bytes: &[u8]| serde_json::from_slice::<Value>(bytes).unwrap()["body"].clone();
        assert_eq!(body(&restored.0), body(&original.0));
        assert_eq!(restored.1, original.1);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn edit_all_marks_each_changed_field_and_resets_only_that_field(app: &mut TestAppContext) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let frame = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
                w.simulate_next_frame(c);
            });
        }
    };
    for (locale, viewport) in [
        (Locale::En, size(px(1280.), px(800.))),
        (Locale::Vi, size(px(352.), px(420.))),
    ] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(viewport);
        cx.simulate_accessibility_activation();
        studio.update_in(cx, |s, w, c| {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("exact saved Text Replace fixture");
            };
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("clean_label").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
        });
        frame(cx);
        if cx.debug_bounds("file-edit-3").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            frame(cx);
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            frame(cx);
        }
        let before = snapshot(&studio, cx);
        // The menu of the step stands before the first field. Its first entry
        // is every field at once.
        cx.update(|w, c| w.focus(&studio.read(c).file_focus[0].clone(), c));
        let menu = studio.read_with(cx, |s, _| s.properties_menu.clone());
        back_to(cx, &menu);
        cx.simulate_keystrokes("enter");
        frame(cx);
        cx.simulate_keystrokes("enter");
        frame(cx);
        let value = |cx: &mut VisualTestContext, index: usize| {
            studio.read_with(cx, |s, c| {
                let input = dv21_form(s).rows[index].literal().unwrap();
                input.read(c).value().to_owned()
            })
        };
        let changed = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, c| {
                let form = dv21_form(s);
                (0..form.rows.len())
                    .filter(|&index| form.reset_focus(index, c).is_some())
                    .collect::<Vec<_>>()
            })
        };
        let saved = [value(cx, 0), value(cx, 1)];
        assert!(changed(cx).is_empty());
        assert!(cx.debug_bounds("field-changed-0").is_none());
        let row = |cx: &mut VisualTestContext| cx.debug_bounds("r4-config-field-row-0").unwrap();
        let height = row(cx).size.height;

        // The marker and its reset fit the field, and the field keeps its size.
        cx.simulate_input("New source");
        frame(cx);
        assert_eq!(changed(cx), [0]);
        assert_eq!(row(cx).size.height, height);
        let mark = cx.debug_bounds("field-changed-0").unwrap();
        let reset = cx.debug_bounds("field-reset-0").unwrap();
        assert!(mark.right() <= reset.left() && reset.right() <= row(cx).right());
        assert!(reset.size.width >= px(24.) && reset.size.height >= px(24.));

        // Tab still walks from field to field; Alt+Backspace resets this one.
        cx.simulate_keystrokes("tab");
        frame(cx);
        dv21_check_focus(&studio, cx, |s, c| {
            dv21_form(s).rows[1].literal().unwrap().focus_handle(c)
        });
        cx.simulate_input("New find");
        frame(cx);
        assert_eq!(changed(cx), [0, 1]);
        cx.simulate_keystrokes("alt-backspace");
        frame(cx);
        assert_eq!(changed(cx), [0]);
        assert_eq!(value(cx, 1), saved[1]);
        assert_eq!(value(cx, 0), format!("{}New source", saved[0]));
        dv21_check_focus(&studio, cx, |s, c| {
            dv21_form(s).rows[1].literal().unwrap().focus_handle(c)
        });

        // Another destination is a change too, and reset chooses the saved one.
        let destination = |cx: &mut VisualTestContext| {
            studio.read_with(cx, |s, _| {
                let (id, _) = dv21_form(s).rows[3].selected().unwrap();
                id.as_str().to_owned()
            })
        };
        assert_eq!(destination(cx), "result");
        cx.update(|w, c| w.focus(&dv21_form(studio.read(c)).rows[3].focus.clone(), c));
        frame(cx);
        cx.simulate_keystrokes("enter");
        frame(cx);
        assert_eq!(destination(cx), "clean");
        assert_eq!(changed(cx), [0, 3]);
        for (index, left) in [(3, vec![0]), (0, vec![])] {
            cx.update(|w, c| {
                let form = dv21_form(studio.read(c));
                let reset = form.reset_focus(index, c).unwrap().clone();
                w.focus(&reset, c);
            });
            frame(cx);
            cx.simulate_keystrokes("enter");
            frame(cx);
            assert_eq!(changed(cx), left);
        }
        assert_eq!(destination(cx), "result");
        assert!(changed(cx).is_empty());
        assert_eq!(value(cx, 0), saved[0]);
        assert!(cx.debug_bounds("field-reset-0").is_none());
        assert_eq!(snapshot(&studio, cx), before);
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn saved_edit_all_sections_keep_typed_inputs_and_outputs_reachable_without_applying(
    app: &mut TestAppContext,
) {
    app.update(|c| {
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let frame = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
                w.simulate_next_frame(c);
            });
        }
    };
    const EDITED: &str = "  Draft value Đ  ";
    for (locale, viewport) in [
        (Locale::En, size(px(1280.), px(800.))),
        (Locale::Vi, size(px(352.), px(420.))),
    ] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        crate::studio::step_shown::one_field_at_a_time::turn_on();
        cx.simulate_resize(viewport);
        cx.simulate_accessibility_activation();
        let before_pin = studio.update_in(cx, |s, w, c| {
            let OpenedWorkflow::Editable(workflow) =
                decode(include_bytes!("../samples/repair-text.lwflow")).unwrap()
            else {
                panic!("exact saved Text Replace fixture");
            };
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("clean_label").unwrap());
            s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, c);
            w.activate_window();
            w.focus(&s.search_trigger, c);
            c.notify();
            DraftPin::current(s).unwrap()
        });
        frame(cx);
        if cx.debug_bounds("file-edit-3").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            frame(cx);
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            frame(cx);
        }
        let before = snapshot(&studio, cx);
        cx.update(|w, c| {
            let output = studio.read(c).file_focus[0].clone();
            assert!(output.is_rendered(w));
            w.focus(&output, c);
        });
        let menu = studio.read_with(cx, |s, _| s.properties_menu.clone());
        back_to(cx, &menu);
        frame(cx);
        dv21_check_focus(&studio, cx, |s, _| s.properties_menu.clone());
        // The menu, then its first entry.
        for _ in 0..2 {
            cx.simulate_keystrokes("enter");
            frame(cx);
        }
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert!(form.editing() && form.rows.len() == 4);
        });
        let headings = if locale == Locale::En {
            ["Inputs", "Outputs"]
        } else {
            ["Đầu vào", "Đầu ra"]
        };
        let check_heading = |cx: &mut VisualTestContext, selector: &'static str, label: &str| {
            assert!(
                cx.debug_bounds(selector).is_some(),
                "BINDING_FORM_MISSING_CANONICAL_ROLE_SECTIONS: {selector}"
            );
            cx.update(|w, _| {
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(
                    tree["nodes"]
                        .as_object()
                        .unwrap()
                        .values()
                        .any(|node| node["aria"]["role"] == "Heading"
                            && node["aria"]["label"].as_str() == Some(label))
                );
            });
        };
        check_heading(cx, "configuration-role-heading-0", headings[0]);
        let source = |s: &Studio, c: &App| dv21_form(s).rows[0].literal().unwrap().focus_handle(c);
        dv21_check_focus(&studio, cx, source);
        cx.simulate_input(EDITED);
        cx.simulate_keystrokes("alt-pagedown");
        frame(cx);
        dv21_check_focus(&studio, cx, |s, _| dv21_form(s).rows[3].focus.clone());
        check_heading(cx, "configuration-role-heading-3", headings[1]);
        assert_eq!(snapshot(&studio, cx), before);
        cx.simulate_keystrokes("alt-pageup");
        frame(cx);
        dv21_check_focus(&studio, cx, source);
        studio.read_with(cx, |s, c| {
            let form = dv21_form(s);
            assert_eq!(form.rows[0].literal().unwrap().read(c).value(), EDITED);
            assert_eq!(form.rows[3].selected().unwrap().0.as_str(), "result");
            assert!(before_pin.matches(s));
        });
        cx.simulate_keystrokes("escape");
        frame(cx);
        dv21_check_focus(&studio, cx, |s, _| s.properties_menu.clone());
        assert_eq!(snapshot(&studio, cx), before);
        assert!(!cx.did_prompt_for_paths() && !cx.did_prompt_for_new_path());
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn r4_source_modes_show_genuine_availability_without_new_binding_authority(
    cx: &mut TestAppContext,
) {
    for (locale, viewport) in [
        (Locale::En, size(px(1100.), px(760.))),
        (Locale::Vi, size(px(352.), px(520.))),
    ] {
        let (studio, cx) = setup(cx);
        cx.simulate_resize(viewport);
        cx.simulate_accessibility_activation();
        sanitize_single_fixture(&studio, cx);
        studio.update_in(cx, |s, w, app| {
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            w.activate_window();
            app.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("alt-3 home");
        cx.run_until_parked();
        if cx.debug_bounds("properties-scroll").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        assert!(
            cx.debug_bounds("properties-scroll").is_some(),
            "real Properties must be open"
        );
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                "sanitize"
            );
        });
        let before = snapshot(&studio, cx);
        dv21_click(cx, "file-edit-0");
        let check = |cx: &mut VisualTestContext, selected: Msg| {
            let mode = cx.debug_bounds("ea-text-mode-0").unwrap();
            let current = cx.debug_bounds("r4-binding-mode-current-0").unwrap();
            assert!(mode.contains(&current.center()));
            assert!(cx.debug_bounds("r4-binding-mode-withheld-0").is_none());
            let future = locale.label(Msg::Source(
                "Expression and Resource",
                "Biểu thức và Tài nguyên",
            ));
            cx.update(|w, _| {
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Button"
                        && node["aria"]["label"]
                            .as_str()
                            .is_some_and(|label| label.contains(locale.label(selected)))
                        && node["aria"]["description"]
                            .as_str()
                            .is_some_and(|description| description.contains(future))
                }));
            });
        };
        check(cx, Msg::EaModeValue);
        dv21_click(cx, "r4-binding-mode-current-0");
        dv21_check_focus(&studio, cx, |s, _| dv21_form(s).rows[0].focus.clone());
        check(cx, Msg::EaModeVariable);
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        check(cx, Msg::EaModeValue);
        dv21_check_focus(&studio, cx, |s, _| dv21_form(s).rows[0].focus.clone());
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        check(cx, Msg::EaModeVariable);
        assert_eq!(snapshot(&studio, cx), before, "mode browsing never applies");
        assert!(cx.debug_bounds("ea-text-variable-0").is_some());
        dv21_click(cx, "ea-text-variable-0");
        dv21_click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form());
            let draft = s.document.editable().unwrap();
            let Node::Action {
                action: Action::Catalog(node),
                ..
            } = draft.selected_node().unwrap()
            else {
                panic!("Sanitize selected")
            };
            assert_eq!(
                node.bindings().inputs["text"],
                Input::Variable(Id::new("source_a").unwrap())
            );
            assert_eq!(node.bindings().outputs["name"].as_str(), "result");
            assert_eq!(draft.editor().undo_depth(), before.1 + 1);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), before.1);
            let restored: Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
            let original: Value = serde_json::from_slice(&before.0).unwrap();
            assert_eq!(restored["body"], original["body"]);
            assert_eq!(restored["variables"], original["variables"]);
        });
    }
}

#[cfg(debug_assertions)]
#[gpui::test]
fn r4_configuration_fields_disclose_exact_descriptor_role_type_and_requirement(
    cx: &mut TestAppContext,
) {
    for (locale, viewport) in [
        (Locale::En, size(px(1100.), px(760.))),
        (Locale::Vi, size(px(352.), px(520.))),
    ] {
        let (studio, cx) = setup(cx);
        cx.simulate_resize(viewport);
        cx.simulate_accessibility_activation();
        let raw = dv21_trim_fixture(&studio, cx);
        let OpenedWorkflow::Editable(workflow) =
            decode(&serde_json::to_vec(&raw).unwrap()).unwrap()
        else {
            panic!("editable Trim")
        };
        studio.update_in(cx, |s, w, app| {
            let mut draft = Draft::new(workflow);
            draft.selected = Some(Id::new("trim").unwrap());
            s.locale = locale;
            s.apply_theme(locale == Locale::Vi, app);
            s.replace_document(Document::Editable(Box::new(draft)), "Trim", w, app);
            w.activate_window();
        });
        // A document replacement does not guarantee the actual Properties
        // drawer is mounted. Enter the real authored selection and Inspector
        // before testing Edit All, matching the accepted Source modes witness.
        cx.simulate_keystrokes("alt-3 home");
        cx.run_until_parked();
        if cx.debug_bounds("properties-scroll").is_none() {
            cx.simulate_keystrokes("ctrl-k");
            cx.simulate_input("view.inspector");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
        }
        assert!(cx.debug_bounds("properties-scroll").is_some());
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .selected
                    .as_ref()
                    .unwrap()
                    .as_str(),
                "trim"
            );
        });
        let before = snapshot(&studio, cx);
        let check = |cx: &mut VisualTestContext, index: usize, role: Msg| {
            let selectors = [
                [
                    "r4-field-heading-0",
                    "r4-field-required-0",
                    "r4-field-type-0",
                ],
                [
                    "r4-field-heading-1",
                    "r4-field-required-1",
                    "r4-field-type-1",
                ],
            ][index];
            let heading = cx.debug_bounds(selectors[0]).unwrap();
            assert!(heading.size.width > px(0.));
            // The usual case needs no mark, and nobody has to know the type:
            // the words for a screen reader still have both.
            for selector in &selectors[1..] {
                assert!(cx.debug_bounds(selector).is_none(), "{selector}");
            }
            let role = locale.label(role);
            let requirement = locale.label(Msg::Source("Required", "Bắt buộc"));
            cx.update(|w, _| {
                let tree: Value = serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap();
                assert!(tree["nodes"].as_object().unwrap().values().any(|node| {
                    node["aria"]["role"] == "Label"
                        && node["aria"]["description"]
                            .as_str()
                            .is_some_and(|description| {
                                description == format!("{role} · Text · {requirement}")
                            })
                }));
            });
        };
        // The richer native Properties header/rows legitimately scroll.
        // Reveal the exact existing Edit All control, not merely its laid-out
        // bounds (a clipped button can still have debug bounds in GPUI).
        let frame = |cx: &mut VisualTestContext| {
            for _ in 0..2 {
                cx.run_until_parked();
                cx.update(|w, app| {
                    w.simulate_next_frame(app);
                    w.refresh();
                    w.draw(app).clear(app);
                });
            }
        };
        studio.update_in(cx, |s, w, app| {
            w.focus(&s.properties_menu, app);
        });
        frame(cx);
        let aperture = cx.debug_bounds("properties-head").unwrap();
        assert!(aperture.contains(&cx.debug_bounds("properties-menu").unwrap().center()));
        crate::studio::step_menu::test_presses::choose(cx, "step.all-fields");
        frame(cx);
        assert!(cx.debug_bounds("insert-picker").is_some());
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.entry.id, "text.trim");
            assert_eq!(form.rows.len(), 2);
        });
        check(cx, 0, Msg::Source("Input", "Đầu vào"));
        // Two roles share the exact Catalog key text; metadata must not
        // collapse both rows into one common label or change binding target.
        cx.simulate_keystrokes("alt-pagedown");
        frame(cx);
        check(cx, 1, Msg::Source("Output destination", "Mục dữ liệu đích"));
        dv21_click(cx, "cancel-insert");
        assert_eq!(snapshot(&studio, cx), before);
        studio.update_in(cx, |s, w, app| {
            w.focus(&s.file_focus[0], app);
            s.reveal_binding(w, app);
        });
        frame(cx);
        assert!(
            cx.debug_bounds("properties-scroll")
                .unwrap()
                .contains(&cx.debug_bounds("file-edit-0").unwrap().center())
        );
        dv21_click(cx, "file-edit-0");
        frame(cx);
        studio.read_with(cx, |s, _| {
            let form = dv21_form(s);
            assert_eq!(form.entry.id, "text.trim");
            assert_eq!(form.rows.len(), 1);
        });
        check(cx, 0, Msg::Source("Input", "Đầu vào"));
        dv21_click(cx, "ea-text-mode-0");
        dv21_click(cx, "ea-text-variable-0");
        dv21_click(cx, "commit-insert");
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form());
            let draft = s.document.editable().unwrap();
            let Node::Action {
                action: Action::Catalog(node),
                ..
            } = draft.selected_node().unwrap()
            else {
                panic!("Trim selected")
            };
            assert_eq!(
                node.bindings().inputs["text"],
                Input::Variable(Id::new("source_a").unwrap())
            );
            assert_eq!(node.bindings().outputs["text"].as_str(), "trimmed");
            assert_eq!(draft.editor().undo_depth(), before.1 + 1);
        });
        cx.simulate_keystrokes("ctrl-z");
        cx.run_until_parked();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.editor().undo_depth(), before.1);
            let restored: Value = serde_json::from_slice(&draft.workflow_bytes()).unwrap();
            let original: Value = serde_json::from_slice(&before.0).unwrap();
            assert_eq!(restored["body"], original["body"]);
            assert_eq!(restored["variables"], original["variables"]);
        });
    }
}

#[cfg(debug_assertions)]
#[path = "file_form/inline_edit_test.rs"]
mod inline_edit_test;
#[cfg(debug_assertions)]
#[path = "file_form/parity_test.rs"]
mod parity_test;
#[cfg(debug_assertions)]
#[path = "file_form/shared_field_test.rs"]
mod shared_field_test;
#[cfg(all(target_os = "linux", debug_assertions))]
#[path = "file_form/source_properties_test.rs"]
mod source_properties_test;
