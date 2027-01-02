//! The actual right panel. No browser, page or network is involved.
use super::*;
use crate::ui::form_controls::field::gallery::{draw, renderer};

const ADDRESS: &str = "https://orders.example/orders";

fn orders(read: bool) -> Draft {
    let mut body = vec![launch("open", "shop")];
    if read {
        let mut navigation = session_bindings("shop");
        navigation
            .inputs
            .insert("url".into(), Input::Text(ADDRESS.into()));
        body.push(step("orders", browser::NAVIGATE_ID, navigation));
    }
    let document = WorkflowDocument::with_variables(
        id("daily"),
        1,
        body,
        vec![Variable {
            id: id("shop"),
            name: "Shop window".into(),
            ty: Scalar::BrowserSession,
            scope: Scope::Local,
        }],
    )
    .unwrap();
    let mut draft = Draft::new(WorkflowDraft::new(
        "Daily orders",
        EditorSession::new(document),
    ));
    draft.selected = Some(id(if read { "orders" } else { "open" }));
    draft
}

fn panel<'a>(
    app: &'a mut TestAppContext,
    action: &'static str,
) -> (Entity<Studio>, &'a mut VisualTestContext) {
    app.update(|cx| {
        ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(1366.), px(720.)));
    cx.simulate_accessibility_activation();
    studio.update_in(cx, |s, w, c| {
        s.home = None;
        s.locale = Locale::En;
        s.replace_document(
            Document::Editable(Box::new(orders(action == browser::GET_TEXT_ID))),
            "",
            w,
            c,
        );
        w.activate_window();
        c.notify();
    });
    draw(cx);
    studio.update_in(cx, |s, w, c| {
        let at = s.document.editable().unwrap().target_after_selection();
        s.stage_entry(
            crate::catalog::registered_entry(action, 1).unwrap(),
            at,
            w,
            c,
        );
    });
    draw(cx);
    studio.update_in(cx, |s, w, c| {
        let handle = form(s).rows[0].focus.clone();
        s.stage_binding_choice(
            0,
            &handle,
            BindingChoiceIntent::Pick(one_field::Picked::Data(0)),
            w,
            c,
        );
    });
    draw(cx);
    assert!(studio.read_with(cx, |s, _| form(s).test_choice_id("session") == Some("shop")));
    (studio, cx)
}

fn capture(studio: &Entity<Studio>, cx: &mut VisualTestContext, stem: &str) {
    let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") else {
        return;
    };
    cx.simulate_mouse_move(point(px(30.), px(30.)), None, Default::default());
    for dark in [false, true] {
        studio.update(cx, |s, c| {
            s.apply_theme(dark, c);
            c.notify();
        });
        draw(cx);
        let name = format!("{stem}-{}.png", if dark { "dark" } else { "light" });
        cx.update(|w, _| w.render_to_image())
            .unwrap()
            .save(std::path::PathBuf::from(&dir).join(name))
            .unwrap();
    }
}

#[gpui::test]
fn mounted_web_address(app: &mut TestAppContext) {
    let _renderer = renderer(app);
    let (studio, cx) = panel(app, browser::NAVIGATE_ID);
    let before = state(&studio, cx);
    let (session, input) = studio.read_with(cx, |s, _| {
        (
            form(s).rows[0].focus.clone(),
            form(s).rows[1].literal().unwrap().clone(),
        )
    });
    capture(&studio, cx, "address-empty");
    focus(&studio, cx, &session);
    keys(cx, "tab");
    assert!(cx.update(|w, c| input.focus_handle(c).is_focused(w)));
    cx.update(|_, c| c.write_to_clipboard(gpui::ClipboardItem::new_string(ADDRESS.into())));
    keys(cx, "ctrl-v");
    assert_eq!(input.read_with(cx, |i, _| i.value().to_owned()), ADDRESS);
    keys(cx, "shift-tab");
    draw(cx);
    assert!(cx.debug_bounds("web-address-summary").is_some());
    capture(&studio, cx, "address");
    click(cx, "web-address-summary");
    assert!(cx.update(|w, c| input.focus_handle(c).is_focused(w)));
    assert!(cx.debug_bounds("web-address-summary").is_none());
    keys(cx, "ctrl-a");
    let long = format!("{ADDRESS}/{}?state=open", "international/".repeat(12));
    cx.update(|_, c| c.write_to_clipboard(gpui::ClipboardItem::new_string(long.clone())));
    keys(cx, "ctrl-v");
    focus(&studio, cx, &session);
    draw(cx);
    assert!(cx.update(|w, _| crate::ui::spoken(w.debug_a11y_tree_json()).contains(&long)));
    capture(&studio, cx, "address-long");
    let bounds = cx.debug_bounds("web-address-summary").unwrap();
    cx.simulate_mouse_move(bounds.center(), None, Default::default());
    draw(cx);
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    draw(cx);
    if let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") {
        cx.update(|w, _| w.render_to_image())
            .unwrap()
            .save(std::path::PathBuf::from(dir).join("address-hover.png"))
            .unwrap();
    }
    click(cx, "web-address-summary");
    keys(cx, "ctrl-z");
    assert_eq!(input.read_with(cx, |i, _| i.value().to_owned()), ADDRESS);
    cx.update(|w, c| {
        input.update(c, |i, c| {
            i.replace_and_mark_text_in_range(Some(0..ADDRESS.len()), "đơn", Some(0..3), w, c);
            assert!(i.is_composing());
            i.replace_text_in_range(None, "đơn hàng", w, c);
            assert_eq!(i.value(), "đơn hàng");
        })
    });
    assert_eq!(state(&studio, cx), before);
}

#[gpui::test]
fn mounted_web_place(app: &mut TestAppContext) {
    let _renderer = renderer(app);
    let (studio, cx) = panel(app, browser::GET_TEXT_ID);
    let before = state(&studio, cx);
    assert!(cx.debug_bounds(COPY_TRIGGER).is_none());
    assert!(cx.debug_bounds("web-role-menu").is_some());
    assert!(cx.debug_bounds("browser-target-name").is_some());
    capture(&studio, cx, "place-empty");
    let session = studio.read_with(cx, |s, _| form(s).rows[0].focus.clone());
    studio.update_in(cx, |s, w, c| {
        let place = target(s);
        place
            .name
            .update(c, |i, c| i.restore_value("Order summary", w, c));
        if let Some(result) = form(s).rows[2].active_local() {
            result
                .name
                .update(c, |i, c| i.restore_value("Summary", w, c));
        }
        w.focus(&session, c);
        c.notify();
    });
    draw(cx);
    assert_eq!(
        studio.read_with(cx, |s, c| target(s).origin.read(c).value().to_owned()),
        "https://orders.example"
    );
    draw(cx);
    capture(&studio, cx, "place");
    assert!(cx.debug_bounds("browser-target-scope-details").is_some());
    assert!(studio.read_with(cx, |s, c| target(s).parse(c).is_ok()));
    assert_eq!(state(&studio, cx), before);
}

#[gpui::test]
fn mounted_web_missing_address(app: &mut TestAppContext) {
    let _renderer = renderer(app);
    let (studio, cx) = panel(app, browser::NAVIGATE_ID);
    let before = state(&studio, cx);
    click(cx, "commit-insert");
    draw(cx);
    capture(&studio, cx, "address-error");
    studio.update_in(cx, |s, w, c| {
        assert!(
            form(s).rows[1]
                .literal()
                .unwrap()
                .focus_handle(c)
                .is_focused(w)
        );
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some("Enter the address of the page.")
        );
    });
    assert_eq!(state(&studio, cx), before);
}

#[gpui::test]
fn mounted_web_missing_words(app: &mut TestAppContext) {
    let _renderer = renderer(app);
    let (studio, cx) = panel(app, browser::GET_TEXT_ID);
    let before = state(&studio, cx);
    click(cx, "commit-insert");
    draw(cx);
    capture(&studio, cx, "place-error");
    studio.update_in(cx, |s, w, c| {
        assert!(target(s).name.focus_handle(c).is_focused(w));
        assert_eq!(
            s.picker.as_ref().unwrap().error,
            Some("Enter the words to read on the page.")
        );
    });
    assert_eq!(state(&studio, cx), before);
    click(cx, "web-role-menu");
    draw(cx);
    capture(&studio, cx, "place-menu");
    assert!(studio.read_with(cx, |s, _| target(s).role_open.get()));
}

#[gpui::test]
fn browser_lists_add_each_step_and_explain_a_missing_window(app: &mut TestAppContext) {
    crate::studio::step_shown::one_field_at_a_time::turn_off();
    assert!(one_field::lists());
    app.update(|cx| {
        ui::init_studio_kit(cx);
        bind_keys(cx);
        crate::input::bind_keys(cx);
    });
    for action in [
        browser::LAUNCH_ID,
        browser::NAVIGATE_ID,
        browser::WAIT_ID,
        browser::GET_TEXT_ID,
        browser::EXTRACT_TABLE_ID,
        browser::CLOSE_ID,
    ] {
        let launch = action == browser::LAUNCH_ID;
        for ready in [false, true] {
            if launch && ready {
                continue;
            }
            let (studio, cx) = app.add_window_view(|w, c| Studio::with_preferences(w, c, Err(())));
            cx.simulate_resize(size(px(1366.), px(720.)));
            studio.update_in(cx, |s, w, c| {
                s.home = None;
                w.activate_window();
                let draft = if ready {
                    orders(true)
                } else {
                    Draft::new(WorkflowDraft::new(
                        "Empty",
                        EditorSession::new(WorkflowDocument::new(id("empty"), 0, vec![]).unwrap()),
                    ))
                };
                s.replace_document(Document::Editable(Box::new(draft)), "", w, c);
                let at = s.document.editable().unwrap().target_after_selection();
                s.stage_entry(
                    crate::catalog::registered_entry(action, 1).unwrap(),
                    at,
                    w,
                    c,
                );
            });
            draw(cx);
            assert_eq!(studio.read_with(cx, |s, _| form(s).entry.id), action);
            if !ready && !launch {
                assert!(cx.debug_bounds("needed-first-0").is_some(), "{action}");
                assert_eq!(state(&studio, cx).1, 0);
                continue;
            }
            studio.update_in(cx, |s, w, c| {
                if ready {
                    let handle = form(s).rows[0].focus.clone();
                    s.stage_binding_choice(
                        0,
                        &handle,
                        BindingChoiceIntent::Pick(one_field::Picked::Data(0)),
                        w,
                        c,
                    );
                }
                for row in &form(s).rows {
                    let text = match row.field.key {
                        "profile" => "Synthetic",
                        "headless" => "true",
                        "url" => ADDRESS,
                        "timeout" => "1000",
                        _ => "",
                    };
                    if !text.is_empty()
                        && let Some(input) = row.literal()
                    {
                        input.update(c, |i, c| i.restore_value(text, w, c));
                    }
                    if let Some(place) = &row.browser_target {
                        place.name.update(c, |i, c| i.restore_value("Orders", w, c));
                    }
                }
                c.notify();
            });
            draw(cx);
            click(cx, "commit-insert");
            draw(cx);
            studio.read_with(cx, |s, _| {
                if launch {
                    assert!(s.check_words().is_none());
                    let node = s.document.editable().unwrap().selected_node().unwrap();
                    let mark = s.check_mark(node,false).expect("unavailable browser");
                    assert!(!mark.ended);
                }
                let draft = s.document.editable().unwrap();
                assert_eq!(draft.editor().undo_depth(), 1, "{action}: {:?}", s.picker.as_ref().and_then(|p| p.error));
                assert!(matches!(draft.selected_node(), Some(Node::Action { action: added, .. }) if added.id() == action), "{action}");
            });
            studio.update_in(cx, |s, _, _| {
                s.document.editable_mut().unwrap().undo().unwrap()
            });
            assert_eq!(state(&studio, cx).1, 0);
        }
    }
}

#[gpui::test]
fn browser_other_role_stays_open_through_listbox(app: &mut TestAppContext) {
    let (studio, cx) = panel(app, browser::GET_TEXT_ID);
    click(cx, "web-role-menu");
    draw(cx);
    keys(cx, "end enter");
    draw(cx);
    for text in ["list", "box"] {
        cx.simulate_input(text);
        draw(cx);
        studio.update_in(cx, |s, w, c| {
            let place = target(s);
            assert!(place.custom_role.get());
            assert!(place.role.focus_handle(c).is_focused(w));
            assert!(place.role.read(c).value().ends_with(text));
        });
    }
}
