//! The canvas of a workflow without steps says how to start.
use super::*;

const TITLE: Msg = Msg::Source("What comes first?", "Bắt đầu bằng gì?");
const HINT: Msg = Msg::Source(
    "Start with a file, or choose any action.",
    "Bắt đầu với một tệp, hoặc chọn hành động bất kỳ.",
);
const ALL: Msg = Msg::Source("All actions", "Mọi hành động");
/// The least room for the bird and the line under the title.
const ROOMY: (f32, f32) = (480., 560.);
const BIRD: f32 = 56.;

impl Studio {
    pub(super) fn empty_workflow_hint(
        &self,
        draft: &Draft,
        shell: &Shell,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        // The card of the first step stands there while its form is open.
        if !draft.root().nodes.is_empty() || self.ghost_place().is_some() {
            return None;
        }
        let locale = self.locale;
        let canvas = &shell.layout.canvas;
        let (width, height) = (canvas.w as f32, canvas.h as f32);
        let steps = draft.view != View::Flowchart;
        let roomy = width >= ROOMY.0 && height >= ROOMY.1;
        // In the middle of what can be seen, like Start and End.
        let place = { div().absolute().left_0() }
            .right_0()
            .flex()
            .justify_center();
        // Clear of the centred Start and End, and of the row in Steps.
        let place = if steps {
            place.top(px(72.))
        } else if roomy {
            place.top(px(height / 2. + 84.))
        } else {
            place.bottom(px(shell.canvas_bar()
                + self.overview_bottom_height(shell)
                + 12.))
        };
        // Only what runs is a first step to offer.
        let entries = Filter::default().results("");
        let first = ["csv.read", crate::catalog::EXCEL_READ_FILE_ID]
            .into_iter()
            .filter_map(|id| {
                entries
                    .iter()
                    .copied()
                    .find(|entry| entry.id == id && library::runs(entry))
            });
        let mut buttons = div().flex().flex_wrap().justify_center().gap_2();
        for (index, entry) in first.enumerate() {
            let title = locale.label(entry.title);
            let id = ("empty-workflow-first", index);
            let icon = library::library_icon(entry);
            let control = if index == 0 {
                ui::dialog::primary(theme, button_base(theme, id))
                    .px_3()
                    .child(icon.glyph(theme.accent_on))
            } else {
                button(theme, id)
                    .px_3()
                    .bg(rgb(theme.workspace))
                    .border_color(rgb(theme.button_edge))
                    .child(icon.glyph(theme.ink))
            };
            buttons = buttons.child(
                control
                    .debug_selector(move || format!("empty-workflow-{}", entry.id))
                    .aria_label(title)
                    .child(title)
                    .on_click(cx.listener(move |this, _, w, c| {
                        this.start_workflow_with(entry, w, c);
                    })),
            );
        }
        Some(
            place.px_3().child(
                div()
                    .debug_selector(|| "empty-workflow".into())
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_center()
                    .min_w_0()
                    .when(roomy, |hint| {
                        hint.child(shell_bar::bird(BIRD, theme).mb_3())
                    })
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(metrics::TITLE))
                            .child(locale.label(TITLE)),
                    )
                    .when(roomy, |hint| {
                        hint.child(
                            div()
                                .mt_1()
                                .text_color(rgb(theme.muted))
                                .child(locale.label(HINT)),
                        )
                    })
                    .child(
                        div().pt_3().child(
                            buttons.child(
                                button(theme, "empty-workflow-add")
                                    .debug_selector(|| "empty-workflow-add".into())
                                    .aria_label(locale.label(ALL))
                                    .aria_keyshortcuts("A")
                                    .px_3()
                                    .bg(rgb(theme.workspace))
                                    .border_color(rgb(theme.button_edge))
                                    .child(locale.label(ALL))
                                    .on_click(cx.listener(|this, _, w, c| {
                                        this.execute(palette::Command::Insert, w, c)
                                    })),
                            ),
                        ),
                    ),
            ),
        )
    }

    /// Open the form of this action for the first place of the workflow.
    /// Nothing is added before the form is.
    fn start_workflow_with(
        &mut self,
        entry: &'static Entry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked(cx) {
            return;
        }
        let Some(target) = self
            .document
            .editable()
            .filter(|draft| draft.root().nodes.is_empty())
            .map(Draft::target_after_selection)
        else {
            return;
        };
        self.stage_entry(entry, target, window, cx);
    }
}

#[cfg(all(test, target_os = "linux", debug_assertions))]
#[path = "empty_workflow_test.rs"]
mod tests;
