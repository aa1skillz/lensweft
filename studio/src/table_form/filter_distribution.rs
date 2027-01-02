//! The threshold slider reads completed preview data. It commits to the same
//! buffer as typing, once per release.
use super::*;
use crate::{input::UndoStageEdit, style::Family};
use gpui::{RenderOnce, relative};
use gpui_base::slider::{Slider, SliderEvent, SliderIndicator, SliderState, SliderTrack};

const BINS: usize = 15;
const MAX_ROWS: usize = 4096;
const MAX_MAGNITUDE: i32 = 1_000_000;

pub(super) fn graph(
    form: &TableForm,
    filter: &Filter,
    parts: Parts<'static>,
    cx: &App,
) -> Option<AnyElement> {
    let locale = form.place.locale;
    let shown = form
        .preview
        .shown
        .as_ref()
        .filter(|_| matches!(form.preview.state, preview::State::Shown));
    let result = shown.and_then(|rows| {
        let count = rows
            .piles
            .iter()
            .find(|pile| pile.id == "table-form-stay")?
            .count;
        Some(match locale {
            Locale::En => format!("{} {} stay", locale.quantity(count), rows.total),
            Locale::Vi => format!("Giữ {} {}", locale.quantity(count), rows.total),
        })
    });
    if matches!(
        form.preview.state,
        preview::State::Shown | preview::State::Working
    ) && let Some(graph) =
        Distribution::of(filter, form.preview.selection, locale, parts.theme, cx)
    {
        return Some(graph.into_any_element());
    }
    result.map(|words| headline(words, parts.theme).pt(px(12.)).into_any_element())
}

fn headline(words: String, theme: Theme) -> Div {
    div()
        .text_size(px(metrics::FORM_EFFECT))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme.tone(Family::Table).ink))
        .child(words)
}

#[derive(IntoElement)]
struct Distribution {
    input: Entity<TextInput>,
    focus: FocusHandle,
    threshold: i32,
    values: Vec<i32>,
    total: usize,
    operator: RuleOperator,
    kept: bool,
    locale: Locale,
    theme: Theme,
    column: String,
}

impl Distribution {
    fn of(filter: &Filter, selection: u64, locale: Locale, theme: Theme, cx: &App) -> Option<Self> {
        let [rule] = filter.rules.as_slice() else {
            return None;
        };
        let [value] = rule.values.as_slice() else {
            return None;
        };
        let operator = rule.operator;
        if !matches!(
            operator,
            RuleOperator::Less
                | RuleOperator::AtMost
                | RuleOperator::Greater
                | RuleOperator::AtLeast
        ) || !matches!(rule.compare, CellCompare::Number(_))
            || value.variable.is_some()
        {
            return None;
        }
        let selected = Column::find(&filter.table.columns, rule.chosen.column.as_ref())?;
        let column = filter.table.columns.get(selected)?.caption.clone();
        let (read, source) = filter.graph_source.as_ref()?;
        if *read != selection {
            return None;
        }
        let mut positions = source
            .columns()
            .enumerate()
            .filter_map(|(i, item)| (item.name == column).then_some(i));
        let col = positions.next()?;
        if positions.next().is_some() || source.rows().len() > MAX_ROWS {
            return None;
        }
        let integer = |words: &str| -> Option<i32> {
            let plain = rules::plain_value(rule.compare, words.to_owned());
            plain
                .parse::<i32>()
                .ok()
                .filter(|n| (-MAX_MAGNITUDE..=MAX_MAGNITUDE).contains(n))
        };
        let text = value.input.read(cx);
        let threshold = integer(text.value())?;
        let mut values = source
            .rows()
            .iter()
            .map(|row| integer(row.cells().get(col)?))
            .collect::<Option<Vec<_>>>()?;
        values.sort_unstable();
        let (first, last) = (values.first()?, values.last()?);
        if first == last || text.is_composing() {
            return None;
        }
        Some(Self {
            input: value.input.clone(),
            focus: filter.threshold_focus.clone(),
            threshold,
            total: values.len(),
            values,
            operator,
            kept: filter.rows == MatchingRows::Keep,
            locale,
            theme,
            column,
        })
    }
}

struct Limit {
    slider: Entity<SliderState>,
    typed: i32,
    _subscription: Subscription,
}

impl RenderOnce for Distribution {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let min = self.values[0];
        let max = self.values[self.values.len() - 1];
        let (typed, input) = (self.threshold, self.input);
        let undo = input.clone();
        let id: SharedString = format!("filter-limit-{:?}-{min}-{max}", input.entity_id()).into();
        let state = window.use_keyed_state(id, cx, |window, cx| {
            let slider = cx.new(|_| {
                SliderState::new()
                    .min(min as f32)
                    .max(max as f32)
                    .step(1.)
                    .default_value(typed as f32)
            });
            let subscription = cx.subscribe_in(
                &slider,
                window,
                move |limit: &mut Limit, _, event: &SliderEvent, window, cx| {
                    if let SliderEvent::Release(value) = event {
                        limit.typed = value.start() as i32;
                        input.update(cx, |text, cx| {
                            text.replace_stage_value(&limit.typed.to_string(), window, cx)
                        });
                    }
                    cx.notify();
                },
            );
            Limit {
                slider,
                typed,
                _subscription: subscription,
            }
        });
        let focus = self.focus;
        let slider = state.update(cx, |state, cx| {
            if state.typed != typed {
                state.typed = typed;
                state
                    .slider
                    .update(cx, |slider, cx| slider.set_value(typed as f32, window, cx));
            }
            state.slider.clone()
        });
        let limit = slider.read(cx).value().start() as i32;
        let matches = match self.operator {
            RuleOperator::Less => self.values.partition_point(|&n| n < limit),
            RuleOperator::AtMost => self.values.partition_point(|&n| n <= limit),
            RuleOperator::Greater => self.total - self.values.partition_point(|&n| n <= limit),
            RuleOperator::AtLeast => self.total - self.values.partition_point(|&n| n < limit),
            _ => unreachable!("Only threshold comparisons have a slider"),
        };
        let stayed = if self.kept {
            matches
        } else {
            self.total - matches
        };
        let stayed = self.locale.quantity(stayed);
        let total = self.locale.quantity(self.total);
        let caption = match self.locale {
            Locale::En => format!("{stayed} of {total} rows stay"),
            Locale::Vi => format!("Giữ {stayed} trong {total} hàng"),
        };
        let mut bins = [(0usize, 0usize); BINS];
        let qualifies = |n| match self.operator {
            RuleOperator::Less => n < limit,
            RuleOperator::AtMost => n <= limit,
            RuleOperator::Greater => n > limit,
            RuleOperator::AtLeast => n >= limit,
            _ => unreachable!("Only threshold comparisons have a slider"),
        };
        for n in self.values {
            let (all, keep) = &mut bins[(n - min) as usize * (BINS - 1) / (max - min) as usize];
            *all += 1;
            *keep += usize::from(qualifies(n) == self.kept);
        }
        let height = bins.iter().map(|(all, _)| *all).max().unwrap_or(1) as f32;
        let tone = self.theme.tone(Family::Table);
        let bars = div()
            .flex()
            .items_end()
            .gap(px(1.))
            .w_full()
            .h(px(48.))
            .children(bins.into_iter().map(|(all, keep)| {
                div()
                    .flex_1()
                    .flex()
                    .items_end()
                    .overflow_hidden()
                    .h(px((all as f32 / height * 48.).max(2.)))
                    .bg(rgb(tone.fill))
                    .child(
                        div()
                            .w_full()
                            .h(px(keep as f32 / height * 48.))
                            .bg(rgb(tone.ink)),
                    )
            }));
        let label = match self.locale {
            Locale::En => format!("{} threshold", self.column),
            Locale::Vi => format!("Ngưỡng của {}", self.column),
        };
        let where_at = (limit.clamp(min, max) - min) as f32 / (max - min) as f32;
        let focus_pointer = focus.clone();
        let track = SliderTrack::new(&slider)
            .w_full()
            .cursor(gpui::CursorStyle::ResizeLeftRight)
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&focus_pointer, cx)
            })
            .child(
                SliderIndicator::new(&slider)
                    .relative()
                    .w_full()
                    .pt(px(19.))
                    .child(bars)
                    .child(
                        div()
                            .absolute()
                            .left(relative(where_at))
                            .top(px(16.))
                            .bottom_0()
                            .w(px(2.))
                            .bg(rgb(tone.ink)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(where_at.min(0.77)))
                            .top_0()
                            .px_1()
                            .rounded_sm()
                            .bg(rgb(tone.ink))
                            .text_color(rgb(self.theme.workspace))
                            .text_size(px(metrics::CAPTION))
                            .child(limit.to_string()),
                    ),
            );
        div()
            .id("filter-distribution")
            .debug_selector(|| "filter-distribution".into())
            .key_context("StageInput")
            .on_action(move |action: &UndoStageEdit, window, cx| {
                undo.update(cx, |input, cx| input.undo_stage_edit(action, window, cx));
            })
            .flex()
            .flex_col()
            .gap_2()
            .child(headline(caption, self.theme).pt(px(12.)))
            .child(
                div()
                    .id("filter-threshold")
                    .debug_selector(|| "filter-threshold".into())
                    .border_1()
                    .border_color(
                        if focus.is_focused(window) && window.last_input_was_keyboard() {
                            rgb(self.theme.focus).into()
                        } else {
                            gpui::transparent_black()
                        },
                    )
                    .child(
                        Slider::new(&slider)
                            .accessibility_label(label)
                            .track_focus(&focus)
                            .child(track),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(self.theme.muted))
                    .child(min.to_string())
                    .child(max.to_string()),
            )
    }
}
