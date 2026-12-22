//! Runtime V1 adapter for the exact existing Text literal subset of var.set@1.
//! Admission is for an already decoded document. This leaf never writes a value
//! store, interprets catalog Any, exposes a host capability, or accepts a reference.
use crate::portable_text::{Error, MAX_TEXT_BYTES};
use lensweft_editor::{set_variable_text_fields, Action, Id, Input, Variable, SET_VARIABLE_ID};
use std::collections::HashMap;

pub(super) struct SetTextV1<'a> {
    literal: &'a str,
    destination: &'a Id,
}

impl<'a> SetTextV1<'a> {
    /// The coordinator calls this while planning every branch of one pinned
    /// workflow. `variables` is the index of that same decoded document's
    /// declarations, never a lookup of run values or an inline declaration.
    pub(super) fn admit(
        action: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        if (action.id(), action.version()) != (SET_VARIABLE_ID, 1) {
            return Err(Error::Unsupported);
        }
        let Action::Catalog(node) = action else {
            return Err(Error::Unsupported);
        };
        let [input, output] = set_variable_text_fields().ok_or(Error::Unsupported)?;
        let bindings = node.bindings();
        if bindings.inputs.len() != 1 || bindings.outputs.len() != 1 {
            return Err(Error::InvalidBinding);
        }
        let Some(Input::Text(literal)) = bindings.inputs.get(input.key) else {
            return Err(Error::InvalidBinding);
        };
        let destination = bindings
            .outputs
            .get(output.key)
            .ok_or(Error::InvalidBinding)?;
        let variable = variables.get(destination).ok_or(Error::InvalidBinding)?;
        if &variable.id != destination
            || variable
                .validate_set_variable_text_destination(output)
                .is_err()
        {
            return Err(Error::InvalidBinding);
        }
        if literal.len() > MAX_TEXT_BYTES {
            return Err(Error::TooLarge);
        }
        Ok(Self {
            literal,
            destination,
        })
    }

    pub(super) fn destination(&self) -> &'a Id {
        self.destination
    }

    /// Return a bounded pending Text result. The coordinator must charge its
    /// bytes, recheck cancel/deadline, and only then publish to the run-local store.
    pub(super) fn evaluate(
        &self,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<String, Error> {
        check()?;
        let pending = self.literal.to_owned();
        check()?;
        Ok(pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::{
        workflow::{decode, OpenedWorkflow, WorkflowDraft},
        Bindings, Command, EditorSession, InsertionSlot, Node, Scalar, Scope, WorkflowDocument,
    };
    use lensweft_wait::{StopSignal, WaitError};

    fn id(value: &str) -> Id {
        Id::new(value).unwrap()
    }

    fn declaration(id_value: &str, scope: Scope, ty: Scalar) -> Variable {
        Variable {
            id: id(id_value),
            name: "Same caption".into(),
            scope,
            ty,
        }
    }

    fn action(input: Input, destination: &str) -> Result<Action, lensweft_editor::EditError> {
        Action::catalog(
            SET_VARIABLE_ID,
            1,
            Bindings {
                inputs: [("value".into(), input)].into(),
                outputs: [("value".into(), id(destination))].into(),
            },
        )
    }

    fn reopen(exact: &str, destination: &str) -> WorkflowDraft {
        let document = WorkflowDocument::with_variables(
            id("workflow"),
            4,
            vec![],
            vec![
                declaration("local_text", Scope::Local, Scalar::Text),
                declaration("result", Scope::Output, Scalar::Text),
                declaration("external", Scope::Input, Scalar::Text),
                declaration("flag", Scope::Output, Scalar::Boolean),
            ],
        )
        .unwrap();
        let mut draft = WorkflowDraft::new("Set Text", EditorSession::new(document));
        draft
            .dispatch(Command::InsertAction {
                slot: InsertionSlot {
                    workflow: id("workflow"),
                    revision: 4,
                    scope: vec![],
                    left: None,
                    right: None,
                },
                node_id: id("set_text"),
                action: action(Input::Text(exact.into()), destination).unwrap(),
            })
            .unwrap();
        assert_eq!(draft.editor().undo_depth(), 1);
        let wire = draft.to_bytes().unwrap();
        let OpenedWorkflow::Editable(reopened) = decode(&wire).unwrap() else {
            panic!("authored v1 Text must reopen");
        };
        assert_eq!(reopened.to_bytes().unwrap(), wire);
        assert_eq!(reopened.editor().undo_depth(), 0);
        reopened
    }

    fn fixture_parts(draft: &WorkflowDraft) -> (&Action, HashMap<&Id, &Variable>) {
        let document = draft.editor().document();
        let [Node::Action { action, .. }] = document.body() else {
            panic!("expected the exact authored Set Text node");
        };
        (
            action,
            document
                .variables()
                .iter()
                .map(|var| (&var.id, var))
                .collect(),
        )
    }

    #[test]
    fn only_authored_opaque_text_is_copied_to_the_stable_existing_local_or_output() {
        let limit = "é".repeat(MAX_TEXT_BYTES / 2);
        for (exact, target) in [
            ("  Đơn/2026\r\n08\t  ", "result"),
            ("", "local_text"),
            (limit.as_str(), "result"),
        ] {
            let draft = reopen(exact, target);
            let before = draft.to_bytes().unwrap();
            let (candidate, variables) = fixture_parts(&draft);
            let step = SetTextV1::admit(candidate, &variables).unwrap();
            assert_eq!(step.destination(), &id(target));
            assert_eq!(
                step.evaluate(|| Ok(())).unwrap().as_bytes(),
                exact.as_bytes()
            );
            assert_eq!(draft.to_bytes().unwrap(), before);
            assert_eq!(draft.editor().undo_depth(), 0);
        }
    }

    #[test]
    fn refuses_non_text_or_alias_destinations_and_bounds_bytes_before_planning() {
        for input in [
            Input::Boolean(false),
            Input::Variable(id("external")),
            Input::Variable(id("local_text")),
        ] {
            assert!(action(input, "result").is_err());
        }
        let draft = reopen("seed", "result");
        let (_, variables) = fixture_parts(&draft);
        for target in ["external", "flag", "undeclared"] {
            let candidate = action(Input::Text("seed".into()), target).unwrap();
            assert!(matches!(
                SetTextV1::admit(&candidate, &variables),
                Err(Error::InvalidBinding)
            ));
        }
        let alias = id("result");
        let aliased_index = HashMap::from([(&alias, variables[&id("local_text")])]);
        let candidate = action(Input::Text("seed".into()), "result").unwrap();
        assert!(matches!(
            SetTextV1::admit(&candidate, &aliased_index),
            Err(Error::InvalidBinding)
        ));
        let log = Action::Log {
            message: "seed".into(),
        };
        assert!(matches!(
            SetTextV1::admit(&log, &variables),
            Err(Error::Unsupported)
        ));
        let too_large = format!("{}a", "é".repeat(MAX_TEXT_BYTES / 2));
        let draft = reopen(&too_large, "result");
        let (candidate, variables) = fixture_parts(&draft);
        assert!(matches!(
            SetTextV1::admit(candidate, &variables),
            Err(Error::TooLarge)
        ));
    }

    #[test]
    fn wait_fence_vetoes_before_copy_or_after_computation_without_disclosing_values() {
        let draft = reopen("not a diagnostic", "result");
        let (candidate, variables) = fixture_parts(&draft);
        let step = SetTextV1::admit(candidate, &variables).unwrap();
        let control = StopSignal::default().control();
        control.cancel();
        assert_eq!(
            step.evaluate(|| control.check().map_err(Error::Wait)),
            Err(Error::Wait(WaitError::Cancelled)),
        );
        let stop = StopSignal::default();
        let control = stop.control();
        let mut polls = 0;
        assert_eq!(
            step.evaluate(|| {
                polls += 1;
                if polls == 2 {
                    stop.stop();
                }
                control.check().map_err(Error::Wait)
            }),
            Err(Error::Wait(WaitError::Stopped)),
        );
        assert_eq!(polls, 2);
        assert_eq!(
            step.evaluate(|| Err(Error::Wait(WaitError::TimedOut))),
            Err(Error::Wait(WaitError::TimedOut)),
        );
    }
}
