//! Portable R3 workflow drafts for the headless editor.
//!
//! Opened drafts use the same insertion and undo commands as in-memory drafts.
//! Workflows outside the editor's supported subset expose their original bytes
//! and a reason for read-only mode. Decode never activates workflow contents.

mod json;
mod v1;

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Number, Value};
use tempfile::NamedTempFile;

use crate::{Command, EditError, EditorSession, Id, Orientation};

pub const SCHEMA_VERSION: u64 = 1;
pub const MAX_WORKFLOW_BYTES: usize = 2 * 1024 * 1024;
/// Maximum depth of a JSON value, counting the root as depth zero.
pub const MAX_JSON_DEPTH: usize = 64;

static SAVE_LOCK: Mutex<()> = Mutex::new(());

pub enum OpenedWorkflow {
    Editable(WorkflowDraft),
    ReadOnly(ReadOnlyWorkflow),
}

#[derive(Debug, Eq, PartialEq)]
pub enum ReadOnlyReason {
    UnsupportedSchema(Number),
    UnsupportedV1(&'static str),
}

pub struct ReadOnlyWorkflow {
    reason: ReadOnlyReason,
    bytes: Vec<u8>,
}

impl ReadOnlyWorkflow {
    pub fn reason(&self) -> &ReadOnlyReason {
        &self.reason
    }

    pub fn original_bytes(&self) -> &[u8] {
        &self.bytes
    }
}

pub struct WorkflowDraft {
    editor: EditorSession,
    metadata: v1::Metadata,
    source: Option<Source>,
}

struct Source {
    path: PathBuf,
    bytes: Vec<u8>,
}

impl WorkflowDraft {
    pub fn new(name: impl Into<String>, editor: EditorSession) -> Self {
        let mut metadata = v1::Metadata::new(name.into());
        if editor.orientation() != Orientation::default() {
            metadata.set_orientation(editor.orientation());
        }
        Self {
            editor,
            metadata,
            source: None,
        }
    }

    pub fn editor(&self) -> &EditorSession {
        &self.editor
    }

    pub fn dispatch(&mut self, command: Command) -> Result<(), EditError> {
        let previous = self.editor.orientation();
        self.editor.dispatch(command)?;
        if self.editor.orientation() != previous {
            self.metadata.set_orientation(self.editor.orientation());
        }
        Ok(())
    }

    pub fn name(&self) -> &str {
        &self.metadata.name
    }

    pub fn node_label(&self, id: &Id) -> Option<&str> {
        self.metadata.node_label(id)
    }

    /// Current R3 layout metadata. An omitted orientation defaults to vertical.
    pub fn layout(&self) -> &Value {
        &self.metadata.layout
    }

    pub fn path(&self) -> Option<&Path> {
        self.source.as_ref().map(|source| source.path.as_path())
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>, WorkflowError> {
        v1::encode(&self.editor, &self.metadata)
    }

    /// Replace the opened file only if its bytes still match the last open or
    /// save. Concurrent saves in this process are serialized. Other programs
    /// can still race between the comparison and the atomic rename.
    pub fn save(&mut self) -> Result<(), WorkflowError> {
        let source = self.source.as_mut().ok_or(WorkflowError::NeedsPath)?;
        let bytes = v1::encode(&self.editor, &self.metadata)?;
        let staged = stage(&source.path, &bytes)?;
        let _guard = SAVE_LOCK
            .lock()
            .map_err(|_| io::Error::other("save lock poisoned"))?;
        match read_regular(&source.path) {
            Ok(current) if current == source.bytes => {}
            Ok(_) | Err(WorkflowError::TooLarge | WorkflowError::NotRegularFile) => {
                return Err(WorkflowError::ExternalChange);
            }
            Err(WorkflowError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                return Err(WorkflowError::ExternalChange);
            }
            Err(error) => return Err(error),
        }
        staged.persist(&source.path).map_err(|error| error.error)?;
        source.bytes = bytes;
        Ok(())
    }

    /// Create a new file without overwriting any existing destination and use
    /// it for subsequent saves. A failed save leaves the current path intact.
    pub fn save_as(&mut self, path: impl AsRef<Path>) -> Result<(), WorkflowError> {
        let input = path.as_ref();
        let diagnostic = |stage, error| WorkflowError::SaveAsIo {
            stage,
            error,
            path_shape: SaveAsPathShape::of(input),
        };
        let path = absolute_destination(input)
            .map_err(|error| diagnostic("absolute_destination", error))?;
        let bytes = self.to_bytes()?;
        let staged = stage(&path, &bytes).map_err(|error| diagnostic("stage", error))?;
        staged.persist_noclobber(&path).map_err(|error| {
            if error.error.kind() == io::ErrorKind::AlreadyExists {
                WorkflowError::DestinationExists
            } else {
                diagnostic("persist_noclobber", error.error)
            }
        })?;
        self.source = Some(Source { path, bytes });
        Ok(())
    }
}

/// Shape only: no directory, filename, document bytes or OS error text.
#[derive(Debug)]
pub struct SaveAsPathShape {
    pub absolute: bool,
    pub verbatim: bool,
    pub forward_slash: bool,
    pub trailing_dot_or_space: bool,
}

impl SaveAsPathShape {
    fn of(path: &Path) -> Self {
        let text = path.as_os_str().to_string_lossy();
        Self {
            absolute: path.is_absolute(),
            verbatim: text.starts_with(r"\\?\"),
            forward_slash: text.contains('/'),
            trailing_dot_or_space: text.ends_with(['.', ' ']),
        }
    }
}

#[derive(Debug)]
pub enum WorkflowError {
    Io(io::Error),
    SaveAsIo {
        stage: &'static str,
        error: io::Error,
        path_shape: SaveAsPathShape,
    },
    InvalidJson(serde_json::Error),
    Invalid(&'static str),
    TooLarge,
    TooDeep,
    NotRegularFile,
    NeedsPath,
    DestinationExists,
    ExternalChange,
}

impl fmt::Display for WorkflowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "workflow file I/O failed: {error}"),
            Self::SaveAsIo {
                stage,
                error,
                path_shape,
            } => write!(
                f,
                "Save As {stage}: {:?}, os={:?}; picker AVST={}{}{}{}",
                error.kind(),
                error.raw_os_error(),
                u8::from(path_shape.absolute),
                u8::from(path_shape.verbatim),
                u8::from(path_shape.forward_slash),
                u8::from(path_shape.trailing_dot_or_space)
            ),
            Self::InvalidJson(error) => write!(f, "invalid workflow JSON: {error}"),
            Self::Invalid(reason) => write!(f, "invalid workflow: {reason}"),
            Self::TooLarge => write!(f, "workflow exceeds {MAX_WORKFLOW_BYTES} bytes"),
            Self::TooDeep => write!(f, "workflow exceeds {MAX_JSON_DEPTH} JSON levels"),
            Self::NotRegularFile => f.write_str("workflow path must be a regular file"),
            Self::NeedsPath => f.write_str("choose a path with Save As"),
            Self::DestinationExists => f.write_str("Save As destination already exists"),
            Self::ExternalChange => f.write_str("workflow file changed since open or save"),
        }
    }
}

impl std::error::Error for WorkflowError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) | Self::SaveAsIo { error, .. } => Some(error),
            Self::InvalidJson(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for WorkflowError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<serde_json::Error> for WorkflowError {
    fn from(error: serde_json::Error) -> Self {
        Self::InvalidJson(error)
    }
}

/// Open a bounded local .lwflow file. Only an editable result can be saved.
pub fn open(path: impl AsRef<Path>) -> Result<OpenedWorkflow, WorkflowError> {
    let path = absolute_destination(path.as_ref())?;
    let bytes = read_regular(&path)?;
    decode_owned(bytes, Some(path))
}

/// Import workflow bytes without a save path. Call Save As to create a draft file.
pub fn decode(bytes: &[u8]) -> Result<OpenedWorkflow, WorkflowError> {
    if bytes.len() > MAX_WORKFLOW_BYTES {
        return Err(WorkflowError::TooLarge);
    }
    decode_owned(bytes.to_vec(), None)
}

fn decode_owned(bytes: Vec<u8>, path: Option<PathBuf>) -> Result<OpenedWorkflow, WorkflowError> {
    let document = json::parse(&bytes)?;
    let version = document
        .get("schema_version")
        .and_then(Value::as_number)
        .filter(|version| {
            version.as_str().bytes().all(|byte| byte.is_ascii_digit()) && version.as_str() != "0"
        })
        .ok_or(WorkflowError::Invalid("expected a positive schema_version"))?;

    let reason = if version.as_u64() == Some(SCHEMA_VERSION) {
        match v1::project(&document) {
            Ok((editor, metadata)) => {
                return Ok(OpenedWorkflow::Editable(WorkflowDraft {
                    editor,
                    metadata,
                    source: path.map(|path| Source { path, bytes }),
                }));
            }
            Err(v1::ProjectionError::Invalid(reason)) => {
                return Err(WorkflowError::Invalid(reason))
            }
            Err(v1::ProjectionError::Unsupported(reason)) => ReadOnlyReason::UnsupportedV1(reason),
        }
    } else {
        ReadOnlyReason::UnsupportedSchema(version.clone())
    };
    Ok(OpenedWorkflow::ReadOnly(ReadOnlyWorkflow { reason, bytes }))
}

fn absolute_destination(path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing workflow file name"))?;
    let parent = path.parent().filter(|path| !path.as_os_str().is_empty());
    Ok(fs::canonicalize(parent.unwrap_or(Path::new(".")))?.join(name))
}

fn read_regular(path: &Path) -> Result<Vec<u8>, WorkflowError> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(WorkflowError::NotRegularFile);
    }
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(WorkflowError::NotRegularFile);
    }
    if metadata.len() > MAX_WORKFLOW_BYTES as u64 {
        return Err(WorkflowError::TooLarge);
    }
    let mut bytes = Vec::new();
    file.take(MAX_WORKFLOW_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_WORKFLOW_BYTES {
        return Err(WorkflowError::TooLarge);
    }
    Ok(bytes)
}

fn stage(path: &Path, bytes: &[u8]) -> io::Result<NamedTempFile> {
    let parent = path.parent().expect("absolute workflow path");
    let mut staged = NamedTempFile::new_in(parent)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    Ok(staged)
}
