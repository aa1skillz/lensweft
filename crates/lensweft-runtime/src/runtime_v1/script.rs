//! `script.javascript` and Python version 2: code that the person wrote into the step.
//!
//! The host supplies the runner. Both languages receive only named workflow
//! inputs. Python also has the user’s system permissions.
use super::{
    table::{fits, held_bytes, list_bytes},
    Budget, Failure, StepNotes, Value,
};
use crate::csv::{DataTable, Row};
use lensweft_editor::{
    script::{script_step_for, Returned, ScriptSetting, PYTHON_STEP},
    workflow::{column_identity::MAX_SAVED_NAME_BYTES, JsonValue},
    CatalogAction, Date, Id, Scalar,
};
use lensweft_script::{Cell, Data, Kind, Problem, Script, Table, MAX_DATA_BYTES, MAX_WHOLE};
use std::{collections::HashMap, time::Duration};

impl StepNotes {
    fn refuse(&mut self, problem: Problem) -> Failure {
        self.script_problem = Some(problem);
        Failure::Script
    }
}

pub(super) struct ScriptStep<'a> {
    setting: ScriptSetting,
    python: bool,
    /// One for each result, in the same order.
    destinations: Vec<&'a Id>,
}

impl<'a> ScriptStep<'a> {
    pub(super) fn admit(node: &'a CatalogAction, profile: (&str, u32)) -> Result<Self, Failure> {
        let bindings = node.bindings();
        let python = profile == PYTHON_STEP;
        let setting = script_step_for(profile, bindings).ok_or(Failure::InvalidBinding)?;
        let results = setting.results.iter();
        let destinations = results.filter_map(|result| bindings.outputs.get(&result.name));
        Ok(Self {
            destinations: destinations.collect(),
            setting,
            python,
        })
    }

    pub(super) fn references(&self) -> impl Iterator<Item = (&Id, Scalar)> {
        let inputs = self.setting.inputs.iter();
        inputs.map(|given| (&given.variable, given.ty))
    }

    pub(super) fn outputs(&self) -> impl Iterator<Item = (&'a Id, Scalar)> + '_ {
        let types = self.setting.results.iter().map(|result| result.ty);
        self.destinations.iter().copied().zip(types)
    }

    /// The time of the script is no working time of the run, but all of it counts
    /// for the longest time that a run may take.
    pub(super) fn evaluate(
        &self,
        node: &Id,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
        budget: &mut Budget<'_>,
        notes: &mut StepNotes,
    ) -> Result<(Vec<Value>, usize), Failure> {
        let time = Duration::from_secs(self.setting.seconds.into());
        let inputs = if self.python && budget.python.is_some_and(super::python::Session::trial) {
            super::python_examples(&self.setting)?
        } else {
            self.inputs(host, values)?
                .map_err(|problem| notes.refuse(problem))?
        };
        let results = self.setting.results.iter();
        let script = Script {
            code: self.setting.code.clone(),
            inputs,
            results: results
                .map(|result| Some((result.name.clone(), kind(result.ty)?)))
                .collect::<Option<_>>()
                .ok_or(Failure::InvalidBinding)?,
            time,
        };
        budget.check()?;
        let mut report = None;
        let waited = budget.waiting(time, |budget| {
            let stopped = || budget.poll().is_err();
            report = Some(if self.python {
                budget.python.ok_or(Failure::NoScripts)?.execute(
                    &budget.calls,
                    node,
                    &self.setting,
                    &script,
                    budget,
                )?
            } else {
                budget
                    .script
                    .ok_or(Failure::NoScripts)?
                    .run(&script, stopped)
            });
            Ok(())
        });
        // What it wrote is kept when the run was stopped, too.
        let Some(report) = report else {
            // Preserve an uncertain end even when Stop arrived during cleanup.
            budget.last = true;
            return Err(waited.err().unwrap_or(Failure::Script));
        };
        notes.logs = report.logs;
        notes.logs_cut = report.logs_cut;
        if self.python && report.outcome == Err(Problem::CannotStart) {
            budget.last = true;
            return Err(Failure::NoScripts);
        }
        waited?;
        let given = report.outcome;
        let given = given.map_err(|problem| notes.refuse(problem))?;
        let mut size = 0;
        let mut batch = Vec::with_capacity(given.len());
        for (result, data) in self.setting.results.iter().zip(given) {
            let (value, bytes) = taken(result, data)?.map_err(|problem| notes.refuse(problem))?;
            size += bytes;
            batch.push(value);
        }
        budget.check()?;
        Ok((batch, size))
    }

    /// The first error is about the workflow, the second about this data.
    #[allow(clippy::type_complexity, reason = "one use")]
    fn inputs(
        &self,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
    ) -> Result<Result<Vec<(String, Data)>, Problem>, Failure> {
        let mut found = Vec::with_capacity(self.setting.inputs.len());
        for given in &self.setting.inputs {
            let value = values.get(&given.variable);
            let value = value.or_else(|| host.get(&given.variable));
            let value = value.filter(|value| value.kind() == given.ty);
            found.push((&given.name, value.ok_or(Failure::MissingValue)?));
        }
        // Counted before anything is copied.
        let size: usize = found.iter().map(|(_, value)| letters(value)).sum();
        if size > MAX_DATA_BYTES {
            return Ok(Err(Problem::TooMuchData));
        }
        let mut inputs = Vec::with_capacity(found.len());
        for (name, value) in found {
            match data(name, value) {
                Ok(Some(data)) => inputs.push((name.clone(), data)),
                Ok(None) => return Err(Failure::InvalidBinding),
                Err(Problem::InexactNumber(name)) if self.python => {
                    return Ok(Err(Problem::PythonInexactNumber(name)));
                }
                Err(problem) => return Ok(Err(problem)),
            }
        }
        Ok(Ok(inputs))
    }
}

fn kind(ty: Scalar) -> Option<Kind> {
    Some(match ty {
        Scalar::Text => Kind::Text,
        Scalar::Integer => Kind::Whole,
        Scalar::Boolean => Kind::YesNo,
        Scalar::Date => Kind::Date,
        Scalar::List => Kind::List,
        Scalar::DataTable => Kind::Table,
        Scalar::Json => Kind::Json,
        _ => return None,
    })
}

fn letters(value: &Value) -> usize {
    match value {
        Value::Text(text) => text.len(),
        Value::ListText(parts) => parts.iter().map(String::len).sum(),
        Value::Table(table) => {
            let cells = table.rows.iter().flat_map(|row| row.cells.iter());
            cells.map(String::len).sum()
        }
        // The others are small.
        _ => 0,
    }
}

/// None for a value that a script cannot get.
fn data(name: &str, value: &Value) -> Result<Option<Data>, Problem> {
    Ok(Some(match value {
        Value::Text(text) => Data::Text(text.clone()),
        Value::Integer(number) if number.unsigned_abs() > MAX_WHOLE.unsigned_abs() => {
            return Err(Problem::InexactNumber(name.into()));
        }
        Value::Integer(number) => Data::Whole(*number),
        Value::Boolean(value) => Data::YesNo(*value),
        Value::Date(date) => Data::Date(date.to_string()),
        Value::ListText(parts) => Data::List(parts.clone()),
        Value::Json(json) if !json.whole_numbers_within(MAX_WHOLE.unsigned_abs()) => {
            return Err(Problem::InexactNumber(name.into()));
        }
        Value::Json(json) => Data::Json(json.as_value().to_string()),
        Value::Table(table) => Data::Table(Table {
            columns: table.columns.clone(),
            rows: table.rows.iter().map(|row| cells(table, row)).collect(),
        }),
        Value::FilePath(_) | Value::FolderPath(_) | Value::Record(_) => return Ok(None),
    }))
}

/// A column of whole numbers gives numbers. A number that JavaScript cannot hold
/// stays its text, so no digit is lost.
fn cells(table: &DataTable, row: &Row) -> Vec<Cell> {
    let typed = |(text, kind): (&String, &Scalar)| {
        let number = (*kind == Scalar::Integer).then(|| text.parse().ok());
        let number = number.flatten();
        match number.filter(|n: &i64| n.unsigned_abs() <= MAX_WHOLE.unsigned_abs()) {
            Some(number) => Cell::Whole(number),
            None => Cell::Text(text.clone()),
        }
    };
    row.cells.iter().zip(&table.kinds).map(typed).collect()
}

/// A result as a value of the run, with its memory. The first error is a limit of
/// the run, the second is about what the script gave back.
fn taken(result: &Returned, data: Data) -> Result<Result<(Value, usize), Problem>, Failure> {
    let name = || result.name.clone();
    Ok(Ok(match data {
        Data::Text(text) => {
            let size = text.len();
            (Value::Text(text), size)
        }
        Data::Whole(number) => (Value::Integer(number), 8),
        Data::YesNo(value) => (Value::Boolean(value), 1),
        Data::Date(text) => match Date::from_wire(&text) {
            Some(date) => (Value::Date(date), 8),
            None => return Ok(Err(Problem::WrongKind(name()))),
        },
        Data::List(parts) => {
            let size = list_bytes(&parts);
            (Value::ListText(parts), size)
        }
        Data::Json(text) if text.len() > JsonValue::MAX_BYTES => {
            return Ok(Err(Problem::TooLong(name())));
        }
        Data::Json(text) => match JsonValue::parse(&text) {
            Ok(json) => (Value::Json(json), text.len()),
            Err(_) => return Ok(Err(Problem::WrongKind(name()))),
        },
        Data::Table(table) => {
            let table = match arranged(result, table) {
                Ok(table) => table,
                Err(problem) => return Ok(Err(problem)),
            };
            let text = table.rows.iter().flat_map(|row| row.cells.iter());
            let text = text.map(String::len).sum();
            fits(table.columns.len(), table.rows.len(), text)?;
            let size = held_bytes(&table);
            (Value::Table(table), size)
        }
    }))
}

/// The columns that the step names, in its order. Every cell is text, as in a
/// table from a file, so what a column can do does not depend on the data.
fn arranged(result: &Returned, table: Table) -> Result<DataTable, Problem> {
    let Table { columns, rows } = table;
    let (columns, from) = if result.columns.is_empty() {
        // The step could not be saved with these.
        let named = |name: &String| !name.trim().is_empty() && name.len() <= MAX_SAVED_NAME_BYTES;
        if !columns.iter().all(named) {
            return Err(Problem::ColumnName(result.name.clone()));
        }
        let from = (0..columns.len()).collect();
        (columns, from)
    } else if rows.is_empty() {
        (result.columns.clone(), Vec::new())
    } else {
        let wanted = &result.columns;
        // Both languages can derive a column name from private input.
        if columns.iter().any(|name| !wanted.contains(name)) {
            return Err(Problem::UnknownColumn {
                result: result.name.clone(),
                column: "<undeclared>".into(),
            });
        }
        let place = |name: &String| {
            let at = columns.iter().position(|column| column == name);
            at.ok_or_else(|| Problem::MissingColumn {
                result: result.name.clone(),
                column: name.clone(),
            })
        };
        let from = wanted.iter().map(place).collect::<Result<Vec<_>, _>>()?;
        (wanted.clone(), from)
    };
    let rows = rows.into_iter().enumerate().map(|(index, mut row)| Row {
        // As in a file with a header.
        line: index + 2,
        cells: from.iter().map(|at| text(row.get_mut(*at))).collect(),
    });
    Ok(DataTable {
        rows: rows.collect(),
        kinds: vec![Scalar::Text; columns.len()],
        columns,
    })
}

fn text(cell: Option<&mut Cell>) -> String {
    match cell {
        Some(Cell::Text(text)) => std::mem::take(text),
        Some(Cell::Whole(number)) => number.to_string(),
        Some(Cell::YesNo(value)) => value.to_string(),
        None => String::new(),
    }
}
