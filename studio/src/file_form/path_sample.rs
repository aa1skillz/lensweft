//! Read-only evidence for the exact file returned by Browse.
use super::*;
use lensweft_runtime::{
    ReadError, SelectedFile,
    csv::DataTable,
    file_encoding::FileEncoding,
    limits::{MAX_TABLE_FILE_BYTES, MAX_TEXT_FILE_BYTES},
    table_intake::{self, Format, Preview},
};
use lensweft_wait::{Deadline, StopSignal};
use std::{sync::Arc, time::Duration};

pub(in crate::studio::file_form) enum Sample {
    Exists,
    Text { lines: usize, first: Vec<String> },
    Sheet { name: String, table: DataTable },
}

#[derive(Clone, Eq, PartialEq)]
enum Options {
    Exists,
    Text(FileEncoding),
    Sheet(Option<String>),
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
                if range.selected().is_some()
                    || input("range").is_some_and(|s| !s.trim().is_empty())
                {
                    return None;
                }
                let sheet = input("sheet")?.trim();
                Some(Self::Sheet((!sheet.is_empty()).then(|| sheet.to_owned())))
            }
            _ => None,
        }
    }

    fn read(&self, path: String, stop: StopSignal) -> Result<Option<Sample>, ReadError> {
        let limit = match self {
            Self::Exists => u64::MAX,
            Self::Text(_) => MAX_TEXT_FILE_BYTES as u64,
            Self::Sheet(_) => MAX_TABLE_FILE_BYTES as u64,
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
            Self::Sheet(chosen) => {
                match table_intake::excel(&file, chosen.as_deref(), &control, deadline)? {
                    Preview::Ready(Format::Excel { sheet }, table) => {
                        Some(Sample::Sheet { name: sheet, table })
                    }
                    _ => None,
                }
            }
        };
        Ok(result)
    }
}

pub(super) struct Observation {
    token: Rc<()>,
    stop: StopSignal,
    options: Options,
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
}

impl Studio {
    pub(super) fn sample_chosen_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.open_binding_form() else {
            return;
        };
        let Some(path) = form.path_browse.chosen_file(&form.rows, cx) else {
            return;
        };
        let Some(options) = Options::from_form(form, cx) else {
            return;
        };
        let token = Rc::new(());
        let stop = StopSignal::default();
        form.path_browse.observation = Some(Observation {
            token: token.clone(),
            stop: stop.clone(),
            options: options.clone(),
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
