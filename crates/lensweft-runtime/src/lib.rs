//! Bounded Text adapters, draft simulation and scoped file reads.
//! Only the trusted host supplies grants, opened files and snapshots.
//! Workflow strings never open a file.
pub mod csv;
pub mod debugger_observation;
pub mod file_encoding;
pub mod file_grants;
pub mod file_write_plan;
pub mod folder;
pub mod limits;
pub mod live_observation;
mod local;
pub mod observation_handoff;
pub mod portable_business;
pub mod portable_date;
pub mod portable_format;
pub mod portable_input;
pub mod portable_regex;
pub mod portable_text;
pub mod portable_text_case;
pub mod run_control;
pub mod runtime_v1;
pub mod simulation;
pub mod table_file;
pub mod table_intake;
pub mod terminal_history;
#[allow(dead_code, reason = "quarantined lab host, no production caller")]
pub(crate) mod text_run_session;
pub mod workbook;
pub use text_run_session::studio_evidence;

use lensweft_catalog::{resolve, Effect, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow, WorkflowDraft},
    Action, Id, Input, Node,
};
use lensweft_wait::{Deadline, WaitControl, WaitError};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::SystemTime,
};

pub const MAX_BYTES: usize = 4096;
const CHUNK: usize = 256;

/// Bytes read between two checks. Only files over the old limit, which only a
/// run can read, are read in larger pieces.
fn chunk(len: usize) -> usize {
    if len > MAX_BYTES {
        64 * 1024
    } else {
        CHUNK
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    Denied,
    UnverifiedPath,
    Changed,
    TooLarge,
    /// The file has more than a run may read, with both numbers.
    OverLimit(limits::Excess),
    InvalidBinding,
    Unsupported,
    InvalidUtf8,
    /// Invalid input at this zero-based offset in the on-disk bytes.
    InvalidEncoding {
        byte: usize,
    },
    /// The selected encoding and the file’s byte-order mark disagree.
    EncodingMark,
    InvalidCsv,
    /// A CSV row with another number of cells than the first one. The line is
    /// the one where the row begins, from 1.
    CsvRow {
        line: usize,
        cells: usize,
        expected: usize,
    },
    /// The name of this CSV column, from 1, is empty or the same as an earlier
    /// one.
    CsvColumnName {
        column: usize,
    },
    /// The current split has one column and another separator fits the sample.
    CsvDelimiter(csv::Delimiter),
    /// Not an .xlsx or .xls workbook that can be read, or one with a password.
    InvalidWorkbook,
    /// An .xlsx workbook with XML in places where Excel writes none. How it was
    /// meant cannot be known.
    UnknownStructure,
    /// The workbook has no sheet with this name.
    MissingSheet,
    /// The first row of the range does not name every column once.
    InvalidHeader,
    Occupied,
    /// The path is not inside the folder that was granted.
    OutsideFolder,
    /// Another program has the file open and does not let others read it.
    InUse,
    /// A file in the folder has a name that is not valid text.
    InvalidName,
    Wait(WaitError),
}

/// Supplied independently by the host from the approved published revision.
/// Never deserialize this from a workflow or grant on the basis of a path.
#[derive(PartialEq, Eq)]
pub struct GrantKey {
    pub revision_hash: [u8; 32],
    pub profile_id: String,
    pub capability: String,
    pub scope: String,
    pub resource_digest: [u8; 32],
}

/// A trusted host's pre-opened file and expected immutable resource. Pinning
/// verifies the name and identity but does not read or authorize the content.
pub struct PinnedFile {
    file: File,
    scope: String,
    stamp: local::Stamp,
    source_len: usize,
    bytes: Box<[u8]>,
}

/// A verified open file, held across the user's snapshot prompt. Selecting
/// a name does not authorize reading. No content has been read at this point.
pub struct SelectedFile {
    file: File,
    scope: String,
    stamp: local::Stamp,
    len: usize,
    /// What bounds `capture`. A file held inside a granted folder has none and
    /// is only read under the checks of its run.
    own: Option<(Arc<WaitControl>, Deadline)>,
}

/// A live choice made by the trusted host, scoped to the exact file it held.
#[derive(Clone)]
pub struct RememberedFile {
    #[cfg(not(windows))]
    held: Arc<SelectedFile>,
    #[cfg(windows)]
    scope: String,
    #[cfg(windows)]
    stamp: local::Stamp,
    #[cfg(windows)]
    len: usize,
}

impl RememberedFile {
    pub fn scope(&self) -> &str {
        #[cfg(not(windows))]
        {
            self.held.scope()
        }
        #[cfg(windows)]
        {
            &self.scope
        }
    }

    /// Recover the choice under a fresh budget, without opening it for content.
    pub fn reopen(
        &self,
        control: Arc<WaitControl>,
        deadline: Deadline,
    ) -> Result<SelectedFile, ReadError> {
        let check = || check_budget(&control, deadline);
        #[cfg(not(windows))]
        {
            self.held.modified(&check)?;
            self.held.share()
        }
        #[cfg(windows)]
        {
            let held = SelectedFile::hold_up_to(
                self.scope.clone(),
                self.len as u64,
                Arc::clone(&control),
                deadline,
            )?;
            if held.len != self.len || held.stamp != self.stamp {
                return Err(ReadError::Changed);
            }
            local::verify_rememberable(&held.file, &held.stamp, &check)?;
            Ok(held)
        }
    }
}

fn check_budget(control: &WaitControl, deadline: Deadline) -> Result<(), ReadError> {
    control.check().map_err(ReadError::Wait)?;
    if deadline.remaining().is_zero() {
        return Err(ReadError::Wait(WaitError::TimedOut));
    }
    Ok(())
}

impl SelectedFile {
    /// Only use the trusted picker's result, never workflow data.
    pub fn hold(
        scope: String,
        control: Arc<WaitControl>,
        deadline: Deadline,
    ) -> Result<Self, ReadError> {
        Self::hold_up_to(scope, MAX_BYTES as u64, control, deadline).map_err(|error| match error {
            ReadError::OverLimit(_) => ReadError::TooLarge,
            error => error,
        })
    }

    /// `hold` for a step that reads files up to another size, or only their
    /// name, size and time.
    pub fn hold_up_to(
        scope: String,
        limit: u64,
        control: Arc<WaitControl>,
        deadline: Deadline,
    ) -> Result<Self, ReadError> {
        let check = || check_budget(&control, deadline);
        check()?;
        let file = local::acquire(&scope, &check);
        check()?;
        let held = Self::held(file?, scope, limit, &check)?;
        Ok(Self {
            own: Some((control, deadline)),
            ..held
        })
    }

    pub(crate) fn held(
        file: File,
        scope: String,
        limit: u64,
        check: &Check<'_>,
    ) -> Result<Self, ReadError> {
        let meta = file.metadata();
        check()?;
        let len = meta.map_err(|_| ReadError::UnverifiedPath)?.len();
        if len > limit {
            return Err(ReadError::OverLimit(limits::Excess {
                what: limits::Quantity::FileBytes,
                found: len,
                limit,
            }));
        }
        let len = usize::try_from(len).map_err(|_| ReadError::TooLarge)?;
        let stamp = local::verify_selection(&file, &scope, len, check);
        check()?;
        Ok(Self {
            file,
            scope,
            stamp: stamp?,
            len,
            own: None,
        })
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }
    pub fn size(&self) -> usize {
        self.len
    }

    /// Keep only what is needed to recognize this selection in the open workflow.
    /// On Windows the metadata handle drops here so other apps can replace the file.
    pub fn remember(self) -> Option<RememberedFile> {
        #[cfg(not(windows))]
        {
            Some(RememberedFile {
                held: Arc::new(self),
            })
        }
        #[cfg(windows)]
        {
            let (control, deadline) = self.own.as_ref()?;
            local::verify_rememberable(&self.file, &self.stamp, &|| {
                check_budget(control, *deadline)
            })
            .ok()?;
            Some(RememberedFile {
                scope: self.scope,
                stamp: self.stamp,
                len: self.len,
            })
        }
    }

    /// The same open file for another step that asks for the same path. The
    /// name is not looked up again, so both steps hold one identity.
    pub fn share(&self) -> Result<Self, ReadError> {
        Ok(Self {
            file: self
                .file
                .try_clone()
                .map_err(|_| ReadError::UnverifiedPath)?,
            scope: self.scope.clone(),
            stamp: self.stamp.clone(),
            len: self.len,
            own: self.own.clone(),
        })
    }

    /// When the file was last changed, if it is still exactly the held one.
    pub(crate) fn modified(&self, check: &Check<'_>) -> Result<SystemTime, ReadError> {
        self.verify(check)?;
        Ok(self.stamp.modified)
    }

    fn verify(&self, check: &Check<'_>) -> Result<(), ReadError> {
        check()?;
        let now = local::verify_selection(&self.file, &self.scope, self.len, check);
        check()?;
        if now? != self.stamp {
            return Err(ReadError::Changed);
        }
        Ok(())
    }

    /// Consume this exact selection only after independent snapshot consent.
    pub fn capture(self) -> Result<PinnedFile, ReadError> {
        let own = self.own.clone();
        self.capture_with(&|| match &own {
            Some((control, deadline)) => check_budget(control, *deadline),
            None => Ok(()),
        })
    }

    /// Inspect the bytes of an explicitly held selection under its read budget.
    /// The returned observation is usable only if the selection still matches.
    pub fn inspect<T>(self, read: impl FnOnce(&[u8]) -> T) -> Result<T, ReadError> {
        let (control, deadline) = self.own.clone().ok_or(ReadError::Denied)?;
        let check = || check_budget(&control, deadline);
        let pinned = self.capture_with(&check)?;
        let seen = read(&pinned.bytes);
        pinned.compare(&check)?;
        Ok(seen)
    }

    /// Capture under the checks of the run that reads the file, which starts
    /// after the user made the selection.
    pub(crate) fn capture_with(self, check: &Check<'_>) -> Result<PinnedFile, ReadError> {
        self.capture_prefix(usize::MAX, check)
    }

    // Only the trusted preview uses a short snapshot. Run grants always capture
    // the whole file. Both paths verify the same handle, length, name and stamp.
    fn capture_prefix(self, limit: usize, check: &Check<'_>) -> Result<PinnedFile, ReadError> {
        let Self {
            file,
            scope,
            stamp,
            len,
            ..
        } = self;
        check()?;
        let mut pinned = PinnedFile {
            file,
            scope,
            stamp,
            source_len: len,
            bytes: vec![0; len.min(limit)].into_boxed_slice(),
        };
        check()?;
        let current = local::verify_selection(&pinned.file, &pinned.scope, len, check);
        check()?;
        if current? != pinned.stamp {
            return Err(ReadError::Changed);
        }
        #[cfg(any(windows, target_os = "linux"))]
        {
            let opened = local::open_content(&pinned.file);
            check()?;
            pinned.file = opened?;
            pinned.verify(check)?;
        }
        let size = chunk(len);
        for (index, chunk) in pinned.bytes.chunks_mut(size).enumerate() {
            check()?;
            let n = local::read(&pinned.file, chunk, (index * size) as u64);
            check()?;
            if n? != chunk.len() {
                return Err(ReadError::Changed);
            }
        }
        pinned.compare(check)?;
        Ok(pinned)
    }
}

impl PinnedFile {
    pub fn new(file: File, scope: String, expected: &[u8]) -> Result<Self, ReadError> {
        if expected.len() > MAX_BYTES {
            return Err(ReadError::TooLarge);
        }
        let stamp = local::verify(&file, &scope, expected.len(), &|| Ok(()))?;
        Ok(Self {
            file,
            scope,
            stamp,
            source_len: expected.len(),
            bytes: expected.into(),
        })
    }

    /// Whether these are the bytes that were captured, and all of them.
    pub fn holds(&self, bytes: &[u8]) -> bool {
        self.source_len == bytes.len() && *self.bytes == *bytes
    }

    pub fn resource_digest(&self) -> [u8; 32] {
        self.digest(&|| Ok(())).expect("nothing ends this")
    }

    fn digest(&self, check: &Check<'_>) -> Result<[u8; 32], ReadError> {
        let mut hash = Sha256::new();
        hash.update(b"lensweft/file.read/v1\0");
        hash.update(self.stamp.identity);
        hash.update(self.stamp.change.0.to_le_bytes());
        hash.update(self.stamp.change.1.to_le_bytes());
        hash.update((self.bytes.len() as u64).to_le_bytes());
        for chunk in self.bytes.chunks(chunk(self.bytes.len())) {
            check()?;
            hash.update(chunk);
        }
        Ok(hash.finalize().into())
    }

    fn verify(&self, check: &Check<'_>) -> Result<(), ReadError> {
        check()?;
        let stamp = local::verify(&self.file, &self.scope, self.source_len, check);
        check()?;
        if stamp? != self.stamp {
            return Err(ReadError::Changed);
        }
        Ok(())
    }

    fn compare(&self, check: &dyn Fn() -> Result<(), ReadError>) -> Result<(), ReadError> {
        check()?;
        self.verify(check)?;
        let mut buf = vec![0; chunk(self.bytes.len())];
        let mut offset = 0;
        while offset < self.bytes.len() {
            check()?;
            let size = buf.len().min(self.bytes.len() - offset);
            let n = local::read(&self.file, &mut buf[..size], offset as u64);
            check()?;
            let n = n?;
            if n != size || buf[..n] != self.bytes[offset..offset + n] {
                return Err(ReadError::Changed);
            }
            offset += n;
        }
        check()?;
        // A prefix ends before its file does, so look behind the whole file.
        let extra = local::read(&self.file, &mut buf[..1], self.source_len as u64);
        check()?;
        if extra? != 0 {
            return Err(ReadError::Changed);
        }
        self.verify(check)?;
        check()
    }
}

/// Revocable host authority. The approved key and the resource are inseparable.
/// No serialization, path-based fallback, or implicit approval.
pub struct ReadGrant {
    key: GrantKey,
    resource: PinnedFile,
    revoked: AtomicBool,
}

impl ReadGrant {
    pub fn from_authority(key: GrantKey, resource: PinnedFile) -> Result<Self, ReadError> {
        if key.capability != "file.read"
            || key.profile_id.trim().is_empty()
            || key.scope != resource.scope
            || key.resource_digest != resource.resource_digest()
        {
            return Err(ReadError::Denied);
        }
        Ok(Self {
            key,
            resource,
            revoked: AtomicBool::new(false),
        })
    }

    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }
}

pub struct ReadRequest<'a> {
    pub workflow: &'a [u8],
    pub profile_id: &'a str,
    pub path_input: Option<(&'a Id, &'a Input)>,
    pub grant: Option<&'a ReadGrant>,
    pub deadline: Deadline,
    pub control: &'a WaitControl,
}

#[derive(PartialEq, Eq)]
pub struct Bound<T> {
    pub node_id: Id,
    pub destination: Id,
    pub value: T,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Checksum,
    ReadText,
    Csv,
}

struct Plan {
    operation: Operation,
    output_type: FieldType,
    node_id: Id,
    destination: Id,
}

impl ReadRequest<'_> {
    fn cap_deadline(&mut self) -> Result<(), ReadError> {
        // All three descriptors have a 30 s seed. Clip once, never extend
        // an earlier host deadline or reset the budget between phases.
        let cap = Deadline::after(std::time::Duration::from_secs(30))
            .map_err(|_| ReadError::Wait(WaitError::TimedOut))?;
        if self.deadline.expires_at() > cap.expires_at() {
            self.deadline = cap;
        }
        Ok(())
    }

    fn check(&self) -> Result<(), ReadError> {
        check_budget(self.control, self.deadline)?;
        if self.grant.is_none_or(|g| g.revoked.load(Ordering::Acquire)) {
            return Err(ReadError::Denied);
        }
        Ok(())
    }

    fn plan(&self, grant: &ReadGrant) -> Result<Plan, ReadError> {
        if grant.key.profile_id != self.profile_id
            || self.workflow.len() > lensweft_editor::workflow::MAX_WORKFLOW_BYTES
        {
            return Err(ReadError::Denied);
        }
        let draft = checked_workflow(self.workflow, grant.key.revision_hash, &|| self.check())?;
        let [Node::Action {
            id,
            action: step @ Action::Catalog(node),
        }] = draft.editor().document().body()
        else {
            return Err(ReadError::Unsupported);
        };
        let entry = resolve(step.id(), Some(step.version())).map_err(|_| ReadError::Unsupported)?;
        let Kind::Action(action) = &entry.kind else {
            return Err(ReadError::Unsupported);
        };
        if action.effect != Effect::Read || action.capabilities != ["file.read"] {
            return Err(ReadError::Denied);
        }
        let bindings = node.bindings();
        let inputs = &bindings.inputs;
        let path = match (inputs.get("path"), self.path_input) {
            (Some(Input::FilePath(path)), None) => path,
            (Some(Input::Variable(id)), Some((source, Input::FilePath(path)))) if id == source => {
                path
            }
            _ => return Err(ReadError::InvalidBinding),
        };
        if path != &grant.key.scope {
            return Err(ReadError::Denied);
        }
        // The editor already validated the descriptor, field modes, scopes and IDs.
        let literal =
            |key: &str, value: &str| matches!(inputs.get(key),Some(Input::Text(s)) if s==value);
        let (operation, output, ty) = match (entry.id, action.version) {
            ("file.checksum", 1) if inputs.len() == 1 => {
                (Operation::Checksum, "sha256", FieldType::Text)
            }
            ("file.read_text", 1) if inputs.len() == 2 && literal("encoding", "utf-8") => {
                (Operation::ReadText, "text", FieldType::Text)
            }
            ("csv.read", 1)
                if inputs.len() == 3
                    && literal("encoding", "utf-8")
                    && literal("delimiter", ",") =>
            {
                (Operation::Csv, "table", FieldType::DataTable)
            }
            _ => return Err(ReadError::Unsupported),
        };
        if bindings.outputs.len() != 1
            || !action
                .fields
                .iter()
                .any(|f| f.key == output && f.role == Role::Output && f.ty == ty && f.required)
        {
            return Err(ReadError::InvalidBinding);
        }
        let destination = bindings
            .outputs
            .get(output)
            .ok_or(ReadError::InvalidBinding)?;
        Ok(Plan {
            operation,
            output_type: ty,
            node_id: id.clone(),
            destination: destination.clone(),
        })
    }
}

type Check<'a> = dyn Fn() -> Result<(), ReadError> + 'a;

fn checksum(bytes: &[u8], check: &Check<'_>) -> Result<String, ReadError> {
    let mut hash = Sha256::new();
    for chunk in bytes.chunks(CHUNK) {
        check()?;
        hash.update(chunk);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn checked_workflow(
    wire: &[u8],
    revision_hash: [u8; 32],
    check: &Check<'_>,
) -> Result<WorkflowDraft, ReadError> {
    let mut hash = Sha256::new();
    for part in wire.chunks(16384) {
        check()?;
        hash.update(part);
    }
    let digest: [u8; 32] = hash.finalize().into();
    // Recheck the original action budget and grant between phases, including
    // on failure. The shared decoder itself is not preemptible.
    check()?;
    if digest != revision_hash {
        return Err(ReadError::Denied);
    }
    let decoded = decode(wire);
    check()?;
    let Ok(OpenedWorkflow::Editable(draft)) = decoded else {
        return Err(ReadError::InvalidBinding);
    };
    Ok(draft)
}

fn execute<T>(
    mut request: ReadRequest<'_>,
    slot: &mut Option<Bound<T>>,
    output_type: FieldType,
    process: impl FnOnce(Operation, &[u8], &Check<'_>) -> Result<T, ReadError>,
) -> Result<(), ReadError> {
    request.cap_deadline()?;
    let check = || request.check();
    check()?;
    if slot.is_some() {
        return Err(ReadError::Occupied);
    }
    let grant = request.grant.ok_or(ReadError::Denied)?;
    let plan = request.plan(grant)?;
    if output_type != plan.output_type {
        return Err(ReadError::Unsupported);
    }
    grant.resource.compare(&check)?;
    let result = process(plan.operation, &grant.resource.bytes, &check);
    check()?;
    let value = result?;
    // Revalidate the held resource even if the parser ran for a long time.
    grant.resource.compare(&check)?;
    // The final latch check in compare admits assignment to this exclusively
    // borrowed slot. No fallible operation or callback follows the check.
    *slot = Some(Bound {
        node_id: plan.node_id,
        destination: plan.destination,
        value,
    });
    Ok(())
}

/// Execute exactly file.checksum@1 or file.read_text@1 into a Text slot.
pub fn execute_text(
    request: ReadRequest<'_>,
    slot: &mut Option<Bound<String>>,
) -> Result<(), ReadError> {
    execute(
        request,
        slot,
        FieldType::Text,
        |operation, bytes, check| match operation {
            Operation::Checksum => checksum(bytes, check),
            Operation::ReadText => std::str::from_utf8(bytes)
                .map(str::to_owned)
                .map_err(|_| ReadError::InvalidUtf8),
            Operation::Csv => Err(ReadError::Unsupported),
        },
    )
}

/// CSV adapter seam. The trusted parser must return an owned validated DataTable,
/// poll the supplied check and never publish or retain partial rows.
pub fn execute_csv<T>(
    request: ReadRequest<'_>,
    slot: &mut Option<Bound<T>>,
    parse: impl FnOnce(&[u8], &dyn Fn() -> Result<(), ReadError>) -> Result<T, ReadError>,
) -> Result<(), ReadError> {
    execute(request, slot, FieldType::DataTable, |_, bytes, check| {
        parse(bytes, check)
    })
}

#[cfg(test)]
mod revision_checks {
    use super::*;
    use lensweft_wait::StopSignal;
    use std::cell::Cell;

    #[test]
    fn final_digest_check_precedes_mismatch_and_does_not_enter_decode() {
        let wire = b"not a workflow";
        let wrong = Sha256::digest(b"other revision").into();
        let stop = StopSignal::default();
        let control = stop.control();
        let calls = Cell::new(0);
        let result = checked_workflow(wire, wrong, &|| {
            calls.set(calls.get() + 1);
            if calls.get() == 2 {
                control.cancel();
                stop.stop();
            }
            control.check().map_err(ReadError::Wait)
        });
        assert_eq!(result.err(), Some(ReadError::Wait(WaitError::Stopped)));
        assert_eq!(calls.get(), 2);

        calls.set(0);
        let denied = checked_workflow(wire, wrong, &|| {
            calls.set(calls.get() + 1);
            Ok(())
        });
        assert_eq!(denied.err(), Some(ReadError::Denied));
        assert_eq!(calls.get(), 2);
    }

    #[test]
    fn post_decode_interrupt_wins_on_both_valid_and_invalid_bytes() {
        let valid: &[u8] = include_bytes!("../examples/text/trim.lwflow");
        for wire in [valid, b"not a workflow"] {
            let digest = Sha256::digest(wire).into();
            for reason in [WaitError::Cancelled, WaitError::TimedOut] {
                let polls = Cell::new(0);
                let result = checked_workflow(wire, digest, &|| {
                    polls.set(polls.get() + 1);
                    if polls.get() == 3 {
                        return Err(ReadError::Wait(reason));
                    }
                    Ok(())
                });
                assert_eq!(result.err(), Some(ReadError::Wait(reason)));
                assert_eq!(polls.get(), 3);
            }
            let result = checked_workflow(wire, digest, &|| Ok(()));
            if wire == valid {
                assert!(result.is_ok());
            } else {
                assert_eq!(result.err(), Some(ReadError::InvalidBinding));
            }
        }
    }
}
