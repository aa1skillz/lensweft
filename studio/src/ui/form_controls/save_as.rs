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

/// Reserve room for the typed name without letting long names widen the form.
pub(crate) fn chip(
    name: &str,
    (family, icon): (crate::style::Family, crate::style::Icon),
    theme: Theme,
    end_room: f32,
    field: impl IntoElement,
) -> Div {
    use gpui::{FontWeight, px};
    let tone = theme.tone(family);
    div()
        .flex_none()
        .flex()
        .items_center()
        .rounded_md()
        .bg(rgb(tone.fill))
        .pl_2()
        .child(icon.glyph(tone.ink))
        .child(
            div()
                .relative()
                .min_w(px(46.))
                .max_w(px(178.))
                .h(px(28.))
                .child(
                    div()
                        .opacity(0.)
                        .pl(px(11.))
                        .pr(px(11. + end_room))
                        .whitespace_nowrap()
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.to_owned()),
                )
                .child(div().absolute().inset_0().child(field)),
        )
}
