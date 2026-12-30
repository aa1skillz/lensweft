// How a run shows a wait, a log and a business exception. Included by the
// in_memory_run tests.
mod log_and_wait {
    use super::*;
    use crate::studio::Panel as DockPanel;
    use serde_json::{Value as Wire, json};

    fn text(value: &str) -> Wire {
        json!({"kind":"literal","value":{"type":"Text","value":value}})
    }

    fn step(id: &str, action: &str, version: u32, inputs: Wire) -> Wire {
        json!({"id":id,"kind":"action","action":action,"version":version,
            "inputs":inputs,"outputs":{}})
    }

    fn log(id: &str, message: &str) -> Wire {
        step(id, "system.log", 1, json!({"message":text(message)}))
    }

    fn wait(id: &str, millis: u32) -> Wire {
        let duration = json!({"kind":"literal","value":{"type":"Duration","value":millis}});
        step(id, "system.wait", 2, json!({"duration":duration}))
    }

    fn mount(
        app: &mut TestAppContext,
        body: Wire,
        locale: Locale,
        extent: (f32, f32),
    ) -> (Entity<Studio>, &mut VisualTestContext) {
        let draft = review3_editable(&json!({
            "schema_version":1,"workflow_id":"log_and_wait","name":"Synthetic","revision":1,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[],"body":body
        }));
        loop_mount(app, draft, locale, extent)
    }

    #[gpui::test]
    fn data_type_activation_never_submits_or_repeats(app: &mut TestAppContext) {
        let mut observed = Vec::new();
        for key in ["enter", "space"] {
            let (studio, cx) = mount(app, json!([]), Locale::En, (1440., 900.));
            if cx.debug_bounds("right-panel-tabs").is_none() {
                click_on(cx, "toggle-properties");
            }
            click_on(cx, "lower-data");
            click_on(cx, "data-add-input");
            cx.simulate_input("Order count");
            cx.simulate_keystrokes("tab");
            loop_draw(cx);

            let observe = |cx: &mut VisualTestContext| {
                let open = cx.debug_bounds("dropdown-menu").is_some();
                studio.read_with(cx, |s, _| {
                    let draft = s.document.editable().unwrap();
                    (
                        open,
                        draft.document().variables().len(),
                        draft.editor().undo_depth(),
                    )
                })
            };
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            let down = |cx: &mut VisualTestContext, is_held| {
                cx.simulate_event(gpui::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held,
                    prefer_character_input: false,
                });
                loop_draw(cx);
            };
            down(cx, false);
            let pressed = observe(cx);
            down(cx, true);
            let repeated = observe(cx);
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: keystroke.clone(),
            });
            loop_draw(cx);
            let released = observe(cx);
            observed.push((key, [pressed, repeated, released]));
            if !released.0 {
                continue;
            }

            cx.simulate_keystrokes("end up");
            down(cx, false);
            assert_eq!(observe(cx), (false, 0, 0));
            down(cx, true);
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: keystroke.clone(),
            });
            loop_draw(cx);
            assert_eq!(observe(cx), (false, 0, 0));
            assert_eq!(
                studio.read_with(cx, |s, _| s.add_port_type_test_state()),
                (Scalar::Integer, false, false)
            );
            click_on(cx, "data-port-apply");
            assert_eq!(observe(cx), (false, 1, 1));
        }
        assert_eq!(
            observed,
            [("enter", [(true, 0, 0); 3]), ("space", [(true, 0, 0); 3])]
        );
    }

    #[gpui::test]
    fn data_type_combobox_exposes_expand_and_collapse(app: &mut TestAppContext) {
        let (_, cx) = mount(app, json!([]), Locale::En, (1440., 900.));
        cx.simulate_accessibility_activation();
        if cx.debug_bounds("right-panel-tabs").is_none() {
            click_on(cx, "toggle-properties");
        }
        click_on(cx, "lower-data");
        click_on(cx, "data-add-input");
        cx.simulate_input("Order count");
        cx.simulate_keystrokes("tab");
        for (keys, expanded, action) in [
            ("", false, "Expand"),
            ("enter", true, "Collapse"),
            ("escape", false, "Expand"),
        ] {
            if !keys.is_empty() {
                cx.simulate_keystrokes(keys);
            }
            loop_draw(cx);
            let tree: Wire =
                cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
            let choice = tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .map(|node| &node["aria"])
                .find(|aria| aria["role"] == "ComboBox" && aria["label"] == "Value type")
                .expect("the Value type field should be exposed as a ComboBox");
            assert_eq!(choice["expanded"], expanded);
            assert!(
                choice["on_action"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a == action)
            );
        }
    }

    #[gpui::test]
    fn mouse_picking_a_data_input_type_keeps_the_default_unset(app: &mut TestAppContext) {
        let (studio, cx) = mount(app, json!([]), Locale::En, (1440., 900.));
        if cx.debug_bounds("right-panel-tabs").is_none() {
            click_on(cx, "toggle-properties");
        }
        click_on(cx, "lower-data");
        click_on(cx, "data-add-input");
        cx.simulate_input("Order");
        loop_draw(cx);

        let state =
            |cx: &VisualTestContext| studio.read_with(cx, |s, _| s.add_port_type_test_state());
        let pick = |cx: &mut VisualTestContext, selector, before, after| {
            click_on(cx, "data-port-type-select");
            cx.executor().advance_clock(Duration::from_millis(400));
            loop_draw(cx);
            assert_eq!(state(cx), (before, true, false));
            let row = cx.debug_bounds(selector).unwrap();
            let at = if selector == "data-port-kind-0" {
                let checkbox = cx.debug_bounds("data-port-default-set").unwrap();
                let overlap = row.intersect(&checkbox);
                assert!(
                    overlap.size.width > px(0.) && overlap.size.height > px(0.),
                    "the Text option at {row:?} should cover the checkbox at {checkbox:?}"
                );
                overlap.center()
            } else {
                row.center()
            };

            cx.simulate_mouse_down(at, gpui::MouseButton::Left, Default::default());
            assert_eq!(state(cx), (before, true, false), "press on {selector}");
            cx.simulate_mouse_up(at, gpui::MouseButton::Left, Default::default());
            cx.executor().advance_clock(Duration::from_millis(400));
            loop_draw(cx);
            assert_eq!(
                state(cx),
                (after, false, false),
                "picking {after:?} from {before:?} should keep the default unset"
            );
            assert!(cx.debug_bounds("data-port-kind-0").is_none());
            assert!(cx.debug_bounds("data-port-default-value").is_none());
        };

        pick(cx, "data-port-kind-5", Scalar::Text, Scalar::Integer);
        pick(cx, "data-port-kind-0", Scalar::Integer, Scalar::Text);
        pick(cx, "data-port-kind-0", Scalar::Text, Scalar::Text);
        click_on(cx, "data-port-apply");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let [input] = draft.document().variables() else {
                panic!("Data should declare one input");
            };
            assert_eq!(
                (&*input.name, input.scope, input.ty),
                ("Order", Scope::Input, Scalar::Text)
            );
            assert_eq!(draft.document().saved_value(&input.id), None);
            assert_eq!(draft.editor().undo_depth(), 1);
        });
    }

    #[gpui::test]
    fn dismissed_data_type_rows_cannot_change_the_input_or_set_a_default(app: &mut TestAppContext) {
        let (studio, cx) = mount(app, json!([]), Locale::En, (1440., 900.));
        if cx.debug_bounds("right-panel-tabs").is_none() {
            click_on(cx, "toggle-properties");
        }
        click_on(cx, "lower-data");
        click_on(cx, "data-add-input");
        cx.simulate_input("Order count");
        cx.simulate_keystrokes("tab down");
        loop_draw(cx);
        cx.simulate_keystrokes("end up enter");
        cx.executor().advance_clock(Duration::from_millis(400));
        loop_draw(cx);

        let state =
            |cx: &VisualTestContext| studio.read_with(cx, |s, _| s.add_port_type_test_state());
        assert_eq!(state(cx), (Scalar::Integer, false, false));
        click_on(cx, "data-port-type-select");
        cx.executor().advance_clock(Duration::from_millis(400));
        loop_draw(cx);
        let overlap = cx
            .debug_bounds("data-port-kind-0")
            .unwrap()
            .intersect(&cx.debug_bounds("data-port-default-set").unwrap());
        assert!(
            overlap.size.width > px(0.) && overlap.size.height > px(0.),
            "the Text row must overlap the default checkbox"
        );

        cx.simulate_keystrokes("escape");
        loop_draw(cx);
        assert_eq!(state(cx), (Scalar::Integer, false, false));
        assert!(cx.debug_bounds("dropdown-menu").is_none());
        assert!(cx.debug_bounds("data-port-kind-0").is_none());
        // Click the old row in the first closing frame, before advancing the clock.
        cx.simulate_click(overlap.center(), Default::default());
        loop_draw(cx);
        let after_click = state(cx);

        cx.executor().advance_clock(Duration::from_millis(400));
        loop_draw(cx);
        click_on(cx, "data-port-apply");
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let [input] = draft.document().variables() else {
                panic!("the dismissed picker must leave a committable input: {after_click:?}");
            };
            assert_eq!(
                (
                    after_click,
                    input.ty,
                    draft.document().saved_value(&input.id)
                ),
                ((Scalar::Integer, false, false), Scalar::Integer, None)
            );
            assert_eq!((&*input.name, input.scope), ("Order count", Scope::Input));
            assert_eq!(draft.editor().undo_depth(), 1);
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("order-count.lwflow");
        cx.simulate_keystrokes("ctrl-shift-s");
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        loop_draw(cx);
        cx.simulate_keystrokes("ctrl-o");
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        loop_draw(cx);
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let [input] = draft.document().variables() else {
                panic!("the reopened workflow must declare one input");
            };
            assert_eq!(draft.path(), Some(path.canonicalize().unwrap().as_path()));
            assert_eq!(input.ty, Scalar::Integer);
            assert_eq!(draft.document().saved_value(&input.id), None);
            assert!(!draft.editor().can_undo());
        });
    }

    #[gpui::test]
    fn data_type_popup_matches_its_field_and_leaves_the_footer_clear(app: &mut TestAppContext) {
        for locale in [Locale::En, Locale::Vi] {
            for extent in [(352., 480.), (640., 480.), (1440., 900.)] {
                let (_, cx) = mount(
                    app,
                    json!([log("arrival", "Delivery queued")]),
                    locale,
                    extent,
                );
                if cx.debug_bounds("right-panel-tabs").is_none() {
                    click_on(cx, "toggle-properties");
                }
                click_on(cx, "lower-data");
                click_on(cx, "data-add-input");
                cx.simulate_input(match locale {
                    Locale::Vi => "Mã giao hàng",
                    _ => "Delivery reference",
                });
                cx.simulate_keystrokes("tab down");
                loop_draw(cx);

                let fields = cx.debug_bounds("data-port-fields").unwrap();
                let trigger = cx.debug_bounds("data-port-type-select").unwrap();
                let popup = cx.debug_bounds("dropdown-menu").unwrap();
                let apply = cx.debug_bounds("data-port-apply").unwrap();
                assert_eq!(popup.left(), trigger.left(), "{locale:?}, {extent:?}");
                assert_eq!(
                    popup.size.width, trigger.size.width,
                    "{locale:?}, {extent:?}"
                );
                assert_eq!(fields.intersect(&popup), popup, "{locale:?}, {extent:?}");
                assert!(popup.bottom() < apply.top(), "{locale:?}, {extent:?}");
                assert!(popup.contains(&cx.debug_bounds("data-port-kind-0").unwrap().center()));

                cx.simulate_keystrokes("end");
                loop_draw(cx);
                assert!(popup.contains(&cx.debug_bounds("data-port-kind-6").unwrap().center()));
                cx.simulate_keystrokes("escape");
                loop_draw(cx);
                assert!(cx.debug_bounds("dropdown-menu").is_none());
                assert!(cx.debug_bounds("data-port-form").is_some());
            }
        }
    }

    #[gpui::test]
    fn narrow_data_input_keeps_the_default_checkbox_reachable(app: &mut TestAppContext) {
        for (locale, name, boolean, default_label) in [
            (
                Locale::En,
                "Order confirmed",
                "Yes or no",
                "Set default for input",
            ),
            (
                Locale::Vi,
                "Đã xác nhận",
                "Có hoặc không",
                "Đặt mặc định cho đầu vào",
            ),
        ] {
            let (studio, cx) = mount(
                app,
                json!([log("arrival", "Delivery queued")]),
                locale,
                (352., 480.),
            );
            cx.simulate_accessibility_activation();
            if cx.debug_bounds("right-panel-tabs").is_none() {
                click_on(cx, "toggle-properties");
            }
            click_on(cx, "lower-data");
            click_on(cx, "data-add-input");
            cx.simulate_input(name);
            loop_draw(cx);
            let heading = cx.debug_bounds("data-port-heading").unwrap();
            assert!(heading.size.height <= px(metrics::TITLE_LINE), "{locale:?}");

            cx.simulate_keystrokes("tab down home down down down down enter");
            cx.executor().advance_clock(Duration::from_millis(400));
            loop_draw(cx);
            assert_eq!(
                studio.read_with(cx, |s, _| s.add_port_type_test_state()),
                (Scalar::Boolean, false, false)
            );

            cx.simulate_keystrokes("enter");
            loop_draw(cx);
            let popup = cx.debug_bounds("dropdown-menu").unwrap();
            let selected = cx.debug_bounds("data-port-kind-4").unwrap();
            assert_eq!(popup.intersect(&selected), selected, "{locale:?}");
            let tree: Wire =
                cx.update(|w, _| serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap());
            let mut aria = tree["nodes"]
                .as_object()
                .unwrap()
                .values()
                .map(|node| &node["aria"]);
            assert!(
                aria.clone()
                    .any(|a| a["role"] == "ComboBox" && a["value"] == boolean)
            );
            assert!(
                aria.clone()
                    .any(|a| a["role"] == "MenuItemRadio" && a["label"] == boolean)
            );
            assert!(aria.any(|a| a["role"] == "CheckBox" && a["label"] == default_label));

            cx.simulate_keystrokes("escape");
            cx.executor().advance_clock(Duration::from_millis(400));
            loop_draw(cx);
            let fields = cx.debug_bounds("data-port-fields").unwrap();
            cx.simulate_event(gpui::ScrollEvent {
                position: fields.center(),
                delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-280.))),
                modifiers: Default::default(),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            });
            loop_draw(cx);
            let checkbox = cx.debug_bounds("data-port-default-set").unwrap();
            let field = cx.debug_bounds("data-port-type-select").unwrap();
            assert_eq!(fields.intersect(&checkbox), checkbox, "{locale:?}");
            assert!(checkbox.right() <= field.right(), "{locale:?}");
            assert!(fields.bottom() <= cx.debug_bounds("data-port-apply").unwrap().top());

            click_on(cx, "data-port-default-set");
            assert_eq!(
                studio.read_with(cx, |s, _| s.add_port_type_test_state()),
                (Scalar::Boolean, false, true)
            );
            click_on(cx, "data-port-default-set");
            studio.read_with(cx, |s, _| {
                assert_eq!(
                    s.add_port_type_test_state(),
                    (Scalar::Boolean, false, false)
                );
                let draft = s.document.editable().unwrap();
                assert!(draft.document().variables().is_empty());
                assert_eq!(draft.editor().undo_depth(), 0);
            });
            click_on(cx, "data-port-apply");
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                let [input] = draft.document().variables() else {
                    panic!("Add must create exactly one workflow input");
                };
                assert_eq!(
                    (&*input.name, input.scope, input.ty),
                    (name, Scope::Input, Scalar::Boolean)
                );
                assert_eq!(draft.document().saved_value(&input.id), None);
                assert_eq!(draft.editor().undo_depth(), 1);
            });
        }
    }

    #[gpui::test]
    fn compact_data_type_popup_stays_inside_the_form(app: &mut TestAppContext) {
        let (studio, cx) = mount(
            app,
            json!([log("arrival", "Delivery queued")]),
            Locale::Vi,
            (640., 480.),
        );
        if cx.debug_bounds("right-panel-tabs").is_none() {
            click_on(cx, "toggle-properties");
        }
        click_on(cx, "lower-data");
        click_on(cx, "data-add-input");
        cx.simulate_input("Mã giao hàng");
        cx.simulate_keystrokes("tab down");
        cx.executor().advance_clock(Duration::from_millis(400));
        loop_draw(cx);

        let form = cx.debug_bounds("data-port-form").unwrap();
        let popup = cx.debug_bounds("dropdown-menu").unwrap();
        assert_eq!(
            form.intersect(&popup),
            popup,
            "popup {popup:?}, form {form:?}"
        );

        cx.simulate_keystrokes("end");
        loop_draw(cx);
        assert!(popup.contains(&cx.debug_bounds("data-port-kind-6").unwrap().center()));
        cx.simulate_resize(size(px(640.), px(380.)));
        loop_draw(cx);
        let form = cx.debug_bounds("data-port-form").unwrap();
        let popup = cx.debug_bounds("dropdown-menu").unwrap();
        assert_eq!(form.intersect(&popup), popup);
        assert!(popup.contains(&cx.debug_bounds("data-port-kind-6").unwrap().center()));
        cx.simulate_keystrokes("home");
        loop_draw(cx);
        let first = cx.debug_bounds("data-port-kind-0").unwrap();
        cx.simulate_event(gpui::ScrollEvent {
            position: popup.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-160.))),
            modifiers: Default::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        loop_draw(cx);
        assert!(cx.debug_bounds("data-port-kind-0").unwrap().top() < first.top());
        assert!(popup.contains(&cx.debug_bounds("data-port-kind-6").unwrap().center()));
        cx.simulate_keystrokes("home");
        loop_draw(cx);
        assert!(popup.contains(&cx.debug_bounds("data-port-kind-0").unwrap().center()));

        let dismiss = cx.debug_bounds("data-port-cancel").unwrap().center();
        assert!(!popup.contains(&dismiss));
        click_on(cx, "data-port-cancel");
        cx.executor().advance_clock(Duration::from_millis(400));
        loop_draw(cx);
        assert!(cx.debug_bounds("dropdown-menu").is_none());
        assert!(cx.debug_bounds("data-port-form").is_some());
        cx.simulate_keystrokes("down end enter");
        cx.executor().advance_clock(Duration::from_millis(400));
        loop_draw(cx);
        assert!(cx.debug_bounds("dropdown-menu").is_none());
        assert!(cx.debug_bounds("data-port-form").is_some());
        assert_eq!(
            studio.read_with(cx, |s, _| s.add_port_type_test_state()),
            (Scalar::Date, false, false)
        );
    }

    #[gpui::test]
    fn log_uses_a_reopened_input_default_and_refuses_an_invalid_replacement(
        app: &mut TestAppContext,
    ) {
        use lensweft_editor::{MessagePart, SavedValue};

        let (studio, cx) = mount(app, json!([]), Locale::En, (1440., 900.));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("order-log.lwflow");
        if cx.debug_bounds("right-panel-tabs").is_none() {
            click_on(cx, "toggle-properties");
        }
        click_on(cx, "lower-data");
        click_on(cx, "data-add-input");
        cx.simulate_input("Order");
        loop_draw(cx);
        cx.simulate_keystrokes("tab down");
        loop_draw(cx);
        assert!(cx.debug_bounds("data-port-kind-0").is_some());
        cx.simulate_keystrokes("enter");
        cx.executor().advance_clock(Duration::from_millis(400));
        loop_draw(cx);
        assert!(cx.debug_bounds("data-port-kind-0").is_none());
        assert!(cx.debug_bounds("data-port-default-value").is_none());
        click_on(cx, "data-port-default-set");
        loop_draw(cx);
        assert!(cx.debug_bounds("data-port-default-value").is_some());
        cx.simulate_input("A-17");
        loop_draw(cx);
        click_on(cx, "data-port-apply");
        let input = studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            let [input] = draft.document().variables() else {
                panic!("Data should declare one input");
            };
            assert_eq!(
                (&*input.name, input.scope, input.ty),
                ("Order", Scope::Input, Scalar::Text)
            );
            assert_eq!(
                draft.document().saved_value(&input.id),
                Some(&SavedValue::Text("A-17".into()))
            );
            assert_eq!(draft.editor().undo_depth(), 1);
            input.id.clone()
        });

        click_on(cx, "right-properties-tab");
        click_on(cx, "designer-scroll");
        cx.simulate_keystrokes("a l o g enter");
        loop_draw(cx);
        assert!(cx.debug_bounds("log-add-fields").is_some());
        cx.simulate_input("Order ");
        cx.simulate_keystrokes("shift-[->{");
        cx.simulate_input("z");
        loop_draw(cx);
        assert!(cx.debug_bounds("log-data-empty").is_some());
        assert!(cx.debug_bounds("log-choice-0").is_none());
        cx.simulate_keystrokes("backspace");
        loop_draw(cx);
        assert!(
            cx.debug_bounds("log-choice-0").is_some(),
            "deleting z should restore the choices for the opening brace"
        );
        cx.simulate_keystrokes("backspace");
        loop_draw(cx);
        assert!(cx.debug_bounds("log-choice-0").is_none());
        assert!(cx.debug_bounds("log-data-empty").is_none());

        cx.simulate_keystrokes("shift-[->{");
        loop_draw(cx);
        assert!(cx.debug_bounds("log-choice-0").is_some());
        cx.simulate_keystrokes("escape");
        loop_draw(cx);
        assert!(cx.debug_bounds("log-choice-0").is_none());
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Order ");
        cx.simulate_keystrokes("shift-[->{");
        cx.simulate_input("ordz");
        loop_draw(cx);
        assert!(cx.debug_bounds("log-data-empty").is_some());
        cx.simulate_keystrokes("backspace");
        loop_draw(cx);
        assert!(cx.debug_bounds("log-choice-0").is_some());
        cx.simulate_keystrokes("enter");
        cx.simulate_input(" queued");
        loop_draw(cx);
        assert!(cx.debug_bounds("log-chip-0").is_some());
        click_on(cx, "commit-insert");
        let body = |cx: &VisualTestContext, depth| {
            studio.read_with(cx, |s, _| {
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), depth);
                draft.document().body().to_vec()
            })
        };
        let added = body(cx, 2);
        let [Node::Action { id: log_id, action }] = added.as_slice() else {
            panic!("Add should insert one Log step");
        };
        assert_eq!((action.id(), action.version()), ("system.log", 1));
        let Action::Catalog(action) = action else {
            panic!("Log should be a catalog action");
        };
        assert_eq!(
            action.message_parts().unwrap(),
            [
                MessagePart::Literal("Order ".into()),
                MessagePart::Text(input.clone()),
                MessagePart::Literal(" queued".into()),
            ]
        );

        click_on(cx, format!("steps-row-node-{}", log_id.as_str()).leak());
        cx.simulate_keystrokes("shift-f10 home enter");
        loop_draw(cx);
        assert!(cx.debug_bounds("apply-message").is_some());
        cx.simulate_keystrokes("end");
        cx.simulate_input("!");
        loop_draw(cx);
        click_on(cx, "apply-message");
        let edited = body(cx, 3);
        assert_ne!(edited, added);
        cx.simulate_keystrokes("ctrl-z");
        loop_draw(cx);
        assert_eq!(body(cx, 2), added);
        cx.simulate_keystrokes("ctrl-shift-z");
        loop_draw(cx);
        assert_eq!(body(cx, 3), edited);

        let authored =
            studio.read_with(cx, |s, _| s.document.editable().unwrap().document().clone());
        cx.simulate_keystrokes("ctrl-shift-s");
        cx.simulate_new_path_selection(|_| Some(path.clone()));
        loop_draw(cx);
        let saved = std::fs::read(&path).unwrap();
        cx.simulate_keystrokes("ctrl-o");
        cx.simulate_path_prompt_response(|_| Some(vec![path.clone()]));
        loop_draw(cx);
        let expected_path = path.canonicalize().unwrap();
        studio.read_with(cx, |s, _| {
            let draft = s.document.editable().unwrap();
            assert_eq!(draft.path(), Some(expected_path.as_path()));
            assert_eq!(draft.document(), &authored);
            assert!(!draft.is_dirty() && !draft.editor().can_undo());
        });
        assert_eq!(std::fs::read(&path).unwrap(), saved);

        click_on(cx, "runtime-v1-run");
        loop_finish(cx);
        assert!(cx.debug_bounds("runtime-v1-setup-aperture").is_none());
        assert!(cx.debug_bounds("run-results-old").is_none());
        assert!(cx.debug_bounds("run-log-entry-1").is_some());
        assert!(loop_tree(cx).contains("Order A-17 queued!"));
        let generation = studio.read_with(cx, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(report.terminal, runtime_v1::Terminal::Succeeded);
            assert_eq!(report.log.entries.len(), 1);
            assert_eq!(
                (
                    &report.log.entries[0].node,
                    report.log.entries[0].text.as_str()
                ),
                (log_id, "Order A-17 queued!")
            );
            s.in_memory_generation
        });

        click_on(cx, "lower-data");
        click_on(cx, format!("data-item-{}", input.as_str()).leak());
        click_on(cx, "data-saved-ask");
        studio.read_with(cx, |s, _| {
            assert_eq!(
                s.document
                    .editable()
                    .unwrap()
                    .document()
                    .saved_value(&input),
                None
            );
        });
        click_on(cx, "lower-results");
        assert!(cx.debug_bounds("run-results-old").is_some());
        assert!(loop_tree(cx).contains("From before your last change"));

        cx.executor().advance_clock(Duration::from_secs(2));
        click_on(cx, "runtime-v1-run");
        assert!(cx.debug_bounds("runtime-v1-setup-aperture").is_some());
        assert!(
            cx.debug_bounds(format!("runtime-v1-input-{}", input.as_str()).leak())
                .is_some()
        );
        // Paste an over-limit value as one input event.
        let invalid = "x".repeat(lensweft_runtime::portable_text::MAX_TEXT_BYTES + 1);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(invalid));
        cx.simulate_keystrokes("ctrl-v");
        loop_draw(cx);
        click_on(cx, "runtime-v1-submit");
        assert!(
            cx.debug_bounds(format!("runtime-v1-error-{}", input.as_str()).leak())
                .is_some()
        );
        assert!(loop_tree(cx).contains("This text is too long."));
        studio.read_with(cx, |s, _| {
            assert_eq!(s.in_memory_generation, generation);
            assert!(s.in_memory.as_ref().unwrap().active.is_none());
        });
        cx.simulate_keystrokes("escape");
        loop_draw(cx);
        click_on(cx, "lower-results");
        assert!(cx.debug_bounds("run-results-old").is_some());
    }

    /// On a bar that also holds the window buttons, and in a window too low for
    /// that bar.
    fn stop_stays_beside_our_own_window_buttons(
        studio: &Entity<Studio>,
        cx: &mut VisualTestContext,
        extent: (f32, f32),
    ) {
        studio.update(cx, |s, _| s.own_frame = true);
        for (width, height) in [(1440., 900.), (640., 430.), (640., 400.), (640., 320.)] {
            cx.simulate_resize(size(px(width), px(height)));
            loop_draw(cx);
            loop_draw(cx);
            let at = format!("{width}x{height}");
            let buttons = cx.debug_bounds("window-buttons").expect("window buttons");
            assert_eq!(
                (buttons.top(), buttons.right()),
                (px(0.), px(width)),
                "{at}"
            );
            assert!(
                cx.debug_bounds("window-strip").is_none(),
                "{at}: the bar stays"
            );
            let stop = cx.debug_bounds("runtime-v1-toolbar-stop");
            let stop = stop.unwrap_or_else(|| panic!("{at}: no Stop"));
            assert!(
                stop.bottom() <= px(height) && !stop.intersects(&buttons),
                "{at}: {stop:?}"
            );
            assert!(stop.right() + px(12.) <= buttons.left() || stop.top() >= buttons.bottom());
        }
        studio.update(cx, |s, _| s.own_frame = false);
        cx.simulate_resize(size(px(extent.0), px(extent.1)));
        loop_draw(cx);
    }

    #[gpui::test]
    fn a_long_wait_shows_its_time_left_and_a_stop_keeps_the_log(app: &mut TestAppContext) {
        for (locale, extent, waiting, left) in [
            (Locale::En, (1440., 900.), "Waiting", " min "),
            (Locale::Vi, (640., 430.), "Đang chờ", " phút "),
        ] {
            let body = json!([
                log("say", "before"),
                wait("hold", 3_600_000),
                log("after", "never")
            ]);
            let (studio, cx) = mount(app, body, locale, extent);
            studio.update_in(cx, |s, w, c| {
                s.document.editable_mut().unwrap().view = View::Flowchart;
                if locale == Locale::En {
                    s.toggle_focus(w, c);
                }
                c.notify();
            });
            loop_draw(cx);
            open_run_setup(&studio, cx);
            loop_draw(cx);
            // Holding the first event puts the worker on its own thread.
            let (reached, worker_reached) = mpsc::channel();
            let (resume, worker_resume) = mpsc::channel();
            studio.read_with(cx, |s, _| {
                *s.in_memory.as_ref().unwrap().worker_pause.borrow_mut() =
                    Some(progress::WorkerPause {
                        after: 0,
                        reached,
                        resume: worker_resume,
                    });
            });
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            let patience = Duration::from_secs(10);
            worker_reached.recv_timeout(patience).unwrap();
            resume.send(()).unwrap();
            let status = |studio: &Entity<Studio>, cx: &mut VisualTestContext| {
                studio.read_with(cx, |s, _| {
                    s.in_memory.as_ref().unwrap().execution_status(s).unwrap()
                })
            };
            let started = Instant::now();
            while status(&studio, cx) != ExecutionStatus::Waiting {
                assert!(started.elapsed() < patience, "the run never waited");
                std::thread::sleep(Duration::from_millis(5));
                cx.executor().advance_clock(Duration::from_millis(20));
                loop_draw(cx);
            }
            cx.executor().advance_clock(Duration::from_millis(300));
            loop_draw(cx);
            assert!(cx.debug_bounds("run-progress-step-hold").is_some());
            let shown = studio.read_with(cx, |s, _| {
                s.in_memory.as_ref().unwrap().time_left(s).unwrap()
            });
            assert!(shown.contains(left), "{shown}");
            let tree = loop_tree(cx);
            assert!(tree.contains(waiting) && tree.contains(&shown), "{shown}");

            // Progress stays inside the window and clear of the usable canvas.
            for (width, height) in [extent, (520., 430.), (520., 360.)] {
                cx.simulate_resize(size(px(width), px(height)));
                loop_draw(cx);
                loop_draw(cx);
                let progress = cx.debug_bounds("run-progress").unwrap();
                let camera = cx.debug_bounds("designer-camera-strip").unwrap();
                assert!(progress.right() <= px(width) && progress.bottom() <= px(height));
                assert!(!progress.intersects(&camera), "{progress:?} {camera:?}");
                assert!(camera.right() <= px(width) && camera.bottom() <= px(height));
                studio.read_with(cx, |s, _| {
                    let canvas = s.clear_view();
                    assert!(canvas.size.width > px(0.) && canvas.size.height > px(0.));
                    assert!(!canvas.intersects(&progress), "{canvas:?} {progress:?}");
                });
                assert!(cx.debug_bounds("lower-bar").is_none());
            }
            stop_stays_beside_our_own_window_buttons(&studio, cx, extent);

            studio.update_in(cx, |s, w, c| s.stop_in_memory(w, c));
            assert_eq!(status(&studio, cx), ExecutionStatus::Stopping);
            assert_eq!(
                worker_reached.recv_timeout(patience),
                Err(mpsc::RecvTimeoutError::Disconnected)
            );
            loop_finish(cx);
            assert!(loop_tree(cx).contains(ExecutionStatus::Stopped.label(locale)));
            assert!(cx.debug_bounds("run-progress").is_none());
            assert!(cx.debug_bounds("result-viewer").is_some());
            assert!(cx.debug_bounds("run-log-entry-1").is_some());
            assert!(cx.debug_bounds("run-log-entry-2").is_none());
            let dock = cx.debug_bounds("right-panel-content").unwrap();
            let canvas = cx.debug_bounds("designer-scroll").unwrap();
            assert!(canvas.right() <= dock.left());
            if locale == Locale::En {
                assert!(studio.read_with(cx, |s, _| s.workbench.focus));
                assert!(cx.debug_bounds("toggle-actions").is_none());
                let selected =
                    studio.read_with(cx, |s, _| s.document.editable().unwrap().selected.clone());
                click_on(cx, "right-properties-tab");
                assert!(cx.debug_bounds("result-viewer").is_none());
                let properties = cx.debug_bounds("properties-scroll").unwrap();
                let canvas = cx.debug_bounds("designer-scroll").unwrap();
                assert!(canvas.size.width > px(0.) && canvas.right() <= properties.left());
                studio.update_in(cx, |s, w, c| {
                    assert!(s.workbench.focus);
                    assert!(w.focused(c).unwrap().is_rendered(w));
                    assert!(
                        s.panel_focus[DockPanel::Properties as usize].contains_focused(w, c)
                    );
                });
                click_on(cx, "lower-results");
                assert!(cx.debug_bounds("run-log-entry-1").is_some());
                assert!(cx.debug_bounds("run-log-entry-2").is_none());
                click_on(cx, "right-properties-tab");
                click_on(cx, "toggle-properties");
                assert!(cx.debug_bounds("properties-scroll").is_none());
                assert!(cx.debug_bounds("right-panel-tabs").is_none());
                studio.update_in(cx, |s, w, _| {
                    assert!(s.focus.is_focused(w));
                    assert!(s.workbench.focus);
                    assert_eq!(s.document.editable().unwrap().selected, selected);
                });
            }
        }
    }

    #[gpui::test]
    fn waits_of_a_day_are_refused_with_a_way_out(app: &mut TestAppContext) {
        let body = json!([log("say", "never"), wait("day", 86_400_000)]);
        let (studio, cx) = mount(app, body, Locale::En, (1440., 900.));
        cx.simulate_keystrokes("ctrl-f5");
        loop_finish(cx);
        studio.read_with(cx, |s, _| {
            let report = s.last_report().unwrap();
            assert_eq!(
                report.terminal,
                runtime_v1::Terminal::Rejected(runtime_v1::Failure::WaitsTooLong)
            );
            assert_eq!(report.rejected_node, Some(Id::new("day").unwrap()));
        });
        assert!(cx.debug_bounds("run-results-next").is_some());
        assert!(loop_tree(cx).contains("Shorten or remove a Wait step."));
    }

    #[gpui::test]
    fn a_business_exception_has_its_own_name_in_every_place(app: &mut TestAppContext) {
        for (locale, ended, failed) in [
            (Locale::En, "Ended: business exception", "Failed"),
            (Locale::Vi, "Kết thúc: ngoại lệ nghiệp vụ", "Thất bại"),
        ] {
            let inputs = json!({"code":text("NO_INVOICE"),"message":text("Ask the supplier")});
            let raise = step("raise", "queue.raise_business", 1, inputs);
            let (studio, cx) = mount(app, json!([raise]), locale, (1440., 900.));
            let kept = tempfile::tempdir().unwrap();
            let log = Rc::new(crate::run_log::Keeper::open(kept.path().into()));
            studio.update(cx, |s, _| s.run_log = Some(log.clone()));
            cx.simulate_keystrokes("ctrl-f5");
            loop_finish(cx);
            studio.read_with(cx, |s, _| {
                let summary = s.results_summary().unwrap();
                assert_eq!(
                    summary.terminal_mark(&Id::new("raise").unwrap()),
                    Some(run_summary::TerminalMark::Raised)
                );
            });
            let tree = loop_tree(cx);
            let reason = match locale {
                Locale::En => "NO_INVOICE: Ask the supplier",
                Locale::Vi => "NO_INVOICE: Ask the supplier",
            };
            assert!(tree.contains(ended) && tree.contains(reason));
            let canvas = cx.debug_bounds("designer-scroll").unwrap();
            let dock = cx.debug_bounds("right-panel-content").unwrap();
            assert!(canvas.right() <= dock.left());
            assert!(log.flush(Duration::from_secs(10)));
            click_on(cx, "results-tab-earlier");
            cx.executor().advance_clock(Duration::from_secs(1));
            loop_draw(cx);
            assert!(cx.debug_bounds("run-list-row-0").is_some());
            let tree = loop_tree(cx);
            assert!(tree.contains(&format!("{ended} ")), "Earlier runs: {ended}");
            assert!(!tree.contains(failed), "{failed}");
        }
    }

    #[gpui::test]
    fn a_workflow_stop_keeps_its_exact_id_and_visible_step_in_history(app: &mut TestAppContext) {
        for inside in [false, true] {
            let stop = json!({"id":"finish","kind":"stop","version":1,"label":"Enough"});
            let call = json!({"id":"call","kind":"call","version":1,"subflow":"child",
                "inputs":{},"outputs":{}});
            let subflows = if inside {
                json!([{"id":"child","name":"Child","layout":{"positions":{}},
                    "variables":[],"body":[stop]}])
            } else {
                json!([])
            };
            let step = if inside { call } else { stop };
            let draft = review3_editable(&json!({
                "schema_version":1,"workflow_id":"early","name":"Synthetic","revision":1,
                "resources":[],"subflows":subflows,"layout":{"positions":{}},"variables":[],
                "body":[log("say","begin"),step,wait("unreachable",86_400_000)]
            }));
            let (studio, cx) = loop_mount(app, draft, Locale::En, (1440., 900.));
            let kept = tempfile::tempdir().unwrap();
            let list = Rc::new(crate::run_log::Keeper::open(kept.path().into()));
            studio.update(cx, |s, _| s.run_log = Some(list.clone()));
            cx.simulate_keystrokes("ctrl-f5");
            loop_finish(cx);
            let status = ExecutionStatus::WorkflowStopped.label(Locale::En);
            assert_ne!(status, ExecutionStatus::Stopped.label(Locale::En));
            assert!(loop_tree(cx).contains(status));
            assert!(list.flush(Duration::from_secs(10)));
            let runs = list.snapshot().runs;
            assert_eq!(runs.len(), 1);
            let run = &runs[0];
            assert_eq!(
                (run.end, run.error),
                (crate::run_log::End::WorkflowStopped, None)
            );
            assert_eq!(run.stop_id.as_ref().unwrap().as_str(), "finish");
            let at = run.step.as_ref().unwrap();
            assert_eq!(at.number, 2);
            assert_eq!(at.name, if inside { "Child" } else { "Enough" });
            assert_eq!((run.rows_read, run.rows_made), (None, None));
        }
    }

    #[gpui::test]
    fn a_run_that_ends_while_it_is_being_stopped_is_a_stopped_one(app: &mut TestAppContext) {
        let (studio, cx) = mount(app, json!([log("say", "done")]), Locale::En, (1440., 900.));
        let kept = tempfile::tempdir().unwrap();
        let list = Rc::new(crate::run_log::Keeper::open(kept.path().into()));
        studio.update(cx, |s, _| s.run_log = Some(list.clone()));
        cx.simulate_keystrokes("ctrl-f5");
        let hold = studio.read_with(cx, |s, _| {
            s.in_memory.as_ref().unwrap().hold_terminal_delivery.clone()
        });
        hold.set(true);
        // The workflow is over, but the window does not know yet.
        cx.executor().advance_clock(Duration::from_millis(300));
        loop_draw(cx);
        cx.simulate_keystrokes("shift-f5");
        hold.set(false);
        loop_finish(cx);
        assert!(loop_tree(cx).contains("Stopped, "));
        assert!(list.flush(Duration::from_secs(10)));
        let runs = list.snapshot().runs;
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert_eq!((run.end, run.error), (crate::run_log::End::Stopped, None));
        assert!(run.stop_id.is_none());
        assert_eq!((run.rows_read, run.rows_made), (None, None));
    }

    #[gpui::test]
    fn step_log_shows_only_the_selected_steps_recorded_items(app: &mut TestAppContext) {
        for (locale, item) in [(Locale::En, "item"), (Locale::Vi, "phần tử")] {
            let say = step(
                "say",
                "system.log",
                1,
                json!({"message":{"kind":"variable","id":"file"}}),
            );
            let draft = review3_editable(&json!({
                "schema_version":1,"workflow_id":"loop_log","name":"Synthetic","revision":1,
                "resources":[],"subflows":[],"layout":{"positions":{}},
                "variables":[
                    {"id":"files","name":"Files","type":"List","scope":"local"},
                    {"id":"file","name":"File","type":"Text","scope":"local"}],
                "body":[loop_split("split","files","Alpha,Beta"),
                    {"kind":"for_each","id":"each","items":"files","item":"file",
                     "body":[say,log("other","unrelated")]}]
            }));
            let (studio, cx) = loop_mount(app, draft, locale, (1440., 900.));
            cx.simulate_keystrokes("ctrl-f5");
            loop_finish(cx);
            studio.update_in(cx, |s, w, c| s.open_results_over(w, c));
            loop_draw(cx);
            click_on(cx, "results-tab-steps");
            loop_draw(cx);
            click_on(cx, "run-summary-step-say");
            loop_draw(cx);
            let tree = loop_tree(cx);
            assert!(tree.contains(&format!("{item} 1. Alpha")));
            assert!(tree.contains(&format!("{item} 2. Beta")));
            let first = cx.debug_bounds("run-log-entry-1").unwrap();
            let second = cx.debug_bounds("run-log-entry-3").unwrap();
            assert!(first.top() < second.top());
            assert!(!tree.contains(&format!("{item} 1. unrelated")));
            assert!(cx.debug_bounds("run-log-entry-2").is_none());
            assert!(cx.debug_bounds("run-log-entry-4").is_none());
            click_on(cx, "run-summary-step-other");
            loop_draw(cx);
            assert!(loop_tree(cx).contains(&format!("{item} 1. unrelated")));
            assert!(cx.debug_bounds("run-log-entry-1").is_none());
        }
    }

    #[gpui::test]
    fn step_log_reports_run_omissions_even_without_retained_messages(app: &mut TestAppContext) {
        for (locale, notice) in [
            (Locale::En, "Some messages were omitted from the run log."),
            (Locale::Vi, "Nhật ký lần chạy đã lược bớt một số thông báo."),
        ] {
            // Properties shows the selected step's authored input alongside
            // Results. Use a runtime value so a leak can only come from the run.
            let items = ["x"; 128].join(",");
            let draft = review3_editable(&json!({
                "schema_version":1,"workflow_id":"full_log","name":"Synthetic","revision":1,
                "resources":[],"subflows":[],"layout":{"positions":{}},
                "variables":[
                    {"id":"payload","name":"Payload","type":"Text","scope":"local"},
                    {"id":"files","name":"Files","type":"List","scope":"local"},
                    {"id":"file","name":"File","type":"Text","scope":"local"}],
                "body":[{"kind":"action","id":"prepare","action":"text.trim","version":1,
                    "inputs":{"text":text(" omitted_payload ")},"outputs":{"text":"payload"}},
                    loop_split("split","files",&items),
                    {"kind":"for_each","id":"each","items":"files","item":"file",
                     "body":[log("fill","retained")]},step("last","system.log",1,
                         json!({"message":{"kind":"variable","id":"payload"}}))]
            }));
            let (studio, cx) = loop_mount(app, draft, locale, (1440., 900.));
            cx.simulate_keystrokes("ctrl-f5");
            loop_finish(cx);
            studio.read_with(cx, |s, _| {
                let log = &s.last_report().unwrap().log;
                assert_eq!((log.entries.len(), log.omitted), (128, 1));
            });
            studio.update_in(cx, |s, w, c| s.open_results_over(w, c));
            loop_draw(cx);
            click_on(cx, "results-tab-steps");
            loop_draw(cx);
            click_on(cx, "run-summary-step-last");
            loop_draw(cx);
            let tree = loop_tree(cx);
            assert!(tree.contains(notice));
            assert!(!tree.contains("omitted_payload"));
            assert!(cx.debug_bounds("run-log-entry-1").is_none());
            assert!(cx.debug_bounds("result-reading").is_none());
            click_on(cx, "run-summary-step-fill");
            loop_draw(cx);
            assert!(loop_tree(cx).contains(notice));
            assert!(cx.debug_bounds("run-log-entry-1").is_some());
        }
    }

    #[gpui::test]
    fn a_long_log_message_is_there_in_full_and_scrolls_with_the_keyboard(app: &mut TestAppContext) {
        let long = format!("L1_FIRST {}L1_LAST", "Đơn hàng số 2026 ".repeat(200));
        let raise = step(
            "raise",
            "queue.raise_business",
            1,
            json!({"code":text("STOP")}),
        );
        let body = json!([log("short", "brief"), log("long", &long), raise.clone()]);
        let (studio, cx) = mount(app, body, Locale::En, (640., 430.));
        cx.simulate_keystrokes("ctrl-f5");
        loop_finish(cx);
        // The reason of the end comes first, the log is one key further.
        cx.simulate_keystrokes("down");
        loop_draw(cx);
        assert!(cx.debug_bounds("run-log-entry-1").is_some());
        let tree = loop_tree(cx);
        assert!(tree.contains("L1_FIRST") && tree.contains("L1_LAST"));
        let reading = cx.debug_bounds("result-reading").unwrap();
        let entry = |cx: &mut VisualTestContext| cx.debug_bounds("run-log-entry-2").unwrap();
        assert!(entry(cx).bottom() > reading.bottom(), "control: it is long");
        // Tab reaches the text, End shows its end, Shift+Tab gives the list back.
        let list = cx.update(|w, c| w.focused(c)).unwrap();
        cx.simulate_keystrokes("tab end");
        loop_draw(cx);
        assert!(entry(cx).bottom() <= reading.bottom());
        cx.simulate_keystrokes("shift-tab");
        loop_draw(cx);
        assert!(cx.update(|w, _| list.is_focused(w)));
        studio.read_with(cx, |s, _| assert!(s.results_full()));
    }
}
