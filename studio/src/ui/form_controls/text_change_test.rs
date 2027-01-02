use super::*;
use crate::ui::form_controls::field::gallery::draw as settle;
use gpui::{TestAppContext, size};

#[test]
fn text_change_bounds_and_offsets() {
    let (a, b) = change("  Đơn 42  ", None).unwrap();
    assert_eq!(a.text, "··Đơn 42··");
    assert_eq!(b.text, "Đơn 42");
    let (a, b) = change("Á / Đơn / Á", Some(("Á", "Đơn"))).unwrap();
    assert_eq!(b.text, "Đơn / Đơn / Đơn");
    assert_eq!(b.spans.len(), 2);
    assert_eq!(&a.text[a.spans[1].clone()], "Á");
    assert_eq!(&b.text[b.spans[1].clone()], "Đơn");
    assert_eq!(change("aaa", Some(("aa", ""))).unwrap().1.text, "a");
    assert_eq!(change("   ", None).unwrap().1.text, "");
    assert!(change("xx", Some(("x", &"a".repeat(MAX_TEXT_BYTES)))).is_none());
    assert!(change("hello", Some(("", "x"))).is_none());
}

#[gpui::test]
fn mounted_text_change(app: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    for (id, _name, text) in [
        ("text.replace", "replace", "Order 42 is open"),
        ("text.trim", "trim", "  Minh Tran  "),
    ] {
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(1366.), px(720.)));
        let bytes=br#"{"schema_version":1,"workflow_id":"orders","name":"Daily orders","revision":1,"resources":[],"subflows":[],"layout":{"positions":{}},"variables":[],"body":[]}"#;
        let lensweft_editor::workflow::OpenedWorkflow::Editable(flow) =
            lensweft_editor::workflow::decode(bytes).unwrap()
        else {
            panic!("editable")
        };
        studio.update_in(cx, |s, w, c| {
            s.locale = Locale::En;
            s.apply_theme(false, c);
            s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
            s.workbench.prefs[Side::Right as usize].open = true;
            s.workbench.prefs[Side::Right as usize].size = 340;
            w.activate_window();
            w.focus(&s.focus, c);
            c.notify();
        });
        settle(cx);
        cx.simulate_keystrokes("a");
        settle(cx);
        cx.simulate_input(id);
        settle(cx);
        cx.simulate_keystrokes("enter");
        settle(cx);
        studio.update_in(cx, |s, w, c| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!("expected binding form")
            };
            assert_eq!(form.entry.id, id);
            assert_eq!(s.form_bounds(w).size.width, px(340.));
            for (key, value) in [("text", text), ("from", "open"), ("to", "closed")] {
                if let Some(row) = form
                    .rows
                    .iter()
                    .find(|r| r.field.role == FieldRole::Input && r.field.key == key)
                {
                    row.shown_input()
                        .unwrap()
                        .update(c, |input, c| input.restore_value(value, w, c));
                }
            }
            c.notify();
        });
        settle(cx);
        cx.simulate_input("Đ");
        settle(cx);
        let source = |s: &Studio, c: &App| {
            let Phase::Bindings(form) = &s.picker.as_ref().unwrap().phase else {
                panic!()
            };
            form.rows[0]
                .shown_input()
                .unwrap()
                .read(c)
                .value()
                .to_owned()
        };
        assert_ne!(studio.read_with(cx, source), text);
        cx.simulate_keystrokes("ctrl-z");
        settle(cx);
        assert_eq!(studio.read_with(cx, source), text);
        for dark in [false, true] {
            studio.update(cx, |s, c| {
                s.apply_theme(dark, c);
                c.notify();
            });
            settle(cx);
            assert!(cx.debug_bounds("text-change-preview").is_some(), "{id}");
            assert_eq!(
                studio.read_with(cx, |s, _| s
                    .document
                    .editable()
                    .unwrap()
                    .editor()
                    .undo_depth()),
                0
            );
            #[cfg(target_os = "linux")]
            if let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") {
                let img = cx.update(|w, _| w.render_to_image()).unwrap();
                let theme = if dark { "dark" } else { "light" };
                img.save(std::path::PathBuf::from(dir).join(format!("text-{_name}-{theme}.png")))
                    .unwrap();
            }
        }
    }
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn mounted_wave(app: &mut TestAppContext) {
    use lensweft_editor::workflow::{OpenedWorkflow, decode};
    let _head = crate::ui::form_controls::field::gallery::renderer(app);
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let out = std::env::var_os("LENSWEFT_FORM_GALLERY").map(std::path::PathBuf::from);
    let cases = [
        ("number.divide", "divide", "85", "2"),
        ("boolean.and", "both", "true", "false"),
        ("text.replace", "chip", "@", ""),
        (
            "system.notify",
            "notify",
            "Orders are ready",
            "42 orders were read",
        ),
        ("text.trim", "trim", "  Minh Tran  ", ""),
        ("text.replace", "replace", "Order 42 is open", ""),
        ("text.case", "case", "Hanoi", "upper"),
        ("text.compare", "compare", "Hanoi", "Han"),
        ("text.split", "split", "Hanoi,Hue,Da Nang", ","),
        (
            "text.sanitize_filename",
            "filename",
            "Report: July?.csv",
            "",
        ),
        ("number.add", "add", "36", "6"),
        ("number.subtract", "subtract", "54", "12"),
        ("number.multiply", "multiply", "7", "6"),
        ("number.remainder", "remainder", "85", "2"),
        ("number.abs", "abs", "-42", ""),
        ("number.negate", "negate", "42", ""),
        ("number.min", "min", "42", "60"),
        ("number.max", "max", "42", "60"),
        ("number.clamp", "clamp", "120", ""),
        ("boolean.or", "either", "false", "true"),
        ("boolean.not", "not", "true", ""),
        ("system.confirm", "confirm", "Send the report now?", ""),
        ("system.request_input", "ask", "", ""),
        ("system.log", "log", "Orders are ready", ""),
        ("text.format", "compose", "Hello, ", ""),
        ("control.if", "if", "", ""),
        ("boolean.and", "unknown", "", ""),
        (
            "text.replace",
            "long",
            "Đơn hàng đang open\nChờ xác nhận từ cửa hàng\nĐịa chỉ nhận tại Hà Nội",
            "",
        ),
        (
            "text.split",
            "many",
            "a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,q",
            ",",
        ),
        ("number.add", "ledger", "123456789012", "987654321012"),
        ("number.divide", "error", "85", "0"),
    ];
    for (id, name, a, b) in cases.into_iter().enumerate().filter_map(|(i, case)| {
        (out.is_some() || i < 4 || matches!(case.1, "ask" | "clamp")).then_some(case)
    }) {
        if std::env::var_os("LENSWEFT_W1_REVIEW").is_some()
            && !matches!(
                name,
                "compose" | "if" | "ask" | "confirm" | "log" | "clamp" | "trim" | "replace" | "add"
            )
        {
            continue;
        }
        let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
        cx.simulate_scale_factor_change(1.);
        cx.simulate_resize(size(px(1366.), px(720.)));
        let mut data: serde_json::Value =
            serde_json::from_slice(include_bytes!("../../fixtures/order-check.lwflow")).unwrap();
        data["variables"][0]["name"] = if name == "chip" {
            "Customer name from the previous delivery"
        } else {
            "Customer"
        }
        .into();
        data["variables"].as_array_mut().unwrap().push(
            serde_json::json!({"id":"answers","name":"Prior replies","scope":"local","type":"Record"}),
        );
        let OpenedWorkflow::Editable(flow) = decode(&serde_json::to_vec(&data).unwrap()).unwrap()
        else {
            panic!()
        };
        studio.update_in(cx, |s, w, c| {
            s.home = None;
            s.locale = Locale::En;
            s.apply_theme(false, c);
            s.replace_document(Document::Editable(Box::new(Draft::new(flow))), "", w, c);
            s.workbench.prefs[Side::Right as usize].open = true;
            s.workbench.prefs[Side::Right as usize].size = 340;
            w.activate_window();
            w.focus(&s.focus, c);
            let draft = s.document.editable_mut().unwrap();
            draft.selected = Some(Id::new("b").unwrap());
            let target = draft.target_after_selection();
            let Some(entry) = [2, 1]
                .into_iter()
                .find_map(|v| crate::catalog::registered_entry(id, v))
            else {
                panic!("{id}")
            };
            s.open_picker(target, w.focused(c), true, w, c);
            s.choose_entry(entry, w, c);
            c.notify();
        });
        settle(cx);
        studio.update_in(cx, |s, w, c| {
            let theme = s.theme();
            match &mut s.picker.as_mut().unwrap().phase {
                Phase::Bindings(form) => {
                    assert_eq!(form.entry.id, id);
                    if let Some(q) = &form.questions {
                        q.inputs()
                            .next()
                            .unwrap()
                            .update(c, |i, c| i.restore_value("Delivery note", w, c));
                    }
                    for row in &mut form.rows {
                        if row.field.role != FieldRole::Input {
                            continue;
                        }
                        let value = match row.field.key {
                            "text" | "title" | "value" | "left" => a,
                            "right" | "delimiter" | "mode" => b,
                            "operator" => "starts_with",
                            "min" => "0",
                            "max" => "100",
                            "from" => "open",
                            "to" => "closed",
                            "message" if id == "system.notify" => b,
                            "message" => a,
                            "timeout" => {
                                row.input = row.input.as_ref().unwrap().with_other_unit(
                                    wait_duration_units::Unit::Minutes,
                                    theme,
                                    Locale::En,
                                    c,
                                );
                                row.input
                                    .as_ref()
                                    .unwrap()
                                    .entity()
                                    .update(c, |input, _| input.set_stage_number(18.));
                                "1"
                            }
                            _ => continue,
                        };
                        if value == "@" {
                            let index = row
                                .choices
                                .iter()
                                .position(|(id, _)| id.as_str() == "n")
                                .unwrap();
                            row.pick(one_field::Picked::Data(index));
                        } else if let Some(input) = row.shown_input() {
                            input.update(c, |i, c| i.restore_value(value, w, c));
                        } else if let Some(i) = row.options.iter().position(|&s| s == value) {
                            row.pick(one_field::Picked::Fixed(i + 1));
                        }
                    }
                }
                Phase::Configure(_, form) => form.input.update(c, |i, c| i.restore_value(a, w, c)),
                _ => {}
            }
            c.notify();
        });
        if name == "compose" {
            cx.simulate_input(a);
            settle(cx);
            crate::studio::table_form::presses::press(cx, "compose-add-value");
            crate::studio::table_form::presses::choose(
                &studio,
                cx,
                crate::studio::table_form::Open::Rule(1, crate::studio::table_form::Part::Column),
                0,
            );
        } else if name == "if" {
            crate::studio::table_form::presses::choose_subject(&studio, cx, 2);
        } else if name == "ask" {
            cx.simulate_accessibility_activation();
            settle(cx);
            for key in ["question-add-0", "question-kind-1", "question-more-1"] {
                if key == "question-more-1" {
                    cx.update(|w, _| {
                        assert!(
                            w.debug_a11y_tree_json()
                                .unwrap()
                                .contains("Question 2, answer type, Yes / No")
                        )
                    });
                }
                let bounds = cx.debug_bounds(key).unwrap();
                cx.simulate_click(bounds.center(), Default::default());
                settle(cx);
                if key != "question-add-0" {
                    assert!(cx.debug_bounds("dropdown-menu").is_some());
                    if key == "question-more-1" {
                        let tree: serde_json::Value = cx.update(|w, _| {
                            serde_json::from_str(&w.debug_a11y_tree_json().unwrap()).unwrap()
                        });
                        for label in ["Required", "Show key"] {
                            let item = tree["nodes"]
                                .as_object()
                                .unwrap()
                                .values()
                                .map(|n| &n["aria"])
                                .find(|a| a["label"] == label)
                                .unwrap();
                            assert_ne!(item["role"], "MenuItemRadio", "{label}");
                        }
                    }
                    cx.simulate_keystrokes(if key == "question-kind-1" {
                        "home down enter"
                    } else {
                        "home enter"
                    });
                    cx.executor()
                        .advance_clock(std::time::Duration::from_millis(300));
                    settle(cx);
                }
                if key == "question-add-0" {
                    cx.simulate_input("Gift wrap?");
                    settle(cx);
                }
            }
            let optional = cx.debug_bounds("question-optional-1").unwrap();
            let more = cx.debug_bounds("question-more-1").unwrap();
            assert!(more.left() - optional.right() >= px(8.));
            studio.read_with(cx,|s,c|{
                let Phase::Bindings(form)=&s.picker.as_ref().unwrap().phase else {panic!()};
                let schema:serde_json::Value=serde_json::from_str(form.rows[0].literal().unwrap().read(c).value()).unwrap();
                assert_eq!(schema["fields"][1],serde_json::json!({"label":"Gift wrap?", "key":"gift_wrap_2", "type":"Boolean", "required":false}));
            });
        }
        settle(cx);
        cx.update(|w, c| {
            let s = studio.read(c);
            assert_eq!(s.form_bounds(w).size.width, px(340.), "{name}");
            assert_eq!(
                s.document.editable().unwrap().editor().undo_depth(),
                0,
                "{name}"
            );
        });
        let selector = match id {
            "text.format" => "compose-sketch",
            "control.if" => "condition-yes",
            "system.log" => "log-add-fields",
            "system.request_input" => "ask-stage",
            "system.notify" | "system.confirm" => "message-stage",
            _ if id.starts_with("text.") => "text-change-preview",
            _ => "scalar-stage",
        };
        assert!(cx.debug_bounds(selector).is_some(), "{id}");
        assert!(cx.debug_bounds("draft-menu").is_some(), "draft menu {id}");
        if name == "both" {
            for (body, data) in [
                ("segments-body-0", "logic-data-0"),
                ("segments-body-1", "logic-data-1"),
            ] {
                let group = cx.debug_bounds(body).unwrap();
                if let Some(button) = cx.debug_bounds(data) {
                    assert!(
                        group.right() <= button.left() && group.size.width > px(75.),
                        "segments {group:?}, data {button:?}"
                    );
                }
            }
        }
        if name == "clamp" && out.is_none() {
            use gpui::MouseButton::Left;
            for (value, key, edge) in [("0", "min", 0.97), ("200", "max", 0.03)] {
                studio.update_in(cx, |s, w, c| {
                    let Phase::Bindings(f) = &s.picker.as_ref().unwrap().phase else {
                        panic!()
                    };
                    for row in &f.rows {
                        let text = match row.field.key {
                            "value" => value,
                            "min" | "max" => "100",
                            _ => continue,
                        };
                        row.literal()
                            .unwrap()
                            .update(c, |i, c| i.restore_value(text, w, c));
                    }
                    c.notify();
                });
                settle(cx);
                let track = cx.debug_bounds("limit-strip").unwrap();
                let start = gpui::point(track.left() + track.size.width * edge, track.center().y);
                cx.simulate_mouse_down(start, Left, Default::default());
                for _ in 0..2 {
                    cx.simulate_mouse_move(track.center(), Some(Left), Default::default());
                    settle(cx);
                }
                cx.simulate_mouse_up(track.center(), Left, Default::default());
                settle(cx);
                studio.read_with(cx, |s, c| {
                    let Phase::Bindings(f) = &s.picker.as_ref().unwrap().phase else {
                        panic!()
                    };
                    let row = f.rows.iter().find(|r| r.field.key == key).unwrap();
                    assert_ne!(row.literal().unwrap().read(c).value(), "100", "{key}");
                });
            }
        }
        if name == "both" && out.is_none() {
            cx.update(|w, c| {
                let Phase::Bindings(f) = &studio.read(c).picker.as_ref().unwrap().phase else {
                    panic!()
                };
                let focus = f.rows[0].focus.clone();
                w.focus(&focus, c);
            });
            settle(cx);
            cx.simulate_keystrokes("enter");
            settle(cx);
            assert!(cx.debug_bounds("dropdown-menu").is_some());
            cx.simulate_keystrokes("home enter");
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(300));
            settle(cx);
            studio.read_with(cx, |s, _| {
                let Phase::Bindings(f) = &s.picker.as_ref().unwrap().phase else {
                    panic!()
                };
                assert_eq!(f.rows[0].selected().map(|(id, _)| id.as_str()), Some("u"));
            });
        }
        if let Some(dir) = &out {
            if matches!(name, "if" | "compose") {
                cx.update(|w, c| w.blur(c));
                settle(cx);
            }
            // Leave numeric editors to exercise the grouped display. The
            // focused editor intentionally shows its exact editable digits.
            if id.starts_with("number.") {
                studio.update_in(cx, |s, w, c| w.focus(&s.picker.as_ref().unwrap().cancel, c));
                settle(cx);
            }
            for saved in [false, true] {
                if saved {
                    if !matches!(name, "trim" | "add" | "replace") {
                        break;
                    }
                    studio.update_in(cx, |s, w, c| s.submit(w, c));
                    settle(cx);
                    let (bytes, selected) = studio.read_with(cx, |s, _| {
                        let draft = s.document.editable().unwrap();
                        assert_eq!(draft.editor().undo_depth(), 1, "add {id}");
                        (draft.workflow_bytes(), draft.selected.clone())
                    });
                    let Ok(OpenedWorkflow::Editable(flow)) = decode(&bytes) else {
                        panic!("reopen {id}")
                    };
                    studio.update_in(cx, |s, w, c| {
                        let mut draft = Draft::new(flow);
                        draft.selected = selected;
                        s.replace_document(Document::Editable(Box::new(draft)), "Saved", w, c);
                        c.notify();
                    });
                    settle(cx);
                    assert!(cx.debug_bounds("properties-menu").is_some(), "saved {id}");
                    assert_eq!(
                        studio.read_with(cx, |s, _| s
                            .document
                            .editable()
                            .unwrap()
                            .workflow_bytes()),
                        bytes
                    );
                }
                for (dark, suffix) in [(false, ""), (true, "-dark")] {
                    studio.update(cx, |s, c| {
                        s.apply_theme(dark, c);
                        c.notify();
                    });
                    settle(cx);
                    let prefix = if saved { "saved" } else { "wave" };
                    let image = cx.update(|w, _| w.render_to_image()).unwrap();
                    image
                        .save(dir.join(format!("{prefix}-{name}{suffix}.png")))
                        .unwrap();
                }
            }
        }
    }
}
