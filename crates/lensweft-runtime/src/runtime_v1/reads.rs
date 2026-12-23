//! Steps that read a file. A path in a workflow is a request, never
//! permission: every read goes through the host, which must have granted this
//! step for this very run before the first step starts.
use super::{table, Budget, Failure, Value};
use crate::{csv, ReadError, MAX_BYTES};
use lensweft_editor::{Action, Id, Input, Node, Scalar, Scope, Variable, WorkflowDocument};
use std::collections::HashMap;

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
}

/// One file that a workflow would read, for the host to show and confirm.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileNeed {
    pub node: Id,
    pub action: &'static str,
    pub path: NeededPath,
}

/// One read by one step, with its path resolved.
#[derive(Clone, Copy)]
pub struct FileRead<'a> {
    pub node: &'a Id,
    pub path: &'a str,
}

pub type ReadCheck<'a> = dyn Fn() -> Result<(), ReadError> + 'a;

/// The host's side of every read. Nothing else in a run opens a file.
pub trait FileHost {
    /// Asked for every read step of the plan, in untaken branches too, before
    /// any step runs. `false` refuses the run.
    fn grants(&self, run: &RunKey, read: FileRead<'_>) -> bool;

    /// The whole file as one unchanged version, or a named refusal.
    fn content(
        &self,
        read: FileRead<'_>,
        limit: usize,
        check: &ReadCheck<'_>,
    ) -> Result<Vec<u8>, ReadError>;
}

/// A host that grants nothing.
pub struct NoFiles;

impl FileHost for NoFiles {
    fn grants(&self, _: &RunKey, _: FileRead<'_>) -> bool {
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

enum Format {
    Csv,
}

enum PathSource<'a> {
    Literal(&'a str),
    Input(&'a Id),
}

pub(super) struct ReadOperation<'a> {
    format: Format,
    path: PathSource<'a>,
    destination: &'a Id,
}

fn only(input: Option<&Input>, supported: &str, field: &'static str) -> Result<(), Failure> {
    match input {
        None => Ok(()),
        Some(Input::Text(text)) if text == supported => Ok(()),
        Some(_) => Err(Failure::UnsupportedOption(field)),
    }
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
        let (format, output) = match (action.id(), action.version()) {
            ("csv.read", 1) => {
                only(input("encoding"), "utf-8", "encoding")?;
                only(input("delimiter"), ",", "delimiter")?;
                if input("schema").is_some() {
                    return Err(Failure::UnsupportedOption("schema"));
                }
                (Format::Csv, "table")
            }
            _ => return Err(Failure::UnsupportedAction),
        };
        let path = match input("path") {
            Some(Input::FilePath(path)) => PathSource::Literal(path),
            Some(Input::Variable(id))
                if variable(id)
                    .is_some_and(|v| v.scope == Scope::Input && v.ty == Scalar::FilePath) =>
            {
                PathSource::Input(id)
            }
            _ => return Err(Failure::InvalidBinding),
        };
        Ok(Self {
            format,
            path,
            destination: bindings
                .outputs
                .get(output)
                .ok_or(Failure::InvalidBinding)?,
        })
    }

    pub(super) fn reference(&self) -> Option<(&'a Id, Scalar)> {
        match self.path {
            PathSource::Literal(_) => None,
            PathSource::Input(id) => Some((id, Scalar::FilePath)),
        }
    }

    pub(super) fn output(&self) -> (&'a Id, Scalar) {
        match self.format {
            Format::Csv => (self.destination, Scalar::DataTable),
        }
    }

    pub(super) fn path<'v>(&self, host: &'v HashMap<Id, Value>) -> Result<&'v str, Failure>
    where
        'a: 'v,
    {
        match self.path {
            PathSource::Literal(path) => Ok(path),
            PathSource::Input(id) => match host.get(id) {
                Some(Value::FilePath(path)) => Ok(path),
                _ => Err(Failure::MissingValue),
            },
        }
    }

    pub(super) fn evaluate(
        &self,
        read: FileRead<'_>,
        files: &dyn FileHost,
        budget: &Budget<'_>,
    ) -> Result<(Value, usize), Failure> {
        let check = || budget.poll().map_err(ReadError::Wait);
        check()?;
        match self.format {
            Format::Csv => {
                let bytes = files.content(read, MAX_BYTES, &check)?;
                let parsed = csv::parse(&bytes, &check);
                check()?;
                let table = parsed?;
                let size = table::table_bytes(&table);
                Ok((Value::Table(table), size))
            }
        }
    }
}

/// Every file the workflow would read, in document order. A step that this
/// version cannot run is left out: the run itself refuses and names it.
pub fn file_needs(document: &WorkflowDocument) -> Vec<FileNeed> {
    fn visit(document: &WorkflowDocument, nodes: &[Node], needs: &mut Vec<FileNeed>) {
        for node in nodes {
            match node {
                Node::Action { id, action } => {
                    let variable = |id: &Id| document.variables().iter().find(|v| &v.id == id);
                    let Ok(read) = ReadOperation::admit(action, variable) else {
                        continue;
                    };
                    needs.push(FileNeed {
                        node: id.clone(),
                        action: action.id(),
                        path: match read.path {
                            PathSource::Literal(path) => NeededPath::Literal(path.to_owned()),
                            PathSource::Input(id) => NeededPath::Input(id.clone()),
                        },
                    });
                }
                Node::ForEach { body, .. } => visit(document, body, needs),
                Node::If {
                    then_body,
                    else_body,
                    ..
                }
                | Node::IfV2 {
                    then_body,
                    else_body,
                    ..
                } => {
                    visit(document, then_body, needs);
                    visit(document, else_body, needs);
                }
            }
        }
    }
    let mut needs = Vec::new();
    visit(document, document.body(), &mut needs);
    needs
}
