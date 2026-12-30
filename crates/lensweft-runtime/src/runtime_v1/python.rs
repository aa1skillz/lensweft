//! Full-user-rights Python. Nothing in a document is a grant.
use super::{
    Failure, Host, Id, Node, Request, RunKey, RunReport, StepUpdate, WorkflowDocument, MAX_NODES,
};
use lensweft_editor::{
    script::{script_step_for, ScriptSetting, PYTHON_STEP},
    Action,
};
use lensweft_script::{self as script, Data, Kind, Problem, Report, Script};
use std::{cell::Cell, path::PathBuf};

/// Show with every request for consent, including a test run.
pub const PYTHON_NOTICE_EN: &str = "Python runs with your permissions. It can read or change files, use the network and start other programs. Stop cannot undo what it has done. Run only code and environments you trust.";
pub const PYTHON_NOTICE_VI: &str = "Python chạy với quyền của bạn. Python có thể đọc hoặc sửa tệp, dùng mạng và mở chương trình khác. Dừng không thể hoàn tác những gì Python đã làm. Chỉ chạy mã và môi trường bạn tin cậy.";

#[derive(Clone, Eq)]
pub struct PythonInterpreter {
    pub path: PathBuf,
    /// Major, minor and patch of the selected CPython.
    pub version: [u8; 3],
    /// Volume and file identifier from the host's open handle.
    pub file_id: [u8; 24],
}

// Path equality normalizes separators and dot components. A confirmation
// covers the exact spelling displayed by the host.
impl PartialEq for PythonInterpreter {
    fn eq(&self, other: &Self) -> bool {
        self.path.as_os_str() == other.path.as_os_str()
            && self.version == other.version
            && self.file_id == other.file_id
    }
}

impl PythonInterpreter {
    fn valid(&self) -> bool {
        self.path.is_absolute()
            && self.version[0] == 3
            && self.version[1] >= 11
            && self.file_id[8..] != [0; 16]
    }
}

/// Fixed runner limits. The step's own time limit is in ScriptSetting::seconds.
#[derive(Clone, Copy, Eq, PartialEq)]
pub struct PythonLimits {
    pub job_bytes: usize,
    pub data_bytes: usize,
    pub code_bytes: usize,
    pub log_lines: usize,
    pub log_chars: usize,
}

impl PythonLimits {
    const RUNNER: Self = Self {
        job_bytes: script::python::MAX_JOB_BYTES,
        data_bytes: script::MAX_DATA_BYTES,
        code_bytes: script::MAX_CODE_BYTES,
        log_lines: script::MAX_LOGS,
        log_chars: script::MAX_LOG_CHARS,
    };
}

/// Local disclosure only. Contains source. Do not persist or log this list.
#[derive(Clone, Eq, PartialEq)]
pub struct PythonNeed {
    pub may_run: bool,
    pub calls: Vec<Id>,
    pub node: Id,
    pub interpreter: PythonInterpreter,
    pub setting: ScriptSetting,
    pub limits: PythonLimits,
}

impl PythonNeed {
    pub fn sends_data(&self) -> bool {
        !self.setting.inputs.is_empty()
    }
}

/// The mode and target are part of the grant even if two cuts have identical needs.
#[derive(Clone, Eq, PartialEq)]
pub enum PythonMode {
    Whole,
    UpTo(Id),
    Try(Id),
}

impl PythonMode {
    fn project(&self, whole: &WorkflowDocument) -> Result<Option<WorkflowDocument>, Failure> {
        match self {
            Self::Whole => Ok(None),
            Self::UpTo(id) => whole.up_to(id).map(Some).ok_or(Failure::StaleRevision),
            Self::Try(id) => whole
                .action_only(id)
                .map(Some)
                .ok_or(Failure::StaleRevision),
        }
    }

    pub fn needs(
        &self,
        whole: &WorkflowDocument,
        interpreter: &PythonInterpreter,
    ) -> Result<Vec<PythonNeed>, Failure> {
        let projection = self.project(whole)?;
        python_needs(projection.as_ref().unwrap_or(whole), interpreter)
    }
}

/// Fixed examples for a single staged action. Both disclosure and dispatch use these values.
pub fn python_examples(setting: &ScriptSetting) -> Result<Vec<(String, Data)>, Failure> {
    use lensweft_editor::Scalar;
    setting
        .inputs
        .iter()
        .map(|input| {
            let data = match input.ty {
                Scalar::Text => Data::Text("Sample".into()),
                Scalar::Integer => Data::Whole(1),
                Scalar::Boolean => Data::YesNo(true),
                Scalar::Date => Data::Date("2027-01-01".into()),
                Scalar::List => Data::List(vec!["Sample".into()]),
                Scalar::Json => Data::Json("{}".into()),
                Scalar::DataTable => Data::Table(script::Table {
                    columns: vec!["value".into()],
                    rows: vec![vec![script::Cell::Text("Sample".into())]],
                }),
                _ => return Err(Failure::InvalidBinding),
            };
            Ok((input.name.clone(), data))
        })
        .collect()
}

/// Walk both arms and expand each call separately. No probing or process start.
pub fn python_needs(
    document: &WorkflowDocument,
    interpreter: &PythonInterpreter,
) -> Result<Vec<PythonNeed>, Failure> {
    if !interpreter.valid() {
        return Err(Failure::NoScripts);
    }
    let mut needs = Needs {
        document,
        interpreter,
        calls: vec![],
        count: 0,
        found: vec![],
    };
    needs.nodes(document.body(), false)?;
    Ok(needs.found)
}

struct Needs<'a> {
    document: &'a WorkflowDocument,
    interpreter: &'a PythonInterpreter,
    calls: Vec<Id>,
    count: usize,
    found: Vec<PythonNeed>,
}

impl Needs<'_> {
    fn nodes(&mut self, nodes: &[Node], may_run: bool) -> Result<(), Failure> {
        for node in nodes {
            self.count += 1;
            if self.count > MAX_NODES {
                return Err(Failure::Limit);
            }
            match node {
                Node::Action {
                    id,
                    action: action @ Action::Catalog(step),
                } if super::needs_python(action.id(), action.version()) => {
                    self.found.push(PythonNeed {
                        may_run,
                        node: id.clone(),
                        calls: self.calls.clone(),
                        interpreter: self.interpreter.clone(),
                        limits: PythonLimits::RUNNER,
                        setting: script_step_for(PYTHON_STEP, step.bindings())
                            .ok_or(Failure::InvalidBinding)?,
                    });
                }
                Node::Call { id, subflow, .. } => {
                    let called = self
                        .document
                        .subflow(subflow)
                        .ok_or(Failure::InvalidWorkflow)?;
                    self.calls.push(id.clone());
                    self.nodes(called.document.body(), may_run)?;
                    self.calls.pop();
                }
                node => {
                    for (_, arm) in node.arms() {
                        self.nodes(arm, true)?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// Construct only on explicit agreement to the displayed run, needs and warning.
/// Consumed by one run. It cannot be cloned, saved, or supplied to a preview.
pub struct ConfirmedPython {
    mode: PythonMode,
    run: RunKey,
    needs: Vec<PythonNeed>,
}

impl ConfirmedPython {
    pub fn after_consent(run: RunKey, needs: Vec<PythonNeed>) -> Self {
        Self::for_mode(run, PythonMode::Whole, needs)
    }

    pub fn for_mode(run: RunKey, mode: PythonMode, needs: Vec<PythonNeed>) -> Self {
        Self { run, mode, needs }
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum PythonFailure {
    Refused,
    /// Selection or launch found pyvenv.cfg.
    VirtualEnvironment,
    /// The chosen item redirects to a Python installation.
    Shortcut,
    /// The process tree could not be verified or no valid reply was received.
    /// Reconcile the effects independently before deciding what to do next.
    Uncertain,
}

impl From<script::python::StartupError> for PythonFailure {
    fn from(error: script::python::StartupError) -> Self {
        use script::python::StartupError;
        match error {
            StartupError::VirtualEnvironment => Self::VirtualEnvironment,
            StartupError::Shortcut => Self::Shortcut,
            StartupError::Unverified => Self::Refused,
        }
    }
}

/// Only constructed after rechecking the grant at dispatch.
#[non_exhaustive]
pub struct PythonDispatch<'a> {
    pub interpreter: &'a PythonInterpreter,
    pub script: &'a Script,
    pub calls: &'a [Id],
    pub node: &'a Id,
    pub run: &'a RunKey,
}

/// Trusted by the runtime. Keep the selected executable pinned from selection
/// through dispatch. Never search by name or probe by running a process.
/// Reserve TimeLimit for pre-resume expiry. After resume, report a lost or
/// invalid reply as Uncertain or Broken. An explicit Stop with verified
/// cleanup remains Stopped, even after resume. It cannot undo external effects.
pub trait PythonHost {
    fn interpreter(&self) -> &PythonInterpreter;
    fn execute(
        &self,
        request: PythonDispatch<'_>,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Report, PythonFailure>;
}

pub struct PythonPart {
    pub reached: bool,
    pub rounds: Vec<(Id, usize)>,
}

pub struct PythonRun {
    /// Present only for Run up to, just as in PartialRun.
    pub part: Option<PythonPart>,
    pub report: RunReport,
    /// A refusal or uncertain end is terminal, even inside a Try. Ordinary
    /// script errors use the same report and Results as JavaScript.
    pub failure: Option<PythonFailure>,
}

/// A whole run with the same waiting rules as run_with_waits. Keep Host's
/// ordinary entry points closed to Python, including preview and Check.
pub fn run_with_python(
    request: Request<'_>,
    host: Host<'_>,
    consent: ConfirmedPython,
    python: &dyn PythonHost,
    deliver: &dyn Fn(StepUpdate),
) -> PythonRun {
    run_python(request, host, PythonMode::Whole, consent, python, deliver)
}

pub fn run_python(
    request: Request<'_>,
    host: Host<'_>,
    mode: PythonMode,
    consent: ConfirmedPython,
    python: &dyn PythonHost,
    deliver: &dyn Fn(StepUpdate),
) -> PythonRun {
    let session = Session {
        mode,
        consent,
        python,
        failure: Cell::new(None),
    };
    let mut around = Vec::new();
    let mut extent = match &session.mode {
        PythonMode::Whole => super::Extent::Whole { waits: true },
        PythonMode::UpTo(id) | PythonMode::Try(id) => super::Extent::UpTo(id, &mut around),
    };
    let report = super::run_session(request, host, Some(deliver), &mut extent, Some(&session));
    let (report, part) = if let PythonMode::UpTo(id) = &session.mode {
        let partial = super::PartialRun::new(report, id, &around);
        (
            partial.report,
            Some(PythonPart {
                reached: partial.reached,
                rounds: partial.rounds,
            }),
        )
    } else {
        (report, None)
    };
    PythonRun {
        part,
        report,
        failure: session.failure.get(),
    }
}

pub(super) struct Session<'a> {
    mode: PythonMode,
    consent: ConfirmedPython,
    python: &'a dyn PythonHost,
    failure: Cell<Option<PythonFailure>>,
}

impl Session<'_> {
    pub(super) fn trial(&self) -> bool {
        matches!(self.mode, PythonMode::Try(_))
    }

    pub(super) fn projection(
        &self,
        whole: &WorkflowDocument,
    ) -> Result<Option<WorkflowDocument>, Failure> {
        if self.mode != self.consent.mode {
            self.failure.set(Some(PythonFailure::Refused));
            return Err(Failure::NoScripts);
        }
        self.mode
            .project(whole)
            .inspect_err(|_| self.failure.set(Some(PythonFailure::Refused)))
    }

    pub(super) fn check(
        &self,
        run: &RunKey,
        document: &WorkflowDocument,
        rejected: &mut Option<Id>,
    ) -> Result<(), Failure> {
        let actual = python_needs(document, self.python.interpreter()).inspect_err(|_| {
            self.failure.set(Some(PythonFailure::Refused));
        })?;
        if self.consent.run != *run || actual.is_empty() || self.consent.needs != actual {
            *rejected = actual
                .iter()
                .enumerate()
                .find(|(i, n)| self.consent.needs.get(*i) != Some(*n))
                .map(|(_, n)| n)
                .or_else(|| actual.first())
                .map(|n| n.node.clone());
            self.failure.set(Some(PythonFailure::Refused));
            return Err(Failure::NoScripts);
        }
        Ok(())
    }

    pub(super) fn execute(
        &self,
        calls: &[Id],
        node: &Id,
        setting: &ScriptSetting,
        script: &Script,
        budget: &super::Budget<'_>,
    ) -> Result<Report, Failure> {
        let need = self.consent.needs.iter().find(|n| {
            n.calls == calls
                && n.node == *node
                && n.limits == PythonLimits::RUNNER
                && n.setting == *setting
                && n.interpreter == *self.python.interpreter()
        });
        let began = std::time::Instant::now();
        let result = need.ok_or(PythonFailure::Refused).and_then(|n| {
            self.python.execute(
                PythonDispatch {
                    interpreter: &n.interpreter,
                    script,
                    calls,
                    node,
                    run: &self.consent.run,
                },
                &|| budget.poll().is_err(),
            )
        });
        match result {
            Ok(report) if report.outcome == Err(Problem::CannotStart) => {
                self.fail(PythonFailure::Refused)
            }
            // TimeLimit is reserved for expiry before resume. After resume
            // a missing or late reply is Broken, including pipe overflow.
            Ok(report) if report.outcome == Err(Problem::TimeLimit) => Ok(report),
            Ok(report)
                if report.outcome == Err(Problem::Stopped)
                    && matches!(
                        budget.poll(),
                        Err(super::WaitError::Stopped | super::WaitError::Cancelled)
                    ) =>
            {
                Ok(report)
            }
            Ok(report)
                if matches!(report.outcome, Err(Problem::Broken | Problem::Stopped))
                    || report
                        .outcome
                        .as_ref()
                        .is_ok_and(|values| !complete(script, values))
                    || began.elapsed() >= script.time
                    || budget.deadline.remaining().is_zero() =>
            {
                self.fail(PythonFailure::Uncertain)
            }
            Ok(report) => Ok(report),
            Err(reason) => self.fail(reason),
        }
    }

    fn fail(&self, reason: PythonFailure) -> Result<Report, Failure> {
        self.failure.set(Some(reason));
        Err(match reason {
            PythonFailure::Refused
            | PythonFailure::VirtualEnvironment
            | PythonFailure::Shortcut => Failure::NoScripts,
            PythonFailure::Uncertain => Failure::Script,
        })
    }
}

// An incomplete or mistyped success from a host is a broken reply, even
// when the step is inside a Try. Check before any conversion or publication.
fn complete(script: &Script, values: &[Data]) -> bool {
    script.results.len() == values.len()
        && script
            .results
            .iter()
            .zip(values)
            .all(|((_, expected), value)| {
                matches!(
                    (expected, value),
                    (Kind::Text, Data::Text(_))
                        | (Kind::Whole, Data::Whole(_))
                        | (Kind::YesNo, Data::YesNo(_))
                        | (Kind::Date, Data::Date(_))
                        | (Kind::List, Data::List(_))
                        | (Kind::Table, Data::Table(_))
                        | (Kind::Json, Data::Json(_))
                )
            })
}

/// Windows selection held across the consent dialog and the run. The host
/// supplies the expected release from its local installation information.
/// Selection opens files only. The worker checks the release again.
#[cfg(windows)]
pub struct PinnedPython {
    interpreter: PythonInterpreter,
    // Deny rename/delete of any parent and writes/deletes of both images.
    _folder: crate::local::Folder,
    _image: std::fs::File,
    _library: std::fs::File,
}

#[cfg(windows)]
impl PinnedPython {
    /// Select on a background thread. No authority to start a process.
    pub fn select(
        path: PathBuf,
        version: [u8; 3],
        stopped: &dyn Fn() -> bool,
    ) -> Result<Self, PythonFailure> {
        use crate::{local, ReadError};
        let denied = PythonFailure::Refused;
        let check = || {
            if stopped() {
                Err(ReadError::Denied)
            } else {
                Ok(())
            }
        };
        let hold = |scope: &str| {
            let file = local::acquire(scope, &check).map_err(|_| denied)?;
            let image = local::open_content(&file).map_err(|_| denied)?;
            let len = image.metadata().map_err(|_| denied)?.len();
            let len = usize::try_from(len).map_err(|_| denied)?;
            let stamp = local::verify(&image, scope, len, &check).map_err(|_| denied)?;
            Ok::<_, PythonFailure>((image, stamp.identity))
        };
        check().map_err(|_| denied)?;
        // Diagnose virtual environments and shortcuts before acquiring a plain file.
        script::python::check_base(&path)?;
        let scope = path.to_str().ok_or(denied)?;
        let parent = path.parent().and_then(|p| p.to_str()).ok_or(denied)?;
        let folder = local::acquire_folder(parent, &check).map_err(|_| denied)?;
        let (image, file_id) = hold(scope)?;
        // Read the immutable import table again while the executable is held.
        let name = script::python::check_base(&path)?;
        let library_path = path.with_file_name(name);
        let (library, _) = hold(library_path.to_str().ok_or(denied)?)?;
        let interpreter = PythonInterpreter {
            path,
            version,
            file_id,
        };
        if !interpreter.valid() || stopped() {
            return Err(denied);
        }
        check().map_err(|_| denied)?;
        Ok(Self {
            interpreter,
            _folder: folder,
            _image: image,
            _library: library,
        })
    }
}

#[cfg(windows)]
impl PythonHost for PinnedPython {
    fn interpreter(&self) -> &PythonInterpreter {
        &self.interpreter
    }

    fn execute(
        &self,
        request: PythonDispatch<'_>,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Report, PythonFailure> {
        let expected = request.interpreter;
        if expected != &self.interpreter {
            return Err(PythonFailure::Refused);
        }
        lensweft_script::python::Runner::for_version(expected.path.clone(), expected.version)
            .with_file_id(expected.file_id)
            .run(request.script, stopped)
            .map_err(|error| match error {
                script::python::RunError::Refused(reason) => reason.into(),
                script::python::RunError::Uncertain => PythonFailure::Uncertain,
            })
    }
}
