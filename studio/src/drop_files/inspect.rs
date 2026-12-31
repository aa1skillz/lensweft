use super::*;
use lensweft_editor::workflow::column_identity::authoring_provider::MAX_SESSION_SCHEMA_COLUMNS;
use lensweft_runtime::{
    ReadError, RememberedFile, SelectedFile,
    csv::Delimiter,
    limits::MAX_TABLE_FILE_BYTES,
    runtime_v1::suggest::ColumnMatches,
    table_intake::{self, Format, Preview},
};
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use table_form::matching::{Advice, Choice};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Csv,
    Excel,
}

#[derive(Clone)]
pub(super) struct Source {
    pub path: String,
    pub name: String,
    pub kind: Kind,
    pub file: Option<RememberedFile>,
    pub separator: Option<Delimiter>,
    pub sheet: Option<String>,
}

impl Source {
    pub(super) fn new(path: PathBuf, kind: Kind) -> Result<Self, Msg> {
        let Some(path) = path.to_str() else {
            return Err(UNREADABLE);
        };
        if !Path::new(path).is_absolute() {
            return Err(UNREADABLE);
        }
        Ok(Self {
            path: path.to_owned(),
            name: file_name(path),
            kind,
            file: None,
            separator: None,
            sheet: None,
        })
    }
}

pub(super) fn file_name(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let name = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let safe = run_results::readable(name.trim());
    safe[..safe.floor_char_boundary(80)].trim().to_owned()
}

pub(super) fn kinds(paths: &[PathBuf], pair: bool) -> Result<Vec<Kind>, Msg> {
    if !(1..=2).contains(&paths.len()) || (pair && paths.len() != 2) {
        return Err(COUNT);
    }
    paths
        .iter()
        .map(|p| {
            let ext = p.extension().and_then(|ext| ext.to_str());
            match ext {
                Some(ext) if ext.eq_ignore_ascii_case("csv") => Ok(Kind::Csv),
                Some(ext) if ext.eq_ignore_ascii_case("xlsx") => Ok(Kind::Excel),
                _ => Err(TYPE),
            }
        })
        .collect()
}

pub(super) struct Cancel {
    stop: StopSignal,
    flag: AtomicBool,
}

impl Default for Cancel {
    fn default() -> Self {
        Self {
            stop: StopSignal::default(),
            flag: AtomicBool::new(false),
        }
    }
}

impl Cancel {
    pub fn flag(&self) -> &AtomicBool {
        &self.flag
    }

    pub fn stop(&self) {
        self.flag.store(true, Ordering::Relaxed);
        self.stop.stop();
    }

    fn budget(&self) -> (Arc<WaitControl>, Deadline) {
        (
            Arc::new(self.stop.control()),
            Deadline::after(Duration::from_secs(20)).unwrap(),
        )
    }
}

#[derive(Clone)]
pub(super) struct Table {
    pub format: Format,
    pub columns: Vec<String>,
}

impl Table {
    pub(super) fn above_schema_limit(&self) -> bool {
        self.columns.len() > MAX_SESSION_SCHEMA_COLUMNS
    }
}

#[derive(Clone)]
pub(super) enum Question {
    Separator(usize),
    Sheet(usize, Vec<String>),
}

pub(super) enum Outcome {
    Ask(Question),
    Ready(Box<Ready>),
}

pub(super) struct Ready {
    pub tables: Vec<Table>,
    pub advice: Option<Advice>,
    pub data: Vec<DataTable>,
    /// What the suggested key finds, and with its rule.
    pub cloths: [Option<Cloth>; 2],
}

pub(super) fn inspect(
    sources: &mut [Source],
    locale: Locale,
    cancel: &Cancel,
    first: impl FnOnce(&str),
) -> Result<Outcome, Msg> {
    let (control, deadline) = cancel.budget();
    let mut selected = Vec::with_capacity(sources.len());
    for source in &mut *sources {
        control.check().map_err(|_| CANCELLED)?;
        let held = if let Some(file) = &source.file {
            file.reopen(control.clone(), deadline)
                .map_err(|_| CHANGED)?
        } else {
            let held = SelectedFile::hold_up_to(
                source.path.clone(),
                MAX_TABLE_FILE_BYTES as u64,
                control.clone(),
                deadline,
            )
            .map_err(read_error)?;
            source.file = Some(
                held.share()
                    .map_err(read_error)?
                    .remember()
                    .ok_or(CHANGED)?,
            );
            held
        };
        selected.push(held);
    }
    let read = |at: usize, control: &WaitControl| {
        let (source, file) = (&sources[at], &selected[at]);
        match source.kind {
            Kind::Csv => table_intake::csv(file, source.separator, control, deadline),
            Kind::Excel => table_intake::excel(file, source.sheet.as_deref(), control, deadline),
        }
        .map_err(read_error)
    };
    let previews = if sources.len() == 2 {
        let pair = cancel.stop.control();
        Vec::from(read_pair(&pair, read)?)
    } else {
        (0..sources.len())
            .map(|at| read(at, &control))
            .collect::<Result<Vec<_>, _>>()?
    };
    let mut tables = Vec::with_capacity(sources.len());
    let mut data = Vec::with_capacity(sources.len());
    for (at, preview) in previews.into_iter().enumerate() {
        match preview {
            Preview::ChooseSeparator => return Ok(Outcome::Ask(Question::Separator(at))),
            Preview::ChooseSheet(sheets) => return Ok(Outcome::Ask(Question::Sheet(at, sheets))),
            Preview::Ready(format, table) => {
                let columns = table
                    .columns()
                    .map(|column| column.name.to_owned())
                    .collect();
                tables.push(Table { format, columns });
                data.push(table);
            }
        }
    }
    let advice = match data.as_slice() {
        [left, right] if !tables.iter().any(Table::above_schema_limit) => {
            table_form::matching::suggest([left, right], locale, &cancel.flag, |line| {
                if verify_with(sources, control.clone(), deadline).is_ok() {
                    first(line);
                }
            })
        }
        _ => None,
    };
    let cloths = match (data.as_slice(), &advice) {
        ([left, right], Some(advice)) => {
            let rule = advice.rule.as_ref().map(|(_, keys)| keys.as_slice());
            [Some(advice.keys.as_slice()), rule].map(|keys| {
                let keys = keys.filter(|keys| !keys.is_empty())?;
                matching::cloth([left, right], keys, &cancel.flag)
            })
        }
        _ => [None, None],
    };
    verify_with(sources, control, deadline)?;
    Ok(Outcome::Ready(Box::new(Ready {
        tables,
        advice,
        data,
        cloths,
    })))
}

pub(super) fn read_pair<T: Send>(
    control: &WaitControl,
    read: impl Fn(usize, &WaitControl) -> Result<T, Msg> + Sync,
) -> Result<[T; 2], Msg> {
    let error = Mutex::new(None);
    let read = |at| {
        read(at, control).inspect_err(|&words| {
            if words != CANCELLED {
                error.lock().unwrap().get_or_insert(words);
                control.cancel();
            }
        })
    };
    let (left, right) = std::thread::scope(|scope| {
        match std::thread::Builder::new().spawn_scoped(scope, || read(0)) {
            Ok(left) => {
                let right = read(1);
                (left.join().unwrap_or(Err(UNREADABLE)), right)
            }
            Err(_) => match read(0) {
                Ok(left) => (Ok(left), read(1)),
                Err(words) => (Err(words), Err(CANCELLED)),
            },
        }
    });
    if let Some(words) = error.into_inner().unwrap() {
        return Err(words);
    }
    Ok([left?, right?])
}

pub(super) fn verify(sources: &[Source], cancel: &Cancel) -> Result<(), Msg> {
    let (control, deadline) = cancel.budget();
    verify_with(sources, control, deadline)
}

fn verify_with(
    sources: &[Source],
    control: Arc<WaitControl>,
    deadline: Deadline,
) -> Result<(), Msg> {
    for source in sources {
        control.check().map_err(|_| CANCELLED)?;
        source
            .file
            .as_ref()
            .ok_or(CHANGED)?
            .reopen(control.clone(), deadline)
            .map_err(|_| CHANGED)?;
    }
    Ok(())
}

pub(super) const EXACT: JoinCompare = JoinCompare::Text {
    ignore_case: false,
    ignore_spaces: false,
    normalize_nfc: false,
    ignore_leading_zeros: false,
};

pub(super) fn guess(tables: [&Table; 2]) -> Option<Choice> {
    let columns = tables.map(|table| table.columns.iter().map(String::as_str).collect::<Vec<_>>());
    let names = ColumnMatches::new(columns.each_ref().map(Vec::as_slice));
    let [l, r] = names.named_pairs().next()?;
    Some((
        [tables[0].columns[l].clone(), tables[1].columns[r].clone()],
        EXACT,
    ))
}

fn read_error(error: ReadError) -> Msg {
    match error {
        ReadError::Changed | ReadError::UnverifiedPath | ReadError::InUse => CHANGED,
        ReadError::Wait(
            lensweft_wait::WaitError::Stopped | lensweft_wait::WaitError::Cancelled,
        ) => CANCELLED,
        _ => UNREADABLE,
    }
}
