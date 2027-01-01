//! The uniform in-memory operation contract. Only the coordinator can inspect
//! the workflow, prove definite assignment, charge or publish a result batch.
use super::{
    ask::Confirm,
    date_derived::DateDerivedV1,
    extract_json::ExtractJsonV2,
    formula::FormulaStep,
    join_text::JoinTextV1,
    list_text::ListTextV1,
    reads::{FileHost, FileRead, ReadOperation},
    recipe::RecipeStep,
    registry::{self, Family},
    script::ScriptStep,
    set_scalar::SetScalarV2,
    set_text::SetTextV1,
    structured::{MemoryStructured, StructuredOutput},
    table::{ColumnRefusal, TableOperation},
    text_compare::MemoryTextCompare,
    text_transform::TextTransform,
    web::WebStep,
    Budget, Columns, Failure, StepNotes, Value, MAX_LOG_ENTRY_BYTES,
};
use crate::portable_date::{
    runtime_v1::{
        add::DateAddV1,
        parse_format::{DateFormatV1, DateParseV1},
        DateBoundaryV1,
    },
    Error as DateError,
};
use crate::portable_format::{FormatTextV1, Template, TextRecord};
use crate::portable_text::{Error as TextError, MemoryText, MAX_TEXT_BYTES};
use lensweft_editor::{
    scalar_ops::ScalarOperation, Action, Date, Id, Input, MessagePart, Scalar, Variable,
};
use std::{borrow::Cow, collections::HashMap, time::Duration};

impl<'a> Binding<'a> {
    pub(super) fn text(input: &'a Input) -> Result<Self, Failure> {
        match input {
            Input::Text(text) => Ok(Binding::Literal(text)),
            Input::Variable(id) => Ok(Binding::Reference(id)),
            _ => Err(Failure::InvalidBinding),
        }
    }

    pub(super) fn resolve<'b>(
        &'b self,
        host: &'b HashMap<Id, Value>,
        values: &'b HashMap<Id, Value>,
    ) -> Result<&'b str, Failure> {
        match self {
            Self::Literal(text) => Ok(text),
            Self::Reference(id) => match values.get(*id).or_else(|| host.get(*id)) {
                Some(Value::Text(text)) => Ok(text),
                _ => Err(Failure::MissingValue),
            },
        }
    }
}

pub(super) enum Message<'a> {
    Plain(Binding<'a>),
    Parts(&'a [MessagePart]),
}

impl Message<'_> {
    pub(super) fn resolve<'a>(
        &'a self,
        host: &'a HashMap<Id, Value>,
        values: &'a HashMap<Id, Value>,
    ) -> Result<Cow<'a, str>, Failure> {
        let parts = match self {
            Self::Plain(binding) => return binding.resolve(host, values).map(Cow::Borrowed),
            Self::Parts(parts) => *parts,
        };
        let mut result = String::new();
        for part in parts {
            let value = part
                .reference()
                .and_then(|(id, _)| values.get(id).or_else(|| host.get(id)));
            let text: Cow<'_, str> = match (part, value) {
                (MessagePart::Literal(text), _)
                | (MessagePart::Text(_), Some(Value::Text(text))) => Cow::Borrowed(text),
                (MessagePart::Integer(_), Some(Value::Integer(number))) => {
                    Cow::Owned(number.to_string())
                }
                (MessagePart::Date(_), Some(Value::Date(date))) => Cow::Owned(date.to_string()),
                (MessagePart::Boolean(_), Some(Value::Boolean(flag))) => {
                    Cow::Borrowed(if *flag { "true" } else { "false" })
                }
                (MessagePart::RowCount(_), Some(Value::Table(table))) => {
                    Cow::Owned(table.rows().len().to_string())
                }
                _ => return Err(Failure::MissingValue),
            };
            if text.len() > MAX_LOG_ENTRY_BYTES - result.len() {
                return Err(Failure::Limit);
            }
            result.push_str(&text);
        }
        Ok(Cow::Owned(result))
    }
}

pub(super) enum Binding<'a> {
    Literal(&'a str),
    Reference(&'a Id),
}

pub(super) enum TextInputs {
    Text(MemoryText),
    Structured(MemoryStructured),
    Compare(MemoryTextCompare),
    Transform(TextTransform),
}

impl TextInputs {
    fn input_keys(&self) -> &'static [&'static str] {
        match self {
            Self::Text(operation) => operation.input_keys(),
            Self::Structured(operation) => operation.input_keys(),
            Self::Compare(operation) => operation.input_keys(),
            Self::Transform(operation) => operation.input_keys(),
        }
    }

    fn output(&self) -> (&'static str, Scalar) {
        match self {
            Self::Text(operation) => (operation.output_key(), Scalar::Text),
            Self::Structured(operation) => (operation.output_key(), operation.output_type()),
            Self::Compare(_) => ("result", Scalar::Boolean),
            Self::Transform(operation) => operation.output(),
        }
    }

    fn evaluate(
        &self,
        inputs: &[&str],
        check: impl Fn() -> Result<(), TextError>,
    ) -> Result<(Value, usize), Failure> {
        match self {
            Self::Text(operation) => {
                let text = operation.execute(inputs, check)?;
                let size = text.len();
                Ok((Value::Text(text), size))
            }
            Self::Compare(operation) => Ok((Value::Boolean(operation.execute(inputs, check)?), 1)),
            Self::Transform(operation) => Ok(operation.execute(inputs, check)?),
            Self::Structured(operation) => {
                let result = operation.execute(inputs, &check)?;
                let size = result.payload_bytes()?;
                // Even empty list parts consume resources; the portable
                // adapter also strictly bounds the count and input bytes.
                let size = match &result {
                    StructuredOutput::ListText(parts) => {
                        size.checked_add(parts.len()).ok_or(Failure::Limit)?
                    }
                    StructuredOutput::Json(_) => size,
                };
                check()?;
                let value = match result {
                    StructuredOutput::Json(value) => Value::Json(value),
                    StructuredOutput::ListText(value) => Value::ListText(value),
                };
                Ok((value, size))
            }
        }
    }
}

pub(super) enum DateOperation<'a> {
    Boundary(DateBoundaryV1<'a>),
    Add(DateAddV1<'a>),
}

impl<'a> DateOperation<'a> {
    fn admit(
        action: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
    ) -> Result<Self, DateError> {
        match (action.id(), action.version()) {
            ("date.boundary", 1) => Ok(Self::Boundary(DateBoundaryV1::admit(action, variables)?)),
            ("date.add", 1) => Ok(Self::Add(DateAddV1::admit(action, variables)?)),
            _ => Err(DateError::Unsupported),
        }
    }

    fn workflow_input(&self) -> Option<&'a Id> {
        match self {
            Self::Boundary(operation) => operation.workflow_input(),
            Self::Add(operation) => operation.workflow_input(),
        }
    }

    fn evaluate(
        &self,
        host: &HashMap<Id, Value>,
        check: impl Fn() -> Result<(), DateError>,
    ) -> Result<(&'a Id, Date), DateError> {
        let read = |id: &Id| match host.get(id) {
            Some(Value::Date(date)) => Ok(*date),
            _ => Err(DateError::InvalidBinding),
        };
        match self {
            Self::Boundary(operation) => {
                let prepared = operation.prepare(read, &check)?;
                Ok((prepared.destination(), prepared.evaluate(check)?))
            }
            Self::Add(operation) => {
                let prepared = operation.prepare(read, &check)?;
                Ok((prepared.destination(), prepared.evaluate(check)?))
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum ScalarInput<'a> {
    Integer(i64),
    Boolean(bool),
    Operator(&'a str),
    Reference(&'a Id, Scalar),
}
enum ResolvedScalar<'a> {
    Integer(i64),
    Boolean(bool),
    Operator(&'a str),
}

impl<'a> ScalarInput<'a> {
    fn resolve(
        &self,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
    ) -> Result<ResolvedScalar<'a>, Failure> {
        Ok(match *self {
            Self::Integer(value) => ResolvedScalar::Integer(value),
            Self::Boolean(value) => ResolvedScalar::Boolean(value),
            Self::Operator(value) => ResolvedScalar::Operator(value),
            Self::Reference(id, _) => match values.get(id).or_else(|| host.get(id)) {
                Some(Value::Integer(value)) => ResolvedScalar::Integer(*value),
                Some(Value::Boolean(value)) => ResolvedScalar::Boolean(*value),
                _ => return Err(Failure::MissingValue),
            },
        })
    }
}

fn evaluate_scalar(
    operation: ScalarOperation,
    inputs: &[ResolvedScalar<'_>],
) -> Result<(Value, usize), Failure> {
    use ResolvedScalar::{Boolean, Integer, Operator};
    // The Editor's exact approved operation defines operand order and arity.
    // Integer-only checked kernels share one publication boundary; no coercion.
    if operation.output_integer() {
        let mut operands = [0_i64; 3];
        if inputs.len() != operation.input_keys().len() || inputs.len() > operands.len() {
            return Err(Failure::InvalidBinding);
        }
        for (slot, input) in operands.iter_mut().zip(inputs) {
            let Integer(value) = input else {
                return Err(Failure::InvalidBinding);
            };
            *slot = *value;
        }
        let value = operation
            .checked_integer_operands(&operands[..inputs.len()])
            .ok_or(Failure::InvalidBinding)?;
        return Ok((Value::Integer(value), 8));
    }
    match inputs {
        [Integer(left), Integer(right), Operator(op)] => {
            let value = operation
                .compare(*left, *right, op)
                .ok_or(Failure::InvalidBinding)?;
            Ok((Value::Boolean(value), 1))
        }
        [Boolean(left), Boolean(right)] => {
            let value = operation
                .boolean(*left, Some(*right))
                .ok_or(Failure::InvalidBinding)?;
            Ok((Value::Boolean(value), 1))
        }
        [Boolean(value)] => {
            let value = operation
                .boolean(*value, None)
                .ok_or(Failure::InvalidBinding)?;
            Ok((Value::Boolean(value), 1))
        }
        _ => Err(Failure::InvalidBinding),
    }
}

pub(super) enum Operation<'a> {
    Set(SetScalarV2<'a>),
    Extract(ExtractJsonV2<'a>),
    Join(JoinTextV1<'a>),
    FormatText(FormatTextV1<'a>),
    ListText(ListTextV1<'a>),
    ParseDate(DateParseV1<'a>),
    FormatDate(DateFormatV1<'a>),
    Recipe(RecipeStep<'a>),
    Formula(FormulaStep<'a>),
    SetText(SetTextV1<'a>),
    Date(DateOperation<'a>, &'a Id),
    Derived(DateDerivedV1<'a>),
    Scalar(ScalarOperation, Vec<ScalarInput<'a>>, &'a Id),
    Text(TextInputs, Vec<Binding<'a>>, &'a Id),
    Table(TableOperation<'a>),
    Read(ReadOperation<'a>),
    Log(Message<'a>),
    Wait(Duration),
    Confirm(Confirm<'a>),
    Web(WebStep<'a>),
    Script(ScriptStep<'a>),
    Business(Binding<'a>, Option<Binding<'a>>),
}

impl<'a> Operation<'a> {
    pub(super) fn admit(
        action: &'a Action,
        variables: &HashMap<&Id, &'a Variable>,
        columns: &Columns,
        today: Option<Date>,
        person: bool,
        script: bool,
    ) -> Result<Self, Failure> {
        if let Action::Log { message } = action {
            return Ok(Self::Log(Message::Plain(Binding::Literal(message))));
        }
        let Action::Catalog(node) = action else {
            return Err(Failure::UnsupportedAction);
        };
        let (id, version) = (action.id(), action.version());
        let bindings = node.bindings();
        let destination = |key: &str| bindings.outputs.get(key).ok_or(Failure::InvalidBinding);
        let family = registry::resolve(id, version).ok_or(Failure::UnsupportedAction)?;
        Ok(match family {
            Family::Log => Self::Log(match node.message_parts() {
                Some(parts) => Message::Parts(parts),
                None => Message::Plain(Binding::text(
                    bindings
                        .inputs
                        .get("message")
                        .ok_or(Failure::InvalidBinding)?,
                )?),
            }),
            Family::Wait => {
                let Some(Input::Duration(value)) = bindings.inputs.get("duration") else {
                    return Err(Failure::InvalidBinding);
                };
                let millis = if version == 1 {
                    // Runtime V1 interprets its legacy integer as whole milliseconds.
                    lensweft_editor::workflow::WaitDurationMillis::from_wire(value.as_wire())
                } else {
                    value.milliseconds()
                }
                .ok_or(Failure::UnsupportedOption("duration"))?;
                Self::Wait(Duration::from_millis(u64::from(millis.millis())))
            }
            Family::Confirm => Self::Confirm(Confirm::admit(node, person)?),
            Family::Web => Self::Web(WebStep::admit(node, version)?),
            Family::Script if !script => return Err(Failure::NoScripts),
            Family::Script => Self::Script(ScriptStep::admit(
                node,
                lensweft_editor::script::SCRIPT_STEP,
            )?),
            Family::Business => {
                let code =
                    Binding::text(bindings.inputs.get("code").ok_or(Failure::InvalidBinding)?)?;
                if matches!(code, Binding::Literal(text) if text.trim().is_empty() || text.len() > MAX_LOG_ENTRY_BYTES)
                {
                    return Err(Failure::InvalidBinding);
                }
                let message = bindings
                    .inputs
                    .get("message")
                    .map(Binding::text)
                    .transpose()?;
                if matches!(message, Some(Binding::Literal(text)) if text.len() > MAX_LOG_ENTRY_BYTES)
                {
                    return Err(Failure::InvalidBinding);
                }
                Self::Business(code, message)
            }
            Family::SetText => Self::SetText(SetTextV1::admit(action, variables)?),
            Family::SetScalar => Self::Set(SetScalarV2::admit(action, variables)?),
            Family::Extract => Self::Extract(ExtractJsonV2::admit(action)?),
            Family::Join => Self::Join(JoinTextV1::admit(action)?),
            Family::FormatText => Self::FormatText(FormatTextV1::admit_run(action, variables)?),
            Family::List => Self::ListText(ListTextV1::admit(action)?),
            Family::Recipe => Self::Recipe(RecipeStep::admit(action, today)?),
            Family::Formula => Self::Formula(FormulaStep::admit(node, today)?),
            Family::DateParse => Self::ParseDate(DateParseV1::admit(action, variables)?),
            Family::DateFormat => Self::FormatDate(DateFormatV1::admit(action, variables)?),
            Family::DateDerived => Self::Derived(DateDerivedV1::admit(action)?),
            Family::Read => Self::Read(ReadOperation::admit(action, |id| {
                variables.get(id).copied()
            })?),
            Family::Table => Self::Table(TableOperation::admit((id, version), node, columns)?),
            Family::Date => Self::Date(
                DateOperation::admit(action, variables)?,
                destination("date")?,
            ),
            Family::Scalar => {
                let op = ScalarOperation::from_identity(id, version)
                    .ok_or(Failure::UnsupportedAction)?;
                let mut inputs = Vec::with_capacity(op.input_keys().len());
                for &key in op.input_keys() {
                    let input = match bindings.inputs.get(key) {
                        Some(Input::Integer(n)) if op.integer_input(key) => {
                            ScalarInput::Integer(*n)
                        }
                        Some(Input::Boolean(b)) if op.boolean_input(key) => {
                            ScalarInput::Boolean(*b)
                        }
                        Some(Input::Text(s))
                            if key == "operator" && op == ScalarOperation::Compare =>
                        {
                            ScalarInput::Operator(s)
                        }
                        Some(Input::Variable(source)) if op.integer_input(key) => {
                            ScalarInput::Reference(source, Scalar::Integer)
                        }
                        Some(Input::Variable(source)) if op.boolean_input(key) => {
                            ScalarInput::Reference(source, Scalar::Boolean)
                        }
                        _ => return Err(Failure::InvalidBinding),
                    };
                    inputs.push(input);
                }
                Self::Scalar(op, inputs, destination("result")?)
            }
            Family::Text => Self::text(
                TextInputs::Text(MemoryText::resolve(id, version)?),
                bindings,
            )?,
            Family::Structured => Self::text(
                TextInputs::Structured(MemoryStructured::resolve(id, version)?),
                bindings,
            )?,
            Family::Compare => Self::text(
                TextInputs::Compare(MemoryTextCompare::resolve(id, version)?),
                bindings,
            )?,
            Family::Transform => Self::text(
                TextInputs::Transform(TextTransform::resolve(id, version)?),
                bindings,
            )?,
        })
    }

    fn text(op: TextInputs, bindings: &'a lensweft_editor::Bindings) -> Result<Self, Failure> {
        let keys = op.input_keys();
        if bindings.inputs.len() != keys.len() || bindings.outputs.len() != 1 {
            return Err(Failure::InvalidBinding);
        }
        let destination = bindings
            .outputs
            .get(op.output().0)
            .ok_or(Failure::InvalidBinding)?;
        let mut inputs = Vec::with_capacity(keys.len());
        for &key in keys {
            let value = bindings.inputs.get(key).ok_or(Failure::InvalidBinding)?;
            match (&op, key, value) {
                (TextInputs::Compare(_), "operator", Input::Text(operator)) => {
                    MemoryTextCompare::validate_operator(operator)?
                }
                (TextInputs::Compare(_), "operator", _) => return Err(Failure::InvalidBinding),
                (TextInputs::Transform(transform), field, Input::Text(setting))
                    if field != "text" =>
                {
                    transform.validate_setting(setting)?
                }
                (TextInputs::Transform(_), field, _) if field != "text" => {
                    return Err(Failure::InvalidBinding)
                }
                _ => {}
            }
            inputs.push(match value {
                Input::Text(text) if text.len() > MAX_TEXT_BYTES => return Err(Failure::Limit),
                Input::Text(text) if key == "from" && text.is_empty() => {
                    return Err(Failure::EmptyPattern)
                }
                Input::Text(text) => Binding::Literal(text),
                Input::Variable(id) => Binding::Reference(id),
                _ => return Err(Failure::InvalidBinding),
            });
        }
        Ok(Self::Text(op, inputs, destination))
    }

    /// A step whose failure can depend on the data it was given, not only on
    /// the saved workflow. The report names it.
    pub(super) fn names_failure(&self) -> bool {
        matches!(
            self,
            Self::Table(_)
                | Self::Read(_)
                | Self::FormatText(_)
                | Self::Confirm(_)
                | Self::Web(_)
                | Self::Formula(_)
                | Self::Script(_)
        )
    }

    /// Tables and file contents have a budget of their own in a run.
    pub(super) fn gives_data(&self) -> bool {
        match self {
            Self::Table(step) => step.gives_table(),
            Self::Read(read) => read.gives_content(),
            Self::Web(_) | Self::Script(_) => true,
            _ => false,
        }
    }

    pub(super) fn read(&self) -> Option<&ReadOperation<'a>> {
        match self {
            Self::Read(read) => Some(read),
            _ => None,
        }
    }

    pub(super) fn missing_column(&self, values: &HashMap<Id, Value>) -> Option<ColumnRefusal<'_>> {
        match self {
            Self::Table(table) => table.missing_column(values),
            _ => None,
        }
    }

    /// The rows of each table that this step works on.
    pub(super) fn source_rows(&self, values: &HashMap<Id, Value>) -> Vec<usize> {
        let Self::Table(step) = self else {
            return Vec::new();
        };
        let rows = |source| match values.get(source) {
            Some(Value::Table(table)) => Some(table.rows().len()),
            _ => None,
        };
        step.sources().filter_map(rows).collect()
    }

    pub(super) fn references(&self) -> Vec<(&Id, Scalar)> {
        let mut refs = Vec::new();
        match self {
            Self::Log(Message::Plain(Binding::Reference(id))) => refs.push((*id, Scalar::Text)),
            Self::Log(Message::Plain(Binding::Literal(_))) => (),
            Self::Log(Message::Parts(parts)) => {
                refs.extend(parts.iter().filter_map(MessagePart::reference))
            }
            Self::Business(code, message) => {
                for input in std::iter::once(code).chain(message.iter()) {
                    if let Binding::Reference(id) = input {
                        refs.push((*id, Scalar::Text));
                    }
                }
            }
            Self::Wait(_) => {}
            Self::Confirm(a) => {
                if let Binding::Reference(id) = a.message() {
                    refs.push((*id, Scalar::Text));
                }
            }
            Self::Web(a) => {
                if let Binding::Reference(id) = a.path() {
                    refs.push((*id, Scalar::Text));
                }
            }
            Self::Script(a) => refs.extend(a.references()),
            Self::Read(a) => refs.extend(a.reference()),
            Self::Table(a) => {
                refs.extend(a.sources().map(|id| (id, Scalar::DataTable)));
                refs.extend(a.rule_variables());
            }
            Self::SetText(_) => {}
            Self::Set(a) => refs.extend(a.source().map(|id| (id, a.kind()))),
            Self::Extract(a) => refs.extend(a.source_id().map(|id| (id, Scalar::Json))),
            Self::Join(a) => {
                refs.push((a.parts_id(), Scalar::List));
                refs.extend(a.delimiter_id().map(|id| (id, Scalar::Text)));
            }
            Self::FormatText(a) => {
                refs.push((a.record_input(), Scalar::Record));
                if let Template::Reference(id) = a.template() {
                    refs.push((id, Scalar::Text));
                }
            }
            Self::ListText(a) => {
                refs.push((a.parts_id(), Scalar::List));
                refs.extend(a.scalar_refs());
            }
            Self::Recipe(a) => refs.extend(a.references()),
            Self::Formula(a) => refs.extend(a.references()),
            Self::ParseDate(a) => refs.extend(a.workflow_inputs().map(|id| (id, Scalar::Text))),
            Self::FormatDate(a) => refs.extend(a.workflow_inputs().map(|id| (id, Scalar::Text))),
            Self::Date(a, _) => refs.extend(a.workflow_input().map(|id| (id, Scalar::Date))),
            Self::Derived(a) => refs.extend(a.references().map(|id| (id, Scalar::Date))),
            Self::Scalar(_, inputs, _) => {
                for input in inputs {
                    if let ScalarInput::Reference(id, ty) = input {
                        refs.push((*id, *ty));
                    }
                }
            }
            Self::Text(_, inputs, _) => {
                for input in inputs {
                    if let Binding::Reference(id) = input {
                        refs.push((*id, Scalar::Text));
                    }
                }
            }
        }
        refs
    }

    pub(super) fn outputs(&self) -> Vec<(&'a Id, Scalar)> {
        vec![match self {
            Self::Log(_) | Self::Wait(_) | Self::Business(..) => return Vec::new(),
            Self::Confirm(a) => (a.approved(), Scalar::Boolean),
            Self::Web(a) => a.output(),
            Self::Script(a) => return a.outputs().collect(),
            Self::Read(a) => a.output(),
            Self::Table(a) => return a.outputs().collect(),
            Self::SetText(a) => (a.destination(), Scalar::Text),
            Self::Set(a) => (a.destination(), a.kind()),
            Self::Extract(a) => (a.destination(), Scalar::Json),
            Self::Join(a) => (a.destination(), Scalar::Text),
            Self::FormatText(a) => (a.destination(), Scalar::Text),
            Self::ListText(a) => (a.destination(), a.output_type()),
            Self::Recipe(a) => a.output(),
            Self::Formula(a) => a.output(),
            Self::ParseDate(a) => (a.destination(), Scalar::Date),
            Self::FormatDate(a) => (a.destination(), Scalar::Text),
            Self::Date(_, id) => (*id, Scalar::Date),
            Self::Derived(a) => return a.outputs().to_vec(),
            Self::Scalar(op, _, id) => (
                *id,
                if op.output_integer() {
                    Scalar::Integer
                } else {
                    Scalar::Boolean
                },
            ),
            Self::Text(op, _, id) => (*id, op.output().1),
        }]
    }

    pub(super) fn evaluate(
        &self,
        node: &Id,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
        files: &dyn FileHost,
        budget: &mut Budget<'_>,
        notes: &mut StepNotes,
    ) -> Result<(Vec<Value>, usize), Failure> {
        let text_check = || budget.poll().map_err(TextError::Wait);
        let date_check = || budget.poll().map_err(DateError::Wait);
        let single = |(value, bytes)| Ok((vec![value], bytes));
        let read_text = |id: &Id| match host.get(id) {
            Some(Value::Text(text)) => Ok(text.as_str()),
            _ => Err(DateError::InvalidBinding),
        };
        let value = match self {
            Self::Wait(duration) => {
                budget
                    .control
                    .delay(*duration, budget.deadline)
                    .map_err(Failure::Wait)?;
                return Ok((Vec::new(), 0));
            }
            Self::Confirm(a) => {
                let person = budget.person;
                Value::Boolean(a.evaluate(node, host, values, person, budget)?)
            }
            Self::Web(_) => return Err(Failure::InvalidBinding),
            Self::Script(a) => return a.evaluate(node, host, values, budget, notes),
            Self::Log(_) | Self::Business(..) => return Err(Failure::InvalidBinding),
            Self::Read(a) => {
                let read = FileRead {
                    // The host of a call knows them.
                    calls: &[],
                    node,
                    path: a.path(host, values)?,
                };
                return single(a.evaluate(read, files, budget)?);
            }
            Self::Table(a) => return a.evaluate(host, values, notes, || budget.check()),
            Self::SetText(a) => Value::Text(a.evaluate(text_check)?),
            Self::ListText(a) => return single(a.evaluate(host, values, text_check)?),
            Self::Date(a, destination) => {
                let (resolved, date) = a.evaluate(host, date_check)?;
                if resolved != *destination {
                    return Err(Failure::InvalidBinding);
                }
                Value::Date(date)
            }
            Self::Derived(a) => return a.evaluate(host, values),
            Self::Scalar(op, inputs, _) => {
                let resolved = inputs
                    .iter()
                    .map(|i| i.resolve(host, values))
                    .collect::<Result<Vec<_>, _>>()?;
                return single(evaluate_scalar(*op, &resolved)?);
            }
            Self::Text(op, inputs, _) => {
                let inputs = inputs
                    .iter()
                    .map(|source| source.resolve(host, values))
                    .collect::<Result<Vec<_>, _>>()?;

                return single(op.evaluate(&inputs, text_check)?);
            }
            Self::Set(a) => {
                let source = a
                    .source()
                    .map(|id| {
                        values
                            .get(id)
                            .or_else(|| host.get(id))
                            .ok_or(Failure::MissingValue)
                    })
                    .transpose()?;
                a.evaluate(source, text_check)?
            }
            Self::Extract(a) => {
                let source = a
                    .source_id()
                    .map(|id| match values.get(id) {
                        Some(Value::Json(v)) => Ok(v),
                        _ => Err(Failure::MissingValue),
                    })
                    .transpose()?;
                Value::Json(a.execute(source, text_check)?)
            }
            Self::FormatText(a) => {
                let Some(Value::Record(fields)) = values.get(a.record_input()) else {
                    return Err(Failure::MissingValue);
                };
                // The existing formatter can only substitute genuine Text fields.
                let text_fields = fields.iter().filter_map(|(key, value)| match value {
                    Value::Text(text) => Some(((*key).to_owned(), text.clone())),
                    _ => None,
                });
                let record = TextRecord::from_text_fields(text_fields, text_check)?;
                let template = |id: &Id| match host.get(id) {
                    Some(Value::Text(text)) => Ok(text.as_str()),
                    _ => Err(TextError::InvalidBinding),
                };
                Value::Text(a.evaluate(template, &record, text_check)?)
            }
            Self::Join(a) => {
                let Some(Value::ListText(parts)) = values.get(a.parts_id()) else {
                    return Err(Failure::MissingValue);
                };
                let delimiter = a
                    .delimiter_id()
                    .map(|id| match values.get(id).or_else(|| host.get(id)) {
                        Some(Value::Text(v)) => Ok(v.as_str()),
                        _ => Err(Failure::MissingValue),
                    })
                    .transpose()?;
                Value::Text(a.execute(parts, delimiter, text_check)?)
            }
            Self::ParseDate(a) => Value::Date(a.evaluate(read_text, date_check)?),
            Self::FormatDate(a) => Value::Text(a.evaluate(read_text, date_check)?),
            Self::Formula(a) => a.evaluate(host, values, budget)?,
            Self::Recipe(a) => {
                budget.check()?;
                a.evaluate(host, values)?
            }
        };
        let size = match &value {
            Value::Json(v) => v.as_value().to_string().len(),
            _ => value.host_bytes().ok_or(Failure::InvalidBinding)?,
        };

        single((value, size))
    }
}
