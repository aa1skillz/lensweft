use super::*;
use gpui::{TestAppContext, VisualTestContext, size};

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
    let _head = std::env::var_os("LENSWEFT_FORM_GALLERY").map(|_| {
        let h = gpui::HeadlessAppContext::with_platform(
            gpui_platform::current_platform(true).text_system(),
            std::sync::Arc::new(crate::style::Assets),
            gpui_platform::current_headless_renderer,
        );
        app.app = h.app.clone();
        app.foreground_executor = h.foreground_executor.clone();
        app.background_executor = h.background_executor.clone();
        app.dispatcher = h
            .background_executor
            .dispatcher()
            .as_test()
            .unwrap()
            .clone();
        h
    });
    app.update(|c| {
        crate::ui::init_studio_kit(c);
        bind_keys(c);
        crate::input::bind_keys(c);
    });
    let settle = |cx: &mut VisualTestContext| {
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, c| {
                w.refresh();
                w.draw(c).clear(c);
                w.simulate_next_frame(c);
            });
        }
    };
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
