//! Read-only evidence for the exact file returned by Browse.
use super::*;
use lensweft_runtime::{
    ReadError, SelectedFile,
    file_encoding::FileEncoding,
    limits::{MAX_TABLE_FILE_BYTES, MAX_TEXT_FILE_BYTES},
    table_intake::{self, WorkbookPreview, WorkbookSheet},
};
use lensweft_wait::{Deadline, StopSignal};
use std::{sync::Arc, time::Duration};

pub(in crate::studio::file_form) enum Sample {
    Exists,
    Text {
        lines: usize,
        first: Vec<String>,
    },
    Sheet {
        name: String,
        preview: WorkbookPreview,
    },
}

#[derive(Clone, Eq, PartialEq)]
enum Options {
    Exists,
    Text(FileEncoding),
    Sheet { name: String, range: Option<String> },
}

impl Options {
    fn from_form(form: &BindingForm, cx: &App) -> Option<Self> {
        let input = |key| {
            let row = form.rows.iter().find(|row| row.field.key == key)?;
            if row.selected().is_some() {
                return None;
            }
            if let Some(option) = row.option() {
                return Some(option);
            }
            let literal = row.literal()?.read(cx);
            (!literal.is_composing()).then(|| literal.value())
        };
        match form.entry.id {
            "file.exists" => Some(Self::Exists),
            "file.read_text" => {
                let row = form.rows.iter().find(|row| row.field.key == "encoding")?;
                let encoding = match input("encoding") {
                    Some("") => FileEncoding::default(),
                    Some(value) => FileEncoding::from_id(value)?,
                    None if row.literal().is_none()
                        && row.selected().is_none()
                        && row.index == 0 =>
                    {
                        FileEncoding::default()
                    }
                    None => return None,
                };
                Some(Self::Text(encoding))
            }
            "excel.read_file" => {
                let range = form.rows.iter().find(|row| row.field.key == "range")?;
                if range.selected().is_some() {
                    return None;
                }
                let name = input("sheet")?.to_owned();
                let range = input("range").filter(|s| !s.is_empty()).map(str::to_owned);
                Some(Self::Sheet { name, range })
            }
            _ => None,
        }
    }

    fn read(&self, path: String, stop: StopSignal) -> Result<Option<Sample>, ReadError> {
        let limit = match self {
            Self::Exists => u64::MAX,
            Self::Text(_) => MAX_TEXT_FILE_BYTES as u64,
            Self::Sheet { .. } => MAX_TABLE_FILE_BYTES as u64,
        };
        let control = Arc::new(stop.control());
        let deadline = Deadline::after(Duration::from_secs(5)).expect("fixed budget");
        let file = SelectedFile::hold_up_to(path, limit, control.clone(), deadline)?;
        let result = match self {
            Self::Exists => Some(Sample::Exists),
            Self::Text(encoding) => {
                let text = encoding.preview(&file, &control, deadline)?;
                Some(Sample::Text {
                    lines: text.lines().count(),
                    first: text
                        .lines()
                        .take(3)
                        .map(|line| line.chars().take(90).collect())
                        .collect(),
                })
            }
            Self::Sheet { name, range } => Some(Sample::Sheet {
                name: name.clone(),
                preview: table_intake::workbook_preview(
                    &file,
                    name,
                    range.as_deref(),
                    &control,
                    deadline,
                )?,
            }),
        };
        Ok(result)
    }
}

pub(super) struct Observation {
    token: Rc<()>,
    stop: StopSignal,
    path: String,
    options: Options,
    sheets: Vec<WorkbookSheet>,
    sample: Option<Sample>,
}

impl Drop for Observation {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

impl BindingForm {
    pub(in crate::studio::file_form) fn path_sample(&self, cx: &App) -> Option<&Sample> {
        self.path_browse.chosen_file(&self.rows, cx)?;
        let observed = self.path_browse.observation.as_ref()?;
        (Options::from_form(self, cx).as_ref() == Some(&observed.options))
            .then_some(observed.sample.as_ref())
            .flatten()
    }

    pub(in crate::studio::file_form) fn workbook_sheets(
        &self,
        cx: &App,
    ) -> Option<&[WorkbookSheet]> {
        let observed = self.path_browse.observation.as_ref()?;
        let path = self.path_browse.chosen_file(&self.rows, cx)?;
        if path != observed.path {
            return None;
        }
        Some(match observed.sample.as_ref() {
            Some(Sample::Sheet { preview, .. }) => &preview.sheets,
            _ => &observed.sheets,
        })
    }
}

impl Studio {
    pub(in crate::studio) fn sample_chosen_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.open_binding_form() else {
            return;
        };
        let Some(path) = form.path_browse.chosen_file(&form.rows, cx) else {
            return;
        };
        let Some(options) = Options::from_form(form, cx) else {
            return;
        };
        if form
            .path_browse
            .observation
            .as_ref()
            .is_some_and(|old| old.path == path && old.options == options)
        {
            return;
        }
        if form.entry.id == "excel.read_file"
            && form.path_browse.range_watch.is_none()
            && let Some(range) = form
                .rows
                .iter()
                .find(|row| row.field.key == "range")
                .and_then(|row| row.input.as_ref())
                .map(|input| input.entity().clone())
        {
            form.path_browse.range_watch =
                Some(cx.observe_in(&range, window, |studio, _, w, c| {
                    let timer = c.background_executor().timer(Duration::from_millis(180));
                    let task = c.spawn_in(w, async move |studio, cx| {
                        timer.await;
                        let _ =
                            studio.update_in(cx, |studio, w, cx| studio.sample_chosen_file(w, cx));
                    });
                    if let Some(form) = studio.open_binding_form() {
                        form.path_browse.range_sample = Some(task);
                    }
                }));
        }
        let sheets = form.workbook_sheets(cx).unwrap_or_default().to_owned();
        let token = Rc::new(());
        let stop = StopSignal::default();
        form.path_browse.observation = Some(Observation {
            token: token.clone(),
            stop: stop.clone(),
            path: path.clone(),
            options: options.clone(),
            sheets,
            sample: None,
        });
        let read = cx.background_spawn(async move { options.read(path, stop) });
        cx.spawn_in(window, async move |studio, cx| {
            let result = read.await;
            let _ = studio.update_in(cx, |studio, _, cx| {
                let observation = studio
                    .open_binding_form()
                    .and_then(|form| form.path_browse.observation.as_mut());
                if let Some(own) = observation.filter(|own| Rc::ptr_eq(&token, &own.token)) {
                    own.sample = result.ok().flatten();
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
