//! A bounded view of the literal edit. Never resolve variables by display name
//! or run a workflow to obtain a sample.
use super::*;
use crate::style::Family;
use gpui::{App, Div, FontWeight, HighlightStyle, StyledText};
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

struct Part<'a> {
    value: &'a str,
    earlier: bool,
    focus: Option<FocusHandle>,
}

impl Part<'_> {
    fn cell(&self, key: &'static str, theme: Theme) -> Div {
        let tone = theme.tone(Family::Text);
        div()
            .min_w_0()
            .max_w_full()
            .px(px(10.))
            .py(px(7.))
            .rounded(px(8.))
            .bg(rgb(if self.earlier { tone.fill } else { theme.panel }))
            .text_color(rgb(if self.earlier { tone.ink } else { theme.ink }))
            .child(div().truncate().child(self.value.to_owned()))
            .when_some(self.focus.clone(), |d, focus| {
                d.cursor_text()
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        window.focus(&focus, cx);
                    })
            })
            .debug_selector(move || key.into())
    }
}

fn stage(
    source: Part<'_>,
    rule: Option<[Part<'_>; 2]>,
    output: &str,
    locale: Locale,
    theme: Theme,
) -> Div {
    let known = !source.earlier
        && rule
            .as_ref()
            .is_none_or(|parts| parts.iter().all(|p| !p.earlier));
    let edit = rule.as_ref().map(|[from, to]| (from.value, to.value));
    let delta = known.then(|| change(source.value, edit)).flatten();
    let mut body = div()
        .debug_selector(|| "text-change-preview".into())
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(17.))
        .w_full()
        .min_w_0();
    let answer = if let Some((before, after)) = delta {
        let source_view = div()
            .w_full()
            .rounded(px(8.))
            .px(px(12.))
            .py(px(10.))
            .bg(rgb(theme.panel))
            .text_size(px(16.))
            .line_height(px(22.))
            .whitespace_normal()
            .max_h(px(86.))
            .overflow_hidden()
            .when_some(source.focus, |d, focus| {
                d.cursor_text()
                    .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        window.focus(&focus, cx)
                    })
            })
            .child(before.view(theme, true));
        body = body.child(source_view);
        if after.text.is_empty() {
            div()
                .text_color(rgb(theme.muted))
                .child(locale.label(Msg::Source("Empty text", "Văn bản trống")))
        } else {
            div()
                .min_w_0()
                .text_size(px(24.))
                .line_height(px(31.))
                .max_h(px(93.))
                .overflow_hidden()
                .whitespace_normal()
                .font_weight(FontWeight::SEMIBOLD)
                .child(after.view(theme, false))
        }
    } else {
        body = body.child(source.cell("stage-source", theme));
        div().min_w_0().truncate().child(output.to_owned())
    };
    if let Some([from, to]) = rule {
        body = body.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(from.cell("stage-find", theme))
                .child("→")
                .child(to.cell("stage-replacement", theme)),
        );
    }
    body.child(
        div()
            .flex()
            .items_center()
            .gap(px(9.))
            .child(div().text_color(rgb(theme.muted)).child("↳"))
            .child(answer),
    )
}

pub(super) fn render(
    form: &BindingForm,
    locale: Locale,
    theme: Theme,
    cx: &App,
) -> Option<AnyElement> {
    let part = |key: &str| {
        let row = form
            .rows
            .iter()
            .find(|r| r.field.role == FieldRole::Input && r.field.key == key)?;
        if let Some((_, name)) = row.selected() {
            return Some(Part {
                value: field_anatomy::bare(name),
                earlier: true,
                focus: Some(row.focus.clone()),
            });
        }
        let input = row.literal()?;
        let text = input.read(cx);
        (!text.is_composing()).then(|| Part {
            value: text.value(),
            earlier: false,
            focus: Some(input.focus_handle(cx)),
        })
    };
    let source = part("text")?;
    if source.value.is_empty() {
        return None;
    }
    let rule = if form.entry.id == "text.replace" {
        let from = part("from")?;
        if from.value.is_empty() {
            return None;
        }
        Some([from, part("to")?])
    } else {
        None
    };
    let output = form
        .made_words(cx)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| locale.label(Msg::Source("Text", "Văn bản")).to_owned());
    Some(stage(source, rule, &output, locale, theme).into_any_element())
}
