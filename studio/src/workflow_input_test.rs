use super::*;
use gpui::TestAppContext;
use lensweft_editor::workflow::{OpenedWorkflow, decode};
use lensweft_editor::{Input, Scalar, Scope};
use lensweft_runtime::simulation::Plan;

#[gpui::test]
fn authored_inputs_feed_text_and_file_actions_but_never_become_destinations(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = cx.add_window_view(Studio::new);
    cx.simulate_resize(size(px(800.), px(580.)));
    // The guarded Insert source chooser accepts keys only from an active window.
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    cx.update(|w, _| assert!(w.is_window_active()));
    step_shown::one_field_at_a_time::turn_on();
    let (text, path) = studio.update(cx, |s, cx| {
        let draft = s.document.editable_mut().unwrap();
        for (name, ty) in [
            ("Raw name", Scalar::Text),
            ("Source file", Scalar::FilePath),
        ] {
            draft
                .declare(
                    draft.document().id().clone(),
                    draft.document().revision(),
                    name,
                    ty,
                    true,
                )
                .unwrap();
        }
        let vars = draft.document().variables();
        let text = vars
            .iter()
            .find(|v| v.name == "Raw name")
            .unwrap()
            .id
            .clone();
        let path = vars
            .iter()
            .find(|v| v.name == "Source file")
            .unwrap()
            .id
            .clone();
        cx.notify();
        (text, path)
    });

    // Trim has separate Value/Variable mode and source controls; File Exists
    // reaches its path choice after the file dialog.
    for (query, binding_keys, action, input, id, output, destination) in [
        (
            "a t r i m enter",
            "tab space tab space tab",
            "text.trim",
            "text",
            &text,
            "text",
            "file_result",
        ),
        (
            "a e x i s t s enter",
            "tab tab space tab",
            "file.exists",
            "path",
            &path,
            "exists",
            "file_exists",
        ),
    ] {
        cx.simulate_keystrokes(query.strip_suffix(" enter").unwrap());
        cx.run_until_parked();
        cx.update(|window, app| {
            window.refresh();
            window.draw(app).clear(app);
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.simulate_keystrokes(binding_keys);
        let (back, cancel, add) = cx.update(|window, app| {
            let s = studio.read(app);
            let picker = s.picker.as_ref().expect("binding form open");
            let Phase::Bindings(form) = &picker.phase else {
                panic!("{action}: expected the live Insert form");
            };
            let destination = form.controls(app).pop().expect("existing destination");
            assert!(destination.is_rendered(window) && destination.is_focused(window));
            (
                s.configuration_back_focus(window, app)
                    .expect("rendered Back to results in live Insert"),
                picker.cancel.clone(),
                picker.submit.clone(),
            )
        });
        cx.simulate_keystrokes("space");
        // The way back stands in the head, before the first field.
        for (key, expected, name) in [
            ("tab", &cancel, "Cancel"),
            ("tab", &add, "Add"),
            ("tab", &back, "Back to results"),
            ("shift-tab", &add, "Add"),
        ] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            cx.update(|window, app| {
                let picker = studio.read(app).picker.as_ref().expect("binding form open");
                assert!(picker.cancel == cancel && picker.submit == add);
                assert!(
                    expected.is_rendered(window) && expected.is_focused(window),
                    "{action}: keyboard must reach the rendered {name}"
                );
            });
        }
        cx.update(|window, app| {
            let picker = studio.read(app).picker.as_ref().expect("binding form open");
            assert!(matches!(&picker.phase, Phase::Bindings(_)));
            assert!(
                picker.submit.is_rendered(window) && picker.submit.is_focused(window),
                "{action}: keyboard must reach Submit, not Cancel"
            );
        });
        cx.simulate_keystrokes("enter");
        studio.read_with(cx, |s, _| {
            assert!(s.no_open_form());
            let draft = s.document.editable().unwrap();
            let Node::Action {
                action: step @ Action::Catalog(catalog),
                ..
            } = draft.selected_node().unwrap()
            else {
                panic!("missing authored action")
            };
            assert_eq!(step.id(), action);
            assert_eq!(
                catalog.bindings().inputs[input],
                Input::Variable(id.clone())
            );
            assert_eq!(catalog.bindings().outputs[output].as_str(), destination);
        });
    }

    let dir = tempfile::tempdir().unwrap();
    let workflow = dir.path().join("authored-inputs.lwflow");
    let (body, vars) = studio.update(cx, |s, _| {
        let draft = s.document.editable_mut().unwrap();
        assert_eq!(draft.editor().undo_depth(), 4);
        assert!(Plan::validate_all(draft.document(), &crate::model::SAMPLE_MESSAGES).is_err());
        draft.save_as(&workflow).unwrap();
        assert!(!draft.is_dirty());
        (
            draft.document().body().to_vec(),
            draft.document().variables().to_vec(),
        )
    });
    let OpenedWorkflow::Editable(reopened) = decode(&std::fs::read(workflow).unwrap()).unwrap()
    else {
        panic!("saved workflow was not editable")
    };
    assert_eq!(reopened.editor().document().body(), body);
    assert_eq!(reopened.editor().document().variables(), vars);
    assert!(
        vars.iter()
            .filter(|v| v.scope == Scope::Input)
            .map(|v| &v.id)
            .eq([&text, &path])
    );

    cx.simulate_keystrokes("ctrl-z ctrl-z ctrl-z ctrl-z");
    studio.read_with(cx, |s, _| {
        let draft = s.document.editable().unwrap();
        assert_eq!(draft.editor().undo_depth(), 0);
        assert!(
            draft
                .document()
                .variables()
                .iter()
                .all(|v| v.scope != Scope::Input)
        );
    });
}
