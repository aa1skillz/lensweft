//! Owner-approved deterministic date.parse@1 and date.format@1 subset.
//! Stages only pending values. The Runtime V1 coordinator owns admission,
//! the live host, the wait/deadline policy, accounting and publication.
use super::{writable_date_destination, Error};
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};
use lensweft_editor::{Action, Bindings, Date, Id, Input, Scalar, Scope, Variable};
use std::collections::HashMap;

const ISO: &str = "yyyy-MM-dd";
const DAY_FIRST: &str = "dd/MM/yyyy";
const MONTH_FIRST: &str = "MM/dd/yyyy";

/// Literal pattern tokens admitted by the bounded Date Parse/Format Runtime V1.
/// This does not establish readiness for any other field or for a workflow.
pub const V1_DATE_PATTERNS: [&str; 3] = [ISO, DAY_FIRST, MONTH_FIRST];

/// Inspect a literal token using exactly the Runtime V1 parser, without executing an action.
/// Legacy opaque literals may still be stored by the Editor.
pub fn supports_v1_date_pattern(value: &str) -> bool {
    Pattern::token(value).is_ok()
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Pattern {
    Iso,
    DayFirst,
    MonthFirst,
}

impl Pattern {
    pub(crate) fn token(value: &str) -> Result<Self, Error> {
        match value {
            ISO => Ok(Self::Iso),
            DAY_FIRST => Ok(Self::DayFirst),
            MONTH_FIRST => Ok(Self::MonthFirst),
            _ => Err(Error::InvalidBinding),
        }
    }

    pub(crate) fn parse(self, text: &str) -> Option<Date> {
        let month_first = match self {
            Self::Iso => return Date::from_wire(text),
            Self::DayFirst => false,
            Self::MonthFirst => true,
        };
        let [a, b, b'/', c, d, b'/', y, z, w, v] = *text.as_bytes() else {
            return None;
        };
        let digits = [a, b, c, d, y, z, w, v];
        if !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let [a, b, c, d, y, z, w, v] = digits.map(|digit| digit - b'0');
        let (first, second) = (a * 10 + b, c * 10 + d);
        let year = u16::from(y) * 1000 + u16::from(z) * 100 + u16::from(w) * 10 + u16::from(v);
        let (month, day) = if month_first {
            (first, second)
        } else {
            (second, first)
        };
        Date::new(year, month, day)
    }

    fn format(self, date: Date) -> String {
        let (year, month, day) = date.components();
        match self {
            Self::Iso => date.to_string(),
            Self::DayFirst => format!("{day:02}/{month:02}/{year:04}"),
            Self::MonthFirst => format!("{month:02}/{day:02}/{year:04}"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum TextBinding<'a> {
    Literal(&'a str),
    WorkflowInput(&'a Id),
}

impl<'a> TextBinding<'a> {
    fn admit(
        input: Option<&'a Input>,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        match input {
            Some(Input::Text(text)) => Ok(Self::Literal(text)),
            Some(Input::Variable(id)) => {
                let declaration = variables.get(id).ok_or(Error::InvalidBinding)?;
                if &declaration.id != id
                    || declaration.ty != Scalar::Text
                    || declaration.scope != Scope::Input
                {
                    return Err(Error::InvalidBinding);
                }
                Ok(Self::WorkflowInput(id))
            }
            _ => Err(Error::InvalidBinding),
        }
    }

    fn pattern(
        input: Option<&'a Input>,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        let binding = Self::admit(input, variables)?;
        if let Self::Literal(token) = binding {
            Pattern::token(token)?;
        }
        Ok(binding)
    }

    fn workflow_input(self) -> Option<&'a Id> {
        match self {
            Self::Literal(_) => None,
            Self::WorkflowInput(id) => Some(id),
        }
    }

    fn read<'v>(
        self,
        read: &mut impl FnMut(&Id) -> Result<&'v str, Error>,
        check: &mut impl FnMut() -> Result<(), Error>,
    ) -> Result<&'v str, Error>
    where
        'a: 'v,
    {
        check()?;
        let result = match self {
            Self::Literal(value) => Ok(value),
            Self::WorkflowInput(id) => read(id),
        };
        match result {
            Err(error @ Error::Wait(_)) => Err(error),
            value => {
                check()?;
                value
            }
        }
    }
}

fn verify_descriptor(
    step: &Action,
    id: &str,
    fields: &[(&str, Role, FieldType, bool)],
) -> Result<(), Error> {
    if (step.id(), step.version()) != (id, 1) {
        return Err(Error::Unsupported);
    }
    let entry = resolve(id, Some(1)).map_err(|_| Error::Unsupported)?;
    let Kind::Action(action) = &entry.kind else {
        return Err(Error::Unsupported);
    };
    if entry.id != id
        || action.version != 1
        || action.effect != Effect::Pure
        || !action.capabilities.is_empty()
        || action.fields.len() != fields.len()
        || !action
            .fields
            .iter()
            .zip(fields)
            .all(|(field, (key, role, ty, required))| {
                field.key == *key
                    && field.role == *role
                    && field.ty == *ty
                    && field.required == *required
                    && field.choices == Choices::Unspecified
            })
    {
        return Err(Error::Unsupported);
    }
    Ok(())
}

/// The Catalog documents no vocabulary for these optional fields. Blank Text is
/// the same as absent; any other value is refused, never ignored or guessed.
fn blank_option(bindings: &Bindings, key: &'static str) -> Result<usize, Error> {
    match bindings.inputs.get(key) {
        None => Ok(0),
        Some(Input::Text(value)) if value.is_empty() => Ok(1),
        Some(_) => Err(Error::UnsupportedOption(key)),
    }
}

#[derive(Debug)]
pub(crate) struct DateParseV1<'a> {
    text: TextBinding<'a>,
    pattern: TextBinding<'a>,
    destination: &'a Id,
}

impl<'a> DateParseV1<'a> {
    pub(crate) fn admit(
        step: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        verify_descriptor(
            step,
            "date.parse",
            &[
                ("text", Role::Input, FieldType::Text, true),
                ("format", Role::Input, FieldType::Text, true),
                ("timezone", Role::Input, FieldType::Text, false),
                ("date", Role::Output, FieldType::Date, true),
            ],
        )?;
        let Action::Catalog(action) = step else {
            return Err(Error::Unsupported);
        };
        let bindings = action.bindings();
        let blank = blank_option(bindings, "timezone")?;
        if bindings.inputs.len() != 2 + blank || bindings.outputs.len() != 1 {
            return Err(Error::InvalidBinding);
        }
        Ok(Self {
            text: TextBinding::admit(bindings.inputs.get("text"), variables)?,
            pattern: TextBinding::pattern(bindings.inputs.get("format"), variables)?,
            destination: writable_date_destination(bindings.outputs.get("date"), variables)?,
        })
    }

    pub(crate) fn workflow_inputs(&self) -> impl Iterator<Item = &'a Id> {
        [self.text.workflow_input(), self.pattern.workflow_input()]
            .into_iter()
            .flatten()
    }

    pub(crate) fn destination(&self) -> &'a Id {
        self.destination
    }

    pub(crate) fn evaluate<'v>(
        &self,
        mut read: impl FnMut(&Id) -> Result<&'v str, Error>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<Date, Error>
    where
        'a: 'v,
    {
        let pattern = Pattern::token(self.pattern.read(&mut read, &mut check)?)?;
        let text = self.text.read(&mut read, &mut check)?;
        let pending = pattern.parse(text);
        check()?;
        pending.ok_or(Error::InvalidBinding)
    }
}

#[derive(Debug)]
pub(crate) struct DateFormatV1<'a> {
    value: Date,
    pattern: TextBinding<'a>,
    destination: &'a Id,
}

impl<'a> DateFormatV1<'a> {
    pub(crate) fn admit(
        step: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, Error> {
        verify_descriptor(
            step,
            "date.format",
            &[
                ("value", Role::Input, FieldType::Any, true),
                ("format", Role::Input, FieldType::Text, true),
                ("locale", Role::Input, FieldType::Text, false),
                ("text", Role::Output, FieldType::Text, true),
            ],
        )?;
        let Action::Catalog(action) = step else {
            return Err(Error::Unsupported);
        };
        let bindings = action.bindings();
        let blank = blank_option(bindings, "locale")?;
        if bindings.inputs.len() != 2 + blank || bindings.outputs.len() != 1 {
            return Err(Error::InvalidBinding);
        }
        // Existing Date Format v1 authoring exposes only a Date literal for Any.
        // No general Any-to-Text conversion or reference is authorized here.
        let Some(Input::Date(value)) = bindings.inputs.get("value") else {
            return Err(Error::InvalidBinding);
        };
        let destination = bindings.outputs.get("text").ok_or(Error::InvalidBinding)?;
        let declaration = variables.get(destination).ok_or(Error::InvalidBinding)?;
        if &declaration.id != destination
            || declaration.ty != Scalar::Text
            || !matches!(declaration.scope, Scope::Local | Scope::Output)
        {
            return Err(Error::InvalidBinding);
        }
        Ok(Self {
            value: *value,
            pattern: TextBinding::pattern(bindings.inputs.get("format"), variables)?,
            destination,
        })
    }

    pub(crate) fn workflow_inputs(&self) -> impl Iterator<Item = &'a Id> {
        self.pattern.workflow_input().into_iter()
    }

    pub(crate) fn destination(&self) -> &'a Id {
        self.destination
    }

    pub(crate) fn evaluate<'v>(
        &self,
        mut read: impl FnMut(&Id) -> Result<&'v str, Error>,
        mut check: impl FnMut() -> Result<(), Error>,
    ) -> Result<String, Error>
    where
        'a: 'v,
    {
        let pattern = Pattern::token(self.pattern.read(&mut read, &mut check)?)?;
        let pending = pattern.format(self.value);
        check()?;
        Ok(pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_editor::{
        workflow::{decode, OpenedWorkflow, WorkflowDraft},
        Node,
    };
    use lensweft_wait::{StopSignal, WaitError};
    use serde_json::{json, Value};

    fn id(value: &str) -> Id {
        Id::new(value).unwrap()
    }

    fn literal(ty: &str, value: &str) -> Value {
        json!({"kind":"literal","value":{"type":ty,"value":value}})
    }

    fn reference(key: &str) -> Value {
        json!({"kind":"variable","id":key})
    }

    fn wire(action: &str, inputs: Value) -> Value {
        let output = if action == "date.parse" {
            "date"
        } else {
            "text"
        };
        let destination = if action == "date.parse" {
            "civil"
        } else {
            "rendered"
        };
        json!({
            "schema_version":1,"workflow_id":"closed_civil","name":"Synthetic","revision":7,
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "variables":[
                {"id":"pattern","name":"Same","type":"Text","scope":"input"},
                {"id":"source","name":"Same","type":"Text","scope":"input"},
                {"id":"unused","name":"Same","type":"Text","scope":"input"},
                {"id":"civil","name":"Output","type":"Date","scope":"output"},
                {"id":"rendered","name":"Output","type":"Text","scope":"local"}
            ],
            "body":[{"kind":"action","id":"civil_step","action":action,"version":1,
                     "inputs":inputs,"outputs":{(output):destination}}]
        })
    }

    fn reopen(wire: Value) -> WorkflowDraft {
        let bytes = serde_json::to_vec(&wire).unwrap();
        let OpenedWorkflow::Editable(draft) = decode(&bytes).unwrap() else {
            panic!("authoring wire remains editable");
        };
        assert_eq!(
            serde_json::from_slice::<Value>(&draft.to_bytes().unwrap()).unwrap(),
            wire
        );
        draft
    }

    fn parts(draft: &WorkflowDraft) -> (&Action, HashMap<&Id, &Variable>) {
        let document = draft.editor().document();
        let [Node::Action { action, .. }] = document.body() else {
            panic!("one directed Date action");
        };
        (
            action,
            document.variables().iter().map(|v| (&v.id, v)).collect(),
        )
    }

    #[test]
    fn authored_pattern_support_uses_the_same_closed_runtime_tokens() {
        assert_eq!(V1_DATE_PATTERNS, ["yyyy-MM-dd", "dd/MM/yyyy", "MM/dd/yyyy"]);
        for token in V1_DATE_PATTERNS {
            assert!(supports_v1_date_pattern(token));
        }
        for value in ["", "yyyy", "YYYY-MM-DD", " yyyy-MM-dd", "dd/MM/yyyy\n"] {
            assert!(!supports_v1_date_pattern(value));
        }
    }

    #[test]
    fn closed_patterns_are_fixed_width_and_preserve_the_gregorian_domain() {
        for (date_wire, iso, day_first, month_first) in [
            ("0001-01-02", "0001-01-02", "02/01/0001", "01/02/0001"),
            ("2000-02-29", "2000-02-29", "29/02/2000", "02/29/2000"),
            ("2024-03-04", "2024-03-04", "04/03/2024", "03/04/2024"),
            ("9999-12-31", "9999-12-31", "31/12/9999", "12/31/9999"),
        ] {
            let date = Date::from_wire(date_wire).unwrap();
            for (token, text) in [
                ("yyyy-MM-dd", iso),
                ("dd/MM/yyyy", day_first),
                ("MM/dd/yyyy", month_first),
            ] {
                let pattern = Pattern::token(token).unwrap();
                assert_eq!(pattern.parse(text), Some(date));
                assert_eq!(pattern.format(date), text);
                assert_eq!(text.len(), Date::WIRE_LEN);
            }
        }
        assert_ne!(
            Pattern::DayFirst.parse("03/04/2024"),
            Pattern::MonthFirst.parse("03/04/2024")
        );
    }

    #[test]
    fn no_token_alias_trim_unicode_partial_or_invalid_calendar_is_accepted() {
        for token in ["", "%Y-%m-%d", "YYYY-MM-DD", " yyyy-MM-dd", "dd/MM/yyyy\n"] {
            assert_eq!(Pattern::token(token).unwrap_err(), Error::InvalidBinding);
        }
        for (token, text) in [
            ("yyyy-MM-dd", "2024-2-29"),
            ("yyyy-MM-dd", "2024-02-29 "),
            ("yyyy-MM-dd", " 2024-02-29"),
            ("yyyy-MM-dd", "2024/02/29"),
            ("yyyy-MM-dd", "0000-01-01"),
            ("yyyy-MM-dd", "10000-01-01"),
            ("yyyy-MM-dd", "2024-02-29T00:00:00Z"),
            ("dd/MM/yyyy", "29/02/1900"),
            ("dd/MM/yyyy", "29/02/2100"),
            ("dd/MM/yyyy", "2９/02/2024"),
            ("dd/MM/yyyy", "٣١/12/2024"),
            ("MM/dd/yyyy", "02/30/2024"),
            ("MM/dd/yyyy", "13/01/2024"),
            ("MM/dd/yyyy", "01/00/2024"),
        ] {
            assert_eq!(Pattern::token(token).unwrap().parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn literal_round_trip_uses_the_real_adapters_without_any_host_lookup() {
        let parsed = reopen(wire(
            "date.parse",
            json!({"text":literal("Text","29/02/2024"),"format":literal("Text","dd/MM/yyyy")}),
        ));
        let formatted = reopen(wire(
            "date.format",
            json!({"value":literal("Date","2024-02-29"),"format":literal("Text","yyyy-MM-dd")}),
        ));
        let (action, vars) = parts(&parsed);
        let parse = DateParseV1::admit(action, &vars).unwrap();
        assert_eq!(parse.workflow_inputs().count(), 0);
        let date = parse
            .evaluate(|_| panic!("literal parse never reads host"), || Ok(()))
            .unwrap();

        let (action, vars) = parts(&formatted);
        let format = DateFormatV1::admit(action, &vars).unwrap();
        assert_eq!(format.workflow_inputs().count(), 0);
        let text = format
            .evaluate(|_| panic!("literal format never reads host"), || Ok(()))
            .unwrap();
        assert_eq!(Date::from_wire(&text), Some(date));
        assert_eq!(text, "2024-02-29");
    }

    #[test]
    fn exact_saved_parse_uses_only_the_original_text_ids_and_pins_the_date_destination() {
        let draft = reopen(wire(
            "date.parse",
            json!({"text":reference("source"),"format":reference("pattern")}),
        ));
        let saved = draft.to_bytes().unwrap();
        let (action, vars) = parts(&draft);
        let plan = DateParseV1::admit(action, &vars).unwrap();
        assert_eq!(
            plan.workflow_inputs().map(Id::as_str).collect::<Vec<_>>(),
            ["source", "pattern"]
        );
        assert_eq!(plan.destination(), &id("civil"));
        let mut seen = Vec::new();
        let pending = plan
            .evaluate(
                |key| {
                    seen.push(key.clone());
                    match key.as_str() {
                        "pattern" => Ok("dd/MM/yyyy"),
                        "source" => Ok("29/02/2024"),
                        _ => panic!("not an admitted host ID"),
                    }
                },
                || Ok(()),
            )
            .unwrap();
        assert_eq!(seen, [id("pattern"), id("source")]);
        assert_eq!(pending, Date::from_wire("2024-02-29").unwrap());
        assert_eq!(
            plan.evaluate(
                |key| {
                    assert_eq!(key, &id("pattern"));
                    Ok("%d/%m/%Y")
                },
                || Ok(())
            ),
            Err(Error::InvalidBinding)
        );
        assert_eq!(draft.to_bytes().unwrap(), saved);
        assert_eq!(draft.editor().undo_depth(), 0);
    }

    #[test]
    fn exact_saved_format_preserves_literal_date_and_typed_existing_text_destination() {
        let draft = reopen(wire(
            "date.format",
            json!({"value":literal("Date","0001-02-03"),"format":reference("pattern")}),
        ));
        let saved = draft.to_bytes().unwrap();
        let (action, vars) = parts(&draft);
        let plan = DateFormatV1::admit(action, &vars).unwrap();
        assert_eq!(
            plan.workflow_inputs().map(Id::as_str).collect::<Vec<_>>(),
            ["pattern"]
        );
        assert_eq!(plan.destination(), &id("rendered"));
        let pending = plan
            .evaluate(
                |key| {
                    assert_eq!(key, &id("pattern"));
                    Ok("MM/dd/yyyy")
                },
                || Ok(()),
            )
            .unwrap();
        assert_eq!(pending, "02/03/0001");
        assert_eq!(pending.len(), Date::WIRE_LEN);
        assert_eq!(draft.to_bytes().unwrap(), saved);
        assert_eq!(draft.editor().undo_depth(), 0);
    }

    #[test]
    fn blank_optional_fields_are_absent_and_every_other_value_is_named_and_refused() {
        for (name, source, optional) in [
            (
                "date.parse",
                ("text", literal("Text", "2024-02-29")),
                "timezone",
            ),
            (
                "date.format",
                ("value", literal("Date", "2024-02-29")),
                "locale",
            ),
        ] {
            let refused = || Err(Error::UnsupportedOption(optional));
            for (pattern, extra, expected) in [
                ("yyyy-MM-dd", None, Ok(())),
                ("yyyy-MM-dd", Some(literal("Text", "")), Ok(())),
                ("yyyy-MM-dd", Some(literal("Text", " ")), refused()),
                ("yyyy-MM-dd", Some(literal("Text", "vi-VN")), refused()),
                ("yyyy-MM-dd", Some(literal("Text", "UTC")), refused()),
                ("yyyy-MM-dd", Some(reference("unused")), refused()),
                ("opaque-v1-pattern", None, Err(Error::InvalidBinding)),
                (
                    "opaque-v1-pattern",
                    Some(literal("Text", "")),
                    Err(Error::InvalidBinding),
                ),
            ] {
                let mut inputs =
                    json!({(source.0): source.1.clone(), "format":literal("Text",pattern)});
                if let Some(value) = extra {
                    inputs
                        .as_object_mut()
                        .unwrap()
                        .insert(optional.into(), value);
                }
                let draft = reopen(wire(name, inputs));
                let (action, vars) = parts(&draft);
                let admitted = if name == "date.parse" {
                    DateParseV1::admit(action, &vars).map(|_| ())
                } else {
                    DateFormatV1::admit(action, &vars).map(|_| ())
                };
                assert_eq!(admitted, expected);
                assert_eq!(draft.editor().undo_depth(), 0);
            }
        }
    }

    #[test]
    fn wait_is_checked_before_source_and_after_host_pattern_read() {
        let draft = reopen(wire(
            "date.parse",
            json!({"text":reference("source"),"format":reference("pattern")}),
        ));
        let (action, vars) = parts(&draft);
        let plan = DateParseV1::admit(action, &vars).unwrap();
        let stop = StopSignal::default();
        let control = stop.control();
        assert_eq!(
            plan.evaluate(
                |key| {
                    assert_eq!(key, &id("pattern"));
                    stop.stop();
                    Ok("yyyy-MM-dd")
                },
                || control.check().map_err(Error::Wait)
            ),
            Err(Error::Wait(WaitError::Stopped))
        );
        assert_eq!(
            plan.evaluate(
                |_| panic!("an early stop must precede any host read"),
                || control.check().map_err(Error::Wait)
            ),
            Err(Error::Wait(WaitError::Stopped))
        );
    }
}
