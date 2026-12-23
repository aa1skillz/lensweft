//! Exact pure civil Date preparation for the Runtime V1 coordinator.
//! Does not enroll the action, publish values, run a node, or read a clock.
use super::{month_boundary, verify_descriptor, Error, MonthBoundary};
use lensweft_editor::{Action, Date, Id, Input, Scalar, Scope, Variable};
use std::collections::HashMap;

pub(crate) mod add;
pub(crate) mod parse_format;

#[derive(Clone, Copy, Debug)]
enum DateBinding<'a> {
    Literal(Date),
    WorkflowInput(&'a Id),
}

impl<'a> DateBinding<'a> {
    fn admit(
        input: Option<&'a Input>,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        match input {
            Some(Input::Date(date)) => Ok(Self::Literal(*date)),
            Some(Input::Variable(id)) => {
                let declared = variables.get(id).ok_or(Error::InvalidBinding)?;
                if &declared.id != id
                    || declared.ty != Scalar::Date
                    || declared.scope != Scope::Input
                {
                    return Err(Error::InvalidBinding);
                }
                Ok(Self::WorkflowInput(id))
            }
            _ => Err(Error::InvalidBinding),
        }
    }

    fn workflow_input(self) -> Option<&'a Id> {
        match self {
            Self::Literal(_) => None,
            Self::WorkflowInput(id) => Some(id),
        }
    }

    fn resolve(
        self,
        mut read_workflow_date: impl FnMut(&Id) -> Result<Date, Error>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Date, Error> {
        check()?;
        let value = match self {
            Self::Literal(value) => Ok(value),
            Self::WorkflowInput(id) => read_workflow_date(id),
        };
        match value {
            Err(err @ Error::Wait(_)) => Err(err),
            value => {
                check()?;
                value
            }
        }
    }
}

fn writable_date_destination<'a>(
    destination: Option<&'a Id>,
    variables: &HashMap<&Id, &'a Variable>,
) -> Result<&'a Id, Error> {
    let destination = destination.ok_or(Error::InvalidBinding)?;
    let declared = variables.get(destination).ok_or(Error::InvalidBinding)?;
    if &declared.id != destination
        || declared.ty != Scalar::Date
        || !matches!(declared.scope, Scope::Local | Scope::Output)
    {
        return Err(Error::InvalidBinding);
    }
    Ok(destination)
}

#[derive(Debug)]
pub(crate) struct DateBoundaryV1<'a> {
    binding: DateBinding<'a>,
    which: MonthBoundary,
    destination: &'a Id,
}

#[derive(Debug)]
pub(crate) struct PreparedDateBoundaryV1<'a> {
    value: Date,
    which: MonthBoundary,
    destination: &'a Id,
}

impl<'a> DateBoundaryV1<'a> {
    /// Read the exact decoded declaration index. Only an existing Workflow
    /// Input Date can supply a reference, not a Local, Output, or expression.
    pub(crate) fn admit(
        step: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        verify_descriptor(step.id(), step.version())?;
        let Action::Catalog(action) = step else {
            return Err(Error::Unsupported);
        };
        let bindings = action.bindings();
        if bindings.inputs.len() != 2 || bindings.outputs.len() != 1 {
            return Err(Error::InvalidBinding);
        }
        let destination = writable_date_destination(bindings.outputs.get("date"), variables)?;
        let binding = DateBinding::admit(bindings.inputs.get("value"), variables)?;
        let Some(Input::Text(which)) = bindings.inputs.get("which") else {
            return Err(Error::InvalidBinding);
        };
        Ok(Self {
            binding,
            which: MonthBoundary::from_wire(which).ok_or(Error::InvalidBinding)?,
            destination,
        })
    }

    pub(crate) fn workflow_input(&self) -> Option<&'a Id> {
        self.binding.workflow_input()
    }

    /// Resolve only the declared host ID, under the caller's original check.
    /// The callback returns a typed Date, never a coerced Text or wall-clock value.
    pub(crate) fn prepare(
        &self,
        read_workflow_date: impl FnMut(&Id) -> Result<Date, Error>,
        check: impl FnMut() -> Result<(), Error>,
    ) -> Result<PreparedDateBoundaryV1<'a>, Error> {
        let value = self.binding.resolve(read_workflow_date, check)?;
        Ok(PreparedDateBoundaryV1 {
            value,
            which: self.which,
            destination: self.destination,
        })
    }
}

impl<'a> PreparedDateBoundaryV1<'a> {
    pub(crate) fn destination(&self) -> &'a Id {
        self.destination
    }

    /// Produce only a pending Date; the coordinator owns final publication.
    pub(crate) fn evaluate(
        &self,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Date, Error> {
        check()?;
        let value = month_boundary(self.value, self.which);
        check()?;
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portable_date::{execute, Request};
    use lensweft_editor::{
        workflow::{decode, OpenedWorkflow, WorkflowDraft},
        Bindings, Command, EditorSession, InsertionSlot, Node, WorkflowDocument,
    };
    use lensweft_wait::{Deadline, StopSignal, WaitError};
    use sha2::{Digest, Sha256};
    use std::time::Duration;

    fn id(value: &str) -> Id {
        Id::new(value).unwrap()
    }

    fn date(value: &str) -> Date {
        Date::from_wire(value).unwrap()
    }

    fn action(value: Input, which: MonthBoundary, output: &str) -> Action {
        Action::catalog(
            "date.boundary",
            1,
            Bindings {
                inputs: [
                    ("value".into(), value),
                    ("which".into(), Input::Text(which.wire().into())),
                ]
                .into(),
                outputs: [("date".into(), id(output))].into(),
            },
        )
        .unwrap()
    }

    fn variable(name: &str, scope: Scope, ty: Scalar) -> Variable {
        Variable {
            id: id(name),
            name: "Same caption".into(),
            scope,
            ty,
        }
    }

    fn reopen(step: Action) -> WorkflowDraft {
        let document = WorkflowDocument::with_variables(
            id("calendar"),
            3,
            vec![],
            vec![
                variable("day", Scope::Input, Scalar::Date),
                variable("other", Scope::Input, Scalar::Date),
                variable("result", Scope::Output, Scalar::Date),
                variable("local", Scope::Local, Scalar::Date),
            ],
        )
        .unwrap();
        let mut draft = WorkflowDraft::new("Calendar", EditorSession::new(document));
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow: id("calendar"),
                    revision: 3,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: id("boundary"),
                action: step,
            })
            .unwrap();
        let wire = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
            panic!("exact persisted Date Boundary v1 must be editable");
        };
        assert_eq!(reopened.to_bytes().unwrap(), wire);
        reopened
    }

    fn admit_reopened(draft: &WorkflowDraft) -> DateBoundaryV1<'_> {
        let document = draft.editor().document();
        let [Node::Action { action, .. }] = document.body() else {
            panic!("one exact Date Boundary");
        };
        let index = document
            .variables()
            .iter()
            .map(|var| (&var.id, var))
            .collect();
        DateBoundaryV1::admit(action, &index).unwrap()
    }

    #[test]
    fn persisted_literals_use_the_same_exact_civil_contract_and_output() {
        for (input, boundary, expected, output) in [
            ("0001-01-31", MonthBoundary::Start, "0001-01-01", "local"),
            ("1900-02-17", MonthBoundary::End, "1900-02-28", "result"),
            ("2000-02-10", MonthBoundary::End, "2000-02-29", "result"),
            ("2025-04-02", MonthBoundary::End, "2025-04-30", "local"),
            ("9999-12-23", MonthBoundary::End, "9999-12-31", "result"),
        ] {
            let reopened = reopen(action(Input::Date(date(input)), boundary, output));
            let plan = admit_reopened(&reopened);
            assert_eq!(plan.workflow_input(), None);
            let prepared = plan
                .prepare(|_| panic!("literal needs no host value"), || Ok(()))
                .unwrap();
            assert_eq!(prepared.destination(), &id(output));
            let out = prepared.evaluate(|| Ok(())).unwrap();
            assert_eq!(out, date(expected));
            let wire = reopened.to_bytes().unwrap();
            let control = StopSignal::default().control();
            let mut incumbent = None;
            execute(
                Request {
                    workflow: &wire,
                    revision_hash: Sha256::digest(&wire).into(),
                    control: &control,
                    deadline: Deadline::after(Duration::from_secs(5)).unwrap(),
                },
                &mut incumbent,
            )
            .unwrap();
            let incumbent = incumbent.unwrap();
            assert_eq!(incumbent.node_id, id("boundary"));
            assert_eq!(incumbent.destination, *prepared.destination());
            assert_eq!(incumbent.value, out);
        }
    }

    #[test]
    fn persisted_reference_resolves_only_the_exact_stable_workflow_input_id() {
        let reopened = reopen(action(
            Input::Variable(id("day")),
            MonthBoundary::End,
            "result",
        ));
        let plan = admit_reopened(&reopened);
        assert_eq!(plan.workflow_input(), Some(&id("day")));
        let mut reads = 0;
        let prepared = plan
            .prepare(
                |id| {
                    assert_eq!(id.as_str(), "day");
                    reads += 1;
                    Ok(date("2024-02-04"))
                },
                || Ok(()),
            )
            .unwrap();
        assert_eq!(reads, 1);
        assert_eq!(prepared.destination(), &id("result"));
        assert_eq!(prepared.evaluate(|| Ok(())).unwrap(), date("2024-02-29"));
        assert_eq!(
            plan.prepare(|_| Err(Error::InvalidBinding), || Ok(()))
                .unwrap_err(),
            Error::InvalidBinding
        );
    }

    #[test]
    fn exact_admission_refuses_missing_wrong_or_aliased_declarations() {
        let step = action(Input::Variable(id("day")), MonthBoundary::Start, "result");
        let legit_in = variable("day", Scope::Input, Scalar::Date);
        let legit_out = variable("result", Scope::Output, Scalar::Date);
        let wrong_id_in = variable("other", Scope::Input, Scalar::Date);
        let wrong_id_out = variable("other", Scope::Local, Scalar::Date);
        let text_in = variable("day", Scope::Input, Scalar::Text);
        let local_in = variable("day", Scope::Local, Scalar::Date);
        let output_in = variable("day", Scope::Output, Scalar::Date);
        let readonly_out = variable("result", Scope::Input, Scalar::Date);
        let text_out = variable("result", Scope::Output, Scalar::Text);
        for (source, destination) in [
            (&wrong_id_in, &legit_out),
            (&text_in, &legit_out),
            (&local_in, &legit_out),
            (&output_in, &legit_out),
            (&legit_in, &readonly_out),
            (&legit_in, &text_out),
            (&legit_in, &wrong_id_out),
        ] {
            let variables = [(&legit_in.id, source), (&legit_out.id, destination)].into();
            assert_eq!(
                DateBoundaryV1::admit(&step, &variables).unwrap_err(),
                Error::InvalidBinding
            );
        }
        for variables in [
            HashMap::new(),
            [(&legit_in.id, &legit_in)].into(),
            [(&legit_out.id, &legit_out)].into(),
        ] {
            assert_eq!(
                DateBoundaryV1::admit(&step, &variables).unwrap_err(),
                Error::InvalidBinding
            );
        }
    }

    #[test]
    fn refuses_a_different_pure_action_even_with_no_declarations() {
        let unrelated = Action::catalog(
            "text.trim",
            1,
            Bindings {
                inputs: [("text".into(), Input::Text("x".into()))].into(),
                outputs: [("text".into(), id("result"))].into(),
            },
        )
        .unwrap();
        assert_eq!(
            DateBoundaryV1::admit(&unrelated, &HashMap::new()).unwrap_err(),
            Error::Unsupported
        );
    }

    #[test]
    fn original_check_brackets_resolution_and_pending_evaluation() {
        let reopened = reopen(action(
            Input::Variable(id("day")),
            MonthBoundary::End,
            "result",
        ));
        let plan = admit_reopened(&reopened);
        let signal = StopSignal::default();
        let original_control = signal.control();
        assert_eq!(
            plan.prepare(
                |_| {
                    signal.stop();
                    Ok(date("2024-02-04"))
                },
                || original_control.check().map_err(Error::Wait),
            )
            .unwrap_err(),
            Error::Wait(WaitError::Stopped)
        );
        assert_eq!(
            plan.prepare(
                |_| panic!("preflight stopped before reading a host value"),
                || original_control.check().map_err(Error::Wait),
            )
            .unwrap_err(),
            Error::Wait(WaitError::Stopped)
        );
        let prepared = plan.prepare(|_| Ok(date("2024-02-04")), || Ok(())).unwrap();
        let mut checks = 0;
        assert_eq!(
            prepared
                .evaluate(|| {
                    checks += 1;
                    if checks == 2 {
                        Err(Error::Wait(WaitError::TimedOut))
                    } else {
                        Ok(())
                    }
                })
                .unwrap_err(),
            Error::Wait(WaitError::TimedOut)
        );
        assert_eq!(checks, 2);
    }
}
