//! What the fields of an open form say, to see whether anything was changed.
use super::*;

impl BindingForm {
    pub(in crate::studio) fn answers(&self, cx: &App) -> Vec<String> {
        self.rows.iter().map(|row| row.answer(cx)).collect()
    }
}

impl Row {
    fn answer(&self, cx: &App) -> String {
        let literal = self.input.as_ref().map(|input| input.entity().read(cx));
        let target = self.browser_target.as_ref().map(|target| target.said(cx));
        let table = self.projection.as_ref().map(|table| table.said(cx));
        let made = self.new_local.as_ref().map(|made| made.name.read(cx));
        let mode = self.text_modes.as_ref();
        format!(
            "{:?}",
            (
                self.index,
                self.collision,
                literal.map(TextInput::value),
                target,
                table,
                made.map(TextInput::value),
                mode.map(|mode| (mode.mode as u8, mode.variable_id.as_ref().map(Id::as_str))),
            )
        )
    }
}

/// The part of a path that people know a file by.
pub(in crate::studio) fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

impl BindingForm {
    /// The first thing that is filled in, for the card of the new step.
    pub(in crate::studio) fn given_words(&self, locale: Locale, cx: &App) -> Option<String> {
        let given = self
            .rows
            .iter()
            .filter(|row| row.field.role != FieldRole::Output);
        given.filter_map(|row| row.words(locale, cx)).next()
    }

    /// Where the first result goes.
    pub(in crate::studio) fn made_words(&self, cx: &App) -> Option<String> {
        let mut made = self
            .rows
            .iter()
            .filter(|row| row.field.role == FieldRole::Output);
        let row = made.next()?;
        match (&row.new_local, row.selected()) {
            (_, Some((_, name))) => Some(name.clone()),
            (Some(new), None) => Some(new.name.read(cx).value().to_owned()),
            (None, None) => None,
        }
    }
}

impl Row {
    fn words(&self, locale: Locale, cx: &App) -> Option<String> {
        if let Some((_, name)) = self.selected() {
            return Some(name.clone());
        }
        let input = self.input.as_ref()?.entity().read(cx);
        let text = input.value().trim();
        if text.is_empty() {
            return None;
        }
        if file_collection_field_action(self.field, 0).is_some() {
            let files =
                typed_editors::file_paths_from_json(text, 1, typed_editors::ZIP_FILE_LIST_REQUIRED)
                    .ok()?;
            return Some(path_browse::counted(
                locale,
                files.paths().len(),
                "file",
                "files",
                "tệp",
            ));
        }
        let text = match self.field.ty {
            FieldType::FilePath | FieldType::FolderPath => file_name(text),
            FieldType::JSON => locale.label(Msg::Source("Structured data", "Dữ liệu có cấu trúc")),
            _ => text,
        };
        (!text.is_empty()).then(|| text.to_owned())
    }
}
