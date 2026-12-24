//! Runs every action that has a recipe. The caller owns the values.
use super::{Failure, Value};
use lensweft_editor::{
    recipe::{self, Answer, Argument, Needs, Piece, Pieces, Problem, Recipe},
    Action, Date, Id, Input, Scalar,
};
use std::collections::HashMap;

pub(super) struct RecipeStep<'a> {
    recipe: &'static Recipe,
    today: Option<Date>,
    /// In the order of the recipe.
    inputs: Vec<Source<'a>>,
    output: (&'a Id, Scalar),
}

enum Source<'a> {
    Typed(Argument<'a>),
    Variable(&'a Id, Scalar),
    Composed(Pieces),
}

/// The value of one input while the step runs.
enum Held<'a> {
    Given(Argument<'a>),
    Composed(String),
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Limit => Self::Limit,
            Problem::Invalid => Self::InvalidBinding,
        }
    }
}

impl<'a> RecipeStep<'a> {
    pub(super) fn admit(action: &'a Action, today: Option<Date>) -> Result<Self, Failure> {
        const NO: Failure = Failure::InvalidBinding;

        let recipe =
            recipe::find(action.id(), action.version()).ok_or(Failure::UnsupportedAction)?;
        let Action::Catalog(node) = action else {
            return Err(NO);
        };
        let bindings = node.bindings();
        recipe.check_bindings(bindings).map_err(|_| NO)?;
        let (output, ty) = recipe.output().ok_or(NO)?;
        let destination = bindings.outputs.get(output);
        let inputs = recipe.inputs().map(|field| {
            Ok(match bindings.inputs.get(field.key).ok_or(NO)? {
                Input::Text(text) => Source::Typed(Argument::Text(text)),
                Input::Integer(number) => Source::Typed(Argument::Integer(*number)),
                Input::Boolean(value) => Source::Typed(Argument::Boolean(*value)),
                Input::Date(date) => Source::Typed(Argument::Date(*date)),
                Input::Variable(id) => {
                    Source::Variable(id, recipe.input_type(field.key).ok_or(NO)?)
                }
                Input::Json(setting) => Source::Composed(Pieces::from_setting(setting).ok_or(NO)?),
                _ => return Err(NO),
            })
        });
        if recipe.needs == Needs::Today && today.is_none() {
            return Err(Failure::NoDate);
        }
        Ok(Self {
            recipe,
            today,
            inputs: inputs.collect::<Result<_, Failure>>()?,
            output: (destination.ok_or(NO)?, ty),
        })
    }

    pub(super) fn output(&self) -> (&'a Id, Scalar) {
        self.output
    }

    pub(super) fn references(&self) -> Vec<(&Id, Scalar)> {
        let mut found = Vec::new();
        for source in &self.inputs {
            match source {
                Source::Typed(_) => {}
                Source::Variable(id, ty) => found.push((*id, *ty)),
                Source::Composed(pieces) => found.extend(pieces.variables()),
            }
        }
        found
    }

    pub(super) fn evaluate(
        &self,
        host: &HashMap<Id, Value>,
        values: &HashMap<Id, Value>,
    ) -> Result<Value, Failure> {
        let value = |id: &Id| match values.get(id).or_else(|| host.get(id)) {
            Some(Value::Text(text)) => Ok(Argument::Text(text)),
            Some(Value::Integer(number)) => Ok(Argument::Integer(*number)),
            Some(Value::Boolean(value)) => Ok(Argument::Boolean(*value)),
            Some(Value::Date(date)) => Ok(Argument::Date(*date)),
            _ => Err(Failure::MissingValue),
        };
        let write = |piece: &Piece, text: &mut String| {
            let (id, _) = piece.variable().ok_or(Failure::InvalidBinding)?;
            match (piece, value(id)?) {
                (Piece::Text(_), Argument::Text(held)) => text.push_str(held),
                (Piece::Number(_), Argument::Integer(number)) => {
                    text.push_str(&number.to_string());
                }
                (Piece::Date(_, style), Argument::Date(date)) => {
                    text.push_str(&style.write(date));
                }
                _ => return Err(Failure::InvalidBinding),
            }
            Ok(())
        };
        let held = self.inputs.iter().map(|source| {
            Ok(match source {
                Source::Typed(argument) => Held::Given(*argument),
                Source::Variable(id, _) => Held::Given(value(id)?),
                Source::Composed(pieces) => Held::Composed(pieces.compose(write)?),
            })
        });
        let held = held.collect::<Result<Vec<_>, Failure>>()?;
        let given = held.iter().map(|one| match one {
            Held::Given(argument) => *argument,
            Held::Composed(text) => Argument::Text(text),
        });
        let given: Vec<_> = given.collect();
        Ok(match self.recipe.run(&given, self.today)? {
            Answer::Text(text) => Value::Text(text),
            Answer::Integer(number) => Value::Integer(number),
            Answer::Boolean(value) => Value::Boolean(value),
            Answer::Date(date) => Value::Date(date),
        })
    }
}
