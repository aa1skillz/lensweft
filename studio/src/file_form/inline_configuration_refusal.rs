//! Field-local presentation of exact declined authoring inputs. No file access.
use super::*;
use std::cell::Cell;

pub(super) struct InlineRefusal {
    pin: DraftPin,
    target: Target,
    edit: Option<BindingTarget>,
    visit: FocusHandle,
    refused: Cell<Option<(usize, &'static str)>>,
    _literal_repaints: Vec<gpui::Subscription>,
}

impl InlineRefusal {
    pub(super) fn is_shown(&self) -> bool {
        self.refused.get().is_some()
    }

    pub(super) fn for_form(
        entry: &Entry,
        mode: FormMode,
        rows: &[Row],
        session: &Rc<()>,
        draft: &Draft,
        picker: &Picker,
        cx: &mut Context<Studio>,
    ) -> Option<Box<Self>> {
        let (literals, edit) = match (mode, entry.id, entry.version) {
            (FormMode::Insert, _, _) if one_field::lists() && browser_target::page_form(entry) => (
                rows.iter()
                    .flat_map(|row| {
                        row.literal().into_iter().chain(
                            row.browser_target
                                .iter()
                                .flat_map(|target| target.all_inputs()),
                        )
                    })
                    .collect(),
                None,
            ),
            _ if entry.typed_pure_form() => (
                rows.iter()
                    .filter_map(|r| r.input.as_ref().map(LiteralEditor::entity))
                    .collect(),
                if matches!(mode, FormMode::Insert) {
                    None
                } else {
                    Some(draft.binding_target()?)
                },
            ),
            (FormMode::Insert, "file.exists", 1) => {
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
                (vec![path.literal()?], None)
            }
            (FormMode::Insert, crate::catalog::EXCEL_SESSION_READ_RANGE_ID, 1) => {
                let [_, sheet, range, _] = rows else {
                    return None;
                };
                if !rows
                    .iter()
                    .zip([
                        ExcelSessionRow::ReadSession,
                        ExcelSessionRow::Sheet,
                        ExcelSessionRow::Range,
                        ExcelSessionRow::Table,
                    ])
                    .all(|(row, kind)| ExcelSessionRow::for_field(entry, row.field) == Some(kind))
                {
                    return None;
                }
                (vec![sheet.literal()?, range.literal()?], None)
            }
            (FormMode::Single(field), "excel.read_file", 1)
                if picker.restore_panel == Some(Panel::Properties)
                    && matches!(
                        saved_excel_read_destination::SavedInput::for_entry(entry),
                        Some(saved_excel_read_destination::SavedInput::Worksheet)
                    ) =>
            {
                let [row] = rows else {
                    return None;
                };
                let (current_entry, current_field) =
                    saved_excel_read_destination::SavedInput::Worksheet.editable(draft)?;
                if !std::ptr::eq(current_entry, entry)
                    || !std::ptr::eq(current_field, field)
                    || !std::ptr::eq(row.field, field)
                    || field.role != FieldRole::Input
                    || field.ty != FieldType::Text
                    || !field.required
                {
                    return None;
                }
                (
                    vec![row.input.as_ref()?.entity()],
                    Some(draft.binding_target()?),
                )
            }
            (FormMode::All, "text.replace", 1)
                if picker.restore_panel == Some(Panel::Properties) =>
            {
                let [source, find, _, _] = rows else {
                    return None;
                };
                let mut canonical = entry.fields();
                if rows.iter().any(|row| {
                    canonical
                        .next()
                        .is_none_or(|field| !std::ptr::eq(row.field, field))
                }) || canonical.next().is_some()
                {
                    return None;
                }
                (
                    vec![
                        source.input.as_ref()?.entity(),
                        find.input.as_ref()?.entity(),
                    ],
                    Some(draft.binding_target()?),
                )
            }
            _ => return None,
        };
        let literal_repaints = literals
            .into_iter()
            .map(|input| {
                cx.observe(input, |s, changed, cx| {
                    let Some(picker) = &s.picker else {
                        return;
                    };
                    let Phase::Bindings(form) = &picker.phase else {
                        return;
                    };
                    let Some(inline) = &form.inline_refusal else {
                        return;
                    };
                    if form.entry.excel_session_insert() {
                        cx.notify();
                    }
                    let Some((index, reason)) = inline.refused.get() else {
                        return;
                    };
                    let Some(row) = form.rows.get(index) else {
                        return;
                    };
                    if (row.literal() != Some(&changed)
                        && !row
                            .browser_target
                            .as_ref()
                            .is_some_and(|t| t.all_inputs().contains(&&changed)))
                        || !inline.current(s, picker)
                    {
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
                    let active = Self::row_refusal(
                        form,
                        row,
                        s.document.editable(),
                        picker.filter.locale,
                        cx,
                    );
                    let repaired_footer = active.is_none() && picker.error == Some(reason);
                    if active != Some(reason) {
                        inline.reset();
                    }
                    if repaired_footer && let Some(picker) = &mut s.picker {
                        picker.error = None;
                    }
                    cx.notify();
                })
            })
            .collect();
        Some(Box::new(Self {
            pin: DraftPin::for_draft(session, draft),
            target: picker.target.clone(),
            edit,
            visit: picker.cancel.clone(),
            refused: Cell::new(None),
            _literal_repaints: literal_repaints,
        }))
    }

    fn row_refusal(
        form: &BindingForm,
        row: &Row,
        draft: Option<&Draft>,
        locale: Locale,
        cx: &App,
    ) -> Option<&'static str> {
        if browser_target::page_form(form.entry) {
            form.check_row(row, locale, cx).err()
        } else if form.entry.typed_pure_form() {
            form.pure_refusal(row, draft?, locale, cx)
        } else if (form.entry.id, form.entry.version) == ("text.replace", 1) {
            text_literal_refusal(form.entry, row, locale, cx)
        } else if let Some(kind) = ExcelSessionRow::for_field(form.entry, row.field) {
            let value = row.literal()?.read(cx).value();
            excel_session_insert::read_range_literal_refusal(kind, value)
                .map(|message| locale.label(message))
        } else if matches!(
            saved_excel_read_destination::SavedInput::for_entry(form.entry),
            Some(saved_excel_read_destination::SavedInput::Worksheet)
        ) {
            let input = saved_excel_read_destination::SavedInput::Worksheet;
            let draft = draft?;
            let (entry, canonical) = input.editable(draft)?;
            if !std::ptr::eq(entry, form.entry) || !std::ptr::eq(canonical, row.field) {
                return None;
            }
            match row.change(locale, cx) {
                Err(reason) => Some(reason),
                Ok(Change::Input { key, value }) if key == canonical.key => input
                    .population_refusal(canonical, draft, value.as_ref())
                    .map(|message| locale.label(message)),
                _ => None,
            }
        } else {
            row.change(locale, cx).err()
        }
    }

    fn current(&self, studio: &Studio, picker: &Picker) -> bool {
        !studio.file_busy
            && picker.action_preview.is_none()
            && picker.cancel == self.visit
            && picker.target.slot == self.target.slot
            && studio.document.editable().is_some_and(|draft| {
                self.pin.matches_draft(&studio.document_session, draft)
                    && self
                        .edit
                        .as_ref()
                        .is_none_or(|edit| draft.binding_target().as_ref() == Some(edit))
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
            || !matches!(&picker.phase, Phase::Bindings(active) if std::ptr::eq(&**active, form))
            || picker.error != Some(reason)
            || form.composing(cx)
        {
            return None;
        }
        let row = form.rows.get(index)?;
        (Self::row_refusal(form, row, studio.document.editable(), locale, cx) == Some(reason))
            .then_some((index, reason))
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
        .flex()
        .items_start()
        .gap_1()
        .child(Icon::Warning.glyph(theme.danger).flex_none())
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
