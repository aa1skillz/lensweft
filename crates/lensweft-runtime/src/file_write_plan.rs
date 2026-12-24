//! What a workflow of one Write text file step asks to create, worked out from
//! pinned bytes. Pure: nothing here opens, looks for or creates a file, and no
//! run can use it. A plan, its fingerprint and a confirmed fingerprint are no
//! permission to write.
use crate::runtime_v1::{RunKey, Value};
use lensweft_catalog::{FILE_WRITE_TEXT_FAIL_IF_EXISTS, FILE_WRITE_TEXT_UTF8};
use lensweft_editor::{
    workflow::{column_identity::saved::decode_for_run, OpenedWorkflow},
    Action, Id, Input, Node, Scalar, Scope, WorkflowDocument, FILE_WRITE_TEXT_ID,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// The largest text of the first version, in bytes of UTF-8.
pub const MAX_WRITE_TEXT_BYTES: usize = 256 * 1024;
/// Windows' own limit for a plain path, in UTF-16 units with the ending NUL.
const MAX_PATH: usize = 260;
const MAX_NAME: usize = 255;
/// Room for the name of the temporary file in the same folder.
const STAGE_NAME: usize = 64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlanError {
    /// The bytes are not the pinned revision of this workflow.
    Stale,
    InvalidWorkflow,
    /// Not exactly one Write text file step of version 1 with a literal or an
    /// input for its path and its text.
    Unsupported,
    /// An input is missing, has another type or belongs to no field of the step.
    Input,
    /// Not a plain path of a new `.txt` file on a drive.
    Destination,
    TooLarge,
}

/// Stands for one exact request: the run, the step, the path and the content.
/// The number of a run is unique only until the program closes, so this must not
/// be stored as a consent or used to recognize a submission. It is derived from
/// private data: never log or export it.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct Fingerprint([u8; 32]);

/// Workflow data, intentionally without Debug.
pub struct FileWritePlan {
    run: RunKey,
    node: Id,
    path: String,
    text: String,
    content: [u8; 32],
    fingerprint: Fingerprint,
}

impl FileWritePlan {
    /// `workflow` are the pinned bytes that `run` names. `inputs` are the values
    /// of this run and hold nothing that the step does not use.
    pub fn prepare(
        workflow: &[u8],
        run: &RunKey,
        inputs: &HashMap<Id, Value>,
    ) -> Result<Self, PlanError> {
        if <[u8; 32]>::from(Sha256::digest(workflow)) != run.revision_hash {
            return Err(PlanError::Stale);
        }
        let Ok(OpenedWorkflow::Editable(draft)) = decode_for_run(workflow) else {
            return Err(PlanError::InvalidWorkflow);
        };
        let document = draft.editor().document();
        if document.id() != &run.workflow_id || document.revision() != run.revision {
            return Err(PlanError::Stale);
        }
        let [Node::Action {
            id: node,
            action: action @ Action::Catalog(step),
        }] = document.body()
        else {
            return Err(PlanError::Unsupported);
        };
        if (action.id(), action.version()) != (FILE_WRITE_TEXT_ID, 1) {
            return Err(PlanError::Unsupported);
        }
        let bindings = step.bindings();
        // The Editor allows no other choice today. Another one must not be planned
        // as if it were this one.
        let choice = |key: &str| match bindings.inputs.get(key) {
            None => Some(None),
            Some(Input::Text(value)) => Some(Some(value.as_str())),
            _ => None,
        };
        if choice("collision") != Some(Some(FILE_WRITE_TEXT_FAIL_IF_EXISTS))
            || !matches!(choice("encoding"), Some(None | Some(FILE_WRITE_TEXT_UTF8)))
        {
            return Err(PlanError::Unsupported);
        }
        let mut used = 0;
        let mut field = |key, kind| match bindings.inputs.get(key) {
            Some(Input::FilePath(path)) if kind == Scalar::FilePath => Ok(path.clone()),
            Some(Input::Text(text)) if kind == Scalar::Text => Ok(text.clone()),
            Some(Input::Variable(source)) => {
                if !is_input(document, source, kind) {
                    return Err(PlanError::Unsupported);
                }
                used += 1;
                match (inputs.get(source), kind) {
                    (Some(Value::FilePath(path)), Scalar::FilePath) => Ok(path.clone()),
                    (Some(Value::Text(text)), Scalar::Text) => Ok(text.clone()),
                    _ => Err(PlanError::Input),
                }
            }
            _ => Err(PlanError::Unsupported),
        };
        let path = field("path", Scalar::FilePath)?;
        let text = field("text", Scalar::Text)?;
        if used != inputs.len() {
            return Err(PlanError::Input);
        }
        if !is_new_text_file(&path) {
            return Err(PlanError::Destination);
        }
        if text.len() > MAX_WRITE_TEXT_BYTES {
            return Err(PlanError::TooLarge);
        }
        let content = Sha256::digest(text.as_bytes()).into();
        let fingerprint = fingerprint(run, node, &path, text.len(), &content);
        Ok(Self {
            run: run.clone(),
            node: node.clone(),
            path,
            text,
            content,
            fingerprint,
        })
    }

    pub fn run(&self) -> &RunKey {
        &self.run
    }

    pub fn node(&self) -> &Id {
        &self.node
    }

    /// Exactly as the workflow or the input gave it.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The whole content of the file: UTF-8 without a mark, line ends unchanged.
    pub fn bytes(&self) -> &[u8] {
        self.text.as_bytes()
    }

    /// SHA-256 of `bytes`.
    pub fn content(&self) -> &[u8; 32] {
        &self.content
    }

    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// Whether this is the request that was shown to the user. Both must come from
    /// the same session of the program.
    pub fn is_confirmed_by(&self, confirmed: &Fingerprint) -> bool {
        self.fingerprint == *confirmed
    }
}

fn is_input(document: &WorkflowDocument, source: &Id, kind: Scalar) -> bool {
    let mut variables = document.variables().iter();
    variables.any(|v| v.id == *source && v.ty == kind && v.scope == Scope::Input)
}

fn fingerprint(run: &RunKey, node: &Id, path: &str, len: usize, content: &[u8; 32]) -> Fingerprint {
    let mut hash = Sha256::new();
    // Each part has its length in front, so no two requests read the same.
    for part in [
        b"lensweft create text file 1".as_slice(),
        run.workflow_id.as_str().as_bytes(),
        &run.revision.to_le_bytes(),
        &run.revision_hash,
        &run.generation.to_le_bytes(),
        node.as_str().as_bytes(),
        path.as_bytes(),
        &(len as u64).to_le_bytes(),
        content,
    ] {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    Fingerprint(hash.finalize().into())
}

/// `C:\folder\name.txt` and nothing that Windows reads in another way. This
/// looks only at the letters: links, short names, network drives and folders
/// that are synchronized can only be refused with the folder open.
fn is_new_text_file(path: &str) -> bool {
    let [drive, b':', b'\\', ..] = path.as_bytes() else {
        return false;
    };
    let (folder, name) = path.rsplit_once('\\').expect("the path has a backslash");
    let units = |text: &str| text.encode_utf16().count();
    let stem = name.len().checked_sub(4).and_then(|at| {
        let (stem, end) = name.split_at_checked(at)?;
        end.eq_ignore_ascii_case(".txt").then_some(stem)
    });
    drive.is_ascii_alphabetic()
        && path[3..].split('\\').all(is_plain_name)
        && stem.is_some_and(|stem| !stem.is_empty())
        && units(path) < MAX_PATH
        && units(folder) + 1 + STAGE_NAME < MAX_PATH
}

fn is_plain_name(name: &str) -> bool {
    let special = |c: char| c < ' ' || r#"<>:"/\|?*"#.contains(c);
    let device = name.split('.').next().unwrap_or_default().trim_end();
    let device = device.to_ascii_uppercase();
    let port = device
        .strip_prefix("COM")
        .or_else(|| device.strip_prefix("LPT"));
    !name.is_empty()
        && !name.starts_with(' ')
        && !name.ends_with(['.', ' '])
        && !name.contains(special)
        && name.encode_utf16().count() <= MAX_NAME
        && !["CON", "AUX", "PRN", "NUL", "CONIN$", "CONOUT$"].contains(&device.as_str())
        && !port.is_some_and(|port| {
            let mut port = port.chars();
            let digit = |c: char| c.is_ascii_digit() || "¹²³".contains(c);
            port.next().is_some_and(digit) && port.next().is_none()
        })
}
