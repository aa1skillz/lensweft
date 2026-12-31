//! Works out a formula. Each function goes through the step that stands behind
//! it, so a formula and a workflow made of steps give the same.
use super::{Budget, Failure, NoFiles, Operation, StepNotes, Value};
use crate::portable_text::MAX_TEXT_BYTES;
use lensweft_catalog::{resolve, Field, FieldType, Kind, Role};
use lensweft_editor::{
    formula::{formula_step, Formula, Function, Part, Work},
    recipe::DateStyle,
    Action, Bindings, CatalogAction, Date, Id, Input, Scalar, Scope, Variable,
};
use lensweft_wait::{Deadline, WaitControl};
use std::collections::HashMap;

struct Worker<'a, 'b> {
    /// A step looks through the later ones first.
    variables: [&'a HashMap<Id, Value>; 2],
    today: Option<Date>,
    budget: &'a mut Budget<'b>,
}

/// The step that gives a variable the value of a formula.
pub(super) struct FormulaStep<'a> {
    formula: Formula,
    destination: &'a Id,
    today: Option<Date>,
}

impl<'a> FormulaStep<'a> {
    pub(super) fn admit(node: &'a CatalogAction, today: Option<Date>) -> Result<Self, Failure> {
        let step = formula_step(node.bindings());
        let (formula, destination) = step.ok_or(Failure::InvalidBinding)?;
        if today.is_none() && formula.reads_today() {
            return Err(Failure::NoDate);
        }
        Ok(Self {
            formula,
            destination,
            today,
        })
    }

    pub(super) fn references(&self) -> Vec<(&Id, Scalar)> {
        self.formula.variables()
    }

    pub(super) fn output(&self) -> (&'a Id, Scalar) {
        (self.destination, self.formula.ty())
    }

    pub(super) fn evaluate(
        &self,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
        budget: &mut Budget<'_>,
    ) -> Result<Value, Failure> {
        let mut worker = Worker {
            variables: [host, values],
            today: self.today,
            budget,
        };
        // What it takes on the way is gone again: only the result stays.
        let before = worker.budget.bytes;
        let value = worker.part(self.formula.root());
        worker.budget.bytes = before;
        value
    }
}

/// The value of a formula for these variables, for a form that shows it before
/// any run. It reads no file and asks nobody.
pub fn evaluate_formula(
    formula: &Formula,
    variables: &HashMap<Id, Value>,
    today: Option<Date>,
    control: &WaitControl,
    deadline: Deadline,
) -> Result<Value, Failure> {
    let mut budget = Budget {
        control,
        deadline,
        waits_until: None,
        bytes: 0,
        data: 0,
        last: false,
        person: None,
        web_limits: Default::default(),
        web: None,
        script: None,
        python: None,
        stepper: None,
        calls: Vec::new(),
    };
    let mut worker = Worker {
        variables: [variables; 2],
        today,
        budget: &mut budget,
    };
    worker.part(formula.root())
}

/// A value that a step can hold as it is typed.
fn typed(value: Value) -> Result<Input, Failure> {
    Ok(match value {
        Value::Text(text) if text.len() > MAX_TEXT_BYTES => return Err(Failure::Limit),
        Value::Text(text) => Input::Text(text),
        Value::Integer(number) => Input::Integer(number),
        Value::Date(date) => Input::Date(date),
        Value::Boolean(value) => Input::Boolean(value),
        _ => return Err(Failure::InvalidBinding),
    })
}

fn yes(value: &Value) -> Result<bool, Failure> {
    match value {
        Value::Boolean(value) => Ok(*value),
        _ => Err(Failure::InvalidBinding),
    }
}

impl Worker<'_, '_> {
    fn part(&mut self, part: &Part) -> Result<Value, Failure> {
        Ok(match part {
            Part::Text(text) => Value::Text(text.clone()),
            Part::Integer(number) => Value::Integer(*number),
            Part::Boolean(value) => Value::Boolean(*value),
            Part::Variable(id, ty) => {
                let [first, then] = self.variables;
                let value = then.get(id).or_else(|| first.get(id));
                match (value.ok_or(Failure::MissingValue)?, ty) {
                    // A file can give more than a text step takes.
                    (Value::Text(text), Scalar::Text) if text.len() > MAX_TEXT_BYTES => {
                        return Err(Failure::Limit)
                    }
                    (Value::Text(text), Scalar::Text) => Value::Text(text.clone()),
                    (Value::Integer(number), Scalar::Integer) => Value::Integer(*number),
                    (Value::Boolean(value), Scalar::Boolean) => Value::Boolean(*value),
                    (Value::Date(date), Scalar::Date) => Value::Date(*date),
                    _ => return Err(Failure::InvalidBinding),
                }
            }
            Part::Call(function, inputs) => self.call(*function, inputs)?,
        })
    }

    fn call(&mut self, function: Function, inputs: &[Part]) -> Result<Value, Failure> {
        self.budget.check()?;
        match (function, inputs) {
            // Only the way that is taken is worked out, as in Excel.
            (Function::If, [condition, then, otherwise]) => {
                let way = yes(&self.part(condition)?)?;
                return self.part(if way { then } else { otherwise });
            }
            (Function::And | Function::Or, _) => {
                // All of them, so that one without a value never hides.
                let or = function == Function::Or;
                let mut decided = false;
                for input in inputs {
                    decided |= yes(&self.part(input)?)? == or;
                }
                return Ok(Value::Boolean(decided == or));
            }
            (Function::Not, [one]) => return Ok(Value::Boolean(!yes(&self.part(one)?)?)),
            _ => {}
        }
        let inputs = inputs.iter().map(|input| self.part(input));
        let inputs = inputs.collect::<Result<Vec<_>, _>>()?;
        self.apply(function, inputs)
    }

    fn apply(&mut self, function: Function, mut inputs: Vec<Value>) -> Result<Value, Failure> {
        match function {
            Function::Join => return join(inputs),
            Function::DateText(style) => return date_text(style, &inputs),
            Function::Trim | Function::Left | Function::Right | Function::Middle => {
                return piece(function, &inputs)
            }
            Function::MakeDate => return make_date(&inputs),
            Function::Weekday => return weekday(&inputs),
            // Their steps refuse these typed values without saying why.
            Function::Quotient if matches!(inputs[..], [_, Value::Integer(0)]) => {
                return Err(Failure::ZeroDivisor)
            }
            Function::Repeat => {
                if let [Value::Text(text), Value::Integer(times)] = &inputs[..] {
                    if *times < 0 {
                        return Err(Failure::OutOfRange);
                    }
                    let size = i64::try_from(text.len()).unwrap_or(i64::MAX);
                    if size.saturating_mul(*times) > MAX_TEXT_BYTES as i64 {
                        return Err(Failure::Limit);
                    }
                }
            }
            Function::Least | Function::Most if inputs.len() != 2 => {
                let mut inputs = inputs.into_iter();
                let first = inputs.next().ok_or(Failure::InvalidBinding)?;
                return inputs.try_fold(first, |so_far, next| {
                    self.apply(function, vec![so_far, next])
                });
            }
            _ => {}
        }
        let types: Vec<_> = inputs.iter().map(Value::kind).collect();
        let work = function.work(&types).ok_or(Failure::InvalidBinding)?;
        if let Some((from, before)) = work.before {
            for input in inputs.split_off(from) {
                inputs.push(self.apply(before, vec![input])?);
            }
        }
        self.step(&work, inputs).map_err(|failure| match failure {
            // The types are right, so there is no such number or day.
            Failure::InvalidBinding if function.calculates() => Failure::OutOfRange,
            failure => failure,
        })
    }

    /// One step with these values typed in.
    fn step(&mut self, work: &Work, given: Vec<Value>) -> Result<Value, Failure> {
        const NO: Failure = Failure::InvalidBinding;

        let entry = resolve(work.action, Some(work.version)).map_err(|_| NO)?;
        let Kind::Action(action) = &entry.kind else {
            return Err(NO);
        };
        let mut bindings = Bindings::default();
        for (name, value) in work.inputs.iter().zip(given) {
            bindings.inputs.insert((*name).to_owned(), typed(value)?);
        }
        if let Some((name, value)) = work.setting {
            let value = Input::Text(value.to_owned());
            bindings.inputs.insert(name.to_owned(), value);
        }
        let mut results = Vec::new();
        let outputs = action.fields.iter().filter(|one| one.role == Role::Output);
        for Field { key: name, ty, .. } in outputs {
            let id = Id::new(name).map_err(|_| NO)?;
            let ty = match ty {
                FieldType::Text => Scalar::Text,
                FieldType::Integer => Scalar::Integer,
                FieldType::Boolean => Scalar::Boolean,
                FieldType::Date => Scalar::Date,
                _ => return Err(NO),
            };
            let name = (*name).to_owned();
            bindings.outputs.insert(name.clone(), id.clone());
            let scope = Scope::Local;
            results.push(Variable {
                id,
                name,
                ty,
                scope,
            });
        }
        let action = Action::catalog(work.action, work.version, bindings).map_err(|_| NO)?;
        let variables = results.iter().map(|one| (&one.id, one)).collect();
        let operation = Operation::admit(&action, &variables, &[], self.today, false, false)?;
        let outputs = operation.outputs();
        let place = outputs
            .iter()
            .position(|(id, _)| id.as_str() == work.output);
        let node = Id::new("formula").map_err(|_| NO)?;
        let (none, mut notes) = (HashMap::new(), StepNotes::default());
        let (values, bytes) =
            operation.evaluate(&node, &none, &none, &NoFiles, self.budget, &mut notes)?;
        self.budget.charge(bytes)?;
        let mut values = values.into_iter();
        place.and_then(|at| values.nth(at)).ok_or(NO)
    }
}

fn join(inputs: Vec<Value>) -> Result<Value, Failure> {
    let mut text = String::new();
    for input in inputs {
        match input {
            Value::Text(part) => text += &part,
            Value::Integer(number) => text += &number.to_string(),
            _ => return Err(Failure::InvalidBinding),
        }
        if text.len() > MAX_TEXT_BYTES {
            return Err(Failure::Limit);
        }
    }
    Ok(Value::Text(text))
}

fn date_text(style: DateStyle, inputs: &[Value]) -> Result<Value, Failure> {
    match inputs {
        [Value::Date(date)] => Ok(Value::Text(style.write(*date))),
        _ => Err(Failure::InvalidBinding),
    }
}

/// A part of a text. The characters are counted as LEN counts them.
fn piece(function: Function, inputs: &[Value]) -> Result<Value, Failure> {
    let (text, numbers) = match inputs {
        [Value::Text(text), numbers @ ..] => (text, numbers),
        _ => return Err(Failure::InvalidBinding),
    };
    if function == Function::Trim {
        let words = text.split(' ').filter(|word| !word.is_empty());
        return Ok(Value::Text(words.collect::<Vec<_>>().join(" ")));
    }
    let count = |number: i64| usize::try_from(number).map_err(|_| Failure::OutOfRange);
    let (skipped, taken) = match (function, numbers) {
        (Function::Middle, [Value::Integer(from), Value::Integer(taken)]) => {
            (count(from.saturating_sub(1))?, count(*taken)?)
        }
        (Function::Left, []) => (0, 1),
        (Function::Left, [Value::Integer(taken)]) => (0, count(*taken)?),
        (Function::Right, []) => (text.chars().count().saturating_sub(1), 1),
        (Function::Right, [Value::Integer(taken)]) => {
            let taken = count(*taken)?;
            (text.chars().count().saturating_sub(taken), taken)
        }
        _ => return Err(Failure::InvalidBinding),
    };
    Ok(Value::Text(
        text.chars().skip(skipped).take(taken).collect(),
    ))
}

/// Excel has a 29th of February 1900, so before this day it counts otherwise.
fn excel_counts_right(day: Date) -> bool {
    day.components() >= (1900, 3, 1)
}

/// Months and days that are too many, or below one, move on to the next or the
/// earlier ones. Excel adds 1900 to a year before that, which nobody means.
fn make_date(inputs: &[Value]) -> Result<Value, Failure> {
    let [Value::Integer(year), Value::Integer(month), Value::Integer(day)] = inputs else {
        return Err(Failure::InvalidBinding);
    };
    // Excel takes no month or day outside these.
    let taken = -32767..=32767;
    if !taken.contains(month) || !taken.contains(day) {
        return Err(Failure::OutOfRange);
    }
    let first = || {
        let year = Some(*year).filter(|year| (1900..=9999).contains(year))?;
        let months = month.checked_sub(1)?.checked_add(year * 12)?;
        let year = u16::try_from(months.div_euclid(12)).ok()?;
        Date::new(year, u8::try_from(months.rem_euclid(12)).ok()? + 1, 1)
    };
    let first = first().ok_or(Failure::OutOfRange)?;
    let away = day.checked_sub(1).ok_or(Failure::OutOfRange)?;
    let date = first.checked_add_days(away).ok_or(Failure::OutOfRange)?;
    // Over that day in February, the two would give neighbouring days.
    let same = excel_counts_right(first) == excel_counts_right(date);
    if !same || first.components().0 < 1900 || date.components().0 < 1900 {
        return Err(Failure::OutOfRange);
    }
    Ok(Value::Date(date))
}

/// The number of a day in its week. The second value says which day is first.
fn weekday(inputs: &[Value]) -> Result<Value, Failure> {
    let (date, way) = match inputs {
        [Value::Date(date)] => (date, 1),
        [Value::Date(date), Value::Integer(way)] => (date, *way),
        _ => return Err(Failure::InvalidBinding),
    };
    if !excel_counts_right(*date) {
        return Err(Failure::OutOfRange);
    }
    // The first day of the week, from Monday as 0, and the number it gets.
    let (first, number) = match way {
        1 => (6, 1),
        2 => (0, 1),
        3 => (0, 0),
        11..=17 => (way - 11, 1),
        _ => return Err(Failure::OutOfRange),
    };
    let day = date.iso_weekday() - 1;
    Ok(Value::Integer((day - first).rem_euclid(7) + number))
}
