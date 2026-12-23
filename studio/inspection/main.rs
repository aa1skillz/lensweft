//! Synthetic inspection only. This fixture is never launched by Studio.
use crate::catalog::Msg;
#[path = "../src/catalog.rs"]
pub mod catalog;
#[path = "../src/ui/value_preview.rs"]
pub mod value_preview;
mod inspection {
    include!("../src/ui/inspection.rs");
    include!("tests.rs");
    include!("../src/ui/inspection_heading_tests.rs");
}
#[path = "../src/style.rs"]
pub mod style;

use catalog::Locale;
use gpui::{App, Context, Window, WindowOptions, div, prelude::*, px, rgb};
use inspection::{Access, Inspection, Sample, Value::*, project_theme};
use style::{Theme, metrics};

fn fixture(locale: Locale, refreshed: bool) -> Sample {
    let a = [Text("007"), Integer(12), Boolean(true), Text("masked-a")];
    let b = [Text("Đỗ, An"), Integer(3), Null, Text("masked-b")];
    let c = [Text(""), Integer(-2), Boolean(false), Text("masked-c")];
    let mut rows = [(41, a.as_slice()), (72, b.as_slice()), (13, c.as_slice())];
    if refreshed {
        rows.reverse();
    }
    Sample::new(
        &[
            locale.label(Msg::InspectName),
            locale.label(Msg::InspectCount),
            locale.label(Msg::InspectActive),
            "masked",
        ],
        &[Access::Copy, Access::Copy, Access::Display, Access::Hidden],
        &rows,
    )
    .unwrap()
}

struct Fixture {
    table: Inspection,
    locale: Locale,
    dark: bool,
    comfortable: bool,
    refreshed: bool,
}

impl Fixture {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let locale = Locale::En;
        let table = Inspection::new(fixture(locale, false), locale, window, cx);
        table.focus(window, cx);
        Self {
            table,
            locale,
            dark: false,
            comfortable: true,
            refreshed: false,
        }
    }
}

impl Render for Fixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = if self.dark { Theme::DARK } else { Theme::LIGHT };
        let source_order = self.locale.label(Msg::Source(
            "Ctrl+0 Restore source order",
            "Ctrl+0 Khôi phục thứ tự dòng gốc",
        ));
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .bg(rgb(palette.workspace))
            .text_color(rgb(palette.ink))
            .text_size(px(metrics::BODY))
            .child(self.locale.label(Msg::InspectSample))
            .child(
                div()
                    .id("inspection-source-order-hint")
                    .debug_selector(|| "inspection-source-order-hint".into())
                    .role(gpui::Role::Label)
                    .aria_label(source_order)
                    .text_color(rgb(palette.muted))
                    .text_size(px(metrics::CAPTION))
                    .child(source_order),
            )
            .child(self.locale.label(Msg::InspectShortcuts))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.table.view(self.comfortable, cx)),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "f5" | "f6" => {
                        if event.keystroke.key == "f5" {
                            this.refreshed = !this.refreshed;
                        } else {
                            this.locale = if this.locale == Locale::En {
                                Locale::Vi
                            } else {
                                Locale::En
                            };
                        }
                        this.table.refresh(
                            Some(fixture(this.locale, this.refreshed)),
                            this.locale,
                            cx,
                        );
                    }
                    "f7" => {
                        this.dark = !this.dark;
                        project_theme(this.dark, cx);
                    }
                    "f8" => this.comfortable = !this.comfortable,
                    _ => return,
                }
                cx.notify();
            }))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        gpui_component::init(cx);
        project_theme(false, cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.open_window(WindowOptions::default(), |window, cx| {
            cx.new(|cx| Fixture::new(window, cx))
        })
        .detach();
    });
}
