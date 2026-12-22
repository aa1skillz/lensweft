//! Shared native authoring presentation for Filter and Validate. The parent
//! controller owns current-visit checks, choices, Stage and Apply.

use super::*;
use lensweft_editor::workflow::predicate::PredicateOperator;

fn operator_caption(locale: Locale, op: PredicateOperator) -> &'static str {
    locale.label(match op {
        PredicateOperator::Eq => Msg::Source("Equals", "Bằng"),
        PredicateOperator::Ne => Msg::Source("Does not equal", "Không bằng"),
        PredicateOperator::StartsWith => Msg::Source("Starts with", "Bắt đầu bằng"),
        PredicateOperator::Contains => Msg::Source("Contains", "Chứa"),
    })
}

impl Studio {
    pub(in crate::studio) fn native_predicate_fields(
        &self,
        state: &PredicatePicker,
        locale: Locale,
        theme: Theme,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let is_validate = state.operation == NativePredicateOperation::Validate;
        let title = locale.label(if is_validate {
            Msg::Source("Validate rows configuration", "Cấu hình kiểm tra hàng")
        } else {
            Msg::Source("Filter rows configuration", "Cấu hình lọc hàng")
        });
        let choose = locale.label(Msg::Source("Choose an existing table", "Chọn bảng hiện có"));
        let selected_destination = |output: usize| {
            state.destination[output]
                .and_then(|index| state.destinations[output].get(index))
                .map_or(choose, |(_, caption)| caption.as_str())
        };
        let column = state.columns.get(state.column).map_or(
            locale.label(Msg::Source(
                "No available text column",
                "Không có cột văn bản",
            )),
            |(_, caption)| caption.as_str(),
        );
        let control = |what: Adjust| {
            let (name, label, help, disabled_reason) = match what {
                Adjust::Column => (
                    "native-predicate-column",
                    format!(
                        "{}: {column}",
                        locale.label(Msg::Source("Text column", "Cột văn bản"))
                    ),
                    Msg::Source(
                        "Choose the next authored text column.",
                        "Chọn cột văn bản đã khai báo tiếp theo.",
                    ),
                    Msg::Source(
                        "No other text column is available.",
                        "Không có cột văn bản khác.",
                    ),
                ),
                Adjust::Operator => (
                    "native-predicate-operator",
                    format!(
                        "{}: {}",
                        locale.label(Msg::Source("Comparison", "So sánh")),
                        operator_caption(locale, state.operator)
                    ),
                    Msg::Source(
                        "Choose the next text comparison.",
                        "Chọn phép so sánh văn bản tiếp theo.",
                    ),
                    Msg::Source("Comparison unavailable.", "Không dùng được phép so sánh."),
                ),
                Adjust::AddRule => (
                    "native-predicate-add-rule",
                    locale
                        .label(Msg::Source("Add rule", "Thêm quy tắc"))
                        .to_owned(),
                    Msg::Source(
                        "Keep this comparison as an authored rule.",
                        "Giữ phép so sánh này làm quy tắc.",
                    ),
                    if state.rule_drafts.len() >= 32 {
                        Msg::Source(
                            "The 32-rule limit has been reached.",
                            "Đã đạt giới hạn 32 quy tắc.",
                        )
                    } else {
                        Msg::Source(
                            "Finish entering a valid comparison value to add a rule.",
                            "Nhập xong giá trị so sánh hợp lệ để thêm quy tắc.",
                        )
                    },
                ),
                Adjust::RemoveRule => (
                    "native-predicate-remove-rule",
                    locale
                        .label(Msg::Source("Remove last rule", "Bỏ quy tắc cuối"))
                        .to_owned(),
                    Msg::Source(
                        "Remove the last authored rule without changing the workflow.",
                        "Bỏ quy tắc cuối mà không thay đổi quy trình.",
                    ),
                    Msg::Source(
                        "There are no authored rules to remove.",
                        "Chưa có quy tắc để bỏ.",
                    ),
                ),
                Adjust::Destination => (
                    "native-predicate-destination",
                    format!(
                        "{}: {}",
                        locale.label(if is_validate {
                            Msg::Source("Valid rows table", "Bảng hàng hợp lệ")
                        } else {
                            Msg::Source("Matching rows table", "Bảng hàng phù hợp")
                        }),
                        selected_destination(0)
                    ),
                    Msg::Source(
                        "Choose an existing writable table distinct from the source. After the last choice, activate again to clear it.",
                        "Chọn bảng hiện có, có thể ghi và khác bảng nguồn. Sau lựa chọn cuối, kích hoạt lại để bỏ chọn.",
                    ),
                    Msg::Source(
                        "No eligible destination table.",
                        "Không có bảng đích phù hợp.",
                    ),
                ),
                Adjust::Errors => (
                    "native-predicate-errors",
                    format!(
                        "{}: {}",
                        locale.label(Msg::Source("Error rows table", "Bảng hàng lỗi")),
                        selected_destination(1)
                    ),
                    Msg::Source(
                        "Choose an existing writable table distinct from the source and the valid rows table. After the last choice, activate again to clear it.",
                        "Chọn bảng hiện có, có thể ghi và khác bảng nguồn lẫn bảng hàng hợp lệ. Sau lựa chọn cuối, kích hoạt lại để bỏ chọn.",
                    ),
                    Msg::Source(
                        "No separate error rows table is available.",
                        "Không có bảng riêng phù hợp cho hàng lỗi.",
                    ),
                ),
            };
            let enabled = state.enabled(what, cx);
            let description = locale.label(if enabled { help } else { disabled_reason });
            let focus = state.focus[what as usize].clone();
            let token = state.token.clone();
            let key = token.clone();
            let paint = state.paint;
            let destination = matches!(what, Adjust::Destination | Adjust::Errors);
            button(theme, format!("{name}-{:p}-{paint}", Rc::as_ptr(&token)))
                .track_focus(&focus)
                .debug_selector(move || name.into())
                .key_context("ActivateChoice")
                .aria_label(label.clone())
                .aria_description(description)
                .when(destination && enabled, |control| {
                    let directional_token = token.clone();
                    control
                        .aria_keyshortcuts("ArrowUp ArrowDown Home End")
                        .on_key_down(cx.listener(move |s, event: &KeyDownEvent, w, c| {
                            if event.keystroke.modifiers != gpui::Modifiers::default() {
                                return;
                            }
                            let step = match event.keystroke.key.as_str() {
                                "up" => DestinationStep::Previous,
                                "down" => DestinationStep::Next,
                                "home" => DestinationStep::First,
                                "end" => DestinationStep::Last,
                                _ => return,
                            };
                            s.adjust_native_predicate(
                                (what, Some(step)),
                                &directional_token,
                                paint,
                                w,
                                c,
                            );
                            w.prevent_default();
                            c.stop_propagation();
                        }))
                })
                .px_2()
                .when(!enabled, |control| {
                    control
                        .cursor_default()
                        .text_color(rgb(theme.muted))
                        .a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
                })
                .child(div().min_w_0().truncate().child(label))
                .capture_key_down(cx.listener(|_, event: &KeyDownEvent, w, c| {
                    if event.is_held && matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        w.prevent_default();
                        c.stop_propagation();
                    }
                }))
                .when(enabled, |field| {
                    field
                        .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                            s.adjust_native_predicate((what, None), &key, paint, w, c);
                        }))
                        .on_click(cx.listener(move |s, _, w, c| {
                            s.adjust_native_predicate((what, None), &token, paint, w, c);
                        }))
                })
        };
        let rule_count = format!(
            "{}: {}",
            locale.label(Msg::Source(
                "Rules (all must match)",
                "Quy tắc (phải khớp tất cả)"
            )),
            locale.quantity(state.rule_drafts.len())
        );
        div()
            .id("native-predicate-form")
            .debug_selector(|| "native-predicate-form".into())
            .role(Role::Group)
            .aria_label(title)
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .gap_1()
            .p_2()
            // Keep direct rows in the same order as the controller's focus
            // reveal; conditional Errors is the last interactive form row.
            .child(
                div()
                    .id("native-predicate-source")
                    .debug_selector(|| "native-predicate-source".into())
                    .role(Role::Label)
                    .min_w_0()
                    .child(format!(
                        "{}: {}",
                        locale.label(Msg::Source("Input table", "Bảng đầu vào")),
                        state.source_caption
                    )),
            )
            .child(control(Adjust::Column))
            .child(control(Adjust::Operator))
            .child(
                div()
                    .id("native-predicate-text")
                    .debug_selector(|| "native-predicate-text".into())
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .id("native-predicate-text-label")
                            .role(Role::Label)
                            .child(locale.label(Msg::Source("Single-line comparison text", "Văn bản so sánh một dòng"))),
                    )
                    .child(state.text.clone()),
            )
            .child(control(Adjust::AddRule))
            .child(control(Adjust::RemoveRule))
            .child(control(Adjust::Destination))
            .when(is_validate, |form| form.child(control(Adjust::Errors)))
            .child(
                div()
                    .id("native-predicate-rule-count")
                    .debug_selector(|| "native-predicate-rule-count".into())
                    .role(Role::Status)
                    .aria_label(rule_count.clone())
                    .text_color(rgb(theme.muted))
                    .child(rule_count),
            )
            .children(state.rule_drafts.iter().enumerate().map(|(index, rule)| {
                // Never mirror the authored comparison text outside its field.
                let summary = format!(
                    "{}. {} · {}",
                    index + 1,
                    rule.caption,
                    operator_caption(locale, rule.operator)
                );
                let delete = locale.label(Msg::Source("Remove", "Bỏ"));
                let aria = format!(
                    "{} {}",
                    locale.label(Msg::Source("Remove rule", "Bỏ quy tắc")),
                    index + 1
                );
                let from_key = rule.remove_focus.clone();
                let from_click = from_key.clone();
                let key = state.token.clone();
                let token = key.clone();
                let paint = state.paint;
                div()
                    .id(("native-predicate-rule", index))
                    .debug_selector(move || format!("native-predicate-rule-{index}"))
                    .flex_none()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().child(summary.clone()))
                    .child(
                        button(theme, format!("native-predicate-delete-{:p}-{paint}-{index}", Rc::as_ptr(&token)))
                            .debug_selector(move || format!("native-predicate-delete-rule-{index}"))
                            .track_focus(&rule.remove_focus)
                            .key_context("ActivateChoice")
                            .aria_label(aria)
                            .aria_description(summary)
                            .px_2()
                            .child(delete)
                            .capture_key_down(cx.listener(|_, event: &KeyDownEvent, w, c| {
                                if event.is_held
                                    && matches!(event.keystroke.key.as_str(), "enter" | "space")
                                {
                                    w.prevent_default();
                                    c.stop_propagation();
                                }
                            }))
                            .on_action(cx.listener(move |s, _: &ActivateChoice, w, c| {
                                s.remove_native_predicate_rule(index, &from_key, &key, paint, w, c);
                            }))
                            .on_click(cx.listener(move |s, _, w, c| {
                                s.remove_native_predicate_rule(index, &from_click, &token, paint, w, c);
                            })),
                    )
            }))
            .when(state.staged.is_some(), |form| {
                let stage = locale.label(Msg::Source(
                    "Staged only. Apply checks the live schema again. No rows are processed.",
                    "Mới duyệt cấu hình. Áp dụng sẽ kiểm tra lại lược đồ; không xử lý hàng dữ liệu.",
                ));
                form.child(
                    div()
                        .id("native-predicate-staged")
                        .debug_selector(|| "native-predicate-staged".into())
                        .role(Role::Status)
                        .aria_label(stage)
                        .text_color(rgb(theme.muted))
                        .child(stage),
                )
            })
    }
}
