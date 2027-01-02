//! Compact file facts shared by file readers and file destinations.
use crate::style::{Family, Icon, Theme, metrics};
use gpui::{Div, FontWeight, ParentElement, SharedString, Styled, TextOverflow, div, px, rgb};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) fn shorten(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_owned();
    }
    let left = limit / 2;
    let right = limit - left - 1;
    let before: String = value.chars().take(left).collect();
    let tail: Vec<_> = value.chars().rev().take(right).collect();
    format!("{before}…{}", tail.into_iter().rev().collect::<String>())
}

/// These are labels only. A displayed path never grants access or probes a file.
pub(crate) fn tile(path: &str, facts: &str, theme: Theme) -> Div {
    tile_with_icon(path, facts, Icon::File, theme)
}

pub(crate) fn filename(name: impl Into<SharedString>) -> Div {
    let name = name.into();
    // GPUI's middle ellipsis measures a single line. Its wrapping ellipsis
    // accepts an affix, so it can keep the filename's ending on the last line.
    let suffix = name
        .grapheme_indices(true)
        .rev()
        .nth(7)
        .map_or("…".into(), |(start, _)| {
            format!("…{}", &name[start..]).into()
        });
    div()
        .whitespace_normal()
        .line_clamp(2)
        .text_overflow(TextOverflow::Truncate(suffix))
        .child(name)
}

pub(crate) fn tile_with_icon(path: &str, facts: &str, icon: Icon, theme: Theme) -> Div {
    let (folder, name) = path.rsplit_once(['\\', '/']).unwrap_or(("", path));
    let sub = if facts.is_empty() { folder } else { facts };
    let single_line = |name: &str, limit| shorten(&name.replace(['\r', '\n', '\t'], " "), limit);
    let tone = theme.tone(Family::File);
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(34.))
                .rounded_md()
                .bg(rgb(tone.fill))
                .child(icon.glyph(tone.ink)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(
                    filename(name.replace(['\r', '\n', '\t'], " "))
                        .text_size(px(15.))
                        .line_height(px(19.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(metrics::CAPTION))
                        .text_color(rgb(theme.muted))
                        .child(single_line(sub, 39)),
                ),
        )
}
