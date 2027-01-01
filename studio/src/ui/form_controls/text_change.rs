//! A bounded view of the literal edit. Never resolve variables by display name
//! or run a workflow to obtain a sample.
use super::*;
use crate::style::Family;
use gpui::{HighlightStyle, StyledText};
use lensweft_runtime::portable_text::MAX_TEXT_BYTES;
use std::ops::Range;

#[cfg(test)]
#[path = "text_change_test.rs"]
mod tests;

#[derive(Default)]
struct Marked {
    text: String,
    spans: Vec<Range<usize>>,
}

impl Marked {
    fn add(&mut self, text: &str, changed: bool) -> Option<()> {
        let start = self.text.len();
        if start + text.len() > MAX_TEXT_BYTES {
            return None;
        }
        self.text.push_str(text);
        if changed && !text.is_empty() {
            self.spans.push(start..self.text.len());
        }
        Some(())
    }

    fn view(self, theme: Theme, before: bool) -> StyledText {
        let tone = theme.tone(if before { Family::File } else { Family::Text });
        let style = HighlightStyle {
            color: Some(rgb(tone.ink).into()),
            background_color: Some(rgb(tone.fill).into()),
            ..Default::default()
        };
        StyledText::new(self.text).with_highlights(self.spans.into_iter().map(|span| (span, style)))
    }
}

// Mark the actual occurrences, not every copy of the replacement in the
// answer. Use UTF-8 offsets in each string independently.
fn change(text: &str, rule: Option<(&str, &str)>) -> Option<(Marked, Marked)> {
    if text.len() > MAX_TEXT_BYTES {
        return None;
    }
    let (mut before, mut after) = (Marked::default(), Marked::default());
    if let Some((from, to)) = rule {
        if from.is_empty() || from.len() > MAX_TEXT_BYTES || to.len() > MAX_TEXT_BYTES {
            return None;
        }
        let mut end = 0;
        for (at, _) in text.match_indices(from) {
            let gap = &text[end..at];
            before.add(gap, false)?;
            after.add(gap, false)?;
            before.add(from, from != to)?;
            after.add(to, from != to)?;
            end = at + from.len();
        }
        before.add(&text[end..], false)?;
        after.add(&text[end..], false)?;
    } else {
        let trimmed = text.trim();
        let start = text.len() - text.trim_start().len();
        let visible = |s: &str| s.replace(' ', "·");
        before.add(&visible(&text[..start]), true)?;
        before.add(trimmed, false)?;
        before.add(&visible(&text[start + trimmed.len()..]), true)?;
        after.add(trimmed, false)?;
    }
    Some((before, after))
}

use super::instrument::*;
use lensweft_runtime::{portable_text, portable_text_case::TextCaseV1};

fn preview(ui: &Instrument<'_, '_>) -> Option<Div> {
    let id = ui.form.entry.id;
    let text = ui.text(if id == "text.compare" { "left" } else { "text" })?;
    if text.is_empty() || text.len() > MAX_TEXT_BYTES {
        return None;
    }
    let mut marked = Marked::default();
    match id {
        "text.trim" => marked.add(text.trim(), false)?,
        "text.replace" => marked = change(text, Some((ui.text("from")?, ui.text("to")?)))?.1,
        "text.split" => {
            let delimiter = ui.text("delimiter")?;
            if delimiter.is_empty() || delimiter.len() > MAX_TEXT_BYTES {
                return None;
            }
            let parts: Vec<_> = text
                .split(delimiter)
                .take(portable_text::MAX_SPLIT_PARTS + 1)
                .collect();
            if parts.len() > portable_text::MAX_SPLIT_PARTS {
                return None;
            }
            let mut list = column().gap(px(5.)).pl(px(12.));
            for (i, part) in parts.iter().take(5).enumerate() {
                list = list.child(
                    line()
                        .child(div().text_color(rgb(ui.t.muted)).child((i + 1).to_string()))
                        .child(
                            div()
                                .truncate()
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(if part.is_empty() {
                                    ui.locale
                                        .label(Msg::Source("Empty text", "Văn bản trống"))
                                        .to_owned()
                                } else {
                                    part.to_string()
                                }),
                        ),
                );
            }
            if parts.len() > 5 {
                let n = parts.len() - 5;
                list = list.child(match ui.locale {
                    Locale::En => format!("and {n} more"),
                    Locale::Vi => format!("và {n} phần nữa"),
                });
            }
            return Some(list);
        }
        "text.compare" => {
            let other = ui.text("right")?;
            if other.is_empty()
                || text.len().max(other.len()) > lensweft_catalog::TEXT_COMPARE_MAX_BYTES
            {
                return None;
            }
            let yes = match ui.text("operator")? {
                "eq" => text == other,
                "ne" => text != other,
                "contains" => text.contains(other),
                "starts_with" => text.starts_with(other),
                "ends_with" => text.ends_with(other),
                _ => return None,
            };
            return Some(
                answer()
                    .text_color(rgb(ui.t.tone(Family::Logic).ink))
                    .child(ui.locale.label(if yes {
                        Msg::Source("Yes", "Có")
                    } else {
                        Msg::Source("No", "Không")
                    })),
            );
        }
        "text.case" | "text.sanitize_filename" => {
            let result = if id == "text.case" {
                TextCaseV1::resolve(id, 1)
                    .ok()?
                    .execute(text, ui.text("mode")?, || Ok(()))
                    .ok()?
            } else {
                portable_text::preview_filename(text).ok()?
            };
            let mut original = text.chars();
            for c in result.chars() {
                marked.add(c.encode_utf8(&mut [0; 4]), Some(c) != original.next())?;
            }
        }
        _ => return None,
    }
    if marked.text.is_empty() {
        return Some(
            div()
                .pl(px(12.))
                .text_color(rgb(ui.t.muted))
                .child(ui.locale.label(Msg::Source("Empty text", "Văn bản trống"))),
        );
    }
    let long = marked.text.contains('\n') || marked.text.chars().count() > 26;
    Some(
        answer()
            .when(long, |d| {
                d.text_size(px(16.)).line_height(px(21.)).max_h(px(126.))
            })
            .child(marked.view(ui.t, false)),
    )
}

pub(super) fn render(ui: &Instrument<'_, '_>) -> Option<AnyElement> {
    let id = ui.form.entry.id;
    let mut body = column()
        .debug_selector(|| "text-change-preview".into())
        .child(ui.field(if id == "text.compare" { "left" } else { "text" })?);
    match id {
        "text.replace" => {
            body = body.child(
                line()
                    .child(ui.field("from")?.flex_1())
                    .child("→")
                    .child(ui.field("to")?.flex_1()),
            )
        }
        "text.split" => {
            body = body.child(
                line()
                    .child(ui.locale.label(Msg::Source("Split at", "Tách tại")))
                    .child(ui.field("delimiter")?.w(px(96.))),
            )
        }
        "text.case" => body = body.child(ui.field("mode")?.w(px(156.))),
        "text.compare" => {
            body = body.child(
                line()
                    .child(ui.field("operator")?.w(px(146.)))
                    .child(ui.field("right")?.flex_1()),
            )
        }
        _ => {}
    }
    let unknown = ui
        .form
        .rows
        .iter()
        .any(|r| r.field.role == FieldRole::Input && r.selected().is_some());
    Some(
        body.children(if unknown {
            Some(
                div()
                    .pl(px(12.))
                    .truncate()
                    .child(format!("→ {}", ui.output())),
            )
        } else {
            preview(ui)
        })
        .into_any_element(),
    )
}
