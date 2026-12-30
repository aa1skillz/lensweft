//! R4-16: present the existing directed TextModeDraft without widening
//! authoring. The existing row button owns focus, keys, pin and mutation.
use super::*;

pub(super) fn description(
    locale: Locale,
    mode: &TextModeDraft,
    has_variables: bool,
) -> &'static str {
    locale.label(match (mode.allow_unset, has_variables) {
        (true, true) => Msg::Source(
            "Cycle Unset, Value and Data. Expression and Resource are unavailable: this editor cannot author those bindings.",
            "Chuyển giữa Chưa đặt, Giá trị và Dữ liệu. Biểu thức và Tài nguyên chưa hỗ trợ: trình sửa không thể tạo các liên kết này.",
        ),
        (true, false) => Msg::Source(
            "Cycle Unset and Value. Data is unavailable: no eligible item. Expression and Resource cannot be authored here.",
            "Chuyển giữa Chưa đặt và Giá trị. Dữ liệu chưa khả dụng: không có mục phù hợp. Không thể tạo Biểu thức và Tài nguyên tại đây.",
        ),
        (false, true) => Msg::Source(
            "Cycle Value and Data. Expression and Resource are unavailable: this editor cannot author those bindings.",
            "Chuyển giữa Giá trị và Dữ liệu. Biểu thức và Tài nguyên chưa hỗ trợ: trình sửa không thể tạo các liên kết này.",
        ),
        (false, false) => Msg::Source(
            "Value only. Data is unavailable: no eligible item. Expression and Resource cannot be authored here.",
            "Chỉ Giá trị. Dữ liệu chưa khả dụng: không có mục phù hợp. Không thể tạo Biểu thức và Tài nguyên tại đây.",
        ),
    })
}

/// The current source is the label of the existing mode button. The full
/// availability explanation is on that button's AX description and RailTip.
pub(super) fn content(
    index: usize,
    locale: Locale,
    mode: &TextModeDraft,
    has_variables: bool,
    direct_mode: bool,
    theme: Theme,
) -> Div {
    let current = locale.label(match mode.mode {
        TextMode::Unset => Msg::NotSet,
        TextMode::Value => Msg::EaModeValue,
        TextMode::Variable => Msg::EaModeVariable,
    });
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1()
        .child(
            div()
                .debug_selector(move || format!("r4-binding-mode-current-{index}"))
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(theme.ink))
                .child(current),
        )
        .when(direct_mode, |row| {
            row.child(
                div()
                    .debug_selector(move || format!("r4-mode-shortcuts-{index}"))
                    .flex_none()
                    .text_color(rgb(theme.muted))
                    .text_size(px(metrics::CAPTION))
                    .child(if has_variables {
                        "Alt+V / Alt+B"
                    } else {
                        "Alt+V"
                    }),
            )
        })
}
