//! Synthetic form only. Studio never launches this fixture.
#[path = "../src/catalog.rs"]
pub mod catalog;
mod code_editor {
    include!("../src/ui/code_editor.rs");
    #[cfg(test)]
    mod tests {
        include!("../src/ui/code_editor_tests.rs");
    }
}
#[path = "../src/style.rs"]
pub mod style;

use catalog::Locale;
use code_editor::{CodeDraft, Language, Problem, Request, Source, project_theme};
use gpui::{
    App, Context, FocusHandle, KeyDownEvent, Modifiers, Role, Window, WindowOptions, div,
    prelude::*, px, rgb,
};
use style::{Theme, metrics};

struct Fixture {
    fields: [Source; 4],
    editing: Option<(usize, CodeDraft)>,
    error: Option<Problem>,
    focus: FocusHandle,
    locale: Locale,
    dark: bool,
    comfortable: bool,
}

impl Fixture {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            fields: [
                Source::Code(Language::JavaScript, "const name = 'Việt Nam';".into()),
                Source::Code(Language::Python, "name = 'Việt Nam'".into()),
                Source::Code(Language::Json, "{\n  \"name\": \"Việt Nam\"\n}".into()),
                Source::Expression("subtotal + tax".into()),
            ],
            editing: None,
            error: None,
            focus,
            locale: Locale::En,
            dark: false,
            comfortable: true,
        }
    }

    fn open(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.editing.is_some() {
            return;
        }
        match CodeDraft::open(&self.fields[index], window, cx) {
            Ok(draft) => {
                draft.focus(window, cx);
                self.editing = Some((index, draft));
                self.error = None;
            }
            Err(problem) => self.error = Some(problem),
        }
        cx.notify();
    }

    fn request(&mut self, request: &Request, window: &mut Window, cx: &mut Context<Self>) {
        let Some((index, draft)) = &self.editing else {
            return;
        };
        if draft.composing(cx) {
            return;
        }
        if let Request::Rejected(problem) = request {
            self.error = Some(*problem);
            cx.notify();
            return;
        }
        if matches!(request, Request::Apply) {
            match draft.apply(cx) {
                Ok(source) => self.fields[*index] = source,
                Err(problem) => {
                    self.error = Some(problem);
                    draft.focus_problem(problem, window, cx);
                    cx.notify();
                    return;
                }
            }
        }
        self.editing = None;
        self.error = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers == Modifiers::control() {
            if let Some(index) = ["1", "2", "3", "4"].iter().position(|k| *k == key.key) {
                self.open(index, window, cx);
            }
            return;
        }
        if key.modifiers != Modifiers::default() {
            return;
        }
        match key.key.as_str() {
            "f6" => {
                self.locale = if self.locale == Locale::En {
                    Locale::Vi
                } else {
                    Locale::En
                }
            }
            "f7" => {
                self.dark = !self.dark;
                project_theme(self.dark, cx);
            }
            "f8" => self.comfortable = !self.comfortable,
            _ => return,
        }
        cx.notify();
    }
}

impl Render for Fixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = self.locale;
        let palette = if self.dark { Theme::DARK } else { Theme::LIGHT };
        let height = if self.comfortable {
            metrics::ROW_COMFORTABLE
        } else {
            metrics::ROW_COMPACT
        };
        let button = |id: usize, label: String| {
            div()
                .id(("field", id))
                .role(Role::Button)
                .aria_label(label.clone())
                .h(px(height))
                .px_3()
                .flex()
                .items_center()
                .rounded(px(metrics::CONTROL_RADIUS))
                .bg(rgb(palette.panel))
                .border_1()
                .border_color(rgb(palette.control_outline))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(palette.hover)).text_color(rgb(palette.ink)))
                .child(label)
        };
        let mut form = div()
            .size_full()
            .flex()
            .flex_col()
            .p_3()
            .gap_3()
            .track_focus(&self.focus)
            .key_context("Authoring")
            .bg(rgb(palette.workspace))
            .text_color(rgb(palette.ink))
            .text_size(px(metrics::BODY))
            .child(locale.label([
                "Synthetic form · Authoring only",
                "Biểu mẫu thử · Chỉ soạn thảo",
            ]))
            .child(locale.label([
                "F6 Language · F7 Theme · F8 Density",
                "F6 Ngôn ngữ · F7 Giao diện · F8 Mật độ",
            ]))
            .on_key_down(cx.listener(Self::key));
        if let Some((index, draft)) = &self.editing {
            form = form
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(self.fields[*index].label(locale))
                        .child(
                            button(4, locale.label(["Cancel · Esc", "Hủy · Esc"]).into()).on_click(
                                cx.listener(|this, _, w, cx| this.request(&Request::Cancel, w, cx)),
                            ),
                        )
                        .child(
                            button(
                                5,
                                locale
                                    .label(["Apply · Ctrl+Enter", "Áp dụng · Ctrl+Enter"])
                                    .into(),
                            )
                            .bg(rgb(palette.accent))
                            .text_color(rgb(palette.accent_on))
                            .on_click(
                                cx.listener(|this, _, w, cx| this.request(&Request::Apply, w, cx)),
                            ),
                        ),
                )
                .child(div().flex_1().min_h_0().child(draft.view(
                    locale,
                    height,
                    cx.listener(Self::request),
                )));
        } else {
            for (index, source) in self.fields.iter().enumerate() {
                form = form.child(
                    button(
                        index,
                        format!("Ctrl+{}   {}", index + 1, source.label(locale)),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.open(index, w, cx))),
                );
            }
        }
        if let Some(problem) = self.error {
            let message = problem.message(locale);
            form = form.child(
                div()
                    .id("authoring-error")
                    .role(Role::Alert)
                    .aria_label(message.clone())
                    .text_color(rgb(palette.danger))
                    .child(message),
            );
        }
        form
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        gpui_component::init(cx);
        project_theme(false, cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        cx.open_window(WindowOptions::default(), |window, cx| {
            cx.new(|cx| Fixture::new(window, cx))
        })
        .detach();
    });
}
