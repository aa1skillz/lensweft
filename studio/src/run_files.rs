//! The files and folders one run would read. A path in the workflow only asks.
//! Run setup takes an explicit choice, including a Read CSV choice made for
//! that step in the open workflow, and issues grants for this run alone.
use super::*;
use crate::studio::dropped_run::{GivenFile, GivenFiles};
use gpui::FutureExt as _;
use lensweft_editor::WorkflowDocument;
use lensweft_runtime::{
    ReadError, RememberedFile, SelectedFile,
    file_grants::FileGrants,
    folder::SelectedFolder,
    runtime_v1::{Access, NeededPath, ReadPlace, RunKey, file_needs},
};
use lensweft_wait::{StopSignal, WaitError};
use std::{collections::HashSet, sync::Arc};

const NOT_CHOSEN: Msg = Msg::Source(
    "Choose this file before running.",
    "Hãy chọn tệp này trước khi chạy.",
);
const FOLDER_NOT_CHOSEN: Msg = Msg::Source(
    "Choose this folder before running.",
    "Hãy chọn thư mục này trước khi chạy.",
);
const DIALOG_FAILED: Msg = Msg::Source(
    "The system dialog could not open. Try again.",
    "Không mở được hộp thoại hệ thống. Hãy thử lại.",
);
const NOT_TEXT: Msg = Msg::Source(
    "That path cannot be used. Choose another one.",
    "Không dùng được đường dẫn đó. Hãy chọn đường dẫn khác.",
);

/// Said beside a file of the shown results that is not surely the same one.
const CHANGED_SINCE: Msg = Msg::Source(
    "This file has changed since the results that are shown.",
    "Tệp này đã thay đổi sau khi có kết quả đang hiện.",
);
const MAYBE_CHANGED: Msg = Msg::Source(
    "This file may have changed since the results that are shown.",
    "Tệp này có thể đã thay đổi sau khi có kết quả đang hiện.",
);
const GONE: Msg = Msg::Source(
    "The results that are shown come from this file, but it is not there any more. Choose a file.",
    "Kết quả đang hiện lấy từ tệp này, nhưng tệp không còn ở đó. Hãy chọn một tệp.",
);
const OUT_OF_REACH: Msg = Msg::Source(
    "The results that are shown come from this file, but it cannot be opened now. Choose a file.",
    "Kết quả đang hiện lấy từ tệp này, nhưng hiện không mở được. Hãy chọn một tệp.",
);

const NOT_CHECKED: Msg = Msg::Source(
    "The results that are shown come from this file, but it could not be checked: the disk does not answer. Choose a file.",
    "Kết quả đang hiện lấy từ tệp này, nhưng không kiểm tra được vì ổ đĩa không trả lời. Hãy chọn một tệp.",
);
/// A drive of the network can keep a single question for minutes, and nothing
/// can take that question back. The row does not wait for it any longer.
const ANSWER: Duration = Duration::from_secs(5);

enum Choice {
    Empty,
    /// The system dialog is open, or the chosen file is being opened, with its
    /// path where that is known.
    Opening(Rc<()>, Option<String>),
    Ready(Box<Selection>),
    /// The file that was used before cannot be used now. No other one takes its
    /// place by itself.
    Lost {
        path: String,
        why: Msg,
    },
    Refused(ReadError),
    Failed(Msg),
}

impl Choice {
    /// The file that this row is about, before the one that the step names.
    fn path(&self) -> Option<&str> {
        match self {
            Self::Ready(chosen) => Some(&chosen.path),
            Self::Lost { path, .. } | Self::Opening(_, Some(path)) => Some(path),
            _ => None,
        }
    }
}

/// What the user's choice has to give to every step of one row.
#[derive(Clone, Copy, Default)]
struct Want {
    /// The file itself, up to the size that every reader takes.
    file: Option<u64>,
    /// An answer to whether the file is there.
    presence: bool,
    /// A folder: its names, or any file inside it.
    folder: bool,
}

impl Want {
    fn add(&mut self, access: Access, computed: bool) {
        match access {
            _ if computed => self.folder = true,
            Access::Names => self.folder = true,
            Access::Presence => self.presence = true,
            Access::Facts => self.file = Some(self.file.unwrap_or(u64::MAX)),
            Access::Content { limit } => {
                self.file = Some(self.file.unwrap_or(u64::MAX).min(limit as u64));
            }
        }
    }

    fn hold(self, path: String) -> Result<Selection, ReadError> {
        let control = StopSignal::default().control();
        let deadline = Deadline::after(Duration::from_secs(2)).expect("valid fixed duration");
        let parent = if self.presence {
            let (folder, name) = SelectedFolder::hold_parent(&path, &control, deadline)?;
            Some((folder, name.to_owned()))
        } else {
            None
        };
        let folder = if self.folder {
            Some(SelectedFolder::hold(path.clone(), &control, deadline)?)
        } else {
            None
        };
        let file = match self.file {
            Some(limit) => Some(SelectedFile::hold_up_to(
                path.clone(),
                limit,
                Arc::new(control),
                deadline,
            )?),
            None => None,
        };
        Ok(Selection {
            path,
            // Recognized while it was just checked.
            known: { file.as_ref() }.and_then(|file| file.share().ok()?.remember()),
            file,
            parent,
            folder,
            news: None,
        })
    }
}

/// What the user chose, held open until the run starts.
struct Selection {
    path: String,
    file: Option<SelectedFile>,
    parent: Option<(SelectedFolder, String)>,
    folder: Option<SelectedFolder>,
    /// To compare the same file once more.
    known: Option<RememberedFile>,
    /// What the user has to know about it before the run.
    news: Option<Msg>,
}

impl Selection {
    /// Give one step exactly what it asks for. `requested` is None for a step
    /// that computes its paths.
    fn grant(
        &self,
        grants: &mut FileGrants,
        place: ReadPlace,
        access: Access,
        requested: Option<String>,
    ) -> Result<(), ReadError> {
        match (access, requested) {
            (_, None) => {
                let folder = self.folder.as_ref().ok_or(ReadError::Denied)?;
                grants.grant_inside(place, folder.share());
            }
            (Access::Names, Some(requested)) => {
                let folder = self.folder.as_ref().ok_or(ReadError::Denied)?;
                grants.grant_listing(place, requested, folder.share());
            }
            (Access::Presence, Some(requested)) => {
                let (folder, name) = self.parent.as_ref().ok_or(ReadError::Denied)?;
                grants.grant_presence(place, requested, folder.share(), name.clone());
            }
            (Access::Content { .. } | Access::Facts, Some(requested)) => {
                let file = self.file.as_ref().ok_or(ReadError::Denied)?;
                grants.grant(place, requested, file.share()?);
            }
        }
        Ok(())
    }
}

/// One step that asks for the path of its row.
struct Reading {
    place: ReadPlace,
    destination: String,
    access: Access,
}

/// One path, with every step that asks for it.
struct Row {
    path: NeededPath,
    want: Want,
    caption: String,
    steps: Vec<Reading>,
    choice: Choice,
    confirm: FocusHandle,
    browse: FocusHandle,
    /// The path has a field of its own, so no other file is chosen here.
    kept: bool,
}

impl Row {
    /// The name of the file that a step names itself, without its folder.
    fn short_name(&self) -> String {
        self.name_at(self.literal())
    }

    fn name_at(&self, path: Option<&str>) -> String {
        let path = path.map(std::path::Path::new);
        let name = path.and_then(|path| path.file_name()?.to_str());
        name.map_or_else(|| self.caption.clone(), run_results::readable)
    }

    fn folder(path: Option<&str>) -> Option<String> {
        let folder = std::path::Path::new(path?).parent()?.to_str()?;
        (!folder.is_empty()).then(|| run_results::readable(folder))
    }

    fn literal(&self) -> Option<&str> {
        match &self.path {
            NeededPath::Literal(path) => Some(path),
            NeededPath::Input(_) | NeededPath::Computed(_) => None,
        }
    }

    /// A check for a file can be allowed while there is no file to choose.
    fn browses(&self) -> bool {
        !self.kept && (self.literal().is_none() || self.want.file.is_some() || self.want.folder)
    }

    fn offers_original(&self) -> bool {
        self.literal().is_some_and(
            |path| !matches!(&self.choice, Choice::Ready(chosen) if chosen.path == path),
        )
    }

    fn first_focus(&self) -> &FocusHandle {
        let lost = matches!(self.choice, Choice::Lost { .. }) && self.browses();
        if self.literal().is_some() && !lost {
            &self.confirm
        } else {
            &self.browse
        }
    }

    fn controls(&self) -> impl Iterator<Item = &FocusHandle> {
        self.offers_original()
            .then_some(&self.confirm)
            .into_iter()
            .chain(self.browses().then_some(&self.browse))
    }
}

/// An Input that gets its value from the user's choice.
pub(in crate::studio) struct ChosenInput {
    pub(in crate::studio) id: Id,
    pub(in crate::studio) name: String,
    pub(in crate::studio) path: String,
    pub(in crate::studio) folder: bool,
}

type Granted = (FileGrants, Vec<ChosenInput>);

/// The files that were chosen before this setup.
#[derive(Clone, Copy)]
pub(super) enum Known<'a> {
    Nothing,
    /// For the paths that the steps had then.
    Chosen(&'a HashMap<Id, RememberedFile>),
    /// Exactly these, also where a step names another path.
    Given(&'a GivenFiles),
}

impl Known<'_> {
    fn file(self, step: &Id, path: &NeededPath) -> Option<GivenFile> {
        match (self, path) {
            (Self::Chosen(files), NeededPath::Literal(path)) => {
                let file = files.get(step).filter(|file| file.scope() == path);
                file.cloned().map(GivenFile::Known)
            }
            (Self::Given(files), NeededPath::Literal(_) | NeededPath::Input(_)) => {
                files.get(step).cloned()
            }
            _ => None,
        }
    }
}

pub(super) struct Restore {
    ticket: Rc<()>,
    file: GivenFile,
    /// It stays the choice when it changed, and is held anew for this.
    stays: Option<Want>,
}

impl GivenFile {
    /// None: nothing is chosen.
    fn open(self, stays: Option<Want>) -> Option<Result<Selection, (String, Msg)>> {
        let path = self.path().to_owned();
        let control = Arc::new(StopSignal::default().control());
        let deadline = Deadline::after(Duration::from_secs(2)).expect("valid fixed duration");
        let presence = stays.is_some_and(|want| want.presence);
        let opened = |known: &RememberedFile| {
            let file = known.reopen(control.clone(), deadline)?;
            // Another step asks whether the same file is there.
            let parent = if presence {
                let (folder, name) = SelectedFolder::hold_parent(&path, &control, deadline)?;
                Some((folder, name.to_owned()))
            } else {
                None
            };
            Ok((file, parent))
        };
        let news = match self {
            Self::Known(known) => match opened(&known) {
                Ok((file, parent)) => {
                    return Some(Ok(Selection {
                        path,
                        known: Some(known),
                        file: Some(file),
                        parent,
                        folder: None,
                        news: None,
                    }));
                }
                Err(ReadError::Wait(_) | ReadError::InUse) => MAYBE_CHANGED,
                Err(_) => CHANGED_SINCE,
            },
            Self::Path(_) => MAYBE_CHANGED,
        };
        Some(match stays?.hold(path.clone()) {
            Ok(chosen) => Ok(Selection {
                news: Some(news),
                ..chosen
            }),
            Err(_)
                if std::path::Path::new(&path)
                    .try_exists()
                    .is_ok_and(|there| !there) =>
            {
                Err((path, GONE))
            }
            Err(_) => Err((path, OUT_OF_REACH)),
        })
    }
}

#[derive(Default)]
pub(in crate::studio) struct Files {
    rows: Vec<Row>,
    validate: bool,
}

impl Files {
    /// What `document` reads: the workflow of `draft`, or the part up to a step.
    pub(in crate::studio) fn of(
        draft: &Draft,
        document: &WorkflowDocument,
        locale: Locale,
        c: &App,
    ) -> Self {
        Self::with_choices(draft, document, locale, c, Known::Nothing).0
    }

    pub(super) fn with_choices(
        draft: &Draft,
        document: &WorkflowDocument,
        locale: Locale,
        c: &App,
        known: Known<'_>,
    ) -> (Self, Vec<Restore>) {
        let names = file_form::name_counts(document.variables());
        let mut rows: Vec<Row> = Vec::new();
        // The file that each row had in the results that are shown.
        let mut before: Vec<Option<GivenFile>> = Vec::new();
        for need in file_needs(document) {
            let title = |node: &Id| {
                draft
                    .node(node)
                    .map(|node| draft.localized_title(node, locale))
            };
            // The step of a form is not in the workflow yet, and that of a
            // subflow has its name only there.
            let own = title(&need.node).filter(|_| need.calls.is_empty());
            let own = own.or_else(|| {
                let entry = |version| crate::catalog::registered_entry(need.action, version);
                let newest = (1..=3).rev().find_map(entry);
                newest.map(|entry| locale.label(entry.title))
            });
            let own = own.unwrap_or(need.action);
            // The user knows the call, not the steps inside.
            let title = match need.calls.first().and_then(title) {
                Some(call) => format!("{call} › {own}"),
                None => own.to_owned(),
            };
            let output_table = draft.node(&need.node).and_then(|node| match node {
                lensweft_editor::Node::Action {
                    action: lensweft_editor::Action::Catalog(action),
                    ..
                } if need.calls.is_empty() => action.bindings().outputs.get("table"),
                _ => None,
            });
            let table = output_table.and_then(|id| {
                document.variables().iter().find(|variable| {
                    variable.id == *id && variable.ty == lensweft_editor::Scalar::DataTable
                })
            });
            let destination = if let Some(table) = table {
                let label = locale.label(Msg::Source("Table:", "Bảng:"));
                format!("{label} {}", run_results::readable(&table.name))
            } else {
                let label = locale.label(Msg::Source("Read by", "Được đọc bởi"));
                format!("{label} {title}")
            };
            let picked = match need.access {
                Access::Content { .. }
                    if matches!(need.action, "csv.read" | "excel.read_file")
                        && need.calls.is_empty() =>
                {
                    known.file(&need.node, &need.path)
                }
                _ => None,
            };
            let computed = matches!(need.path, NeededPath::Computed(_));
            let folder = computed || need.access == Access::Names;
            let reading = Reading {
                place: ReadPlace {
                    calls: need.calls,
                    node: need.node,
                },
                destination,
                access: need.access,
            };
            // What two calls work out has one name, and need not be one folder.
            // An Input has one value in a run, whatever a step had before.
            let one_value = matches!(need.path, NeededPath::Input(_));
            let alike = |(row, before): &(&mut Row, &mut Option<GivenFile>)| {
                // A remembered choice belongs to one step even when two
                // steps ask for the same path.
                (one_value || picked.is_none() && before.is_none())
                    && row.path == need.path
                    && row.want.folder == folder
                    && (!computed || row.steps[0].place.calls == reading.place.calls)
            };
            let mut rows_before = rows.iter_mut().zip(&mut before);
            if let Some((row, before)) = rows_before.find(alike) {
                row.want.add(need.access, computed);
                row.steps.push(reading);
                *before = before.take().or(picked);
                continue;
            }
            let variable = |id: &Id| {
                let own = document.variables().iter().find(|one| &one.id == id);
                let inside = document.subflows().iter();
                let mut inside = inside.flat_map(|one| one.document.variables());
                match (own, inside.find(|one| &one.id == id)) {
                    (Some(own), _) => file_form::variable_label(own, &names),
                    (None, Some(inside)) => inside.name.clone(),
                    (None, None) => id.as_str().to_owned(),
                }
            };
            let caption = match &need.path {
                NeededPath::Literal(path) => run_results::readable(path),
                NeededPath::Input(id) => variable(id),
                NeededPath::Computed(id) => format!(
                    "{} {}",
                    locale.label(Msg::Source(
                        "Folder (with its subfolders) for the paths in",
                        "Thư mục (gồm cả thư mục con) chứa các đường dẫn trong",
                    )),
                    variable(id)
                ),
            };
            let mut want = Want::default();
            want.add(need.access, computed);
            before.push(picked);
            rows.push(Row {
                path: need.path,
                want,
                caption,
                steps: vec![reading],
                choice: Choice::Empty,
                confirm: c.focus_handle().tab_stop(true),
                browse: c.focus_handle().tab_stop(true),
                kept: false,
            });
        }
        let restore = { rows.iter_mut().zip(before) }.filter_map(|(row, file)| {
            let file = file?;
            let ticket = Rc::new(());
            row.choice = Choice::Opening(ticket.clone(), Some(file.path().to_owned()));
            Some(Restore {
                ticket,
                file,
                stays: matches!(known, Known::Given(_)).then_some(row.want),
            })
        });
        let restore = restore.collect();
        (
            Self {
                rows,
                validate: false,
            },
            restore,
        )
    }

    /// The file that each step of the workflow itself is about to read.
    pub(in crate::studio) fn used(&self) -> GivenFiles {
        let files = self.rows.iter().filter_map(|row| match &row.choice {
            Choice::Ready(chosen) => Some((row, chosen)),
            _ => None,
        });
        let files = files.map(|(row, chosen)| {
            let known = chosen.known.clone().map(GivenFile::Known);
            let file = known.unwrap_or_else(|| GivenFile::Path(chosen.path.clone()));
            (row, file)
        });
        let steps = files.flat_map(|(row, file)| {
            let steps = row.steps.iter().map(|step| &step.place);
            let own = steps.filter(|place| place.calls.is_empty());
            let own = own.map(|place| (place.node.clone(), file.clone()));
            own.collect::<Vec<_>>()
        });
        steps.collect()
    }

    pub(in crate::studio) fn all_chosen(&self) -> bool {
        let mut rows = self.rows.iter();
        rows.all(|row| matches!(row.choice, Choice::Ready(_)))
    }

    /// One of them is perhaps not what the user thinks it is.
    pub(in crate::studio) fn has_news(&self) -> bool {
        self.rows
            .iter()
            .any(|row| matches!(&row.choice, Choice::Ready(chosen) if chosen.news.is_some()))
    }

    /// Whether another choice was made for the same paths.
    pub(in crate::studio) fn asks_like(&self, other: &Self) -> bool {
        let paths = |files: &Self| -> Vec<_> {
            let rows = files.rows.iter();
            rows.map(|row| (row.path.clone(), row.want.folder))
                .collect()
        };
        paths(self) == paths(other)
    }

    /// The rows whose file the user has chosen before in this session.
    pub(in crate::studio) fn known<'a>(
        &'a self,
        known: &'a HashSet<String>,
    ) -> impl Iterator<Item = FocusHandle> + 'a {
        let rows = self.rows.iter();
        rows.filter(|row| !row.want.folder && row.literal().is_some_and(|p| known.contains(p)))
            .map(|row| row.confirm.clone())
    }

    /// Every path is in a field beside these rows, and is changed only there.
    pub(in crate::studio) fn keep_paths(&mut self) {
        self.rows.iter_mut().for_each(|row| row.kept = true);
    }

    /// Whether the user has allowed exactly this file, to read what is in it.
    pub(in crate::studio) fn allows(&self, path: &str) -> bool {
        self.rows.iter().any(|row| {
            let ready = matches!(&row.choice, Choice::Ready(chosen) if chosen.path == path);
            ready && row.want.file.is_some() && row.literal().is_some_and(|own| own == path)
        })
    }

    /// Whether the file that the user has just allowed is still on its way.
    pub(in crate::studio) fn opens(&self, path: &str) -> bool {
        self.rows.iter().any(|row| {
            matches!(row.choice, Choice::Opening(..))
                && row.literal().is_some_and(|own| own == path)
        })
    }

    /// Every path that is asked for, as the user reads it.
    pub(in crate::studio) fn asked(&self) -> Vec<String> {
        self.rows.iter().map(Row::short_name).collect()
    }

    pub(in crate::studio) fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Whether choosing a file here also gives this Input its value.
    pub(in crate::studio) fn covers(&self, input: &Id) -> bool {
        self.rows
            .iter()
            .any(|row| matches!(&row.path, NeededPath::Input(id) if id == input))
    }

    pub(in crate::studio) fn first_focus(&self) -> Option<FocusHandle> {
        Some(self.rows.first()?.first_focus().clone())
    }

    /// Every control with the index of its row.
    pub(in crate::studio) fn controls(&self) -> impl Iterator<Item = (usize, FocusHandle)> {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(index, row)| row.controls().map(move |focus| (index, focus.clone())))
    }

    /// What one yes to the rows opens: every file that the workflow names, and
    /// the question for the only one that it does not.
    pub(in crate::studio) fn to_open(&self) -> impl Iterator<Item = FocusHandle> {
        let one = self.rows.len() == 1;
        let rows = self
            .rows
            .iter()
            .filter(|row| matches!(row.choice, Choice::Empty));
        rows.filter(move |row| row.literal().is_some() || one)
            .map(|row| row.first_focus().clone())
    }

    /// The buttons for another file, where every row has one.
    pub(in crate::studio) fn others(&self) -> impl Iterator<Item = FocusHandle> {
        let rows = self.rows.iter().filter(|row| row.browses());
        rows.map(|row| row.browse.clone())
    }

    /// Every file is there or on its way: nothing is left to choose.
    pub(in crate::studio) fn only_opens(&self) -> bool {
        let there =
            |row: &Row| matches!(row.choice, Choice::Ready(_) | Choice::Opening(_, Some(_)));
        !self.all_chosen() && self.rows.iter().all(there)
    }

    /// The first row without a file, marked for the user.
    pub(in crate::studio) fn missing(&mut self) -> Option<(usize, FocusHandle)> {
        let index = self
            .rows
            .iter()
            .position(|row| !matches!(row.choice, Choice::Ready(_)))?;
        self.validate = true;
        Some((index, self.rows[index].first_focus().clone()))
    }

    /// The chosen files, without the folders.
    pub(in crate::studio) fn names(&self) -> Vec<String> {
        let files = self.rows.iter().filter(|row| row.want.file.is_some());
        let chosen = files.filter_map(|row| match &row.choice {
            Choice::Ready(chosen) => Some(chosen.path.clone()),
            _ => None,
        });
        chosen.collect()
    }

    /// Basenames for direct readers of a chosen file in this run.
    pub(in crate::studio) fn export_names(&self) -> HashMap<Id, String> {
        let mut names = HashMap::new();
        for row in &self.rows {
            let Choice::Ready(chosen) = &row.choice else {
                continue;
            };
            let Some(name) = chosen
                .path
                .rsplit(['/', '\\'])
                .next()
                .filter(|name| !name.is_empty())
            else {
                continue;
            };
            for step in &row.steps {
                if step.place.calls.is_empty()
                    && matches!(step.access, Access::Content { .. })
                    && !row.want.folder
                {
                    names.insert(step.place.node.clone(), name.to_owned());
                }
            }
        }
        names
    }

    pub(in crate::studio) fn any_folder(&self) -> bool {
        self.rows.iter().any(|row| row.want.folder)
    }

    /// Turn the choices into the grants of this very run and the values of the
    /// Inputs they stand for. The choices are used up, or none of them is.
    pub(in crate::studio) fn grant(&mut self, run: RunKey) -> Result<Granted, FocusHandle> {
        let granted = self.lend(run)?;
        self.rows.clear();
        Ok(granted)
    }

    /// The files that are being opened now.
    pub(in crate::studio) fn opening(&self) -> impl Iterator<Item = Rc<()>> {
        self.rows.iter().filter_map(|row| match &row.choice {
            Choice::Opening(ticket, _) => Some(ticket.clone()),
            _ => None,
        })
    }

    /// Like `grant`, and the choices stay for the next time.
    pub(in crate::studio) fn lend(&mut self, run: RunKey) -> Result<Granted, FocusHandle> {
        let mut grants = FileGrants::for_run(run);
        let mut inputs = Vec::new();
        for row in &mut self.rows {
            let Choice::Ready(chosen) = &row.choice else {
                return Err(row.first_focus().clone());
            };
            let requested = match &row.path {
                NeededPath::Literal(path) => Some(path.clone()),
                NeededPath::Input(id) => {
                    inputs.push(ChosenInput {
                        id: id.clone(),
                        name: row.caption.clone(),
                        path: chosen.path.clone(),
                        folder: row.want.folder,
                    });
                    Some(chosen.path.clone())
                }
                NeededPath::Computed(_) => None,
            };
            let granted = row.steps.iter().try_for_each(|step| {
                chosen.grant(
                    &mut grants,
                    step.place.clone(),
                    step.access,
                    requested.clone(),
                )
            });
            if let Err(error) = granted {
                row.choice = Choice::Refused(error);
                return Err(row.first_focus().clone());
            }
        }
        Ok((grants, inputs))
    }

    /// The row a painted control belongs to, and whether it confirms.
    fn target(&self, painted: &FocusHandle) -> Option<(usize, bool)> {
        self.rows.iter().enumerate().find_map(|(index, row)| {
            row.controls()
                .any(|focus| focus == painted)
                .then_some((index, painted == &row.confirm))
        })
    }
}

impl Studio {
    pub(super) fn restore_run_files(
        &mut self,
        choices: Vec<Restore>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        for Restore {
            ticket,
            file,
            stays,
        } in choices
        {
            let unchecked = stays.map(|_| Err((file.path().to_owned(), NOT_CHECKED)));
            let check = self.ask_disk(c, move || file.open(stays));
            c.spawn_in(w, async move |this, cx| {
                let choice = match check.await.unwrap_or(unchecked) {
                    None => Choice::Empty,
                    Some(Ok(chosen)) => Choice::Ready(Box::new(chosen)),
                    Some(Err((path, why))) => Choice::Lost { path, why },
                };
                let _ = this.update_in(cx, |s, w, c| {
                    s.settle_run_file(&ticket, choice, false, w, c)
                });
            })
            .detach();
        }
    }

    /// Asks it in the background. None: there was no answer in time.
    fn ask_disk<T: Send + 'static>(
        &self,
        c: &App,
        ask: impl FnOnce() -> T + Send + 'static,
    ) -> gpui::Task<Option<T>> {
        let executor = c.background_executor();
        #[cfg(test)]
        let slow = executor.timer(self.fake_slow_disk);
        let answer = executor.spawn(async move {
            #[cfg(test)]
            slow.await;
            ask()
        });
        let answer = answer.with_timeout(ANSWER, executor);
        executor.spawn(async move { answer.await.ok() })
    }

    fn choosable_files(&mut self) -> Option<&mut Files> {
        let Some(panel) = self.in_memory.as_ref() else {
            // The rows beside an open form come from the same files.
            return self.preview_files();
        };
        if panel.active.is_some() || !panel.current(self) {
            return None;
        }
        Some(&mut self.in_memory.as_mut()?.files)
    }

    fn choose_run_file(&mut self, painted: &FocusHandle, w: &mut Window, c: &mut Context<Self>) {
        let panel = self.in_memory.as_ref();
        let early = panel.is_some_and(|panel| panel.just_opened(c));
        if w.is_window_active() && painted.is_rendered(w) && !early {
            self.open_run_file(painted, w, c);
        }
    }

    pub(in crate::studio) fn open_run_file(
        &mut self,
        painted: &FocusHandle,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let locale = self.locale;
        self.unasked = None;
        let Some(files) = self.choosable_files() else {
            return;
        };
        let Some((index, confirms)) = files.target(painted) else {
            return;
        };
        let row = &mut files.rows[index];
        if matches!(row.choice, Choice::Opening(..)) {
            return;
        }
        let ticket = Rc::new(());
        let want = row.want;
        let path = row.literal().filter(|_| confirms).map(str::to_owned);
        let opening = Choice::Opening(ticket.clone(), path.clone());
        let before = std::mem::replace(&mut row.choice, opening);
        // Another choice, so another press on Run.
        if let Some(panel) = &mut self.in_memory {
            panel.starts = false;
        }
        let prompt = path.is_none().then(|| {
            c.stop_active_drag(w);
            c.prompt_for_paths(PathPromptOptions {
                files: !want.folder,
                directories: want.folder,
                multiple: false,
                prompt: Some(
                    locale
                        .label(if want.folder {
                            Msg::Source("Choose the folder to read", "Chọn thư mục cần đọc")
                        } else {
                            Msg::Source("Choose the file to read", "Chọn tệp cần đọc")
                        })
                        .into(),
                ),
            })
        });
        c.notify();
        c.spawn_in(w, async move |this, cx| {
            let picked = match (path, prompt) {
                (Some(path), _) => Ok(path),
                (None, Some(prompt)) => match prompt.await {
                    // Cancelling the dialog keeps whatever was chosen before.
                    Ok(Ok(None)) => Err((before, true)),
                    Ok(Ok(Some(paths))) => match paths.first() {
                        Some(path) => path
                            .to_str()
                            .map(str::to_owned)
                            .ok_or((Choice::Failed(NOT_TEXT), false)),
                        None => Err((before, true)),
                    },
                    _ => Err((Choice::Failed(DIALOG_FAILED), false)),
                },
                (None, None) => return,
            };
            let (choice, kept) = match picked {
                Err(choice) => choice,
                Ok(path) => {
                    let named = path.clone();
                    let held = this.update(cx, |s, c| {
                        s.name_run_file(&ticket, named, c);
                        s.ask_disk(c, move || want.hold(path))
                    });
                    let Ok(held) = held else {
                        return;
                    };
                    let no_answer = Err(ReadError::Wait(WaitError::TimedOut));
                    match held.await.unwrap_or(no_answer) {
                        Ok(chosen) => (Choice::Ready(Box::new(chosen)), false),
                        Err(error) => (Choice::Refused(error), false),
                    }
                }
            };
            let _ = this.update_in(cx, |s, w, c| s.settle_run_file(&ticket, choice, kept, w, c));
        })
        .detach();
    }

    /// It is chosen, and it takes a slow disk a while to open it.
    fn name_run_file(&mut self, ticket: &Rc<()>, path: String, c: &mut Context<Self>) {
        let rows = self.choosable_files().map(|files| files.rows.iter_mut());
        for row in rows.into_iter().flatten() {
            if let Choice::Opening(open, named) = &mut row.choice
                && Rc::ptr_eq(open, ticket)
            {
                *named = Some(path);
                c.notify();
                return;
            }
        }
    }

    /// Only the setup that asked can take the answer.
    /// `kept`: the user left the dialog, and the choice is the one before it.
    fn settle_run_file(
        &mut self,
        ticket: &Rc<()>,
        choice: Choice,
        kept: bool,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        let Some(files) = self.choosable_files() else {
            return;
        };
        let Some(index) = files.rows.iter().position(
            |row| matches!(&row.choice, Choice::Opening(open, _) if Rc::ptr_eq(open, ticket)),
        ) else {
            return;
        };
        // Carry the keyboard on: the next file to choose, then Run.
        let held = files.rows[index]
            .controls()
            .any(|focus| focus.is_focused(w));
        let ready = matches!(choice, Choice::Ready(_));
        files.rows[index].choice = choice;
        let next = files
            .rows
            .iter()
            .enumerate()
            .find(|(_, row)| !matches!(row.choice, Choice::Ready(_)))
            .map(|(index, row)| (index, row.first_focus().clone()));
        let Some(panel) = self.in_memory.as_ref() else {
            if held && let Some((_, focus)) = next {
                w.focus(&focus, c);
            }
            self.preview_file_settled(ticket, kept, c);
            return;
        };
        if ready && held {
            if let Some((row, focus)) = next {
                // In a short window the next row can be below the fold.
                panel.setup_scroll.scroll_to_item(panel.inputs.len() + row);
                w.focus(&focus, c);
            } else {
                // An Input field that comes first may still need its value.
                w.focus(&panel.launch.clone(), c);
            }
        }
        self.settle_one_run(w, c);
        c.notify();
    }

    pub(in crate::studio) fn run_file_heading(
        &self,
        files: &Files,
        waits: bool,
        theme: Theme,
    ) -> Stateful<Div> {
        let (title, note) = if files.rows.iter().any(|row| row.want.folder) {
            (
                Msg::Source(
                    "Files and folders this run will read",
                    "Các tệp và thư mục lượt chạy này sẽ đọc",
                ),
                Msg::Source(
                    "The workflow only asks. Nothing is read until you choose and press Run. A path outside the chosen folder is refused.",
                    "Quy trình chỉ yêu cầu. Chưa đọc gì cho tới khi bạn chọn và nhấn Chạy. Đường dẫn nằm ngoài thư mục đã chọn sẽ bị từ chối.",
                ),
            )
        } else {
            (
                Msg::Source("Files this run will read", "Các tệp lượt chạy này sẽ đọc"),
                Msg::Source(
                    "Check the files, then press Run.",
                    "Kiểm tra các tệp rồi nhấn Chạy.",
                ),
            )
        };
        let note = match waits {
            true => Msg::Source(
                "The run starts when the files are open.",
                "Lượt chạy bắt đầu ngay khi các tệp mở xong.",
            ),
            false => note,
        };
        let (title, note) = (self.locale.label(title), self.locale.label(note));
        div()
            .id("run-files-heading")
            .debug_selector(|| "run-files-heading".into())
            .role(Role::Group)
            .aria_label(title)
            .aria_description(note)
            .flex_none()
            .child(run_rows::note(theme, note))
    }

    pub(in crate::studio) fn run_file_rows(
        &self,
        files: &Files,
        theme: Theme,
        c: &Context<Self>,
    ) -> Vec<AnyElement> {
        files
            .rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                self.run_file_row(index, row, files.validate, theme, c)
                    .into_any_element()
            })
            .collect()
    }

    /// One quiet line for each file that is read, with a way to change it.
    pub(in crate::studio) fn other_file_rows(
        &self,
        files: &Files,
        theme: Theme,
        c: &Context<Self>,
    ) -> Vec<AnyElement> {
        let l = self.locale;
        let rows = files.rows.iter().enumerate().filter(|(_, r)| r.browses());
        let rows = rows.map(|(index, row)| {
            let file = |path: &str| {
                let name = std::path::Path::new(path).file_name();
                run_results::readable(name.and_then(|name| name.to_str()).unwrap_or(path))
            };
            let own = row.literal().map(file);
            let chosen = match &row.choice {
                Choice::Ready(chosen) => Some(file(&chosen.path)),
                _ => None,
            };
            let own = own.unwrap_or_else(|| row.caption.clone());
            let words = match chosen {
                Some(chosen) if chosen != own => format!("{own}: {chosen}"),
                _ => own,
            };
            let other = l.label(if row.want.folder {
                Msg::Source("Choose another folder…", "Chọn thư mục khác…")
            } else {
                Msg::Source("Choose another file…", "Chọn tệp khác…")
            });
            let (click, key) = (row.browse.clone(), row.browse.clone());
            let another = button_base(theme, (ElementId::from(&row.browse), "run-file-other"))
                .debug_selector(move || format!("run-file-other-{index}"))
                .track_focus(&row.browse)
                .key_context("ActivateChoice")
                .aria_label(format!("{other} · {words}"))
                .flex_none()
                .px_2()
                .border_color(gpui::transparent_black())
                .hover(move |button| button.bg(rgb(theme.hover)))
                .child(other)
                .on_action(
                    c.listener(move |s, _: &ActivateChoice, w, c| s.choose_run_file(&key, w, c)),
                )
                .on_click(c.listener(move |s, _, w, c| s.choose_run_file(&click, w, c)));
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(Icon::File.glyph(theme.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(theme.muted))
                        .child(words),
                )
                .child(another)
                .into_any_element()
        });
        rows.collect()
    }

    fn run_file_row(
        &self,
        index: usize,
        row: &Row,
        validate: bool,
        theme: Theme,
        c: &Context<Self>,
    ) -> Stateful<Div> {
        let l = self.locale;
        let readers = row
            .steps
            .iter()
            .map(|step| step.destination.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let chosen = match &row.choice {
            Choice::Ready(chosen) => Some(chosen.path.as_str()),
            _ => None,
        };
        let path = row.choice.path().or_else(|| row.literal());
        let name = row.name_at(path);
        let ready = chosen.is_some();
        let own = row.literal();
        let lost = matches!(&row.choice, Choice::Lost { path, .. } if Some(&**path) != own);
        let (state, tone, role) = match &row.choice {
            Choice::Ready(chosen) if let Some(news) = chosen.news => {
                (l.label(news).to_owned(), theme.warning, Role::Status)
            }
            Choice::Lost { why, .. } => (l.label(*why).to_owned(), theme.danger, Role::Alert),
            Choice::Ready(_) => (
                l.label(Msg::Source("Ready", "Sẵn sàng")).to_owned(),
                theme.success,
                Role::Status,
            ),
            Choice::Opening(..) => (
                l.label(Msg::Source("Opening…", "Đang mở…")).to_owned(),
                theme.muted,
                Role::Status,
            ),
            Choice::Refused(error) => (
                run_results::file_message(*error, l),
                theme.danger,
                Role::Alert,
            ),
            Choice::Failed(reason) => (l.label(*reason).to_owned(), theme.danger, Role::Alert),
            Choice::Empty if validate => (
                l.label(if row.want.folder {
                    FOLDER_NOT_CHOSEN
                } else {
                    NOT_CHOSEN
                })
                .to_owned(),
                theme.danger,
                Role::Alert,
            ),
            Choice::Empty => (
                l.label(Msg::Source("Not chosen yet", "Chưa chọn"))
                    .to_owned(),
                theme.muted,
                Role::Status,
            ),
        };
        let status = chosen.map_or_else(
            || state.clone(),
            |path| format!("{state}: {}", run_results::readable(path)),
        );
        let control = |focus: &FocusHandle, selector: &'static str, text: &'static str| {
            let painted = focus.clone();
            let target = if focus == &row.confirm {
                &row.caption
            } else {
                &name
            };
            let button = button(theme, (ElementId::from(focus), selector))
                .debug_selector(move || format!("{selector}-{index}"))
                .track_focus(focus)
                .aria_label(format!("{text} · {target} · {readers}"))
                .px_2()
                .border_color(rgb(theme.button_edge))
                .child(text);
            pressed(button, c, move |s, w, c| s.choose_run_file(&painted, w, c))
        };
        div()
            .id(("run-file", index))
            .debug_selector(move || format!("run-file-{index}"))
            .role(Role::Group)
            .aria_label(format!("{name} · {readers}"))
            .flex()
            .flex_wrap()
            .flex_none()
            .items_center()
            .gap_2()
            .min_w_0()
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.clone()),
                    )
                    .children(Row::folder(path).map(|folder| {
                        // All of it, because it is what the user agrees to.
                        div()
                            .whitespace_normal()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(folder)
                    }))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(theme.muted))
                            .child(readers.clone()),
                    )
                    .child(
                        div()
                            .id("run-file-state")
                            .debug_selector(move || format!("run-file-state-{index}"))
                            .role(role)
                            .aria_label(status)
                            .whitespace_normal()
                            .text_size(px(metrics::CAPTION))
                            .text_color(rgb(tone))
                            .child(state),
                    ),
            )
            .when(row.offers_original(), |line| {
                line.child(control(
                    &row.confirm,
                    "run-file-confirm",
                    l.label(if ready && row.want.folder {
                        Msg::Source("Use workflow folder", "Dùng thư mục của quy trình")
                    } else if (ready || lost) && row.want.file.is_some() {
                        Msg::Source("Use workflow file", "Dùng tệp của quy trình")
                    } else if row.want.folder {
                        Msg::Source("Use this folder", "Dùng thư mục này")
                    } else if row.want.file.is_some() {
                        Msg::Source("Use this file", "Dùng tệp này")
                    } else {
                        Msg::Source("Allow this check", "Cho phép kiểm tra")
                    }),
                ))
            })
            .when(row.browses(), |line| {
                line.child(control(
                    &row.browse,
                    "run-file-browse",
                    l.label(if row.want.folder {
                        if ready {
                            Msg::Source("Choose another folder…", "Chọn thư mục khác…")
                        } else {
                            Msg::Source("Choose folder…", "Chọn thư mục…")
                        }
                    } else if ready {
                        Msg::Source("Choose another file…", "Chọn tệp khác…")
                    } else {
                        Msg::Source("Choose file…", "Chọn tệp…")
                    }),
                ))
            })
    }
}
