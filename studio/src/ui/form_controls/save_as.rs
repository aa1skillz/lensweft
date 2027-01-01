//! The same output row for workflow values and tables.
use crate::{
    catalog::{Locale, Msg},
    style::Theme,
};
use gpui::{Div, IntoElement, ParentElement, Styled, div, rgb};

pub(crate) const TITLE: Msg = Msg::Source("Save as", "Lưu với tên");

pub(crate) fn row(
    locale: Locale,
    title: Option<String>,
    field: impl IntoElement,
    theme: Theme,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .text_color(rgb(theme.muted))
                .child(title.unwrap_or_else(|| locale.label(TITLE).to_owned())),
        )
        .child(field)
}
