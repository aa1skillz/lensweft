//! The questions Studio asks before something is lost, drawn like the rest of
//! Studio in place of the dialog of the system. The words and the order of the
//! answers come from the caller; the answer goes back by its index.
use crate::style::{Theme, metrics};
use crate::ui::parts::{Button, Density, Parts};
use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, PromptButton,
    PromptHandle, PromptLevel, PromptResponse, RenderablePromptHandle, Role, ScrollHandle,
    SharedString, Subscription, Window, div, point, prelude::*, px, rgb, rgba,
};

use std::time::{Duration, Instant};

const WIDTH: f32 = 440.;
const PRESENTATION_TIME: Duration = Duration::from_millis(400);

pub(crate) fn install(cx: &mut App) {
    cx.set_prompt_builder(build);
}

fn build(
    _: PromptLevel,
    question: &str,
    detail: Option<&str>,
    answers: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let answers: Vec<_> = answers
        .iter()
        .enumerate()
        .map(|(index, answer)| Answer {
            index,
            cancels: answer.is_cancel(),
            label: answer.label().clone(),
            focus: cx.focus_handle().tab_stop(true),
        })
        .collect();
    let owner = window.window_handle();
    let view = cx.new(|cx| {
        let prompt = cx.weak_entity();
        // A modal keeps Escape even if a deferred workbench action moves focus.
        let escape = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == owner
                && window.has_active_prompt()
                && event.keystroke.key == "escape"
            {
                let _ = prompt.update(cx, |prompt: &mut Prompt, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    if let Some(cancel) = prompt.answers.iter().find(|answer| answer.cancels) {
                        prompt.answer(cancel.index, cx);
                    }
                });
            }
        });
        Prompt {
            question: question.to_owned().into(),
            detail: detail.map(|detail| detail.to_owned().into()),
            answers,
            detail_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            presentation: Presentation::Unpainted,
            escape: Some(escape),
        }
    });
    let first = view.read(cx).first().focus.clone();
    let handle = handle.with_view(view, window, cx);
    window.focus(&first, cx);
    handle
}

struct Answer {
    index: usize,
    cancels: bool,
    label: SharedString,
    focus: FocusHandle,
}

enum Presentation {
    Unpainted,
    WaitingForFrames,
    Painted(Instant),
}

struct Prompt {
    question: SharedString,
    detail: Option<SharedString>,
    answers: Vec<Answer>,
    detail_scroll: ScrollHandle,
    focus: FocusHandle,
    presentation: Presentation,
    escape: Option<Subscription>,
}

impl Prompt {
    /// Saving is the way on when it is offered. Otherwise the keyboard starts
    /// on the answer that loses nothing.
    fn first(&self) -> &Answer {
        let cancel = self.answers.iter().find(|answer| answer.cancels);
        match cancel {
            Some(cancel) if self.answers.len() < 3 => cancel,
            _ => self.answers.last().expect("a prompt has an answer"),
        }
    }

    /// What loses something stands apart at the left, what goes on at the right.
    fn shown(&self) -> (Vec<&Answer>, Vec<&Answer>) {
        let (way_out, on): (Vec<_>, Vec<_>) =
            self.answers.iter().partition(|answer| answer.cancels);
        match on.split_last() {
            Some((last, rest)) => (rest.to_vec(), way_out.into_iter().chain([*last]).collect()),
            None => (Vec::new(), way_out),
        }
    }

    fn can_answer(&self, cancels: bool, cx: &App) -> bool {
        cancels
            || matches!(self.presentation, Presentation::Painted(since)
                if cx.background_executor().now().duration_since(since) >= PRESENTATION_TIME)
    }

    fn has_answer_focus(&self, window: &Window) -> bool {
        self.answers
            .iter()
            .any(|answer| answer.focus.is_focused(window))
    }

    fn answer(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.escape.take().is_some() {
            cx.emit(PromptResponse(index));
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let step = match event.keystroke.key.as_str() {
            // The key that asked may still be down.
            "enter" | "space" => {
                cx.stop_propagation();
                window.prevent_default();
                let mut answers = self.answers.iter();
                if let Some(answer) = answers.find(|answer| answer.focus.is_focused(window))
                    && !event.is_held
                    && self.can_answer(answer.cancels, cx)
                {
                    self.answer(answer.index, cx);
                }
                return;
            }
            "pageup" | "pagedown" | "home" | "end" if self.detail.is_some() => {
                let scroll = &self.detail_scroll;
                let current = scroll.offset().y;
                let limit = -scroll.max_offset().y;
                let page = scroll.bounds().size.height;
                let next = match event.keystroke.key.as_str() {
                    "pageup" => current + page,
                    "pagedown" => current - page,
                    "home" => px(0.),
                    _ => limit,
                };
                scroll.set_offset(point(px(0.), next.clamp(limit, px(0.))));
                cx.stop_propagation();
                window.prevent_default();
                cx.notify();
                return;
            }
            "tab" if event.keystroke.modifiers.shift => -1,
            "left" | "up" => -1,
            "tab" | "right" | "down" => 1,
            _ => return,
        };
        // Tab stays among the answers: what lies below cannot be used now.
        cx.stop_propagation();
        window.prevent_default();
        let (left, right) = self.shown();
        let all: Vec<_> = left.into_iter().chain(right).collect();
        let at = all.iter().position(|a| a.focus.is_focused(window));
        let next = match at {
            Some(at) => (at as isize + step).rem_euclid(all.len() as isize) as usize,
            None => 0,
        };
        window.focus(&all[next].focus, cx);
        cx.notify();
    }
}

impl EventEmitter<PromptResponse> for Prompt {}

impl Focusable for Prompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Prompt {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.has_answer_focus(window) {
            // A deferred focus change in the workbench can arrive after the prompt opens.
            cx.on_next_frame(window, |prompt, window, cx| {
                if window.has_active_prompt()
                    && prompt.escape.is_some()
                    && !prompt.has_answer_focus(window)
                {
                    window.focus(&prompt.first().focus, cx);
                }
            });
        }
        if matches!(self.presentation, Presentation::Unpainted) {
            self.presentation = Presentation::WaitingForFrames;
            // Start when the card is drawn, and let two frame callbacks pass.
            let since = cx.background_executor().now();
            cx.on_next_frame(window, move |_, w, c| {
                c.on_next_frame(w, move |prompt, _, _| {
                    prompt.presentation = Presentation::Painted(since);
                });
            });
        }
        let theme = super::shown_theme(cx).unwrap_or(Theme::LIGHT);
        let parts = Parts::new(theme, Density::Compact);
        let (left, right) = self.shown();
        let last = right.last().map(|answer| answer.index);
        let button = |answer: &Answer| {
            let index = answer.index;
            let cancels = answer.cancels;
            let kind = if Some(index) == last && !cancels {
                Button::Primary
            } else {
                Button::Secondary
            };
            parts
                .action(("prompt-answer", index), kind, answer.label.clone())
                .debug_selector(move || format!("prompt-answer-{index}"))
                .min_w(px(84.))
                .track_focus(&answer.focus)
                .child(answer.label.clone())
                .on_click(cx.listener(move |prompt, _, _, cx| {
                    cx.stop_propagation();
                    if prompt.can_answer(cancels, cx) {
                        prompt.answer(index, cx);
                    }
                }))
        };
        div()
            .id("prompt")
            .size_full()
            .occlude()
            .bg(rgba(0x00000066))
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .text_size(px(metrics::BODY))
            .line_height(px(20.))
            .text_color(rgb(theme.ink))
            .track_focus(&self.focus)
            // Ahead of the button with the keyboard, which would take a key that is
            // still down from before as its own press.
            .capture_key_down(cx.listener(Self::key))
            .child(
                div()
                    .id("prompt-card")
                    .debug_selector(|| "prompt-card".into())
                    .role(Role::AlertDialog)
                    .aria_label(self.question.clone())
                    .when_some(self.detail.clone(), |card, detail| {
                        card.aria_description(detail)
                    })
                    .w_full()
                    .max_w(px(WIDTH))
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .gap(px(metrics::SPACE_16))
                    .p(px(metrics::SPACE_16))
                    .rounded(px(metrics::DIALOG_RADIUS))
                    .bg(rgb(theme.panel))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .shadow_lg()
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(metrics::TITLE))
                            .line_height(px(metrics::TITLE_LINE))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(self.question.clone()),
                    )
                    .when_some(self.detail.clone(), |card, detail| {
                        card.child(
                            div()
                                .id("prompt-detail")
                                .debug_selector(|| "prompt-detail".into())
                                .min_h_0()
                                .overflow_y_scroll()
                                .track_scroll(&self.detail_scroll)
                                .text_color(rgb(theme.muted))
                                .child(detail),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .flex_none()
                            .items_center()
                            .gap_2()
                            .children(left.into_iter().map(button))
                            .child(div().flex_1())
                            .children(right.into_iter().map(button)),
                    ),
            )
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "prompt_test.rs"]
mod tests;

#[cfg(test)]
pub(crate) fn arm_for_test(cx: &mut gpui::VisualTestContext) {
    for _ in 0..2 {
        cx.update(|w, c| {
            w.draw(c).clear(c);
            w.simulate_next_frame(c);
        });
    }
    cx.executor().advance_clock(PRESENTATION_TIME);
}
