//! Mounted test only. Set LENSWEFT_FORM_GALLERY to a directory to also
//! render synthetic examples with the native headless renderer on Linux.
use super::*;
use crate::inspection::{Access, Inspection, Sample, Value};
#[cfg(target_os = "linux")]
use gpui::HeadlessAppContext;
use gpui::{
    AppContext, Div, EntityInputHandler, FontWeight, KeyUpEvent, Keystroke, TestAppContext,
    VisualTestContext, size,
};
use gpui_component::time_field::{TimeField, TimeFieldState, TimePrecision};
use std::time::Duration;

const STATES: [&str; 6] = [
    "Empty",
    "Filled",
    "Keyboard focus",
    "Required field",
    "Disabled",
    "Earlier result",
];
const LABELS: [&str; 6] = ["Date", "Add", "Wait", "Trim spaces", "Boundary", "Encoding"];
const EXAMPLES: [&str; 6] = ["15/01/2027", "30", "5", "", "", "UTF-8"];
const OUTPUTS: [&str; 6] = [
    "Invoice date",
    "Payment term",
    "Retry interval",
    "Trim setting",
    "Month edge",
    "Source encoding",
];

fn fields(column: usize, window: &mut Window, cx: &mut App) -> Vec<Entity<FieldEditor>> {
    let filled = column != 0;
    let date = filled && column != 3;
    [
        Literal::Date(date.then(|| civil::date(2027, 1, 15))),
        Literal::Number {
            value: filled.then_some(if column == 2 { 29 } else { 30 }),
            unit: "days".into(),
        },
        Literal::Duration {
            amount: filled.then_some(5),
            unit: Unit::Seconds,
        },
        Literal::Switch(filled.then_some(column != 4)),
        Literal::Segments(
            vec![
                Item::new("start_of_month", "Start"),
                Item::new("end_of_month", "End"),
            ],
            filled.then(|| "end_of_month".into()),
        ),
        Literal::Search(
            vec![
                Item::new("utf-8", "UTF-8"),
                Item::new("utf-16", "UTF-16"),
                Item::new("windows-1252", "Windows-1252"),
                Item::new("windows-1258", "Windows-1258"),
            ],
            filled.then(|| "utf-8".into()),
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, literal)| {
        let field = Field {
            id: format!("example-{column}-{i}").into(),
            label: LABELS[i].into(),
            example: EXAMPLES[i].into(),
            locale: Locale::En,
            disabled: column == 4,
            error: (column == 3 && i == 0).then(|| "Choose a date.".into()),
            earlier: vec![Item::new("source-1", OUTPUTS[i])],
            selected: (column == 5).then(|| "source-1".into()),
        };
        cx.new(|cx| FieldEditor::new(field, literal, window, cx))
    })
    .collect()
}

struct Gallery {
    cards: Vec<Vec<Entity<FieldEditor>>>,
    details: bool,
    time: Entity<TimeFieldState>,
    compare: Entity<FieldEditor>,
    sample: Inspection,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cards = (0..6).map(|i| fields(i, window, cx)).collect();
        let time = cx.new(|cx| {
            let mut state = TimeFieldState::new(window, cx).precision(TimePrecision::Second);
            state.set_time(civil::time(9, 30, 0, 0), window, cx);
            state
        });
        let operators = [
            ("eq", "=", "Equal to"),
            ("ne", "≠", "Not equal to"),
            ("gt", ">", "Greater than"),
            ("ge", "≥", "Greater than or equal to"),
            ("lt", "<", "Less than"),
            ("le", "≤", "Less than or equal to"),
        ]
        .into_iter()
        .map(|(key, symbol, label)| Item {
            key: key.into(),
            symbol: Some(symbol),
            label: label.into(),
        })
        .collect();
        let compare = cx.new(|cx| {
            FieldEditor::new(
                Field {
                    id: "comparison".into(),
                    label: "Compare numbers".into(),
                    locale: Locale::En,
                    example: "".into(),
                    disabled: false,
                    error: None,
                    earlier: vec![],
                    selected: None,
                },
                Literal::Segments(operators, Some("ge".into())),
                window,
                cx,
            )
        });
        let sample = Sample::new(
            &["Order", "Days"],
            &[Access::Display; 2],
            &[
                (1, &[Value::Text("A-101"), Value::Integer(30)]),
                (2, &[Value::Text("A-102"), Value::Integer(15)]),
                (3, &[Value::Text("A-103"), Value::Integer(60)]),
            ],
        )
        .unwrap();
        Self {
            cards,
            details: false,
            time,
            compare,
            sample: Inspection::new(sample, Locale::En, window, cx),
        }
    }

    fn panel(t: Theme) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(rgb(t.workspace))
            .rounded(px(metrics::CARD_RADIUS))
            .p(px(16.))
            .justify_between()
    }

    fn card(&self, index: usize, t: Theme, cx: &App) -> Div {
        let error = self.cards[index][0].read(cx).field.error.clone();
        Self::panel(t)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_size(px(metrics::TITLE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(STATES[index]),
                    )
                    .when_some(error, |row, error| {
                        row.child(
                            div()
                                .id(("gallery-error", index))
                                .role(Role::Alert)
                                .text_color(rgb(t.danger))
                                .child(error),
                        )
                    }),
            )
            .children(self.cards[index].iter().enumerate().map(|(i, field)| {
                div()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .w(px(88.))
                            .flex_none()
                            .text_color(rgb(t.muted))
                            .child(LABELS[i]),
                    )
                    .child(div().flex_1().min_w_0().child(field.clone()))
            }))
    }

    fn detail(&self, t: Theme, cx: &App) -> Div {
        div()
            .flex()
            .flex_1()
            .gap_4()
            .child(
                Self::panel(t)
                    .justify_start()
                    .gap_3()
                    .child("Invoice date")
                    .child(self.cards[1][0].clone()),
            )
            .child(
                Self::panel(t)
                    .justify_start()
                    .gap_3()
                    .child("Time")
                    .child(
                        div()
                            .id("time")
                            .role(Role::Group)
                            .aria_label("Time")
                            .accessibility_id("time")
                            .child(TimeField::new(&self.time).border_0().bg(rgb(t.panel))),
                    )
                    .child("Comparison")
                    .child(self.compare.clone())
                    .child("Sample rows")
                    .child(div().h(px(220.)).child(self.sample.view(false, cx))),
            )
            .child(
                Self::panel(t)
                    .justify_start()
                    .gap_3()
                    .child("Encoding")
                    .child(self.cards[1][5].clone()),
            )
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = shown_theme(cx).unwrap();
        let roomy = window.viewport_size().height > px(800.);
        div()
            .id("gallery")
            .key_context(KIT_SURFACE)
            .debug_selector(|| "controls".into())
            .size_full()
            .bg(rgb(t.ground))
            .text_color(rgb(t.ink))
            .font(crate::style::interface_font())
            .text_size(px(metrics::BODY))
            .flex()
            .flex_col()
            .p_4()
            .gap_3()
            .when(roomy, |root| root.p(px(48.)).gap_6())
            .on_key_down(|event, window, cx| {
                if event.keystroke.key == "tab" && !event.keystroke.is_ime_in_progress() {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx)
                    } else {
                        window.focus_next(cx)
                    }
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(metrics::HEADING))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Action inputs"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_color(rgb(t.muted))
                            .child(crate::style::Icon::Variable.glyph(t.muted))
                            .child("Use a result from an earlier step"),
                    ),
            )
            .when(self.details, |root| root.child(self.detail(t, cx)))
            .when(!self.details, |root| {
                root.children([0, 3].map(|first| {
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap_3()
                        .children((first..first + 3).map(|i| self.card(i, t, cx)))
                }))
            })
    }
}

pub(crate) fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn renderer(app: &mut TestAppContext) -> Option<HeadlessAppContext> {
    std::env::var_os("LENSWEFT_FORM_GALLERY")?;
    let head = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        std::sync::Arc::new(crate::style::Assets),
        gpui_platform::current_headless_renderer,
    );
    app.app = head.app.clone();
    app.background_executor = head.background_executor.clone();
    app.foreground_executor = head.foreground_executor.clone();
    app.dispatcher = head
        .background_executor
        .dispatcher()
        .as_test()
        .unwrap()
        .clone();
    Some(head)
}

fn capture(cx: &mut VisualTestContext, name: &str) {
    draw(cx);
    cx.executor().advance_clock(Duration::from_millis(175));
    draw(cx);
    assert!(cx.debug_bounds("controls").is_some());
    #[cfg(target_os = "linux")]
    if let Some(dir) = std::env::var_os("LENSWEFT_FORM_GALLERY") {
        std::fs::create_dir_all(&dir).unwrap();
        let image = cx.update(|window, _| window.render_to_image()).unwrap();
        image
            .save(std::path::PathBuf::from(dir).join(format!("{name}.png")))
            .unwrap();
    }
    #[cfg(not(target_os = "linux"))]
    let _ = name;
}

fn keys(cx: &mut VisualTestContext, strokes: &'static str) {
    for stroke in strokes.split_whitespace() {
        cx.simulate_keystrokes(stroke);
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse(stroke).unwrap(),
        });
        draw(cx);
    }
}

#[gpui::test]
fn gallery_and_keyboard(cx: &mut TestAppContext) {
    #[cfg(target_os = "linux")]
    let _renderer = renderer(cx);
    cx.update(crate::ui::init_studio_kit);
    cx.update(|cx| {
        assert!(crate::ui::studio_kit_ready(cx));
        crate::ui::apply_theme(false, cx);
    });
    let (view, cx) = cx.add_window_view(Gallery::new);
    cx.simulate_scale_factor_change(1.);
    cx.simulate_accessibility_activation();
    cx.simulate_resize(size(px(1366.), px(720.)));
    draw(cx);
    let cards = cx.update(|_, cx| view.read(cx).cards.clone());
    cx.update(|window, _| {
        let tree = crate::ui::spoken(window.debug_a11y_tree_json());
        for label in [
            "Use earlier result · Date",
            "Remove result · Invoice date",
            "Time unit",
            "Add · days",
            "Trim spaces",
            "Boundary",
            "Encoding",
            "Choose a date.",
        ] {
            assert!(tree.contains(label), "missing accessibility text {label}");
        }
    });
    let number = &cards[2][1];
    let input = cx.update(|window, cx| {
        let Editor::Number { input, .. } = &number.read(cx).editor else {
            unreachable!()
        };
        let input = input.clone();
        input.focus_handle(cx).focus(window, cx);
        input
    });
    keys(cx, "up");
    cx.update(|_, cx| assert_eq!(number.read(cx).draft(cx), Some(Draft::Number("30".into()))));
    for (width, height) in [(1366, 720), (1920, 1080)] {
        cx.simulate_resize(size(px(width as f32), px(height as f32)));
        for dark in [false, true] {
            cx.update(|_, cx| crate::ui::apply_theme(dark, cx));
            let mode = if dark { "dark" } else { "light" };
            capture(cx, &format!("{mode}-{width}x{height}"));
        }
    }
    cx.update(|window, cx| {
        input.update(cx, |state, cx| {
            state.replace_all("9007199254740992", window, cx)
        })
    });
    keys(cx, "up");
    cx.update(|window, cx| {
        assert_eq!(
            number.read(cx).draft(cx),
            Some(Draft::Number("9007199254740993".into()))
        );
        input.update(cx, |state, cx| {
            // NumberInput rejects non-numeric preedit before composition.
            state.replace_and_mark_text_in_range(None, "Đã", None, window, cx);
            assert_eq!(state.value(), "9007199254740993");
            state.replace_and_mark_text_in_range(Some(0..16), "42", None, window, cx)
        });
        assert_eq!(number.read(cx).draft(cx), None);
        input.update(cx, |state, cx| state.unmark_text(window, cx));
        assert_eq!(input.read(cx).value(), "42");
    });
    for field in &cards[5] {
        cx.update(|window, cx| {
            assert_eq!(
                field.read(cx).draft(cx),
                Some(Draft::Earlier("source-1".into()))
            );
            field.read(cx).remove.clone().focus(window, cx);
        });
        keys(cx, "enter");
        cx.update(|_, cx| assert!(!matches!(field.read(cx).draft(cx), Some(Draft::Earlier(_)))));
    }
    let switch = &cards[1][3];
    // Entering through the source selector exercises real tab order and
    // the restore path, including the untouched literal beneath the chip.
    cx.update(|window, cx| switch.read(cx).source.focus_handle(cx).focus(window, cx));
    keys(cx, "shift-tab space");
    cx.update(|_, cx| assert_eq!(switch.read(cx).draft(cx), Some(Draft::Switch(Some(false)))));
    keys(cx, "tab enter down enter");
    cx.update(|_, cx| {
        assert_eq!(
            switch.read(cx).draft(cx),
            Some(Draft::Earlier("source-1".into()))
        )
    });
    keys(cx, "enter");
    cx.update(|_, cx| assert_eq!(switch.read(cx).draft(cx), Some(Draft::Switch(Some(false)))));
    cx.update(|window, cx| assert!(switch.read(cx).source.focus_handle(cx).is_focused(window)));
    // Kit tabs into the selected segment. Home moves focus without selecting.
    keys(cx, "tab home");
    cx.update(|_, cx| {
        assert_eq!(
            cards[1][4].read(cx).draft(cx),
            Some(Draft::Choice(Some("end_of_month".into())))
        )
    });
    keys(cx, "space");
    cx.update(|_, cx| {
        assert_eq!(
            cards[1][4].read(cx).draft(cx),
            Some(Draft::Choice(Some("start_of_month".into())))
        )
    });
    cx.simulate_resize(size(px(1366.), px(720.)));
    cx.update(|window, cx| {
        crate::ui::apply_theme(false, cx);
        view.update(cx, |view, cx| {
            view.details = true;
            cx.notify();
        });
        let Editor::Date { focus, .. } = &cards[1][0].read(cx).editor else {
            unreachable!()
        };
        focus.clone().focus(window, cx);
    });
    draw(cx);
    keys(cx, "enter");
    capture(cx, "calendar");
    assert!(cx.debug_bounds("form-calendar").is_some());
    keys(cx, "right enter");
    cx.update(|window, cx| {
        assert_eq!(
            cards[1][0].read(cx).draft(cx),
            Some(Draft::Date(Some(civil::date(2027, 1, 16))))
        );
        let Editor::Search(picker) = &cards[1][5].read(cx).editor else {
            unreachable!()
        };
        picker.focus_handle(cx).focus(window, cx);
    });
    keys(cx, "enter");
    capture(cx, "search");
    keys(cx, "down enter");
    cx.update(|_, cx| {
        assert_eq!(
            cards[1][5].read(cx).draft(cx),
            Some(Draft::Choice(Some("utf-16".into())))
        )
    });
}

#[test]
fn duration_preserves_milliseconds_and_rejects_overflow() {
    assert_eq!(Unit::Milliseconds.milliseconds("1001"), Some(1001));
    assert_eq!(Unit::Minutes.milliseconds("5"), Some(300_000));
    assert_eq!(Unit::Hours.milliseconds(&u64::MAX.to_string()), None);
    assert_eq!(Unit::Seconds.milliseconds("1.5"), None);
}

pub(crate) fn w2_locales() -> &'static [Locale] {
    if cfg!(target_os = "linux") && std::env::var_os("LENSWEFT_FORM_GALLERY").is_some() {
        &[Locale::En, Locale::Vi]
    } else {
        &[Locale::En]
    }
}

/// Save the real Studio window and its form bounds for the W2 gallery.
pub(crate) fn w2_frame(
    cx: &mut VisualTestContext,
    (name, locale): (&str, Locale),
    mut paint: impl FnMut(bool, &mut VisualTestContext) -> gpui::Bounds<gpui::Pixels>,
) {
    let suffix = if locale == Locale::Vi { "-vi" } else { "" };
    for dark in [false, true] {
        let bounds = paint(dark, cx);
        #[cfg(target_os = "linux")]
        if let Some(path) = std::env::var_os("LENSWEFT_FORM_GALLERY") {
            let image = cx.update(|window, _| window.render_to_image()).unwrap();
            let tone = if dark { "dark" } else { "light" };
            println!(
                "W2 FRAME {name}{suffix}-{tone} {} {} {} {}",
                f32::from(bounds.right()),
                f32::from(bounds.top()),
                f32::from(bounds.bottom()),
                f32::from(bounds.left())
            );
            image
                .save(std::path::PathBuf::from(path).join(format!("{name}{suffix}-{tone}.png")))
                .unwrap();
        }
        let _ = (bounds, name, suffix);
    }
}
