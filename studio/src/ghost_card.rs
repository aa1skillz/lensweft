//! The step that is being filled in, at its place in the workflow. It is drawn
//! from the form alone: the workflow does not have it, and Cancel leaves nothing
//! behind.
use super::*;
use lensweft_editor::InsertionSlot;

const EMPTY: Msg = Msg::Source("Not filled in yet", "Chưa điền");

/// What the card says: the action, and the first thing filled in with the name
/// of the result.
struct Words {
    title: String,
    detail: String,
}

impl Studio {
    /// Where the new step goes, while its form is open.
    pub(super) fn ghost_place(&self) -> Option<&InsertionSlot> {
        let picker = self.picker.as_ref().filter(|_| self.form_is_open())?;
        picker.adds().then_some(&picker.target.slot)
    }

    /// The card of a chosen step. While a step is added, only its own is marked.
    pub(super) fn marks_step(&self, draft: &Draft, step: &Id) -> bool {
        draft.step_selected(step) && self.ghost_place().is_none()
    }

    fn ghost_words(&self, picker: &Picker, cx: &App) -> Words {
        let locale = picker.filter.locale;
        let title = match &picker.table_form {
            Some(form) => self.table_form_heading(picker, form).0,
            None => self.picker_head(picker, self.theme()).1,
        };
        let (given, made) = match (&picker.table_form, &picker.phase) {
            (Some(form), _) => (form.given_words(self, cx), form.made_words(cx)),
            (None, Phase::Bindings(form)) => {
                let made = form.made_words(cx).or_else(|| {
                    (form.entry().id == crate::catalog::PDF_MERGE_ID).then(|| {
                        locale
                            .label(Msg::Source("merged PDF", "PDF đã gộp"))
                            .to_owned()
                    })
                });
                (form.given_words(locale, cx), made)
            }
            (None, Phase::Configure(_, form)) => {
                (Some(form.input.read(cx).value().to_owned()), None)
            }
            _ => (None, None),
        };
        let one_line = |words: String| {
            let line = words.split_whitespace().collect::<Vec<_>>().join(" ");
            (!line.is_empty()).then_some(line)
        };
        let detail = match (given.and_then(one_line), made.and_then(one_line)) {
            (Some(given), Some(made)) => format!("{given} → {made}"),
            (Some(given), None) => given,
            (None, _) => locale.label(EMPTY).to_owned(),
        };
        Words { title, detail }
    }

    fn ghost_icon(&self, picker: &Picker, theme: Theme) -> Div {
        match &picker.table_form {
            Some(form) => self.table_form_icon(form, theme),
            None => self.picker_head(picker, theme).0,
        }
    }

    /// On the canvas, as large as the card that the step will have.
    pub(super) fn ghost_card(&self, zoom: f32, theme: Theme, cx: &App) -> AnyElement {
        let Some(picker) = &self.picker else {
            return gpui::Empty.into_any_element();
        };
        let words = self.ghost_words(picker, cx);
        let letters = flowchart_paint::letters(zoom);
        let side = 34. * letters.max(0.6);
        self.ghost_frame(&words, theme)
            .debug_selector(|| "ghost-card".into())
            .size_full()
            .rounded(px(flowchart_paint::CARD_RADIUS * zoom))
            .px(px(10. * zoom))
            .gap(px(10. * letters))
            .bg(rgb(theme.node))
            .text_size(px(flowchart_paint::title_size(metrics::BODY, letters)))
            .line_height(px(18. * letters.max(0.85)))
            .child(
                self.ghost_icon(picker, theme)
                    .size(px(side))
                    .rounded(px(metrics::CARD_RADIUS * letters)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(words.title),
                    )
                    .when(flowchart_paint::show_detail(zoom), |lines| {
                        lines.child(
                            div()
                                .debug_selector(|| "ghost-detail".into())
                                .truncate()
                                .text_size(px(flowchart_paint::caption_size(
                                    metrics::CAPTION,
                                    letters,
                                )))
                                .text_color(rgb(theme.muted))
                                .child(words.detail),
                        )
                    }),
            )
            .into_any_element()
    }

    /// In the list of steps, as high as the row that the step will have.
    pub(super) fn ghost_row(&self, theme: Theme, cx: &App) -> Option<AnyElement> {
        let picker = self.picker.as_ref()?;
        let words = self.ghost_words(picker, cx);
        let row = self
            .ghost_frame(&words, theme)
            .debug_selector(|| "ghost-row".into())
            .h(px(self.step_row_height()))
            .w_full()
            .rounded(px(metrics::CONTROL_RADIUS))
            .px(px(10.))
            .gap(px(8.))
            .bg(rgb(theme.workspace))
            .text_size(px(metrics::BODY))
            .child(self.ghost_icon(picker, theme))
            .child(
                div()
                    .flex_none()
                    .max_w(gpui::relative(0.6))
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(words.title),
            )
            .child(
                div()
                    .debug_selector(|| "ghost-detail".into())
                    .min_w_0()
                    .truncate()
                    .text_size(px(metrics::CAPTION))
                    .text_color(rgb(theme.muted))
                    .child(words.detail),
            );
        Some(div().w_full().py(px(3.)).child(row).into_any_element())
    }

    fn ghost_frame(&self, words: &Words, theme: Theme) -> Stateful<Div> {
        let said = self.locale.label(Msg::Source("New step", "Bước mới"));
        div()
            .id("ghost")
            .role(Role::Group)
            .aria_label(format!("{said}: {}", words.title))
            .aria_description(words.detail.clone())
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .border_2()
            .border_dashed()
            .border_color(rgb(theme.accent))
    }

    /// Brings the place of the new step into sight, beside the open form. It is
    /// drawn first, because opening the form gives the canvas another size.
    pub(super) fn show_ghost(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |studio, window, cx| {
                if studio.ghost_place().is_some()
                    && let Some(place) = studio.ghost_bounds()
                {
                    studio.reveal(place, window);
                    cx.notify();
                }
            });
            cx.notify();
        });
    }

    fn ghost_bounds(&self) -> Option<Bounds<Pixels>> {
        let draft = self.document.editable()?;
        if draft.view == View::Steps {
            let key = self.picker.as_ref()?.target.key();
            let controls = self.canvas_controls.borrow();
            return Some(controls.get(&key)?.bounds.get());
        }
        let graph = self.flow_graph(draft);
        let ghost = graph
            .items
            .iter()
            .find(|item| matches!(item.kind, Kind::Ghost))?;
        let (x, y) = ghost.origin;
        let (w, h) = ghost.size;
        let from = self.world_to_screen((x, y))?;
        let to = self.world_to_screen((x + w, y + h))?;
        Some(Bounds::from_corners(from, to))
    }
}
