//! JavaScript that a person writes into a step.
//!
//! The code reads `input.name` and ends with `return { name: value }`. These
//! names belong to the code: a variable can get another name, or be another one,
//! and the code stays as it is. What the code may do is not said here; version 2
//! of the step has no rights at all.
use crate::{
    workflow::{
        column_identity::MAX_SAVED_NAME_BYTES, typed_table::closed, JsonError, JsonLiteral,
    },
    Bindings, Id, Input, Scalar,
};
use serde_json::{json, Map, Value};
use std::collections::HashSet;

/// The longest code that a step can hold.
pub const MAX_CODE_BYTES: usize = 256 * 1024;
/// Inputs of one script, and its results.
pub const MAX_NAMES: usize = 32;
pub const MAX_NAME_BYTES: usize = 64;
/// Columns that a result can name.
pub const MAX_RESULT_COLUMNS: usize = 256;
pub const DEFAULT_SECONDS: u32 = 10;
pub const MAX_SECONDS: u32 = 300;

/// What can go into a script and come out of it, as it is saved.
pub(crate) const TYPES: [(Scalar, &str); 7] = [
    (Scalar::Text, "Text"),
    (Scalar::Integer, "Integer"),
    (Scalar::Boolean, "Boolean"),
    (Scalar::Date, "Date"),
    (Scalar::List, "List"),
    (Scalar::DataTable, "DataTable"),
    (Scalar::Json, "JSON"),
];

/// The step that runs a script without any rights.
pub const SCRIPT_STEP: (&str, u32) = (
    lensweft_catalog::SCRIPT_JAVASCRIPT_ID,
    lensweft_catalog::SCRIPT_JAVASCRIPT_PURE_VERSION,
);

/// `input.name` in the code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Given {
    pub name: String,
    pub variable: Id,
    pub ty: Scalar,
}

/// `return { name: value }` in the code. The step has an output with this name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Returned {
    pub name: String,
    pub ty: Scalar,
    /// The columns of a table, in their order. Without them the table has the
    /// columns of its rows, so none at all when it has no row.
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScriptSetting {
    pub code: String,
    pub inputs: Vec<Given>,
    pub results: Vec<Returned>,
    /// How long it may take.
    pub seconds: u32,
}

/// Whether a value of this type can go into a script and come out of it.
pub fn can_pass(ty: Scalar) -> bool {
    TYPES.iter().any(|(known, _)| *known == ty)
}

/// Whether the code can use this name after a point and in `{ }` as it is.
pub fn is_name(name: &str) -> bool {
    let mut letters = name.chars();
    let begins = |c: char| c.is_ascii_alphabetic() || c == '_' || c == '$';
    letters.next().is_some_and(begins)
        && letters.all(|c| begins(c) || c.is_ascii_digit())
        && name.len() <= MAX_NAME_BYTES
        // This one would set the kind of the object instead.
        && name != "__proto__"
}

fn are_names<'a>(mut names: impl Iterator<Item = &'a String>) -> bool {
    let mut seen = HashSet::new();
    names.all(|name| is_name(name) && seen.insert(name)) && seen.len() <= MAX_NAMES
}

impl ScriptSetting {
    /// Whether a step can be saved with it. The code is not read here.
    pub fn is_valid(&self) -> bool {
        !self.code.trim().is_empty()
            && self.code.len() <= MAX_CODE_BYTES
            && (1..=MAX_SECONDS).contains(&self.seconds)
            && !self.results.is_empty()
            && are_names(self.inputs.iter().map(|given| &given.name))
            && are_names(self.results.iter().map(|result| &result.name))
            && self.inputs.iter().all(|given| can_pass(given.ty))
            && self.results.iter().all(Returned::is_valid)
    }

    pub fn result(&self, name: &str) -> Option<&Returned> {
        self.results.iter().find(|result| result.name == name)
    }

    /// Each result with the variable that gets it, in the order of the results.
    pub fn destinations<'a>(
        &'a self,
        bindings: &'a Bindings,
    ) -> impl Iterator<Item = (&'a Returned, &'a Id)> {
        let results = self.results.iter();
        results.filter_map(|result| Some((result, bindings.outputs.get(&result.name)?)))
    }

    /// The script as a step saves it.
    pub fn setting(&self) -> Result<JsonLiteral, JsonError> {
        let inputs = self.inputs.iter().map(|given| {
            json!({"name": given.name, "id": given.variable.as_str(), "type": tag(given.ty)})
        });
        let results = self.results.iter().map(|result| {
            let mut wire = Map::new();
            wire.insert("name".into(), result.name.as_str().into());
            wire.insert("type".into(), tag(result.ty).into());
            if !result.columns.is_empty() {
                wire.insert("columns".into(), json!(result.columns));
            }
            Value::Object(wire)
        });
        JsonLiteral::from_projected(json!({
            "code": self.code,
            "inputs": inputs.collect::<Vec<_>>(),
            "results": results.collect::<Vec<_>>(),
            "seconds": self.seconds,
        }))
    }

    pub fn from_setting(setting: &JsonLiteral) -> Option<Self> {
        let fields = closed(
            setting.as_value(),
            &["code", "inputs", "results", "seconds"],
        )?;
        let inputs = fields["inputs"].as_array()?.iter().map(|given| {
            let given = closed(given, &["name", "id", "type"])?;
            Some(Given {
                name: given["name"].as_str()?.to_owned(),
                variable: Id::new(given["id"].as_str()?).ok()?,
                ty: tagged(&given["type"])?,
            })
        });
        let results = fields["results"].as_array()?.iter().map(|result| {
            let (fields, columns) = match closed(result, &["name", "type", "columns"]) {
                Some(fields) => {
                    let names = fields["columns"].as_array().filter(|all| !all.is_empty())?;
                    let names = names.iter().map(|name| name.as_str().map(str::to_owned));
                    (fields, names.collect::<Option<_>>()?)
                }
                None => (closed(result, &["name", "type"])?, Vec::new()),
            };
            Some(Returned {
                name: fields["name"].as_str()?.to_owned(),
                ty: tagged(&fields["type"])?,
                columns,
            })
        });
        let script = Self {
            code: fields["code"].as_str()?.to_owned(),
            inputs: inputs.collect::<Option<_>>()?,
            results: results.collect::<Option<_>>()?,
            seconds: fields["seconds"].as_u64()?.try_into().ok()?,
        };
        script.is_valid().then_some(script)
    }
}

impl Returned {
    fn is_valid(&self) -> bool {
        let mut seen = HashSet::new();
        can_pass(self.ty)
            && (self.columns.is_empty() || self.ty == Scalar::DataTable)
            && self.columns.len() <= MAX_RESULT_COLUMNS
            && self.columns.iter().all(|name| {
                !name.trim().is_empty() && name.len() <= MAX_SAVED_NAME_BYTES && seen.insert(name)
            })
    }
}

fn tag(ty: Scalar) -> &'static str {
    let known = TYPES.iter().find(|(known, _)| *known == ty);
    // `is_valid` refuses every other type before a step is made.
    known.map_or("", |(_, tag)| tag)
}

fn tagged(value: &Value) -> Option<Scalar> {
    let known = TYPES.iter().find(|(_, tag)| value == tag);
    known.map(|(ty, _)| *ty)
}

/// The script of such a step. It has one output for each result, each with a
/// variable of its own that the code does not also read.
pub fn script_step(bindings: &Bindings) -> Option<ScriptSetting> {
    let (inputs, outputs) = (&bindings.inputs, &bindings.outputs);
    let (Some(Input::Json(setting)), 1) = (inputs.get("script"), inputs.len()) else {
        return None;
    };
    let script = ScriptSetting::from_setting(setting)?;
    let mut taken: HashSet<_> = script.inputs.iter().map(|given| &given.variable).collect();
    let fits = outputs.len() == script.results.len()
        && script.results.iter().all(|result| {
            let destination = outputs.get(&result.name);
            destination.is_some_and(|id| taken.insert(id))
        });
    fits.then_some(script)
}

#[cfg(test)]
mod tests;
