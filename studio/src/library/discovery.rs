//! Shared ordering and row anatomy for Actions and Add action.
use super::*;
use crate::catalog::Group;

pub(in crate::studio) const SHOW_ALL: Msg = Msg::Source(
    "Show actions that can't run yet",
    "Hiện cả hành động chưa chạy được",
);
pub(in crate::studio) const EDIT_ONLY: Msg =
    Msg::Source("Can add · Cannot run yet", "Thêm được · Chưa chạy được");
pub(in crate::studio) const LOCKED: Msg = Msg::Source("Cannot add yet", "Chưa thể thêm");

/// Presentation only. Neither ordering nor a matching type grants execution.
pub(in crate::studio) fn browse_rank(entry: &Entry) -> (u8, u8) {
    let family = match entry.group {
        Group::Excel => 0,
        Group::File => 1,
        Group::Text => 2,
        Group::Data => 3,
        _ => 4 + entry.group as u8,
    };
    let priority = match entry.id {
        "text.trim" | "file.read_text" | "csv.read" | crate::catalog::LOOP_ID => 0,
        "text.replace" | "file.list" | "number.add" => 1,
        "text.split" => 2,
        _ => 3,
    };
    (family, priority)
}

pub(in crate::studio) fn row_text(
    theme: Theme,
    title: &'static str,
    detail: Option<&'static str>,
) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(div().truncate().child(title))
        .when_some(detail, |row, detail| {
            row.child(
                div()
                    .truncate()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(detail),
            )
        })
}
