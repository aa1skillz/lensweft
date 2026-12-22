//! R4-16: present the existing directed TextModeDraft without widening
//! authoring. The existing row button owns focus, keys, pin and mutation.
use super::*;
use herogpui_components::{Chip, ChipLabel, ChipVariant, Color, Size};

pub(super) fn description(
    locale: Locale,
    mode: &TextModeDraft,
    has_variables: bool,
) -> &'static str {
    locale.label(match (mode.allow_unset, has_variables) {
        (true, true) => Msg::Source(
            "Cycle Unset, Value and Variable. Expression and Resource are unavailable: this editor cannot author those bindings.",
            "Chuyển giữa Chưa đặt, Giá trị và Biến. Biểu thức và Tài nguyên chưa hỗ trợ: trình sửa không thể tạo các liên kết này.",
        ),
        (true, false) => Msg::Source(
            "Cycle Unset and Value. Variable is unavailable: no eligible declaration. Expression and Resource cannot be authored here.",
            "Chuyển giữa Chưa đặt và Giá trị. Biến chưa khả dụng: không có khai báo phù hợp. Không thể tạo Biểu thức và Tài nguyên tại đây.",
        ),
        (false, true) => Msg::Source(
            "Cycle Value and Variable. Expression and Resource are unavailable: this editor cannot author those bindings.",
            "Chuyển giữa Giá trị và Biến. Biểu thức và Tài nguyên chưa hỗ trợ: trình sửa không thể tạo các liên kết này.",
        ),
        (false, false) => Msg::Source(
            "Value only. Variable is unavailable: no eligible declaration. Expression and Resource cannot be authored here.",
            "Chỉ Giá trị. Biến chưa khả dụng: không có khai báo phù hợp. Không thể tạo Biểu thức và Tài nguyên tại đây.",
        ),
    })
}

/// A passive Hero Chip shows the actual selected source mode. The adjacent
/// muted label lists withheld modes; neither is a second focusable control.
/// The complete localized reason is on the existing button's AX description
/// and shared RailTip, so compact truncation never loses the explanation.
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
    let unavailable = locale.label(if has_variables {
        Msg::Source(
            "Expression / Resource · unavailable",
            "Biểu thức / Tài nguyên · chưa hỗ trợ",
        )
    } else {
        Msg::Source(
            "Variable / Expression / Resource · unavailable",
            "Biến / Biểu thức / Tài nguyên · chưa hỗ trợ",
        )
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
                .flex_none()
                .child(
                    Chip::new()
                        .size(Size::Sm)
                        .variant(ChipVariant::Soft)
                        .color(Color::Default)
                        .child(ChipLabel::new().child(current)),
                ),
        )
        .child(
            div()
                .debug_selector(move || format!("r4-binding-mode-withheld-{index}"))
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(theme.muted))
                .text_size(px(metrics::CAPTION))
                .child(unavailable),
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
