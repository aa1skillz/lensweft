use super::*;
use gpui::{AppContext, Render, TestAppContext, size};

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

struct Board;

fn literal(value: &str) -> Part<'_> {
    Part {
        value,
        earlier: false,
        focus: None,
    }
}

impl Render for Board {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::ui::shown_theme(cx).unwrap();
        let tone = t.tone(Family::Text);
        let card = |name: &'static str, content: Div, output: &'static str| {
            div()
                .w(px(340.))
                .h(px(338.))
                .flex_none()
                .rounded(px(14.))
                .bg(rgb(t.workspace))
                .p(px(18.))
                .flex()
                .flex_col()
                .gap(px(18.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            div()
                                .rounded(px(7.))
                                .bg(rgb(tone.fill))
                                .text_color(rgb(tone.ink))
                                .px(px(9.))
                                .py(px(5.))
                                .child("T"),
                        )
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(name),
                        )
                        .child(div().ml_auto().text_color(rgb(t.muted)).child("•••")),
                )
                .child(content)
                .child(
                    div()
                        .border_t_1()
                        .border_color(rgb(t.border))
                        .pt(px(14.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_color(rgb(t.muted)).child("Save as"))
                        .child(
                            div()
                                .rounded(px(7.))
                                .px(px(8.))
                                .py(px(4.))
                                .bg(rgb(tone.fill))
                                .text_color(rgb(tone.ink))
                                .child(output),
                        ),
                )
        };
        div()
            .size_full()
            .flex()
            .justify_center()
            .items_center()
            .gap(px(20.))
            .bg(rgb(t.ground))
            .text_color(rgb(t.ink))
            .font(crate::style::interface_font())
            .text_size(px(13.))
            .child(card(
                "Replace text",
                stage(
                    literal("Order 42 is open"),
                    Some([literal("open"), literal("closed")]),
                    "Status",
                    Locale::En,
                    t,
                ),
                "Status",
            ))
            .child(card(
                "Trim text",
                stage(
                    literal("  Minh Tran  "),
                    None,
                    "Trimmed text",
                    Locale::En,
                    t,
                ),
                "Trimmed text",
            ))
    }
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
    app.update(crate::ui::init_studio_kit);
    app.update(|cx| crate::ui::apply_theme(false, cx));
    let (_, cx) = app.add_window_view(|_, _| Board);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_resize(size(px(1366.), px(720.)));
    for dark in [false, true] {
        cx.update(|_, cx| crate::ui::apply_theme(dark, cx));
        for _ in 0..3 {
            cx.run_until_parked();
            cx.update(|w, cx| {
                w.refresh();
                w.draw(cx).clear(cx);
                w.simulate_next_frame(cx);
            });
        }
        assert!(cx.debug_bounds("stage-find").is_some());
        #[cfg(target_os = "linux")]
        if let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") {
            let img = cx.update(|w, _| w.render_to_image()).unwrap();
            let name = if dark {
                "text-dark.png"
            } else {
                "text-light.png"
            };
            img.save(std::path::PathBuf::from(dir).join(name)).unwrap();
        }
    }
}
