//! Synthetic pinned snapshots only. Never open a path supplied by a workflow.
use crate::read::{self, DataTable, Rejected};
use lensweft_catalog::{resolve, Effect, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow},
    Action, Id, Input, Node,
};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use std::io;

#[path = "tests.rs"]
mod tests;

const PATH: &str = r"C:\fixture\input.csv";

#[derive(Debug, PartialEq, Eq)]
enum Error {
    UnsupportedAction,
    Binding,
    Stale,
    Occupied,
    Encoding,
    Delimiter,
    Denied,
    Path,
    TooLarge,
    Partial,
    Changed,
    Wait(WaitError),
    Csv(usize, &'static str),
    Io(io::ErrorKind),
}

// Opaque, synthetic grant context supplied independently of the action node.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key<'a> {
    revision_hash: [u8; 32],
    profile: &'a str,
    capability: &'a str,
    scope: &'a str,
    resource_digest: [u8; 32],
}

struct Snapshot<'a> {
    key: Key<'a>,
    allowed: Option<Key<'a>>,
    verified_local: bool,
    pinned: &'a [u8],
    byte_limit: usize,
    #[cfg(target_os = "linux")]
    held: Option<(&'a std::fs::File, &'a std::path::Path)>,
}

// Single-node lab context. The caller pins the workflow and the typed input.
// No destination can be supplied or changed after preparation.
struct Run {
    pinned_workflow: Vec<u8>,
    input: Option<(Id, Input)>,
    bound: Option<(Id, Id, DataTable)>,
}

struct Prepared<'a> {
    run: &'a mut Run,
    #[cfg(target_os = "linux")]
    held: Option<(&'a std::fs::File, &'a std::path::Path)>,
    node: Id,
    output: Id,
    bytes: &'a [u8],
    deadline: Deadline,
    control: &'a WaitControl,
}

fn check(deadline: Deadline, control: &WaitControl) -> Result<(), Error> {
    control.check().map_err(Error::Wait)?;
    if deadline.remaining().is_zero() {
        return Err(Error::Wait(WaitError::TimedOut));
    }
    Ok(())
}

impl Run {
    fn prepare<'a>(
        &'a mut self,
        wire: &[u8],
        snapshot: &'a Snapshot<'a>,
        bytes: &'a [u8],
        deadline: Deadline,
        control: &'a WaitControl,
    ) -> Result<Prepared<'a>, Error> {
        check(deadline, control)?;
        if self.bound.is_some() {
            return Err(Error::Occupied);
        }
        if wire != self.pinned_workflow {
            return Err(Error::Stale);
        }
        // The W15A decoder checks descriptor roles, declared types, writable
        // output scope, input visibility, stable IDs and unsupported wire forms.
        let Ok(OpenedWorkflow::Editable(draft)) = decode(wire) else {
            return Err(Error::Binding);
        };
        let [Node::Action {
            id: node_id,
            action: step @ Action::Catalog(csv),
        }] = draft.editor().document().body()
        else {
            return Err(Error::UnsupportedAction);
        };
        let (id, version) = (step.id(), step.version());
        let entry = resolve(id, Some(version)).map_err(|_| Error::UnsupportedAction)?;
        let Kind::Action(action) = &entry.kind else {
            return Err(Error::UnsupportedAction);
        };
        if (entry.id, action.version) != ("csv.read", 1)
            || action.effect != Effect::Read
            || action.capabilities != ["file.read"]
            || !action
                .fields
                .iter()
                .map(|f| (f.key, &f.role, &f.ty, f.required))
                .eq([
                    ("path", &Role::Input, &FieldType::FilePath, true),
                    ("delimiter", &Role::Input, &FieldType::Text, false),
                    ("encoding", &Role::Input, &FieldType::Text, false),
                    ("schema", &Role::Input, &FieldType::JSON, false),
                    ("table", &Role::Output, &FieldType::DataTable, true),
                ])
        {
            return Err(Error::UnsupportedAction);
        }
        let bindings = csv.bindings();
        let inputs = &bindings.inputs;
        let output = bindings.outputs.get("table").ok_or(Error::Binding)?;
        if !matches!(inputs.get("encoding"), Some(Input::Text(s)) if s == "utf-8") {
            return Err(Error::Encoding);
        }
        if !matches!(inputs.get("delimiter"), Some(Input::Text(s)) if s == ",") {
            return Err(Error::Delimiter);
        }
        if inputs.len() != 3 || bindings.outputs.len() != 1 {
            return Err(Error::Binding);
        }
        let path = match (inputs.get("path"), &self.input) {
            (Some(Input::FilePath(path)), None) => path,
            (Some(Input::Variable(id)), Some((source, Input::FilePath(path)))) if source == id => {
                path
            }
            _ => return Err(Error::Binding),
        };
        if path != PATH || !snapshot.verified_local {
            return Err(Error::Path);
        }
        if snapshot.allowed != Some(snapshot.key)
            || snapshot.key.capability != "file.read"
            || snapshot.key.scope != PATH
        {
            return Err(Error::Denied);
        }
        if bytes.len().max(snapshot.pinned.len()) > snapshot.byte_limit {
            return Err(Error::TooLarge);
        }
        if bytes.len() < snapshot.pinned.len() {
            return Err(Error::Partial);
        }
        if bytes != snapshot.pinned {
            return Err(Error::Changed);
        }
        check(deadline, control)?;
        Ok(Prepared {
            run: self,
            #[cfg(target_os = "linux")]
            held: snapshot.held,
            node: node_id.clone(),
            output: output.clone(),
            bytes,
            deadline,
            control,
        })
    }
}

// Lab-only final leaf check in a stable scratch parent. Compare the open
// descriptor (still held) with a non-following lookup. Never reopen the name.
#[cfg(target_os = "linux")]
fn check_leaf(file: &std::fs::File, leaf: &std::path::Path) -> Result<(), Error> {
    use std::os::unix::fs::MetadataExt;
    let named = std::fs::symlink_metadata(leaf).map_err(|_| Error::Path)?;
    let held = file.metadata().map_err(|_| Error::Path)?;
    if !named.is_file() || !held.is_file() || (named.dev(), named.ino()) != (held.dev(), held.ino())
    {
        return Err(Error::Path);
    }
    Ok(())
}

impl Prepared<'_> {
    fn dispatch(self) -> Result<(), Error> {
        let poll = || check(self.deadline, self.control);
        // Final latch read orders admission. The parser polls the same budget.
        poll()?;
        #[cfg(target_os = "linux")]
        if let Some((file, leaf)) = self.held {
            use std::os::unix::fs::FileExt;
            check_leaf(file, leaf)?;
            let mut observed = vec![0; self.bytes.len() + 1];
            poll()?;
            let n = file
                .read_at(&mut observed, 0)
                .map_err(|e| Error::Io(e.kind()))?;
            if n < self.bytes.len() {
                return Err(Error::Partial);
            }
            if &observed[..n] != self.bytes {
                return Err(Error::Changed);
            }
            check_leaf(file, leaf)?;
        }
        let parsed = read::execute_v1(self.bytes, || {
            poll().map_err(|_| io::Error::from(io::ErrorKind::Interrupted))
        });
        // Both stop and cancellation are latched, and expiration is monotonic.
        poll()?;
        match parsed {
            Ok(Ok(table)) => {
                // B03 has already validated header uniqueness, widths and UTF-8.
                // No result is exposed on rejection or interruption.
                #[cfg(target_os = "linux")]
                if let Some((file, leaf)) = self.held {
                    check_leaf(file, leaf)?;
                }
                poll()?;
                self.run.bound = Some((self.node, self.output, table));
                Ok(())
            }
            Ok(Err(rejected)) => {
                let issue = match rejected {
                    Rejected::Header(issue) => issue,
                    Rejected::Records { records, .. } => records
                        .into_iter()
                        .find_map(Result::err)
                        .ok_or(Error::Binding)?,
                };
                let (line, reason) = issue.location();
                Err(Error::Csv(line, reason))
            }
            Err(e) if e.kind() == io::ErrorKind::InvalidData => Err(Error::Encoding),
            Err(e) => Err(Error::Io(e.kind())),
        }
    }
}
