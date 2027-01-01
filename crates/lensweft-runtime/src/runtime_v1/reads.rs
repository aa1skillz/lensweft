//! Steps that read a file. A path in a workflow is a request, never
//! permission: every read goes through the host, which must have granted this
//! step for this very run before the first step starts.
use super::{table, Budget, Failure, Value};
use crate::{
    check_budget,
    csv::{self, Delimiter},
    file_encoding::{DecodeInput, FileEncoding},
    limits::{MAX_TABLE_FILE_BYTES, MAX_TEXT_FILE_BYTES},
    workbook::{self, Area, SheetName},
    ReadError, SelectedFile,
};
use lensweft_editor::{
    list_text::{MAX_LIST_TEXT_BYTES, MAX_LIST_TEXT_PARTS},
    Action, Id, Input, Node, Scalar, Scope, Variable, WorkflowDocument,
};
use lensweft_wait::{Deadline, WaitControl};
use std::{
    collections::HashMap,
    path::MAIN_SEPARATOR,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

/// The exact run a grant belongs to. A grant never carries over to another.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunKey {
    pub workflow_id: Id,
    pub revision: u64,
    pub revision_hash: [u8; 32],
    pub generation: u64,
}

/// Where a read step takes its path from.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NeededPath {
    /// Written in the step.
    Literal(String),
    /// The value of this workflow Input.
    Input(Id),
    /// Text or FilePath that an earlier step or loop puts in this variable.
    /// Only a folder can be granted for it, and the path must stay inside.
    Computed(Id),
}

/// What a step wants from its path, and no more than that.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Access {
    /// The content of one file of at most this many bytes.
    Content { limit: usize },
    /// Name, size and time of one file. Never its content.
    Facts,
    /// Whether a file has this name.
    Presence,
    /// The names of the files in one folder.
    Names,
}

/// Which read a grant is for. A step of a subflow reads once for each call, and
/// each call can name another file.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct ReadPlace {
    /// The calls around the step, from the outside.
    pub calls: Vec<Id>,
    pub node: Id,
}

impl From<Id> for ReadPlace {
    fn from(node: Id) -> Self {
        Self {
            calls: Vec::new(),
            node,
        }
    }
}

/// One file or folder that a workflow would read, for the host to show and
/// confirm.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileNeed {
    /// The calls around the step, from the outside.
    pub calls: Vec<Id>,
    pub node: Id,
    pub action: &'static str,
    pub access: Access,
    pub path: NeededPath,
}

/// What one step asks for before the run. No path means that the path is only
/// known while the run computes it.
#[derive(Clone, Copy)]
pub struct FileClaim<'a> {
    pub calls: &'a [Id],
    pub node: &'a Id,
    pub access: Access,
    pub path: Option<&'a str>,
}

/// One read by one step, with its path resolved.
#[derive(Clone, Copy)]
pub struct FileRead<'a> {
    pub calls: &'a [Id],
    pub node: &'a Id,
    pub path: &'a str,
}

/// What file.info reports.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileInfo {
    pub path: String,
    pub size: u64,
    pub modified: SystemTime,
}

pub type ReadCheck<'a> = dyn Fn() -> Result<(), ReadError> + 'a;

/// A version of a file under a particular grant, for reusing preview values.
#[derive(Clone, PartialEq, Eq)]
pub struct FileVersion {
    pub(crate) stamp: crate::local::Stamp,
    pub(crate) size: usize,
    pub(crate) path: String,
}

impl FileVersion {
    /// For hosts supplying their own stable file identity and modification time.
    #[must_use]
    pub fn new(identity: [u8; 24], size: usize, modified: SystemTime, path: String) -> Self {
        Self {
            stamp: crate::local::Stamp {
                identity,
                modified,
                change: (0, 0),
            },
            size,
            path,
        }
    }
}

/// The host's side of every read. Nothing else in a run opens a file.
pub trait FileHost {
    /// Start a preview attempt with fresh observations under the same grants.
    fn begin_preview_attempt(&self) {}

    /// Asked for every read step of the plan, in untaken branches too, before
    /// any step runs. `false` refuses the run.
    fn grants(&self, run: &RunKey, claim: FileClaim<'_>) -> bool;

    /// The whole file as one unchanged version, or a named refusal.
    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError>;

    /// Check the currently granted file without reading its content. Return
    /// None if this host cannot verify its identity and version.
    fn version(&self, _: FileRead<'_>, _: &ReadCheck<'_>) -> Option<FileVersion> {
        None
    }

    fn info(&self, _: FileRead<'_>, _: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
        Err(ReadError::Denied)
    }

    fn exists(&self, _: FileRead<'_>, _: &ReadCheck<'_>) -> Result<bool, ReadError> {
        Err(ReadError::Denied)
    }

    /// Full paths of the files in the folder whose name `keep` accepts.
    fn list(
        &self,
        _: FileRead<'_>,
        _keep: &dyn Fn(&str) -> bool,
        _: &ReadCheck<'_>,
    ) -> Result<Vec<String>, ReadError> {
        Err(ReadError::Denied)
    }
}

/// The host as the steps of a subflow see it: it knows by which calls they run.
pub(super) struct InCall<'a> {
    pub host: &'a dyn FileHost,
    pub calls: &'a [Id],
}

impl<'a> InCall<'a> {
    /// The innermost call has the whole way, so one further out adds nothing.
    fn told<'r>(&'r self, read: FileRead<'r>) -> FileRead<'r> {
        FileRead {
            calls: if read.calls.is_empty() {
                self.calls
            } else {
                read.calls
            },
            ..read
        }
    }
}

impl FileHost for InCall<'_> {
    /// Every grant is asked for before the run, at the host itself.
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        false
    }

    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError> {
        self.host.content(self.told(read), limit, check)
    }

    fn info(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<FileInfo, ReadError> {
        self.host.info(self.told(read), check)
    }

    fn exists(&self, read: FileRead<'_>, check: &ReadCheck<'_>) -> Result<bool, ReadError> {
        self.host.exists(self.told(read), check)
    }

    fn list(
        &self,
        read: FileRead<'_>,
        keep: &dyn Fn(&str) -> bool,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<String>, ReadError> {
        self.host.list(self.told(read), keep, check)
    }
}

/// A host that grants nothing.
pub struct NoFiles;

impl FileHost for NoFiles {
    fn grants(&self, _: &RunKey, _: FileClaim<'_>) -> bool {
        false
    }

    fn content(&self, _: FileRead<'_>, _: usize, _: &ReadCheck<'_>) -> Result<Vec<u8>, ReadError> {
        Err(ReadError::Denied)
    }
}

impl From<ReadError> for Failure {
    fn from(error: ReadError) -> Self {
        match error {
            ReadError::Wait(reason) => Self::Wait(reason),
            error => Self::File(error),
        }
    }
}

enum Reader<'a> {
    Csv {
        delimiter: Option<Delimiter>,
        encoding: FileEncoding,
    },
    Sheet {
        name: &'a str,
        area: Option<Area>,
    },
    Text(FileEncoding),
    Checksum,
    Info,
    Exists,
    List(Option<&'a str>),
}

#[derive(Clone, Copy)]
enum PathSource<'a> {
    Literal(&'a str),
    Input(&'a Id, Scalar),
    Computed(&'a Id, Scalar),
}

pub(super) struct ReadOperation<'a> {
    reader: Reader<'a>,
    path: PathSource<'a>,
    destination: &'a Id,
}

fn option<T: Default>(
    input: Option<&Input>,
    field: &'static str,
    from_id: impl FnOnce(&str) -> Option<T>,
) -> Result<T, Failure> {
    match input {
        None => Ok(T::default()),
        Some(Input::Text(text)) => from_id(text).ok_or(Failure::UnsupportedOption(field)),
        Some(_) => Err(Failure::UnsupportedOption(field)),
    }
}

/// `*` is any run of characters and `?` is one. Everything else is itself, in
/// either case, as file names on Windows are.
fn matches_name(pattern: &str, name: &str) -> bool {
    let fold = |text: &str| text.to_lowercase().chars().collect::<Vec<_>>();
    let (pattern, name) = (fold(pattern), fold(name));
    let (mut p, mut n) = (0, 0);
    let mut star = None;
    while n < name.len() {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == '?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => {
                let Some((at, taken)) = star else {
                    return false;
                };
                star = Some((at, taken + 1));
                p = at + 1;
                n = taken + 1;
            }
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// `2026-12-23T08:05:09Z`, in UTC, without fractions of a second.
fn utc_text(time: SystemTime) -> String {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => {
            let before = before.duration();
            let whole = i64::try_from(before.as_secs()).unwrap_or(i64::MAX);
            -whole - i64::from(before.subsec_nanos() > 0)
        }
    };
    let (days, second) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days from 0000-03-01, so that a leap day ends its year.
    let days = days + 719_468;
    let (era, day) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let date = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}Z",
        second / 3_600,
        second / 60 % 60,
        second % 60
    )
}

impl<'a> ReadOperation<'a> {
    pub(super) fn admit<'v>(
        action: &'a Action,
        variable: impl Fn(&Id) -> Option<&'v Variable>,
    ) -> Result<Self, Failure> {
        let Action::Catalog(node) = action else {
            return Err(Failure::UnsupportedAction);
        };
        let bindings = node.bindings();
        let input = |key: &str| bindings.inputs.get(key);
        let mut field = "path";
        let (reader, output) = match (action.id(), action.version()) {
            ("csv.read", 1) => {
                let encoding = option(input("encoding"), "encoding", FileEncoding::from_id)?;
                let delimiter = option(input("delimiter"), "delimiter", |id| {
                    Delimiter::from_id(id).map(Some)
                })?;
                if input("schema").is_some() {
                    return Err(Failure::UnsupportedOption("schema"));
                }
                (
                    Reader::Csv {
                        delimiter,
                        encoding,
                    },
                    "table",
                )
            }
            ("file.read_text", 1) => {
                let encoding = option(input("encoding"), "encoding", FileEncoding::from_id)?;
                (Reader::Text(encoding), "text")
            }
            ("file.checksum", 1) => (Reader::Checksum, "sha256"),
            ("excel.read_file", 1) => {
                let Some(Input::Text(name)) = input("sheet") else {
                    return Err(Failure::UnsupportedOption("sheet"));
                };
                let area = match input("range") {
                    None => None,
                    Some(Input::Text(text)) => {
                        Some(Area::parse(text).ok_or(Failure::UnsupportedOption("range"))?)
                    }
                    Some(_) => return Err(Failure::UnsupportedOption("range")),
                };
                (Reader::Sheet { name, area }, "table")
            }
            ("file.info", 1) => (Reader::Info, "info"),
            ("file.exists", 1) => (Reader::Exists, "exists"),
            ("file.list", 1) => {
                field = "folder";
                let pattern = match input("pattern") {
                    None => None,
                    // A pattern names files in this folder, never another one.
                    Some(Input::Text(text)) if !text.is_empty() && !text.contains(['/', '\\']) => {
                        Some(text.as_str())
                    }
                    Some(_) => return Err(Failure::UnsupportedOption("pattern")),
                };
                (Reader::List(pattern), "files")
            }
            _ => return Err(Failure::UnsupportedAction),
        };
        let folder = matches!(reader, Reader::List(_));
        let kind = if folder {
            Scalar::FolderPath
        } else {
            Scalar::FilePath
        };
        let path = match input(field) {
            Some(Input::FilePath(path)) if !folder => PathSource::Literal(path),
            Some(Input::FolderPath(path)) if folder => PathSource::Literal(path),
            Some(Input::Variable(id)) => match variable(id) {
                Some(v) if v.scope == Scope::Input && v.ty == kind => PathSource::Input(id, kind),
                Some(v)
                    if !folder
                        && matches!(v.ty, Scalar::Text | Scalar::FilePath)
                        && v.scope != Scope::Input =>
                {
                    PathSource::Computed(id, v.ty)
                }
                _ => return Err(Failure::InvalidBinding),
            },
            _ => return Err(Failure::InvalidBinding),
        };
        Ok(Self {
            reader,
            path,
            destination: bindings
                .outputs
                .get(output)
                .ok_or(Failure::InvalidBinding)?,
        })
    }

    fn access(&self) -> Access {
        match self.reader {
            Reader::Csv { .. } | Reader::Sheet { .. } => Access::Content {
                limit: MAX_TABLE_FILE_BYTES,
            },
            Reader::Text(_) => Access::Content {
                limit: MAX_TEXT_FILE_BYTES,
            },
            Reader::Checksum => Access::Content {
                limit: crate::MAX_BYTES,
            },
            Reader::Info => Access::Facts,
            Reader::Exists => Access::Presence,
            Reader::List(_) => Access::Names,
        }
    }

    pub(super) fn reference(&self) -> Option<(&'a Id, Scalar)> {
        match self.path {
            PathSource::Literal(_) => None,
            PathSource::Input(id, kind) | PathSource::Computed(id, kind) => Some((id, kind)),
        }
    }

    pub(super) fn output(&self) -> (&'a Id, Scalar) {
        let kind = match self.reader {
            Reader::Csv { .. } | Reader::Sheet { .. } => Scalar::DataTable,
            Reader::Text(_) | Reader::Checksum => Scalar::Text,
            Reader::Info => Scalar::Record,
            Reader::Exists => Scalar::Boolean,
            Reader::List(_) => Scalar::List,
        };
        (self.destination, kind)
    }

    /// The claim of this step, from what is known before the run starts.
    pub(super) fn claim<'v>(
        &self,
        calls: &'v [Id],
        node: &'v Id,
        host: &'v HashMap<Id, Value>,
    ) -> Result<FileClaim<'v>, Failure>
    where
        'a: 'v,
    {
        Ok(FileClaim {
            calls,
            node,
            access: self.access(),
            path: match self.path {
                PathSource::Computed(..) => None,
                _ => Some(self.path(host, host)?),
            },
        })
    }

    /// A computed path can be shown only once it was found inside the folder.
    pub(super) fn may_show_path(&self, error: ReadError) -> bool {
        !matches!(self.path, PathSource::Computed(..))
            || !matches!(error, ReadError::OutsideFolder | ReadError::Denied)
    }

    pub(super) fn path<'v>(
        &self,
        host: &'v HashMap<Id, Value>,
        values: &'v HashMap<Id, Value>,
    ) -> Result<&'v str, Failure>
    where
        'a: 'v,
    {
        let (value, kind) = match self.path {
            PathSource::Literal(path) => return Ok(path),
            PathSource::Input(id, kind) => (host.get(id), kind),
            PathSource::Computed(id, kind) => (values.get(id), kind),
        };
        match (value, kind) {
            (Some(Value::FilePath(path)), Scalar::FilePath)
            | (Some(Value::FolderPath(path)), Scalar::FolderPath)
            | (Some(Value::Text(path)), Scalar::Text) => Ok(path),
            _ => Err(Failure::MissingValue),
        }
    }

    /// Whether the result is the content of a file, which counts as data.
    pub(super) fn gives_content(&self) -> bool {
        matches!(self.access(), Access::Content { .. })
    }

    pub(super) fn evaluate(
        &self,
        read: FileRead<'_>,
        files: &dyn FileHost,
        budget: &Budget<'_>,
    ) -> Result<(Value, usize), Failure> {
        let check = || budget.poll().map_err(ReadError::Wait);
        check()?;
        let content = |limit| files.content(read, limit, &check);
        // The host keeps the content as well, to notice a later change.
        let parsed = |reader: &TableReader| {
            let bytes = content(MAX_TABLE_FILE_BYTES)?;
            let table = reader.parse(&bytes, &check)?;
            let size = bytes.len() + table::held_bytes(&table);
            Ok((Value::Table(table), size))
        };
        match self.reader {
            Reader::Csv {
                delimiter,
                encoding,
            } => parsed(&TableReader::Csv {
                delimiter,
                encoding,
            }),
            Reader::Sheet { name, area } => {
                let reader = TableReader::Sheet {
                    name: name.to_owned(),
                    area,
                };
                parsed(&reader)
            }
            Reader::Text(encoding) => {
                let bytes = content(MAX_TEXT_FILE_BYTES)?;
                let text = encoding
                    .decode(&bytes, MAX_TEXT_FILE_BYTES, DecodeInput::Text, &check)?
                    .into_owned();
                let size = bytes.len() + text.capacity();
                Ok((Value::Text(text), size))
            }
            Reader::Checksum => {
                let bytes = content(crate::MAX_BYTES)?;
                let digest = crate::checksum(&bytes, &check)?;
                let size = bytes.len() + digest.len();
                Ok((Value::Text(digest), size))
            }
            Reader::Info => {
                let info = files.info(read, &check)?;
                let name = info.path.rsplit(MAIN_SEPARATOR).next().unwrap_or_default();
                let record = vec![
                    ("name", Value::Text(name.to_owned())),
                    (
                        "size_bytes",
                        Value::Integer(i64::try_from(info.size).map_err(|_| Failure::Limit)?),
                    ),
                    ("modified_utc", Value::Text(utc_text(info.modified))),
                    ("path", Value::FilePath(info.path)),
                ];
                let size = record
                    .iter()
                    .map(|(key, value)| key.len() + value.host_bytes().unwrap_or_default())
                    .sum();
                Ok((Value::Record(record), size))
            }
            Reader::Exists => Ok((Value::Boolean(files.exists(read, &check)?), 1)),
            Reader::List(pattern) => {
                let keep = |name: &str| pattern.is_none_or(|p| matches_name(p, name));
                let paths = files.list(read, &keep, &check)?;
                check()?;
                let size = paths.iter().map(String::len).sum();
                if paths.len() > MAX_LIST_TEXT_PARTS || size > MAX_LIST_TEXT_BYTES {
                    return Err(Failure::File(ReadError::TooLarge));
                }
                Ok((Value::ListText(paths), size))
            }
        }
    }
}

/// One way to turn the bytes of a file into a table.
#[derive(Clone, Debug, Eq, PartialEq)]
enum TableReader {
    Csv {
        delimiter: Option<Delimiter>,
        encoding: FileEncoding,
    },
    Sheet {
        name: String,
        area: Option<Area>,
    },
}

impl TableReader {
    fn parse(&self, bytes: &[u8], check: &ReadCheck<'_>) -> Result<csv::DataTable, ReadError> {
        let table = match self {
            Self::Csv {
                delimiter,
                encoding,
            } => csv::parse_file(bytes, *delimiter, *encoding, check),
            Self::Sheet { name, area } => workbook::sheet(bytes, name, *area, check),
        };
        check()?;
        table
    }
}

/// How to learn the column names of one table while its workflow is authored:
/// the way the step that fills the table would read them in a run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TableHeader(TableReader);

impl TableHeader {
    /// The row number in the sheet when the chosen range specifies one.
    pub fn range_header_row(&self) -> Option<u32> {
        match self.0 {
            TableReader::Sheet { area, .. } => area.and_then(Area::first_row),
            TableReader::Csv { .. } => None,
        }
    }

    /// The names in the header of the file that the user has just chosen for
    /// this. Never pass a path from workflow data. The whole file has to be
    /// one that the step could read; its rows are dropped here.
    pub fn read(
        &self,
        path: String,
        control: Arc<WaitControl>,
        deadline: Deadline,
    ) -> Result<Vec<String>, ReadError> {
        let limit = MAX_TABLE_FILE_BYTES;
        let file = SelectedFile::hold_up_to(path, limit as u64, Arc::clone(&control), deadline)?;
        let file = file.capture()?;
        let table = self
            .0
            .parse(&file.bytes, &|| check_budget(&control, deadline))?;
        Ok(table.columns)
    }
}

/// The sheets of the workbook that the user has just chosen, to offer their
/// names instead of having them typed. Never pass a path from workflow data.
pub fn chosen_workbook_sheets(
    path: String,
    control: Arc<WaitControl>,
    deadline: Deadline,
) -> Result<Vec<SheetName>, ReadError> {
    let limit = MAX_TABLE_FILE_BYTES;
    let file = SelectedFile::hold_up_to(path, limit as u64, Arc::clone(&control), deadline)?;
    let file = file.capture()?;
    workbook::sheet_names(&file.bytes, &|| check_budget(&control, deadline))
}

/// The reader for the columns of `table`. None unless exactly one step reads a
/// file into it, with options that this version runs.
pub fn table_header(document: &WorkflowDocument, table: &Id) -> Option<TableHeader> {
    let reader = match only_read(document, table)?.reader {
        Reader::Csv {
            delimiter,
            encoding,
        } => TableReader::Csv {
            delimiter,
            encoding,
        },
        Reader::Sheet { name, area } => TableReader::Sheet {
            name: name.to_owned(),
            area,
        },
        _ => return None,
    };
    Some(TableHeader(reader))
}

/// The path that the step behind `table_header` names itself. It is workflow
/// data: compare it, never open it because it is there.
pub fn table_path<'a>(document: &'a WorkflowDocument, table: &Id) -> Option<&'a str> {
    match only_read(document, table)?.path {
        PathSource::Literal(path) => Some(path),
        _ => None,
    }
}

/// The step that reads a file into `table`, if there is exactly one.
fn only_read<'a>(document: &'a WorkflowDocument, table: &Id) -> Option<ReadOperation<'a>> {
    let mut reads = read_steps(document)
        .into_iter()
        .filter(|read| read.destination == table);
    let read = reads.next()?;
    reads.next().is_none().then_some(read)
}

/// Every read step of the document itself that this version can run, in order.
fn read_steps(document: &WorkflowDocument) -> Vec<ReadOperation<'_>> {
    fn visit<'a>(
        document: &'a WorkflowDocument,
        nodes: &'a [Node],
        found: &mut Vec<ReadOperation<'a>>,
    ) {
        for node in nodes {
            if let Node::Action { action, .. } = node {
                found.extend(read_of(document, action));
            }
            for (_, body) in node.arms() {
                visit(document, body, found);
            }
        }
    }
    let mut found = Vec::new();
    visit(document, document.body(), &mut found);
    found
}

/// Every file and folder the workflow would read, in document order, once for
/// each call of a subflow. A step that this version cannot run is left out: the
/// run itself refuses and names it.
pub fn file_needs(document: &WorkflowDocument) -> Vec<FileNeed> {
    let mut needs = Needs {
        subflows: document,
        calls: Vec::new(),
        called: 0,
        found: Vec::new(),
    };
    needs.of(document, &HashMap::new());
    needs.found
}

struct Needs<'a> {
    subflows: &'a WorkflowDocument,
    calls: Vec<Id>,
    /// Steps seen inside calls: calls in calls can be very many.
    called: usize,
    found: Vec<FileNeed>,
}

impl<'a> Needs<'a> {
    /// `given` has the paths that a call puts in the inputs of its subflow.
    fn of(&mut self, document: &'a WorkflowDocument, given: &HashMap<&'a Id, NeededPath>) {
        self.nodes(document, document.body(), given);
    }

    fn nodes(
        &mut self,
        document: &'a WorkflowDocument,
        nodes: &'a [Node],
        given: &HashMap<&'a Id, NeededPath>,
    ) {
        for node in nodes {
            self.called += usize::from(!self.calls.is_empty());
            // The run refuses a plan of so many steps.
            if self.called > super::MAX_NODES {
                return;
            }
            match node {
                Node::Action { id, action } => {
                    let Some(read) = read_of(document, action) else {
                        continue;
                    };
                    let access = read.access();
                    let path = match read.path {
                        PathSource::Literal(path) => NeededPath::Literal(path.to_owned()),
                        PathSource::Input(id, _) => given
                            .get(id)
                            .cloned()
                            .unwrap_or_else(|| NeededPath::Input(id.clone())),
                        PathSource::Computed(id, _) => NeededPath::Computed(id.clone()),
                    };
                    self.found.push(FileNeed {
                        calls: self.calls.clone(),
                        node: id.clone(),
                        action: action.id(),
                        access,
                        path,
                    });
                }
                Node::Call {
                    id,
                    subflow,
                    inputs,
                    ..
                } => {
                    let Some(subflow) = self.subflows.subflow(subflow) else {
                        continue;
                    };
                    let inside = inputs.iter().filter_map(|(input, value)| {
                        let path = match value {
                            Input::FilePath(path) | Input::FolderPath(path) => {
                                NeededPath::Literal(path.clone())
                            }
                            Input::Variable(id) => match given.get(id) {
                                Some(path) => path.clone(),
                                None => NeededPath::Input(id.clone()),
                            },
                            _ => return None,
                        };
                        Some((input, path))
                    });
                    let inside = inside.collect();
                    self.calls.push(id.clone());
                    self.of(&subflow.document, &inside);
                    self.calls.pop();
                }
                node => {
                    for (_, body) in node.arms() {
                        self.nodes(document, body, given);
                    }
                }
            }
        }
    }
}

fn read_of<'a>(document: &'a WorkflowDocument, action: &'a Action) -> Option<ReadOperation<'a>> {
    let variable = |id: &Id| document.variables().iter().find(|v| &v.id == id);
    ReadOperation::admit(action, variable).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_name_pattern_has_two_wildcards_and_ignores_case() {
        for (pattern, name, expected) in [
            ("*.csv", "Orders.CSV", true),
            ("*.csv", "orders.csv.bak", false),
            ("a*b*c", "a--b-b--c", true),
            ("a*b*c", "a--b-b--", false),
            ("?.txt", "é.txt", true),
            ("?.txt", "ab.txt", false),
            ("*", "", true),
            ("đơn*", "ĐƠN hàng.csv", true),
            ("[ab].txt", "a.txt", false),
        ] {
            assert_eq!(matches_name(pattern, name), expected, "{pattern} {name}");
        }
    }

    #[test]
    fn a_time_is_written_in_utc() {
        for (seconds, expected) in [
            (0, "1970-01-01T00:00:00Z"),
            (951_782_399, "2000-02-28T23:59:59Z"),
            (951_782_400, "2000-02-29T00:00:00Z"),
            (4_107_542_400, "2100-03-01T00:00:00Z"),
        ] {
            let time = UNIX_EPOCH + Duration::from_secs(seconds);
            assert_eq!(utc_text(time), expected);
        }
        let before = UNIX_EPOCH - Duration::from_millis(500);
        assert_eq!(utc_text(before), "1969-12-31T23:59:59Z");
    }
}
