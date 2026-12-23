//! Exact signed calendar-day Date Add, preparation only. No admission change.
use super::{writable_date_destination, DateBinding, Error};
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_editor::{Action, Date, Id, Input, Variable};
use std::collections::HashMap;

#[derive(Debug)]
pub(crate) struct DateAddV1<'a> {
    binding: DateBinding<'a>,
    amount: i64,
    destination: &'a Id,
}

#[derive(Debug)]
pub(crate) struct PreparedDateAddV1<'a> {
    pending: Date,
    destination: &'a Id,
}

fn verify_descriptor(id: &str, version: u32) -> Result<(), Error> {
    if (id, version) != ("date.add", 1) {
        return Err(Error::Unsupported);
    }
    let entry = resolve(id, Some(version)).map_err(|_| Error::Unsupported)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Error::Unsupported);
    };
    let expected = [
        (Role::Input, "value", FieldType::Date),
        (Role::Input, "amount", FieldType::Integer),
        (Role::Input, "unit", FieldType::Text),
        (Role::Output, "date", FieldType::Date),
    ];
    if action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || action.fields.len() != expected.len()
        || !expected.iter().all(|(role, key, ty)| {
            action.fields.iter().any(|field| {
                field.role == *role
                    && field.key == *key
                    && field.ty == *ty
                    && field.required
                    && field.choices == Choices::Unspecified
            })
        })
    {
        return Err(Error::Unsupported);
    }
    Ok(())
}

impl<'a> DateAddV1<'a> {
    pub(crate) fn admit(
        step: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        verify_descriptor(step.id(), step.version())?;
        let Action::Catalog(action) = step else {
            return Err(Error::Unsupported);
        };
        let bindings = action.bindings();
        if bindings.inputs.len() != 3 || bindings.outputs.len() != 1 {
            return Err(Error::InvalidBinding);
        }
        let Some(Input::Integer(amount)) = bindings.inputs.get("amount") else {
            return Err(Error::InvalidBinding);
        };
        if !matches!(bindings.inputs.get("unit"), Some(Input::Text(unit)) if unit == "day") {
            return Err(Error::InvalidBinding);
        }
        Ok(Self {
            binding: DateBinding::admit(bindings.inputs.get("value"), variables)?,
            amount: *amount,
            destination: writable_date_destination(bindings.outputs.get("date"), variables)?,
        })
    }

    pub(crate) fn workflow_input(&self) -> Option<&'a Id> {
        self.binding.workflow_input()
    }

    /// Check the exact Gregorian result at preparation, before any pending
    /// output can be returned. An imported reference's bound may depend on its
    /// supplied Date. Never clamp, wrap, or substitute a default.
    pub(crate) fn prepare(
        &self,
        read_workflow_date: impl FnMut(&Id) -> Result<Date, Error>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<PreparedDateAddV1<'a>, Error> {
        let value = self.binding.resolve(read_workflow_date, &mut check)?;
        let pending = value.checked_add_days(self.amount);
        check()?;
        Ok(PreparedDateAddV1 {
            pending: pending.ok_or(Error::InvalidBinding)?,
            destination: self.destination,
        })
    }
}

impl<'a> PreparedDateAddV1<'a> {
    pub(crate) fn destination(&self) -> &'a Id {
        self.destination
    }

    /// The caller still owns checking its deadline, budget and publication.
    pub(crate) fn evaluate(
        &self,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Date, Error> {
        check()?;
        let pending = self.pending;
        check()?;
        Ok(pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::{
        workflow::{decode, OpenedWorkflow, WorkflowDraft},
        Bindings, Node, Scalar, Scope,
    };
    use lensweft_wait::{StopSignal, WaitError};
    use serde_json::{json, Value};

    fn date(raw: &str) -> Date {
        Date::from_wire(raw).unwrap()
    }

    fn id(raw: &str) -> Id {
        Id::new(raw).unwrap()
    }

    fn literal(kind: &str, value: Value) -> Value {
        json!({"kind":"literal","value":{"type":kind,"value":value}})
    }

    fn wire(value: Value, amount: i64, scope: &str) -> Value {
        json!({
            "schema_version":1,"workflow_id":"calendar","name":"Calendar","revision":7,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"day","name":"Calendar","type":"Date","scope":"input"},
                {"id":"other","name":"Calendar","type":"Date","scope":"input"},
                {"id":"result","name":"Result","type":"Date","scope":scope}
            ],
            "body":[{"kind":"action","id":"change","action":"date.add","version":1,
                "inputs":{"value":value,"amount":literal("Integer",json!(amount)),
                    "unit":literal("Text",json!("day"))},"outputs":{"date":"result"}}]
        })
    }

    fn reopen(wire: Value) -> WorkflowDraft {
        let bytes = serde_json::to_vec(&wire).unwrap();
        let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
            panic!("valid exact Date Add must reopen editable");
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            wire
        );
        draft
    }

    fn admit(draft: &WorkflowDraft) -> DateAddV1<'_> {
        let document = draft.editor().document();
        let [Node::Action { action, .. }] = document.body() else {
            panic!("one exact saved Date Add");
        };
        let index = document
            .variables()
            .iter()
            .map(|var| (&var.id, var))
            .collect();
        DateAddV1::admit(action, &index).unwrap()
    }

    #[test]
    fn signed_exact_days_roundtrip_and_cross_gregorian_boundaries() {
        for (value, amount, scope, expected) in [
            ("0001-01-01", 0, "local", "0001-01-01"),
            ("1900-03-01", -1, "output", "1900-02-28"),
            ("2024-03-01", -1, "output", "2024-02-29"),
            ("2024-02-29", 1, "local", "2024-03-01"),
            ("2025-01-01", -1, "local", "2024-12-31"),
            ("9999-12-30", 1, "output", "9999-12-31"),
        ] {
            let draft = reopen(wire(literal("Date", json!(value)), amount, scope));
            let plan = admit(&draft);
            assert_eq!(plan.workflow_input(), None);
            let result = plan
                .prepare(|_| panic!("literal is not a host access"), || Ok(()))
                .unwrap();
            assert_eq!(result.destination(), &id("result"));
            assert_eq!(result.evaluate(|| Ok(())).unwrap(), date(expected));
        }
    }

    #[test]
    fn resolves_the_declared_date_not_a_same_caption_alias() {
        let draft = reopen(wire(json!({"kind":"variable","id":"day"}), -1, "output"));
        let plan = admit(&draft);
        assert_eq!(plan.workflow_input(), Some(&id("day")));
        let mut calls = 0;
        let result = plan
            .prepare(
                |key| {
                    assert_eq!(key, &id("day"));
                    calls += 1;
                    Ok(date("2000-03-01"))
                },
                || Ok(()),
            )
            .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(result.destination(), &id("result"));
        assert_eq!(result.evaluate(|| Ok(())).unwrap(), date("2000-02-29"));
        assert_eq!(
            plan.prepare(|_| Err(Error::InvalidBinding), || Ok(()))
                .unwrap_err(),
            Error::InvalidBinding
        );
    }

    #[test]
    fn input_dependent_overflow_and_signed_extremes_publish_no_pending_value() {
        for (value, amount) in [
            ("0001-01-01", -1),
            ("9999-12-31", 1),
            ("2024-02-29", i64::MIN),
            ("2024-02-29", i64::MAX),
        ] {
            let draft = reopen(wire(
                json!({"kind":"variable","id":"day"}),
                amount,
                "output",
            ));
            let plan = admit(&draft);
            assert_eq!(
                plan.prepare(|_| Ok(date(value)), || Ok(())).unwrap_err(),
                Error::InvalidBinding
            );
        }
    }

    #[test]
    fn unsupported_wire_remains_byte_preserved_without_coercion() {
        let baseline = wire(literal("Date", json!("2024-01-01")), 2, "output");
        for (key, replacement) in [
            ("value", literal("Text", json!("2024-01-01"))),
            ("amount", literal("Decimal", json!(2.0))),
            ("amount", literal("Text", json!("2"))),
            ("amount", json!({"kind":"variable","id":"day"})),
            ("unit", literal("Text", json!("Day"))),
            ("unit", literal("Text", json!("hour"))),
        ] {
            let mut malformed = baseline.clone();
            malformed["body"][0]["inputs"][key] = replacement;
            let original = serde_json::to_vec(&malformed).unwrap();
            let OpenedWorkflow::ReadOnly(opaque) = decode(&original).unwrap() else {
                panic!("unsupported date wire must not become editable");
            };
            assert_eq!(opaque.original_bytes(), original);
        }
        let mut with_integer_input = baseline;
        with_integer_input["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"amount","name":"Amount","type":"Integer","scope":"input"}));
        // Integer declarations are supported. Date Add still requires a literal amount.
        let _ = reopen(with_integer_input.clone());
        with_integer_input["body"][0]["inputs"]["amount"] =
            json!({"kind":"variable","id":"amount"});
        let original = serde_json::to_vec(&with_integer_input).unwrap();
        let OpenedWorkflow::ReadOnly(opaque) = decode(&original).unwrap() else {
            panic!("a declared Integer does not enable a variable Date Add amount");
        };
        assert_eq!(opaque.original_bytes(), original);
    }

    #[test]
    fn refuses_other_action_or_wrong_declared_reference_and_output() {
        let other = Action::catalog(
            "date.boundary",
            1,
            Bindings {
                inputs: [
                    ("value".into(), Input::Date(date("2024-01-01"))),
                    ("which".into(), Input::Text("end_of_month".into())),
                ]
                .into(),
                outputs: [("date".into(), id("result"))].into(),
            },
        )
        .unwrap();
        assert_eq!(
            DateAddV1::admit(&other, &HashMap::new()).unwrap_err(),
            Error::Unsupported
        );
        let draft = reopen(wire(json!({"kind":"variable","id":"day"}), 2, "local"));
        let doc = draft.editor().document();
        let [Node::Action { action, .. }] = doc.body() else {
            panic!("one stable action");
        };
        let mut variables = doc.variables().to_vec();
        for (key, scope, ty) in [
            ("day", Scope::Local, Scalar::Date),
            ("day", Scope::Input, Scalar::Text),
            ("result", Scope::Input, Scalar::Date),
            ("result", Scope::Output, Scalar::Boolean),
        ] {
            let mut candidate = variables.clone();
            let var = candidate.iter_mut().find(|v| v.id == id(key)).unwrap();
            var.scope = scope;
            var.ty = ty;
            let index = candidate.iter().map(|var| (&var.id, var)).collect();
            assert_eq!(
                DateAddV1::admit(action, &index).unwrap_err(),
                Error::InvalidBinding
            );
        }
        variables.retain(|v| v.id != id("result"));
        let index = variables.iter().map(|var| (&var.id, var)).collect();
        assert_eq!(
            DateAddV1::admit(action, &index).unwrap_err(),
            Error::InvalidBinding
        );
    }

    #[test]
    fn inherits_original_checks_before_resolution_after_arithmetic_and_final_output() {
        let draft = reopen(wire(json!({"kind":"variable","id":"day"}), 2, "output"));
        let plan = admit(&draft);
        let stop = StopSignal::default();
        let control = stop.control();
        stop.stop();
        assert_eq!(
            plan.prepare(
                |_| panic!("stop before host read"),
                || control.check().map_err(Error::Wait),
            )
            .unwrap_err(),
            Error::Wait(WaitError::Stopped)
        );
        let mut tests = 0;
        assert_eq!(
            plan.prepare(
                |_| Ok(date("9999-12-31")),
                || {
                    tests += 1;
                    if tests == 3 {
                        Err(Error::Wait(WaitError::TimedOut))
                    } else {
                        Ok(())
                    }
                },
            )
            .unwrap_err(),
            Error::Wait(WaitError::TimedOut)
        );
        let prepared = plan.prepare(|_| Ok(date("2024-06-01")), || Ok(())).unwrap();
        let mut tests = 0;
        assert_eq!(
            prepared
                .evaluate(|| {
                    tests += 1;
                    if tests == 2 {
                        Err(Error::Wait(WaitError::Cancelled))
                    } else {
                        Ok(())
                    }
                })
                .unwrap_err(),
            Error::Wait(WaitError::Cancelled)
        );
    }
}
