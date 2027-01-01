//! The consequence of the current rule, using data from the finished preview.
use super::*;

pub(super) const NEED_ROWS: Msg = Msg::Source(
    "Choose a table that has rows to see the effect",
    "Chọn bảng có hàng để xem kết quả",
);

pub(super) fn title(words: impl Into<SharedString>, theme: Theme) -> Stateful<Div> {
    let words = words.into();
    div()
        .id("table-form-effect")
        .debug_selector(|| "table-form-effect".into())
        .role(Role::Status)
        .aria_label(words.clone())
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(20.))
        .line_height(px(25.))
        .text_color(rgb(theme.ink))
        .child(words)
}

pub(super) fn sentence(id: String, name: String) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id)
        .role(Role::Group)
        .aria_label(name)
        .flex()
        .flex_none()
        .flex_col()
        .gap_1()
}

pub(super) fn line() -> Div {
    div().flex().items_center().min_w_0().gap_2()
}

pub(super) fn preview_kind(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Sort(_) | Kind::Group(_) | Kind::Join(_) | Kind::Shape(_)
    )
}
