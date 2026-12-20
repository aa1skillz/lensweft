//! Field-local presentation of a real refused File Exists insertion. No file access.
use super::*;
use std::cell::Cell;

pub(super) struct InlineRefusal {
    pin: DraftPin,
    target: Target,
    visit: FocusHandle,
    refused: Cell<Option<(usize, &'static str)>>,
    _path_repaint: gpui::Subscription,
}

impl InlineRefusal {
    pub(super) fn for_insert(
        entry: &Entry,
        mode: FormMode,
        rows: &[Row],
        session: &Rc<()>,
        draft: &Draft,
        picker: &Picker,
        cx: &mut Context<Studio>,
    ) -> Option<Box<Self>> {
        if !matches!(mode, FormMode::Insert) || (entry.id, entry.version) != ("file.exists", 1) {
            return None;
        }
        let [path, output] = rows else {
            return None;
        };
        let mut fields = entry.fields();
        if !std::ptr::eq(fields.next()?, path.field)
            || !std::ptr::eq(fields.next()?, output.field)
            || fields.next().is_some()
            || !matches!(
                (&path.field.role, path.field.key, &path.field.ty),
                (FieldRole::Input, "path", FieldType::FilePath)
            )
            || !matches!(
                (&output.field.role, output.field.key, &output.field.ty),
                (FieldRole::Output, "exists", FieldType::Boolean)
            )
            || !path.field.required
            || !output.field.required
        {
            return None;
        }
        let path_repaint = cx.observe(path.literal()?, |s, changed, cx| {
            let Some(picker) = &s.picker else {
                return;
            };
            let Phase::Bindings(form) = &picker.phase else {
                return;
            };
            let Some(inline) = &form.inline_refusal else {
                return;
            };
            let Some((index, reason)) = inline.refused.get() else {
                return;
            };
            let Some(row) = form.rows.get(index) else {
                return;
            };
            if row.literal() != Some(&changed) || !inline.current(s, picker) {
                return;
            }
            if form.composing(cx) {
                // The mounted form hides its inline reason while composing,
                // but provisional text must not retire the footer.
                cx.notify();
                return;
            }
            // Reuse the existing pure row check only on the refused field.
            // Once repaired, it cannot resurrect before another actual Add.
            let change = row.change(picker.filter.locale, cx);
            let repaired_footer = change.is_ok() && picker.error == Some(reason);
            if change.err() != Some(reason) {
                inline.reset();
            }
            if repaired_footer && let Some(picker) = &mut s.picker {
                picker.error = None;
            }
            cx.notify();
        });
        Some(Box::new(Self {
            pin: DraftPin::for_draft(session, draft),
            target: picker.target.clone(),
            visit: picker.cancel.clone(),
            refused: Cell::new(None),
            _path_repaint: path_repaint,
        }))
    }

    fn current(&self, studio: &Studio, picker: &Picker) -> bool {
        !studio.file_busy
            && picker.action_preview.is_none()
            && picker.cancel == self.visit
            && picker.target.slot == self.target.slot
            && studio.document.editable().is_some_and(|draft| {
                self.pin.matches_draft(&studio.document_session, draft)
                    && &self.target.slot.workflow == draft.document().id()
                    && self.target.slot.revision == draft.document().revision()
            })
    }

    pub(super) fn reset(&self) {
        self.refused.set(None);
    }

    pub(super) fn record(&self, index: usize, reason: &'static str) {
        self.refused.set(Some((index, reason)));
    }

    pub(super) fn visible(
        &self,
        studio: &Studio,
        form: &BindingForm,
        locale: Locale,
        cx: &App,
    ) -> Option<(usize, &'static str)> {
        let (index, reason) = self.refused.get()?;
        let picker = studio.picker.as_ref()?;
        if !self.current(studio, picker)
            || !matches!(&picker.phase, Phase::Bindings(active) if std::ptr::eq(active, form))
            || picker.error != Some(reason)
            || form.composing(cx)
        {
            return None;
        }
        let row = form.rows.get(index)?;
        (row.change(locale, cx).err() == Some(reason)).then_some((index, reason))
    }
}

pub(super) fn field_refusal(index: usize, reason: &'static str, theme: Theme) -> Stateful<Div> {
    let id = format!("configuration-refusal-{index}");
    div()
        .id(id.clone())
        .debug_selector(move || id.clone())
        .text_size(px(metrics::CAPTION))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(theme.danger))
        // The same localized instruction delivered by the existing footer.
        .min_w_0()
        .child(
            div()
                .id(("configuration-refusal-reason", index))
                .debug_selector(move || format!("configuration-refusal-reason-{index}"))
                .role(Role::Label)
                .aria_label(reason)
                .child(reason),
        )
}
