//! One declaration for each simple action. The Editor checks a step, the
//! runtime runs it, Studio makes its form and the tests try it, all from here,
//! so a new action needs a catalog entry, a function and a few samples.
//!
//! The catalog entry says the fields: their keys, types and choices. A recipe
//! adds the limits and the work. It has no way to reach a file, a clock or
//! another program: it says what it `Needs`, and the runtime gives it or refuses
//! the step. So a recipe never grants anything.
use crate::{Bindings, Date, EditError, Id, Input, Scalar};
use lensweft_catalog::{resolve, Action, Choices, Effect, Field, FieldType, Kind, Role};
use std::collections::HashMap;

mod date;
mod pieces;
mod text;

pub use pieces::{DateStyle, Piece, Pieces, MAX_PIECES};

/// The longest text that goes in or comes out.
pub const MAX_BYTES: usize = 8192;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Problem {
    Invalid,
    Limit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Argument<'a> {
    Text(&'a str),
    Integer(i64),
    Boolean(bool),
    Date(Date),
}

impl Argument<'_> {
    fn ty(self) -> Scalar {
        match self {
            Self::Text(_) => Scalar::Text,
            Self::Integer(_) => Scalar::Integer,
            Self::Boolean(_) => Scalar::Boolean,
            Self::Date(_) => Scalar::Date,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Answer {
    Text(String),
    Integer(i64),
    Boolean(bool),
    Date(Date),
}

/// The inputs of a step by their keys. While a step is edited, those that come
/// from variables are missing.
pub struct Arguments<'a> {
    inputs: Vec<(&'static str, Argument<'a>)>,
    today: Option<Date>,
}

impl<'a> Arguments<'a> {
    fn get(&self, key: &str) -> Option<Argument<'a>> {
        let found = self.inputs.iter().find(|(known, _)| *known == key);
        found.map(|(_, argument)| *argument)
    }

    fn text(&self, key: &str) -> Result<&'a str, Problem> {
        match self.get(key) {
            Some(Argument::Text(text)) => Ok(text),
            _ => Err(Problem::Invalid),
        }
    }

    /// A number of characters or repeats, which `Limit::Count` has checked.
    fn count(&self, key: &str) -> Result<usize, Problem> {
        match self.get(key) {
            Some(Argument::Integer(count)) => usize::try_from(count).map_err(|_| Problem::Invalid),
            _ => Err(Problem::Invalid),
        }
    }
}

/// What a step uses besides its inputs. The runtime refuses a step whose need
/// its host does not give.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Needs {
    Nothing,
    /// The day of today where the user is, one for the whole run.
    Today,
}

/// What a value must be beside its type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Limit {
    /// From 0 to `MAX_BYTES`.
    Count,
    NotEmpty,
    OneCharacter,
}

impl Limit {
    fn check(self, value: Argument<'_>) -> Result<(), Problem> {
        match (self, value) {
            (Self::Count, Argument::Integer(count)) => match usize::try_from(count) {
                Ok(count) if count <= MAX_BYTES => Ok(()),
                Ok(_) => Err(Problem::Limit),
                Err(_) => Err(Problem::Invalid),
            },
            (Self::NotEmpty, Argument::Text(text)) if !text.is_empty() => Ok(()),
            (Self::OneCharacter, Argument::Text(text)) if text.chars().count() == 1 => Ok(()),
            _ => Err(Problem::Invalid),
        }
    }
}

/// An `Answer` that a declaration can hold.
#[derive(Clone, Copy, Debug)]
pub enum Given {
    Text(&'static str),
    Integer(i64),
    /// Year, month and day.
    Date(u16, u8, u8),
}

impl From<Given> for Answer {
    fn from(given: Given) -> Self {
        match given {
            Given::Text(text) => Self::Text(text.to_owned()),
            Given::Integer(number) => Self::Integer(number),
            Given::Date(year, month, day) => {
                Self::Date(Date::new(year, month, day).expect("a day of the calendar"))
            }
        }
    }
}

/// Inputs in the order of the fields, and what comes out. The tests of the
/// Editor and the runtime go through all of them, on 2026-12-24.
pub struct Sample {
    pub inputs: &'static [Argument<'static>],
    pub gives: Result<Given, Problem>,
}

type Check = fn(&Arguments<'_>) -> Result<(), Problem>;

pub struct Recipe {
    pub id: &'static str,
    pub version: u32,
    pub needs: Needs,
    limits: &'static [(&'static str, Limit)],
    /// Looks at the inputs together, also while some of them are missing.
    early: Option<Check>,
    work: fn(&Arguments<'_>) -> Result<Answer, Problem>,
    pub samples: &'static [Sample],
}

/// Every recipe there is.
pub fn all() -> impl Iterator<Item = &'static Recipe> {
    text::RECIPES.iter().chain(date::RECIPES)
}

pub fn find(id: &str, version: u32) -> Option<&'static Recipe> {
    all().find(|recipe| (recipe.id, recipe.version) == (id, version))
}

fn scalar(ty: &FieldType) -> Option<Scalar> {
    Some(match ty {
        FieldType::Text => Scalar::Text,
        FieldType::Integer => Scalar::Integer,
        FieldType::Boolean => Scalar::Boolean,
        FieldType::Date => Scalar::Date,
        _ => return None,
    })
}

/// What the work gets for a field. A setting of JSON is a text of `Pieces`.
fn argument_type(field: &Field) -> Option<Scalar> {
    match field.ty {
        FieldType::JSON => Some(Scalar::Text),
        _ => scalar(&field.ty),
    }
}

impl Recipe {
    fn action(&self) -> Option<&'static Action> {
        match &resolve(self.id, Some(self.version)).ok()?.kind {
            Kind::Action(action) => Some(action),
            Kind::Control(_) => None,
        }
    }

    /// The input fields, in the order of the catalog.
    pub fn inputs(&self) -> impl Iterator<Item = &'static Field> {
        let fields = self.action().map_or(&[][..], |action| action.fields);
        fields.iter().filter(|field| field.role == Role::Input)
    }

    fn input(&self, key: &str) -> Option<&'static Field> {
        self.inputs().find(|field| field.key == key)
    }

    /// Whether the catalog says what a recipe can do: no effect outside the
    /// run, one result, and only required fields of the types known here.
    fn fits_catalog(&self) -> bool {
        self.action().is_some_and(|action| {
            let effect = match self.needs {
                Needs::Nothing => Effect::Pure,
                Needs::Today => Effect::Read,
            };
            action.effect == effect
                && action.capabilities.is_empty()
                && action.fields.iter().all(|field| {
                    let composed = field.role == Role::Input && field.ty == FieldType::JSON;
                    field.required
                        && (composed || scalar(&field.ty).is_some())
                        && match &field.choices {
                            Choices::Unspecified => true,
                            Choices::Known(_) => {
                                field.role == Role::Input && field.ty == FieldType::Text
                            }
                            _ => false,
                        }
                })
                && self.output().is_some()
                && self.inputs().count() + 1 == action.fields.len()
        })
    }

    /// The type of a variable that can give this input. A field with choices
    /// takes none, and a text of pieces names its variables itself.
    pub fn input_type(&self, key: &str) -> Option<Scalar> {
        let field = self.input(key)?;
        match field.choices {
            Choices::Unspecified => scalar(&field.ty),
            _ => None,
        }
    }

    /// The inputs that are a text of `Pieces`.
    pub fn composed(&self) -> impl Iterator<Item = &'static str> {
        let settings = self.inputs().filter(|field| field.ty == FieldType::JSON);
        settings.map(|field| field.key)
    }

    /// The variables inside the settings of a step, with the type of each.
    pub(crate) fn piece_variables(&self, bindings: &Bindings) -> Vec<(Id, Scalar)> {
        let settings = self
            .composed()
            .filter_map(|key| match bindings.inputs.get(key)? {
                Input::Json(setting) => Pieces::from_setting(setting),
                _ => None,
            });
        let mut found = Vec::new();
        for pieces in settings {
            found.extend(pieces.variables().map(|(id, ty)| (id.clone(), ty)));
        }
        found
    }

    pub(crate) fn rebind(
        &self,
        bindings: &mut Bindings,
        change: impl Fn(&mut Id),
    ) -> Result<(), EditError> {
        for key in self.composed() {
            let Some(Input::Json(setting)) = bindings.inputs.get_mut(key) else {
                return Err(EditError::InvalidBinding);
            };
            let mut pieces = Pieces::from_setting(setting).ok_or(EditError::InvalidBinding)?;
            pieces.rebind(&change);
            *setting = pieces.setting().map_err(|_| EditError::InvalidBinding)?;
        }
        Ok(())
    }

    pub fn output(&self) -> Option<(&'static str, Scalar)> {
        let mut fields = self.action()?.fields.iter();
        let output = fields.find(|field| field.role == Role::Output)?;
        Some((output.key, scalar(&output.ty)?))
    }

    /// Whether one value is allowed, as the form asks while somebody types.
    pub fn check_value(&self, key: &str, value: Argument<'_>) -> Result<(), Problem> {
        let field = self.input(key).ok_or(Problem::Invalid)?;
        if argument_type(field) != Some(value.ty()) {
            return Err(Problem::Invalid);
        }
        if let Argument::Text(text) = value {
            if text.len() > MAX_BYTES {
                return Err(Problem::Limit);
            }
            if matches!(&field.choices, Choices::Known(choices) if !choices.contains(&text)) {
                return Err(Problem::Invalid);
            }
        }
        let mut limits = self.limits.iter().filter(|(of, _)| *of == key);
        limits.try_for_each(|(_, limit)| limit.check(value))
    }

    /// `values` are in the order of the inputs.
    pub fn run(&self, values: &[Argument<'_>], today: Option<Date>) -> Result<Answer, Problem> {
        let keys: Vec<_> = self.inputs().map(|field| field.key).collect();
        if keys.len() != values.len() {
            return Err(Problem::Invalid);
        }
        let given = Arguments {
            inputs: keys.into_iter().zip(values.iter().copied()).collect(),
            today,
        };
        for (key, value) in &given.inputs {
            self.check_value(key, *value)?;
        }
        match (self.work)(&given)? {
            Answer::Text(text) if text.len() > MAX_BYTES => Err(Problem::Limit),
            answer => Ok(answer),
        }
    }

    /// Check a step. One without variables is also tried, so that a step that
    /// can never work is not saved.
    pub fn check_bindings(&self, bindings: &Bindings) -> Result<(), EditError> {
        const NO: EditError = EditError::InvalidBinding;

        let (output, _) = self.output().ok_or(NO)?;
        let inputs = self.inputs().count();
        if !self.fits_catalog() || bindings.inputs.len() != inputs || bindings.outputs.len() != 1 {
            return Err(NO);
        }
        let destination = bindings.outputs.get(output).ok_or(NO)?;
        let mut composed = HashMap::new();
        for key in self.composed() {
            let Some(Input::Json(setting)) = bindings.inputs.get(key) else {
                return Err(NO);
            };
            let pieces = Pieces::from_setting(setting).ok_or(NO)?;
            if pieces.variables().any(|(source, _)| source == destination) {
                return Err(NO);
            }
            composed.insert(key, pieces.typed());
        }
        let mut known = Vec::with_capacity(inputs);
        for Field { key, .. } in self.inputs() {
            let value = match bindings.inputs.get(*key).ok_or(NO)? {
                Input::Json(_) => match composed.get(key).ok_or(NO)? {
                    Some(text) => Argument::Text(text),
                    None => continue,
                },
                Input::Text(text) => Argument::Text(text),
                Input::Integer(number) => Argument::Integer(*number),
                Input::Boolean(value) => Argument::Boolean(*value),
                Input::Date(date) => Argument::Date(*date),
                Input::Variable(source)
                    if self.input_type(key).is_some() && source != destination =>
                {
                    continue;
                }
                _ => return Err(NO),
            };
            self.check_value(key, value).map_err(|_| NO)?;
            known.push((*key, value));
        }
        let known = Arguments {
            inputs: known,
            today: None,
        };
        if let Some(early) = self.early {
            early(&known).map_err(|_| NO)?;
        }
        if known.inputs.len() == inputs && self.needs == Needs::Nothing {
            let values: Vec<_> = known.inputs.iter().map(|(_, value)| *value).collect();
            self.run(&values, None).map_err(|_| NO)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_recipe_fits_its_catalog_entry_and_gives_its_samples() {
        let mut seen = HashSet::new();
        for recipe in all() {
            let name = format!("{}@{}", recipe.id, recipe.version);
            assert!(seen.insert(name.clone()), "{name} is there twice");
            assert!(recipe.fits_catalog(), "{name}");
            let limits = recipe.limits.iter();
            let (_, ty) = recipe.output().unwrap();
            assert!(
                limits.clone().all(|(key, _)| recipe.input(key).is_some()),
                "{name}"
            );
            let samples = recipe.samples;
            assert!(samples.iter().any(|one| one.gives.is_ok()), "{name}");
            for (at, sample) in samples.iter().enumerate() {
                let answer = recipe.run(sample.inputs, Date::new(2026, 12, 24));
                assert_eq!(answer, sample.gives.map(Answer::from), "{name} sample {at}");
                let given = answer.map(|answer| match answer {
                    Answer::Text(_) => Scalar::Text,
                    Answer::Integer(_) => Scalar::Integer,
                    Answer::Boolean(_) => Scalar::Boolean,
                    Answer::Date(_) => Scalar::Date,
                });
                assert!(given.is_err() || given == Ok(ty), "{name} sample {at}");
            }
        }
    }
}
