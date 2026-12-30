//! A Try owns a fresh staged copy. The review, interpreter and execution
//! authority are the same as for Run. Only explicit Try reaches this path.
use super::*;
use lensweft_editor::workflow::WireSnapshot;
use lensweft_runtime::runtime_v1::{self, PythonFailure, PythonMode, PythonRun, RunKey, Terminal};
use lensweft_wait::{Deadline, StopSignal};
use sha2::{Digest, Sha256};
use std::sync::mpsc;

pub(super) struct ScriptStage {
    pub(super) snapshot: WireSnapshot,
    pub(super) step: (&'static str, u32),
    pub(super) slot: Option<InsertionSlot>,
    pub(super) node_id: Id,
    pub(super) bindings: Bindings,
    pub(super) variables: Vec<Variable>,
    pub(super) ids: Vec<Id>,
}

impl ScriptStage {
    pub(super) fn build(self) -> Option<(WorkflowDraft, Id, Vec<Id>, WireSnapshot)> {
        let bytes = self.snapshot.to_bytes().ok()?;
        let OpenedWorkflow::Editable(mut copy) = decode_for_run(&bytes).ok()? else {
            return None;
        };
        let document = copy.editor().document();
        let (workflow, revision) = (document.id().clone(), document.revision());
        let mut slot = self.slot;
        if let Some(slot) = &mut slot {
            slot.revision = revision;
        }
        copy.dispatch(lensweft_editor::Command::WriteStep {
            step: self.step,
            workflow,
            revision,
            slot,
            node_id: self.node_id.clone(),
            bindings: self.bindings,
            variables: self.variables,
        })
        .ok()?;
        Some((copy, self.node_id, self.ids, self.snapshot))
    }
}

struct Trial {
    key: RunKey,
    mode: PythonMode,
    bytes: Vec<u8>,
    ids: Vec<Id>,
}

impl Trial {
    fn execute(self, run: python_run::Run, stop: StopSignal) -> PythonRun {
        let (consent, python) = run.confirmed();
        let seconds = 2 + u64::from(lensweft_editor::script::MAX_SECONDS);
        let request = runtime_v1::Request {
            workflow: &self.bytes,
            workflow_id: &self.key.workflow_id,
            revision: self.key.revision,
            revision_hash: self.key.revision_hash,
            generation: self.key.generation,
            inputs: &HashMap::new(),
            control: &stop.control(),
            deadline: Deadline::after(Duration::from_secs(seconds)).expect("bounded time"),
        };
        runtime_v1::run_python(
            request,
            runtime_v1::Host::default(),
            self.mode,
            consent,
            &*python,
            &|_| {},
        )
    }
}

impl Studio {
    pub(super) fn try_python(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let form = self.table_form().expect("script form");
        let own = form.preview.own.clone();
        let inputs = form.script().unwrap().draft_inputs(cx);
        let Some(selected) = self
            .python_choice
            .selected
            .clone()
            .filter(|_| !self.python_choice.busy)
        else {
            self.trial_problem(&own, python_choice::CHOOSE_BASE, cx);
            return;
        };
        let Some(generation) = self.in_memory_generation.checked_add(1) else {
            return;
        };
        let Ok(stage) = self.script_stage(form, cx) else {
            self.trial_problem(&own, python_run::BAD_STEP, cx);
            return;
        };
        self.python_trial = true;
        let locale = self.locale;
        let prepare = cx.background_spawn(async move {
            let (copy, node, ids, snapshot) = stage.build()?;
            let bytes = copy.to_bytes().ok()?;
            let workflow_id = copy.editor().document().id().clone();
            let revision = copy.editor().document().revision();
            let key = RunKey {
                workflow_id,
                revision,
                revision_hash: Sha256::digest(&bytes).into(),
                generation,
            };
            let mode = PythonMode::Try(node);
            let review = python_run::Review::from_draft(
                &Draft::new(copy),
                key.clone(),
                mode.clone(),
                selected,
                locale,
            )
            .ok()?;
            Some((
                review,
                Trial {
                    key,
                    mode,
                    bytes,
                    ids,
                },
                snapshot,
            ))
        });
        cx.spawn_in(window, async move |this, cx| {
            let prepared = prepare.await;
            let _ = this.update_in(cx, |s, w, c| {
                let Some((review, trial, snapshot)) = prepared else {
                    s.trial_problem(&own, python_run::BAD_STEP, c);
                    return;
                };
                let held = own.clone();
                review.ask(
                    s,
                    w,
                    c,
                    move |s, w, c| {
                        s.table_form_current(w, c)
                            && s.in_memory_generation.checked_add(1) == Some(generation)
                            && s.document
                                .editable()
                                .is_some_and(|draft| snapshot.matches(draft.workflow_draft()))
                            && s.table_form().is_some_and(|form| {
                                Rc::ptr_eq(&form.preview.own, &held)
                                    && form
                                        .script()
                                        .is_some_and(|script| script.draft_inputs(c) == inputs)
                            })
                    },
                    move |s, answer, w, c| match answer {
                        Ok(Some(run)) => s.launch_trial(trial, run, own, w, c),
                        Ok(None) => {
                            s.python_trial = false;
                            c.notify();
                        }
                        Err(reason) => s.trial_problem(&own, reason, c),
                    },
                );
            });
        })
        .detach();
    }

    fn trial_form(&mut self, own: &Rc<()>) -> Option<&mut TableForm> {
        self.picker
            .as_mut()?
            .table_form
            .as_mut()
            .filter(|form| Rc::ptr_eq(&form.preview.own, own))
    }

    fn trial_problem(&mut self, own: &Rc<()>, reason: Msg, cx: &mut Context<Self>) {
        self.python_trial = false;
        if let Some(form) = self.trial_form(own) {
            form.preview.since = None;
            form.preview.state = preview::State::None(form.place.locale.label(reason).into());
        } else {
            self.set_notice(reason, true);
        }
        cx.notify();
    }

    fn launch_trial(
        &mut self,
        trial: Trial,
        run: python_run::Run,
        own: Rc<()>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.in_memory_generation = trial.key.generation;
        let form = self.trial_form(&own).expect("reviewed form");
        form.problem = None;
        form.shows_rows = true;
        let selection = form.preview.selection;
        form.script_mut().unwrap().runs(selection, &trial.ids, c);
        let stop = form.preview.trial_stop();
        self.preview_begins(true, c);
        let (send, receive) = mpsc::sync_channel(1);
        let _ = std::thread::Builder::new().spawn(move || {
            let _ = send.send(trial.execute(run, stop));
        });
        c.spawn_in(w, async move |this, cx| {
            let ran = loop {
                match receive.try_recv() {
                    Ok(ran) => break Some(ran),
                    Err(mpsc::TryRecvError::Disconnected) => break None,
                    Err(mpsc::TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(16))
                            .await
                    }
                }
            };
            let _ = this.update_in(cx, |s, w, c| s.finish_trial(&own, ran, w, c));
        })
        .detach();
    }

    fn finish_trial(
        &mut self,
        own: &Rc<()>,
        ran: Option<PythonRun>,
        w: &mut Window,
        c: &mut Context<Self>,
    ) {
        self.python_trial = false;
        c.notify();
        let Some(ran) = ran else {
            return self.trial_problem(own, python_run::UNCERTAIN, c);
        };
        if let Some(reason) = ran.failure {
            let words = match reason {
                PythonFailure::Uncertain => python_run::UNCERTAIN,
                other => python_choice::selection_problem(other),
            };
            return self.trial_problem(own, words, c);
        }
        let Some(form) = self.trial_form(own) else {
            return;
        };
        form.preview.since = None;
        let report = ran.report;
        if matches!(report.terminal, Terminal::Stopped | Terminal::Cancelled) {
            form.preview.halt();
            return;
        }
        if report.terminal != Terminal::Succeeded && report.script_problem.is_none() {
            return self.trial_problem(own, python_run::BAD_STEP, c);
        }
        let tried = Tried {
            values: report.outputs.into_iter().collect(),
            lines: report
                .log
                .entries
                .into_iter()
                .map(|entry| entry.text)
                .collect(),
            omitted: report.log.omitted,
            problem: report.script_problem,
            rounds: 1,
        };
        let locale = form.place.locale;
        form.script_mut().unwrap().tried(tried, locale, w, c);
        form.preview.state = preview::State::Shown;
    }
}
