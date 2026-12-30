//! What a form says while it makes its rows. The longer it takes, the more it
//! says: nothing, a thin line, what is being read with a way to stop, and when
//! it ends by itself.
use super::*;
use crate::ui::parts::{Button, Density, Parts};
use std::time::Duration;

const LINE: Duration = Duration::from_millis(200);
const WORDS: Duration = Duration::from_secs(1);
const LONG: Duration = Duration::from_secs(10);
/// Two presses that are so near are one.
const TWICE: Duration = Duration::from_millis(400);

/// How much there is to say after this time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Stage {
    Quiet,
    Line,
    Words,
    Long,
}

impl Stage {
    pub(super) fn after(took: Duration) -> Self {
        match took {
            took if took >= LONG => Self::Long,
            took if took >= WORDS => Self::Words,
            took if took >= LINE => Self::Line,
            _ => Self::Quiet,
        }
    }
}

impl Studio {
    /// The work on the rows began. It says more as time goes on. Work that the
    /// user asks for by name says at once what it does.
    pub(super) fn preview_begins(&mut self, asked: bool, cx: &mut Context<Self>) {
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        let mut before = if asked { WORDS } else { Duration::ZERO };
        let since = cx.background_executor().now() - before;
        let preview = &mut form.preview;
        (preview.state, preview.since) = (preview::State::Working, Some(since));
        cx.notify();
        cx.spawn(async move |this, cx| {
            for next in [LINE, WORDS, LONG] {
                if next <= before {
                    continue;
                }
                cx.background_executor().timer(next - before).await;
                before = next;
                // A timer may be a moment early, and there is no later one.
                while cx.background_executor().now() < since + next {
                    cx.background_executor()
                        .timer(Duration::from_millis(5))
                        .await;
                }
                let goes_on = this.update(cx, |studio, cx| {
                    let form = studio.table_form();
                    let goes_on = form.is_some_and(|form| form.preview.since == Some(since));
                    if goes_on {
                        cx.notify();
                    }
                    goes_on
                });
                if !matches!(goes_on, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    /// The button beside the words: stop, and make the rows after all.
    fn press_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.table_form_current(window, cx);
        let now = cx.background_executor().now();
        let Some(form) = self.picker.as_mut().and_then(|p| p.table_form.as_mut()) else {
            return;
        };
        let trial =
            self.python_trial && form.script().is_some_and(|script| !script.is_javascript());
        let preview = &mut form.preview;
        let before = preview.pressed.replace(now);
        if before.is_some_and(|before| now.duration_since(before) < TWICE) {
            return;
        }
        match preview.state {
            preview::State::Working => {
                if trial {
                    preview.request_trial_stop(form.place.locale);
                } else {
                    preview.halt();
                }
                cx.notify();
            }
            preview::State::Stopped(_) if current && preview.script => {
                self.try_script(window, cx);
            }
            preview::State::Stopped(_) if current => {
                self.refresh_preview(cx);
                self.preview_begins(true, cx);
            }
            _ => {}
        }
    }

    fn preview_button(
        &self,
        form: &TableForm,
        words: &'static str,
        icon: Icon,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        Parts::new(theme, Density::Compact)
            .button("table-form-rows-stop", Button::Secondary, words, Some(icon))
            .debug_selector(|| "table-form-rows-stop".into())
            .flex_none()
            // Only a click: with a key it comes when the key is let go, so a key
            // that is held does not press what comes in the place of Stop.
            .track_focus(&form.preview.press)
            .on_click(cx.listener(|s, _, w, c| s.press_preview(w, c)))
    }

    /// Along the top edge, so nothing below it moves. It has the whole width: a
    /// part would look like a share of the work, and nobody knows that share.
    pub(super) fn waiting_line(
        &self,
        form: &TableForm,
        theme: Theme,
        cx: &App,
    ) -> Option<Stateful<Div>> {
        let stage = form.preview.stage(cx)?;
        let line = div()
            .id("table-form-line")
            .debug_selector(|| "table-form-line".into())
            .role(Role::ProgressIndicator)
            .aria_label(form.preview.work_words(form.place.locale))
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .h(px(2.))
            .bg(rgb(theme.accent));
        (stage >= Stage::Line).then_some(line)
    }

    /// What it does, and a way to stop: in the line above the rows of the
    /// settings before, or alone.
    pub(super) fn waiting_words(
        &self,
        form: &TableForm,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        let locale = form.place.locale;
        let preview = &form.preview;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let stage = preview.stage(cx).filter(|stage| *stage >= Stage::Words)?;
        let mut words = preview.work_words(locale);
        if stage == Stage::Long {
            words.push_str(". ");
            words.push_str(say(
                "It ends by itself if it takes too long.",
                "Việc này tự kết thúc nếu kéo dài quá lâu.",
            ));
        }
        Some(
            div()
                .id("table-form-waits")
                .debug_selector(|| "table-form-waits".into())
                .role(Role::Status)
                .aria_label(words.clone())
                .flex()
                .flex_1()
                .flex_wrap()
                .items_center()
                .gap_2()
                .min_w(px(220.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(120.))
                        .whitespace_normal()
                        .child(words),
                )
                .child(self.preview_button(form, say("Stop", "Dừng"), Icon::Stop, theme, cx)),
        )
    }

    /// There are no rows, and why. One press makes the rows after all.
    pub(super) fn stopped_view(
        &self,
        form: &TableForm,
        words: Msg,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let locale = form.place.locale;
        let say = |en, vi| locale.label(Msg::Source(en, vi));
        let words = locale.label(words);
        div()
            .id("table-form-stopped")
            .debug_selector(|| "table-form-stopped".into())
            .role(Role::Status)
            .aria_label(words)
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w(px(160.))
                    .whitespace_normal()
                    .text_color(rgb(theme.muted))
                    .child(words),
            )
            .child(match form.preview.script {
                true => {
                    self.preview_button(form, say("Try again", "Thử lại"), Icon::Runs, theme, cx)
                }
                false => self.preview_button(
                    form,
                    say("Show the rows", "Xem các hàng"),
                    Icon::Table,
                    theme,
                    cx,
                ),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_work_says_nothing_and_long_work_more() {
        let after = |millis| Stage::after(Duration::from_millis(millis));
        assert_eq!([after(0), after(199)], [Stage::Quiet; 2]);
        assert_eq!([after(200), after(999)], [Stage::Line; 2]);
        assert_eq!([after(1_000), after(9_999)], [Stage::Words; 2]);
        assert_eq!(after(10_000), Stage::Long);
    }
}
