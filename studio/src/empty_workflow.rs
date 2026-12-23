//! The canvas of a workflow without steps says how to start.
use super::*;

const TITLE: Msg = Msg::Source("Add the first step", "Thêm bước đầu tiên");
const HINT: Msg = Msg::Source(
    "Choose an Action, or press A.",
    "Chọn một Hành động hoặc nhấn A.",
);
const ADD: Msg = Msg::Source("Choose an Action…", "Chọn Hành động…");

impl Studio {
    pub(super) fn empty_workflow_hint(
        &self,
        draft: &Draft,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !draft.root().nodes.is_empty() {
            return None;
        }
        let locale = self.locale;
        let place = div().absolute().left_0().right_0().flex().justify_center();
        // Clear of the centred Start and End, and of the row in Steps.
        let place = if draft.view == View::Flowchart {
            place.bottom(px(shell.canvas_bar()
                + self.overview_bottom_height(shell)
                + 12.))
        } else {
            place.top(px(shell.designer_header() + 72.))
        };
        Some(
            place.px_3().child(
                div()
                    .debug_selector(|| "empty-workflow".into())
                    .flex()
                    .items_center()
                    .gap_3()
                    .min_w_0()
                    .px_3()
                    .py_2()
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .bg(rgb(theme.panel))
                    .child(
                        div()
                            .min_w_0()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(locale.label(TITLE)),
                            )
                            .child(
                                div()
                                    .text_size(px(metrics::CAPTION))
                                    .text_color(rgb(theme.muted))
                                    .child(locale.label(HINT)),
                            ),
                    )
                    .child(
                        button(theme, "empty-workflow-add")
                            .debug_selector(|| "empty-workflow-add".into())
                            .aria_label(locale.label(ADD))
                            .px_2()
                            .border_color(rgb(theme.control_outline))
                            .child(Icon::Plus.glyph(theme.accent))
                            .child(locale.label(ADD))
                            .on_click(cx.listener(|this, _, w, c| {
                                this.execute(palette::Command::Insert, w, c)
                            })),
                    ),
            ),
        )
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "empty_workflow_test.rs"]
mod tests;
